//! The log file: what Pistachio did and what went wrong, kept on this computer so a problem can
//! be looked into afterwards (`<app dir>/logs/pistachio.log`).
//!
//! It holds events and errors only: pi starting and stopping (with what it last wrote to
//! stderr), SSH connections coming and going, failures. Never messages, prompts or the contents
//! of files. The home folder is written as `~` and things that look like keys or passwords are
//! hidden. Nothing sends it anywhere: a user who wants help shares it themself. Settings →
//! General turns it off, which also deletes it.
//!
//! Logging never waits on the disk: a line is formatted where it is logged and handed to a
//! writer thread through a bounded queue (dropped, and counted, when the queue is full). The file
//! is flushed whenever the queue runs empty, so a crash loses at most the last burst. It is
//! capped: past [`MAX_BYTES`] it becomes `pistachio.1.log` (replacing the one before) and a new
//! one starts.
//!
//! The same lines still go to stderr as before (`RUST_LOG` chooses which); the file keeps
//! warnings and errors from everything, and also information from Pistachio's own crates.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter, Log, Metadata, Record};

/// The current file, in [`dir`].
const FILE: &str = "pistachio.log";
/// The one before, kept when the current file grew past [`MAX_BYTES`].
const OLD_FILE: &str = "pistachio.1.log";
/// A file's size limit: both together stay under twice this.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Lines waiting for the writer thread; more are dropped.
const QUEUE: usize = 1024;
/// Lines kept from before the setting is known (startup), at most.
const PENDING_MAX: usize = 256;
/// The writer thread's name (a panic there must not wait for it).
const THREAD: &str = "pistachio-log";

/// Pistachio's own crates (log targets start with their names): their information is kept as
/// well as their warnings.
const OWN_CRATES: &[&str] = &[
    "pistachio",
    "deepsearch",
    "documents",
    "local_models",
    "pi_config",
    "pi_install",
    "pi_rpc",
    "pi_sessions",
    "platform",
    "python_env",
    "python_tool",
    "remote",
    "sandbox",
    "searxng",
    "term",
    "titles",
    "transcript",
    "workspace",
];

/// The folder the log files are in.
pub fn dir() -> Option<PathBuf> {
    pi_sessions::app_dir().map(|dir| dir.join("logs"))
}

/// The current log file.
pub fn path() -> Option<PathBuf> {
    dir().map(|dir| dir.join(FILE))
}

enum Message {
    Line(Line),
    /// Whether to keep the file (the setting); `false` also deletes it.
    Keep(bool),
    /// Write everything out, then answer.
    Flush(SyncSender<()>),
}

/// One log record, formatted.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    time: String,
    /// Level, target and message: two in a row that are the same are written once.
    body: String,
}

static SENDER: OnceLock<SyncSender<Message>> = OnceLock::new();
/// Whether lines are kept: until the setting is known they are (held back, see
/// [`PENDING_MAX`]); off, records skip the file without being formatted.
static KEEP: AtomicBool = AtomicBool::new(true);
/// Lines dropped because the queue was full, not yet noted in the file.
static DROPPED: AtomicUsize = AtomicUsize::new(0);

/// Installs the logger: stderr as before (`RUST_LOG`, `warn,pistachio=info` by default) and the
/// file. Lines are held back until [`set_enabled`] says whether to keep the file. Call once,
/// early. `stderr_is_file`: stderr goes to the crash module's file rather than a terminal, so
/// log lines skip it (unless `RUST_LOG` asks for them): the log file has them.
pub fn init(stderr_is_file: bool) {
    let default = if stderr_is_file {
        "off"
    } else {
        "warn,pistachio=info"
    };
    let stderr =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default))
            .build();
    let stderr_level = stderr.filter();
    let home = dirs::home_dir()
        .map(|home| home.to_string_lossy().into_owned())
        .filter(|home| home.len() >= 2);
    let file = dir().and_then(|dir| {
        let (sender, receiver) = mpsc::sync_channel(QUEUE);
        std::thread::Builder::new()
            .name(THREAD.into())
            .spawn(move || Writer::new(dir).run(&receiver))
            .ok()?;
        let _ = SENDER.set(sender.clone());
        Some(sender)
    });
    if file.is_none() {
        KEEP.store(false, Ordering::Relaxed);
    }
    let max = if file.is_some() {
        stderr_level.max(LevelFilter::Info)
    } else {
        stderr_level
    };
    if log::set_boxed_logger(Box::new(Logger { stderr, file, home })).is_ok() {
        log::set_max_level(max);
    }
}

/// Keeps the log file, or stops and deletes it (Settings → General).
pub fn set_enabled(keep: bool) {
    KEEP.store(keep, Ordering::Relaxed);
    if let Some(sender) = SENDER.get() {
        // Not the bounded `try_send`: this must arrive. It waits only while the queue is full.
        let _ = sender.send(Message::Keep(keep));
    }
}

/// Writes out what is queued, waiting at most `timeout` (before a crash or quitting).
pub fn flush(timeout: Duration) {
    let Some(sender) = SENDER.get() else { return };
    if std::thread::current().name() == Some(THREAD) {
        return;
    }
    let (done, wait) = mpsc::sync_channel(1);
    if sender.try_send(Message::Flush(done)).is_ok() {
        let _ = wait.recv_timeout(timeout);
    }
}

struct Logger {
    stderr: env_logger::Logger,
    file: Option<SyncSender<Message>>,
    home: Option<String>,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        self.stderr.enabled(metadata) || self.to_file(metadata)
    }

    fn log(&self, record: &Record) {
        self.stderr.log(record);
        let Some(sender) = &self.file else { return };
        if !self.to_file(record.metadata()) {
            return;
        }
        let message = record.args().to_string();
        let line = Line {
            time: timestamp(SystemTime::now()),
            body: format_body(
                record.level(),
                record.target(),
                &message,
                self.home.as_deref(),
            ),
        };
        if let Err(TrySendError::Full(_)) = sender.try_send(Message::Line(line)) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush(&self) {
        self.stderr.flush();
    }
}

impl Logger {
    fn to_file(&self, metadata: &Metadata) -> bool {
        self.file.is_some() && KEEP.load(Ordering::Relaxed) && kept(metadata)
    }
}

/// Whether the file keeps a record like this: warnings and errors from anything, information
/// from Pistachio's own crates; never debug or trace (those can quote what pi was sent).
fn kept(metadata: &Metadata) -> bool {
    match metadata.level() {
        Level::Error | Level::Warn => true,
        Level::Info => {
            let krate = metadata.target().split("::").next().unwrap_or_default();
            OWN_CRATES.contains(&krate)
        }
        Level::Debug | Level::Trace => false,
    }
}

/// `WARN pistachio::hosts: message`, with the home folder as `~`, secrets hidden and the lines
/// after the first indented.
fn format_body(level: Level, target: &str, message: &str, home: Option<&str>) -> String {
    let mut text = message.trim_end().to_owned();
    if let Some(home) = home {
        text = text.replace(home, "~");
    }
    let text = hide_secrets(&other_homes(&text)).replace('\n', "\n    ");
    format!("{level:<5} {target}: {text}")
}

/// Home folders of other accounts and machines (an SSH host's) as `~` too: `/home/<name>` and
/// `/Users/<name>` say who someone is.
fn other_homes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let found = ["/home/", "/Users/"]
            .iter()
            .filter_map(|root| rest.find(root).map(|at| (at, root.len())))
            .min();
        let Some((at, root)) = found else { break };
        // Only at the start of a path, not inside a longer one (`/srv/home/x`).
        let starts_path = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')));
        let name_len = rest[at + root..]
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')))
            .unwrap_or(rest.len() - at - root);
        out.push_str(&rest[..at]);
        if starts_path && name_len > 0 {
            out.push('~');
        } else {
            out.push_str(&rest[at..at + root + name_len]);
        }
        rest = &rest[at + root + name_len..];
    }
    out.push_str(rest);
    out
}

/// `2026-12-04 09:21:35.123Z`: UTC, to the millisecond.
fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs();
    let (year, month, day) = crate::app::crash::civil_from_days(seconds / 86_400);
    let rest = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        since.subsec_millis()
    )
}

/// Hides what looks like a key, token or password: words with a well-known key prefix
/// (`sk-…`, `ghp_…`), the word after `Bearer`, and values given to names like `api_key=` or
/// `"password":`.
fn hide_secrets(text: &str) -> String {
    const HIDDEN: &str = "[hidden]";
    let mut out = String::with_capacity(text.len());
    let mut hide_next = false;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let len = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
        if len == 0 {
            out.push(first);
            rest = &rest[first.len_utf8()..];
            if first == '\n' {
                hide_next = false;
            }
            continue;
        }
        let (word, after) = rest.split_at(len);
        if hide_next || looks_like_key(word) {
            out.push_str(HIDDEN);
            hide_next = false;
        } else {
            out.push_str(word);
            hide_next = names_secret(word, after);
        }
        rest = after;
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+' | '/')
}

/// A word that starts like a well-known kind of key and is long enough to be one.
fn looks_like_key(word: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "sk-",
        "sk_",
        "rk_",
        "pk_live_",
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "hf_",
        "AIza",
        "eyJ",
    ];
    word.len() >= 20 && PREFIXES.iter().any(|prefix| word.starts_with(prefix))
}

/// Whether `word`, followed by `after`, gives a secret as the next word: `Bearer abc`,
/// `api_key=abc`, `"password": "abc"`.
fn names_secret(word: &str, after: &str) -> bool {
    const NAMES: &[&str] = &[
        "api_key",
        "apikey",
        "api-key",
        "x-api-key",
        "token",
        "access_token",
        "refresh_token",
        "auth_token",
        "secret",
        "client_secret",
        "password",
        "passwd",
        "passphrase",
    ];
    let lower = word.to_ascii_lowercase();
    if lower == "bearer" || lower == "basic" {
        return after.starts_with(' ');
    }
    if !NAMES.contains(&lower.as_str()) {
        return false;
    }
    // A name only counts when a value is given to it: `=` or `:`, maybe after a quote.
    let after = after.trim_start_matches(['"', '\'']);
    after.starts_with('=') || after.starts_with(':')
}

/// What [`Writer`] is doing with lines.
#[derive(Debug, PartialEq, Eq)]
enum State {
    /// The setting isn't known yet: lines wait (at most [`PENDING_MAX`]).
    Pending,
    Keeping,
    Off,
}

/// The writer thread's side: owns the files.
struct Writer {
    dir: PathBuf,
    state: State,
    file: Option<BufWriter<File>>,
    /// The current file's size.
    size: u64,
    pending: Vec<Line>,
    /// The last line written, and how often it came again since.
    last: Option<Line>,
    repeats: usize,
}

impl Writer {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            state: State::Pending,
            file: None,
            size: 0,
            pending: Vec::new(),
            last: None,
            repeats: 0,
        }
    }

    fn run(mut self, receiver: &Receiver<Message>) {
        while let Ok(message) = receiver.recv() {
            self.handle(message);
            // A burst is written out at once, then flushed once.
            while let Ok(message) = receiver.try_recv() {
                self.handle(message);
            }
            self.flush();
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Line(line) => match self.state {
                State::Pending if self.pending.len() < PENDING_MAX => self.pending.push(line),
                State::Pending | State::Off => {}
                State::Keeping => self.add(line),
            },
            Message::Keep(true) => {
                if self.state != State::Keeping {
                    self.state = State::Keeping;
                    self.open();
                    for line in std::mem::take(&mut self.pending) {
                        self.add(line);
                    }
                }
            }
            Message::Keep(false) => {
                self.state = State::Off;
                self.pending.clear();
                self.file = None;
                self.last = None;
                self.repeats = 0;
                let _ = fs::remove_file(self.dir.join(FILE));
                let _ = fs::remove_file(self.dir.join(OLD_FILE));
            }
            Message::Flush(done) => {
                self.flush();
                let _ = done.send(());
            }
        }
    }

    /// Opens the file (a new one when it is full) and writes a header that says which copy of
    /// Pistachio writes what follows.
    fn open(&mut self) {
        if fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let path = self.dir.join(FILE);
        let size = fs::metadata(&path).map_or(0, |meta| meta.len());
        if size >= MAX_BYTES {
            let _ = fs::rename(&path, self.dir.join(OLD_FILE));
        }
        let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) else {
            return;
        };
        self.size = file.metadata().map_or(0, |meta| meta.len());
        self.file = Some(BufWriter::new(file));
        let header = format!(
            "{}{} ---- Pistachio {} on {}, {} (pid {}) ----\n",
            if self.size > 0 { "\n" } else { "" },
            timestamp(SystemTime::now()),
            updates::CURRENT_VERSION,
            system(),
            crate::app::crash::installed(),
            std::process::id(),
        );
        self.write(&header);
    }

    fn add(&mut self, line: Line) {
        let dropped = DROPPED.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            let note = format!(
                "{} ({dropped} lines were left out: too many at once)\n",
                line.time
            );
            self.write(&note);
        }
        if self
            .last
            .as_ref()
            .is_some_and(|last| last.body == line.body)
        {
            self.repeats += 1;
            return;
        }
        self.write_repeats();
        let text = format!("{} {}\n", line.time, line.body);
        self.write(&text);
        self.last = Some(line);
    }

    /// Notes how often the last line came again, if it did.
    fn write_repeats(&mut self) {
        if self.repeats == 0 {
            return;
        }
        let time = self
            .last
            .as_ref()
            .map_or_else(String::new, |last| last.time.clone());
        let note = format!("{time} (the line above came {} more times)\n", self.repeats);
        self.repeats = 0;
        self.write(&note);
    }

    fn write(&mut self, text: &str) {
        if self.size + text.len() as u64 > MAX_BYTES && self.size > 0 {
            self.rotate();
        }
        let Some(file) = self.file.as_mut() else {
            return;
        };
        if file.write_all(text.as_bytes()).is_ok() {
            self.size += text.len() as u64;
        }
    }

    /// The full file becomes the old one; a new one starts.
    fn rotate(&mut self) {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
        let path = self.dir.join(FILE);
        let _ = fs::rename(&path, self.dir.join(OLD_FILE));
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
            self.file = Some(BufWriter::new(file));
        }
        self.size = 0;
    }

    fn flush(&mut self) {
        if let Some(file) = self.file.as_mut() {
            let _ = file.flush();
        }
    }
}

/// `macOS 26.1 (aarch64)`, as far as it is known.
fn system() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    };
    match crate::app::crash::os_version() {
        Some(version) => format!("{os} {version} ({})", std::env::consts::ARCH),
        None => format!("{os} ({})", std::env::consts::ARCH),
    }
}

/// The button and menu item that show the file.
pub const SHOW_LABEL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else {
    "Show in Folder"
};

/// Shows the log file in the file manager (its folder, when there is no file yet), after
/// writing out what is queued.
pub fn reveal(cx: &mut gpui_kit::App) {
    flush(Duration::from_millis(300));
    let Some(path) = path() else { return };
    if path.exists() {
        cx.reveal_path(&path);
    } else if let Some(dir) = path.parent().filter(|dir| dir.exists()) {
        cx.open_with_system(dir);
    }
}

/// A path as shown to the user, with the home folder as `~` (`~/.pi/agent/pistachio/logs`).
pub fn shown_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    match dirs::home_dir().map(|home| home.to_string_lossy().into_owned()) {
        Some(home) if home.len() >= 2 && text.starts_with(&home) => {
            format!("~{}", &text[home.len()..])
        }
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(time: &str, body: &str) -> Line {
        Line {
            time: time.to_owned(),
            body: body.to_owned(),
        }
    }

    fn read(dir: &Path, name: &str) -> String {
        fs::read_to_string(dir.join(name)).unwrap_or_default()
    }

    #[test]
    fn keeps_warnings_from_all_and_information_from_pistachio() {
        let meta = |level, target| Metadata::builder().level(level).target(target).build();
        assert!(kept(&meta(Level::Warn, "wgpu_hal::metal")));
        assert!(kept(&meta(Level::Error, "gpui")));
        assert!(kept(&meta(Level::Info, "pistachio::hosts")));
        assert!(kept(&meta(Level::Info, "remote::ssh")));
        assert!(kept(&meta(Level::Info, "pi_rpc")));
        assert!(!kept(&meta(Level::Info, "gpui::window")));
        // Debug lines can quote what pi was sent or wrote.
        assert!(!kept(&meta(Level::Debug, "pistachio::chat")));
        assert!(!kept(&meta(Level::Debug, "pi")));
    }

    #[test]
    fn body_hides_home_and_indents_lines() {
        let body = format_body(
            Level::Warn,
            "pistachio::pi::session",
            "pi stopped in /Users/ana/code\nError: boom\n",
            Some("/Users/ana"),
        );
        assert_eq!(
            body,
            "WARN  pistachio::pi::session: pi stopped in ~/code\n    Error: boom"
        );
    }

    #[test]
    fn hides_every_home_folder() {
        assert_eq!(
            other_homes("see /home/bo/.pi-gui/server/pi and /Users/ana.b/x, /home/"),
            "see ~/.pi-gui/server/pi and ~/x, /home/"
        );
        assert_eq!(other_homes("/home/bo"), "~");
        assert_eq!(other_homes("in /srv/home/bo/x"), "in /srv/home/bo/x");
        assert_eq!(other_homes("cd '/home/bo'"), "cd '~'");
    }

    #[test]
    fn hides_keys_and_passwords() {
        assert_eq!(
            hide_secrets("401: invalid key sk-proj-abcdefghijklmnopqrstuvwxyz0123"),
            "401: invalid key [hidden]"
        );
        assert_eq!(
            hide_secrets("Authorization: Bearer abc.def-ghi"),
            "Authorization: Bearer [hidden]"
        );
        assert_eq!(
            hide_secrets("GET /v1?api_key=s3cr3t&x=1"),
            "GET /v1?api_key=[hidden]&x=1"
        );
        assert_eq!(
            hide_secrets(r#"{"password": "hunter2", "user": "ana"}"#),
            r#"{"password": "[hidden]", "user": "ana"}"#
        );
        // Words that only name a secret are left as they are.
        assert_eq!(
            hide_secrets("could not read the token file"),
            "could not read the token file"
        );
        assert_eq!(
            hide_secrets("ssh: connect to host spark port 22: Connection refused"),
            "ssh: connect to host spark port 22: Connection refused"
        );
        // Short words with a key's prefix are words.
        assert_eq!(hide_secrets("sk-learn hf_hub"), "sk-learn hf_hub");
    }

    #[test]
    fn timestamp_is_utc_to_the_millisecond() {
        let time = UNIX_EPOCH + Duration::from_millis(1_796_376_095_123);
        assert_eq!(timestamp(time), "2026-12-04 09:21:35.123Z");
    }

    #[test]
    fn waits_for_the_setting_then_writes_with_a_header() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = Writer::new(dir.path().to_owned());
        writer.handle(Message::Line(line("t1", "INFO  pistachio: early")));
        assert!(!dir.path().join(FILE).exists());
        writer.handle(Message::Keep(true));
        writer.handle(Message::Line(line("t2", "WARN  pistachio: later")));
        writer.flush();
        let text = read(dir.path(), FILE);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].contains("---- Pistachio "), "{text}");
        assert!(lines[0].contains(&format!("(pid {})", std::process::id())));
        assert_eq!(
            &lines[1..],
            ["t1 INFO  pistachio: early", "t2 WARN  pistachio: later"]
        );
    }

    #[test]
    fn repeats_are_written_once_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = Writer::new(dir.path().to_owned());
        writer.handle(Message::Keep(true));
        for time in ["t1", "t2", "t3"] {
            writer.handle(Message::Line(line(time, "WARN  gpui: same")));
        }
        writer.handle(Message::Line(line("t4", "WARN  gpui: other")));
        writer.flush();
        let text = read(dir.path(), FILE);
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                "t1 WARN  gpui: same",
                "t1 (the line above came 2 more times)",
                "t4 WARN  gpui: other"
            ]
        );
    }

    #[test]
    fn a_full_file_becomes_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = Writer::new(dir.path().to_owned());
        writer.handle(Message::Keep(true));
        let long = "x".repeat(1000);
        let count = usize::try_from(MAX_BYTES / 1000).unwrap() + 10;
        for n in 0..count {
            writer.handle(Message::Line(line("t", &format!("{n} {long}"))));
        }
        writer.flush();
        let old = fs::metadata(dir.path().join(OLD_FILE)).unwrap().len();
        let new = fs::metadata(dir.path().join(FILE)).unwrap().len();
        assert!(old <= MAX_BYTES && old > MAX_BYTES - 2000, "{old}");
        assert!(new < 50_000, "{new}");
        assert!(read(dir.path(), FILE).contains(&format!("{} ", count - 1)));
    }

    #[test]
    fn a_full_file_is_set_aside_when_opened() {
        let dir = tempfile::tempdir().unwrap();
        let full = "y".repeat(usize::try_from(MAX_BYTES).unwrap());
        fs::write(dir.path().join(FILE), &full).unwrap();
        let mut writer = Writer::new(dir.path().to_owned());
        writer.handle(Message::Keep(true));
        writer.flush();
        assert_eq!(read(dir.path(), OLD_FILE), full);
        assert!(read(dir.path(), FILE).starts_with(&timestamp(SystemTime::now())[..10]));
    }

    #[test]
    fn turning_it_off_deletes_the_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(OLD_FILE), "old").unwrap();
        let mut writer = Writer::new(dir.path().to_owned());
        writer.handle(Message::Keep(true));
        writer.handle(Message::Line(line("t1", "WARN  pistachio: kept")));
        writer.flush();
        writer.handle(Message::Keep(false));
        writer.handle(Message::Line(line("t2", "WARN  pistachio: not kept")));
        assert!(!dir.path().join(FILE).exists());
        assert!(!dir.path().join(OLD_FILE).exists());
        // On again: a new file.
        writer.handle(Message::Keep(true));
        writer.handle(Message::Line(line("t3", "WARN  pistachio: again")));
        writer.flush();
        let text = read(dir.path(), FILE);
        assert!(!text.contains("kept"), "{text}");
        assert!(text.ends_with("t3 WARN  pistachio: again\n"), "{text}");
    }

    #[test]
    fn shows_the_home_folder_as_a_tilde() {
        let Some(home) = dirs::home_dir() else { return };
        assert_eq!(
            shown_path(&home.join(".pi/agent/pistachio/logs")),
            "~/.pi/agent/pistachio/logs"
        );
        assert_eq!(shown_path(Path::new("/tmp/x")), "/tmp/x");
    }
}
