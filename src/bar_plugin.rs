//! The command segments of the own status bar (no C file). A word of `@bar` that has a
//! `@bar-plugin-<word>-command` runs that command in the background and shows its output as a
//! block (see `bar.rs`).
//!
//! The runs are old `job_run` jobs, one for each (name, expanded command) of the whole server, so
//! many clients and many panes share them. A job callback gets the ID of its entry (IDs are never
//! reused) and looks the entry up when it runs: an entry that was tidied away is not found, and
//! the callback does nothing. The output is that of `#()`: while the command runs, its latest
//! full line; when it ends, its first line (or all of it if it has no newline). The text is cut at
//! the first NUL and to 1024 bytes, and the input buffer of the job is drained at each read, so
//! a command with no end of line and no end cannot fill the memory.
//!
//! The tool words (`bar_tools.rs`) use the same runner in the tool mode: an entry keeps the whole
//! output of a run (up to 64 KiB) and its exit code as a `ToolResult`, not a line of text.
//!
//! An entry that no bar showed for 60 seconds is removed and its process is stopped
//! (`RETMUX_TEST_BAR_TIDY` is that age in seconds, for a regress script). The tidy runs when a bar
//! is built and from the hourly tidy of the server.
use crate::agent_sidebar::client_options;
use crate::bar_data::{number_option, padded};
use crate::libc::{WEXITSTATUS, WIFEXITED};
use crate::options_::options_get_user;
use crate::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The most bytes of the text of an entry.
const TEXT_MAX: usize = 1024;
/// The most bytes of a line that has not ended that are kept between two reads; more is dropped,
/// with the rest of that line.
const MAX_PENDING: usize = 4096;
/// The seconds between two starts when `@bar-plugin-<word>-interval` is not set.
const DEFAULT_INTERVAL: u64 = 5;
/// A start may come this much early: the timer of the status line can fire a little early.
const START_ALLOWANCE: Duration = Duration::from_millis(100);
/// How long an entry that no bar shows lives.
const TIDY_AGE: Duration = Duration::from_secs(60);
/// The time between two redraws that one entry asks for while its command prints.
const REDRAW_GAP: Duration = Duration::from_secs(1);
/// How long a run of a tool word can go on before the word shows it as failed. The run is not
/// stopped (see `tool_result`).
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(30);
/// The most bytes of the output of one run of a tool word; more is dropped.
pub const TOOL_OUTPUT_MAX: usize = 65536;

// ---- Pure parts ----

/// What a run of a tool word gave: the exit code of the shell, and all that it printed (stdout and
/// stderr, cut at `TOOL_OUTPUT_MAX` bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolResult {
    /// The exit code when the shell exited; None for a signal, a run that is overdue or one that
    /// did not start.
    pub exit: Option<i32>,
    pub output: Vec<u8>,
}

/// `value` as one word for `/bin/sh`: in single quotes, a quote in it as `'\''`.
pub fn sh_quote(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() + 2);
    out.push(b'\'');
    for &b in value {
        if b == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(b);
        }
    }
    out.push(b'\'');
    out
}

/// Has the run that started at `started` gone on for `limit` or more at `now`?
pub fn is_overdue(started: Option<Instant>, running: bool, now: Instant, limit: Duration) -> bool {
    running && started.is_some_and(|at| now.saturating_duration_since(at) >= limit)
}

/// Add `data` to `buf` up to `max` bytes in all. True when some of `data` was dropped.
pub fn append_capped(buf: &mut Vec<u8>, data: &[u8], max: usize) -> bool {
    let room = max.saturating_sub(buf.len());
    buf.extend_from_slice(&data[..data.len().min(room)]);
    data.len() > room
}

/// A line ends at a CR or a LF, and the whole run of CR and LF after it belongs to the end (as
/// `evbuffer_readline` does, which `#()` uses). The line and the bytes it took, or None when the
/// text has no end of line.
fn next_line(buf: &[u8]) -> Option<(&[u8], usize)> {
    let is_eol = |b: &u8| matches!(b, b'\r' | b'\n');
    let end = buf.iter().position(is_eol)?;
    let run = buf[end..].iter().take_while(|b| is_eol(b)).count();
    Some((&buf[..end], end + run))
}

/// The last full line of what arrived (the text of a command while it runs).
pub fn latest_line(buf: &[u8]) -> Option<&[u8]> {
    let (mut rest, mut last) = (buf, None);
    while let Some((line, used)) = next_line(rest) {
        last = Some(line);
        rest = &rest[used..];
    }
    last
}

/// The text of a command that has ended: the first line, or all of it if it has no end of line.
pub fn final_text(buf: &[u8]) -> &[u8] {
    next_line(buf).map_or(buf, |(line, _)| line)
}

/// The text to store: up to the first NUL (a NUL would end the whole line of the bar), and at most
/// `TEXT_MAX` bytes, cut so that no UTF-8 character is split.
pub fn clean_text(text: &[u8]) -> Vec<u8> {
    let text = text.split(|&b| b == 0).next().unwrap_or_default();
    if text.len() <= TEXT_MAX {
        return text.to_vec();
    }
    let mut end = TEXT_MAX;
    while end > 0 && text[end] & 0xC0 == 0x80 {
        end -= 1;
    }
    text[..end].to_vec()
}

/// What to do with the input buffer of a job after a read.
#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    /// The latest full line in the buffer.
    pub line: Option<Vec<u8>>,
    /// The bytes to drain from the buffer.
    pub drain: usize,
    /// The part of a line that is too long has been dropped: drop the bytes up to the end of that
    /// line when they come.
    pub skipping: bool,
}

/// The step for the bytes of `buf`: the lines are taken and drained, a short part of a line that
/// has not ended stays in the buffer, a long one is dropped with the rest of its line.
pub fn read_step(buf: &[u8], skipping: bool) -> Step {
    let mut start = 0;
    if skipping {
        match next_line(buf) {
            Some((_, used)) => start = used,
            None => {
                return Step {
                    line: None,
                    drain: buf.len(),
                    skipping: true,
                };
            }
        }
    }
    let rest = &buf[start..];
    let line = latest_line(rest).map(<[u8]>::to_vec);
    let mut used = 0;
    while let Some((_, n)) = next_line(&rest[used..]) {
        used += n;
    }
    if rest.len() - used > MAX_PENDING {
        return Step {
            line,
            drain: buf.len(),
            skipping: true,
        };
    }
    Step {
        line,
        drain: start + used,
        skipping: false,
    }
}

/// Does a run start now? Never while the last run goes on; the first time always; with interval 0
/// never again; else when the last start is `interval` seconds old (a little less is enough).
pub fn should_start(
    last_start: Option<Instant>,
    running: bool,
    interval: u64,
    now: Instant,
) -> bool {
    if running {
        return false;
    }
    match last_start {
        None => true,
        Some(_) if interval == 0 => false,
        Some(at) => {
            now.saturating_duration_since(at) + START_ALLOWANCE >= Duration::from_secs(interval)
        }
    }
}

/// Is an entry that was used last at `last_use` too old at `now`?
pub fn is_stale(last_use: Instant, now: Instant, age: Duration) -> bool {
    now.saturating_duration_since(last_use) >= age
}

/// The value of `@bar-plugin-<word>-command`; an empty one is no command.
pub fn command_value(value: Option<&[u8]>) -> Option<&[u8]> {
    value.filter(|v| !v.is_empty())
}

/// The output of a command, already expanded as a format (with no jobs), as a text of the line
/// that keeps only the styles: `#[...]` is a style (its text escaped as a style), the rest is
/// escaped as text. A `##[` is text, as `format_draw` reads it, and a style that does not end is
/// text.
pub fn format_markup(expanded: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(expanded.len());
    let (mut text_start, mut i) = (0, 0);
    while i < expanded.len() {
        if expanded[i] != b'#' {
            i += 1;
            continue;
        }
        let run = expanded[i..].iter().take_while(|&&b| b == b'#').count();
        let close = (run == 1 && expanded.get(i + 1) == Some(&b'['))
            .then(|| expanded[i + 2..].iter().position(|&b| b == b']'))
            .flatten();
        let Some(close) = close else {
            i += run;
            continue;
        };
        out.extend_from_slice(&escape_text(&expanded[text_start..i]));
        out.extend_from_slice(b"#[");
        out.extend_from_slice(&escape_style(&expanded[i + 2..i + 2 + close]));
        out.push(b']');
        i += close + 3;
        text_start = i;
    }
    out.extend_from_slice(&escape_text(&expanded[text_start..]));
    out
}

// ---- The table ----

/// What an entry keeps of its runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// A command segment: the text is a line, as `#()` shows it.
    Lines,
    /// A tool word: the whole output and the exit code of a run.
    Tool,
}

/// One command with its expanded text: the run, and what it printed.
struct Entry {
    /// Never reused; a job gets it as its data.
    id: u64,
    name: Vec<u8>,
    command: Vec<u8>,
    mode: Mode,
    /// Tool mode: the output of the current run so far (cut at `TOOL_OUTPUT_MAX`).
    buf: Vec<u8>,
    /// Tool mode: the result of the last run that ended.
    result: Option<ToolResult>,
    /// The running job, or null.
    job: *mut job,
    last_start: Option<Instant>,
    last_use: Instant,
    /// The text of the command, or None before the first output of the first run.
    text: Option<Vec<u8>>,
    /// A line has come in the current run.
    updated: bool,
    /// The rest of a line that was too long is being dropped (see `Step`).
    skipping: bool,
    last_redraw: Option<Instant>,
}

impl Entry {
    fn new(id: u64, name: Vec<u8>, command: Vec<u8>, mode: Mode, now: Instant) -> Self {
        Entry {
            id,
            name,
            command,
            mode,
            buf: Vec::new(),
            result: None,
            job: null_mut(),
            last_start: None,
            last_use: now,
            text: None,
            updated: false,
            skipping: false,
            last_redraw: None,
        }
    }

    /// Set the text; true when it is not the one that is shown.
    fn set_text(&mut self, text: Vec<u8>) -> bool {
        let changed = self.text.as_ref() != Some(&text);
        self.text = Some(text);
        changed
    }
}

#[derive(Default)]
struct Table {
    last_id: u64,
    entries: Vec<Entry>,
    /// The last text that a bar showed for a name: shown again while a new entry of the name
    /// (another command, another directory) has no output yet.
    last: HashMap<Vec<u8>, Vec<u8>>,
    /// The same for the tool words: the last result that a bar showed for a word.
    last_result: HashMap<Vec<u8>, ToolResult>,
}

impl Table {
    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    /// The entry of the name, the command and the mode (made if there is none), marked as used.
    fn use_entry(&mut self, name: &[u8], command: &[u8], mode: Mode, now: Instant) -> &mut Entry {
        let at = match self
            .entries
            .iter()
            .position(|e| e.name == name && e.command == command && e.mode == mode)
        {
            Some(at) => at,
            None => {
                let id = self.next_id();
                self.entries
                    .push(Entry::new(id, name.to_vec(), command.to_vec(), mode, now));
                self.entries.len() - 1
            }
        };
        let entry = &mut self.entries[at];
        entry.last_use = now;
        entry
    }

    /// The text to show for the entry: its own, else the last one of its name.
    fn shown(&mut self, id: u64) -> Option<Vec<u8>> {
        let entry = self.entries.iter().find(|e| e.id == id)?;
        match &entry.text {
            Some(text) => {
                let (name, text) = (entry.name.clone(), text.clone());
                self.last.insert(name, text.clone());
                Some(text)
            }
            None => self.last.get(&entry.name).cloned(),
        }
    }

    /// The result to show for the tool entry at `now`: a failed one when its run is overdue, else
    /// its own, else the last one of its word.
    fn tool_shown(&mut self, id: u64, now: Instant) -> Option<ToolResult> {
        let entry = self.entries.iter().find(|e| e.id == id)?;
        if is_overdue(entry.last_start, !entry.job.is_null(), now, TOOL_TIMEOUT) {
            return Some(ToolResult {
                exit: None,
                output: Vec::new(),
            });
        }
        match &entry.result {
            Some(result) => {
                let (name, result) = (entry.name.clone(), result.clone());
                self.last_result.insert(name, result.clone());
                Some(result)
            }
            None => self.last_result.get(&entry.name).cloned(),
        }
    }

    /// Remove the entries that are stale at `now`; give their running jobs, to be freed.
    fn take_stale(&mut self, now: Instant, age: Duration) -> Vec<*mut job> {
        let mut jobs = Vec::new();
        self.entries.retain(|e| {
            let stale = is_stale(e.last_use, now, age);
            if stale && !e.job.is_null() {
                jobs.push(e.job);
            }
            !stale
        });
        let entries = &self.entries;
        self.last
            .retain(|name, _| entries.iter().any(|e| &e.name == name));
        self.last_result
            .retain(|name, _| entries.iter().any(|e| &e.name == name));
        jobs
    }
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new(Table::default());
}

/// The age of an entry that is tidied away: 60 seconds, or `RETMUX_TEST_BAR_TIDY` seconds.
fn tidy_age() -> Duration {
    static AGE: OnceLock<Duration> = OnceLock::new();
    *AGE.get_or_init(|| {
        std::env::var("RETMUX_TEST_BAR_TIDY")
            .ok()
            .and_then(|text| text.parse().ok())
            .map_or(TIDY_AGE, Duration::from_secs)
    })
}

/// The name of an option of the word, or None for a word that is not UTF-8.
fn option_name(name: &[u8], suffix: &str) -> Option<String> {
    Some(format!(
        "@bar-plugin-{}-{suffix}",
        std::str::from_utf8(name).ok()?
    ))
}

/// Has the word a command? (A word that is not UTF-8 has none.)
pub fn has_command(oo: &options, name: &[u8]) -> bool {
    option_name(name, "command")
        .is_some_and(|opt| command_value(options_get_user(oo, &opt).as_deref()).is_some())
}

// ---- The runs ----

/// Expand `text` as a format with the tree `ft` (no strftime).
///
/// # Safety
/// `ft` is a valid format tree.
pub(crate) unsafe fn expand_bytes(ft: *mut format_tree, text: &[u8]) -> Vec<u8> {
    let Ok(text) = CString::new(text) else {
        return Vec::new();
    };
    // SAFETY: the caller gives a valid tree; the call gives a string that is freed here.
    unsafe {
        let out = format_expand(ft, text.as_ptr().cast());
        let bytes = CStr::from_ptr(out.cast()).to_bytes().to_vec();
        free_(out);
        bytes
    }
}

/// The data pointer of a job for an entry ID, and back.
fn id_to_data(id: u64) -> *mut c_void {
    std::ptr::without_provenance_mut(id as usize)
}

fn data_to_id(data: *mut c_void) -> u64 {
    data.addr() as u64
}

/// The bytes of the input buffer of the job, and its length.
///
/// # Safety
/// `job` is a valid job with an event.
unsafe fn job_input(job: *mut job) -> (*mut evbuffer, Vec<u8>) {
    // SAFETY: the caller gives a valid job; the buffer has `len` bytes after the pullup.
    unsafe {
        let evb = EVBUFFER_INPUT(job_get_event(job));
        let len = EVBUFFER_LENGTH(evb);
        let data = if len == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(EVBUFFER_DATA(evb), len).to_vec()
        };
        (evb, data)
    }
}

/// A job read some output: show its latest line, and drain the buffer (the same logic as
/// `format_job_update`).
unsafe fn plugin_update(job: *mut job) {
    // SAFETY: libevent gives a valid job; the callbacks of a job run on the one thread of the server.
    unsafe {
        let id = data_to_id(job_get_data(job));
        let (evb, data) = job_input(job);
        let now = Instant::now();
        let (drain, redraw) = TABLE.with_borrow_mut(|table| {
            let Some(entry) = table.get_mut(id) else {
                return (data.len(), false);
            };
            let step = read_step(&data, entry.skipping);
            entry.skipping = step.skipping;
            let mut redraw = false;
            if let Some(line) = step.line {
                entry.updated = true;
                let changed = entry.set_text(clean_text(&line));
                // At most once a second for each entry, as `#()` does.
                if changed
                    && entry
                        .last_redraw
                        .is_none_or(|at| now.saturating_duration_since(at) >= REDRAW_GAP)
                {
                    entry.last_redraw = Some(now);
                    redraw = true;
                }
            }
            (step.drain, redraw)
        });
        if drain > 0 {
            evbuffer_drain(evb, drain);
        }
        if redraw {
            bar_redraw_clients();
        }
    }
}

/// A job has ended: show its first line (the same logic as `format_job_complete`: an empty end
/// after lines keeps the last line).
unsafe fn plugin_complete(job: *mut job) {
    // SAFETY: libevent gives a valid job; the job is freed after this call, so the entry forgets it.
    unsafe {
        let id = data_to_id(job_get_data(job));
        let (_, data) = job_input(job);
        let changed = TABLE.with_borrow_mut(|table| {
            let Some(entry) = table.get_mut(id) else {
                return false;
            };
            entry.job = null_mut();
            let rest: &[u8] = if entry.skipping { &[] } else { &data };
            let text = clean_text(final_text(rest));
            if !text.is_empty() || !entry.updated {
                entry.set_text(text)
            } else {
                false
            }
        });
        if changed {
            bar_redraw_clients();
        }
    }
}

/// A tool job read some output: keep it (up to the cap) and drain the buffer of the job.
unsafe fn tool_update(job: *mut job) {
    // SAFETY: libevent gives a valid job; the callbacks of a job run on the one thread of the server.
    unsafe {
        let id = data_to_id(job_get_data(job));
        let (evb, data) = job_input(job);
        TABLE.with_borrow_mut(|table| {
            if let Some(entry) = table.get_mut(id) {
                append_capped(&mut entry.buf, &data, TOOL_OUTPUT_MAX);
            }
        });
        if !data.is_empty() {
            evbuffer_drain(evb, data.len());
        }
    }
}

/// A tool job has ended: its output and its exit code are the result of the entry.
unsafe fn tool_complete(job: *mut job) {
    // SAFETY: libevent gives a valid job; the job is freed after this call, so the entry forgets it.
    unsafe {
        let id = data_to_id(job_get_data(job));
        let (_, data) = job_input(job);
        let status = job_get_status(job);
        let exit = WIFEXITED(status).then(|| WEXITSTATUS(status));
        let changed = TABLE.with_borrow_mut(|table| {
            let Some(entry) = table.get_mut(id) else {
                return false;
            };
            entry.job = null_mut();
            append_capped(&mut entry.buf, &data, TOOL_OUTPUT_MAX);
            let result = ToolResult {
                exit,
                output: std::mem::take(&mut entry.buf),
            };
            let changed = entry.result.as_ref() != Some(&result);
            entry.result = Some(result);
            changed
        });
        if changed {
            bar_redraw_clients();
        }
    }
}

/// Start a run of the entry.
///
/// # Safety
/// `c` is a valid client.
unsafe fn start_run(id: u64, command: &[u8], mode: Mode, c: *mut client, now: Instant) {
    let (update, complete): (job_update_cb, job_complete_cb) = match mode {
        Mode::Lines => (Some(plugin_update), Some(plugin_complete)),
        Mode::Tool => (Some(tool_update), Some(tool_complete)),
    };
    let job = match CString::new(command) {
        // SAFETY: the command is a C string; the directory is that of `#()`; the data is an ID,
        // not a pointer. The callbacks of the job look the entry up.
        Ok(cmd) => unsafe {
            job_run(
                cmd.as_ptr().cast(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                server_client_get_cwd(c, null()).as_ptr().cast(),
                update,
                complete,
                None,
                id_to_data(id),
                job_flag::JOB_NOWAIT,
                -1,
                -1,
            )
        },
        Err(_) => null_mut(),
    };
    if job.is_null() {
        log_debug!("bar plugin {id}: the command did not start");
    }
    TABLE.with_borrow_mut(|table| {
        if let Some(entry) = table.get_mut(id) {
            entry.job = job;
            entry.last_start = Some(now);
            entry.updated = false;
            entry.skipping = false;
            entry.buf.clear();
            if job.is_null() && mode == Mode::Tool {
                // A tool that did not start is a failed run.
                entry.result = Some(ToolResult {
                    exit: None,
                    output: Vec::new(),
                });
            }
        }
    });
}

/// The result of a tool word for the client, to show now. The entry is that of the word and the
/// command (the command holds the quoted values, so each directory has its own); it is made if
/// there is none, and marked as used. A run starts when one is due, in the directory of the
/// session of the client, and the job never blocks the server. The result is that of the last run
/// that ended; before the first one, the last result of the same word; None if there is none.
///
/// A run that goes on for `TOOL_TIMEOUT` shows as a failed one (`exit` None, no output). It is
/// not stopped, and no new run starts while it goes on, so one tool at most runs for an entry:
/// `job_free` signals only the shell, so a stop and a new run would leave a tool at each timeout.
///
/// # Safety
/// `c` is a valid client.
pub unsafe fn tool_result(
    word: &[u8],
    command: &[u8],
    interval: u64,
    c: *mut client,
) -> Option<ToolResult> {
    let now = Instant::now();
    let (id, due) = TABLE.with_borrow_mut(|table| {
        let entry = table.use_entry(word, command, Mode::Tool, now);
        let running = !entry.job.is_null();
        (
            entry.id,
            should_start(entry.last_start, running, interval, now),
        )
    });
    if due {
        // SAFETY: the caller gives a valid client.
        unsafe { start_run(id, command, Mode::Tool, c, now) };
    }
    TABLE.with_borrow_mut(|table| table.tool_shown(id, now))
}

/// The text of the block of a command word for the client: padded and escaped, or empty when the
/// command has no text (then the bar draws nothing for it). It expands the command with the
/// tree `ft` (no jobs, as a format), finds or makes the entry, starts a run if one is due and
/// marks the entry as used.
///
/// # Safety
/// `c` is a valid client with a session; `ft` is a valid format tree of it, with no jobs.
pub unsafe fn plugin_markup(name: &[u8], c: *mut client, ft: *mut format_tree) -> Vec<u8> {
    // SAFETY: the caller gives a valid client and tree.
    unsafe {
        let oo = client_options(&*c);
        let opt = |suffix: &str| option_name(name, suffix).unwrap_or_default();
        let command = options_get_user(oo, &opt("command"));
        let Some(command) = command_value(command.as_deref()) else {
            return Vec::new();
        };
        let command = expand_bytes(ft, command);
        let interval: u64 = number_option(oo, &opt("interval"), DEFAULT_INTERVAL);
        let format_on = options_get_user(oo, &opt("format")).as_deref() == Some(b"on");
        let now = Instant::now();
        let (id, due) = TABLE.with_borrow_mut(|table| {
            let entry = table.use_entry(name, &command, Mode::Lines, now);
            let running = !entry.job.is_null();
            (
                entry.id,
                should_start(entry.last_start, running, interval, now),
            )
        });
        if due {
            start_run(id, &command, Mode::Lines, c, now);
        }
        let Some(text) = TABLE.with_borrow_mut(|table| table.shown(id)) else {
            return Vec::new();
        };
        if format_on {
            padded(&format_markup(&expand_bytes(ft, &text)))
        } else {
            padded(&escape_text(&text))
        }
    }
}

/// Remove the entries that no bar used for the tidy age, and stop their processes.
pub fn plugin_tidy(now: Instant) {
    let jobs = TABLE.with_borrow_mut(|table| table.take_stale(now, tidy_age()));
    for job in jobs {
        // An entry holds a job only while it runs: the completion callback clears it before the
        // job is freed. `job_free` does not call the callbacks.
        job_free(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn latest_line_is_the_last_full_line() {
        assert_eq!(latest_line(b"a\nb\nc"), Some(&b"b"[..]));
        assert_eq!(latest_line(b"a\n"), Some(&b"a"[..]));
        assert_eq!(latest_line(b"x"), None);
        assert_eq!(latest_line(b""), None);
    }

    #[test]
    fn final_text_is_the_first_line() {
        assert_eq!(final_text(b"one\ntwo\n"), b"one");
        assert_eq!(final_text(b"solo"), b"solo");
        assert_eq!(final_text(b""), b"");
    }

    #[test]
    fn clean_text_cuts_at_nul_and_at_a_boundary() {
        assert_eq!(clean_text(b"ab\0cd"), b"ab");
        let mut text = vec![b'a'; 1023];
        text.extend_from_slice("\u{e9}".as_bytes());
        assert_eq!(clean_text(&text), vec![b'a'; 1023]);
        // A text that fits is kept as it is, also when it is not UTF-8.
        assert_eq!(clean_text(b"a\xffb"), b"a\xffb");
        assert_eq!(clean_text(&[b'a'; 2000]).len(), 1024);
    }

    #[test]
    fn a_run_starts_by_its_interval() {
        let t = Instant::now() + Duration::from_secs(1000);
        let ago = |d: Duration| Some(t - d);
        assert!(should_start(None, false, 5, t));
        assert!(should_start(ago(Duration::from_millis(4950)), false, 5, t));
        assert!(!should_start(ago(Duration::from_secs(4)), false, 5, t));
        assert!(!should_start(ago(Duration::from_secs(10)), true, 5, t));
        assert!(!should_start(ago(Duration::from_secs(100)), false, 0, t));
        // Interval 0 runs once: the first start still happens.
        assert!(should_start(None, false, 0, t));
    }

    #[test]
    fn an_entry_is_stale_by_its_last_use() {
        let t = Instant::now() + Duration::from_secs(1000);
        let age = Duration::from_secs(60);
        assert!(is_stale(t - Duration::from_secs(60), t, age));
        assert!(!is_stale(t - Duration::from_secs(59), t, age));
        // A use in the future is not stale.
        assert!(!is_stale(t + Duration::from_secs(5), t, age));
    }

    #[test]
    fn the_command_option_must_not_be_empty() {
        assert_eq!(command_value(Some(b"echo")), Some(&b"echo"[..]));
        assert_eq!(command_value(Some(b"")), None);
        assert_eq!(command_value(None), None);
    }

    #[test]
    fn the_buffer_is_cut_into_lines_as_evbuffer_readline() {
        // A run of CR and LF ends one line.
        assert_eq!(latest_line(b"a\r\nb\r\n"), Some(&b"b"[..]));
        assert_eq!(latest_line(b"a\n\n\nb\n"), Some(&b"b"[..]));
        assert_eq!(final_text(b"a\rb\n"), b"a");
    }

    #[test]
    fn a_read_step_keeps_the_buffer_small() {
        // The last full line is the text; the lines are drained, the partial line stays.
        let step = read_step(b"a\nb\nc", false);
        assert_eq!(step.line, Some(b"b".to_vec()));
        assert_eq!((step.drain, step.skipping), (4, false));
        // No line: nothing is drained while the partial line is short.
        let step = read_step(b"abc", false);
        assert_eq!((step.line, step.drain, step.skipping), (None, 0, false));
        // A partial line over the limit is dropped, and so is the rest of that line.
        let long = vec![b'x'; MAX_PENDING + 1];
        let step = read_step(&long, false);
        assert_eq!(
            (step.line, step.drain, step.skipping),
            (None, long.len(), true)
        );
        let step = read_step(b"yyy", true);
        assert_eq!((step.line, step.drain, step.skipping), (None, 3, true));
        let step = read_step(b"yy\nz\nw", true);
        assert_eq!(step.line, Some(b"z".to_vec()));
        assert_eq!((step.drain, step.skipping), (5, false));
    }

    #[test]
    fn format_output_keeps_only_the_styles() {
        // The text is escaped as a text of the line; a `#[...]` is a style, escaped as a style.
        assert_eq!(format_markup(b"x%,}"), b"x%%#,#}");
        assert_eq!(format_markup(b"#[fg=red]x"), b"#[fg=red]x");
        assert_eq!(
            format_markup(b"a#[fg=#ff0000,bold]b"),
            b"a#[fg=##ff0000#,bold]b"
        );
        // Two `#` make a literal `#[`, which is text.
        assert_eq!(format_markup(b"##[x]"), escape_text(b"##[x]"));
        // A style that does not end is text.
        assert_eq!(format_markup(b"#[x"), escape_text(b"#[x"));
    }

    fn entry(id: u64, name: &str, use_at: Instant) -> Entry {
        Entry::new(
            id,
            name.as_bytes().to_vec(),
            b"cmd".to_vec(),
            Mode::Lines,
            use_at,
        )
    }

    #[test]
    fn tidy_takes_the_stale_entries_with_no_bar() {
        let t = Instant::now() + Duration::from_secs(1000);
        let mut table = Table {
            entries: vec![
                entry(1, "old", t - Duration::from_secs(120)),
                entry(2, "new", t - Duration::from_secs(5)),
            ],
            ..Table::default()
        };
        table.last.insert(b"old".to_vec(), b"x".to_vec());
        table.last.insert(b"new".to_vec(), b"y".to_vec());
        let jobs = table.take_stale(t, Duration::from_secs(60));
        assert!(jobs.is_empty());
        assert_eq!(table.entries.len(), 1);
        assert_eq!(table.entries[0].id, 2);
        // The last text of a name with no entry goes too.
        assert_eq!(table.last.len(), 1);
        assert!(table.last.contains_key(&b"new"[..]));
        // Ids are not reused.
        assert_eq!(table.next_id(), 1);
        assert_eq!(table.next_id(), 2);
    }

    #[test]
    fn sh_quote_keeps_one_literal_word() {
        assert_eq!(sh_quote(b"a b"), b"'a b'");
        assert_eq!(sh_quote(b"x'; touch y"), b"'x'\\''; touch y'");
        assert_eq!(sh_quote(b""), b"''");
    }

    #[test]
    fn is_overdue_after_the_limit_only_while_running() {
        let t = Instant::now();
        let l = Duration::from_secs(30);
        assert!(!is_overdue(Some(t), true, t + Duration::from_secs(29), l));
        assert!(is_overdue(Some(t), true, t + Duration::from_secs(30), l));
        assert!(!is_overdue(Some(t), false, t + Duration::from_secs(99), l));
        assert!(!is_overdue(None, false, t, l));
    }

    #[test]
    fn tool_output_keeps_the_first_bytes_up_to_the_cap() {
        let mut buf = Vec::new();
        assert!(append_capped(&mut buf, &vec![b'x'; 70000], TOOL_OUTPUT_MAX));
        assert_eq!(buf.len(), TOOL_OUTPUT_MAX);
        // Nothing more is kept, and nothing is cut when there is nothing to add.
        assert!(append_capped(&mut buf, b"y", TOOL_OUTPUT_MAX));
        assert_eq!(buf.len(), TOOL_OUTPUT_MAX);
        let mut small = b"ab".to_vec();
        assert!(!append_capped(&mut small, b"cd", 4));
        assert_eq!(small, b"abcd");
    }

    #[test]
    fn a_tool_entry_is_not_a_lines_entry_of_the_same_command() {
        let t = Instant::now();
        let mut table = Table::default();
        table.use_entry(b"git", b"cmd", Mode::Lines, t);
        table.use_entry(b"git", b"cmd", Mode::Tool, t);
        table.use_entry(b"git", b"cmd", Mode::Tool, t);
        assert_eq!(table.entries.len(), 2);
    }

    #[test]
    fn a_tool_result_is_its_own_then_the_last_of_the_word() {
        let t = Instant::now();
        let r = |n: i32| ToolResult {
            exit: Some(n),
            output: Vec::new(),
        };
        let mut table = Table::default();
        let a = table.use_entry(b"git", b"a", Mode::Tool, t).id;
        let b = table.use_entry(b"git", b"b", Mode::Tool, t).id;
        assert_eq!(table.tool_shown(a, t), None);
        table.get_mut(a).unwrap().result = Some(r(0));
        assert_eq!(table.tool_shown(a, t), Some(r(0)));
        // The entry b has no result yet: it shows the last one of the word.
        assert_eq!(table.tool_shown(b, t), Some(r(0)));
        // A run that is overdue is a failed run, and that is not remembered.
        let e = table.get_mut(b).unwrap();
        e.job = std::ptr::dangling_mut();
        e.last_start = Some(t);
        let late = t + TOOL_TIMEOUT;
        assert_eq!(
            table.tool_shown(b, late),
            Some(ToolResult {
                exit: None,
                output: Vec::new()
            })
        );
        assert_eq!(table.last_result.get(&b"git"[..]), Some(&r(0)));
    }
}
