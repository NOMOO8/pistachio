//! Crash reports, in `<app dir>/crashes/`; the next start offers to report the newest on
//! GitHub, as an issue the user sees and posts themself (see `window::update_prompt`). Nothing
//! is sent by the app.
//!
//! Every way a run can end without quitting is caught:
//!
//! - a Rust panic: the hook below writes the report at once;
//! - a crash in native code (a graphics driver, a C library) or an abort (out of memory, a stack
//!   overflow): `platform::fatal` writes what it can from the signal or exception, and the next
//!   start makes it a report ([`last_run`]), with the runtime's last words from stderr and, on
//!   macOS, the system's own crash report;
//! - a freeze the user force-quit: [`watchdog`] notes where the main thread was stuck;
//! - a kill with no trace (force-quit, out of power): only the log says so.
//!
//! Every report ends with the log's last lines, when the log is kept.

mod last_run;
mod watchdog;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use updates::CURRENT_VERSION;

const NEW_ISSUE_URL: &str = "https://github.com/seba2390/pistachio/issues/new";
/// Reports kept; older ones are deleted.
const KEEP: usize = 10;
/// GitHub and browsers cut longer addresses.
const MAX_URL: usize = 8000;
/// The longest message the issue quotes.
const MAX_MESSAGE: usize = 1000;
/// A report that was shown and answered ends in this instead of `.txt`.
const HANDLED: &str = ".handled.txt";
/// The log lines a report ends with, at most.
const LOG_LINES: usize = 40;
/// A freeze's message starts with this.
const HANG_PREFIX: &str = "Stopped responding for ";

/// The folder reports are kept in.
pub fn dir() -> Option<PathBuf> {
    pi_sessions::app_dir().map(|dir| dir.join("crashes"))
}

/// Catches every kind of crash from now on (see the module comment), and notes that this run
/// has started. Call once, early. Returns whether stderr now goes to a file (it does unless
/// it is a terminal).
pub fn init() -> bool {
    let Some(dir) = dir() else {
        return false;
    };
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("crash reports are off: {error}");
        return false;
    }
    let pid = std::process::id();
    install_hook(dir.clone());
    platform::fatal::catch(&last_run::native_file(&dir, pid));
    last_run::started(&dir);
    crate::app::logfile::dir().is_some_and(|logs| {
        std::fs::create_dir_all(&logs).is_ok()
            && platform::fatal::stderr_to(&last_run::stderr_file(&logs, pid))
    })
}

/// Reports the runs before this one that ended without quitting and without a panic (see
/// [`last_run`]). Call once the log is set up, before it is written to.
pub fn collect_last_run() {
    if let Some(dir) = dir() {
        last_run::collect(&dir, crate::app::logfile::dir().as_deref());
    }
}

/// Starts noticing freezes (see [`watchdog`]).
pub fn watch(cx: &mut gpui_kit::App) {
    let Some(dir) = dir() else {
        return;
    };
    let pid = std::process::id();
    let stderr = crate::app::logfile::dir().map(|logs| last_run::stderr_file(&logs, pid));
    watchdog::start(cx, last_run::hang_file(&dir, pid), stderr);
}

/// The app quits as it should: this run leaves nothing to report.
pub fn quit() {
    if let Some(dir) = dir() {
        last_run::quit(&dir, crate::app::logfile::dir().as_deref());
    }
}

/// `PISTACHIO_CRASH_TEST` = `panic`, `segfault`, `abort`, `stack-overflow`, `out-of-memory`
/// or `hang` crashes (or freezes) the app on purpose a few seconds after it opens, to try the
/// reports. In every build: it only does what the person who set it asked for.
pub fn crash_test(cx: &mut gpui_kit::App) {
    let Ok(kind) = std::env::var("PISTACHIO_CRASH_TEST") else {
        return;
    };
    log::warn!("PISTACHIO_CRASH_TEST={kind}: crashing on purpose in 3 s");
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_secs(3))
            .await;
        match kind.as_str() {
            "segfault" => platform::fatal::crash_for_test(platform::fatal::TestCrash::Segfault),
            "abort" => std::process::abort(),
            "stack-overflow" => {
                platform::fatal::crash_for_test(platform::fatal::TestCrash::StackOverflow);
            }
            "out-of-memory" => {
                // black_box: an allocation nothing uses may be left out by the compiler.
                let huge: Vec<u8> = std::hint::black_box(Vec::with_capacity(1 << 60));
                log::error!("{} bytes were handed out after all", huge.capacity());
            }
            "hang" => std::thread::sleep(std::time::Duration::from_secs(600)),
            "thread-panic" => {
                let _ = std::thread::Builder::new()
                    .name("crash-test".into())
                    .spawn(|| panic!("a crash on purpose in a thread (PISTACHIO_CRASH_TEST)"));
            }
            _ => panic!("a crash on purpose (PISTACHIO_CRASH_TEST={kind})"),
        }
    })
    .detach();
}

/// The log's last lines, from `logs`, when the log is kept.
fn log_tail(logs: &Path) -> String {
    let text = std::fs::read_to_string(logs.join("pistachio.log")).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

/// Writes a report for every panic from now on, then lets the panic go on as before (the
/// message still reaches stderr).
fn install_hook(dir: PathBuf) {
    let home = dirs::home_dir();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // In a release build the abort that follows must not write a second report.
        platform::fatal::reported();
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_owned());
        let location = info.location().map_or_else(String::new, |at| {
            format!("{}:{}:{}", at.file(), at.line(), at.column())
        });
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let report = Report {
            version: CURRENT_VERSION.to_owned(),
            system: format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            thread,
            location,
            message,
            backtrace,
            log: String::new(),
            path: None,
        }
        .redacted(home.as_deref());
        // A report that can't be written is lost; the panic goes on either way.
        let saved = report.save(&dir);
        // The log says what led up to it, and where the report is.
        log::error!(
            "Pistachio crashed in thread {} at {}: {}{}",
            report.thread,
            report.location,
            report.message.lines().next().unwrap_or_default(),
            saved
                .as_ref()
                .ok()
                .and_then(|path| path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned()))
                .map_or_else(String::new, |name| format!(" (report: crashes/{name})")),
        );
        crate::app::logfile::flush(std::time::Duration::from_millis(500));
        // The log's last lines, the crash's included.
        if let Ok(path) = &saved
            && let Some(logs) = crate::app::logfile::dir()
        {
            let tail = log_tail(&logs);
            if !tail.is_empty()
                && let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path)
            {
                use std::io::Write as _;
                let _ = write!(file, "\nLog:\n{tail}\n");
            }
        }
        previous(info);
    }));
}

/// One panic, as written to its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub version: String,
    /// The system and processor, like `macos (aarch64)`.
    pub system: String,
    /// Seconds since 1970, UTC.
    pub time: u64,
    pub thread: String,
    /// Where it panicked: `file:line:column`.
    pub location: String,
    pub message: String,
    pub backtrace: String,
    /// The log's last lines before it (already free of the home folder and secrets).
    pub log: String,
    /// The file it was read from.
    pub path: Option<PathBuf>,
}

impl Report {
    /// The home folder written as `~`, everywhere: paths say who the user is.
    fn redacted(mut self, home: Option<&Path>) -> Self {
        let Some(home) = home.map(|home| home.to_string_lossy().into_owned()) else {
            return self;
        };
        if home.len() < 2 {
            return self;
        }
        for text in [
            &mut self.location,
            &mut self.message,
            &mut self.backtrace,
            &mut self.log,
        ] {
            *text = text.replace(&home, "~");
        }
        self
    }

    /// Writes the report as a new file in `dir`, and deletes the oldest beyond [`KEEP`].
    fn save(&self, dir: &Path) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{:012}-{}.txt", self.time, std::process::id()));
        std::fs::write(&path, self.to_text())?;
        prune(dir);
        Ok(path)
    }

    /// The report as a person reads it (and as it is saved).
    pub fn to_text(&self) -> String {
        let mut text = format!(
            "Pistachio crash report\nVersion: {}\nSystem: {}\nTime: {}\nThread: {}\n\
             Location: {}\n\nMessage:\n{}\n\nBacktrace:\n{}\n",
            self.version,
            self.system,
            utc(self.time),
            self.thread,
            self.location,
            self.message.trim_end(),
            self.backtrace.trim_end(),
        );
        if !self.log.trim().is_empty() {
            let _ = write!(text, "\nLog:\n{}\n", self.log.trim_end());
        }
        text
    }

    /// The start of the report, as the card shows it: what went wrong, where, and the next few
    /// frames out from there.
    pub fn preview(&self) -> (String, Vec<String>) {
        let headline = self.message.lines().next().unwrap_or_default().to_owned();
        let frames = frames(&self.backtrace);
        let mut lines: Vec<String> = Vec::new();
        let first = if self.location.is_empty() {
            frames.first().cloned()
        } else {
            Some(self.location.clone())
        };
        if let Some(first) = first {
            lines.push(format!("in {}", shorten(&first, 90)));
            let after = frames.iter().skip_while(|frame| **frame != first);
            let rest: Vec<&String> = if frames.contains(&first) {
                after.skip(1).collect()
            } else {
                frames.iter().collect()
            };
            for frame in rest.iter().take(3) {
                lines.push(format!("   {}", shorten(frame, 87)));
            }
            if rest.len() > 3 {
                lines.push("   …".into());
            }
        }
        (headline, lines)
    }

    /// The app froze and was closed, rather than crashed.
    pub fn hung(&self) -> bool {
        self.message.starts_with(HANG_PREFIX)
    }

    /// Reads a report written by [`Self::save`].
    fn parse(text: &str, time: u64) -> Option<Self> {
        let (head, rest) = text.split_once("\n\nMessage:\n")?;
        let (message, rest) = rest.split_once("\n\nBacktrace:\n")?;
        let (backtrace, log) = rest.split_once("\n\nLog:\n").unwrap_or((rest, ""));
        let field = |name: &str| {
            head.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
                .unwrap_or_default()
                .to_owned()
        };
        head.starts_with("Pistachio crash report").then(|| Self {
            version: field("Version"),
            system: field("System"),
            time,
            thread: field("Thread"),
            location: field("Location"),
            message: message.to_owned(),
            backtrace: backtrace.trim_end().to_owned(),
            log: log.trim_end().to_owned(),
            path: None,
        })
    }

    /// The first line of the message, shortened, for a title.
    pub fn summary(&self) -> String {
        shorten(self.message.lines().next().unwrap_or_default(), 80)
    }

    /// The address of a new GitHub issue with this report filled in, at most [`MAX_URL`]
    /// long: frames from the end of the backtrace are left out until it fits. `os` is the
    /// system's version and `installed` how Pistachio was installed, as far as they are known.
    pub fn issue_url(&self, about: &SystemInfo) -> String {
        let frames = frames(&self.backtrace);
        let kind = if self.hung() { "Freeze" } else { "Crash" };
        let title = encode(&format!("{kind}: {}", self.summary()));
        let log: Vec<&str> = self.log.lines().collect();
        let issue = |shown: usize, lines: usize| {
            let log = &log[log.len() - lines..];
            let body = encode(&self.issue_body(&frames, shown, log, about));
            format!("{NEW_ISSUE_URL}?title={title}&labels=bug&body={body}")
        };
        // All the frames with as many log lines as fit; else frames only, as many as fit.
        for lines in [log.len(), 20, 10, 5] {
            let lines = lines.min(log.len());
            let url = issue(frames.len(), lines);
            if url.len() <= MAX_URL {
                return url;
            }
        }
        let url = |shown: usize| issue(shown, 0);
        // The most frames that fit: more frames never make it shorter.
        let (mut fits, mut too_many) = (0, frames.len() + 1);
        if url(frames.len()).len() <= MAX_URL {
            fits = frames.len();
        } else {
            while too_many - fits > 1 {
                let middle = fits + (too_many - fits) / 2;
                if url(middle).len() <= MAX_URL {
                    fits = middle;
                } else {
                    too_many = middle;
                }
            }
        }
        url(fits)
    }

    fn issue_body(
        &self,
        frames: &[String],
        shown: usize,
        log: &[&str],
        about: &SystemInfo,
    ) -> String {
        let what = if self.hung() {
            "stopped responding"
        } else {
            "crashed"
        };
        let mut body = format!(
            "Pistachio {} {what} on {}: {}\n\n**Crash report** (written by Pistachio, which \
             filled in this issue; your home folder is shown as `~`)\n\n",
            self.version,
            about.os,
            self.summary(),
        );
        let _ = writeln!(body, "- Pistachio: {} ({})", self.version, about.installed);
        let _ = writeln!(body, "- System: {}", about.os);
        let _ = writeln!(body, "- Computer: {}", about.computer());
        if let Some(pi) = &about.pi {
            let _ = writeln!(body, "- pi: {pi}");
        }
        let _ = writeln!(body, "- Crashed: {}", utc(self.time));
        let _ = writeln!(body, "- Thread: {}", self.thread);
        let _ = writeln!(body, "- Where: `{}`", self.location);
        let _ = write!(
            body,
            "\nMessage:\n```text\n{}\n```\n",
            shorten(self.message.trim_end(), MAX_MESSAGE)
        );
        if shown > 0 {
            let _ = write!(
                body,
                "\nBacktrace:\n```text\n{}\n```\n",
                frames[..shown].join("\n")
            );
        }
        if !log.is_empty() {
            let _ = write!(
                body,
                "\n<details><summary>The log's last {} lines</summary>\n\n```text\n{}\n```\n\
                 </details>\n",
                log.len(),
                log.join("\n")
            );
        }
        let left_out = frames.len() - shown;
        if left_out > 0 {
            let file = self
                .path
                .as_ref()
                .and_then(|path| path.file_name())
                .map_or_else(String::new, |name| {
                    format!(" (`{}`)", name.to_string_lossy())
                });
            let _ = writeln!(
                body,
                "\n{left_out} more frames are in the full report{file} in \
                 `~/.pi/agent/pistachio/crashes/`."
            );
        }
        let _ = write!(
            body,
            "\n**What were you doing when it {what}?** (optional: it helps, but the report is \
             enough)\n\n"
        );
        body
    }
}

/// The newest report in `dir` that hasn't been shown and answered yet.
pub fn unreported(dir: &Path) -> Option<Report> {
    let mut files = reports(dir);
    files.retain(|path| !path.to_string_lossy().ends_with(HANDLED));
    let path = files.pop()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let time = path
        .file_name()?
        .to_str()?
        .split('-')
        .next()?
        .parse()
        .unwrap_or(0);
    let mut report = Report::parse(&text, time)?;
    report.path = Some(path);
    Some(report)
}

/// The report was shown and answered (reported or dismissed): it isn't offered again. All
/// older unanswered ones are dropped with it, so one crash is offered once.
pub fn mark_handled(report: &Report) {
    let Some(path) = &report.path else {
        return;
    };
    let Some(dir) = path.parent() else {
        return;
    };
    for file in reports(dir) {
        let name = file.to_string_lossy().into_owned();
        if name.ends_with(HANDLED) || file > *path {
            continue;
        }
        let handled = format!("{}{HANDLED}", name.trim_end_matches(".txt"));
        if let Err(error) = std::fs::rename(&file, &handled) {
            log::warn!("could not mark {} as reported: {error}", file.display());
        }
    }
}

/// The report files in `dir`, oldest first (their names start with the time).
pub(super) fn reports(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    Path::new(name).extension().is_some_and(|ext| ext == "txt")
                        && name.starts_with(|c: char| c.is_ascii_digit())
                })
        })
        .collect();
    files.sort();
    files
}

/// Deletes all but the newest [`KEEP`] reports.
fn prune(dir: &Path) {
    let files = reports(dir);
    for old in &files[..files.len().saturating_sub(KEEP)] {
        let _ = std::fs::remove_file(old);
    }
}

/// The frames of a backtrace that say where in Pistachio it happened: the panic machinery,
/// the standard library and this hook are left out. One line each: the function, and its
/// file and line when the build has them.
pub(super) fn frames(backtrace: &str) -> Vec<String> {
    let mut frames: Vec<(String, Option<String>)> = Vec::new();
    for line in backtrace.lines() {
        let line = line.trim();
        if let Some(at) = line.strip_prefix("at ") {
            if let Some((_, place)) = frames.last_mut()
                && place.is_none()
            {
                *place = Some(at.to_owned());
            }
        } else if let Some((number, symbol)) = line.split_once(": ")
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
        {
            frames.push((without_hash(symbol).to_owned(), None));
        }
    }
    // Everything up to the panic machinery is the hook and the backtrace itself.
    let start = frames
        .iter()
        .rposition(|(symbol, _)| {
            ["panicking", "rust_begin_unwind", "begin_panic"]
                .iter()
                .any(|machinery| symbol.contains(machinery))
        })
        .map_or(0, |at| at + 1);
    // A crash in native code: the signal handler, then the system's trampoline into it (which
    // a backtrace may name after whatever function is nearest), then where it happened.
    let start = frames
        .iter()
        .rposition(|(symbol, _)| symbol.starts_with("platform::fatal::imp::handler"))
        .map_or(start, |at| start.max(at + 2));
    frames
        .into_iter()
        .skip(start)
        .filter(|(symbol, place)| {
            let in_std = place
                .as_deref()
                .is_some_and(|place| place.starts_with("/rustc/"));
            !is_noise(symbol) && !in_std
        })
        .map(|(symbol, place)| match place {
            Some(place) => format!("{symbol} ({place})"),
            None => symbol,
        })
        .collect()
}

/// `foo::bar::h0123456789abcdef` without its hash.
pub(super) fn without_hash(symbol: &str) -> &str {
    match symbol.rsplit_once("::h") {
        Some((name, hash)) if hash.len() == 16 && hash.chars().all(|c| c.is_ascii_hexdigit()) => {
            name
        }
        _ => symbol,
    }
}

fn is_noise(symbol: &str) -> bool {
    const NOISE: [&str; 19] = [
        "std::",
        "core::",
        "alloc::",
        "<std::",
        "<core::",
        "<alloc::",
        "backtrace::",
        "rust_begin_unwind",
        "__rust",
        "pistachio::app::crash::",
        "<unknown>",
        "__pthread",
        "pthread_kill",
        "platform::fatal::",
        "_sigtramp",
        "__sigtramp",
        "__restore_rt",
        "__GI_",
        "?? (lib",
    ];
    NOISE.iter().any(|noise| symbol.starts_with(noise))
        || matches!(
            symbol,
            "_start"
                | "start"
                | "main"
                | "__libc_start_main"
                | "start_thread"
                | "clone"
                | "clone3"
                | "abort"
                | "raise"
                | "gsignal"
        )
}

/// At most `max` characters, with `…` when cut.
fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// Percent-encoding for a query parameter: everything but letters, digits and `-_.~`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `2026-11-30 14:05:09 UTC`.
fn utc(seconds: u64) -> String {
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Days since 1970-01-01 as a date (Howard Hinnant's algorithm).
pub(crate) fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// What a report says about the computer, beyond Pistachio's version.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemInfo {
    /// Like `macOS 26.6.2 (25G83)` or `Ubuntu 24.04.1 LTS, Linux 6.8.0-49-generic`.
    pub os: String,
    /// Like `MacBookPro18,3`.
    pub model: Option<String>,
    /// Like `Apple M1 Pro`.
    pub processor: Option<String>,
    /// Bytes.
    pub memory: Option<u64>,
    /// How Pistachio was installed.
    pub installed: String,
    /// What `pi --version` says.
    pub pi: Option<String>,
}

impl SystemInfo {
    /// Reads it all but pi's version (the caller asks pi). Runs small system tools: call it
    /// off the main thread.
    pub fn read(pi: Option<String>) -> Self {
        Self {
            os: os_name(),
            model: model(),
            processor: processor(),
            memory: memory(),
            installed: installed(),
            pi,
        }
    }

    /// The model, processor, architecture and memory, in one line.
    pub fn computer(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        parts.extend(self.model.clone());
        parts.push(match &self.processor {
            Some(processor) => format!("{processor} ({})", std::env::consts::ARCH),
            None => std::env::consts::ARCH.to_owned(),
        });
        if let Some(bytes) = self.memory {
            #[allow(clippy::cast_precision_loss)]
            let gigabytes = bytes as f64 / f64::from(1u32 << 30);
            parts.push(format!("{gigabytes:.0} GB memory"));
        }
        parts.join(", ")
    }
}

/// The output of a short command, trimmed, if it ran and said something.
#[cfg(any(target_os = "macos", windows))]
fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = platform::command(program).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// The system's name, version and build.
fn os_name() -> String {
    #[cfg(target_os = "macos")]
    {
        let version = os_version().unwrap_or_default();
        match output("sw_vers", &["-buildVersion"]) {
            Some(build) => format!("macOS {version} ({build})"),
            None => format!("macOS {version}"),
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let name = os_version().unwrap_or_else(|| "Linux".into());
        match std::fs::read_to_string("/proc/sys/kernel/osrelease") {
            Ok(kernel) => format!("{name}, Linux {}", kernel.trim()),
            Err(_) => name,
        }
    }
    #[cfg(windows)]
    {
        output("cmd", &["/c", "ver"]).unwrap_or_else(|| "Windows".into())
    }
}

fn model() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        output("sysctl", &["-n", "hw.model"])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let read = |name: &str| {
            std::fs::read_to_string(format!("/sys/devices/virtual/dmi/id/{name}"))
                .ok()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty() && !text.contains("To be filled"))
        };
        match (read("sys_vendor"), read("product_name")) {
            (Some(vendor), Some(product)) => Some(format!("{vendor} {product}")),
            (vendor, product) => product.or(vendor),
        }
    }
    #[cfg(windows)]
    {
        None
    }
}

fn processor() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        output("sysctl", &["-n", "machdep.cpu.brand_string"])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let info = std::fs::read_to_string("/proc/cpuinfo").ok()?;
        info.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "model name").then(|| value.trim().to_owned())
        })
    }
    #[cfg(windows)]
    {
        platform::windows::processor_name()
    }
}

fn memory() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        output("sysctl", &["-n", "hw.memsize"])?.parse().ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kilobytes: u64 = info
            .lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))?
            .trim()
            .trim_end_matches("kB")
            .trim()
            .parse()
            .ok()?;
        Some(kilobytes * 1024)
    }
    #[cfg(windows)]
    {
        platform::windows::total_memory()
    }
}

/// The system's version, for a report: `sw_vers` on macOS, `/etc/os-release` on Linux.
pub fn os_version() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()?;
        let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (!version.is_empty()).then_some(version)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let release = std::fs::read_to_string("/etc/os-release").ok()?;
        release.lines().find_map(|line| {
            let name = line.strip_prefix("PRETTY_NAME=")?;
            Some(name.trim_matches('"').to_owned())
        })
    }
    #[cfg(windows)]
    {
        None
    }
}

/// How this copy was installed, for a report.
pub fn installed() -> String {
    use updates::install::Install;
    match updates::install::detect() {
        Ok(Install::MacApp { brew: Some(_), .. }) => "Homebrew".into(),
        Ok(Install::MacApp { brew: None, .. }) => "app bundle".into(),
        Ok(Install::Deb) => ".deb package".into(),
        Ok(Install::Rpm) => ".rpm package".into(),
        Ok(Install::LinuxBinary {
            install_script: true,
            ..
        }) => "tarball (install.sh)".into(),
        Ok(Install::LinuxBinary { .. }) => "binary".into(),
        Ok(Install::Windows { .. }) => "Windows".into(),
        Err(why) if cfg!(debug_assertions) => format!("development build ({why})"),
        Err(_) => "unknown".into(),
    }
}

/// In debug builds, `PISTACHIO_OPEN=crash` panics on purpose, to try the report.
pub fn crash_on_purpose() {
    #[cfg(debug_assertions)]
    panic!("a crash on purpose (PISTACHIO_OPEN=crash)");
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKTRACE: &str = "   0: std::backtrace_rs::backtrace::libunwind::trace
             at /rustc/abc/library/std/src/../../backtrace/src/backtrace/libunwind.rs:117:9
   1: std::backtrace::Backtrace::force_capture
   2: pistachio::app::crash::install_hook::{{closure}}
             at /Users/me/pistachio/crates/app/src/crash.rs:50:25
   3: std::panicking::rust_panic_with_hook
   4: core::panicking::panic_fmt
   5: pistachio::pi::session::PiSession::submit::h0123456789abcdef
             at /Users/me/pistachio/crates/app/src/chat/session.rs:812:13
   6: <gpui::app::App as gpui::AppContext>::update
   7: main
   8: __libc_start_main";

    fn sample() -> Report {
        Report {
            version: "0.6.5".into(),
            system: "macos (aarch64)".into(),
            time: 1_796_000_000,
            thread: "main".into(),
            location: "/Users/me/pistachio/crates/app/src/chat/session.rs:812:13".into(),
            message: "index out of bounds in /Users/me/notes.md".into(),
            backtrace: BACKTRACE.into(),
            log: String::new(),
            path: None,
        }
    }

    fn decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'%' {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap();
                out.push(u8::from_str_radix(hex, 16).unwrap());
                at += 3;
            } else {
                out.push(bytes[at]);
                at += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn the_home_folder_becomes_a_tilde() {
        let report = sample().redacted(Some(Path::new("/Users/me")));
        let text = report.to_text();
        assert!(!text.contains("/Users/me"), "{text}");
        assert!(text.contains("~/pistachio/crates/app/src/chat/session.rs:812:13"));
        assert!(text.contains("index out of bounds in ~/notes.md"));
        // No home folder known, or one too short to be one: nothing changes.
        assert_eq!(sample().redacted(None), sample());
        assert_eq!(sample().redacted(Some(Path::new("/"))), sample());
    }

    #[test]
    fn the_backtrace_keeps_the_frames_that_matter() {
        assert_eq!(
            frames(BACKTRACE),
            [
                "pistachio::pi::session::PiSession::submit \
                 (/Users/me/pistachio/crates/app/src/chat/session.rs:812:13)",
                "<gpui::app::App as gpui::AppContext>::update",
            ]
        );
        assert_eq!(frames(""), Vec::<String>::new());
    }

    /// Newer compilers name frames shortly (`{closure#0}`), without their crate: the hook's own
    /// frames are found by where the panic machinery ends.
    #[test]
    fn short_frame_names_drop_the_hook_too() {
        let backtrace = "   2: <std::backtrace::Backtrace>::create
             at /rustc/0ef1/library/std/src/backtrace.rs:331:13
   3: {closure#0}
             at ./crates/app/src/crash.rs:51:25
   5: std::panicking::panic_with_hook
             at /rustc/0ef1/library/std/src/panicking.rs:819:13
   8: __rustc::rust_begin_unwind
             at /rustc/0ef1/library/std/src/panicking.rs:676:5
   9: core::panicking::panic_fmt
  10: crash_on_purpose
             at ./crates/app/src/crash.rs:456:5
  11: open_panels
             at ./crates/app/src/window.rs:534:28
  30: call_once<(&mut gpui::app::App), dyn core::ops::function::FnOnce<(&mut gpui::app::App), Output=()>, alloc::alloc::Global>
             at /rustc/0ef1/library/alloc/src/boxed.rs:2206:9
  42: <unknown>";
        assert_eq!(
            frames(backtrace),
            [
                "crash_on_purpose (./crates/app/src/crash.rs:456:5)",
                "open_panels (./crates/app/src/window.rs:534:28)",
            ]
        );
    }

    #[test]
    fn a_native_crash_starts_after_the_signal_handler() {
        let backtrace = "   0: <std::backtrace::Backtrace>::create
   1: platform::fatal::append_backtrace
   2: platform::fatal::imp::handler
   3: __os_semaphore_wait
   4: pistachio::chat::render
   5: main";
        assert_eq!(frames(backtrace), ["pistachio::chat::render"]);
    }

    #[test]
    fn the_issue_is_filled_in() {
        let url = sample()
            .redacted(Some(Path::new("/Users/me")))
            .issue_url(&SystemInfo {
                os: "macOS 26.1 (25B78)".into(),
                model: Some("MacBookPro18,3".into()),
                processor: Some("Apple M1 Pro".into()),
                memory: Some(32 << 30),
                installed: "Homebrew".into(),
                pi: Some("0.70.2".into()),
            });
        let query = url.strip_prefix(NEW_ISSUE_URL).unwrap();
        let (title, body) = query
            .strip_prefix("?title=")
            .unwrap()
            .split_once("&labels=bug&body=")
            .unwrap();
        assert_eq!(decode(title), "Crash: index out of bounds in ~/notes.md");
        let body = decode(body);
        for expected in [
            "Pistachio 0.6.5 crashed on macOS 26.1 (25B78): index out of bounds",
            "**What were you doing when it crashed?** (optional",
            "- Pistachio: 0.6.5 (Homebrew)",
            "- System: macOS 26.1 (25B78)",
            "- pi: 0.70.2",
            "- Computer: MacBookPro18,3, Apple M1 Pro (",
            "32 GB memory",
            "- Crashed: ",
            "- Where: `~/pistachio/crates/app/src/chat/session.rs:812:13`",
            "PiSession::submit",
        ] {
            assert!(body.contains(expected), "{expected} in {body}");
        }
        assert!(!body.contains("/Users/me"));
        assert!(!body.contains("more frames"));
    }

    #[test]
    fn a_long_backtrace_is_cut_to_fit_the_address() {
        let mut backtrace = String::new();
        for at in 0..2000 {
            let _ = writeln!(
                backtrace,
                "{at:4}: pistachio::deep::frame_number_{at}\n      at src/deep.rs:{at}:1"
            );
        }
        let long = Report {
            backtrace,
            message: "x".repeat(5000),
            path: Some(PathBuf::from("/tmp/000001796000-42.txt")),
            ..sample()
        };
        let url = long.issue_url(&SystemInfo::default());
        assert!(url.len() <= MAX_URL, "{}", url.len());
        let body = decode(url.split_once("&body=").unwrap().1);
        assert!(body.contains("frame_number_0 "), "the first frames stay");
        assert!(body.contains("more frames are in the full report (`000001796000-42.txt`)"));
        assert!(body.contains(&format!("{}…", "x".repeat(MAX_MESSAGE))));
    }

    #[test]
    fn reports_are_saved_offered_once_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unreported(dir.path()), None);
        for at in 0..12 {
            Report {
                time: 1_000 + at,
                ..sample()
            }
            .save(dir.path())
            .unwrap();
        }
        assert_eq!(reports(dir.path()).len(), KEEP);
        let newest = unreported(dir.path()).unwrap();
        assert_eq!(newest.time, 1_011);
        assert_eq!(newest.message, sample().message);
        assert_eq!(newest.backtrace, BACKTRACE);
        assert_eq!(newest.location, sample().location);
        mark_handled(&newest);
        assert_eq!(unreported(dir.path()), None, "older ones go with it");
        // A new crash is offered again.
        Report {
            time: 2_000,
            ..sample()
        }
        .save(dir.path())
        .unwrap();
        assert_eq!(unreported(dir.path()).unwrap().time, 2_000);
    }

    #[test]
    fn times_read_as_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(1_796_046_309), "2026-11-30 13:45:09 UTC");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00 UTC");
    }

    #[test]
    fn encoding_keeps_only_safe_characters() {
        assert_eq!(encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
        assert_eq!(shorten("abcdef", 3), "abc…");
        assert_eq!(shorten("ab", 3), "ab");
    }
}
