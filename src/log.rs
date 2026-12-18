// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
#![forbid(unsafe_code)]

use std::os::fd::OwnedFd;
use std::{
    fs::File,
    io::{LineWriter, Write},
    sync::atomic::{AtomicBool, AtomicI32, Ordering},
};

use crate::compat::{vis__, vis_flags};
use crate::event_::event_log_to_file;
use crate::*;

macro_rules! log_debug {
    ($($arg:tt)*) => {$crate::log::log_debug_rs(format_args!($($arg)*))};
}
pub(crate) use log_debug;

// can't use File because it's open before fork which causes issues with how file works
static LOG_FILE: Mutex<Option<LineWriter<File>>> = Mutex::new(None);
static LOG_LEVEL: AtomicI32 = AtomicI32::new(0);
// Set while LOG_FILE is open: log_debug reads it instead of locking, as C reads log_file.
static LOG_OPEN: AtomicBool = AtomicBool::new(false);

const DEFAULT_ORDERING: Ordering = Ordering::SeqCst;

/// A message that libevent logs (see `event_log_to_file`): the text, up to its first NUL byte;
/// bytes that are not UTF-8 make it "%s-invalid-utf8".
pub fn log_event_message(msg: &[u8]) {
    log_debug!("{}", _b(msg));
}

pub fn log_add_level() {
    LOG_LEVEL.fetch_add(1, DEFAULT_ORDERING);
}

pub fn log_get_level() -> i32 {
    LOG_LEVEL.load(DEFAULT_ORDERING)
}

/// The name of the log file of a process: `tmux-NAME-PID.log`, with the bytes of the name as
/// they are (a name that is not UTF-8 is a name).
fn log_file_name(name: &CStr, pid: u32) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;

    let mut path = b"tmux-".to_vec();
    path.extend_from_slice(name.to_bytes());
    path.extend_from_slice(format!("-{pid}.log").as_bytes());
    std::ffi::OsString::from_vec(path)
}

pub fn log_open(name: &CStr) {
    if LOG_LEVEL.load(DEFAULT_ORDERING) == 0 {
        return;
    }

    log_close();
    let pid = std::process::id();
    let Ok(file) = std::fs::File::options()
        .read(false)
        .append(true)
        .create(true)
        .open(log_file_name(name, pid))
    else {
        return;
    };

    *LOG_FILE.lock().unwrap() = Some(LineWriter::new(file));
    LOG_OPEN.store(true, DEFAULT_ORDERING);
    event_log_to_file(true);
}

pub fn log_toggle(name: &CStr) {
    if LOG_LEVEL.fetch_xor(1, DEFAULT_ORDERING) == 0 {
        log_open(name);
        log_debug!("log opened");
    } else {
        log_debug!("log closed");
        log_close();
    }
}

pub fn log_close() {
    // If we drop the file when it's already closed it will panic in debug mode.
    // Because of this and our use of fork, extra care has to be made when closing the file.
    // see std::sys::pal::unix::fs::debug_assert_fd_is_open;
    LOG_OPEN.store(false, DEFAULT_ORDERING);
    if let Some(mut old_handle) = LOG_FILE.lock().unwrap().take() {
        let _flush_err = old_handle.flush(); // TODO
        match old_handle.into_inner() {
            Ok(file) => crate::sys::close(OwnedFd::from(file)),
            // The flush failed again. The writer is forgotten, as the file was: the descriptor
            // stays open, and only the buffer is not freed.
            Err(err) => std::mem::forget(err.into_inner()),
        }

        event_log_to_file(false);
    }
}

/// Is the log file open? A caller that has to look up values for a log line asks first.
pub fn log_is_open() -> bool {
    LOG_OPEN.load(Ordering::Relaxed)
}

#[track_caller]
pub fn log_debug_rs(args: std::fmt::Arguments) {
    if !LOG_OPEN.load(Ordering::Relaxed) {
        return;
    }
    log_vwrite_rs(args, "");
}

/// Like `log_debug_rs`, for a message of bytes: a byte that is not UTF-8 is an octal escape, as
/// in C.
#[track_caller]
pub fn log_debug_bytes(msg: &[u8]) {
    if !LOG_OPEN.load(Ordering::Relaxed) || LOG_FILE.lock().unwrap().is_none() {
        return;
    }
    log_write(log_vis(until_nul(msg)), "");
}

#[track_caller]
fn log_vwrite_rs(args: std::fmt::Arguments, prefix: &str) {
    if LOG_FILE.lock().unwrap().is_none() {
        return;
    }

    log_write(log_text(args), prefix);
}

/// Write a line of the log: `out` is the text of the message, with its bytes encoded.
#[track_caller]
fn log_write(out: Vec<u8>, prefix: &str) {
    if let Some(f) = LOG_FILE.lock().unwrap().as_mut() {
        write_line(f, &out, prefix, std::panic::Location::caller());
    }
}

/// Write a line to the log file, with the time and the place of the call.
fn write_line(f: &mut LineWriter<File>, out: &[u8], prefix: &str, location: &std::panic::Location) {
    let duration = std::time::SystemTime::now()
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = duration.as_secs();
    let micros = duration.subsec_micros();
    let str_out = String::from_utf8_lossy(out);
    let file = location.file();
    let line = location.line();
    // The location goes last, so the fields before it are the same as in tmux.
    let _ = f.write_fmt(format_args!(
        "{secs}.{micros:06} {prefix}{str_out} [{file}:{line}]\n"
    ));
}

/// Like `log_debug_rs`, for the child of a fork. Another thread of the parent can hold the lock
/// of the log file when the fork happens, and the child would wait for it for ever: the line is
/// not written then.
#[cfg(cgroups)]
#[track_caller]
pub fn log_debug_child(args: std::fmt::Arguments) {
    if !LOG_OPEN.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut file) = LOG_FILE.try_lock() else {
        return;
    };
    if let Some(f) = file.as_mut() {
        write_line(f, &log_text(args), "", std::panic::Location::caller());
    }
}

/// The text of a message as it goes to the log. As in C the message is a C string: it ends at
/// its first NUL.
fn log_text(args: std::fmt::Arguments) -> Vec<u8> {
    let msg = format!("{args}");
    log_vis(until_nul(msg.as_bytes()))
}

/// The text of a message as it goes to the log: the bytes that are not printable are encoded
/// (see `vis`).
fn log_vis(msg: &[u8]) -> Vec<u8> {
    let flags =
        vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL;
    let mut out = Vec::with_capacity(msg.len());
    for (i, &c) in msg.iter().enumerate() {
        let next = msg.get(i + 1).copied().unwrap_or(b'\0');
        vis__(&mut out, i32::from(c), flags, i32::from(next));
    }
    out
}

pub fn fatal(msg: &str) -> ! {
    let os_error = std::io::Error::last_os_error();
    let error_msg = os_error.to_string();

    let prefix = format!("fatal: {error_msg}: ");

    log_vwrite_rs(format_args!("{msg}"), &prefix);

    std::process::exit(1)
}

macro_rules! fatalx_ {
   ($fmt:literal $(, $args:expr)* $(,)?) => {
        crate::log::fatalx_c(format_args!($fmt $(, $args)*))
    };
}
pub(crate) use fatalx_;
pub fn fatalx_c(args: std::fmt::Arguments) -> ! {
    log_vwrite_rs(args, "fatal: ");
    std::process::exit(1)
}

#[track_caller]
pub fn fatalx(msg: &str) -> ! {
    let location = std::panic::Location::caller();
    let file = location.file();
    let line = location.line();

    log_vwrite_rs(format_args!("{file}:{line} {msg}"), "fatal: ");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible(msg: &[u8]) -> String {
        String::from_utf8(log_vis(msg)).unwrap()
    }

    /// The tests that open the log share the global log: they run one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    /// Run `body` with the log open on the file `NAME` of this process (in the current directory),
    /// then close the log, delete the file and give the text that was in it.
    fn with_log(name: &CStr, body: impl FnOnce()) -> Vec<u8> {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        LOG_LEVEL.store(1, DEFAULT_ORDERING);
        log_open(name);
        assert!(log_is_open());
        body();
        log_close();
        assert!(!log_is_open());
        LOG_LEVEL.store(0, DEFAULT_ORDERING);
        let path = log_file_name(name, std::process::id());
        let text = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        text
    }

    #[test]
    fn a_message_of_libevent_goes_to_the_log() {
        let text = with_log(c"unit-event", || {
            log_event_message(b"a message of libevent");
            log_event_message(b"bad \xff byte");
        });
        let text = String::from_utf8_lossy(&text);
        // A line is "SECONDS.MICROS MESSAGE [FILE:LINE]". A message that is not UTF-8 is replaced.
        // (The text "(null)" for a null message is tested in event_.rs.)
        assert!(text.contains(" a message of libevent ["), "{text}");
        assert!(text.contains(" %s-invalid-utf8 ["), "{text}");
    }

    // macOS has no /dev/full.
    #[cfg(target_os = "linux")]
    #[test]
    fn closing_a_log_that_cannot_flush_ends_the_log() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The log file is a link to /dev/full: a part of a line stays in the buffer, and the
        // flush at the close fails.
        let name = c"unit-full";
        let path = log_file_name(name, std::process::id());
        std::os::unix::fs::symlink("/dev/full", &path).unwrap();
        LOG_LEVEL.store(1, DEFAULT_ORDERING);
        log_open(name);
        assert!(log_is_open());
        let mut log = LOG_FILE.lock().unwrap();
        log.as_mut().unwrap().write_all(b"part of a line").unwrap();
        drop(log);
        log_close();
        assert!(!log_is_open());
        assert!(LOG_FILE.lock().unwrap().is_none());
        LOG_LEVEL.store(0, DEFAULT_ORDERING);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_log_file_name_keeps_the_bytes_of_the_name() {
        use std::os::unix::ffi::OsStrExt;

        let name = |name: &CStr| log_file_name(name, 4242).as_bytes().to_vec();
        assert_eq!(name(c"server"), b"tmux-server-4242.log");
        assert_eq!(name(c"client"), b"tmux-client-4242.log");
        assert_eq!(name(c"a\xffb\x80"), b"tmux-a\xffb\x80-4242.log");
    }

    #[test]
    fn a_message_ends_at_its_first_nul() {
        let text = |args: std::fmt::Arguments| String::from_utf8(log_text(args)).unwrap();
        assert_eq!(text(format_args!("a: '{}'", '\0')), "a: '");
        assert_eq!(text(format_args!("{}{}", "ab\0cd", "ef")), "ab");
        assert_eq!(text(format_args!("\0")), "");
        assert_eq!(text(format_args!("x\ny")), "x\\ny");
    }

    #[test]
    fn printable_bytes_stay() {
        assert_eq!(
            visible(b"plain text, 123 {}[]\"'"),
            "plain text, 123 {}[]\"'"
        );
        assert_eq!(visible(b""), "");
    }

    #[test]
    fn control_bytes_use_the_c_style_names() {
        assert_eq!(visible(b"a\nb\tc\rd"), "a\\nb\\tc\\rd");
        assert_eq!(visible(b"\x07\x08\x0b\x0c"), "\\a\\b\\v\\f");
    }

    #[test]
    fn other_bytes_are_octal_and_a_backslash_is_doubled() {
        assert_eq!(visible(b"\x1b[0m"), "\\033[0m");
        assert_eq!(visible(b"\x7f\x01"), "\\177\\001");
        assert_eq!(visible(b"a\\b"), "a\\\\b");
        // Each byte of a UTF-8 character is encoded.
        assert_eq!(visible("é".as_bytes()), "\\303\\251");
        assert_eq!(visible(b"\xff"), "\\377");
        assert_eq!(visible(b"a\x80b\xe9"), "a\\200b\\351");
    }
}
