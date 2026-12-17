//! Crashes that end the process without a Rust panic: a crash in native code (a graphics
//! driver, a C library, `unsafe` code), an abort (out of memory, a stack overflow, a panic where
//! unwinding can't go on) or, on Windows, an unhandled exception.
//!
//! [`catch`] installs handlers that write what is known to a file before the process ends:
//! the signal or exception, the address, the thread, and the stack. The next start reads it
//! (see the app's `crash` module).
//!
//! A handler for a fatal signal may only do what is async-signal-safe: the first part of the
//! file (the signal, the thread and the raw stack from `backtrace_symbols_fd`) is written with
//! `open`, `write` and `close` alone. Only then does it try a full Rust backtrace, which needs
//! memory and files; an alarm ends the process if that hangs (a crash inside `malloc`, say),
//! and a crash during it ends the process, so the first part is never lost.
//!
//! The handlers that were there before (Rust's own, which says that a thread overflowed its
//! stack) still run: they are called after the file is written.
#![allow(unsafe_code)] // signal handlers and `sigaction`, `dup2`, Win32 exception filters

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// A panic was already reported: a handler that runs after it (the abort that ends a panic in
/// a release build) writes nothing.
static REPORTED: AtomicBool = AtomicBool::new(false);
/// The first fatal signal or exception is being handled: any later one only ends the process.
static HANDLING: AtomicBool = AtomicBool::new(false);
/// Where the handlers write.
static FILE: OnceLock<std::ffi::CString> = OnceLock::new();

/// Writes a report to `file` when the process ends in a fatal signal (macOS, Linux) or an
/// unhandled exception (Windows). Call once, early.
pub fn catch(file: &Path) {
    let Ok(path) = std::ffi::CString::new(file.to_string_lossy().as_bytes()) else {
        return;
    };
    if FILE.set(path).is_err() {
        return;
    }
    imp::install();
}

/// The crash was reported already (by the panic hook): the handlers only let it end.
pub fn reported() {
    REPORTED.store(true, Ordering::SeqCst);
}

/// Whether a process with this id is running.
pub fn is_running(pid: u32) -> bool {
    imp::is_running(pid)
}

/// Sends what is written to stderr from now on to the end of `file`, unless stderr is a
/// terminal (someone is watching it). Messages from the Rust runtime and from native libraries
/// that end the process (`memory allocation of … failed`, `thread … has overflowed its
/// stack`) only go there. Returns whether it did. Unix only; elsewhere `false`.
pub fn stderr_to(file: &Path) -> bool {
    imp::stderr_to(file)
}

/// A crash to try the handlers with (`PISTACHIO_CRASH_TEST`).
#[derive(Debug, Clone, Copy)]
pub enum TestCrash {
    /// A write to an address nothing is at.
    Segfault,
    /// A function that calls itself until the stack runs out.
    StackOverflow,
}

/// Crashes the process as `kind` says. Only for trying crash reports.
pub fn crash_for_test(kind: TestCrash) {
    match kind {
        // SAFETY: none: this is the crash. A non-null address, so it reaches the hardware.
        TestCrash::Segfault => unsafe {
            std::ptr::without_provenance_mut::<u8>(8).write_volatile(1);
        },
        TestCrash::StackOverflow => {
            std::hint::black_box(deeper(0));
        }
    }
}

#[allow(unconditional_recursion)]
fn deeper(depth: u64) -> u64 {
    let frame = std::hint::black_box([depth; 256]);
    deeper(frame[0] + 1) + frame[255]
}

/// The rest of the report, after the async-signal-safe part: a Rust backtrace, appended.
fn append_backtrace() {
    use std::io::Write as _;
    let Some(path) = FILE.get().and_then(|path| path.to_str().ok()) else {
        return;
    };
    let backtrace = std::backtrace::Backtrace::force_capture();
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = write!(file, "\nBacktrace:\n{backtrace}\n");
    }
}

#[cfg(unix)]
mod imp {
    use std::ffi::{c_int, c_void};
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;

    use super::{FILE, HANDLING, REPORTED};

    /// The signals that end a process that crashed, and how a report names them.
    const SIGNALS: [(c_int, &str); 6] = [
        (libc::SIGSEGV, "SIGSEGV (bad memory access)"),
        (libc::SIGBUS, "SIGBUS (bad memory access)"),
        (libc::SIGILL, "SIGILL (illegal instruction)"),
        (libc::SIGFPE, "SIGFPE (arithmetic error)"),
        (libc::SIGTRAP, "SIGTRAP (trap)"),
        (libc::SIGABRT, "SIGABRT (aborted)"),
    ];
    /// The most frames the raw stack holds.
    const FRAMES: usize = 64;
    /// Seconds the Rust backtrace may take before the process ends anyway.
    const BACKTRACE_SECONDS: u32 = 5;

    /// The handlers each signal had before.
    static PREVIOUS: OnceLock<Vec<(c_int, libc::sigaction)>> = OnceLock::new();

    // In libSystem (macOS) and glibc; `libc` doesn't declare them for every target.
    unsafe extern "C" {
        fn backtrace(buffer: *mut *mut c_void, size: c_int) -> c_int;
        fn backtrace_symbols_fd(buffer: *const *mut c_void, size: c_int, fd: c_int);
    }

    pub(super) fn install() {
        // SAFETY: `backtrace` writes at most `size` pointers into the buffer. Calling it once
        // here loads what it needs (glibc loads libgcc_s, which allocates), so the handler's
        // call doesn't.
        unsafe {
            let mut warm = [std::ptr::null_mut::<c_void>(); 1];
            backtrace(warm.as_mut_ptr(), 1);
        }
        let mut previous = Vec::new();
        for (signal, _) in SIGNALS {
            // SAFETY: a zeroed `sigaction` is a valid empty one; `handler` has the signature
            // SA_SIGINFO asks for and only does what the module comment says. SA_ONSTACK runs
            // it on the thread's alternate stack (Rust sets one up for every thread it starts),
            // so it also runs when the stack overflowed.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = handler as *const () as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
                libc::sigemptyset(&raw mut action.sa_mask);
                let mut old: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, &raw const action, &raw mut old) == 0 {
                    previous.push((signal, old));
                }
            }
        }
        let _ = PREVIOUS.set(previous);
    }

    extern "C" fn handler(signal: c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
        let first = !HANDLING.swap(true, Ordering::SeqCst);
        let report = first && !REPORTED.load(Ordering::SeqCst);
        if report {
            write_report(signal, info);
        }
        let fault = signal == libc::SIGSEGV || signal == libc::SIGBUS;
        // Rust's own handler says when a thread overflowed its stack, then aborts; for any
        // other bad access it puts the default action back and returns here.
        if fault && let Some(previous) = previous(signal) {
            call(previous, signal, info, context);
        }
        if report {
            // SAFETY: `alarm` is async-signal-safe; its default action ends the process.
            unsafe { libc::alarm(BACKTRACE_SECONDS) };
            super::append_backtrace();
        }
        // SAFETY: the default action back, then the signal again: the process ends as it
        // would have without this handler. A fault happens again when the handler returns.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            if !fault && signal == libc::SIGABRT {
                libc::raise(signal);
            }
        }
    }

    /// The part of the report a signal handler may write: open, write and close only.
    fn write_report(signal: c_int, info: *mut libc::siginfo_t) {
        let Some(path) = FILE.get() else {
            return;
        };
        // SAFETY: open, write, close, pthread_self, pthread_getname_np, backtrace and
        // backtrace_symbols_fd, each given buffers of the size it is told.
        unsafe {
            let fd = libc::open(
                path.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC,
                0o600,
            );
            if fd < 0 {
                return;
            }
            let name = SIGNALS
                .iter()
                .find(|(s, _)| *s == signal)
                .map_or("a fatal signal", |(_, name)| name);
            put(fd, b"Signal: ");
            put(fd, name.as_bytes());
            put(fd, b"\n");
            if signal != libc::SIGABRT && !info.is_null() {
                put(fd, b"Address: ");
                put_hex(fd, address(info));
                put(fd, b"\n");
            }
            let mut thread = [0u8; 64];
            libc::pthread_getname_np(
                libc::pthread_self(),
                thread.as_mut_ptr().cast(),
                thread.len(),
            );
            let length = thread.iter().position(|&b| b == 0).unwrap_or(0);
            put(fd, b"Thread: ");
            put(
                fd,
                if length == 0 {
                    b"unnamed"
                } else {
                    &thread[..length]
                },
            );
            put(fd, b"\n\nFrames:\n");
            let mut frames = [std::ptr::null_mut::<c_void>(); FRAMES];
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let count = backtrace(frames.as_mut_ptr(), FRAMES as c_int);
            backtrace_symbols_fd(frames.as_ptr(), count, fd);
            libc::close(fd);
        }
    }

    /// Where the bad access was.
    unsafe fn address(info: *mut libc::siginfo_t) -> usize {
        #[cfg(target_os = "linux")]
        // SAFETY: `info` is the kernel's for a fault signal.
        let address = unsafe { (*info).si_addr() };
        #[cfg(not(target_os = "linux"))]
        // SAFETY: as above.
        let address = unsafe { (*info).si_addr };
        address as usize
    }

    fn put(fd: c_int, bytes: &[u8]) {
        // SAFETY: `bytes` is valid for its length.
        unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
    }

    /// `0x…` without allocating.
    fn put_hex(fd: c_int, value: usize) {
        let mut text = [0u8; 2 + 2 * size_of::<usize>()];
        text[0] = b'0';
        text[1] = b'x';
        for (at, slot) in text[2..].iter_mut().enumerate() {
            let shift = (2 * size_of::<usize>() - 1 - at) * 4;
            *slot = b"0123456789abcdef"[(value >> shift) & 0xf];
        }
        put(fd, &text);
    }

    fn previous(signal: c_int) -> Option<&'static libc::sigaction> {
        PREVIOUS
            .get()?
            .iter()
            .find(|(s, _)| *s == signal)
            .map(|(_, action)| action)
            .filter(|action| {
                action.sa_sigaction != libc::SIG_DFL && action.sa_sigaction != libc::SIG_IGN
            })
    }

    /// Calls the handler the signal had before, as it was installed.
    fn call(
        previous: &libc::sigaction,
        signal: c_int,
        info: *mut libc::siginfo_t,
        context: *mut c_void,
    ) {
        // SAFETY: `sa_sigaction` is a handler installed for this signal, with the signature its
        // flags say; it is called as the system would have.
        unsafe {
            if previous.sa_flags & libc::SA_SIGINFO == 0 {
                let handler: extern "C" fn(c_int) = std::mem::transmute(previous.sa_sigaction);
                handler(signal);
            } else {
                let handler: extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) =
                    std::mem::transmute(previous.sa_sigaction);
                handler(signal, info, context);
            }
        }
    }

    pub(super) fn is_running(pid: u32) -> bool {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        alive || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }

    pub(super) fn stderr_to(file: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt as _;
        // SAFETY: isatty only reads.
        if unsafe { libc::isatty(libc::STDERR_FILENO) } == 1 {
            return false;
        }
        let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: open a file and put it in stderr's place; the extra descriptor is closed.
        unsafe {
            let fd = libc::open(
                path.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_CLOEXEC,
                0o600,
            );
            if fd < 0 {
                return false;
            }
            let moved = libc::dup2(fd, libc::STDERR_FILENO) >= 0;
            libc::close(fd);
            moved
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::path::Path;
    use std::sync::atomic::Ordering;

    use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows::Win32::System::Diagnostics::Debug::{
        EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::{FILE, HANDLING, REPORTED};

    /// Lets the system go on as it would have (ends the process, Windows Error Reporting).
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

    pub(super) fn install() {
        // SAFETY: `filter` has the signature the system calls.
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
        }
    }

    unsafe extern "system" fn filter(pointers: *const EXCEPTION_POINTERS) -> i32 {
        if HANDLING.swap(true, Ordering::SeqCst) || REPORTED.load(Ordering::SeqCst) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: the system passes the exception it is reporting.
        let (code, address) = unsafe {
            pointers
                .as_ref()
                .and_then(|p| p.ExceptionRecord.as_ref())
                .map_or((0, 0), |record| {
                    (
                        record.ExceptionCode.0.cast_unsigned(),
                        record.ExceptionAddress as usize,
                    )
                })
        };
        let name = match code {
            0xC000_0005 => "access violation",
            0xC000_00FD => "stack overflow",
            0xC000_001D => "illegal instruction",
            0xC000_0094 => "integer division by zero",
            0xC000_0409 => "stack buffer overrun",
            0x8000_0003 => "breakpoint",
            _ => "exception",
        };
        if let Some(path) = FILE.get().and_then(|path| path.to_str().ok()) {
            let thread = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_owned();
            let _ = std::fs::write(
                path,
                format!(
                    "Signal: exception 0x{code:08X} ({name})\nAddress: 0x{address:x}\n\
                     Thread: {thread}\n\nFrames:\n"
                ),
            );
            // A stack overflow leaves no stack to capture one with.
            if code != 0xC000_00FD {
                super::append_backtrace();
            }
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    pub(super) fn is_running(pid: u32) -> bool {
        // SAFETY: a handle opened to read the exit code, closed again.
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut code = 0u32;
            let read = GetExitCodeProcess(handle, &raw mut code).is_ok();
            let _ = CloseHandle(handle);
            #[allow(clippy::cast_sign_loss)]
            let still = STILL_ACTIVE.0 as u32;
            read && code == still
        }
    }

    pub(super) fn stderr_to(_: &Path) -> bool {
        false
    }
}
