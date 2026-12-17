//! Freezes. The main thread beats twice a second; a thread of its own watches. When the beat
//! stops for [`WARN`], the log says so; after [`HANG`], `hang-<pid>.txt` holds how long it has
//! been and (on macOS, from `sample`) where the main thread is stuck. When the beat comes back
//! the file goes away and the log says how long it lasted; when the user force-quits instead,
//! the next start reports it (see [`super::last_run`]).
//!
//! When the whole process was paused (the computer slept, macOS napped the app), the watcher
//! was too: a beat missed then isn't a freeze.
//!
//! The watcher also keeps `logs/stderr-<pid>.log` from growing past [`STDERR_MAX`].

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::App;

const BEAT: Duration = Duration::from_millis(500);
const CHECK: Duration = Duration::from_secs(1);
/// A check this much later than asked means the process was paused.
const PAUSED: Duration = Duration::from_secs(3);
const WARN: Duration = Duration::from_secs(5);
const HANG: Duration = Duration::from_secs(10);
const STDERR_MAX: u64 = 4 * 1024 * 1024;

static START: OnceLock<Instant> = OnceLock::new();
/// Milliseconds after [`START`] of the main thread's last beat.
static LAST_BEAT: AtomicU64 = AtomicU64::new(0);

fn since_start() -> u64 {
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn beat() {
    LAST_BEAT.store(since_start(), Ordering::Relaxed);
}

/// Starts the beat and the watcher.
pub(super) fn start(cx: &mut App, hang_file: PathBuf, stderr_file: Option<PathBuf>) {
    beat();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(BEAT).await;
            beat();
        }
    })
    .detach();
    let watcher = std::thread::Builder::new()
        .name("pistachio-watchdog".into())
        .spawn(move || watch(&hang_file, stderr_file.as_deref()));
    if let Err(error) = watcher {
        log::warn!("freezes won't be noticed: {error}");
    }
}

fn watch(hang_file: &Path, stderr_file: Option<&Path>) {
    let mut last_check = Instant::now();
    // Since when the main thread has been silent, as far as the log was told.
    let mut warned = false;
    let mut longest = Duration::ZERO;
    let mut hang: Option<String> = None;
    let mut checks: u64 = 0;
    loop {
        std::thread::sleep(CHECK);
        checks += 1;
        let now = Instant::now();
        let late = now.duration_since(last_check).saturating_sub(CHECK);
        last_check = now;
        if late > PAUSED {
            // Paused with everything else: the main thread starts with a clean slate.
            beat();
            continue;
        }
        let silent =
            Duration::from_millis(since_start().saturating_sub(LAST_BEAT.load(Ordering::Relaxed)));
        if silent >= WARN {
            longest = longest.max(silent);
            if !warned {
                warned = true;
                log::warn!(
                    "the window has not responded for {} s (the main thread is busy or stuck)",
                    silent.as_secs()
                );
                crate::app::logfile::flush(Duration::from_millis(200));
            }
            if silent >= HANG {
                let stack = hang.get_or_insert_with(|| {
                    let stack = main_thread_stack();
                    log::error!(
                        "the window has not responded for {} s{}",
                        silent.as_secs(),
                        stack
                            .lines()
                            .find(|line| line.contains("pistachio"))
                            .map_or_else(String::new, |line| format!("; stuck in {}", line.trim()))
                    );
                    crate::app::logfile::flush(Duration::from_millis(200));
                    stack
                });
                let text = format!("Seconds: {}\n\nMain thread:\n{stack}\n", silent.as_secs());
                let _ = std::fs::write(hang_file, text);
            }
        } else if warned && silent < CHECK {
            log::info!("the window responds again, after {} s", longest.as_secs());
            warned = false;
            longest = Duration::ZERO;
            if hang.take().is_some() {
                let _ = std::fs::remove_file(hang_file);
            }
        }
        if checks.is_multiple_of(60)
            && let Some(file) = stderr_file
            && std::fs::metadata(file).is_ok_and(|meta| meta.len() > STDERR_MAX)
            && let Ok(open) = std::fs::OpenOptions::new().write(true).open(file)
        {
            // Opened for appending: writing goes on at the new end.
            let _ = open.set_len(0);
        }
    }
}

/// Where the main thread is, innermost first, as `N: function` lines (macOS: from `sample`,
/// which comes with the system; elsewhere nothing).
#[cfg(target_os = "macos")]
fn main_thread_stack() -> String {
    let file = std::env::temp_dir().join(format!("pistachio-hang-{}.txt", std::process::id()));
    let sampled = std::process::Command::new("/usr/bin/sample")
        .arg(std::process::id().to_string())
        .arg("1")
        .arg("-mayDie")
        .arg("-file")
        .arg(&file)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    let text = if sampled {
        std::fs::read_to_string(&file).unwrap_or_default()
    } else {
        String::new()
    };
    let _ = std::fs::remove_file(&file);
    main_thread_from_sample(&text)
}

#[cfg(not(target_os = "macos"))]
fn main_thread_stack() -> String {
    String::new()
}

/// The main thread's heaviest path in `sample`'s call graph, innermost first.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // `sample` is macOS's; tested everywhere
fn main_thread_from_sample(text: &str) -> String {
    let Some((_, graph)) = text.split_once("Call graph:\n") else {
        return String::new();
    };
    let mut lines = graph.lines();
    if !lines
        .next()
        .is_some_and(|line| line.contains("com.apple.main-thread") || line.contains("Thread_"))
    {
        return String::new();
    }
    // Each frame's first child is the next line, indented further: the busiest path.
    let mut path = Vec::new();
    let mut column = 0;
    for line in lines {
        let Some(at) = line.find(|c: char| c.is_ascii_digit()) else {
            break;
        };
        if at <= column || line.trim_start().starts_with("Thread_") {
            break;
        }
        column = at;
        // `2584 main  (in pistachio) + 48  [0x104…]`
        let frame = line[at..]
            .split_once(' ')
            .map_or("", |(_, frame)| frame)
            .split("  [")
            .next()
            .unwrap_or_default();
        let frame = frame
            .rsplit_once(" + ")
            .map_or(frame, |(name, _)| name)
            .trim();
        let (name, module) = frame
            .split_once("  (in ")
            .map_or((frame, ""), |(name, module)| {
                (name, module.trim_end_matches(')'))
            });
        let name = format!("{:#}", rustc_demangle::demangle(name));
        let name = super::without_hash(&name);
        path.push(if module.is_empty() || module == "pistachio" {
            name.to_owned()
        } else {
            format!("{name} (in {module})")
        });
    }
    path.iter()
        .rev()
        .enumerate()
        .map(|(at, frame)| format!("{at:4}: {frame}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_main_thread_from_sample() {
        let text = "Process: pistachio\n\nCall graph:\n\
    2584 Thread_7140733   DispatchQueue_1: com.apple.main-thread  (serial)\n\
    + 2584 start  (in dyld) + 6076  [0x18f2a2b98]\n\
    +   2584 main  (in pistachio) + 48  [0x104a00030]\n\
    +     2000 pistachio::chat::layout::h0123456789abcdef  (in pistachio) + 12  [0x104a10000]\n\
    +     ! 2000 __psynch_mutexwait  (in libsystem_kernel.dylib) + 8  [0x18f5d1000]\n\
    +     584 pistachio::chat::paint  (in pistachio) + 4  [0x104a20000]\n\
    2584 Thread_7140734\n";
        assert_eq!(
            main_thread_from_sample(text),
            "   0: __psynch_mutexwait (in libsystem_kernel.dylib)\n   1: pistachio::chat::layout\n   2: main\n   3: start (in dyld)"
        );
        assert_eq!(main_thread_from_sample(""), "");
    }
}
