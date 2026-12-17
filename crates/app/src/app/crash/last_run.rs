//! Runs that ended without quitting. Each run leaves `run-<pid>.txt` in the crash folder, and
//! takes it away when it quits. A file whose process is gone means the run ended some other
//! way; the next start turns what that run left into a report:
//!
//! - `native-<pid>.txt`: a fatal signal or exception (see `platform::fatal`);
//! - `hang-<pid>.txt`: the window had stopped responding (see [`super::watchdog`]), and the
//!   run was then force-quit;
//! - `logs/stderr-<pid>.log`: what the Rust runtime or a native library said last, such as
//!   "has overflowed its stack" or "memory allocation of … bytes failed";
//! - on macOS, the system's own crash report (`~/Library/Logs/DiagnosticReports`), for a
//!   crash no handler saw (killed for its code signature or its memory, say).
//!
//! A run that left none of these was force-quit, killed or the computer stopped: the log says
//! so, and nothing is offered.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use updates::CURRENT_VERSION;

use super::Report;

/// Lines of stderr that say why a process ended.
const FATAL_LINES: &[&str] = &[
    "fatal runtime error",
    "has overflowed its stack",
    "memory allocation of",
    "panicked at",
    "Assertion failed",
    "assertion failed",
    "terminating due to uncaught exception",
    "terminate called",
    "Segmentation fault",
    "Illegal instruction",
    "out of memory",
];

pub(super) fn run_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("run-{pid}.txt"))
}

pub(super) fn native_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("native-{pid}.txt"))
}

pub(super) fn hang_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("hang-{pid}.txt"))
}

pub(super) fn stderr_file(logs: &Path, pid: u32) -> PathBuf {
    logs.join(format!("stderr-{pid}.log"))
}

/// This run has started: `run-<pid>.txt` holds when, and the version.
pub(super) fn started(dir: &Path) {
    let text = format!("{} {CURRENT_VERSION}\n", now());
    if let Err(error) = std::fs::write(run_file(dir, std::process::id()), text) {
        log::warn!("could not note that Pistachio is running: {error}");
    }
}

/// This run quits as it should: nothing of it is left to report.
pub(super) fn quit(dir: &Path, logs: Option<&Path>) {
    remove_all(dir, logs, std::process::id());
}

fn remove_all(dir: &Path, logs: Option<&Path>, pid: u32) {
    let mut files = vec![
        run_file(dir, pid),
        native_file(dir, pid),
        hang_file(dir, pid),
    ];
    files.extend(logs.map(|logs| stderr_file(logs, pid)));
    for file in files {
        let _ = std::fs::remove_file(file);
    }
}

/// Every earlier run that ended without quitting: a report for each that left a sign of what
/// happened, a line in the log for the others. `logs` is the log folder (its stderr files, and
/// the log's last lines for the report).
pub(super) fn collect(dir: &Path, logs: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let own = std::process::id();
    let runs: Vec<(u32, String)> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let pid = name
                .strip_prefix("run-")?
                .strip_suffix(".txt")?
                .parse()
                .ok()?;
            let text = std::fs::read_to_string(entry.path()).ok()?;
            Some((pid, text))
        })
        .filter(|(pid, _)| *pid != own && !platform::fatal::is_running(*pid))
        .collect();
    for (pid, text) in runs {
        let mut fields = text.split_whitespace();
        let started: u64 = fields.next().and_then(|t| t.parse().ok()).unwrap_or(0);
        let version = fields.next().unwrap_or(CURRENT_VERSION).to_owned();
        if super::reports(dir)
            .iter()
            .any(|report| is_from(report, pid, started))
        {
            // The panic hook reported it already.
        } else if let Some(report) = evidence(dir, logs, pid, started, version) {
            match report.save(dir) {
                Ok(path) => log::error!(
                    "the last run ended in a crash: {} (report: crashes/{})",
                    report.summary(),
                    path.file_name()
                        .map_or_default(|name| name.to_string_lossy().into_owned())
                ),
                Err(error) => log::error!(
                    "the last run ended in a crash ({}); the report could not be saved: {error}",
                    report.summary()
                ),
            }
        } else {
            log::warn!(
                "the last run (process {pid}) ended without quitting and left no sign of a \
                 crash: it was force-quit or killed, or the computer stopped"
            );
        }
        remove_all(dir, logs, pid);
    }
}

/// A report the panic hook wrote for this run: `<time>-<pid>.txt`, from after it started.
fn is_from(report: &Path, pid: u32, started: u64) -> bool {
    let Some(name) = report.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some((time, rest)) = name.split_once('-') else {
        return false;
    };
    rest.strip_suffix(".txt")
        .or_else(|| rest.strip_suffix(super::HANDLED))
        .is_some_and(|rest| rest == pid.to_string())
        && time.parse::<u64>().is_ok_and(|time| time >= started)
}

/// What the run left, as a report, if it left anything.
fn evidence(
    dir: &Path,
    logs: Option<&Path>,
    pid: u32,
    started: u64,
    version: String,
) -> Option<Report> {
    let native = std::fs::read_to_string(native_file(dir, pid)).ok();
    let hang = std::fs::read_to_string(hang_file(dir, pid)).ok();
    let stderr = logs
        .and_then(|logs| std::fs::read_to_string(stderr_file(logs, pid)).ok())
        .map_or_default(|text| fatal_lines(&text));
    let system_report = system_report(started, pid);
    let home = dirs::home_dir();
    let base = Report {
        version,
        system: format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
        time: modified(&native_file(dir, pid))
            .or_else(|| modified(&hang_file(dir, pid)))
            .unwrap_or_else(now),
        thread: String::new(),
        location: String::new(),
        message: String::new(),
        backtrace: String::new(),
        log: logs.map_or_default(super::log_tail),
        path: None,
    };
    let report = if let Some(native) = native {
        let native = Native::parse(&native);
        let mut message = stderr.clone();
        message.push(match &native.address {
            Some(address) => format!("Ended by {} at {address}", native.signal),
            None => format!("Ended by {}", native.signal),
        });
        if let Some(system) = &system_report {
            message.push(format!("macOS: {}", system.exception));
        }
        let location = super::frames(&native.backtrace)
            .into_iter()
            .next()
            .unwrap_or_else(|| native.signal.clone());
        Report {
            thread: native.thread,
            location,
            message: message.join("\n"),
            backtrace: native.backtrace,
            ..base
        }
    } else if let Some(hang) = hang {
        let seconds = hang
            .lines()
            .find_map(|line| line.strip_prefix("Seconds: "))
            .unwrap_or("?")
            .to_owned();
        let backtrace = hang
            .split_once("\nMain thread:\n")
            .map_or_default(|(_, frames)| frames.trim_end().to_owned());
        // Where in Pistachio: the system's own frames (a wait, a sleep) are innermost.
        let frames = super::frames(&backtrace);
        let location = frames
            .iter()
            .find(|frame| !frame.contains(" (in "))
            .or(frames.first())
            .cloned()
            .unwrap_or_default();
        Report {
            thread: "main".into(),
            location,
            message: format!("{}{seconds} s and was closed", super::HANG_PREFIX),
            backtrace,
            ..base
        }
    } else if let Some(system) = system_report {
        let mut message = stderr.clone();
        message.push(format!("Ended by {}", system.exception));
        Report {
            thread: system.thread,
            location: super::frames(&system.backtrace)
                .into_iter()
                .next()
                .unwrap_or_default(),
            message: message.join("\n"),
            backtrace: system.backtrace,
            ..base
        }
    } else if !stderr.is_empty() {
        Report {
            message: stderr.join("\n"),
            ..base
        }
    } else {
        return None;
    };
    Some(report.redacted(home.as_deref()))
}

/// The lines of stderr that say why the process ended, the last few.
fn fatal_lines(text: &str) -> Vec<String> {
    let lines: Vec<String> = text
        .lines()
        .filter(|line| FATAL_LINES.iter().any(|fatal| line.contains(fatal)))
        .map(|line| line.trim().to_owned())
        .collect();
    lines[lines.len().saturating_sub(3)..].to_vec()
}

/// What `platform::fatal` wrote.
#[derive(Debug, Default, PartialEq, Eq)]
struct Native {
    signal: String,
    address: Option<String>,
    thread: String,
    /// In the form of a Rust backtrace: the Rust one when it could be taken, else the raw
    /// frames, one `N: function` line each.
    backtrace: String,
}

impl Native {
    fn parse(text: &str) -> Self {
        let field = |name: &str| {
            text.lines()
                .take_while(|line| !line.is_empty())
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
                .map(str::to_owned)
        };
        let (raw, rust) = match text.split_once("\nBacktrace:\n") {
            Some((raw, rust)) => (raw, Some(rust)),
            None => (text, None),
        };
        let backtrace = match rust {
            Some(rust) if rust.trim().lines().count() > 2 => rust.trim_end().to_owned(),
            _ => raw
                .split_once("Frames:\n")
                .map_or_default(|(_, frames)| raw_frames(frames)),
        };
        Self {
            signal: field("Signal").unwrap_or_else(|| "a fatal signal".into()),
            address: field("Address"),
            thread: field("Thread").unwrap_or_else(|| "unnamed".into()),
            backtrace,
        }
    }
}

/// `backtrace_symbols_fd`'s lines as `N: function` lines. macOS writes
/// `3   pistachio   0x0000000104a1b2c4 _ZN9pistachio3foo17h…E + 52`, glibc
/// `/usr/bin/pistachio(_ZN9pistachio3foo17h…E+0x34) [0x55d0c…]`.
fn raw_frames(text: &str) -> String {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let symbol = if let Some((_, rest)) = line.split_once('(') {
                let inside = rest.split_once(')').map_or(rest, |(inside, _)| inside);
                let name = inside.split_once('+').map_or(inside, |(name, _)| name);
                if name.is_empty() {
                    format!(
                        "?? ({})",
                        line.split_once('(').map_or("", |(module, _)| module)
                    )
                } else {
                    name.to_owned()
                }
            } else {
                let mut words = line.split_whitespace();
                let module = words.nth(1)?;
                let _address = words.next()?;
                let name: Vec<&str> = words.take_while(|word| *word != "+").collect();
                if name.is_empty() || name[0].starts_with("0x") {
                    format!("?? ({module})")
                } else {
                    name.join(" ")
                }
            };
            Some(format!("{:#}", rustc_demangle::demangle(&symbol)))
        })
        .enumerate()
        .map(|(at, symbol)| format!("{at:4}: {symbol}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The system's own report of this run's crash (macOS): the newest for process `pid` since
/// `started`.
struct SystemReport {
    /// Like `EXC_BAD_ACCESS (SIGSEGV)`.
    exception: String,
    thread: String,
    backtrace: String,
}

#[cfg(target_os = "macos")]
fn system_report(started: u64, pid: u32) -> Option<SystemReport> {
    let dir = dirs::home_dir()?.join("Library/Logs/DiagnosticReports");
    let mut candidates: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            name.starts_with("pistachio")
                && Path::new(&name).extension().is_some_and(|ext| ext == "ips")
        })
        .filter_map(|entry| {
            let time = modified(&entry.path())?;
            (time + 5 >= started).then_some((time, entry.path()))
        })
        .collect();
    candidates.sort();
    // A line of JSON about the report, then the report: the newest of this process.
    let report: serde_json::Value = candidates.iter().rev().find_map(|(_, path)| {
        let text = std::fs::read_to_string(path).ok()?;
        let (_, body) = text.split_once('\n')?;
        let report: serde_json::Value = serde_json::from_str(body).ok()?;
        (report["pid"].as_u64() == Some(u64::from(pid))).then_some(report)
    })?;
    let exception = &report["exception"];
    let mut summary = exception["type"].as_str().unwrap_or("a crash").to_owned();
    if let Some(signal) = exception["signal"].as_str() {
        summary = format!("{summary} ({signal})");
    }
    if let Some(why) = report["termination"]["indicator"].as_str() {
        summary = format!("{summary}: {why}");
    }
    let faulting = usize::try_from(report["faultingThread"].as_u64().unwrap_or(0)).unwrap_or(0);
    let thread = &report["threads"][faulting];
    let images = report["usedImages"].as_array();
    let frames = thread["frames"].as_array().map_or_default(|frames| {
        frames
            .iter()
            .enumerate()
            .map(|(at, frame)| {
                let symbol = frame["symbol"].as_str().map_or_else(
                    || {
                        let image = frame["imageIndex"]
                            .as_u64()
                            .and_then(|index| images?.get(usize::try_from(index).ok()?))
                            .and_then(|image| image["name"].as_str())
                            .unwrap_or("?");
                        format!("?? ({image})")
                    },
                    |symbol| format!("{:#}", rustc_demangle::demangle(symbol)),
                );
                format!("{at:4}: {symbol}")
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Some(SystemReport {
        exception: summary,
        thread: thread["name"]
            .as_str()
            .or_else(|| thread["queue"].as_str())
            .unwrap_or(if faulting == 0 { "main" } else { "unnamed" })
            .to_owned(),
        backtrace: frames,
    })
}

#[cfg(not(target_os = "macos"))]
fn system_report(_: u64, _: u32) -> Option<SystemReport> {
    None
}

fn modified(path: &Path) -> Option<u64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_signal_handler_wrote_on_macos() {
        let text = "Signal: SIGSEGV (bad memory access)\nAddress: 0x0000000000000000\n\
                    Thread: main\n\nFrames:\n\
                    0   pistachio                           0x0000000104a1b2c4 _ZN8platform5fatal3imp7handler17h0123456789abcdefE + 52\n\
                    1   libsystem_platform.dylib            0x000000018f5d6584 _sigtramp + 56\n\
                    2   pistachio                           0x0000000104a1c000 _ZN9pistachio4chat6render17h0123456789abcdefE + 12\n\
                    3   pistachio                           0x0000000104a1c100 0x104a1c100 + 0\n";
        let native = Native::parse(text);
        assert_eq!(native.signal, "SIGSEGV (bad memory access)");
        assert_eq!(native.address.as_deref(), Some("0x0000000000000000"));
        assert_eq!(native.thread, "main");
        assert_eq!(
            super::super::frames(&native.backtrace),
            ["pistachio::chat::render", "?? (pistachio)"]
        );
    }

    #[test]
    fn reads_glibc_frames() {
        let frames = raw_frames(
            "/usr/bin/pistachio(_ZN9pistachio3app4open17h0123456789abcdefE+0x34) [0x55d0c0]\n\
             /usr/bin/pistachio(+0x1234) [0x55d0d0]\n",
        );
        assert_eq!(
            frames,
            "   0: pistachio::app::open\n   1: ?? (/usr/bin/pistachio)"
        );
    }

    #[test]
    fn prefers_the_rust_backtrace() {
        let text = "Signal: SIGABRT (aborted)\nThread: pi-reader\n\nFrames:\n\
                    0   pistachio   0x1 _ZN3foo3barE + 1\n\nBacktrace:\n\
                       0: std::backtrace::Backtrace::force_capture\n\
                       1: platform::fatal::append_backtrace\n\
                       2: pistachio::pi::reader::run\n";
        let native = Native::parse(text);
        assert_eq!(native.address, None);
        assert_eq!(native.thread, "pi-reader");
        assert_eq!(
            super::super::frames(&native.backtrace),
            ["pistachio::pi::reader::run"]
        );
    }

    #[test]
    fn keeps_the_lines_that_say_why_it_ended() {
        let text = "warning: something\nthread 'main' has overflowed its stack\n\
                    fatal runtime error: stack overflow, aborting\n";
        assert_eq!(
            fatal_lines(text),
            [
                "thread 'main' has overflowed its stack",
                "fatal runtime error: stack overflow, aborting"
            ]
        );
    }

    #[test]
    fn a_run_that_left_nothing_is_only_logged_and_a_crash_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        // A process that has ended: one that never ran (ids this high aren't handed out).
        let gone = 999_999_999;
        std::fs::write(run_file(dir.path(), gone), "100 0.8.4\n").unwrap();
        collect(dir.path(), None);
        assert_eq!(super::super::reports(dir.path()), [] as [PathBuf; 0]);
        assert!(!run_file(dir.path(), gone).exists());

        std::fs::write(run_file(dir.path(), gone), "100 0.8.4\n").unwrap();
        std::fs::write(
            native_file(dir.path(), gone),
            "Signal: SIGBUS (bad memory access)\nAddress: 0x10\nThread: main\n\nFrames:\n\
             0   pistachio   0x1 _ZN9pistachio4draw17h0123456789abcdefE + 1\n",
        )
        .unwrap();
        collect(dir.path(), None);
        let report = super::super::unreported(dir.path()).unwrap();
        assert_eq!(report.version, "0.8.4");
        assert_eq!(report.thread, "main");
        assert_eq!(report.location, "pistachio::draw");
        assert!(
            report
                .message
                .ends_with("Ended by SIGBUS (bad memory access) at 0x10")
        );
        assert!(!native_file(dir.path(), gone).exists());
    }

    #[test]
    fn a_hang_that_was_force_quit_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let gone = 999_999_998;
        std::fs::write(run_file(dir.path(), gone), "100 0.8.4\n").unwrap();
        std::fs::write(
            hang_file(dir.path(), gone),
            "Seconds: 42\n\nMain thread:\n   0: pistachio::chat::layout\n   1: main\n",
        )
        .unwrap();
        collect(dir.path(), None);
        let report = super::super::unreported(dir.path()).unwrap();
        assert!(report.hung());
        assert_eq!(report.message, "Stopped responding for 42 s and was closed");
        assert_eq!(report.location, "pistachio::chat::layout");
    }
}
