// Copyright (c) 2011 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ops::Bound;

use crate::client_fields::{self, ClientText};
use crate::libc::{
    FNM_CASEFOLD, REG_NOSUB, Regex, ctime_bytes, dirname_bytes, fnmatch_bytes, getuid, host_name,
    ispunct, local_time, localtime_r, memcpy, strchr, strcmp, strftime, strftime_bytes, strstr,
    strtod_prefix, tm, user_name,
};
use crate::options_::*;
use crate::*;

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    pub struct format_flags: i32 {
        const FORMAT_STATUS  = 1;
        const FORMAT_FORCE   = 2;
        const FORMAT_NOJOBS  = 4;
        const FORMAT_VERBOSE = 8;
    }
}

pub const FORMAT_NONE: i32 = 0;
pub const FORMAT_PANE: u32 = 0x80000000u32;
pub const FORMAT_WINDOW: u32 = 0x40000000u32;

pub type format_cb = unsafe fn(_: *mut format_tree) -> format_table_type;

/// A function that gives the value of a key. A raw function reads the tree and its objects through
/// pointers (the old callbacks, and the ones of other files). A safe function gets a reference of
/// the tree, looks its objects up by ID in short scopes of the tables, and expands no format in a
/// scope.
#[derive(Clone, Copy)]
pub enum FormatCb {
    Raw(format_cb),
    Safe(fn(&format_tree) -> format_table_type),
}

impl FormatCb {
    /// Call the function. A raw function gets the pointer of the reference: the raw functions
    /// that exist (the ones of copy mode) only read the objects of the tree.
    fn call(self, ft: &format_tree) -> format_table_type {
        match self {
            // SAFETY: the function only reads the tree, as the comment of the function says.
            FormatCb::Raw(cb) => unsafe { cb(std::ptr::from_ref(ft).cast_mut()) },
            FormatCb::Safe(cb) => cb(ft),
        }
    }
}

// Entry in format job tree.
#[repr(C)]
pub struct format_job {
    pub client: *mut client,
    pub tag: u32,
    pub cmd: *mut u8,
    pub expanded: *mut u8,

    pub last: time_t,
    pub out: *mut u8,
    pub updated: i32,

    pub job: *mut job,
    pub status: i32,

    pub entry: rb_entry<format_job>,
}

pub type format_job_tree = rb_head<format_job>;

pub static mut FORMAT_JOBS: format_job_tree = rb_initializer();
RB_GENERATE!(
    format_job_tree,
    format_job,
    entry,
    discr_entry,
    format_job_cmp
);

// Format job tree comparison function.
pub fn format_job_cmp(fj1: &format_job, fj2: &format_job) -> cmp::Ordering {
    unsafe {
        fj1.tag
            .cmp(&fj2.tag)
            .then_with(|| i32_to_ordering(strcmp(fj1.cmd, fj2.cmd)))
    }
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    pub struct format_modifiers : u64 {
        const FORMAT_TIMESTRING = 0x1;
        const FORMAT_BASENAME   = 0x2;
        const FORMAT_DIRNAME    = 0x4;
        const FORMAT_QUOTE_SHELL  = 0x8;
        const FORMAT_LITERAL = 0x10;
        const FORMAT_EXPAND = 0x20;
        const FORMAT_EXPANDTIME = 0x40;
        const FORMAT_SESSIONS = 0x80;
        const FORMAT_WINDOWS = 0x100;
        const FORMAT_PANES = 0x200;
        const FORMAT_PRETTY = 0x400;
        const FORMAT_LENGTH = 0x800;
        const FORMAT_WIDTH = 0x1000;
        const FORMAT_QUOTE_STYLE = 0x2000;
        const FORMAT_WINDOW_NAME = 0x4000;
        const FORMAT_SESSION_NAME = 0x8000;
        const FORMAT_CHARACTER = 0x10000;
        const FORMAT_COLOUR = 0x20000;
        const FORMAT_CLIENTS = 0x40000;
        const FORMAT_NOT = 0x80000;
        const FORMAT_NOT_NOT = 0x100000;
        const FORMAT_REPEAT = 0x200000;
        const FORMAT_QUOTE_ARGUMENTS = 0x400000;
        const FORMAT_RELATIVE = 0x800000;
        const FORMAT_CLIENT_TERMCAP = 0x1000000;
        const FORMAT_CLIENT_TERMFEAT = 0x2000000;
        const FORMAT_CLIENT_ENVIRON = 0x4000000;
        const FORMAT_COLOUR_ESC_FG = 0x8000000;
        const FORMAT_COLOUR_ESC_BG = 0x10000000;
        const FORMAT_QUOTE_SHELL_SQ = 0x20000000;
        const FORMAT_OPTIONS = 0x40000000;
        const FORMAT_ENVIRON = 0x80000000;
        const FORMAT_DIFFERENCE = 0x100000000;
        const FORMAT_CYCLE = 0x200000000;
    }
}

/// Maximum pad and trim width.
const FORMAT_MAX_WIDTH: i32 = 10000;

/// Maximum repeat count.
const FORMAT_MAX_REPEAT: i32 = 10000;

/// Maximum repeat result size in bytes.
const FORMAT_MAX_REPEAT_SIZE: usize = 65536;

/// Maximum precision.
const FORMAT_MAX_PRECISION: i32 = 100;

/// Limit on recursion.
const FORMAT_LOOP_LIMIT: i32 = 100;

/// Limit on time taken (milliseconds).
const FORMAT_TIME_LIMIT: u64 = 100;

/// How often to check the time in long loops.
const FORMAT_TIME_LOOP_CHECK: u32 = 10000;

/// Fixed animation period (ms): redraw interval and shortest frame step.
const FORMAT_CYCLE_PERIOD: u32 = 100;

bitflags::bitflags! {
    /// Format expand flags.
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    pub struct format_expand_flags: i32 {
        const FORMAT_EXPAND_TIME = 0x1;
        const FORMAT_EXPAND_NOJOBS = 0x2;
        const FORMAT_EXPAND_NOCYCLE = 0x4;
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum format_type {
    FORMAT_TYPE_UNKNOWN,
    FORMAT_TYPE_SESSION,
    FORMAT_TYPE_WINDOW,
    FORMAT_TYPE_PANE,
}

/// Entry in format tree. The key is the key of the map. The value has no value until it is set
/// or a function gives it: a value is set with get then set, so that a function that reads the
/// tree again cannot find the cell in use. Like a C string, a value ends at its first NUL byte.
pub struct format_entry {
    pub value: OnceCell<Vec<u8>>,
    pub time: time_t,
    pub cb: Option<FormatCb>,
}

impl format_entry {
    /// An entry that has a value (it ends at its first NUL byte).
    fn from_vec(mut value: Vec<u8>) -> Self {
        value.truncate(until_nul(&value).len());
        Self {
            value: OnceCell::from(value),
            time: 0,
            cb: None,
        }
    }

    /// An entry for a time.
    fn from_time(time: time_t) -> Self {
        Self {
            value: OnceCell::new(),
            time,
            cb: None,
        }
    }

    /// An entry for a function.
    fn from_cb(cb: FormatCb) -> Self {
        Self {
            value: OnceCell::new(),
            time: 0,
            cb: Some(cb),
        }
    }
}

/// The objects of a tree are IDs, so a tree that outlives an object finds that the object is gone
/// (C reads freed memory then). `client` is the reference that `format_create` holds on a client
/// until the tree is dropped: the drop gives it back, so a tree must not drop inside a scope of
/// a table (`Held`).
pub struct format_tree {
    pub type_: format_type,

    pub c: Option<ClientId>,
    pub s: Option<SessionId>,
    pub wl: Option<WinlinkId>,
    pub w: Option<WindowId>,
    pub wp: Option<PaneId>,
    /// The order of the paste buffer (it identifies the buffer while the buffer is there).
    pub pb: Option<u32>,

    pub item: Option<CmdqItemId>,
    pub client: Option<Held<ClientId>>,
    pub flags: format_flags,
    pub tag: u32,

    pub m: mouse_event,

    /// The entries by key. The order of the keys is the order of `strcmp` (`format_each`).
    pub tree: BTreeMap<Vec<u8>, format_entry>,
}

/// The pointer of the buffer with an order, or null if there is none (adapter for the callbacks
/// that read the buffer through the pointer).
fn paste_buffer_ptr_by_order(order: u32) -> *mut paste_buffer {
    with_paste(|store| {
        let mut buffer = store.walk(None);
        while let Some(pb) = buffer {
            if pb.order == order {
                // The buffer is boxed: the pointer stays valid until the store frees the buffer.
                return std::ptr::from_ref(pb).cast_mut();
            }
            buffer = store.walk(Some(pb.order));
        }
        null_mut()
    })
}

impl format_tree {
    /// The client of the defaults, or null (adapter for the callbacks that read the client
    /// through the pointer).
    pub fn c_ptr(&self) -> *mut client {
        self.c.map_or(null_mut(), client_ptr_any)
    }

    /// The session, or null.
    pub fn s_ptr(&self) -> *mut session {
        self.s.map_or(null_mut(), session_ptr_any)
    }

    /// The winlink, or null.
    pub fn wl_ptr(&self) -> *mut winlink {
        self.wl.map_or(null_mut(), winlink_ptr)
    }

    /// The window, or null.
    pub fn w_ptr(&self) -> *mut window {
        self.w.map_or(null_mut(), window_ptr_any)
    }

    /// The pane, or null.
    pub fn wp_ptr(&self) -> *mut window_pane {
        self.wp.map_or(null_mut(), pane_ptr_any)
    }

    /// The paste buffer, or null.
    pub fn pb_ptr(&self) -> *mut paste_buffer {
        self.pb.map_or(null_mut(), paste_buffer_ptr_by_order)
    }

    /// The client of the defaults, or none if it is not in the table any more (`c_ptr` is not null).
    fn c_live(&self) -> Option<ClientId> {
        self.c.filter(|&c| !client_ptr_any(c).is_null())
    }

    /// The session, or none if it is not in the table any more (`s_ptr` is not null).
    fn s_live(&self) -> Option<SessionId> {
        self.s.filter(|&s| !session_ptr_any(s).is_null())
    }

    /// The winlink, or none if it is not live any more (`wl_ptr` is not null).
    fn wl_live(&self) -> Option<WinlinkId> {
        self.wl.filter(|&wl| !winlink_ptr(wl).is_null())
    }

    /// The window, or none if it is not in the table any more (`w_ptr` is not null).
    fn w_live(&self) -> Option<WindowId> {
        self.w.filter(|&w| !window_ptr_any(w).is_null())
    }

    /// The pane, or none if it is not in the table any more (`wp_ptr` is not null).
    fn wp_live(&self) -> Option<PaneId> {
        self.wp.filter(|&wp| !pane_ptr_any(wp).is_null())
    }

    /// The client that the tree holds a reference of, or none.
    pub fn client_id(&self) -> Option<ClientId> {
        self.client.as_ref().map(Held::id)
    }

    /// The client that the tree holds a reference of, or null.
    pub fn client_ptr(&self) -> *mut client {
        self.client_id().map_or(null_mut(), client_ptr_any)
    }
}

/// Format expand state. A state belongs to one tree: a loop makes a copy for the tree of each of
/// its items.
#[derive(Clone)]
pub struct format_expand_state<'a> {
    pub ft: &'a format_tree,
    pub loop_: u32,
    pub start_time: u64,
    pub flags: format_expand_flags,

    pub time: time_t,
    pub tm: tm,
}

/// The time of the monotonic clock in milliseconds (the clock of the time limit and of the cycle).
fn format_clock() -> u64 {
    // SAFETY: get_timer has no precondition.
    unsafe { get_timer() }
}

impl<'a> format_expand_state<'a> {
    /// A state for a tree. The time limit starts now.
    pub fn new(ft: &'a format_tree, flags: format_expand_flags) -> Self {
        Self {
            ft,
            loop_: 0,
            start_time: format_clock(),
            flags,
            time: 0,
            tm: tm_zeroed(),
        }
    }

    /// A copy of the state for another tree, with more flags (`format_copy_state`).
    fn copy_for<'b>(
        &self,
        ft: &'b format_tree,
        flags: format_expand_flags,
    ) -> format_expand_state<'b> {
        format_expand_state {
            ft,
            loop_: self.loop_,
            start_time: self.start_time,
            flags: self.flags | flags,
            time: self.time,
            tm: self.tm,
        }
    }
}

/// Format modifier.
#[repr(C)]
pub struct format_modifier {
    pub modifier: [u8; 3],
    pub size: u32,

    pub argv: *mut *mut u8,
    pub argc: i32,
}

/// Single-character uppercase aliases.
static FORMAT_UPPER: [SyncCharPtr; 26] = const {
    const fn idx(c: char) -> usize {
        (c as u8 - b'A') as usize
    }
    let mut tmp = [SyncCharPtr::null(); 26];

    tmp[idx('D')] = SyncCharPtr::new(c"pane_id");
    tmp[idx('F')] = SyncCharPtr::new(c"window_flags");
    tmp[idx('H')] = SyncCharPtr::new(c"host");
    tmp[idx('I')] = SyncCharPtr::new(c"window_index");
    tmp[idx('P')] = SyncCharPtr::new(c"pane_index");
    tmp[idx('S')] = SyncCharPtr::new(c"session_name");
    tmp[idx('T')] = SyncCharPtr::new(c"pane_title");
    tmp[idx('W')] = SyncCharPtr::new(c"window_name");

    tmp
};

/// Single-character lowercase aliases.
static FORMAT_LOWER: [SyncCharPtr; 26] = const {
    const fn idx(c: char) -> usize {
        (c as u8 - b'a') as usize
    }
    let mut tmp = [SyncCharPtr::null(); 26];
    tmp[idx('h')] = SyncCharPtr::new(c"host_short");
    tmp
};

/// Is logging enabled?
pub fn format_logging(ft: &format_tree) -> bool {
    log_get_level() != 0 || ft.flags.intersects(format_flags::FORMAT_VERBOSE)
}

macro_rules! format_log1 {
   ($es:expr, $from:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        format_log1_($es, $from, format_args!($fmt $(, $args)*))
    };
}

/// Log a message if verbose.
pub unsafe fn format_log1_(
    es: *mut format_expand_state,
    from: *const u8,
    args: std::fmt::Arguments,
) {
    unsafe {
        let ft = (*es).ft;

        if !format_logging(ft) {
            return;
        }

        let s = args.to_string();

        log_debug!("{}: {}", _s(from), s);
        if let Some(item) = ft.item
            && ft.flags.intersects(format_flags::FORMAT_VERBOSE)
        {
            cmdq_print_id!(
                item,
                "#{1:0$}{2}",
                (*es).loop_ as usize,
                _s(c"          ".as_ptr()),
                s
            );
        }
    }
}

macro_rules! format_log {
   ($es:expr, $from:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        format_log_($es, $from, format_args!($fmt $(, $args)*))
    };
}

/// Log a message if verbose (the log of the expansion code that holds a reference of the state).
fn format_log_(es: &format_expand_state, from: &str, args: std::fmt::Arguments) {
    let ft = es.ft;
    if !format_logging(ft) {
        return;
    }

    let s = args.to_string();

    log_debug!("{}: {}", from, s);
    if let Some(item) = ft.item
        && ft.flags.intersects(format_flags::FORMAT_VERBOSE)
    {
        cmdq_print_id!(item, "#{1:0$}{2}", es.loop_ as usize, _b(b"          "), s);
    }
}

/// Format job update callback.
pub unsafe fn format_job_update(job: *mut job) {
    unsafe {
        let fj = job_get_data(job) as *mut format_job;
        let evb: *mut evbuffer = (*job_get_event(job)).input;
        let mut line: *mut u8 = null_mut();

        while let Some(next) = NonNull::new(evbuffer_readline(evb)) {
            free(line.cast());
            line = next.as_ptr();
        }
        if line.is_null() {
            return;
        }
        (*fj).updated = 1;

        free((*fj).out.cast());
        (*fj).out = line;

        log_debug!(
            "{}: {:p} {}: {}",
            function_name!(),
            fj,
            _s((*fj).cmd),
            _s((*fj).out)
        );

        let t = libc::time(null_mut());
        if (*fj).status != 0 && (*fj).last != t {
            if !(*fj).client.is_null() {
                server_status_client((*fj).client);
            }
            (*fj).last = t;
        }
    }
}

/// Format job complete callback.
pub unsafe fn format_job_complete(job: *mut job) {
    unsafe {
        let fj = job_get_data(job) as *mut format_job;
        let evb: *mut evbuffer = (*job_get_event(job)).input;

        (*fj).job = null_mut();

        let buf: *mut u8;

        let line = evbuffer_readline(evb);
        if line.is_null() {
            let len = EVBUFFER_LENGTH(evb);
            buf = xmalloc(len + 1).as_ptr().cast();
            if len != 0 {
                memcpy(buf.cast(), EVBUFFER_DATA(evb).cast(), len);
            }
            *buf.add(len) = b'\0';
        } else {
            buf = line;
        }

        log_debug!(
            "{}: {:p} {}: {}",
            function_name!(),
            fj,
            _s((*fj).cmd),
            _s(buf)
        );

        if *buf != b'\0' || (*fj).updated == 0 {
            free((*fj).out.cast());
            (*fj).out = buf;
        } else {
            free(buf.cast());
        }

        if (*fj).status != 0 {
            if !(*fj).client.is_null() {
                server_status_client((*fj).client);
            }
            (*fj).status = 0;
        }
    }
}

pub unsafe fn format_job_get(es: *mut format_expand_state, cmd: *mut u8) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let mut fj0 = MaybeUninit::<format_job>::uninit();
        let fj0 = fj0.as_mut_ptr();

        let client = (*ft).client_ptr();
        let jobs = if client.is_null() {
            &raw mut FORMAT_JOBS
        } else if !(*client).jobs.is_null() {
            (*client).jobs
        } else {
            (*client).jobs = Box::leak(Box::new(zeroed())) as *mut format_job_tree;
            rb_init((*client).jobs);
            (*client).jobs
        };

        (*fj0).tag = ft.tag;
        (*fj0).cmd = cmd;
        let mut fj = rb_find(jobs, fj0);
        if fj.is_null() {
            fj = xcalloc1() as *mut format_job;
            (*fj).client = client;
            (*fj).tag = ft.tag;
            (*fj).cmd = xstrdup(cmd).as_ptr();

            rb_insert(jobs, fj);
        }

        let mut next = (*es).copy_for(
            ft,
            format_expand_flags::FORMAT_EXPAND_NOJOBS | format_expand_flags::FORMAT_EXPAND_NOCYCLE,
        );
        next.flags &= !format_expand_flags::FORMAT_EXPAND_TIME;

        let expanded = format_expand1(&mut next, cmd);

        let force = if (*fj).expanded.is_null() || strcmp(expanded, (*fj).expanded) != 0 {
            free((*fj).expanded.cast());
            (*fj).expanded = xstrdup(expanded).as_ptr();
            true
        } else {
            ft.flags.intersects(format_flags::FORMAT_FORCE)
        };

        let t = libc::time(null_mut());
        if force && !(*fj).job.is_null() {
            job_free((*fj).job);
        }
        if force || ((*fj).job.is_null() && (*fj).last != t) {
            (*fj).job = job_run(
                expanded,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                server_client_get_cwd(client, null_mut()),
                Some(format_job_update),
                Some(format_job_complete),
                None,
                fj.cast(),
                job_flag::JOB_NOWAIT,
                -1,
                -1,
            );
            if (*fj).job.is_null() {
                free((*fj).out.cast());
                (*fj).out = format_nul!("<'{}' didn't start>", _s((*fj).cmd),);
            }
            (*fj).last = t;
            (*fj).updated = 0;
        } else if !(*fj).job.is_null() && (t - (*fj).last) > 1 && (*fj).out.is_null() {
            (*fj).out = format_nul!("<'{}' not ready>", _s((*fj).cmd));
        }
        free(expanded.cast());

        if ft.flags.intersects(format_flags::FORMAT_STATUS) {
            (*fj).status = 1;
        }
        if (*fj).out.is_null() {
            return xstrdup_(c"").as_ptr();
        }

        format_expand1(&mut next, (*fj).out)
    }
}

pub unsafe fn format_job_tidy(jobs: *mut format_job_tree, force: i32) {
    unsafe {
        let now = libc::time(null_mut());
        for fj in rb_foreach(jobs) {
            let fj = fj.as_ptr();
            if force == 0 && ((*fj).last > now || now - (*fj).last < 3600) {
                continue;
            }
            rb_remove(jobs, fj);

            log_debug!("{}: {}", "format_job_tidy", _s((*fj).cmd));

            if !(*fj).job.is_null() {
                job_free((*fj).job);
            }

            free_((*fj).expanded);
            free_((*fj).cmd);
            free_((*fj).out);

            free_(fj);
        }
    }
}

pub unsafe fn format_tidy_jobs() {
    unsafe {
        format_job_tidy(&raw mut FORMAT_JOBS, 0);
        for c in all_clients().map(NonNull::as_ptr) {
            if !(*c).jobs.is_null() {
                format_job_tidy((*c).jobs, 0);
            }
        }
    }
}

pub unsafe fn format_lost_client(c: *mut client) {
    unsafe {
        if !(*c).jobs.is_null() {
            format_job_tidy((*c).jobs, 1);
        }
        free_((*c).jobs);
    }
}

/// "1" for a flag that is set, "0" for one that is not.
fn format_flag(set: bool) -> format_table_type {
    if set { "1" } else { "0" }.into()
}

impl format_tree {
    /// Run `f` on the pane of the tree. It gives none if the tree has no pane or the pane is gone
    /// (C reads the pane while it is closed but not freed). The scope of the table lasts for `f`
    /// only: `f` calls no server code.
    fn with_pane<R>(&self, f: impl FnOnce(&window_pane) -> R) -> Option<R> {
        let wp = self.wp?;
        with_state(|st| st.panes.with_any(wp, f))
    }

    /// Run `f` on the client of the tree (see `with_pane`).
    fn with_client<R>(&self, f: impl FnOnce(&client) -> R) -> Option<R> {
        client_fields::with_client(self.c?, f)
    }

    /// Run `f` on the terminal of the client of the tree, if the terminal is started.
    fn with_started_tty<R>(&self, f: impl FnOnce(&tty) -> R) -> Option<R> {
        self.with_client(|c| {
            c.tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
                .then(|| f(&c.tty))
        })
        .flatten()
    }

    /// The text of a field of the client of the tree, with the rule of `client_text`.
    fn client_text(&self, which: ClientText) -> Option<Option<Vec<u8>>> {
        client_fields::client_text(self.c?, which)
    }

    /// Run `f` on the session of the tree (see `with_pane`).
    fn with_session<R>(&self, f: impl FnOnce(&session) -> R) -> Option<R> {
        let s = self.s?;
        with_state(|st| st.sessions.with_any(s, f))
    }

    /// The session of the tree, if it is not gone.
    fn session_id(&self) -> Option<SessionId> {
        self.with_session(|s| SessionId(s.id))
    }

    /// Run `f` on the window of the tree (see `with_pane`).
    fn with_window<R>(&self, f: impl FnOnce(&window) -> R) -> Option<R> {
        let w = self.w?;
        with_state(|st| st.windows.with_any(w, f))
    }

    /// The winlink of the tree. A winlink that is gone, or not in the table, gives none.
    fn winlink_id(&self) -> Option<WinlinkId> {
        let wl = self.wl?;
        winlink_idx(wl).map(|_| wl)
    }

    /// The session ID of the winlink of the tree.
    fn winlink_session_id(&self) -> Option<SessionId> {
        let wl = self.winlink_id()?;
        with_state(|st| st.winlinks.with(wl, |x| x.session_id)).flatten()
    }
}

/// Names or numbers that a format lists, separated by commas.
#[derive(Default)]
struct FormatList(String);

impl FormatList {
    /// Add an item. A list that has no text yet gets no comma (as C checks the length of its
    /// buffer).
    fn push(&mut self, item: impl std::fmt::Display) {
        if !self.0.is_empty() {
            self.0.push(',');
        }
        self.0.push_str(&item.to_string());
    }

    /// The value of the list: none if it has no text.
    fn into_value(self) -> format_table_type {
        if self.0.is_empty() {
            format_table_type::None
        } else {
            self.0.into()
        }
    }
}

/// The name of a client for a list: "(null)" if it has none, as `%s` of C prints.
fn format_client_list_name(c: ClientId) -> String {
    let name = client_fields::client_text(c, ClientText::Name)
        .flatten()
        .unwrap_or_else(|| b"(null)".to_vec());
    format!("{}", _b(&name))
}

/// True if a winlink is the current one of its session.
fn format_winlink_is_current(wl: WinlinkId) -> bool {
    let Some(Some(s)) = with_state(|st| st.winlinks.with(wl, |x| x.session_id)) else {
        return false;
    };
    session_curw(s) == Some(wl)
}

/// True if the session of a client has the window as its current window.
fn format_client_shows_window(c: ClientId, w: WindowId) -> bool {
    let Some(Some(s)) = client_fields::with_client(c, client_session_id) else {
        return false;
    };
    session_curw(s).and_then(winlink_window) == Some(w)
}

/// The default colour of a pane, from `pick` (the foreground or the background of its default
/// cell), as text.
fn format_pane_default_colour(ft: &format_tree, pick: fn(&grid_cell) -> i32) -> format_table_type {
    let Some(wp) = ft.wp.map(pane_ptr_any).filter(|wp| !wp.is_null()) else {
        return format_table_type::None;
    };
    let mut gc = MaybeUninit::<grid_cell>::uninit();
    // SAFETY: the pane is in the table, and the call writes the whole cell. It runs outside any
    // scope of the table, as it can change the pane (a style that has changed).
    let colour = unsafe {
        tty_default_colours(gc.as_mut_ptr(), wp, null_mut());
        pick(gc.assume_init_ref())
    };
    colour_tostring(colour).into()
}

/// Run `f` on a pane to change it, like `with_pane`. The grid functions that fill a line on
/// demand need it.
impl format_tree {
    fn with_pane_mut<R>(&self, f: impl FnOnce(&mut window_pane) -> R) -> Option<R> {
        let wp = self.wp?;
        with_state(|st| st.panes.with_mut_any(wp, f))
    }
}

/// Run `f` on the screen of a pane: its base screen, or the screen of its first mode. It gives
/// none if the pane has no screen yet.
fn format_pane_screen<R>(wp: &window_pane, f: impl FnOnce(&screen) -> R) -> Option<R> {
    if wp.screen.is_null() {
        return None;
    }
    // SAFETY: the screen of a pane is its base screen or the screen of its first mode, and the
    // pane keeps both while it is in the table.
    Some(f(unsafe { &*wp.screen }))
}

/// A flag of the mode of the screen of a pane (none without a screen).
fn format_screen_mode_flag(ft: &format_tree, flag: mode_flag) -> format_table_type {
    ft.with_pane(|wp| format_pane_screen(wp, |screen| format_flag(screen.mode.intersects(flag))))
        .flatten()
        .unwrap_or_default()
}

/// A flag of the mode of the base screen of a pane.
fn format_base_mode_flag(ft: &format_tree, flag: mode_flag) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.base.mode.intersects(flag)))
        .unwrap_or_default()
}

/// The pane that a mouse event is in, if it is live (as `cmd_mouse_pane` finds it).
fn format_mouse_pane(m: &mouse_event) -> Option<PaneId> {
    let (_, wl) = mouse_window(m)?;
    let wp = mouse_pane_in(wl?, m)??;
    with_state(|st| st.panes.find(wp)).map(|_| wp)
}

/// The pane of the mouse event of the tree and the place in it, if the event is valid and in a
/// pane.
fn format_mouse_place(ft: &format_tree) -> Option<(PaneId, u32, u32)> {
    if !ft.m.valid {
        return None;
    }
    let wp = format_mouse_pane(&ft.m)?;
    let (x, y) = mouse_at(wp, &ft.m, false)?;
    Some((wp, x, y))
}

impl format_tree {
    /// Run `f` on the paste buffer of the tree. It gives none if the buffer is gone.
    fn with_buffer<R>(&self, f: impl FnOnce(&paste_buffer) -> R) -> Option<R> {
        let order = self.pb?;
        with_paste(|store| {
            let mut buffer = store.walk(None);
            while let Some(pb) = buffer {
                if pb.order == order {
                    return Some(f(pb));
                }
                buffer = store.walk(Some(pb.order));
            }
            None
        })
    }
}

/// Callback for `host`.
pub fn format_cb_host(_ft: &format_tree) -> format_table_type {
    match host_name() {
        Some(host) => format!("{}", _b(&host)).into(),
        None => "".into(),
    }
}

/// Callback for `host_short`.
pub fn format_cb_host_short(_ft: &format_tree) -> format_table_type {
    let Some(host) = host_name() else {
        return "".into();
    };
    let short = host.split(|&b| b == b'.').next().unwrap_or_default();
    format!("{}", _b(short)).into()
}

/// Callback for pid.
pub fn format_cb_pid(_ft: &format_tree) -> format_table_type {
    std::process::id().to_string().into()
}

/// Callback for `session_attached_list`.
pub fn format_cb_session_attached_list(ft: &format_tree) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };

    let mut list = FormatList::default();
    for c in all_client_ids() {
        if client_fields::with_client(c, client_session_id) == Some(Some(s)) {
            list.push(format_client_list_name(c));
        }
    }
    list.into_value()
}

/// Callback for `session_alert`.
pub fn format_cb_session_alert(ft: &format_tree) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };

    // One character for each kind of alert, once.
    let mut alerted = winlink_flags::empty();
    let mut alerts = String::new();
    for wl in session_winlink_ids(s) {
        let flags = winlink_flags_of(wl);
        for (flag, ch) in [
            (winlink_flags::WINLINK_ACTIVITY, '#'),
            (winlink_flags::WINLINK_BELL, '!'),
            (winlink_flags::WINLINK_SILENCE, '~'),
        ] {
            if !alerted.intersects(flag) && flags.intersects(flag) {
                alerts.push(ch);
                alerted |= flag;
            }
        }
    }
    alerts.into()
}

/// The longest text that `session_alerts` and `session_stack` give, as the buffers of C are 1024
/// bytes (the last byte is the NUL).
const FORMAT_SESSION_LIST_MAX: usize = 1023;

/// Callback for `session_alerts`.
pub fn format_cb_session_alerts(ft: &format_tree) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };

    let mut alerts = String::new();
    for wl in session_winlink_ids(s) {
        let flags = winlink_flags_of(wl);
        if !flags.intersects(WINLINK_ALERTFLAGS) {
            continue;
        }
        let Some(idx) = winlink_idx(wl) else {
            continue;
        };

        if !alerts.is_empty() {
            alerts.push(',');
        }
        alerts.push_str(&idx.to_string());
        if flags.intersects(winlink_flags::WINLINK_ACTIVITY) {
            alerts.push('#');
        }
        if flags.intersects(winlink_flags::WINLINK_BELL) {
            alerts.push('!');
        }
        if flags.intersects(winlink_flags::WINLINK_SILENCE) {
            alerts.push('~');
        }
    }
    // The text is ASCII, and C stops copying when its buffer is full.
    alerts.truncate(FORMAT_SESSION_LIST_MAX);
    alerts.into()
}

/// Callback for `session_stack`.
pub fn format_cb_session_stack(ft: &format_tree) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };

    // C reads the current winlink without a check: a session has one while it has windows.
    let mut result = session_curw(s)
        .and_then(winlink_idx)
        .map_or_else(String::new, |idx| idx.to_string());
    for wl in session_lastw_ids(s) {
        let Some(idx) = winlink_idx(wl) else {
            continue;
        };
        if !result.is_empty() {
            result.push(',');
        }
        result.push_str(&idx.to_string());
    }
    // The text is ASCII, and C stops copying when its buffer is full.
    result.truncate(FORMAT_SESSION_LIST_MAX);
    result.into()
}

/// Callback for `window_stack_index`.
pub fn format_cb_window_stack_index(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if ft.wl_ptr().is_null() {
            return format_table_type::None;
        }
        let s = (*ft.wl_ptr()).session;

        let mut idx: u32 = 0;
        let mut found = false;
        for wl in session_lastw(s).map(NonNull::as_ptr) {
            idx += 1;
            if wl == ft.wl_ptr() {
                found = true;
                break;
            }
        }
        if !found {
            return "0".into();
        }
        format!("{idx}").into()
    }
}

/// Callback for `window_linked_sessions_list`.
pub fn format_cb_window_linked_sessions_list(ft: &format_tree) -> format_table_type {
    let Some(w) = ft.winlink_id().and_then(winlink_window) else {
        return format_table_type::None;
    };

    let mut list = FormatList::default();
    for wl in window_winlink_ids(w) {
        // A winlink that is not in the table is skipped, as the old walk did.
        let Some(s) = with_state(|st| st.winlinks.with(wl, |x| x.session_id)).flatten() else {
            continue;
        };
        if let Some(name) = with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())) {
            list.push(name);
        }
    }
    list.into_value()
}

/// Callback for `window_active_sessions`.
pub fn format_cb_window_active_sessions(ft: &format_tree) -> format_table_type {
    let Some(w) = ft.winlink_id().and_then(winlink_window) else {
        return format_table_type::None;
    };

    let n = window_winlink_ids(w)
        .filter(|&wl| format_winlink_is_current(wl))
        .count() as u32;
    format!("{n}").into()
}

/// Callback for `window_active_sessions_list`.
pub fn format_cb_window_active_sessions_list(ft: &format_tree) -> format_table_type {
    let Some(w) = ft.winlink_id().and_then(winlink_window) else {
        return format_table_type::None;
    };

    let mut list = FormatList::default();
    for wl in window_winlink_ids(w).filter(|&wl| format_winlink_is_current(wl)) {
        let Some(s) = with_state(|st| st.winlinks.with(wl, |x| x.session_id)).flatten() else {
            continue;
        };
        if let Some(name) = with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())) {
            list.push(name);
        }
    }
    list.into_value()
}

/// Callback for `window_active_clients`.
pub fn format_cb_window_active_clients(ft: &format_tree) -> format_table_type {
    let Some(w) = ft.winlink_id().and_then(winlink_window) else {
        return format_table_type::None;
    };

    let n = all_client_ids()
        .filter(|&c| format_client_shows_window(c, w))
        .count() as u32;
    format!("{n}").into()
}

/// Callback for `window_active_clients_list`.
pub fn format_cb_window_active_clients_list(ft: &format_tree) -> format_table_type {
    let Some(w) = ft.winlink_id().and_then(winlink_window) else {
        return format_table_type::None;
    };

    let mut list = FormatList::default();
    for c in all_client_ids().filter(|&c| format_client_shows_window(c, w)) {
        list.push(format_client_list_name(c));
    }
    list.into_value()
}

/// Callback for `window_layout`.
pub fn format_cb_window_layout(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        let c = ft.client_ptr();
        let w = ft.w_ptr();

        if w.is_null() {
            return format_table_type::None;
        }

        layout_dump(window_id_of(w), false, layout_client_flags(c)).map_or_default(Into::into)
    }
}

/// Callback for `window_visible_layout`.
pub fn format_cb_window_visible_layout(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        let c = ft.client_ptr();
        let w = ft.w_ptr();

        if w.is_null() {
            return format_table_type::None;
        }

        layout_dump(window_id_of(w), true, layout_client_flags(c)).map_or_default(Into::into)
    }
}

/// Callback for `pane_start_command`.
pub fn format_cb_start_command(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        // SAFETY: argv has argc strings that each end with a NUL, and the pane keeps them until it
        // is freed.
        unsafe { cmd_stringify_argv(wp.argc, wp.argv) }.into()
    })
    .unwrap_or_default()
}

/// The arguments of a command in single quotes, separated by blanks.
fn quote_command_list<'a>(argv: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let quoted: Vec<Vec<u8>> = argv.into_iter().map(quote_shell_single).collect();
    quoted.join(&b' ')
}

/// Callback for `pane_start_command_list`.
pub fn format_cb_start_command_list(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.argc <= 0 || wp.argv.is_null() {
            return "".into();
        }
        // SAFETY: argv has argc strings that each end with a NUL, and the pane keeps them until it
        // is freed.
        let argv: Vec<&[u8]> = (0..wp.argc as usize)
            .map(|i| unsafe { CStr::from_ptr((*wp.argv.add(i)).cast()).to_bytes() })
            .collect();
        format_table_type::Bytes(quote_command_list(argv))
    })
    .unwrap_or_default()
}

/// Callback for `pane_start_path`.
pub fn format_cb_start_path(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.cwd.is_null() {
            return "".into();
        }
        // SAFETY: the working directory of a pane is a C string that the pane keeps until it is
        // freed.
        format_table_type::Bytes(unsafe { CStr::from_ptr(wp.cwd.cast()) }.to_bytes().to_vec())
    })
    .unwrap_or_default()
}

/// Callback for `pane_current_command`.
pub fn format_cb_current_command(ft: &format_tree) -> format_table_type {
    // Copy what the callback needs out of the pane: the process and the shell are asked outside the
    // scope of the table.
    let Some((fd, tty, argv, shell)) = ft
        .with_pane(|wp| {
            if wp.shell.is_null() {
                return None;
            }
            // SAFETY: as in `format_cb_start_command`. The shell of a pane is a C string that the
            // pane keeps until it is freed.
            let (argv, shell) = unsafe {
                (
                    cmd_stringify_argv(wp.argc, wp.argv),
                    CStr::from_ptr(wp.shell.cast()).to_bytes().to_vec(),
                )
            };
            Some((wp.fd, wp.tty, argv, shell))
        })
        .flatten()
    else {
        return format_table_type::None;
    };

    // SAFETY: the function gives null or a string that it allocated, and that is freed here.
    let mut cmd = unsafe {
        let p = osdep_get_name(fd, tty.as_ptr());
        let name = (!p.is_null()).then(|| CStr::from_ptr(p.cast()).to_bytes().to_vec());
        free_(p);
        name.unwrap_or_default()
    };
    if cmd.is_empty() {
        // A name with a NUL ends there, as for a C string.
        cmd = until_nul(argv.as_bytes()).to_vec();
        if cmd.is_empty() {
            cmd = shell;
        }
    }
    parse_window_name(&cmd).into()
}

/// Callback for `pane_current_path`.
pub fn format_cb_current_path(ft: &format_tree) -> format_table_type {
    let Some(fd) = ft.with_pane(|wp| wp.fd) else {
        return format_table_type::None;
    };

    // SAFETY: the function gives null or a C string in a buffer that stays until the next call,
    // and the string is copied here.
    let cwd = unsafe {
        let cwd = osdep_get_cwd(fd);
        (!cwd.is_null()).then(|| CStr::from_ptr(cwd.cast()).to_bytes().to_vec())
    };
    cwd.map_or_default(format_table_type::Bytes)
}

/// The size of a grid line in tmux 3.8. A line of retmux has more bytes, but the formats
/// `history_bytes` and `history_all_bytes` count the size of C, so that their numbers stay the
/// same.
const C_GRID_LINE_SIZE: usize = 40;

/// Callback for `history_bytes`.
pub fn format_cb_history_bytes(ft: &format_tree) -> format_table_type {
    ft.with_pane_mut(|wp| {
        let gd = wp.base.grid_mut();
        let mut size: usize = 0;

        for i in 0..(gd.hsize + gd.sy) {
            let gl = grid_get_line(gd, i);
            size += gl.cellsize as usize * std::mem::size_of::<grid_cell_entry>();
            size += gl.extdsize() as usize * std::mem::size_of::<grid_extd_entry>();
        }
        size += (gd.hsize + gd.sy) as usize * C_GRID_LINE_SIZE;

        format!("{size}").into()
    })
    .unwrap_or_default()
}

/// Callback for `history_all_bytes`.
pub fn format_cb_history_all_bytes(ft: &format_tree) -> format_table_type {
    ft.with_pane_mut(|wp| {
        let gd = wp.base.grid_mut();
        let lines = gd.hsize + gd.sy;
        let mut cells = 0u32;
        let mut extended_cells = 0;

        for i in 0..lines {
            let gl = grid_get_line(gd, i);
            cells += gl.cellsize as u32;
            extended_cells += gl.extdsize();
        }

        format!(
            "{},{},{},{},{},{}",
            lines,
            lines as usize * C_GRID_LINE_SIZE,
            cells,
            cells as usize * std::mem::size_of::<grid_cell_entry>(),
            extended_cells,
            extended_cells as usize * std::mem::size_of::<grid_extd_entry>(),
        )
        .into()
    })
    .unwrap_or_default()
}

/// Callback for `pane_tabs`.
pub fn format_cb_pane_tabs(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        let mut list = FormatList::default();
        for i in 0..wp.base.grid().sx {
            if wp.base.tabs.as_ref().unwrap().bit_test(i) {
                list.push(i);
            }
        }
        list.into_value()
    })
    .unwrap_or_default()
}

/// Callback for `pane_fg`.
pub fn format_cb_pane_fg(ft: &format_tree) -> format_table_type {
    format_pane_default_colour(ft, |gc| gc.fg)
}

/// Callback for `pane_flags`.
pub fn format_cb_pane_flags(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.wp_ptr().is_null() {
            return window_pane_printable_flags(ft.wp_ptr()).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_floating_flag`.
pub fn format_cb_pane_floating_flag(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id))
        .map_or_default(|wp| format_flag(layout_pane_is_floating(wp)))
}

/// Callback for `pane_modal_flag`.
pub fn format_cb_pane_modal_flag(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id))
        .map_or_default(|wp| format_flag(pane_window_id(wp).and_then(window_modal_id) == Some(wp)))
}

/// Callback for `pane_bg`.
pub fn format_cb_pane_bg(ft: &format_tree) -> format_table_type {
    format_pane_default_colour(ft, |gc| gc.bg)
}

/// Callback for `session_group_list`.
pub fn format_cb_session_group_list(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        let s = ft.s_ptr();
        if s.is_null() {
            return format_table_type::None;
        }

        let sg = session_group_contains(s);
        if sg.is_null() {
            return format_table_type::None;
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        for loop_ in session_group_sessions(sg).map(NonNull::as_ptr) {
            if EVBUFFER_LENGTH(buffer) > 0 {
                evbuffer_add(buffer, c!(",").cast(), 1);
            }
            evbuffer_add_printf!(buffer, "{}", (*loop_).name);
        }

        let size = EVBUFFER_LENGTH(buffer);
        let result = if size != 0 {
            evbuffer_to_string(buffer).into()
        } else {
            format_table_type::None
        };
        evbuffer_free(buffer);
        result
    }
}

/// Callback for `session_group_attached_list`.
pub fn format_cb_session_group_attached_list(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        let s = ft.s_ptr();
        if s.is_null() {
            return format_table_type::None;
        }

        let sg = session_group_contains(s);
        if sg.is_null() {
            return format_table_type::None;
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        for loop_ in all_clients().map(NonNull::as_ptr) {
            let client_session = (*loop_).session;
            if client_session.is_null() {
                continue;
            }

            for session_loop in session_group_sessions(sg).map(NonNull::as_ptr) {
                if session_loop == client_session {
                    if EVBUFFER_LENGTH(buffer) > 0 {
                        evbuffer_add(buffer, c!(",").cast(), 1);
                    }
                    evbuffer_add_printf!(buffer, "{}", _s((*loop_).name));
                }
            }
        }

        let size = EVBUFFER_LENGTH(buffer);
        let result = if size != 0 {
            evbuffer_to_string(buffer).into()
        } else {
            format_table_type::None
        };
        evbuffer_free(buffer);
        result
    }
}

/// Callback for `pane_in_mode`.
pub fn format_cb_pane_in_mode(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        let wp = ft.wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }

        let n = window_pane_mode_count(wp);

        format!("{n}").into()
    }
}

/// Callback for `pane_at_top`.
pub fn format_cb_pane_at_top(ft: &format_tree) -> format_table_type {
    let Some((id, yoff)) = ft.with_pane(|wp| (PaneId(wp.id), wp.yoff)) else {
        return format_table_type::None;
    };
    let status = i64::from(window_pane_get_pane_status_id(id));
    format_flag(if status == pane_status::PANE_STATUS_TOP as i64 {
        yoff == 1
    } else {
        yoff == 0
    })
}

/// Callback for `pane_at_bottom`.
pub fn format_cb_pane_at_bottom(ft: &format_tree) -> format_table_type {
    let Some((id, yoff, sy)) = ft.with_pane(|wp| (PaneId(wp.id), wp.yoff, wp.sy)) else {
        return format_table_type::None;
    };
    // C reads the window without a check: a pane has one while it is in the window.
    let Some(wsy) =
        pane_window_id(id).and_then(|w| with_state(|st| st.windows.with_any(w, |w| w.sy)))
    else {
        return format_table_type::None;
    };
    let status = i64::from(window_pane_get_pane_status_id(id));
    let bottom = yoff as i64 + sy as i64;
    format_flag(if status == pane_status::PANE_STATUS_BOTTOM as i64 {
        bottom == wsy as i64 - 1
    } else {
        bottom == wsy as i64
    })
}

/// Callback for `cursor_character`.
pub fn format_cb_cursor_character(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        let gc = grid_view_get_cell(wp.base.grid(), wp.base.cx, wp.base.cy);
        if gc.flags.intersects(grid_flag::PADDING) {
            return format_table_type::None;
        }
        format!("{1:0$}", gc.data.size as usize, _b(&gc.data.data)).into()
    })
    .unwrap_or_default()
}

/// Callback for `mouse_word`.
pub fn format_cb_mouse_word(ft: &format_tree) -> format_table_type {
    let Some((wp, x, y)) = format_mouse_place(ft) else {
        return format_table_type::None;
    };
    if window_pane_has_mode_id(wp) {
        if window_pane_mode_id(wp) != WINDOW_PANE_NO_MODE {
            // SAFETY: the pane is live (`format_mouse_place` found it) and has a mode that is not
            // the plain mode. The copy mode function reads the pane and its mode data only.
            return unsafe { window_copy_get_word(pane_ptr(wp), x, y) }.into();
        }
        return format_table_type::None;
    }
    with_state(|st| {
        st.panes.with_any(wp, |p| {
            let gd = p.base.grid();
            format_grid_word_of(gd, x, gd.hsize + y).into()
        })
    })
    .unwrap_or_default()
}

/// Callback for `mouse_hyperlink`.
pub fn format_cb_mouse_hyperlink(ft: &format_tree) -> format_table_type {
    let Some((wp, x, y)) = format_mouse_place(ft) else {
        return format_table_type::None;
    };
    if window_pane_has_mode_id(wp) {
        if window_pane_mode_id(wp) != WINDOW_PANE_NO_MODE {
            // SAFETY: as in `format_cb_mouse_word`.
            return unsafe { window_copy_get_hyperlink(pane_ptr(wp), x, y) }
                .map_or_default(Into::into);
        }
        return format_table_type::None;
    }
    with_state(|st| {
        st.panes.with_any(wp, |p| {
            let gd = p.base.grid();
            format_pane_screen(p, |screen| {
                format_grid_hyperlink_of(gd, x, gd.hsize + y, screen).map_or_default(Into::into)
            })
            .unwrap_or_default()
        })
    })
    .unwrap_or_default()
}

/// Callback for `mouse_line`.
pub fn format_cb_mouse_line(ft: &format_tree) -> format_table_type {
    let Some((wp, x, y)) = format_mouse_place(ft) else {
        return format_table_type::None;
    };
    let _ = x;
    if window_pane_has_mode_id(wp) {
        if window_pane_mode_id(wp) != WINDOW_PANE_NO_MODE {
            // SAFETY: as in `format_cb_mouse_word`.
            return unsafe { window_copy_get_line(pane_ptr(wp), y) }.into();
        }
        return format_table_type::None;
    }
    with_state(|st| {
        st.panes.with_any(wp, |p| {
            let gd = p.base.grid();
            format_grid_line_of(gd, gd.hsize + y).into()
        })
    })
    .unwrap_or_default()
}

/// Callback for `mouse_status_line`.
pub fn format_cb_mouse_status_line(ft: &format_tree) -> format_table_type {
    if !ft.m.valid || ft.with_started_tty(|_| ()).is_none() {
        return format_table_type::None;
    }

    let y = if ft.m.statusat == 0 && ft.m.y < ft.m.statuslines {
        ft.m.y
    } else if ft.m.statusat > 0 && ft.m.y >= ft.m.statusat as u32 {
        ft.m.y - ft.m.statusat as u32
    } else {
        return format_table_type::None;
    };

    format!("{y}").into()
}

/// Callback for `mouse_status_range`.
pub fn format_cb_mouse_status_range(ft: &format_tree) -> format_table_type {
    if !ft.m.valid || ft.with_started_tty(|_| ()).is_none() {
        return format_table_type::None;
    }

    let (x, y) = if ft.m.statusat == 0 && ft.m.y < ft.m.statuslines {
        (ft.m.x, ft.m.y)
    } else if ft.m.statusat > 0 && ft.m.y >= ft.m.statusat as u32 {
        (ft.m.x, ft.m.y - ft.m.statusat as u32)
    } else {
        return format_table_type::None;
    };

    let sr = ft
        .with_client(|c| style_ranges_get_range(&c.status.entries.get(y as usize)?.ranges, x))
        .flatten();
    let Some(sr) = sr else {
        return format_table_type::None;
    };

    match sr.type_ {
        style_range_type::STYLE_RANGE_NONE => format_table_type::None,
        style_range_type::STYLE_RANGE_LEFT => "left".into(),
        style_range_type::STYLE_RANGE_RIGHT => "right".into(),
        style_range_type::STYLE_RANGE_PANE => "pane".into(),
        style_range_type::STYLE_RANGE_WINDOW => "window".into(),
        style_range_type::STYLE_RANGE_SESSION => "session".into(),
        style_range_type::STYLE_RANGE_USER => format!("{}", _b(&sr.string)).into(),
        style_range_type::STYLE_RANGE_CONTROL => "control".into(),
    }
}

pub fn format_cb_alternate_on(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.base.saved_grid.is_some()))
        .unwrap_or_default()
}

pub fn format_cb_alternate_saved_x(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.saved_cx).into())
        .unwrap_or_default()
}

pub fn format_cb_alternate_saved_y(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.saved_cy).into())
        .unwrap_or_default()
}

/// Callback for `bracket_paste_flag`.
pub fn format_cb_bracket_paste_flag(ft: &format_tree) -> format_table_type {
    format_screen_mode_flag(ft, mode_flag::MODE_BRACKETPASTE)
}

pub fn format_cb_buffer_name(ft: &format_tree) -> format_table_type {
    ft.with_buffer(|pb| pb.name.clone().into())
        .unwrap_or_default()
}

pub fn format_cb_buffer_sample(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.pb_ptr().is_null() {
            return paste_make_sample(ft.pb_ptr()).into();
        }
        format_table_type::None
    }
}

/// Callback for `buffer_full`.
pub fn format_cb_buffer_full(ft: &format_tree) -> format_table_type {
    ft.with_buffer(|pb| {
        // Like xstrndup, stop at a NUL.
        String::from_utf8_lossy(until_nul(&pb.data))
            .into_owned()
            .into()
    })
    .unwrap_or_default()
}

pub fn format_cb_buffer_size(ft: &format_tree) -> format_table_type {
    ft.with_buffer(|pb| format!("{}", pb.data.len()).into())
        .unwrap_or_default()
}

pub fn format_cb_client_cell_height(ft: &format_tree) -> format_table_type {
    ft.with_started_tty(|tty| format!("{}", tty.ypixel).into())
        .unwrap_or_default()
}

pub fn format_cb_client_cell_width(ft: &format_tree) -> format_table_type {
    ft.with_started_tty(|tty| format!("{}", tty.xpixel).into())
        .unwrap_or_default()
}

/// Callback for `client_colours`.
pub fn format_cb_client_colours(ft: &format_tree) -> format_table_type {
    ft.c.and_then(client_fields::client_tty_colours)
        .map_or_default(|colours| format!("{colours}").into())
}

pub fn format_cb_client_control_mode(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format_flag(c.flags.intersects(client_flag::CONTROL)))
        .unwrap_or_default()
}

pub fn format_cb_client_discarded(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format!("{}", c.discarded).into())
        .unwrap_or_default()
}

pub fn format_cb_client_flags(ft: &format_tree) -> format_table_type {
    ft.c.and_then(client_fields::client_flags_text)
        .map_or_default(|flags| format!("{}", _b(&flags)).into())
}

pub fn format_cb_client_height(ft: &format_tree) -> format_table_type {
    ft.with_started_tty(|tty| format!("{}", tty.sy).into())
        .unwrap_or_default()
}

pub fn format_cb_client_key_table(ft: &format_tree) -> format_table_type {
    // A client with no key table gives no value (C reads the null pointer).
    ft.client_text(ClientText::KeyTable)
        .flatten()
        .map_or_default(|name| format!("{}", _b(&name)).into())
}

pub fn format_cb_client_last_session(ft: &format_tree) -> format_table_type {
    // The session can be gone: the key has no value then. The check compares the pointer with
    // the live sessions and reads nothing through it.
    ft.with_client(|c| {
        (!c.last_session.is_null() && session_alive(c.last_session))
            .then(|| client_last_session_id(c))
            .flatten()
    })
    .flatten()
    .and_then(|s| with_state(|st| st.sessions.with(s, |s| format!("{}", s.name))))
    .map_or_default(Into::into)
}

pub fn format_cb_client_name(ft: &format_tree) -> format_table_type {
    ft.client_text(ClientText::Name)
        .flatten()
        .map_or_default(|name| format!("{}", _b(&name)).into())
}

pub fn format_cb_client_pid(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format!("{}", c.pid as c_long).into())
        .unwrap_or_default()
}

/// Callback for `client_prefix`.
pub fn format_cb_client_prefix(ft: &format_tree) -> format_table_type {
    let Some(c) = ft.c else {
        return format_table_type::None;
    };
    // A client with no key table gives no value (C reads the null pointer).
    let (Some(Some(table)), Some(default)) = (
        client_fields::client_text(c, ClientText::KeyTable),
        client_fields::client_default_key_table(c),
    ) else {
        return format_table_type::None;
    };
    format_flag(table != default)
}

pub fn format_cb_client_readonly(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format_flag(c.flags.intersects(client_flag::READONLY)))
        .unwrap_or_default()
}

pub fn format_cb_client_session(ft: &format_tree) -> format_table_type {
    ft.with_client(client_session_id)
        .flatten()
        .and_then(|s| with_state(|st| st.sessions.with_any(s, |s| format!("{}", s.name))))
        .map_or_default(Into::into)
}

pub fn format_cb_client_termfeatures(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| tty_get_features(c.term_features).into())
        .unwrap_or_default()
}

pub fn format_cb_client_termname(ft: &format_tree) -> format_table_type {
    ft.client_text(ClientText::TermName)
        .flatten()
        .map_or_default(|name| format!("{}", _b(&name)).into())
}

pub fn format_cb_client_termtype(ft: &format_tree) -> format_table_type {
    match ft.client_text(ClientText::TermType) {
        None => format_table_type::None,
        Some(None) => "".into(),
        Some(Some(term_type)) => format!("{}", _b(&term_type)).into(),
    }
}

/// Callback for `client_theme`.
pub fn format_cb_client_theme(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| match c.theme {
        client_theme::THEME_DARK => "dark".into(),
        client_theme::THEME_LIGHT => "light".into(),
        client_theme::THEME_UNKNOWN => format_table_type::None,
    })
    .unwrap_or_default()
}

pub fn format_cb_client_tty(ft: &format_tree) -> format_table_type {
    ft.client_text(ClientText::TtyName)
        .flatten()
        .map_or_default(|name| format!("{}", _b(&name)).into())
}

pub fn format_cb_client_uid(ft: &format_tree) -> format_table_type {
    match ft.c.and_then(client_fields::client_peer_uid) {
        Some(uid) if uid != -1_i32 as uid_t => format!("{}", uid as c_long).into(),
        _ => format_table_type::None,
    }
}

pub fn format_cb_client_user(ft: &format_tree) -> format_table_type {
    let Some(c) = ft.c else {
        return format_table_type::None;
    };
    if let Some(Some(user)) = client_fields::client_text(c, ClientText::User) {
        return format!("{}", _b(&user)).into();
    }
    let Some(uid) = client_fields::client_peer_uid(c) else {
        return format_table_type::None;
    };
    if uid == -1_i32 as uid_t {
        return format_table_type::None;
    }
    let Some(name) = user_name(uid) else {
        return format_table_type::None;
    };
    // The client keeps the name, so the next format does not look it up again.
    client_fields::client_set_user(c, &name);
    format!("{}", _b(&name)).into()
}

pub fn format_cb_client_utf8(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format_flag(c.flags.intersects(client_flag::UTF8)))
        .unwrap_or_default()
}

pub fn format_cb_client_width(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format!("{}", c.tty.sx).into())
        .unwrap_or_default()
}

pub fn format_cb_client_written(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format!("{}", c.written).into())
        .unwrap_or_default()
}

/// Callback for `config_files`.
pub fn format_cb_config_files(_ft: &format_tree) -> format_table_type {
    CFG_FILES
        .lock()
        .unwrap()
        .iter()
        .map(|file| file.to_string_lossy())
        .collect::<Vec<_>>()
        .join(",")
        .into()
}

/// Callback for `cursor_colour`.
pub fn format_cb_cursor_colour(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        format_pane_screen(wp, |screen| {
            if screen.ccolour != -1 {
                colour_tostring(screen.ccolour).into_owned().into()
            } else {
                colour_tostring(screen.default_ccolour).into_owned().into()
            }
        })
    })
    .flatten()
    .unwrap_or_default()
}

/// Callback for `cursor_shape`.
pub fn format_cb_cursor_shape(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        format_pane_screen(wp, |screen| match screen.cstyle {
            screen_cursor_style::SCREEN_CURSOR_BLOCK => "block".into(),
            screen_cursor_style::SCREEN_CURSOR_UNDERLINE => "underline".into(),
            screen_cursor_style::SCREEN_CURSOR_BAR => "bar".into(),
            _ => "default".into(),
        })
    })
    .flatten()
    .unwrap_or_default()
}

/// Callback for `cursor_very_visible`.
pub fn format_cb_cursor_very_visible(ft: &format_tree) -> format_table_type {
    format_screen_mode_flag(ft, mode_flag::MODE_CURSOR_VERY_VISIBLE)
}

/// Callback for `cursor_blinking`.
pub fn format_cb_cursor_blinking(ft: &format_tree) -> format_table_type {
    format_screen_mode_flag(ft, mode_flag::MODE_CURSOR_BLINKING)
}

/// Callback for `cursor_flag`.
pub fn format_cb_cursor_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_CURSOR)
}

/// Callback for `cursor_x`.
pub fn format_cb_cursor_x(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.cx).into())
        .unwrap_or_default()
}

/// Callback for `cursor_y`.
pub fn format_cb_cursor_y(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.cy).into())
        .unwrap_or_default()
}

/// Callback for `history_added`.
pub fn format_cb_history_added(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.grid().scroll_added).into())
        .unwrap_or_default()
}

/// Callback for `history_collected`.
pub fn format_cb_history_collected(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.grid().scroll_collected).into())
        .unwrap_or_default()
}

/// Callback for `history_generation`.
pub fn format_cb_history_generation(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.grid().scroll_generation).into())
        .unwrap_or_default()
}

/// Callback for `history_limit`.
pub fn format_cb_history_limit(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.grid().hlimit).into())
        .unwrap_or_default()
}

/// Callback for `history_size`.
pub fn format_cb_history_size(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.grid().hsize).into())
        .unwrap_or_default()
}

/// Callback for `insert_flag`.
pub fn format_cb_insert_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_INSERT)
}

/// Callback for `keypad_cursor_flag`.
pub fn format_cb_keypad_cursor_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_KCURSOR)
}

/// Callback for `keypad_flag`.
pub fn format_cb_keypad_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_KKEYPAD)
}

/// Callback for `mouse_all_flag`.
pub fn format_cb_mouse_all_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_MOUSE_ALL)
}

/// Callback for `mouse_any_flag`.
pub fn format_cb_mouse_any_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, ALL_MOUSE_MODES)
}

/// Callback for `mouse_button_flag`.
pub fn format_cb_mouse_button_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_MOUSE_BUTTON)
}

/// Callback for `mouse_pane`.
pub fn format_cb_mouse_pane(ft: &format_tree) -> format_table_type {
    if !ft.m.valid {
        return format_table_type::None;
    }
    format_mouse_pane(&ft.m).map_or_default(|wp| format!("%{}", wp.0).into())
}

/// Callback for `mouse_sgr_flag`.
pub fn format_cb_mouse_sgr_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_MOUSE_SGR)
}

/// Callback for `mouse_standard_flag`.
pub fn format_cb_mouse_standard_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_MOUSE_STANDARD)
}

/// Callback for `mouse_utf8_flag`.
pub fn format_cb_mouse_utf8_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_MOUSE_UTF8)
}

/// Callback for `mouse_x`.
pub fn format_cb_mouse_x(ft: &format_tree) -> format_table_type {
    if !ft.m.valid {
        return format_table_type::None;
    }
    if let Some((x, _)) = format_mouse_pane(&ft.m).and_then(|wp| mouse_at(wp, &ft.m, false)) {
        return format!("{x}").into();
    }
    if ft.with_started_tty(|_| ()).is_some() {
        if ft.m.statusat == 0 && ft.m.y < ft.m.statuslines {
            return format!("{}", ft.m.x).into();
        }
        if ft.m.statusat > 0 && ft.m.y >= ft.m.statusat as u32 {
            return format!("{}", ft.m.x).into();
        }
    }
    format_table_type::None
}

/// Callback for `mouse_y`.
pub fn format_cb_mouse_y(ft: &format_tree) -> format_table_type {
    if !ft.m.valid {
        return format_table_type::None;
    }
    if let Some((_, y)) = format_mouse_pane(&ft.m).and_then(|wp| mouse_at(wp, &ft.m, false)) {
        return format!("{y}").into();
    }
    if ft.with_started_tty(|_| ()).is_some() {
        if ft.m.statusat == 0 && ft.m.y < ft.m.statuslines {
            return format!("{}", ft.m.y).into();
        }
        if ft.m.statusat > 0 && ft.m.y >= ft.m.statusat as u32 {
            return format!("{}", ft.m.y - ft.m.statusat as u32).into();
        }
    }
    format_table_type::None
}

/// Callback for `next_session_id`.
pub fn format_cb_next_session_id(_ft: &format_tree) -> format_table_type {
    let value = peek_next_session_id();
    format!("${value}").into()
}

/// Callback for `origin_flag`.
pub fn format_cb_origin_flag(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.base.mode.intersects(mode_flag::MODE_ORIGIN)))
        .unwrap_or_default()
}

/// Callback for `synchronized_output_flag`.
pub fn format_cb_synchronized_output_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_SYNC)
}

/// Callback for `pane_private_modes`: the DEC private modes that are on, in table order.
pub fn format_cb_pane_private_modes(ft: &format_tree) -> format_table_type {
    const TABLE: [(mode_flag, u32); 14] = [
        (mode_flag::MODE_KCURSOR, 1),           // DECCKM
        (mode_flag::MODE_ORIGIN, 6),            // DECOM
        (mode_flag::MODE_WRAP, 7),              // DECAWM
        (mode_flag::MODE_CURSOR_BLINKING, 12),  // cursor blinking
        (mode_flag::MODE_CURSOR, 25),           // DECTCEM
        (mode_flag::MODE_MOUSE_STANDARD, 1000), // mouse normal tracking
        (mode_flag::MODE_MOUSE_BUTTON, 1002),   // mouse button tracking
        (mode_flag::MODE_MOUSE_ALL, 1003),      // mouse any tracking
        (mode_flag::MODE_FOCUSON, 1004),        // focus reporting
        (mode_flag::MODE_MOUSE_UTF8, 1005),     // mouse: UTF-8
        (mode_flag::MODE_MOUSE_SGR, 1006),      // mouse: SGR
        (mode_flag::MODE_BRACKETPASTE, 2004),   // bracketed paste
        (mode_flag::MODE_SYNC, 2026),           // synchronized output
        (mode_flag::MODE_THEME_UPDATES, 2031),  // theme update notifications
    ];

    ft.with_pane(|wp| {
        let mode = wp.base.mode;

        let mut value = String::new();
        for (flag, number) in TABLE {
            if !mode.contains(flag) {
                continue;
            }
            // Only report cursor blinking when set by the application, not when it comes from
            // the cursor-style option.
            if flag == mode_flag::MODE_CURSOR_BLINKING
                && !mode.contains(mode_flag::MODE_CURSOR_BLINKING_SET)
            {
                continue;
            }
            if !value.is_empty() {
                value.push(',');
            }
            value.push_str(&number.to_string());
        }
        value.into()
    })
    .unwrap_or_default()
}

/// Callback for `pane_active`.
pub fn format_cb_pane_active(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id))
        .map_or_default(|wp| format_flag(pane_window_id(wp).and_then(window_active_id) == Some(wp)))
}

/// Callback for `pane_agent_session` (retmux only): the session ID that the agent of the pane
/// reported, empty when there is none.
pub fn format_cb_pane_agent_session(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id)).map_or_default(|wp| {
        agent_session(wp)
            .map_or_else(String::new, |(_, id)| {
                String::from_utf8_lossy(&id).into_owned()
            })
            .into()
    })
}

/// Callback for `pane_agent_state` (retmux only): empty when the pane is not an agent.
pub fn format_cb_pane_agent_state(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id))
        .map_or_default(|wp| agent_state(wp).map_or("", AgentState::as_str).into())
}

/// Callback for `window_agent_state` (retmux only): the most urgent state of the agents of the
/// window, empty when it has no agent.
pub fn format_cb_window_agent_state(ft: &format_tree) -> format_table_type {
    // The window must be in the table (live or closed), as for the other window keys.
    ft.with_window(|w| WindowId(w.id))
        .map_or_default(|w| window_agent_state(w).map_or("", AgentState::as_str).into())
}

/// Callback for `pane_at_left`.
pub fn format_cb_pane_at_left(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.xoff == 0))
        .unwrap_or_default()
}

/// Callback for `pane_at_right`.
pub fn format_cb_pane_at_right(ft: &format_tree) -> format_table_type {
    let Some((id, xoff, sx)) = ft.with_pane(|wp| (PaneId(wp.id), wp.xoff, wp.sx)) else {
        return format_table_type::None;
    };
    let Some(wsx) =
        pane_window_id(id).and_then(|w| with_state(|st| st.windows.with_any(w, |w| w.sx)))
    else {
        return format_table_type::None;
    };
    format_flag(xoff as i64 + sx as i64 == wsx as i64)
}

/// Callback for `pane_bottom`.
pub fn format_cb_pane_bottom(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.yoff + wp.sy as i32 - 1).into())
        .unwrap_or_default()
}

/// Callback for `pane_dead`.
pub fn format_cb_pane_dead(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        format_flag(wp.fd == -1 && wp.flags.intersects(window_pane_flags::PANE_STATUSREADY))
    })
    .unwrap_or_default()
}

/// Callback for `pane_dead_signal`.
pub fn format_cb_pane_dead_signal(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.flags.intersects(window_pane_flags::PANE_STATUSREADY) && WIFSIGNALED(wp.status) {
            format!("{}", WTERMSIG(wp.status)).into()
        } else {
            format_table_type::None
        }
    })
    .unwrap_or_default()
}

/// Callback for `pane_dead_status`.
pub fn format_cb_pane_dead_status(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.flags.intersects(window_pane_flags::PANE_STATUSREADY) && WIFEXITED(wp.status) {
            format!("{}", WEXITSTATUS(wp.status)).into()
        } else {
            format_table_type::None
        }
    })
    .unwrap_or_default()
}

/// Callback for `pane_dead_time`.
pub fn format_cb_pane_dead_time(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.flags.intersects(window_pane_flags::PANE_STATUSDRAWN) {
            format_table_type::Time(wp.dead_time)
        } else {
            format_table_type::None
        }
    })
    .unwrap_or_default()
}

/// Time of a pane as a format table value, or none if it is not set.
fn format_pane_time(t: time_t) -> format_table_type {
    if t != 0 {
        return format_table_type::Time(timeval {
            tv_sec: t,
            tv_usec: 0,
        });
    }
    format_table_type::None
}

/// Callback for `pane_last_output_time`.
pub fn format_cb_pane_last_output_time(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_pane_time(wp.last_output_time))
        .unwrap_or_default()
}

/// Callback for `pane_output_generation`.
pub fn format_cb_pane_output_generation(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.output_generation).into())
        .unwrap_or_default()
}

/// Callback for `pane_last_prompt_time`.
pub fn format_cb_pane_last_prompt_time(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_pane_time(wp.last_prompt_time))
        .unwrap_or_default()
}

/// Callback for `pane_command_start_time`.
pub fn format_cb_pane_command_start_time(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_pane_time(wp.cmd_start_time))
        .unwrap_or_default()
}

/// Callback for `pane_command_end_time`.
pub fn format_cb_pane_command_end_time(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_pane_time(wp.cmd_end_time))
        .unwrap_or_default()
}

/// Callback for `pane_command_running`.
pub fn format_cb_pane_command_running(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        format!(
            "{}",
            wp.flags.intersects(window_pane_flags::PANE_CMDRUNNING) as i32
        )
        .into()
    })
    .unwrap_or_default()
}

/// Callback for `pane_command_duration`.
pub fn format_cb_pane_command_duration(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.cmd_start_time == 0 {
            return format_table_type::None;
        }
        let mut end = if wp.flags.intersects(window_pane_flags::PANE_CMDRUNNING) {
            libc::time(null_mut())
        } else {
            wp.cmd_end_time
        };
        if end < wp.cmd_start_time {
            end = wp.cmd_start_time;
        }
        // end >= start, and both are positive times: no overflow
        format!("{}", end - wp.cmd_start_time).into()
    })
    .unwrap_or_default()
}

/// Callback for `pane_command_status`.
pub fn format_cb_pane_command_status(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.cmd_status != -1 {
            format!("{}", wp.cmd_status).into()
        } else {
            format_table_type::None
        }
    })
    .unwrap_or_default()
}

/// Callback for `pane_format`.
pub fn format_cb_pane_format(ft: &format_tree) -> format_table_type {
    format_flag(ft.type_ == format_type::FORMAT_TYPE_PANE)
}

/// Callback for `pane_height`.
pub fn format_cb_pane_height(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.sy).into())
        .unwrap_or_default()
}

/// Callback for `pane_id`.
pub fn format_cb_pane_id(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("%{}", wp.id).into())
        .unwrap_or_default()
}

/// Callback for `pane_index`.
pub fn format_cb_pane_index(ft: &format_tree) -> format_table_type {
    let (idx, found) = window_pane_index_id(ft.wp.unwrap_or(PaneId(0)));
    if ft.with_pane(|_| ()).is_some() && found {
        format!("{idx}").into()
    } else {
        format_table_type::None
    }
}

/// Callback for `pane_input_off`.
pub fn format_cb_pane_input_off(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.flags.intersects(window_pane_flags::PANE_INPUTOFF)))
        .unwrap_or_default()
}

/// Callback for `pane_unseen_changes`.
pub fn format_cb_pane_unseen_changes(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.flags.intersects(window_pane_flags::PANE_UNSEENCHANGES)))
        .unwrap_or_default()
}

/// Callback for `pane_key_mode`.
pub fn format_cb_pane_key_mode(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.screen.is_null() {
            return format_table_type::None;
        }
        // SAFETY: the screen of a pane is its base screen or the screen of its first mode, and the
        // pane keeps both while it is in the table.
        match unsafe { (*wp.screen).mode } & EXTENDED_KEY_MODES {
            mode_flag::MODE_KEYS_EXTENDED => "Ext 1".into(),
            mode_flag::MODE_KEYS_EXTENDED_2 => "Ext 2".into(),
            _ => "VT10x".into(),
        }
    })
    .unwrap_or_default()
}

/// Callback for `pane_last`.
pub fn format_cb_pane_last(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id)).map_or_default(|wp| {
        let first = pane_window_id(wp)
            .and_then(|w| window_pane_ids_of(w, PaneList::LastPanes).first().copied());
        format_flag(first == Some(wp))
    })
}

/// Callback for `pane_left`.
pub fn format_cb_pane_left(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.xoff).into())
        .unwrap_or_default()
}

/// Callback for `pane_marked`.
pub fn format_cb_pane_marked(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| PaneId(wp.id)).map_or_default(|wp| {
        let marked = marked_state();
        format_flag(marked.is_valid() && marked.wp == Some(wp))
    })
}

/// Callback for `pane_marked_set`.
pub fn format_cb_pane_marked_set(ft: &format_tree) -> format_table_type {
    ft.with_pane(|_| format_flag(marked_state().is_valid()))
        .unwrap_or_default()
}

/// Callback for `pane_mode`.
pub fn format_cb_pane_mode(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.wp_ptr().is_null() {
            if let Some(name) = window_pane_mode_name(ft.wp_ptr()) {
                return name.into();
            }
            return format_table_type::None;
        }
        format_table_type::None
    }
}

/// Callback for `pane_path`.
pub fn format_cb_pane_path(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        let Some(path) = wp.base.path() else {
            return "".into();
        };
        format!("{}", String::from_utf8_lossy(path)).into()
    })
    .unwrap_or_default()
}

/// Callback for `pane_pb_progress`.
pub fn format_cb_pane_pb_progress(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.progress_bar.progress).into())
        .unwrap_or_default()
}

/// Callback for `pane_pb_state`.
pub fn format_cb_pane_pb_state(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        match wp.base.progress_bar.state {
            progress_bar_state::PROGRESS_BAR_HIDDEN => "hidden",
            progress_bar_state::PROGRESS_BAR_NORMAL => "normal",
            progress_bar_state::PROGRESS_BAR_ERROR => "error",
            progress_bar_state::PROGRESS_BAR_INDETERMINATE => "indeterminate",
            progress_bar_state::PROGRESS_BAR_PAUSED => "paused",
        }
        .into()
    })
    .unwrap_or_default()
}

/// Callback for `pane_pid`.
pub fn format_cb_pane_pid(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.fd != -1 {
            format!("{}", wp.pid as i64).into()
        } else {
            format_table_type::None
        }
    })
    .unwrap_or_default()
}

/// Callback for `pane_pipe`.
pub fn format_cb_pane_pipe(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.pipe_fd != -1))
        .unwrap_or_default()
}

/// Callback for `pane_pipe_pid`.
pub fn format_cb_pane_pipe_pid(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        if wp.pipe_fd != -1 {
            format!("{}", wp.pipe_pid as i64).into()
        } else {
            format_table_type::None
        }
    })
    .unwrap_or_default()
}

/// Callback for `pane_right`.
pub fn format_cb_pane_right(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.xoff + wp.sx as i32 - 1).into())
        .unwrap_or_default()
}

/// Callback for `pane_search_string`.
pub fn format_cb_pane_search_string(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        wp.searchstr
            .as_ref()
            .map_or_else(|| "".into(), |s| format!("{}", _b(s.to_bytes())).into())
    })
    .unwrap_or_default()
}

/// Callback for `pane_synchronized`.
pub fn format_cb_pane_synchronized(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| {
        // C reads the options without a check: a pane has them while it is not destroyed.
        wp.options.as_ref().map_or(format_table_type::None, |oo| {
            format_flag(oo.get().number("synchronize-panes") != 0)
        })
    })
    .unwrap_or_default()
}

/// Callback for `pane_title`.
pub fn format_cb_pane_title(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", String::from_utf8_lossy(wp.base.title())).into())
        .unwrap_or_default()
}

/// Callback for `pane_top`.
pub fn format_cb_pane_top(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.yoff).into())
        .unwrap_or_default()
}

/// Callback for `pane_tty`.
pub fn format_cb_pane_tty(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", _b(&wp.tty)).into())
        .unwrap_or_default()
}

/// Callback for `pane_unzoomed_height`.
pub fn format_cb_pane_unzoomed_height(ft: &format_tree) -> format_table_type {
    let Some(wpid) = ft.with_pane(|wp| PaneId(wp.id)) else {
        return format_table_type::None;
    };

    let Some((cw, lc, saved)) = layout_pane_unzoomed_cell(wpid) else {
        return format_table_type::None;
    };
    let (Some(g), Some(flags)) = (layout_cell_geometry(cw, lc), layout_cell_flags(cw, lc)) else {
        return format_table_type::None;
    };
    let mut sy = g.sy;
    let floating = flags & LAYOUT_CELL_FLOATING != 0;

    let root = layout_unzoomed_root(cw);
    let status = match pane_window_id(wpid) {
        Some(w) if saved && !floating => window_get_pane_status_id(w),
        _ => window_pane_get_pane_status_id(wpid),
    };
    let status: pane_status = pane_status::try_from(status).unwrap();
    if !floating && root.is_some() && layout_add_horizontal_border(cw, root, lc, status) && sy > 1 {
        sy -= 1;
    }

    format!("{sy}").into()
}

/// Callback for `pane_unzoomed_width`.
pub fn format_cb_pane_unzoomed_width(ft: &format_tree) -> format_table_type {
    let Some((wpid, alternate, sb_w, sb_pad)) = ft.with_pane(|wp| {
        (
            PaneId(wp.id),
            wp.base.saved_grid.is_some(),
            wp.scrollbar_style.width.max(1),
            wp.scrollbar_style.pad.max(0),
        )
    }) else {
        return format_table_type::None;
    };

    let Some((cw, lc, saved)) = layout_pane_unzoomed_cell(wpid) else {
        return format_table_type::None;
    };
    let Some(g) = layout_cell_geometry(cw, lc) else {
        return format_table_type::None;
    };
    let mut sx = g.sx;

    let always = || {
        pane_window_id(wpid).and_then(|w| with_state(|st| st.windows.with_any(w, |w| w.sb)))
            == Some(PANE_SCROLLBARS_ALWAYS)
    };
    if (saved && !alternate && always()) || (!saved && window_pane_scrollbar_reserve_id(wpid)) {
        if i64::from(sx) - i64::from(sb_w) - i64::from(sb_pad) < i64::from(PANE_MINIMUM) {
            sx = PANE_MINIMUM;
        } else {
            sx -= (sb_w + sb_pad) as u32;
        }
    }

    format!("{sx}").into()
}

/// Callback for `pane_width`.
pub fn format_cb_pane_width(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.sx).into())
        .unwrap_or_default()
}

/// Callback for `pane_x`.
pub fn format_cb_pane_x(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.xoff).into())
        .unwrap_or_default()
}

/// Callback for `pane_y`.
pub fn format_cb_pane_y(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.yoff).into())
        .unwrap_or_default()
}

/// Callback for `pane_z`.
pub fn format_cb_pane_z(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        let mut idx = 0;

        if !ft.wp_ptr().is_null() && window_pane_zindex(ft.wp_ptr(), &raw mut idx) == 0 {
            return format!("{idx}").into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_zoomed_flag`.
pub fn format_cb_pane_zoomed_flag(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format_flag(wp.flags.intersects(window_pane_flags::PANE_ZOOMED)))
        .unwrap_or_default()
}

/// Callback for `scroll_region_lower`.
pub fn format_cb_scroll_region_lower(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.rlower).into())
        .unwrap_or_default()
}

/// Callback for `scroll_region_upper`.
pub fn format_cb_scroll_region_upper(ft: &format_tree) -> format_table_type {
    ft.with_pane(|wp| format!("{}", wp.base.rupper).into())
        .unwrap_or_default()
}

/// Callback for `server_sessions`.
pub fn format_cb_server_sessions(_ft: &format_tree) -> format_table_type {
    let n: u32 = with_state(|s| s.sessions.count_live()) as u32;
    format!("{n}").into()
}

/// Callback for `session_active`.
pub fn format_cb_session_active(ft: &format_tree) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };
    ft.with_client(|c| format_flag(client_session_id(c) == Some(s)))
        .unwrap_or_default()
}

/// Is any window of the session of `ft` flagged with `flag`? (None without a session.)
fn format_session_alert_flag(ft: &format_tree, flag: winlink_flags) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };
    format_flag(session_winlink_ids(s).any(|wl| winlink_flags_of(wl).intersects(flag)))
}

/// Callback for `session_activity_flag`.
pub fn format_cb_session_activity_flag(ft: &format_tree) -> format_table_type {
    format_session_alert_flag(ft, winlink_flags::WINLINK_ACTIVITY)
}

/// Callback for `session_bell_flag`.
pub fn format_cb_session_bell_flag(ft: &format_tree) -> format_table_type {
    format_session_alert_flag(ft, winlink_flags::WINLINK_BELL)
}

/// Callback for `session_silence_flag`.
pub fn format_cb_session_silence_flag(ft: &format_tree) -> format_table_type {
    format_session_alert_flag(ft, winlink_flags::WINLINK_SILENCE)
}

/// Callback for `session_attached`.
pub fn format_cb_session_attached(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format!("{}", s.attached).into())
        .unwrap_or_default()
}

/// Callback for `session_format`.
pub fn format_cb_session_format(ft: &format_tree) -> format_table_type {
    format_flag(ft.type_ == format_type::FORMAT_TYPE_SESSION)
}

/// Callback for `session_group`.
pub fn format_cb_session_group(ft: &format_tree) -> format_table_type {
    ft.session_id()
        .and_then(session_group_of)
        .map_or_default(|name| format!("{name}").into())
}

/// Callback for `session_group_attached`.
pub fn format_cb_session_group_attached(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.s_ptr().is_null() {
            let sg = session_group_contains(ft.s_ptr());
            if !sg.is_null() {
                return format!("{}", session_group_attached_count(sg)).into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `session_group_many_attached`.
pub fn format_cb_session_group_many_attached(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.s_ptr().is_null() {
            let sg = session_group_contains(ft.s_ptr());
            if !sg.is_null() {
                if session_group_attached_count(sg) > 1 {
                    return "1".into();
                }
                return "0".into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `session_group_size`.
pub fn format_cb_session_group_size(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.s_ptr().is_null() {
            let sg = session_group_contains(ft.s_ptr());
            if !sg.is_null() {
                return format!("{}", session_group_count(sg)).into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `session_grouped`.
pub fn format_cb_session_grouped(ft: &format_tree) -> format_table_type {
    match ft.session_id() {
        Some(s) => format_flag(session_group_of(s).is_some()),
        None => format_table_type::None,
    }
}

/// Callback for `session_id`.
pub fn format_cb_session_id(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format!("${}", s.id).into())
        .unwrap_or_default()
}

/// Callback for `session_many_attached`.
pub fn format_cb_session_many_attached(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format_flag(s.attached > 1))
        .unwrap_or_default()
}

/// Callback for `session_marked`.
pub fn format_cb_session_marked(ft: &format_tree) -> format_table_type {
    let Some(s) = ft.session_id() else {
        return format_table_type::None;
    };
    let marked = marked_state();
    format_flag(marked.is_valid() && marked.s == Some(s))
}

/// Callback for `session_name`.
pub fn format_cb_session_name(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format!("{}", s.name).into())
        .unwrap_or_default()
}

/// Callback for `session_path`.
pub fn format_cb_session_path(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| {
        format_table_type::Bytes(
            s.cwd
                .as_ref()
                .map_or_else(Vec::new, |c| c.to_bytes().to_vec()),
        )
    })
    .unwrap_or_default()
}

/// Callback for `session_windows`.
pub fn format_cb_session_windows(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format!("{}", s.windows.len() as u32).into())
        .unwrap_or_default()
}

/// Callback for `socket_path`.
pub fn format_cb_socket_path(_ft: &format_tree) -> format_table_type {
    // SAFETY: SOCKET_PATH is set once at start, before the server runs any format, and then
    // it is a C string that is never freed.
    unsafe { format!("{}", _s(SOCKET_PATH)).into() }
}

/// Callback for version.
pub fn format_cb_version(_ft: &format_tree) -> format_table_type {
    getversion().into()
}

/// Callback for `retmux_version`: the retmux build version (a retmux extra;
/// `version` gives the tmux version that retmux matches).
pub fn format_cb_retmux_version(_ft: &format_tree) -> format_table_type {
    env!("CARGO_PKG_VERSION").into()
}

/// Callback for `sixel_support`.
pub fn format_cb_sixel_support(_ft: &format_tree) -> format_table_type {
    if cfg!(feature = "sixel") { "1" } else { "0" }.into()
}

/// Callback for `active_window_index`.
pub fn format_cb_active_window_index(ft: &format_tree) -> format_table_type {
    // C reads the current winlink without a check: a live session has one.
    ft.session_id().map_or_default(|s| {
        session_curw(s)
            .and_then(winlink_idx)
            .map_or_default(|idx| format!("{idx}").into())
    })
}

/// Callback for `last_window_index`.
pub fn format_cb_last_window_index(ft: &format_tree) -> format_table_type {
    // C reads the last winlink without a check: a live session has one.
    ft.session_id().map_or_default(|s| {
        session_last_winlink(s)
            .and_then(winlink_idx)
            .map_or_default(|idx| format!("{idx}").into())
    })
}

/// Callback for `window_active`.
pub fn format_cb_window_active(ft: &format_tree) -> format_table_type {
    ft.winlink_id()
        .map_or_default(|wl| format_flag(format_winlink_is_current(wl)))
}

/// Callback for `window_activity_flag`.
pub fn format_cb_window_activity_flag(ft: &format_tree) -> format_table_type {
    ft.winlink_id().map_or_default(|wl| {
        format_flag(winlink_flags_of(wl).intersects(winlink_flags::WINLINK_ACTIVITY))
    })
}

/// Callback for `window_bell_flag`.
pub fn format_cb_window_bell_flag(ft: &format_tree) -> format_table_type {
    ft.winlink_id().map_or_default(|wl| {
        format_flag(winlink_flags_of(wl).intersects(winlink_flags::WINLINK_BELL))
    })
}

/// Callback for `window_bigger`.
pub fn format_cb_window_bigger(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format_flag(c.tty.oflag != 0))
        .unwrap_or_default()
}

/// Callback for `window_cell_height`.
pub fn format_cb_window_cell_height(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format!("{}", w.ypixel).into())
        .unwrap_or_default()
}

/// Callback for `window_cell_width`.
pub fn format_cb_window_cell_width(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format!("{}", w.xpixel).into())
        .unwrap_or_default()
}

/// Callback for `window_end_flag`.
pub fn format_cb_window_end_flag(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.wl_ptr().is_null() {
            if ft.wl_ptr() == session_winlink_last((*ft.wl_ptr()).session) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_flags`.
pub fn format_cb_window_flags(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.wl_ptr().is_null() {
            return window_printable_flags(ft.wl_ptr(), 1).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_format`.
pub fn format_cb_window_format(ft: &format_tree) -> format_table_type {
    format_flag(ft.type_ == format_type::FORMAT_TYPE_WINDOW)
}

/// Callback for `window_height`.
pub fn format_cb_window_height(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format!("{}", w.sy).into())
        .unwrap_or_default()
}

/// Callback for `window_id`.
pub fn format_cb_window_id(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format!("@{}", w.id).into())
        .unwrap_or_default()
}

/// Callback for `window_index`.
pub fn format_cb_window_index(ft: &format_tree) -> format_table_type {
    ft.winlink_id()
        .and_then(winlink_idx)
        .map_or_default(|idx| format!("{idx}").into())
}

/// Callback for `window_last_flag`.
pub fn format_cb_window_last_flag(ft: &format_tree) -> format_table_type {
    let (Some(wl), Some(s)) = (ft.winlink_id(), ft.winlink_session_id()) else {
        return format_table_type::None;
    };
    format_flag(session_lastw_ids(s).next() == Some(wl))
}

/// Callback for `window_linked`.
pub fn format_cb_window_linked(ft: &format_tree) -> format_table_type {
    let Some(w) = ft.winlink_id().and_then(winlink_window) else {
        return format_table_type::None;
    };
    // Do not use the window reference count: it is also held by notifications.
    let n = all_session_ids()
        .flat_map(session_winlink_ids)
        .filter(|&wl| winlink_window(wl) == Some(w))
        .take(2)
        .count();
    format_flag(n > 1)
}

/// Callback for `window_linked_sessions`.
pub fn format_cb_window_linked_sessions(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if ft.wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*ft.wl_ptr()).window;
        let mut n: u32 = 0;

        for sg in all_session_groups().map(NonNull::as_ptr) {
            let s = session_group_first(sg);
            if winlink_find_by_window(&raw mut (*s).windows, w).is_some() {
                n += 1;
            }
        }
        for s in all_sessions().map(NonNull::as_ptr) {
            if !session_group_contains(s).is_null() {
                continue;
            }
            if winlink_find_by_window(&raw mut (*s).windows, w).is_some() {
                n += 1;
            }
        }
        format!("{n}").into()
    }
}

/// Callback for `window_marked_flag`.
pub fn format_cb_window_marked_flag(ft: &format_tree) -> format_table_type {
    let Some(wl) = ft.winlink_id() else {
        return format_table_type::None;
    };
    let marked = marked_state();
    format_flag(marked.is_valid() && marked.wl == Some(wl))
}

/// Callback for `window_modal_pane`.
pub fn format_cb_window_modal_pane(ft: &format_tree) -> format_table_type {
    ft.w.and_then(window_modal_id)
        .map_or_default(|wp| format!("%{}", wp.0).into())
}

/// Callback for `window_name`.
pub fn format_cb_window_name(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format!("{}", _b(w.name.to_bytes())).into())
        .unwrap_or_default()
}

/// Callback for `window_offset_x`.
pub fn format_cb_window_offset_x(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| (c.tty.oflag != 0).then(|| format!("{}", c.tty.oox).into()))
        .flatten()
        .unwrap_or_default()
}

/// Callback for `window_offset_y`.
pub fn format_cb_window_offset_y(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| (c.tty.oflag != 0).then(|| format!("{}", c.tty.ooy).into()))
        .flatten()
        .unwrap_or_default()
}

/// Callback for `window_panes`.
pub fn format_cb_window_panes(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| WindowId(w.id))
        .map_or_default(|w| format!("{}", window_count_panes_id(w, true)).into())
}

/// Callback for `window_raw_flags`.
pub fn format_cb_window_raw_flags(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.wl_ptr().is_null() {
            return window_printable_flags(ft.wl_ptr(), 0).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_silence_flag`.
pub fn format_cb_window_silence_flag(ft: &format_tree) -> format_table_type {
    ft.winlink_id().map_or_default(|wl| {
        format_flag(winlink_flags_of(wl).intersects(winlink_flags::WINLINK_SILENCE))
    })
}

/// Callback for `window_start_flag`.
pub fn format_cb_window_start_flag(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if !ft.wl_ptr().is_null() {
            if ft.wl_ptr() == session_winlink_first((*ft.wl_ptr()).session) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_width`.
pub fn format_cb_window_width(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format!("{}", w.sx).into())
        .unwrap_or_default()
}

/// The manual size of the window, as text; empty if window-size is not manual.
fn format_window_manual_size(ft: &format_tree, size: fn(&window) -> u32) -> format_table_type {
    ft.with_window(|w| {
        // C reads the options without a check: a window has them while it is not destroyed.
        let manual =
            w.options.as_ref().map(OwnedOptions::get).map(|oo| {
                oo.number("window-size") == window_size_option::WINDOW_SIZE_MANUAL as i64
            });
        match manual {
            Some(true) => size(w).to_string().into(),
            Some(false) => "".into(),
            None => format_table_type::None,
        }
    })
    .unwrap_or_default()
}

/// Callback for `window_manual_height`.
pub fn format_cb_window_manual_height(ft: &format_tree) -> format_table_type {
    format_window_manual_size(ft, |w| w.manual_sy)
}

/// Callback for `window_manual_width`.
pub fn format_cb_window_manual_width(ft: &format_tree) -> format_table_type {
    format_window_manual_size(ft, |w| w.manual_sx)
}

/// Callback for `window_zoomed_flag`.
pub fn format_cb_window_zoomed_flag(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format_flag(w.flags.intersects(window_flag::ZOOMED)))
        .unwrap_or_default()
}

/// Callback for `wrap_flag`.
pub fn format_cb_wrap_flag(ft: &format_tree) -> format_table_type {
    format_base_mode_flag(ft, mode_flag::MODE_WRAP)
}

/// Callback for `buffer_created`.
pub fn format_cb_buffer_created(ft: &format_tree) -> format_table_type {
    // SAFETY: the pointers are those of objects in the tables (the tree holds their IDs, and an
    // old pointer adapter reads them), and nothing in this callback frees an object.
    unsafe {
        if let Some(pb) = NonNull::new(ft.pb_ptr()) {
            format_table_type::Time(timeval {
                tv_sec: paste_buffer_created(pb),
                tv_usec: 0,
            })
        } else {
            format_table_type::None
        }
    }
}

/// Callback for `client_activity`.
pub fn format_cb_client_activity(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format_table_type::Time(c.activity_time))
        .unwrap_or_default()
}

/// Callback for `client_created`.
pub fn format_cb_client_created(ft: &format_tree) -> format_table_type {
    ft.with_client(|c| format_table_type::Time(c.creation_time))
        .unwrap_or_default()
}

/// Callback for `session_activity`.
pub fn format_cb_session_activity(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format_table_type::Time(s.activity_time))
        .unwrap_or_default()
}

/// Callback for `session_created`.
pub fn format_cb_session_created(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format_table_type::Time(s.creation_time))
        .unwrap_or_default()
}

/// Callback for `session_last_attached`.
pub fn format_cb_session_last_attached(ft: &format_tree) -> format_table_type {
    ft.with_session(|s| format_table_type::Time(s.last_attached_time))
        .unwrap_or_default()
}

/// Callback for `start_time`.
pub fn format_cb_start_time(_ft: &format_tree) -> format_table_type {
    format_table_type::Time(start_time())
}

/// Callback for `window_activity`.
pub fn format_cb_window_activity(ft: &format_tree) -> format_table_type {
    ft.with_window(|w| format_table_type::Time(w.activity_time))
        .unwrap_or_default()
}

/// Callback for `buffer_mode_format`.
pub fn format_cb_buffer_mode_format(_ft: &format_tree) -> format_table_type {
    WINDOW_BUFFER_MODE.default_format.unwrap().into()
}

/// Callback for `client_mode_format`.
pub fn format_cb_client_mode_format(_ft: &format_tree) -> format_table_type {
    WINDOW_CLIENT_MODE.default_format.unwrap().into()
}

/// Callback for `tree_mode_format`.
pub fn format_cb_tree_mode_format(_ft: &format_tree) -> format_table_type {
    WINDOW_TREE_MODE.default_format.unwrap().into()
}

/// Callback for uid.
pub fn format_cb_uid(_ft: &format_tree) -> format_table_type {
    // SAFETY: getuid has no precondition and cannot fail.
    format!("{}", unsafe { getuid() } as i64).into()
}

/// Callback for user.
pub fn format_cb_user(_ft: &format_tree) -> format_table_type {
    // The name is cached because getpwuid can be very expensive on some platforms.
    static CACHED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

    if CACHED.get().is_none() {
        // SAFETY: getuid has no precondition.
        let uid = unsafe { getuid() };
        if let Some(name) = user_name(uid) {
            let _ = CACHED.set(String::from_utf8_lossy(&name).into_owned());
        }
    }
    match CACHED.get() {
        Some(user) => user.clone().into(),
        None => format_table_type::None,
    }
}

/// Format table type.
#[derive(Default)]
pub enum format_table_type {
    #[default]
    None,
    String(Cow<'static, str>),
    /// Text that may have bytes that are not UTF-8; it ends at the first NUL.
    Bytes(Vec<u8>),
    Time(timeval),
}

impl format_table_type {
    /// The value as bytes, up to the first NUL byte, for the value of a key of a format tree.
    /// None and a time have no text.
    fn into_bytes(self) -> Vec<u8> {
        let mut bytes = match self {
            format_table_type::None | format_table_type::Time(_) => Vec::new(),
            format_table_type::String(cow) => cow.into_owned().into_bytes(),
            format_table_type::Bytes(bytes) => bytes,
        };
        bytes.truncate(until_nul(&bytes).len());
        bytes
    }
}

impl From<Cow<'static, str>> for format_table_type {
    fn from(value: Cow<'static, str>) -> Self {
        Self::String(value)
    }
}

impl From<String> for format_table_type {
    fn from(value: String) -> Self {
        format_table_type::String(Cow::Owned(value))
    }
}

impl From<Vec<u8>> for format_table_type {
    fn from(value: Vec<u8>) -> Self {
        format_table_type::Bytes(value)
    }
}

impl From<&'static str> for format_table_type {
    fn from(value: &'static str) -> Self {
        format_table_type::String(Cow::Borrowed(value))
    }
}

/// Format table entry.
#[repr(C)]
pub struct format_table_entry {
    key: &'static str,
    cb: FormatCb,
}

impl format_table_entry {
    /// An entry with a safe function.
    pub const fn safe(key: &'static str, cb: fn(&format_tree) -> format_table_type) -> Self {
        Self {
            key,
            cb: FormatCb::Safe(cb),
        }
    }
}

// Format table. Default format variables (that are almost always in the tree
// and where the value is expanded by a callback in this file) are listed
// here. Only variables which are added by the caller go into the tree.
static FORMAT_TABLE: &[format_table_entry] = &[
    format_table_entry::safe("active_window_index", format_cb_active_window_index),
    format_table_entry::safe("alternate_on", format_cb_alternate_on),
    format_table_entry::safe("alternate_saved_x", format_cb_alternate_saved_x),
    format_table_entry::safe("alternate_saved_y", format_cb_alternate_saved_y),
    format_table_entry::safe("bracket_paste_flag", format_cb_bracket_paste_flag),
    format_table_entry::safe("buffer_created", format_cb_buffer_created),
    format_table_entry::safe("buffer_full", format_cb_buffer_full),
    format_table_entry::safe("buffer_mode_format", format_cb_buffer_mode_format),
    format_table_entry::safe("buffer_name", format_cb_buffer_name),
    format_table_entry::safe("buffer_sample", format_cb_buffer_sample),
    format_table_entry::safe("buffer_size", format_cb_buffer_size),
    format_table_entry::safe("client_activity", format_cb_client_activity),
    format_table_entry::safe("client_cell_height", format_cb_client_cell_height),
    format_table_entry::safe("client_cell_width", format_cb_client_cell_width),
    format_table_entry::safe("client_colours", format_cb_client_colours),
    format_table_entry::safe("client_control_mode", format_cb_client_control_mode),
    format_table_entry::safe("client_created", format_cb_client_created),
    format_table_entry::safe("client_discarded", format_cb_client_discarded),
    format_table_entry::safe("client_flags", format_cb_client_flags),
    format_table_entry::safe("client_height", format_cb_client_height),
    format_table_entry::safe("client_key_table", format_cb_client_key_table),
    format_table_entry::safe("client_last_session", format_cb_client_last_session),
    format_table_entry::safe("client_mode_format", format_cb_client_mode_format),
    format_table_entry::safe("client_name", format_cb_client_name),
    format_table_entry::safe("client_pid", format_cb_client_pid),
    format_table_entry::safe("client_prefix", format_cb_client_prefix),
    format_table_entry::safe("client_readonly", format_cb_client_readonly),
    format_table_entry::safe("client_session", format_cb_client_session),
    format_table_entry::safe("client_termfeatures", format_cb_client_termfeatures),
    format_table_entry::safe("client_termname", format_cb_client_termname),
    format_table_entry::safe("client_termtype", format_cb_client_termtype),
    format_table_entry::safe("client_theme", format_cb_client_theme),
    format_table_entry::safe("client_tty", format_cb_client_tty),
    format_table_entry::safe("client_uid", format_cb_client_uid),
    format_table_entry::safe("client_user", format_cb_client_user),
    format_table_entry::safe("client_utf8", format_cb_client_utf8),
    format_table_entry::safe("client_width", format_cb_client_width),
    format_table_entry::safe("client_written", format_cb_client_written),
    format_table_entry::safe("config_files", format_cb_config_files),
    format_table_entry::safe("cursor_blinking", format_cb_cursor_blinking),
    format_table_entry::safe("cursor_character", format_cb_cursor_character),
    format_table_entry::safe("cursor_colour", format_cb_cursor_colour),
    format_table_entry::safe("cursor_flag", format_cb_cursor_flag),
    format_table_entry::safe("cursor_shape", format_cb_cursor_shape),
    format_table_entry::safe("cursor_very_visible", format_cb_cursor_very_visible),
    format_table_entry::safe("cursor_x", format_cb_cursor_x),
    format_table_entry::safe("cursor_y", format_cb_cursor_y),
    format_table_entry::safe("history_added", format_cb_history_added),
    format_table_entry::safe("history_all_bytes", format_cb_history_all_bytes),
    format_table_entry::safe("history_bytes", format_cb_history_bytes),
    format_table_entry::safe("history_collected", format_cb_history_collected),
    format_table_entry::safe("history_generation", format_cb_history_generation),
    format_table_entry::safe("history_limit", format_cb_history_limit),
    format_table_entry::safe("history_size", format_cb_history_size),
    format_table_entry::safe("host", format_cb_host),
    format_table_entry::safe("host_short", format_cb_host_short),
    format_table_entry::safe("insert_flag", format_cb_insert_flag),
    format_table_entry::safe("keypad_cursor_flag", format_cb_keypad_cursor_flag),
    format_table_entry::safe("keypad_flag", format_cb_keypad_flag),
    format_table_entry::safe("last_window_index", format_cb_last_window_index),
    format_table_entry::safe("mouse_all_flag", format_cb_mouse_all_flag),
    format_table_entry::safe("mouse_any_flag", format_cb_mouse_any_flag),
    format_table_entry::safe("mouse_button_flag", format_cb_mouse_button_flag),
    format_table_entry::safe("mouse_hyperlink", format_cb_mouse_hyperlink),
    format_table_entry::safe("mouse_line", format_cb_mouse_line),
    format_table_entry::safe("mouse_pane", format_cb_mouse_pane),
    format_table_entry::safe("mouse_sgr_flag", format_cb_mouse_sgr_flag),
    format_table_entry::safe("mouse_standard_flag", format_cb_mouse_standard_flag),
    format_table_entry::safe("mouse_status_line", format_cb_mouse_status_line),
    format_table_entry::safe("mouse_status_range", format_cb_mouse_status_range),
    format_table_entry::safe("mouse_utf8_flag", format_cb_mouse_utf8_flag),
    format_table_entry::safe("mouse_word", format_cb_mouse_word),
    format_table_entry::safe("mouse_x", format_cb_mouse_x),
    format_table_entry::safe("mouse_y", format_cb_mouse_y),
    format_table_entry::safe("next_session_id", format_cb_next_session_id),
    format_table_entry::safe("origin_flag", format_cb_origin_flag),
    format_table_entry::safe("pane_active", format_cb_pane_active),
    format_table_entry::safe("pane_agent_session", format_cb_pane_agent_session),
    format_table_entry::safe("pane_agent_state", format_cb_pane_agent_state),
    format_table_entry::safe("pane_at_bottom", format_cb_pane_at_bottom),
    format_table_entry::safe("pane_at_left", format_cb_pane_at_left),
    format_table_entry::safe("pane_at_right", format_cb_pane_at_right),
    format_table_entry::safe("pane_at_top", format_cb_pane_at_top),
    format_table_entry::safe("pane_bg", format_cb_pane_bg),
    format_table_entry::safe("pane_bottom", format_cb_pane_bottom),
    format_table_entry::safe("pane_command_duration", format_cb_pane_command_duration),
    format_table_entry::safe("pane_command_end_time", format_cb_pane_command_end_time),
    format_table_entry::safe("pane_command_running", format_cb_pane_command_running),
    format_table_entry::safe("pane_command_start_time", format_cb_pane_command_start_time),
    format_table_entry::safe("pane_command_status", format_cb_pane_command_status),
    format_table_entry::safe("pane_current_command", format_cb_current_command),
    format_table_entry::safe("pane_current_path", format_cb_current_path),
    format_table_entry::safe("pane_dead", format_cb_pane_dead),
    format_table_entry::safe("pane_dead_signal", format_cb_pane_dead_signal),
    format_table_entry::safe("pane_dead_status", format_cb_pane_dead_status),
    format_table_entry::safe("pane_dead_time", format_cb_pane_dead_time),
    format_table_entry::safe("pane_fg", format_cb_pane_fg),
    format_table_entry::safe("pane_flags", format_cb_pane_flags),
    format_table_entry::safe("pane_floating_flag", format_cb_pane_floating_flag),
    format_table_entry::safe("pane_format", format_cb_pane_format),
    format_table_entry::safe("pane_height", format_cb_pane_height),
    format_table_entry::safe("pane_id", format_cb_pane_id),
    format_table_entry::safe("pane_in_mode", format_cb_pane_in_mode),
    format_table_entry::safe("pane_index", format_cb_pane_index),
    format_table_entry::safe("pane_input_off", format_cb_pane_input_off),
    format_table_entry::safe("pane_key_mode", format_cb_pane_key_mode),
    format_table_entry::safe("pane_last", format_cb_pane_last),
    format_table_entry::safe("pane_last_output_time", format_cb_pane_last_output_time),
    format_table_entry::safe("pane_last_prompt_time", format_cb_pane_last_prompt_time),
    format_table_entry::safe("pane_left", format_cb_pane_left),
    format_table_entry::safe("pane_marked", format_cb_pane_marked),
    format_table_entry::safe("pane_marked_set", format_cb_pane_marked_set),
    format_table_entry::safe("pane_modal_flag", format_cb_pane_modal_flag),
    format_table_entry::safe("pane_mode", format_cb_pane_mode),
    format_table_entry::safe("pane_output_generation", format_cb_pane_output_generation),
    format_table_entry::safe("pane_path", format_cb_pane_path),
    format_table_entry::safe("pane_pb_progress", format_cb_pane_pb_progress),
    format_table_entry::safe("pane_pb_state", format_cb_pane_pb_state),
    format_table_entry::safe("pane_pid", format_cb_pane_pid),
    format_table_entry::safe("pane_pipe", format_cb_pane_pipe),
    format_table_entry::safe("pane_pipe_pid", format_cb_pane_pipe_pid),
    format_table_entry::safe("pane_private_modes", format_cb_pane_private_modes),
    format_table_entry::safe("pane_right", format_cb_pane_right),
    format_table_entry::safe("pane_search_string", format_cb_pane_search_string),
    format_table_entry::safe("pane_start_command", format_cb_start_command),
    format_table_entry::safe("pane_start_command_list", format_cb_start_command_list),
    format_table_entry::safe("pane_start_path", format_cb_start_path),
    format_table_entry::safe("pane_synchronized", format_cb_pane_synchronized),
    format_table_entry::safe("pane_tabs", format_cb_pane_tabs),
    format_table_entry::safe("pane_title", format_cb_pane_title),
    format_table_entry::safe("pane_top", format_cb_pane_top),
    format_table_entry::safe("pane_tty", format_cb_pane_tty),
    format_table_entry::safe("pane_unseen_changes", format_cb_pane_unseen_changes),
    format_table_entry::safe("pane_unzoomed_height", format_cb_pane_unzoomed_height),
    format_table_entry::safe("pane_unzoomed_width", format_cb_pane_unzoomed_width),
    format_table_entry::safe("pane_width", format_cb_pane_width),
    format_table_entry::safe("pane_x", format_cb_pane_x),
    format_table_entry::safe("pane_y", format_cb_pane_y),
    format_table_entry::safe("pane_z", format_cb_pane_z),
    format_table_entry::safe("pane_zoomed_flag", format_cb_pane_zoomed_flag),
    format_table_entry::safe("pid", format_cb_pid),
    format_table_entry::safe("retmux_version", format_cb_retmux_version),
    format_table_entry::safe("scroll_region_lower", format_cb_scroll_region_lower),
    format_table_entry::safe("scroll_region_upper", format_cb_scroll_region_upper),
    format_table_entry::safe("server_sessions", format_cb_server_sessions),
    format_table_entry::safe("session_active", format_cb_session_active),
    format_table_entry::safe("session_activity", format_cb_session_activity),
    format_table_entry::safe("session_activity_flag", format_cb_session_activity_flag),
    format_table_entry::safe("session_alert", format_cb_session_alert),
    format_table_entry::safe("session_alerts", format_cb_session_alerts),
    format_table_entry::safe("session_attached", format_cb_session_attached),
    format_table_entry::safe("session_attached_list", format_cb_session_attached_list),
    format_table_entry::safe("session_bell_flag", format_cb_session_bell_flag),
    format_table_entry::safe("session_created", format_cb_session_created),
    format_table_entry::safe("session_format", format_cb_session_format),
    format_table_entry::safe("session_group", format_cb_session_group),
    format_table_entry::safe("session_group_attached", format_cb_session_group_attached),
    format_table_entry::safe(
        "session_group_attached_list",
        format_cb_session_group_attached_list,
    ),
    format_table_entry::safe("session_group_list", format_cb_session_group_list),
    format_table_entry::safe(
        "session_group_many_attached",
        format_cb_session_group_many_attached,
    ),
    format_table_entry::safe("session_group_size", format_cb_session_group_size),
    format_table_entry::safe("session_grouped", format_cb_session_grouped),
    format_table_entry::safe("session_id", format_cb_session_id),
    format_table_entry::safe("session_last_attached", format_cb_session_last_attached),
    format_table_entry::safe("session_many_attached", format_cb_session_many_attached),
    format_table_entry::safe("session_marked", format_cb_session_marked),
    format_table_entry::safe("session_name", format_cb_session_name),
    format_table_entry::safe("session_path", format_cb_session_path),
    format_table_entry::safe("session_silence_flag", format_cb_session_silence_flag),
    format_table_entry::safe("session_stack", format_cb_session_stack),
    format_table_entry::safe("session_windows", format_cb_session_windows),
    format_table_entry::safe("sixel_support", format_cb_sixel_support),
    format_table_entry::safe("socket_path", format_cb_socket_path),
    format_table_entry::safe("start_time", format_cb_start_time),
    format_table_entry::safe(
        "synchronized_output_flag",
        format_cb_synchronized_output_flag,
    ),
    format_table_entry::safe("tree_mode_format", format_cb_tree_mode_format),
    format_table_entry::safe("uid", format_cb_uid),
    format_table_entry::safe("user", format_cb_user),
    format_table_entry::safe("version", format_cb_version),
    format_table_entry::safe("window_active", format_cb_window_active),
    format_table_entry::safe("window_active_clients", format_cb_window_active_clients),
    format_table_entry::safe(
        "window_active_clients_list",
        format_cb_window_active_clients_list,
    ),
    format_table_entry::safe("window_active_sessions", format_cb_window_active_sessions),
    format_table_entry::safe(
        "window_active_sessions_list",
        format_cb_window_active_sessions_list,
    ),
    format_table_entry::safe("window_activity", format_cb_window_activity),
    format_table_entry::safe("window_activity_flag", format_cb_window_activity_flag),
    format_table_entry::safe("window_agent_state", format_cb_window_agent_state),
    format_table_entry::safe("window_bell_flag", format_cb_window_bell_flag),
    format_table_entry::safe("window_bigger", format_cb_window_bigger),
    format_table_entry::safe("window_cell_height", format_cb_window_cell_height),
    format_table_entry::safe("window_cell_width", format_cb_window_cell_width),
    format_table_entry::safe("window_end_flag", format_cb_window_end_flag),
    format_table_entry::safe("window_flags", format_cb_window_flags),
    format_table_entry::safe("window_format", format_cb_window_format),
    format_table_entry::safe("window_height", format_cb_window_height),
    format_table_entry::safe("window_id", format_cb_window_id),
    format_table_entry::safe("window_index", format_cb_window_index),
    format_table_entry::safe("window_last_flag", format_cb_window_last_flag),
    format_table_entry::safe("window_layout", format_cb_window_layout),
    format_table_entry::safe("window_linked", format_cb_window_linked),
    format_table_entry::safe("window_linked_sessions", format_cb_window_linked_sessions),
    format_table_entry::safe(
        "window_linked_sessions_list",
        format_cb_window_linked_sessions_list,
    ),
    format_table_entry::safe("window_manual_height", format_cb_window_manual_height),
    format_table_entry::safe("window_manual_width", format_cb_window_manual_width),
    format_table_entry::safe("window_marked_flag", format_cb_window_marked_flag),
    format_table_entry::safe("window_modal_pane", format_cb_window_modal_pane),
    format_table_entry::safe("window_name", format_cb_window_name),
    format_table_entry::safe("window_offset_x", format_cb_window_offset_x),
    format_table_entry::safe("window_offset_y", format_cb_window_offset_y),
    format_table_entry::safe("window_panes", format_cb_window_panes),
    format_table_entry::safe("window_raw_flags", format_cb_window_raw_flags),
    format_table_entry::safe("window_silence_flag", format_cb_window_silence_flag),
    format_table_entry::safe("window_stack_index", format_cb_window_stack_index),
    format_table_entry::safe("window_start_flag", format_cb_window_start_flag),
    format_table_entry::safe("window_visible_layout", format_cb_window_visible_layout),
    format_table_entry::safe("window_width", format_cb_window_width),
    format_table_entry::safe("window_zoomed_flag", format_cb_window_zoomed_flag),
    format_table_entry::safe("wrap_flag", format_cb_wrap_flag),
];

/// The entry of the table for a key. The table is sorted by the keys as bytes, as `strcmp` sorts.
fn format_table_get(key: &[u8]) -> Option<&'static format_table_entry> {
    FORMAT_TABLE
        .binary_search_by(|e| e.key.as_bytes().cmp(key))
        .ok()
        .map(|idx| &FORMAT_TABLE[idx])
}

impl format_tree {
    /// Add the keys of another tree (`format_merge`). Only the keys that have a value now are
    /// added: not a time, and not a function that has not run.
    pub fn merge(&mut self, from: &format_tree) {
        for (key, fe) in &from.tree {
            if let Some(value) = fe.value.get() {
                self.tree
                    .insert(key.clone(), format_entry::from_vec(value.clone()));
            }
        }
    }

    /// Add a key with a value (`format_add`). The key and the value end at their first NUL byte.
    pub fn add_value(&mut self, key: &str, value: Vec<u8>) {
        self.tree.insert(
            until_nul(key.as_bytes()).to_vec(),
            format_entry::from_vec(value),
        );
    }
}

pub unsafe fn format_get_pane(ft: *mut format_tree) -> *mut window_pane {
    unsafe { (*ft).wp_ptr() }
}

/// Add the formats of the state of an item and the mouse event of its key to a tree.
fn format_create_add_item(ft: &mut format_tree, item: CmdqItemId) {
    // An item that is gone has no formats and no key.
    cmdq_merge_formats(item, ft);
    if let Some(event) = cmdq_get_event_id(item) {
        ft.m = event.m;
    }
}

/// Make a tree that holds a reference of a client, for the item of a command (`format_create`).
/// It gives the pointer of a box: `format_free` takes it back.
pub fn format_create_ids(
    client: Option<ClientId>,
    item: Option<CmdqItemId>,
    tag: i32,
    flags: format_flags,
) -> *mut format_tree {
    let mut ft = Box::new(format_tree {
        type_: format_type::FORMAT_TYPE_UNKNOWN,
        c: None,
        s: None,
        wl: None,
        w: None,
        wp: None,
        pb: None,
        item,
        client: client.map(|c| Held::new(c, "format_create")),
        flags,
        tag: tag as u32,
        m: mouse_event::default(),
        tree: BTreeMap::new(),
    });

    if let Some(item) = item {
        format_create_add_item(&mut ft, item);
    }

    Box::into_raw(ft)
}

/// Make a tree (adapter for the callers that hold pointers).
///
/// # Safety
/// `c` is null or points to a live or closed client, and `item` is null or points to an item in
/// the table.
pub unsafe fn format_create(
    c: *mut client,
    item: *mut cmdq_item,
    tag: i32,
    flags: format_flags,
) -> *mut format_tree {
    // SAFETY: as the caller says.
    let (c, item) = unsafe {
        (
            (!c.is_null()).then(|| client_id_of(c)),
            (!item.is_null()).then(|| cmdq_item_id_of(item)),
        )
    };
    format_create_ids(c, item, tag, flags)
}

/// Free a tree (adapter for the callers that hold pointers): the drop gives the reference of the
/// client back.
///
/// # Safety
/// `ft` is a tree that `format_create` gave, and the caller does not use it after the call. The
/// call is not in a scope of a table.
pub unsafe fn format_free(ft: *mut format_tree) {
    // SAFETY: as the caller says.
    drop(unsafe { Box::from_raw(ft) });
}

pub unsafe fn format_log_debug(ft: *mut format_tree, prefix: *const u8) {
    unsafe {
        if log_get_level() == 0 {
            return;
        }
        format_each(ft, |key, value| {
            log_debug!(
                "{}: {}={}",
                _s(prefix),
                String::from_utf8_lossy(key),
                String::from_utf8_lossy(value)
            );
        });
    }
}

/// Call `cb` with the key and the value of each format of `ft`: the table formats that have a
/// value, then the formats of the tree. They are bytes: a value need not be valid UTF-8.
pub unsafe fn format_each(ft: *mut format_tree, mut cb: impl FnMut(&[u8], &[u8])) {
    unsafe {
        for fte in FORMAT_TABLE {
            let key = fte.key.as_bytes();
            match fte.cb.call(&*ft) {
                format_table_type::None => {}
                format_table_type::Time(tv) => cb(key, tv.tv_sec.to_string().as_bytes()),
                format_table_type::String(string) => cb(key, string.as_bytes()),
                format_table_type::Bytes(bytes) => cb(key, &bytes),
            }
        }

        // Each step looks for the key after the last one, so a function or a callback that adds
        // keys cannot leave the walk on an entry that is gone (C: RB_FOREACH).
        let mut after: Option<Vec<u8>> = None;
        loop {
            let from = after.as_deref().map_or(Bound::Unbounded, Bound::Excluded);
            let Some((key, fe)) = (*ft)
                .tree
                .range::<[u8], _>((from, Bound::<&[u8]>::Unbounded))
                .next()
            else {
                break;
            };
            let key = key.clone();
            let (time, fe_cb, value) = (fe.time, fe.cb, fe.value.get().cloned());
            if time != 0 {
                cb(&key, time.to_string().as_bytes());
            } else {
                let value = match (value, fe_cb) {
                    (Some(value), _) => value,
                    (None, Some(fe_cb)) => format_entry_value(&*ft, &key, fe_cb.call(&*ft)),
                    (None, None) => Vec::new(),
                };
                cb(&key, &value);
            }
            after = Some(key);
        }
    }
}

/// Keep the value that a function gave for a key, unless the value was set while the function
/// ran (get then set: the first value stays), and give the value of the key.
fn format_entry_value(ft: &format_tree, key: &[u8], value: format_table_type) -> Vec<u8> {
    match ft.tree.get(key) {
        Some(fe) => {
            // The cell is not in use now, and `set` fails if it has a value.
            _ = fe.value.set(value.into_bytes());
            fe.value.get().cloned().unwrap_or_default()
        }
        None => value.into_bytes(),
    }
}

macro_rules! format_add {
   ($state:expr, $key:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::format::format_add_($state, $key, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use format_add;

/// Put an entry in the tree. A key that is there takes the new entry, as in C. The key ends at its
/// first NUL byte.
unsafe fn format_set_entry(ft: *mut format_tree, key: &[u8], fe: format_entry) {
    unsafe {
        (*ft).tree.insert(until_nul(key).to_vec(), fe);
    }
}

/// Add a key-value pair.
pub unsafe fn format_add_(ft: *mut format_tree, key: &str, args: std::fmt::Arguments) {
    unsafe {
        let value = args.to_string().into_bytes();
        format_set_entry(ft, key.as_bytes(), format_entry::from_vec(value));
    }
}

/// Add a value that is a C string, so that bytes that are not UTF-8 stay in it. The key can have
/// bytes that are not UTF-8 too.
pub(crate) unsafe fn format_add_cstr(ft: *mut format_tree, key: impl ByteName, value: *const u8) {
    unsafe {
        let value = CStr::from_ptr(value.cast()).to_bytes().to_vec();
        format_set_entry(ft, key.byte_name(), format_entry::from_vec(value));
    }
}

/// Add a key and time.
pub unsafe fn format_add_tv(ft: *mut format_tree, key: *const u8, tv: *const timeval) {
    unsafe {
        let key = CStr::from_ptr(key.cast()).to_bytes();
        format_set_entry(ft, key, format_entry::from_time((*tv).tv_sec));
    }
}

/// Add a key and function.
pub unsafe fn format_add_cb(ft: *mut format_tree, key: *const u8, cb: format_cb) {
    unsafe {
        let key = CStr::from_ptr(key.cast()).to_bytes();
        format_set_entry(ft, key, format_entry::from_cb(FormatCb::Raw(cb)));
    }
}

/// Quote shell special characters in string: a backslash goes before each of them.
fn quote_shell(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for &c in s {
        if b"|&;<>(){}$`\\\"'*?[# =%\n\t".contains(&c) {
            out.push(b'\\');
        }
        out.push(c);
    }
    out
}

/// Quote a string with POSIX shell single quotes: the string is in single quotes and each single
/// quote in it is written as `'\''`.
fn quote_shell_single(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 2);
    out.push(b'\'');
    for &c in s {
        if c == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(c);
        }
    }
    out.push(b'\'');
    out
}

/// Quote #s in string: each one is doubled.
fn quote_style(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for &c in s {
        if c == b'#' {
            out.push(b'#');
        }
        out.push(c);
    }
    out
}

/// Make a prettier time, as bytes: the clock time for the last 24 hours, the day for the last
/// 28 days (or this month), the day and month for the last 12 months, and the month and year for
/// an older time. The text is empty if a time cannot be converted.
fn pretty_time(t: time_t, seconds: bool) -> Vec<u8> {
    let now: time_t = libc::time(null_mut()).max(t);
    let age = now - t;

    let (Some(now_tm), Some(tm)) = (local_time(now), local_time(t)) else {
        return Vec::new();
    };

    let format: &[u8] = if age < 24 * 3600 {
        // Last 24 hours.
        if seconds { b"%H:%M:%S" } else { b"%H:%M" }
    } else if (tm.tm_year == now_tm.tm_year && tm.tm_mon == now_tm.tm_mon) || age < 28 * 24 * 3600 {
        // This month or last 28 days.
        b"%a%d"
    } else if (tm.tm_year == now_tm.tm_year && tm.tm_mon < now_tm.tm_mon)
        || (tm.tm_year == now_tm.tm_year - 1 && tm.tm_mon > now_tm.tm_mon)
    {
        // Last 12 months.
        b"%d%b"
    } else {
        // Older than that.
        b"%h%y"
    };
    // The buffer of C has 9 bytes.
    strftime_bytes(format, &tm, 9).unwrap_or_default()
}

/// Make a prettier time (adapter for the callers that hold C strings; see `pretty_time`).
pub fn format_pretty_time(t: time_t, seconds: i32) -> *mut u8 {
    xstrdup_bytes(&pretty_time(t, seconds != 0)).as_ptr()
}

/// The text for a time `t` seen from `now`: at most two units (days and hours, hours and minutes,
/// minutes and seconds), the second only when it is not zero. None for a time in the future.
fn format_relative_text(now: time_t, t: time_t) -> Option<String> {
    if t > now {
        return None;
    }
    if t == now {
        return Some("0s".to_string());
    }
    let age = now.abs_diff(t);

    let d = age / 86400;
    let h = (age % 86400) / 3600;
    let m = (age % 3600) / 60;
    let s = age % 60;

    Some(if d != 0 {
        if h != 0 {
            format!("{d}d{h}h")
        } else {
            format!("{d}d")
        }
    } else if h != 0 {
        if m != 0 {
            format!("{h}h{m}m")
        } else {
            format!("{h}h")
        }
    } else if m != 0 {
        if s != 0 {
            format!("{m}m{s}s")
        } else {
            format!("{m}m")
        }
    } else {
        format!("{s}s")
    })
}

/// The text of the option that a key names, from the options of the pane, the window and the
/// session of the tree, and then the global ones (`options_parse_get`).
fn format_find_option(ft: &format_tree, key: &[u8]) -> Option<Vec<u8>> {
    // The options of an object that is gone are not looked at.
    let wp = ft.with_pane(window_pane::options_ptr);
    let w = ft.with_window(window::options_ptr);
    let s = ft.with_session(session::options_ptr);
    // SAFETY: each pointer is the options of an object that is in its table, or the global options,
    // and nothing changes them until the text is copied.
    let trees = unsafe {
        [
            Some(GLOBAL_OPTIONS),
            wp,
            w,
            Some(GLOBAL_W_OPTIONS),
            s,
            Some(GLOBAL_S_OPTIONS),
        ]
    };
    for oo in trees.into_iter().flatten().filter(|oo| !oo.is_null()) {
        let mut array_key = None;
        // SAFETY: as above.
        let o = unsafe { options_parse_get(oo, key, &mut array_key, 0) };
        if !o.is_null() {
            // SAFETY: the entry is valid.
            return Some(unsafe { format_option_text(o, array_key.as_deref(), 1) });
        }
    }
    None
}

/// The value of an environment variable that a format reads: from the environment of the session
/// of the tree, or the global one if the session has no variable of the name. A variable that was
/// removed (it has no value) hides the global one, and gives no value.
fn format_find_environ(ft: &format_tree, key: &[u8]) -> Option<Vec<u8>> {
    let of = |env: &mut Environ| {
        env.find(key)
            .map(|entry| entry.value().map(|value| until_nul(value).to_vec()))
    };
    ft.s.and_then(|s| with_session_environ(s, of))
        .flatten()
        .or_else(|| with_global_environ(of).flatten())
        .flatten()
}

/// Find a format entry: the option of the name, the key of the table of the formats, the key of
/// the tree and last (not for a time) the environment. The key and the time format end at their
/// first NUL byte. None if there is no value.
fn format_find(
    ft: &format_tree,
    key: &[u8],
    modifiers: format_modifiers,
    time_format: Option<&[u8]>,
) -> Option<Vec<u8>> {
    // The key is bytes: the name of a user option can have bytes that are not UTF-8.
    let key = until_nul(key);
    let mut t: time_t = 0;
    let mut found = None;

    'found: {
        if let Some(text) = format_find_option(ft, key) {
            found = Some(text);
            break 'found;
        }

        if let Some(fte) = format_table_get(key) {
            match fte.cb.call(ft) {
                format_table_type::Time(tv) => t = tv.tv_sec,
                format_table_type::None => {}
                value => found = Some(value.into_bytes()),
            }
            break 'found;
        }

        // The function runs with no borrow of the tree: it can read the tree again.
        let fe = ft
            .tree
            .get(key)
            .map(|fe| (fe.time, fe.cb, fe.value.get().is_some()));
        if let Some((time, cb, has_value)) = fe {
            if time != 0 {
                t = time;
                break 'found;
            }
            if !has_value && let Some(cb) = cb {
                format_entry_value(ft, key, cb.call(ft));
            }
            let value = ft.tree.get(key).and_then(|fe| fe.value.get());
            found = Some(value.cloned().unwrap_or_default());
            break 'found;
        }

        if !modifiers.intersects(format_modifiers::FORMAT_TIMESTRING)
            && let Some(value) = format_find_environ(ft, key)
        {
            found = Some(value);
            break 'found;
        }

        return None;
    }

    if modifiers.intersects(format_modifiers::FORMAT_TIMESTRING) {
        if t == 0
            && let Some(text) = &found
        {
            t = std::str::from_utf8(text)
                .ok()
                .and_then(|text| strtonum_(text, 0, i64::MAX).ok())
                .unwrap_or_default();
        }
        if t == 0 {
            return None;
        }
        if modifiers.intersects(format_modifiers::FORMAT_RELATIVE) {
            // None for a time in the future.
            return format_relative_text(libc::time(null_mut()), t).map(String::into_bytes);
        } else if modifiers.intersects(format_modifiers::FORMAT_DIFFERENCE) {
            return Some(
                libc::time(null_mut())
                    .wrapping_sub(t)
                    .to_string()
                    .into_bytes(),
            );
        } else if modifiers.intersects(format_modifiers::FORMAT_PRETTY) {
            return Some(pretty_time(t, false));
        }
        return if let Some(time_format) = time_format {
            let tm = local_time(t)?;
            // The buffer of C has 512 bytes.
            Some(strftime_bytes(time_format, &tm, 512).unwrap_or_default())
        } else {
            ctime_bytes(t)
        };
    }

    let mut found = if t != 0 {
        t.to_string().into_bytes()
    } else {
        found?
    };
    if modifiers.intersects(format_modifiers::FORMAT_BASENAME) {
        // The name is made from the text with U+FFFD for bytes that are not UTF-8.
        found = basename(&String::from_utf8_lossy(&found))
            .as_bytes()
            .to_vec();
    }
    if modifiers.intersects(format_modifiers::FORMAT_DIRNAME) {
        found = dirname_bytes(&found);
    }
    if modifiers.intersects(format_modifiers::FORMAT_QUOTE_SHELL) {
        found = quote_shell(&found);
    }
    if modifiers.intersects(format_modifiers::FORMAT_QUOTE_SHELL_SQ) {
        found = quote_shell_single(&found);
    }
    if modifiers.intersects(format_modifiers::FORMAT_QUOTE_STYLE) {
        found = quote_style(&found);
    }
    if modifiers.intersects(format_modifiers::FORMAT_QUOTE_ARGUMENTS) {
        found = args_escape_bytes(&found);
    }
    Some(found)
}

/// Find a format entry (adapter for the expansion code that holds C strings; see `format_find`).
/// The new string is freed by the caller.
///
/// # Safety
/// `key` is a C string, and `time_format` is null or a C string.
unsafe fn format_find_c(
    ft: &format_tree,
    key: *const u8,
    modifiers: format_modifiers,
    time_format: *const u8,
) -> *mut u8 {
    // SAFETY: as the caller says.
    let (key, time_format) =
        unsafe { (cstr_bytes(key).unwrap_or_default(), cstr_bytes(time_format)) };
    match format_find(ft, key, modifiers, time_format) {
        Some(found) => xstrdup_bytes(&found).as_ptr(),
        None => null_mut(),
    }
}

/// Unescape escaped characters. The text is empty if the format has run out of time.
fn format_unescape(es: &format_expand_state, s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut brackets = 0;
    let mut check = 0;
    let mut i = 0;
    while let Some(&c) = s.get(i) {
        if !format_check_time(es, Some(&mut check)) {
            return Vec::new();
        }
        let next = s.get(i + 1).copied();
        if c == b'#' && next == Some(b'{') {
            brackets += 1;
        }
        if brackets == 0
            && c == b'#'
            && let Some(escaped) = next.filter(|n| b",#{}:".contains(n))
        {
            out.push(escaped);
            i += 2;
            continue;
        }
        if c == b'}' {
            brackets -= 1;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Remove escaped characters. The text is empty if the format has run out of time. Like a C
/// string, the text ends at its first NUL byte, and a `#` at its end counts as an escape.
fn format_strip(es: &format_expand_state, s: &[u8]) -> Vec<u8> {
    let s = until_nul(s);
    let mut out = Vec::with_capacity(s.len());
    let mut brackets = 0;
    let mut check = 0;
    let mut i = 0;
    while let Some(&c) = s.get(i) {
        if !format_check_time(es, Some(&mut check)) {
            return Vec::new();
        }
        let next = s.get(i + 1).copied();
        if c == b'#' && next == Some(b'{') {
            brackets += 1;
        }
        if c == b'#' && next.is_none_or(|n| b",#{}:".contains(&n)) {
            if brackets != 0 {
                out.push(c);
            }
            i += 1;
            continue;
        }
        if c == b'}' {
            brackets -= 1;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The position of the first byte of `end` in `s` that is not inside `#{...}` and not escaped
/// with `#` (before one of `,#{}:`). None if there is none before the end of `s`, or its first
/// NUL, and also if `es` is given and the format has run out of time.
fn format_skip1(es: Option<&format_expand_state>, s: &[u8], end: &[u8]) -> Option<usize> {
    let end = until_nul(end);
    let mut brackets = 0;
    let mut check = 0;

    if let Some(es) = es
        && !format_check_time(es, None)
    {
        return None;
    }

    // The walk stops at a NUL byte, as it does in C. It does not look for the NUL first: the
    // template is long, and the end is usually near.
    let mut i = 0;
    while let Some(&c) = s.get(i)
        && c != 0
    {
        if let Some(es) = es
            && !format_check_time(es, Some(&mut check))
        {
            return None;
        }
        let next = s.get(i + 1).copied();
        if c == b'#' && next == Some(b'{') {
            brackets += 1;
        }
        if c == b'#' && next.is_some_and(|n| b",#{}:".contains(&n)) {
            i += 2;
            continue;
        }
        if c == b'}' {
            brackets -= 1;
        }
        if brackets == 0 && end.contains(&c) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// `format_skip1` with no state, so with no time limit.
pub fn format_skip_bytes(s: &[u8], end: &[u8]) -> Option<usize> {
    format_skip1(None, s, end)
}

/// Unescape escaped characters (adapter for the expansion code that holds C strings).
///
/// # Safety
/// `es` is valid, and `s` points to `n` bytes.
unsafe fn format_unescape_c(es: *mut format_expand_state, s: *const u8, n: usize) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe { xstrdup_bytes(&format_unescape(&*es, std::slice::from_raw_parts(s, n))).as_ptr() }
}

/// Remove escaped characters (adapter for the expansion code that holds C strings).
///
/// # Safety
/// `es` is valid, and `s` is a C string.
unsafe fn format_strip_c(es: *mut format_expand_state, s: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe { xstrdup_bytes(&format_strip(&*es, CStr::from_ptr(s.cast()).to_bytes())).as_ptr() }
}

/// Skip until end, giving up (NULL) if es is not NULL and the format has run out of time (adapter
/// for the expansion code that holds C strings).
///
/// # Safety
/// `es` is null or valid, and `s` and `end` are C strings.
unsafe fn format_skip1_c(es: *mut format_expand_state, s: *const u8, end: *const u8) -> *const u8 {
    // SAFETY: as the caller says.
    unsafe {
        let text = CStr::from_ptr(s.cast()).to_bytes();
        let end = CStr::from_ptr(end.cast()).to_bytes();
        match format_skip1(es.as_ref(), text, end) {
            Some(i) => s.add(i),
            None => null(),
        }
    }
}

/// Skip until end. (adapter for the callers that hold a C string; see `format_skip_bytes`)
///
/// # Safety
/// `s` and `end` are NUL-terminated strings.
pub unsafe fn format_skip(s: *const u8, end: *const u8) -> *const u8 {
    // SAFETY: as the caller says.
    let (text, end) = unsafe {
        (
            CStr::from_ptr(s.cast()).to_bytes(),
            CStr::from_ptr(end.cast()).to_bytes(),
        )
    };
    match format_skip_bytes(text, end) {
        // SAFETY: i is a position in the string that s points to.
        Some(i) => unsafe { s.add(i) },
        None => null(),
    }
}

/// Return left and right alternatives separated by commas, expanded if `expand`. None if there is
/// no comma (or the format has run out of time).
fn format_choose(
    es: &mut format_expand_state,
    s: &[u8],
    expand: bool,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let s = until_nul(s);
    let at = format_skip1(Some(es), s, b",")?;
    let (left, right) = (&s[..at], &s[at + 1..]);

    if expand {
        let left = format_expand_bytes(es, left);
        let right = format_expand_bytes(es, right);
        Some((left, right))
    } else {
        Some((left.to_vec(), right.to_vec()))
    }
}

/// Return left and right alternatives separated by commas (adapter for the expansion code that
/// holds C strings).
///
/// # Safety
/// `es` is valid, `s` is a C string, and `left` and `right` are valid for a write. The two
/// strings are new memory, which the caller frees.
unsafe fn format_choose_c(
    es: *mut format_expand_state,
    s: *const u8,
    left: *mut *mut u8,
    right: *mut *mut u8,
    expand: c_int,
) -> c_int {
    // SAFETY: as the caller says.
    unsafe {
        let text = CStr::from_ptr(s.cast()).to_bytes();
        let Some((l, r)) = format_choose(&mut *es, text, expand != 0) else {
            return -1;
        };
        *left = xstrdup_bytes(&l).as_ptr();
        *right = xstrdup_bytes(&r).as_ptr();
        0
    }
}

/// Expand a template to bytes (adapter for the expansion code that works on bytes, while
/// `format_expand1` works on C strings).
fn format_expand_bytes(es: &mut format_expand_state, fmt: &[u8]) -> Vec<u8> {
    let fmt = CString::new(until_nul(fmt)).unwrap_or_default();
    // SAFETY: the template is a C string, and the state is valid.
    unsafe {
        let expanded = format_expand1(es, fmt.as_ptr().cast());
        let bytes = CStr::from_ptr(expanded.cast()).to_bytes().to_vec();
        free_(expanded);
        bytes
    }
}

/// Check format has not taken too long. With a loop counter, the time is read only once in
/// `FORMAT_TIME_LOOP_CHECK` calls.
fn format_check_time(es: &format_expand_state, check: Option<&mut u32>) -> bool {
    if let Some(check) = check {
        *check = check.wrapping_add(1);
        if *check % FORMAT_TIME_LOOP_CHECK != 0 {
            return true;
        }
    }

    let t = format_clock().wrapping_sub(es.start_time);
    if t < FORMAT_TIME_LIMIT {
        return true;
    }
    format_log!(es, "format_check_time", "reached time limit ({})", t);
    false
}

/// Is this true?
pub unsafe fn format_true(s: *const u8) -> bool {
    unsafe { !s.is_null() && *s != b'\0' && (*s != b'0' || *s.add(1) != b'\0') }
}

/// `format_true` for the bytes of an expanded text: not empty and not "0".
pub fn format_true_bytes(s: &[u8]) -> bool {
    !s.is_empty() && s != b"0"
}

/// Check if modifier end.
pub fn format_is_end(c: u8) -> bool {
    c == b';' || c == b':'
}

/// Add to modifier list.
pub unsafe fn format_add_modifier(
    list: *mut *mut format_modifier,
    count: *mut u32,
    c: *const u8,
    n: usize,
    argv: *mut *mut u8,
    argc: i32,
) {
    unsafe {
        *list = xreallocarray_(*list, (*count) as usize + 1).as_ptr();
        let fm = (*list).add(*count as usize);
        (*count) += 1;

        memcpy((*fm).modifier.as_mut_ptr().cast(), c.cast(), n);
        (*fm).modifier[n] = b'\0';
        (*fm).size = n as u32;

        (*fm).argv = argv;
        (*fm).argc = argc;
    }
}

/// Free modifier list.
pub unsafe fn format_free_modifiers(list: *mut format_modifier, count: u32) {
    unsafe {
        for i in 0..count as usize {
            cmd_free_argv((*list.add(i)).argc, (*list.add(i)).argv);
        }
        free_(list);
    }
}

/// Build modifier list.
pub unsafe fn format_build_modifiers(
    es: *mut format_expand_state,
    s: *mut *const u8,
    count: *mut u32,
) -> *mut format_modifier {
    unsafe {
        let mut cp = *s;
        let mut end: *const u8;
        let mut list: *mut format_modifier = null_mut();

        let mut last: [u8; 4] = *b"X;:\0";
        let last: *mut u8 = last.as_mut_ptr();

        // char c, last[] = "X;:", **argv, *value;
        // int argc;

        // Modifiers are a ; separated list of the forms:
        //      l,m,C,a,b,c,d,I,n,t,w,q,E,T,S,W,P,O,V,R,A,<,>
        // 	=a
        // 	=/a
        //      =/a/
        // 	s/a/b/
        // 	s/a/b
        // 	||,&&,!=,==,<=,>=

        *count = 0;

        while *cp != b'\0' && *cp != b':' {
            // Skip any separator character.
            if *cp == b';' {
                cp = cp.add(1);
            }
            if *cp == b'\0' {
                break;
            }

            // Check single character modifiers with no arguments.
            if !strchr(c!("labdnwETSWPOVL!<>A"), *cp as i32).is_null() && format_is_end(*cp.add(1))
            {
                format_add_modifier(&raw mut list, count, cp, 1, null_mut(), 0);
                cp = cp.add(1);
                continue;
            }

            // Then try double character with no arguments.
            if (memcmp(c!("||").cast(), cp.cast(), 2) == 0
                || memcmp(c!("&&").cast(), cp.cast(), 2) == 0
                || memcmp(c!("!!").cast(), cp.cast(), 2) == 0
                || memcmp(c!("!=").cast(), cp.cast(), 2) == 0
                || memcmp(c!("==").cast(), cp.cast(), 2) == 0
                || memcmp(c!("<=").cast(), cp.cast(), 2) == 0
                || memcmp(c!(">=").cast(), cp.cast(), 2) == 0)
                && format_is_end(*cp.add(2))
            {
                format_add_modifier(&raw mut list, count, cp, 2, null_mut(), 0);
                cp = cp.add(2);
                continue;
            }

            // Now try single character with arguments.
            if strchr(c!("ImCLNPSOVst=pReqWcA"), *cp as i32).is_null() {
                break;
            }
            let mut c = *cp;

            // No arguments provided.
            if format_is_end(*cp.add(1)) {
                format_add_modifier(&raw mut list, count, cp, 1, null_mut(), 0);
                cp = cp.add(1);
                continue;
            }
            let mut argv: *mut *mut u8 = null_mut();
            let mut argc = 0;

            // Single argument with no wrapper character.
            if ispunct(*cp.add(1) as i32) == 0 || *cp.add(1) == b'-' {
                end = format_skip1_c(es, cp.add(1), c!(":;"));
                if end.is_null() {
                    break;
                }

                argv = xcalloc1();
                let value = format_unescape_c(es, cp.add(1), end.offset_from(cp.add(1)) as usize);
                *argv = format_expand1(es, value);
                free_(value);
                argc = 1;

                format_add_modifier(&raw mut list, count, &raw mut c, 1, argv, argc);
                cp = end;
                continue;
            }

            // Multiple arguments with a wrapper character.
            *last = *cp.add(1);
            cp = cp.add(1);
            loop {
                if *cp == *last && format_is_end(*cp.add(1)) {
                    cp = cp.add(1);
                    break;
                }
                end = format_skip1_c(es, cp.add(1), last);
                if end.is_null() {
                    break;
                }
                cp = cp.add(1);

                argv = xreallocarray_(argv, argc as usize + 1).as_ptr();
                let value = format_unescape_c(es, cp, end.offset_from(cp) as usize);
                *argv.add(argc as usize) = format_expand1(es, value);
                argc += 1;
                free_(value);

                cp = end;
                if format_is_end(*cp) {
                    break;
                }
            }
            format_add_modifier(&raw mut list, count, &raw mut c, 1, argv, argc);
        }
        if *cp != b':' {
            format_free_modifiers(list, *count);
            *count = 0;
            return null_mut();
        }
        *s = cp.add(1);
        list
    }
}

/// Match using the fuzzy matcher: "1" or "0", or with positions the comma separated columns of the
/// matched characters ("" for no match).
fn format_match_fuzzy(pattern: &[u8], text: &[u8], positions: bool) -> Vec<u8> {
    // Bytes that are not UTF-8 are not drawn and have no width.
    let drawn: String = text.utf8_chunks().map(|chunk| chunk.valid()).collect();
    let width = format_width(drawn.as_bytes()).max(1);

    let value = match fuzzy_match(pattern, text, width) {
        None if positions => String::new(),
        None => "0".to_string(),
        Some(_) if !positions => "1".to_string(),
        Some(result) => result
            .columns
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(","),
    };
    value.into_bytes()
}

/// The text of a truth value for a format: "1" or "0".
fn format_bool_text(value: bool) -> Vec<u8> {
    vec![if value { b'1' } else { b'0' }]
}

/// The argument of a modifier that has a number (`index`), as bytes to its first NUL, or none if it
/// has not so many.
fn format_modifier_arg(fm: &format_modifier, index: usize) -> Option<&[u8]> {
    if index >= usize::try_from(fm.argc).unwrap_or_default() {
        return None;
    }
    // SAFETY: `argv` has `argc` pointers to C strings, which live as long as the modifier.
    unsafe { cstr_bytes(*fm.argv.add(index)) }
}

/// The `m` modifier: does the text match the pattern? The flags are the first argument of the
/// modifier: `p` and `z` for the fuzzy match (with `p` the result is the columns of the matched
/// characters, "" for no match), `r` for a regular expression, otherwise a glob, and `i` to ignore
/// case. The result is "1" or "0" with no `p`. The pattern and the text end at their first NUL byte.
fn format_match(flags: &[u8], pattern: &[u8], text: &[u8]) -> Vec<u8> {
    let (flags, pattern, text) = (until_nul(flags), until_nul(pattern), until_nul(text));
    let has = |c: u8| flags.contains(&c);

    if has(b'p') {
        return format_match_fuzzy(pattern, text, true);
    }
    if has(b'z') {
        return format_match_fuzzy(pattern, text, false);
    }
    let matched = if !has(b'r') {
        let flags = if has(b'i') { FNM_CASEFOLD } else { 0 };
        fnmatch_bytes(pattern, text, flags)
    } else {
        let mut flags = REG_EXTENDED | REG_NOSUB;
        if has(b'i') {
            flags |= REG_ICASE;
        }
        // The text as a C string for the search.
        let mut c_text = text.to_vec();
        c_text.push(b'\0');
        CString::new(pattern)
            .ok()
            .and_then(|pattern| Regex::new(&pattern, flags))
            .is_some_and(|re| re.exec(&c_text).is_some())
    };
    format_bool_text(matched)
}

/// The `m` modifier (adapter for `format_replace`, which holds C strings; see `format_match`).
///
/// # Safety
/// `fm` is a valid modifier, and `pattern` and `text` are C strings.
unsafe fn format_match_c(fm: *mut format_modifier, pattern: *const u8, text: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let flags = format_modifier_arg(&*fm, 0).unwrap_or_default();
        let value = format_match(
            flags,
            cstr_bytes(pattern).unwrap_or_default(),
            cstr_bytes(text).unwrap_or_default(),
        );
        xstrdup_bytes(&value).as_ptr()
    }
}

/// The `s` modifier: replace the matches of an expression in a text. `flags` is the third argument
/// of the modifier: `i` ignores case. The text is not changed if the expression is not valid.
fn format_sub(flags: Option<&[u8]>, text: &[u8], pattern: &[u8], with: &[u8]) -> Vec<u8> {
    let mut cflags = REG_EXTENDED;
    if flags.is_some_and(|flags| until_nul(flags).contains(&b'i')) {
        cflags |= REG_ICASE;
    }
    regsub(pattern, with, text, cflags).unwrap_or_else(|| until_nul(text).to_vec())
}

/// The `s` modifier (adapter for `format_replace`, which holds C strings; see `format_sub`).
///
/// # Safety
/// `fm` is a valid modifier, and `text`, `pattern` and `with` are C strings.
unsafe fn format_sub_c(
    fm: *mut format_modifier,
    text: *const u8,
    pattern: *const u8,
    with: *const u8,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let value = format_sub(
            format_modifier_arg(&*fm, 2),
            cstr_bytes(text).unwrap_or_default(),
            cstr_bytes(pattern).unwrap_or_default(),
            cstr_bytes(with).unwrap_or_default(),
        );
        xstrdup_bytes(&value).as_ptr()
    }
}

/// The `C` modifier: the number of the first line of a pane that has the text. `flags` is the first
/// argument of the modifier: `r` for a regular expression and `i` to ignore case.
fn format_search(flags: &[u8], wp: PaneId, text: &[u8]) -> Vec<u8> {
    let flags = until_nul(flags);
    let term = CString::new(until_nul(text)).unwrap_or_default();
    let line = window_pane_search_id(wp, &term, flags.contains(&b'r'), flags.contains(&b'i'));
    line.to_string().into_bytes()
}

/// The `C` modifier (adapter for `format_replace`, which holds C strings; see `format_search`).
///
/// # Safety
/// `fm` is a valid modifier, `wp` is a valid pane and `s` is a C string.
unsafe fn format_search_c(fm: *mut format_modifier, wp: *mut window_pane, s: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let flags = format_modifier_arg(&*fm, 0).unwrap_or_default();
        let value = format_search(flags, pane_id_of(wp), cstr_bytes(s).unwrap_or_default());
        xstrdup_bytes(&value).as_ptr()
    }
}

/// Handle unary boolean operators, "!" and "!!".
fn format_bool_op_1(es: &mut format_expand_state, fmt: &[u8], not: bool) -> Vec<u8> {
    let expanded = format_expand_bytes(es, fmt);
    format_bool_text(format_true_bytes(&expanded) != not)
}

/// Handle n-ary boolean operators, "&&" and "||".
fn format_bool_op_n(es: &mut format_expand_state, fmt: &[u8], and: bool) -> Vec<u8> {
    let mut result = and;
    let mut rest = until_nul(fmt);

    // Stop at the first operand that decides the result.
    while result == and {
        let end = format_skip1(Some(es), rest, b",");
        let operand = &rest[..end.unwrap_or(rest.len())];
        let expanded = format_expand_bytes(es, operand);
        format_log!(
            es,
            "format_bool_op_n",
            "operator {} has operand: {}",
            if and { "&&" } else { "||" },
            _b(&expanded),
        );

        result = format_true_bytes(&expanded);

        let Some(end) = end else {
            break;
        };
        rest = &rest[end + 1..];
    }

    format_bool_text(result)
}

/// Handle the unary and n-ary boolean operators (adapter for `format_replace`, which holds C
/// strings; see `format_bool_op_1` and `format_bool_op_n`). `op` is 0 for "!", 1 for "!!", 2 for "||"
/// and 3 for "&&".
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_bool_op_c(es: *mut format_expand_state, fmt: *const u8, op: u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let (es, fmt) = (&mut *es, cstr_bytes(fmt).unwrap_or_default());
        let value = match op {
            0 => format_bool_op_1(es, fmt, true),
            1 => format_bool_op_1(es, fmt, false),
            2 => format_bool_op_n(es, fmt, false),
            _ => format_bool_op_n(es, fmt, true),
        };
        xstrdup_bytes(&value).as_ptr()
    }
}

/// The `N/s` modifier: is there a session with the expanded name?
fn format_session_name(es: &mut format_expand_state, fmt: &[u8]) -> Vec<u8> {
    let name = format_expand_bytes(es, fmt);
    // The names of the sessions are valid UTF-8.
    let found = std::str::from_utf8(&name)
        .ok()
        .and_then(find_session_id_by_name)
        .is_some();
    format_bool_text(found)
}

/// The `N/s` modifier (adapter for `format_replace`, which holds C strings).
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_session_name_c(es: *mut format_expand_state, fmt: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let value = format_session_name(&mut *es, cstr_bytes(fmt).unwrap_or_default());
        xstrdup_bytes(&value).as_ptr()
    }
}

/// Sort criteria from the argument of a loop modifier (S, W, P or L): n is the name, t the
/// activity, i or no letter is `default` (the id of a session, the order of a list for W and L, the
/// pane ID for P), and r reverses it. `fields` is false for P, which has i (the index) and z (the Z
/// order) and otherwise `default`.
unsafe fn format_loop_sort_arg(
    fm: *const format_modifier,
    default: sort_order,
    fields: bool,
) -> sort_criteria {
    unsafe {
        let mut sc = sort_criteria {
            order: default,
            reversed: false,
            order_seq: None,
        };
        if (*fm).argc < 1 {
            return sc;
        }
        let arg = *(*fm).argv;
        let has = |ch: u8| !strchr(arg, ch as i32).is_null();
        if fields && !has(b'i') {
            if has(b'n') {
                sc.order = SORT_NAME;
            } else if has(b't') {
                sc.order = SORT_ACTIVITY;
            }
        } else if !fields {
            if has(b'i') {
                sc.order = SORT_INDEX;
            } else if has(b'z') {
                sc.order = SORT_Z;
            }
        }
        sc.reversed = has(b'r');
        sc
    }
}

/// The templates of a loop: the one for all the items, and the one for the active item if the
/// format has two (`all,active`).
fn format_loop_templates(es: &mut format_expand_state, fmt: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    match format_choose(es, fmt, false) {
        Some((all, active)) => (all, Some(active)),
        None => (fmt.to_vec(), None),
    }
}

/// Expand the template for item `i` of a loop, in a new tree of the client and the item of the tree
/// of the loop. The tree has `loop_index` and `loop_last_flag` (`last`), and then the keys that
/// `build` adds.
fn format_loop_item(
    es: &format_expand_state,
    template: &[u8],
    (tag, client): (i32, Option<ClientId>),
    (i, last): (usize, bool),
    build: impl FnOnce(&mut FormatTree),
) -> Vec<u8> {
    let ft = es.ft;
    let mut nft = FormatTree::new(client, ft.item, tag, ft.flags);
    nft.add("loop_index", i);
    nft.add("loop_last_flag", last as i32);
    build(&mut nft);

    let mut next = es.copy_for(nft.tree(), format_expand_flags::empty());
    format_expand_bytes(&mut next, template)
}

/// Loop over sessions: the text of the template for each session, in the order of the criteria.
fn format_loop_sessions(es: &mut format_expand_state, fmt: &[u8], sc: &sort_criteria) -> Vec<u8> {
    let ft = es.ft;
    let (all, active) = format_loop_templates(es, fmt);
    // The session of the client, if there is one.
    let client_session = ft
        .c_live()
        .and_then(client_flags_and_session)
        .and_then(|(_, s)| s);

    let sessions = sort_get_session_ids(sc);
    let n = sessions.len();
    let mut out = Vec::new();
    for (i, s) in sessions.into_iter().enumerate() {
        format_log!(es, "format_loop_sessions", "session loop: ${}", s.0);
        let template = match &active {
            Some(active) if client_session == Some(s) => active,
            _ => &all,
        };
        out.extend(format_loop_item(
            es,
            template,
            (FORMAT_NONE, ft.client_id()),
            (i, i + 1 == n),
            |nft| nft.defaults(ft.c_live(), Some(s), None, None),
        ));
    }
    out
}

/// Loop over sessions (adapter for `format_replace`, which holds C strings).
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_loop_sessions_c(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let value = format_loop_sessions(&mut *es, cstr_bytes(fmt).unwrap_or_default(), sc);
        xstrdup_bytes(&value).as_ptr()
    }
}

// The last caller of `window::name_ptr` is gone. lib.rs is not edited here, so this use keeps the
// method from being dead code. Delete both when lib.rs can be edited.
const _: fn(&window) -> *const u8 = window::name_ptr;

/// The `N/w` modifier: is there a window with the expanded name in the session of the tree? None if
/// the tree has no session.
fn format_window_name(es: &mut format_expand_state, fmt: &[u8]) -> Option<Vec<u8>> {
    // A session that is not in the table any more is no session.
    let Some(s) = es.ft.s.filter(|_| es.ft.with_session(|_| ()).is_some()) else {
        format_log!(es, "format_window_name", "window name but no session");
        return None;
    };

    let name = format_expand_bytes(es, fmt);
    let found = session_winlink_ids(s)
        .filter_map(winlink_window)
        .any(|w| with_state(|st| st.windows.with_any(w, |w| w.name_bytes() == name)) == Some(true));
    Some(format_bool_text(found))
}

/// The `N/w` modifier (adapter for `format_replace`, which holds C strings). Null if the tree has no
/// session.
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_window_name_c(es: *mut format_expand_state, fmt: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        match format_window_name(&mut *es, cstr_bytes(fmt).unwrap_or_default()) {
            Some(value) => xstrdup_bytes(&value).as_ptr(),
            None => null_mut(),
        }
    }
}

/// The text of an option as a format shows it: the key is the key of an array item or none. The
/// bytes are those of the text, which is not changed to UTF-8.
///
/// # Safety
/// `o` points to a valid option.
unsafe fn format_option_text(o: *mut options_entry, key: Option<&str>, numeric: i32) -> Vec<u8> {
    // SAFETY: as the caller says. The text is a new C string that is freed after the copy.
    unsafe {
        let text = options_to_string(o, key, numeric);
        let bytes = CStr::from_ptr(text.cast()).to_bytes().to_vec();
        free_(text);
        bytes
    }
}

/// Add neighbour window variables to the format tree: the index and the active flag of the
/// window, and its user options, with the prefix in front of each name.
fn format_add_window_neighbour(nft: &mut FormatTree, wl: WinlinkId, s: SessionId, prefix: &str) {
    nft.add(
        &format!("{prefix}_window_index"),
        winlink_idx(wl).unwrap_or_default(),
    );
    nft.add(
        &format!("{prefix}_window_active"),
        (session_curw(s) == Some(wl)) as i32,
    );

    let Some(oo) = winlink_window(wl)
        .and_then(|w| with_state(|st| st.windows.with_any(w, window::options_ptr)))
        .filter(|oo| !oo.is_null())
    else {
        return;
    };
    // SAFETY: the options belong to a window that is in the table, and nothing changes them while
    // the loop runs.
    unsafe {
        let mut o = options_first(oo);
        while !o.is_null() {
            let oname = options_name_bytes(o);
            if is_user_option_name(oname) {
                let oval = format_option_text(o, None, 1);
                nft.put(&[prefix.as_bytes(), b"_", oname].concat(), &oval);
            }
            o = options_next(o);
        }
    }
}

/// Loop over windows: the text of the template for each window of the session of the tree, in the
/// order of the criteria. None if the tree has no session.
fn format_loop_windows(
    es: &mut format_expand_state,
    fmt: &[u8],
    sc: &sort_criteria,
) -> Option<Vec<u8>> {
    let ft = es.ft;
    let Some(s) = ft.s_live() else {
        format_log!(es, "format_loop_windows", "window loop but no session");
        return None;
    };
    let (all, active) = format_loop_templates(es, fmt);

    let winlinks = sort_get_winlink_ids_session(s, sc);
    let n = winlinks.len();
    let mut out = Vec::new();
    for (i, &wl) in winlinks.iter().enumerate() {
        let w = winlink_window(wl).map_or(0, |w| w.0);
        format_log!(
            es,
            "format_loop_windows",
            "window loop: {} @{}",
            winlink_idx(wl).unwrap_or_default(),
            w,
        );
        let template = match &active {
            Some(active) if session_curw(s) == Some(wl) => active,
            _ => &all,
        };

        out.extend(format_loop_item(
            es,
            template,
            (FORMAT_WINDOW as i32 | w as i32, ft.client_id()),
            (i, i + 1 == n),
            |nft| {
                nft.defaults(ft.c_live(), ft.s_live(), Some(wl), None);

                // Add neighbour window data to the format tree.
                let curw = session_curw(s);
                nft.add(
                    "window_after_active",
                    (i > 0 && Some(winlinks[i - 1]) == curw) as i32,
                );
                nft.add(
                    "window_before_active",
                    (i + 1 < n && Some(winlinks[i + 1]) == curw) as i32,
                );
                if i + 1 < n {
                    format_add_window_neighbour(nft, winlinks[i + 1], s, "next");
                }
                if i > 0 {
                    format_add_window_neighbour(nft, winlinks[i - 1], s, "prev");
                }
            },
        ));
    }
    Some(out)
}

/// Loop over windows (adapter for `format_replace`, which holds C strings). Null if the tree has
/// no session.
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_loop_windows_c(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        match format_loop_windows(&mut *es, cstr_bytes(fmt).unwrap_or_default(), sc) {
            Some(value) => xstrdup_bytes(&value).as_ptr(),
            None => null_mut(),
        }
    }
}

/// Loop over panes: the text of the template for each pane of the window of the tree, in the order
/// of the criteria. None if the tree has no window.
fn format_loop_panes(
    es: &mut format_expand_state,
    fmt: &[u8],
    sc: &sort_criteria,
) -> Option<Vec<u8>> {
    let ft = es.ft;
    let Some(w) = ft.w_live() else {
        format_log!(es, "format_loop_panes", "pane loop but no window");
        return None;
    };
    let (all, active) = format_loop_templates(es, fmt);

    let panes = sort_get_pane_ids_window(w, sc);
    let n = panes.len();
    let mut out = Vec::new();
    for (i, wp) in panes.into_iter().enumerate() {
        format_log!(es, "format_loop_panes", "pane loop: %{}", wp.0);
        let template = match &active {
            Some(active) if window_active_id(w) == Some(wp) => active,
            _ => &all,
        };
        out.extend(format_loop_item(
            es,
            template,
            (FORMAT_PANE as i32 | wp.0 as i32, ft.client_id()),
            (i, i + 1 == n),
            |nft| nft.defaults(ft.c_live(), ft.s_live(), ft.wl_live(), Some(wp)),
        ));
    }
    Some(out)
}

/// Loop over panes (adapter for `format_replace`, which holds C strings). Null if the tree has no
/// window.
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_loop_panes_c(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        match format_loop_panes(&mut *es, cstr_bytes(fmt).unwrap_or_default(), sc) {
            Some(value) => xstrdup_bytes(&value).as_ptr(),
            None => null_mut(),
        }
    }
}

/// An item of a loop over options (O): an option, or an item of an array option.
struct LoopOption {
    name: Vec<u8>,
    /// The key of the item of an array option, or none for an option that is not an array or an
    /// array with no item.
    key: Option<String>,
    /// The text of the option or of the item.
    text: Vec<u8>,
    is_hook: bool,
    is_user: bool,
    is_array: bool,
    first: bool,
    last: bool,
    /// The number of items of the array of the option.
    count: u32,
    /// Is this the last item of the loop?
    last_item: bool,
}

/// The items of a loop over options: an item for each option that is not an array or has no item,
/// and one for each item of an array option. The texts are copied, so the options can change while
/// the loop expands.
///
/// # Safety
/// `oo` points to valid options.
unsafe fn format_loop_option_items(oo: *mut options) -> Vec<LoopOption> {
    // SAFETY: as the caller says, and the entries and the items are valid until the options change.
    unsafe {
        let mut items = Vec::new();
        let mut o = options_first(oo);
        while !o.is_null() {
            let name = until_nul(options_name_bytes(o)).to_vec();
            let oe = options_table_entry(o);
            let is_hook = !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0;
            let is_user = oe.is_null();
            let is_array = options_is_array(o);
            let last_option = options_next(o).is_null();

            let mut count = 0;
            let mut a = options_array_first(o);
            while !a.is_null() {
                count += 1;
                a = options_array_next(a);
            }

            if !is_array || count == 0 {
                items.push(LoopOption {
                    name,
                    key: None,
                    text: format_option_text(o, None, 0),
                    is_hook,
                    is_user,
                    is_array,
                    first: is_array,
                    last: is_array,
                    count,
                    last_item: last_option,
                });
            } else {
                let mut a = options_array_first(o);
                while !a.is_null() {
                    let key = options_array_item_key(a);
                    let next = options_array_next(a);
                    items.push(LoopOption {
                        name: name.clone(),
                        key: Some(key.to_string()),
                        text: format_option_text(o, Some(key), 0),
                        is_hook,
                        is_user,
                        is_array: true,
                        first: a == options_array_first(o),
                        last: next.is_null(),
                        count,
                        last_item: next.is_null() && last_option,
                    });
                    a = next;
                }
            }
            o = options_next(o);
        }
        items
    }
}

/// The options that a loop over options (O) goes through: `flags` is v for the server options, or
/// g for the global ones and s, w or p for the session, window or pane options (s is the default).
/// None if there are none.
fn format_loop_options_tree(ft: &format_tree, flags: &[u8]) -> Option<NonNull<options>> {
    let flags = if flags.is_empty() {
        b"s".as_slice()
    } else {
        flags
    };
    let has = |ch: u8| flags.contains(&ch);
    let global = has(b'g');
    // SAFETY: the global options are set up when the server runs, and the statics are not changed
    // while a format expands.
    let (global_o, global_w, global_s) =
        unsafe { (GLOBAL_OPTIONS, GLOBAL_W_OPTIONS, GLOBAL_S_OPTIONS) };

    let oo = if has(b'v') {
        global_o
    } else if has(b'w') {
        if global {
            global_w
        } else {
            ft.with_window(window::options_ptr).unwrap_or(null_mut())
        }
    } else if has(b's') {
        if global {
            global_s
        } else {
            ft.with_session(session::options_ptr).unwrap_or(null_mut())
        }
    } else if has(b'p') {
        // There are no global pane options.
        if global {
            null_mut()
        } else {
            ft.with_pane(window_pane::options_ptr).unwrap_or(null_mut())
        }
    } else if global {
        global_s
    } else {
        null_mut()
    };
    NonNull::new(oo)
}

/// Loop over options: the text of the template for each option, and for each item of an array
/// option. `flags` chooses the options (see `format_loop_options_tree`).
fn format_loop_options(es: &mut format_expand_state, fmt: &[u8], flags: &[u8]) -> Vec<u8> {
    let ft = es.ft;
    let Some(oo) = format_loop_options_tree(ft, flags) else {
        return Vec::new();
    };
    // SAFETY: the options belong to an object that is in its table, or they are global, and nothing
    // changes them while the items are copied.
    let items = unsafe { format_loop_option_items(oo.as_ptr()) };

    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match &item.key {
            Some(key) => format_log!(
                es,
                "format_loop_options",
                "option loop: {}[{}]",
                _b(&item.name),
                key
            ),
            None => format_log!(es, "format_loop_options", "option loop: {}", _b(&item.name)),
        }
        let key = item.key.as_deref().unwrap_or_default();
        out.extend(format_loop_item(
            es,
            fmt,
            (FORMAT_NONE, ft.client_id()),
            (i, item.last_item),
            |nft| {
                nft.add_bytes("option_name", &item.name);
                nft.add_bytes("option_value", &item.text);
                nft.add("option_is_hook", item.is_hook as i32);
                nft.add("option_is_user", item.is_user as i32);
                nft.add("option_is_array", item.is_array as i32);
                nft.add("option_array_key", key);
                nft.add("option_array_index", key);
                nft.add("option_array_first", item.first as i32);
                nft.add("option_array_last", item.last as i32);
                nft.add("option_array_count", item.count);
                nft.defaults(ft.c_live(), ft.s_live(), ft.wl_live(), ft.wp_live());
            },
        ));
    }
    out
}

/// Loop over options (adapter for `format_replace`, which holds C strings).
///
/// # Safety
/// `es` is valid, and `fmt` and `flags` are C strings.
unsafe fn format_loop_options_c(
    es: *mut format_expand_state,
    fmt: *const u8,
    flags: *const u8,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let value = format_loop_options(
            &mut *es,
            cstr_bytes(fmt).unwrap_or_default(),
            cstr_bytes(flags).unwrap_or_default(),
        );
        xstrdup_bytes(&value).as_ptr()
    }
}

/// A variable of an environment as a loop over it (E) reads it: the name, the value (none for a
/// variable that is removed) and if it is hidden.
struct LoopEnviron {
    name: Vec<u8>,
    value: Option<Vec<u8>>,
    hidden: bool,
}

/// The variables of an environment, in order.
fn format_loop_environ_items(env: &Environ) -> Vec<LoopEnviron> {
    env.iter()
        .map(|envent| LoopEnviron {
            name: envent.name().to_vec(),
            value: envent.value().map(<[u8]>::to_vec),
            hidden: envent.flags.intersects(environ_flags::ENVIRON_HIDDEN),
        })
        .collect()
}

/// The environment that a loop over an environment goes through: `flags` is s or nothing for the
/// environment of the session of the tree, g for the global one, or c for the one of the client of
/// the tree. None if there is none.
fn format_loop_environ_source(ft: &format_tree, flags: &[u8]) -> Option<Vec<LoopEnviron>> {
    match flags {
        b"" | b"s" if ft.s_live().is_some() => ft
            .s_live()
            .and_then(|s| with_session_environ(s, |env| format_loop_environ_items(env))),
        b"g" => with_global_environ(|env| format_loop_environ_items(env)),
        b"c" => {
            let env = ft
                .client_id()
                .and_then(|c| client_fields::with_client(c, |c| c.environ))?;
            // SAFETY: the environment of a client is made with the client and freed with it, and
            // the client is in the table. Nothing changes the environment while it is copied.
            unsafe { env.as_ref() }.map(format_loop_environ_items)
        }
        _ => None,
    }
}

/// Loop over an environment: the text of the template for each variable. `flags` chooses the
/// environment (see `format_loop_environ_source`).
fn format_loop_environ(es: &mut format_expand_state, fmt: &[u8], flags: &[u8]) -> Vec<u8> {
    let ft = es.ft;
    let Some(items) = format_loop_environ_source(ft, flags) else {
        return Vec::new();
    };

    let n = items.len();
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        format_log!(
            es,
            "format_loop_environ",
            "environment loop: {}",
            _b(&item.name)
        );
        out.extend(format_loop_item(
            es,
            fmt,
            (FORMAT_NONE, ft.client_id()),
            (i, i + 1 == n),
            |nft| {
                nft.add_bytes("environ_name", &item.name);
                nft.add_bytes("environ_value", item.value.as_deref().unwrap_or_default());
                nft.add("environ_hidden", item.hidden as i32);
                nft.add("environ_removed", item.value.is_none() as i32);
                nft.defaults(ft.c_live(), ft.s_live(), ft.wl_live(), ft.wp_live());
            },
        ));
    }
    out
}

/// Loop over an environment (adapter for `format_replace`, which holds C strings).
///
/// # Safety
/// `es` is valid, and `fmt` and `flags` are C strings.
unsafe fn format_loop_environ_c(
    es: *mut format_expand_state,
    fmt: *const u8,
    flags: *const u8,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let value = format_loop_environ(
            &mut *es,
            cstr_bytes(fmt).unwrap_or_default(),
            cstr_bytes(flags).unwrap_or_default(),
        );
        xstrdup_bytes(&value).as_ptr()
    }
}

/// Loop over clients: the text of the template for each client, in the order of the criteria.
fn format_loop_clients(es: &mut format_expand_state, fmt: &[u8], sc: &sort_criteria) -> Vec<u8> {
    let ft = es.ft;

    let clients = sort_get_client_ids(sc);
    let n = clients.len();
    let mut out = Vec::new();
    for (i, c) in clients.into_iter().enumerate() {
        if format_logging(ft) {
            // The name is a C string, or null if the client has not sent it yet.
            let name = client_fields::client_text(c, ClientText::Name).flatten();
            format_log!(
                es,
                "format_loop_clients",
                "client loop: {}",
                name.as_deref()
                    .map_or_else(|| "(null)".to_string(), |name| _b(name).to_string()),
            );
        }
        out.extend(format_loop_item(
            es,
            fmt,
            (0, Some(c)),
            (i, i + 1 == n),
            |nft| {
                nft.defaults(Some(c), ft.s_live(), ft.wl_live(), ft.wp_live());
            },
        ));
    }
    out
}

/// Loop over clients (adapter for `format_replace`, which holds C strings).
///
/// # Safety
/// `es` is valid, and `fmt` is a C string.
unsafe fn format_loop_clients_c(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let value = format_loop_clients(&mut *es, cstr_bytes(fmt).unwrap_or_default(), sc);
        xstrdup_bytes(&value).as_ptr()
    }
}

pub unsafe fn format_replace_expression(
    mexp: *mut format_modifier,
    es: *mut format_expand_state,
    copy: *const u8,
) -> *mut u8 {
    unsafe {
        let argc = (*mexp).argc;

        let value: *mut u8;

        let mut left: *mut u8 = null_mut();
        let mut right: *mut u8 = null_mut();

        'fail: {
            let mut use_fp: i32 = 0;
            let mut prec: i32 = 0;

            let mut mleft: f64;
            let mut mright: f64;

            enum Operator {
                Add,
                Subtract,
                Multiply,
                Divide,
                Modulus,
                Equal,
                NotEqual,
                GreaterThan,
                GreaterThanEqual,
                LessThan,
                LessThanEqual,
            }

            let operator = if streq_(*(*mexp).argv, "+") {
                Operator::Add
            } else if streq_(*(*mexp).argv, "-") {
                Operator::Subtract
            } else if streq_(*(*mexp).argv, "*") {
                Operator::Multiply
            } else if streq_(*(*mexp).argv, "/") {
                Operator::Divide
            } else if streq_(*(*mexp).argv, "%") || streq_(*(*mexp).argv, "m") {
                Operator::Modulus
            } else if streq_(*(*mexp).argv, "==") {
                Operator::Equal
            } else if streq_(*(*mexp).argv, "!=") {
                Operator::NotEqual
            } else if streq_(*(*mexp).argv, ">") {
                Operator::GreaterThan
            } else if streq_(*(*mexp).argv, "<") {
                Operator::LessThan
            } else if streq_(*(*mexp).argv, ">=") {
                Operator::GreaterThanEqual
            } else if streq_(*(*mexp).argv, "<=") {
                Operator::LessThanEqual
            } else {
                format_log1!(
                    es,
                    c!("format_replace_expression"),
                    "expression has no valid operator: '{}'",
                    _s(*(*mexp).argv),
                );
                break 'fail;
            };

            // The second argument may be flags.
            if argc >= 2 && !strchr(*(*mexp).argv.add(1), b'f' as i32).is_null() {
                use_fp = 1;
                prec = 2;
            }

            // The third argument may be precision.
            if argc >= 3 {
                prec = match strtonum(
                    *(*mexp).argv.add(2),
                    -FORMAT_MAX_PRECISION,
                    FORMAT_MAX_PRECISION,
                ) {
                    Ok(value) => value,
                    Err(errstr) => {
                        format_log1!(
                            es,
                            c!("format_replace_expression"),
                            "expression precision {}: {}",
                            errstr.to_string_lossy(),
                            _s(*(*mexp).argv.add(2)),
                        );
                        break 'fail;
                    }
                }
            }

            if format_choose_c(es, copy, &raw mut left, &raw mut right, 1) != 0 {
                format_log1!(
                    es,
                    c!("format_replace_expression"),
                    "expression syntax error"
                );
                break 'fail;
            }

            let left_text = CStr::from_ptr(left.cast()).to_bytes();
            let (parsed, taken) = strtod_prefix(left_text);
            mleft = parsed;
            if taken != left_text.len() {
                format_log1!(
                    es,
                    c!("format_replace_expression"),
                    "expression left side is invalid: {}",
                    _s(left),
                );
                break 'fail;
            }

            let right_text = CStr::from_ptr(right.cast()).to_bytes();
            let (parsed, taken) = strtod_prefix(right_text);
            mright = parsed;
            if taken != right_text.len() {
                format_log1!(
                    es,
                    c!("format_replace_expression"),
                    "expression right side is invalid: {}",
                    _s(right),
                );
                break 'fail;
            }

            if use_fp == 0 {
                mleft = (mleft as c_longlong) as f64;
                mright = (mright as c_longlong) as f64;
            }
            // Like printf, a negative precision means the default of 6 digits.
            let prec = if prec < 0 { 6 } else { prec as usize };
            format_log1!(
                es,
                c!("format_replace_expression"),
                "expression left side is: {1:0$}",
                prec,
                mleft,
            );
            format_log1!(
                es,
                c!("format_replace_expression"),
                "expression right side is: {1:0$}",
                prec,
                mright,
            );

            let result = match operator {
                Operator::Add => mleft + mright,
                Operator::Subtract => mleft - mright,
                Operator::Multiply => mleft * mright,
                Operator::Divide => mleft / mright,
                Operator::Modulus => mleft % mright,
                Operator::Equal => ((mleft - mright).abs() < 1e-9) as i32 as f64,
                Operator::NotEqual => ((mleft - mright).abs() > 1e-9) as i32 as f64,
                Operator::GreaterThan => (mleft > mright) as i32 as f64,
                Operator::GreaterThanEqual => (mleft >= mright) as i32 as f64,
                Operator::LessThan => (mleft < mright) as i32 as f64,
                Operator::LessThanEqual => (mleft <= mright) as i32 as f64,
            };

            value = if use_fp != 0 {
                format_nul!("{:.*}", prec, result)
            } else {
                format_nul!("{:.*}", prec, (result as c_longlong) as f64)
            };
            format_log1!(
                es,
                c!("format_replace_expression"),
                "expression result is {}",
                _s(value),
            );

            free_(right);
            free_(left);
            return value;
        }

        // fail:
        free_(right);
        free_(left);
        null_mut()
    }
}

/// Callback for the cycle timer: redraw the status line.
unsafe extern "C-unwind" fn format_cycle_callback(_fd: i32, _events: i16, c: NonNull<client>) {
    unsafe {
        let c = c.as_ptr();

        if (*c).message_string.is_null() && (*c).prompt.is_null() {
            (*c).flags |= client_flag::REDRAWSTATUS;
        }
    }
}

/// Arm the cycle timer to redraw the status line if it is not already.
unsafe fn format_cycle_start_timer(c: *mut client) {
    unsafe {
        let tv = libc::timeval {
            tv_sec: (FORMAT_CYCLE_PERIOD / 1000) as libc::time_t,
            tv_usec: ((FORMAT_CYCLE_PERIOD % 1000) * 1000) as libc::suseconds_t,
        };

        if event_initialized(&raw const (*c).cycle_timer) == 0 {
            evtimer_set(
                &raw mut (*c).cycle_timer,
                format_cycle_callback,
                NonNull::new_unchecked(c),
            );
        }
        if evtimer_pending(&raw const (*c).cycle_timer, null_mut()) == 0 {
            evtimer_add(&raw mut (*c).cycle_timer, &raw const tv);
        }
    }
}

/// Expand the "A" animation modifier: the frame in the comma separated list that is current.
unsafe fn format_cycle(es: *mut format_expand_state, frames: *const u8, count: u32) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;

        // A cycle is only expanded in a status format, and never in the command or output of #()
        // where it would change on every frame and make the job run again.
        if !ft.flags.intersects(format_flags::FORMAT_STATUS)
            || (*es)
                .flags
                .intersects(format_expand_flags::FORMAT_EXPAND_NOCYCLE)
            || *frames == b'\0'
        {
            return xstrdup(c!("")).as_ptr();
        }

        // There is at least one frame.
        let frames = CStr::from_ptr(frames.cast()).to_bytes();
        let n = frames.iter().filter(|&&b| b == b',').count() + 1;
        let index =
            (*es).start_time / u64::from(count.wrapping_mul(FORMAT_CYCLE_PERIOD)) % n as u64;

        // Redraw the status line so the frames advance on their own; a single frame never changes
        // so there is nothing to redraw for.
        if n > 1 && !(*ft).client_ptr().is_null() {
            format_cycle_start_timer((*ft).client_ptr());
        }

        let frame = frames
            .split(|&b| b == b',')
            .nth(index as usize)
            .unwrap_or_default();
        xstrndup(frame.as_ptr(), frame.len()).as_ptr()
    }
}

/// Replace a key.
pub unsafe fn format_replace(
    es: *mut format_expand_state,
    key: *const u8,
    keylen: usize,
    buf: *mut *mut u8,
    len: *mut usize,
    off: *mut usize,
) -> i32 {
    let __func__: *const u8 = c!("format_replace");

    unsafe {
        let ft = (*es).ft;
        let wp = (*ft).wp_ptr();
        let mut copy: *const u8;
        let mut marker: *const u8 = null();

        let mut time_format: *mut u8 = null_mut();

        let copy0: *mut u8;
        let mut found: *mut u8;
        let mut new: *mut u8;
        let mut value: *mut u8 = null_mut();
        let mut left: *mut u8 = null_mut();
        let mut right: *mut u8 = null_mut();

        let valuelen;

        let mut modifiers: format_modifiers = format_modifiers::empty();
        let mut limit: i32 = 0;
        let mut width: i32 = 0;
        let mut cycle_count: u32 = 1;

        let mut c;

        let list: *mut format_modifier;
        let mut cmp: *mut format_modifier = null_mut();
        let mut bool_op_n: *mut format_modifier = null_mut();
        // The flags of an options or environment loop.
        let mut loop_flags: *const u8 = c!("");
        // Sorting defaults.
        let mut sort_crit = sort_criteria {
            order: SORT_ORDER,
            reversed: false,
            order_seq: None,
        };
        let mut search: *mut format_modifier = null_mut();

        let mut sub: *mut *mut format_modifier = null_mut();
        let mut mexp: *mut format_modifier = null_mut();

        // let mut i = 0u32;
        let mut count = 0u32;
        let mut nsub = 0u32;

        'fail: {
            'done: {
                // Make a copy of the key.
                copy0 = xstrndup(key, keylen).as_ptr();
                copy = copy0;

                // Process modifier list.
                list = format_build_modifiers(es, &raw mut copy, &raw mut count);
                for i in 0..count {
                    let fm = list.add(i as usize);
                    if format_logging(ft) {
                        format_log1!(
                            es,
                            __func__,
                            "modifier {} is {}",
                            i,
                            _s((&raw mut (*fm).modifier).cast::<u8>())
                        );
                        for j in 0..(*fm).argc {
                            format_log1!(
                                es,
                                __func__,
                                "modifier {} argument {}: {}",
                                i,
                                j,
                                _s(*(*fm).argv.add(j as usize)),
                            );
                        }
                    }
                    if (*fm).size == 1 {
                        match (*fm).modifier[0] {
                            b'm' | b'<' | b'>' => cmp = fm,
                            b'!' => modifiers |= format_modifiers::FORMAT_NOT,
                            b'C' => search = fm,
                            b's' => {
                                if (*fm).argc < 2 {
                                } else {
                                    sub = xreallocarray_(sub, nsub as usize + 1).as_ptr();
                                    *sub.add(nsub as usize) = fm;
                                    nsub += 1;
                                }
                            }
                            b'=' => {
                                if (*fm).argc < 1 {
                                } else {
                                    limit =
                                        strtonum(*(*fm).argv, -FORMAT_MAX_WIDTH, FORMAT_MAX_WIDTH)
                                            .unwrap_or_default();
                                    if (*fm).argc >= 2 && !(*(*fm).argv.add(1)).is_null() {
                                        marker = *(*fm).argv.add(1);
                                    }
                                }
                            }
                            b'p' => {
                                if (*fm).argc < 1 {
                                    break;
                                } else {
                                    width =
                                        strtonum(*(*fm).argv, -FORMAT_MAX_WIDTH, FORMAT_MAX_WIDTH)
                                            .unwrap_or_default();
                                }
                            }
                            b'A' => {
                                modifiers |= format_modifiers::FORMAT_CYCLE;
                                if (*fm).argc >= 1 {
                                    cycle_count = strtonum(*(*fm).argv, 1, 100).unwrap_or(1);
                                }
                            }
                            b'w' => modifiers |= format_modifiers::FORMAT_WIDTH,
                            b'e' => {
                                if (*fm).argc < 1 || (*fm).argc > 3 {
                                } else {
                                    mexp = fm;
                                }
                            }
                            b'l' => modifiers |= format_modifiers::FORMAT_LITERAL,
                            b'a' => modifiers |= format_modifiers::FORMAT_CHARACTER,
                            b'b' => modifiers |= format_modifiers::FORMAT_BASENAME,
                            b'c' => {
                                modifiers |= format_modifiers::FORMAT_COLOUR;
                                if (*fm).argc >= 1 {
                                    if !strchr(*(*fm).argv, b'f' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_COLOUR_ESC_FG;
                                    }
                                    if !strchr(*(*fm).argv, b'b' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_COLOUR_ESC_BG;
                                    }
                                }
                            }
                            b'd' => modifiers |= format_modifiers::FORMAT_DIRNAME,
                            b'n' => modifiers |= format_modifiers::FORMAT_LENGTH,
                            b'I' => {
                                if (*fm).argc >= 1 {
                                    if !strchr(*(*fm).argv, b'f' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_CLIENT_TERMFEAT;
                                    }
                                    if !strchr(*(*fm).argv, b'c' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_CLIENT_TERMCAP;
                                    }
                                    if !strchr(*(*fm).argv, b'e' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_CLIENT_ENVIRON;
                                    }
                                }
                            }
                            b't' => {
                                modifiers |= format_modifiers::FORMAT_TIMESTRING;
                                if (*fm).argc >= 1 {
                                    if !strchr(*(*fm).argv, b'p' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_PRETTY;
                                    } else if !strchr(*(*fm).argv, b'r' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_RELATIVE;
                                    } else if !strchr(*(*fm).argv, b'd' as i32).is_null() {
                                        modifiers |= format_modifiers::FORMAT_DIFFERENCE;
                                    } else if (*fm).argc >= 2
                                        && !strchr(*(*fm).argv, b'f' as i32).is_null()
                                    {
                                        free_(time_format);
                                        time_format = format_strip_c(es, *(*fm).argv.add(1));
                                    }
                                }
                            }
                            b'q' => {
                                if (*fm).argc < 1 {
                                    modifiers |= format_modifiers::FORMAT_QUOTE_SHELL;
                                } else if !strchr(*(*fm).argv, b's' as i32).is_null() {
                                    modifiers |= format_modifiers::FORMAT_QUOTE_SHELL_SQ;
                                } else if !strchr(*(*fm).argv, b'e' as i32).is_null()
                                    || !strchr(*(*fm).argv, b'h' as i32).is_null()
                                {
                                    modifiers |= format_modifiers::FORMAT_QUOTE_STYLE;
                                } else if !strchr(*(*fm).argv, b'a' as i32).is_null() {
                                    modifiers |= format_modifiers::FORMAT_QUOTE_ARGUMENTS;
                                }
                            }
                            b'E' => modifiers |= format_modifiers::FORMAT_EXPAND,
                            b'T' => modifiers |= format_modifiers::FORMAT_EXPANDTIME,
                            b'N' => {
                                if (*fm).argc < 1 || !strchr(*(*fm).argv, b'w' as i32).is_null() {
                                    modifiers |= format_modifiers::FORMAT_WINDOW_NAME;
                                } else if !strchr(*(*fm).argv, b's' as i32).is_null() {
                                    modifiers |= format_modifiers::FORMAT_SESSION_NAME;
                                }
                            }
                            b'S' => {
                                modifiers |= format_modifiers::FORMAT_SESSIONS;
                                sort_crit = format_loop_sort_arg(fm, SORT_INDEX, true);
                            }
                            b'W' => {
                                modifiers |= format_modifiers::FORMAT_WINDOWS;
                                sort_crit = format_loop_sort_arg(fm, SORT_ORDER, true);
                            }
                            b'P' => {
                                modifiers |= format_modifiers::FORMAT_PANES;
                                sort_crit = format_loop_sort_arg(fm, SORT_CREATION, false);
                            }
                            b'O' => {
                                modifiers |= format_modifiers::FORMAT_OPTIONS;
                                if (*fm).argc == 1 {
                                    loop_flags = *(*fm).argv;
                                }
                            }
                            b'V' => {
                                modifiers |= format_modifiers::FORMAT_ENVIRON;
                                if (*fm).argc == 1 {
                                    loop_flags = *(*fm).argv;
                                }
                            }
                            b'L' => {
                                modifiers |= format_modifiers::FORMAT_CLIENTS;
                                sort_crit = format_loop_sort_arg(fm, SORT_ORDER, true);
                            }
                            b'R' => modifiers |= format_modifiers::FORMAT_REPEAT,
                            _ => (),
                        }
                    } else if (*fm).size == 2 {
                        if streq_((*fm).modifier.as_ptr(), "||")
                            || streq_((*fm).modifier.as_ptr(), "&&")
                        {
                            bool_op_n = fm;
                        } else if streq_((*fm).modifier.as_ptr(), "!!") {
                            modifiers |= format_modifiers::FORMAT_NOT_NOT;
                        } else if streq_((*fm).modifier.as_ptr(), "==")
                            || streq_((*fm).modifier.as_ptr(), "!=")
                            || streq_((*fm).modifier.as_ptr(), ">=")
                            || streq_((*fm).modifier.as_ptr(), "<=")
                        {
                            cmp = fm;
                        }
                    }
                }

                // Look up client capability, feature or environment.
                if modifiers.intersects(
                    format_modifiers::FORMAT_CLIENT_TERMCAP
                        | format_modifiers::FORMAT_CLIENT_TERMFEAT
                        | format_modifiers::FORMAT_CLIENT_ENVIRON,
                ) {
                    let c = (*ft).c_ptr();
                    if c.is_null()
                        || (*c).tty.term.is_null()
                        || (*c).flags.intersects(CLIENT_UNATTACHEDFLAGS)
                    {
                        value = xstrdup(c!("")).as_ptr();
                        break 'done;
                    }
                    let name = cstr_to_str(copy);
                    if modifiers.intersects(format_modifiers::FORMAT_CLIENT_TERMCAP) {
                        let present = tty_term_has_name((*c).tty.term, &name);
                        value = xstrdup(if present { c!("1") } else { c!("0") }).as_ptr();
                    }
                    if modifiers.intersects(format_modifiers::FORMAT_CLIENT_TERMFEAT) {
                        free_(value);
                        let present = tty_feature_present((*c).tty.term, &name);
                        value = xstrdup(if present { c!("1") } else { c!("0") }).as_ptr();
                    }
                    if modifiers.intersects(format_modifiers::FORMAT_CLIENT_ENVIRON) {
                        free_(value);
                        let envent = environ_find((*c).environ, copy);
                        value = match (!envent.is_null()).then(|| (*envent).value()).flatten() {
                            Some(v) => xstrdup_bytes(v).as_ptr(),
                            None => xstrdup(c!("")).as_ptr(),
                        };
                    }
                    break 'done;
                }

                // Is this an animation cycle?
                if modifiers.intersects(format_modifiers::FORMAT_CYCLE) {
                    value = format_cycle(es, copy, cycle_count);
                    format_log1!(es, __func__, "cycle '{}' is: {}", _s(copy), _s(value));
                    break 'done;
                }

                // Is this a literal string?
                if modifiers.intersects(format_modifiers::FORMAT_LITERAL) {
                    format_log1!(es, __func__, "literal string is '{}'", _s(copy));
                    value = format_unescape_c(es, copy, strlen(copy));
                    break 'done;
                }

                // Is this a character?
                if modifiers.intersects(format_modifiers::FORMAT_CHARACTER) {
                    new = format_expand1(es, copy);
                    value = match strtonum::<u8>(new, 32, 126) {
                        Ok(n) => format_nul!("{}", n as char),
                        Err(_) => xstrdup(c!("")).as_ptr(),
                    };
                    free_(new);
                    break 'done;
                }

                // Is this a colour?
                if modifiers.intersects(format_modifiers::FORMAT_COLOUR) {
                    new = format_expand1(es, copy);
                    if modifiers.intersects(
                        format_modifiers::FORMAT_COLOUR_ESC_FG
                            | format_modifiers::FORMAT_COLOUR_ESC_BG,
                    ) {
                        let name = cstr_to_str(new);
                        c = colour_fromstring(&name);
                        value = if name.eq_ignore_ascii_case("none") {
                            xstrdup(c!("\x1b[0m")).as_ptr()
                        } else if c == -1 {
                            xstrdup(c!("")).as_ptr()
                        } else {
                            let bg = modifiers.intersects(format_modifiers::FORMAT_COLOUR_ESC_BG);
                            match colour_toescape((*ft).c_ptr(), c, bg) {
                                Some(sgr) => xstrdup__(&sgr),
                                None => xstrdup(c!("")).as_ptr(),
                            }
                        };
                    } else {
                        c = colour_fromstring(&cstr_to_str(new));
                        value = if c == -1
                            || ({
                                c = colour_force_rgb(c);
                                c == -1
                            }) {
                            xstrdup(c!("")).as_ptr()
                        } else {
                            format_nul!("{:06x}", c & 0xffffff)
                        };
                    }
                    free_(new);
                    break 'done;
                }

                // Is this a loop, comparison or condition?
                if modifiers.intersects(format_modifiers::FORMAT_SESSIONS) {
                    value = format_loop_sessions_c(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_WINDOWS) {
                    value = format_loop_windows_c(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_PANES) {
                    value = format_loop_panes_c(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_CLIENTS) {
                    value = format_loop_clients_c(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_OPTIONS) {
                    value = format_loop_options_c(es, copy, loop_flags);
                } else if modifiers.intersects(format_modifiers::FORMAT_ENVIRON) {
                    value = format_loop_environ_c(es, copy, loop_flags);
                } else if modifiers.intersects(format_modifiers::FORMAT_WINDOW_NAME) {
                    value = format_window_name_c(es, copy);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_SESSION_NAME) {
                    value = format_session_name_c(es, copy);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if !search.is_null() {
                    // Search in pane.
                    new = format_expand1(es, copy);
                    if wp.is_null() {
                        format_log1!(es, __func__, "search '{}' but no pane", _s(new));
                        value = xstrdup(c!("0")).as_ptr();
                    } else {
                        format_log1!(es, __func__, "search '{}' pane %{}", _s(new), (*wp).id,);
                        value = format_search_c(search, wp, new);
                    }
                    free_(new);
                } else if modifiers.intersects(format_modifiers::FORMAT_REPEAT) {
                    // Repeat multiple times.
                    if format_choose_c(es, copy, &raw mut left, &raw mut right, 1) != 0 {
                        format_log1!(es, __func__, "repeat syntax error: {}", _s(copy));
                        break 'fail;
                    }
                    value = match strtonum::<i32>(right, 1, FORMAT_MAX_REPEAT) {
                        Err(_) => xstrdup(c!("")).as_ptr(),
                        Ok(nrep) => {
                            let left_bytes = CStr::from_ptr(left.cast()).to_bytes();
                            let n = left_bytes.len();
                            if n != 0 && nrep as usize > FORMAT_MAX_REPEAT_SIZE / n {
                                format_log1!(es, __func__, "repeat is too long: {}", _s(copy));
                                xstrdup(c!("")).as_ptr()
                            } else {
                                let repeated = left_bytes.repeat(nrep as usize);
                                xstrndup(repeated.as_ptr(), repeated.len()).as_ptr()
                            }
                        }
                    };
                    free_(right);
                    free_(left);
                } else if modifiers.intersects(format_modifiers::FORMAT_NOT) {
                    value = format_bool_op_c(es, copy, 0);
                } else if modifiers.intersects(format_modifiers::FORMAT_NOT_NOT) {
                    value = format_bool_op_c(es, copy, 1);
                } else if !bool_op_n.is_null() {
                    // n-ary boolean operator.
                    if streq_((*bool_op_n).modifier.as_ptr(), "||") {
                        value = format_bool_op_c(es, copy, 2);
                    } else if streq_((*bool_op_n).modifier.as_ptr(), "&&") {
                        value = format_bool_op_c(es, copy, 3);
                    }
                } else if !cmp.is_null() {
                    // Comparison of left and right.
                    if format_choose_c(es, copy, &raw mut left, &raw mut right, 1) != 0 {
                        format_log1!(
                            es,
                            __func__,
                            "compare {} syntax error: {}",
                            _s((&raw const (*cmp).modifier).cast::<u8>()),
                            _s(copy),
                        );
                        break 'fail;
                    }
                    format_log1!(
                        es,
                        __func__,
                        "compare {} left is: {}",
                        _s((&raw const (*cmp).modifier).cast::<u8>()),
                        _s(left),
                    );
                    format_log1!(
                        es,
                        __func__,
                        "compare {} right is: {}",
                        _s((&raw const (*cmp).modifier).cast::<u8>()),
                        _s(right),
                    );

                    if streq_((*cmp).modifier.as_ptr(), "==") {
                        if strcmp(left, right) == 0 {
                            value = xstrdup(c!("1")).as_ptr();
                        } else {
                            value = xstrdup(c!("0")).as_ptr();
                        }
                    } else if streq_((*cmp).modifier.as_ptr(), "!=") {
                        if strcmp(left, right) != 0 {
                            value = xstrdup(c!("1")).as_ptr();
                        } else {
                            value = xstrdup(c!("0")).as_ptr();
                        }
                    } else if streq_((*cmp).modifier.as_ptr(), "<") {
                        if strcmp(left, right) < 0 {
                            value = xstrdup(c!("1")).as_ptr();
                        } else {
                            value = xstrdup(c!("0")).as_ptr();
                        }
                    } else if streq_((*cmp).modifier.as_ptr(), ">") {
                        if strcmp(left, right) > 0 {
                            value = xstrdup(c!("1")).as_ptr();
                        } else {
                            value = xstrdup(c!("0")).as_ptr();
                        }
                    } else if streq_((*cmp).modifier.as_ptr(), "<=") {
                        if strcmp(left, right) <= 0 {
                            value = xstrdup(c!("1")).as_ptr();
                        } else {
                            value = xstrdup(c!("0")).as_ptr();
                        }
                    } else if streq_((*cmp).modifier.as_ptr(), ">=") {
                        if strcmp(left, right) >= 0 {
                            value = xstrdup(c!("1")).as_ptr();
                        } else {
                            value = xstrdup(c!("0")).as_ptr();
                        }
                    } else if streq_((*cmp).modifier.as_ptr(), "m") {
                        value = format_match_c(cmp, left, right);
                    }

                    free_(right);
                    free_(left);
                } else if *copy == b'?' {
                    // Conditional: For each pair of (condition, value), check the
                    // condition and return the value if true. If no condition
                    // matches, return the last unpaired arg if there is one, or the
                    // empty string if not.
                    let mut cp = copy.add(1);
                    loop {
                        let mut cp2 = format_skip1_c(es, cp, c!(","));
                        if cp2.is_null() {
                            format_log1!(
                                es,
                                __func__,
                                "no condition matched in '{}'; using last arg",
                                _s(copy.add(1)),
                            );
                            value = format_expand1(es, cp);
                            break;
                        }

                        let condition = xstrndup(cp, cp2.offset_from(cp) as usize).as_ptr();
                        format_log1!(es, __func__, "condition is: {}", _s(condition));

                        found = format_find_c(ft, condition, modifiers, time_format);
                        if found.is_null() {
                            // If the condition not found, try to expand it. If
                            // the expansion doesn't have any effect, then assume
                            // false.
                            found = format_expand1(es, condition);
                            if strcmp(found, condition) == 0 {
                                free_(found);
                                found = xstrdup(c!("")).as_ptr();
                                format_log1!(
                                    es,
                                    __func__,
                                    "condition '{}' not found; assuming false",
                                    _s(condition),
                                );
                            }
                        } else {
                            format_log1!(
                                es,
                                __func__,
                                "condition '{}' found: {}",
                                _s(condition),
                                _s(found),
                            );
                        }

                        cp = cp2.add(1);
                        cp2 = format_skip1_c(es, cp, c!(","));
                        if format_true(found) {
                            format_log1!(es, __func__, "condition '{}' is true", _s(condition));
                            if cp2.is_null() {
                                value = format_expand1(es, cp);
                            } else {
                                right = xstrndup(cp, cp2.offset_from(cp) as usize).as_ptr();
                                value = format_expand1(es, right);
                                free_(right);
                            }
                            free_(condition);
                            free_(found);
                            break;
                        } else {
                            format_log1!(es, __func__, "condition '{}' is false", _s(condition));
                        }

                        free_(condition);
                        free_(found);

                        if cp2.is_null() {
                            format_log1!(
                                es,
                                __func__,
                                "no condition matched in '{}'; using empty string",
                                _s(copy.add(1)),
                            );
                            value = xstrdup(c!("")).as_ptr();
                            break;
                        }

                        cp = cp2.add(1);
                    }
                } else if !mexp.is_null() {
                    value = format_replace_expression(mexp, es, copy);
                    if value.is_null() {
                        value = xstrdup(c!("")).as_ptr();
                    }
                } else if !strstr(copy, c!("#{")).is_null() {
                    format_log1!(es, __func__, "expanding inner format '{}'", _s(copy));
                    value = format_expand1(es, copy);
                } else {
                    value = format_find_c(ft, copy, modifiers, time_format);
                    if value.is_null() {
                        format_log1!(es, __func__, "format '{}' not found", _s(copy));
                        value = xstrdup(c!("")).as_ptr();
                    } else {
                        format_log1!(es, __func__, "format '{}' found: {}", _s(copy), _s(value),);
                    }
                }
            }
            // done:

            // Expand again if required.
            if modifiers.intersects(format_modifiers::FORMAT_EXPAND) {
                new = format_expand1(es, value);
                free_(value);
                value = new;
            } else if modifiers.intersects(format_modifiers::FORMAT_EXPANDTIME) {
                let mut next = (*es).copy_for(ft, format_expand_flags::FORMAT_EXPAND_TIME);
                new = format_expand1(&mut next, value);
                free_(value);
                value = new;
            }

            // Perform substitution if any.
            for i in 0..nsub {
                left = format_expand1(es, *(**sub.add(i as usize)).argv);
                right = format_expand1(es, *(**sub.add(i as usize)).argv.add(1));
                new = format_sub_c(*sub.add(i as usize), value, left, right);
                format_log1!(
                    es,
                    __func__,
                    "substitute '{}' to '{}': {}",
                    _s(left),
                    _s(right),
                    _s(new),
                );
                free_(value);
                value = new;
                free_(right);
                free_(left);
            }

            // Truncate the value if needed.
            if limit > 0 {
                new = xstrdup_bytes(&format_trim_left(
                    CStr::from_ptr(value.cast()).to_bytes(),
                    limit as u32,
                ))
                .as_ptr();
                value = if !marker.is_null() && strcmp(new, value) != 0 {
                    free_(value);
                    let marked = format_nul!("{}{}", _s(new), _s(marker));
                    free_(new);
                    marked
                } else {
                    free_(value);
                    new
                };
                format_log1!(
                    es,
                    __func__,
                    "applied length limit {}: {}",
                    limit,
                    _s(value),
                );
            } else if limit < 0 {
                new = xstrdup_bytes(&format_trim_right(
                    CStr::from_ptr(value.cast()).to_bytes(),
                    (-limit) as u32,
                ))
                .as_ptr();
                value = if !marker.is_null() && strcmp(new, value) != 0 {
                    free_(value);
                    let marked = format_nul!("{}{}", _s(marker), _s(new));
                    free_(new);
                    marked
                } else {
                    free_(value);
                    new
                };
                format_log1!(
                    es,
                    __func__,
                    "applied length limit {}: {}",
                    limit,
                    _s(value),
                );
            }

            // Pad the value if needed.
            if width > 0 {
                new = xstrdup_bytes(&utf8_padcstr(
                    CStr::from_ptr(value.cast()).to_bytes(),
                    width as u32,
                ))
                .as_ptr();
                free_(value);
                value = new;
                format_log1!(
                    es,
                    __func__,
                    "applied padding width {}: {}",
                    width,
                    _s(value),
                );
            } else if width < 0 {
                new = xstrdup_bytes(&utf8_rpadcstr(
                    CStr::from_ptr(value.cast()).to_bytes(),
                    (-width) as u32,
                ))
                .as_ptr();
                free_(value);
                value = new;
                format_log1!(
                    es,
                    __func__,
                    "applied padding width {}: {}",
                    width,
                    _s(value),
                );
            }

            // Replace with the length or width if needed.
            if modifiers.intersects(format_modifiers::FORMAT_LENGTH) {
                new = format_nul!("{}", strlen(value));
                free_(value);
                value = new;
                format_log1!(es, __func__, "replacing with length: {}", _s(new));
            }
            if modifiers.intersects(format_modifiers::FORMAT_WIDTH) {
                new = format_nul!("{}", format_width(cstr_to_str(value).as_bytes()));
                free_(value);
                value = new;
                format_log1!(es, __func__, "replacing with width: {}", _s(new));
            }

            // Expand the buffer and copy in the value.
            valuelen = strlen(value);
            while *len - *off < valuelen + 1 {
                *buf = xreallocarray((*buf).cast(), 2, *len).as_ptr().cast();
                *len *= 2;
            }
            memcpy((*buf).add(*off).cast(), value.cast(), valuelen);
            *off += valuelen;

            format_log1!(
                es,
                __func__,
                "replaced '{}' with '{}'",
                _s(copy0),
                _s(value),
            );
            free_(value);

            free_(sub);
            format_free_modifiers(list, count);
            free_(copy0);
            free_(time_format);
            return 0;
        }

        // fail:
        format_log1!(es, __func__, "failed {}", _s(copy0));

        free_(sub);
        format_free_modifiers(list, count);
        free_(copy0);
        free_(time_format);
        -1
    }
}

/// Expand keys in a template.
pub unsafe fn format_expand1(es: *mut format_expand_state, mut fmt: *const u8) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let mut out: *mut u8;

        let mut s: *const u8;
        let mut style_end: *const u8 = null();

        const SIZEOF_EXPANDED: usize = 8192;
        let mut expanded = MaybeUninit::<[u8; SIZEOF_EXPANDED]>::uninit();
        let expanded = expanded.as_mut_ptr() as *mut u8;

        if fmt.is_null() || *fmt == b'\0' || !format_check_time(&*es, None) {
            return xstrdup(c!("")).as_ptr();
        }
        if (*es).loop_ == FORMAT_LOOP_LIMIT as u32 {
            format_log1!(
                es,
                c!("format_expand1"),
                "reached loop limit ({})",
                FORMAT_LOOP_LIMIT,
            );
            return xstrdup(c!("")).as_ptr();
        }
        (*es).loop_ += 1;

        format_log1!(es, c!("format_expand1"), "expanding format: {}", _s(fmt),);

        if ((*es)
            .flags
            .intersects(format_expand_flags::FORMAT_EXPAND_TIME))
            && !strchr(fmt, b'%' as i32).is_null()
        {
            if (*es).time == 0 {
                (*es).time = libc::time(null_mut());
                localtime_r(&raw mut (*es).time, &raw mut (*es).tm);
            }
            if strftime(expanded, SIZEOF_EXPANDED, fmt, &raw mut (*es).tm) == 0 {
                format_log1!(es, c!("format_expand1"), "format is too long",);
                return xstrdup(c!("")).as_ptr();
            }
            if format_logging(ft) && strcmp(expanded, fmt) != 0 {
                format_log1!(
                    es,
                    c!("format_expand1"),
                    "after time expanded: {}",
                    _s(expanded),
                );
            }
            fmt = expanded;
        }

        let mut len = 64;
        let mut buf: *mut u8 = xmalloc(len).as_ptr().cast();
        let mut off = 0;
        let mut n;

        while *fmt != b'\0' {
            if *fmt != b'#' {
                while len - off < 2 {
                    buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                    len *= 2;
                }
                *buf.add(off) = *fmt;
                off += 1;
                fmt = fmt.add(1);
                continue;
            }
            fmt = fmt.add(1);
            if *fmt == b'\0' {
                break;
            }

            let ch: u8 = *fmt;
            fmt = fmt.add(1);
            let mut brackets;

            let mut ptr: *const u8;
            match ch {
                b'(' => {
                    brackets = 1;
                    ptr = fmt;
                    while *ptr != b'\0' {
                        if *ptr == b'(' {
                            brackets += 1;
                        }
                        if *ptr == b')'
                            && ({
                                brackets -= 1;
                                brackets == 0
                            })
                        {
                            break;
                        }
                        ptr = ptr.add(1);
                    }
                    if *ptr != b')' || brackets != 0 {
                        break;
                    }
                    n = ptr.offset_from(fmt) as usize;

                    let name = xstrndup(fmt, n).as_ptr();
                    format_log1!(es, c!("format_expand1"), "found #(): {}", _s(name),);

                    if (ft.flags.intersects(format_flags::FORMAT_NOJOBS))
                        || ((*es)
                            .flags
                            .intersects(format_expand_flags::FORMAT_EXPAND_NOJOBS))
                    {
                        out = xstrdup(c!("")).as_ptr();
                        format_log1!(es, c!("format_expand1"), "#() is disabled");
                    } else {
                        out = format_job_get(es, name);
                        format_log1!(es, c!("format_expand1"), "#() result: {}", _s(out),);
                    }
                    free_(name);

                    let outlen = strlen(out);
                    while len - off < outlen + 1 {
                        buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                        len *= 2;
                    }
                    memcpy(buf.add(off).cast(), out.cast(), outlen);
                    off += outlen;

                    free_(out);

                    fmt = fmt.add(n + 1);
                    continue;
                }
                b'{' => {
                    ptr = format_skip1_c(es, fmt.sub(2), c!("}"));
                    if ptr.is_null() {
                        break;
                    }
                    n = ptr.offset_from(fmt) as usize;

                    format_log1!(es, c!("format_expand1"), "found #{}: {1:0$}", n, _s(fmt),);
                    if format_replace(es, fmt, n, &raw mut buf, &raw mut len, &raw mut off) != 0 {
                        break;
                    }
                    fmt = fmt.add(n + 1);
                    continue;
                }
                b'[' | b'#' => {
                    // If ##[ (with two or more #s), then it is a style and
                    // can be left for format_draw to handle.
                    ptr = fmt.sub((ch == b'[') as usize);
                    n = 2 - (ch == b'[') as usize;
                    while *ptr == b'#' {
                        ptr = ptr.add(1);
                        n += 1;
                    }
                    if *ptr == b'[' {
                        style_end = format_skip1_c(es, fmt.sub(2), c!("]"));
                        format_log1!(es, c!("format_expand1"), "found #*{}[", n);
                        while len - off < n + 2 {
                            buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                            len *= 2;
                        }
                        memcpy(buf.add(off).cast(), fmt.sub(2).cast(), n + 1);
                        off += n + 1;
                        fmt = ptr.add(1);
                        continue;
                    }
                    if ch == b'#' {
                        while len - off < (n / 2) + 1 {
                            buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                            len *= 2;
                        }
                        memset(buf.add(off).cast(), b'#' as i32, n / 2);
                        off += n / 2;
                        if n % 2 != 0 {
                            fmt = ptr.sub(1);
                        } else {
                            fmt = ptr;
                        }
                        continue;
                    }
                    // FALLTHROUGH
                    format_log1!(es, c!("format_expand1"), "found #{}", ch as char);
                    while len - off < 2 {
                        buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                        len *= 2;
                    }
                    *buf.add(off) = ch;
                    off += 1;
                    continue;
                }
                // FALLTHROUGH
                b'}' | b',' => {
                    format_log1!(es, c!("format_expand1"), "found #{}", ch as char,);
                    while len - off < 2 {
                        buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                        len *= 2;
                    }
                    *buf.add(off) = ch;
                    off += 1;
                    continue;
                }
                _ => {
                    s = null_mut();
                    if fmt > style_end {
                        if ch.is_ascii_uppercase() {
                            s = FORMAT_UPPER[(ch - b'A') as usize].as_ptr();
                        } else if ch.is_ascii_lowercase() {
                            s = FORMAT_LOWER[(ch - b'a') as usize].as_ptr();
                        }
                    } // skip inside #[]
                    if s.is_null() {
                        while len - off < 3 {
                            buf = xreallocarray(buf.cast(), 2, len).as_ptr().cast();
                            len *= 2;
                        }
                        *buf.add(off) = b'#';
                        off += 1;
                        *buf.add(off) = ch;
                        off += 1;

                        continue;
                    }
                    n = strlen(s);
                    format_log1!(es, c!("format_expand1"), "found #{}: {}", ch as char, _s(s),);
                    if format_replace(es, s, n, &raw mut buf, &raw mut len, &raw mut off) != 0 {
                        break;
                    }
                    continue;
                }
            }

            #[expect(unreachable_code)]
            {
                break;
            }
        }
        *buf.add(off) = b'\0';

        format_log1!(es, c!("format_expand1"), "result is: {}", _s(buf),);
        (*es).loop_ -= 1;

        buf
    }
}

/// Expand keys in a template, passing through strftime first.
pub unsafe fn format_expand_time(ft: *mut format_tree, fmt: *const u8) -> *mut u8 {
    unsafe {
        let mut es = format_expand_state::new(&*ft, format_expand_flags::FORMAT_EXPAND_TIME);
        format_expand1(&mut es, fmt)
    }
}

/// Expand keys in a template.
pub unsafe fn format_expand(ft: *mut format_tree, fmt: *const u8) -> *mut u8 {
    unsafe {
        let mut es = format_expand_state::new(&*ft, format_expand_flags::empty());
        format_expand1(&mut es, fmt)
    }
}

/// Expand a single string.
pub unsafe fn format_single(
    item: *mut cmdq_item,
    fmt: &str,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut u8 {
    unsafe {
        let fmt = CString::new(fmt).unwrap(); // TODO shim to not have to rewrite
        // format_expand now, remove later
        format_single_cstr(item, fmt.as_ptr().cast(), c, s, wl, wp)
    }
}

/// Expand a single C string. The bytes that are not valid UTF-8 stay as they are.
pub unsafe fn format_single_cstr(
    item: *mut cmdq_item,
    fmt: *const u8,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut u8 {
    unsafe {
        let ft = format_create_defaults(item, c, s, wl, wp);
        let expanded: *mut u8 = format_expand(ft, fmt);
        format_free(ft);
        expanded
    }
}

/// Expand a single string using state.
pub unsafe fn format_single_from_state(
    item: *mut cmdq_item,
    fmt: &str,
    c: *mut client,
    fs: *mut cmd_find_state,
) -> *mut u8 {
    unsafe { format_single(item, fmt, c, (*fs).s_ptr(), (*fs).wl_ptr(), (*fs).wp_ptr()) }
}

/// Expand a single string using target.
pub unsafe fn format_single_from_target(item: *mut cmdq_item, fmt: *const u8) -> *mut u8 {
    unsafe {
        let tc = cmdq_get_target_client(item);
        let fs = cmdq_get_target(item);

        format_single_cstr(item, fmt, tc, (*fs).s_ptr(), (*fs).wl_ptr(), (*fs).wp_ptr())
    }
}

/// Create and add defaults.
pub unsafe fn format_create_defaults(
    item: *mut cmdq_item,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut format_tree {
    unsafe {
        let ft = if !item.is_null() {
            format_create(
                cmdq_get_client(item),
                item,
                FORMAT_NONE,
                format_flags::empty(),
            )
        } else {
            format_create(null_mut(), item, FORMAT_NONE, format_flags::empty())
        };
        format_defaults(ft, c, NonNull::new(s), NonNull::new(wl), NonNull::new(wp));
        ft
    }
}

/// Create and add defaults using state.
pub unsafe fn format_create_from_state(
    item: *mut cmdq_item,
    c: *mut client,
    fs: *mut cmd_find_state,
) -> *mut format_tree {
    unsafe { format_create_defaults(item, c, (*fs).s_ptr(), (*fs).wl_ptr(), (*fs).wp_ptr()) }
}

/// Create and add defaults using target.
pub unsafe fn format_create_from_target(item: *mut cmdq_item) -> *mut format_tree {
    unsafe {
        let tc = cmdq_get_target_client(item);

        format_create_from_state(item, tc, cmdq_get_target(item))
    }
}

/// A format tree with an owner: it is freed when the owner drops it (`format_free`). The tree
/// holds raw pointers to the objects that it was made for, as the C tree does (a known gap: the
/// code of the format tree will hold IDs, with no change of this type). A function that builds
/// one gets IDs, so its caller needs no unsafe code for the objects.
pub struct FormatTree {
    ft: NonNull<format_tree>,
}

impl FormatTree {
    /// A tree for a client and a command queue item (`format_create`). The tree holds a
    /// reference of the client.
    pub fn new(
        client: Option<ClientId>,
        item: Option<CmdqItemId>,
        tag: i32,
        flags: format_flags,
    ) -> Self {
        // An item that is gone is no item.
        let item = item.filter(|&item| !cmdq_item_ptr(item).is_null());
        let ft = format_create_ids(client, item, tag, flags);
        Self {
            // SAFETY: `format_create_ids` gives a new tree.
            ft: unsafe { NonNull::new_unchecked(ft) },
        }
    }

    /// The tree, to change.
    fn tree_mut(&mut self) -> &mut format_tree {
        // SAFETY: the owner holds the only pointer of the tree, and `&mut self` means that no
        // other reference of the tree is live.
        unsafe { self.ft.as_mut() }
    }

    /// A tree for the client and the target of an item, with the defaults of the target
    /// (`format_create_from_target`).
    pub fn from_target(item: CmdqItemId) -> Self {
        let item = cmdq_item_ptr(item);
        if item.is_null() {
            // The item is gone: there is no target.
            return Self::new(None, None, FORMAT_NONE, format_flags::empty());
        }
        // SAFETY: the pointer is the one of an item in the table.
        let ft = unsafe { format_create_from_target(item) };
        Self {
            // SAFETY: `format_create_from_target` gives a new tree.
            ft: unsafe { NonNull::new_unchecked(ft) },
        }
    }

    /// A tree for the client of an item and the item, with the defaults of a target state
    /// (`format_create_from_state`). `client` is the client of the defaults, which need not be
    /// the client of the item.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the callers of the old function move to it")
    )]
    pub fn from_state(
        item: Option<CmdqItemId>,
        client: Option<ClientId>,
        fs: &cmd_find_state,
    ) -> Self {
        let mut ft = Self::new(
            item.and_then(cmdq_get_client_id),
            item,
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(client, fs.s, fs.wl, fs.wp);
        ft
    }

    /// Expand a template with the defaults of a client, a session, a winlink and a pane
    /// (`format_single_cstr`). The template ends at its first NUL byte.
    pub fn single(
        item: Option<CmdqItemId>,
        template: &[u8],
        client: Option<ClientId>,
        session: Option<SessionId>,
        winlink: Option<WinlinkId>,
        pane: Option<PaneId>,
    ) -> Vec<u8> {
        let mut ft = Self::new(
            item.and_then(cmdq_get_client_id),
            item,
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(client, session, winlink, pane);
        ft.expand(template)
    }

    /// The tree for old code that reads the pointer (adapter for the callers of the format
    /// functions). The owner keeps the tree: the caller does not free it.
    pub fn as_ptr(&self) -> *mut format_tree {
        self.ft.as_ptr()
    }

    /// Add a key whose value a function gives when the key is first read (`format_add_cb`). The
    /// function runs once for the tree.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the callers of the old function move to it")
    )]
    pub fn add_cb(&mut self, key: &str, cb: format_cb) {
        let key = CString::new(until_nul(key.as_bytes())).unwrap_or_default();
        // SAFETY: the tree is valid until the owner drops it, and the key is a C string.
        unsafe { format_add_cb(self.ft.as_ptr(), key.as_ptr().cast(), cb) }
    }

    /// Add a key with a value (`format_add`).
    pub fn add(&mut self, key: &str, value: impl std::fmt::Display) {
        // SAFETY: the tree is valid until the owner drops it.
        unsafe { format_add_(self.ft.as_ptr(), key, format_args!("{value}")) }
    }

    /// Add a key of bytes with a value of bytes: the key can have bytes that are not UTF-8 (the
    /// name of a user option). The key and the value end at their first NUL byte.
    fn put(&mut self, key: &[u8], value: &[u8]) {
        let value = until_nul(value).to_vec();
        self.tree_mut()
            .tree
            .insert(until_nul(key).to_vec(), format_entry::from_vec(value));
    }

    /// Add a key with a value of bytes (`format_add_cstr`): the bytes that are not UTF-8 stay as
    /// they are. The value ends at its first NUL byte.
    pub fn add_bytes(&mut self, key: &str, value: &[u8]) {
        let value = CString::new(until_nul(value)).unwrap_or_default();
        // SAFETY: the tree is valid until the owner drops it, and the value is a C string.
        unsafe { format_add_cstr(self.ft.as_ptr(), key, value.as_ptr().cast()) }
    }

    /// Add a key with a time (`format_add_tv`).
    pub fn add_tv(&mut self, key: &str, tv: &timeval) {
        let key = CString::new(until_nul(key.as_bytes())).unwrap_or_default();
        // SAFETY: the tree is valid until the owner drops it, and the key is a C string.
        unsafe { format_add_tv(self.ft.as_ptr(), key.as_ptr().cast(), tv) }
    }

    /// Call `cb` with each key and its value (`format_each`).
    pub fn each(&mut self, cb: impl FnMut(&[u8], &[u8])) {
        // SAFETY: the tree is valid until the owner drops it.
        unsafe { format_each(self.ft.as_ptr(), cb) }
    }

    /// Add the keys of another tree (`format_merge`).
    pub fn merge(&mut self, from: &FormatTree) {
        self.tree_mut().merge(from.tree());
    }

    /// The tree, to read.
    pub fn tree(&self) -> &format_tree {
        // SAFETY: the owner holds the only pointer of the tree, and it is valid until the drop.
        unsafe { self.ft.as_ref() }
    }

    /// Add the defaults of a client, a session, a winlink and a pane, for those that are given
    /// (`format_defaults`).
    pub fn defaults(
        &mut self,
        client: Option<ClientId>,
        session: Option<SessionId>,
        winlink: Option<WinlinkId>,
        pane: Option<PaneId>,
    ) {
        self.tree_mut().defaults(client, session, winlink, pane);
    }

    /// Add the defaults of a window (`format_defaults_window`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the callers of the old function move to it")
    )]
    pub fn defaults_window(&mut self, window: WindowId) {
        self.tree_mut().defaults_window(window);
    }

    /// Add the defaults of a pane (`format_defaults_pane`), with the keys of its first mode.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the callers of the old function move to it")
    )]
    pub fn defaults_pane(&mut self, pane: PaneId) {
        self.tree_mut().defaults_pane(pane);
    }

    /// Add the defaults of the paste buffer of a name (`format_defaults_paste_buffer`): the tree
    /// has no buffer if there is none of that name. The tree finds the buffer by its order, so
    /// the tree has no buffer if the buffer is freed before the tree is.
    pub fn defaults_paste_buffer(&mut self, name: &str) {
        self.tree_mut().pb = with_paste(|store| store.get(name).map(|pb| pb.order));
    }

    /// Expand the keys of a template. The template ends at its first NUL byte, as a C string.
    pub fn expand(&self, template: &[u8]) -> Vec<u8> {
        let template = CString::new(until_nul(template)).unwrap_or_default();
        // SAFETY: the tree is valid until the owner drops it, and the template is a C string.
        unsafe {
            let expanded = format_expand(self.ft.as_ptr(), template.as_ptr().cast());
            let bytes = CStr::from_ptr(expanded.cast()).to_bytes().to_vec();
            free_(expanded);
            bytes
        }
    }

    /// Expand the keys of a template, and then the time formats of the result
    /// (`format_expand_time`). The template ends at its first NUL byte, as a C string.
    pub fn expand_time(&self, template: &[u8]) -> Vec<u8> {
        let template = CString::new(until_nul(template)).unwrap_or_default();
        // SAFETY: the tree is valid until the owner drops it, and the template is a C string.
        unsafe {
            let expanded = format_expand_time(self.ft.as_ptr(), template.as_ptr().cast());
            let bytes = CStr::from_ptr(expanded.cast()).to_bytes().to_vec();
            free_(expanded);
            bytes
        }
    }
}

impl Drop for FormatTree {
    fn drop(&mut self) {
        // SAFETY: the owner holds the only pointer that frees the tree.
        unsafe { format_free(self.ft.as_ptr()) }
    }
}

/// Expand a template with the defaults of the target of an item (`format_single_from_target`).
/// The template ends at its first NUL byte.
pub fn format_single_from_target_bytes(item: CmdqItemId, template: &[u8]) -> Vec<u8> {
    let item = cmdq_item_ptr(item);
    if item.is_null() {
        // The item is gone: there is no target.
        return Vec::new();
    }
    let template = CString::new(until_nul(template)).unwrap_or_default();
    // SAFETY: the pointer is the one of an item in the table, and the template is a C string.
    unsafe {
        let expanded = format_single_from_target(item, template.as_ptr().cast());
        let bytes = CStr::from_ptr(expanded.cast()).to_bytes().to_vec();
        free_(expanded);
        bytes
    }
}

/// Write the lines of the log for the objects that `format_defaults` gets. The caller asks first
/// if the log is open: the lookups are for the lines only.
fn format_defaults_log(
    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    wp: Option<PaneId>,
) {
    let name = c.and_then(|c| {
        let c = client_ptr_any(c);
        // SAFETY: the pointer is the one of a client entry, which lives until the client is
        // freed. The name is a C string or null, and nothing writes it while this runs.
        unsafe { (!c.is_null() && !(*c).name.is_null()).then(|| _s((*c).name).to_string()) }
    });
    match name {
        Some(name) => log_debug!("format_defaults: c={}", name),
        None => log_debug!("format_defaults: c=none"),
    }
    match s {
        Some(s) => log_debug!("format_defaults: s=${}", s.0),
        None => log_debug!("format_defaults: s=none"),
    }
    match wl.and_then(winlink_idx) {
        Some(idx) => log_debug!("format_defaults: wl={}", idx),
        None => log_debug!("format_defaults: wl=none"),
    }
    match wp {
        Some(wp) => log_debug!("format_defaults: wp=%%{}", wp.0),
        None => log_debug!("format_defaults: wp=none"),
    }
}

impl format_tree {
    /// Set defaults for any of the arguments that are not None (`format_defaults`): the objects
    /// that a key of the tree reads, and the objects that follow from them (the session of a
    /// client, its current winlink, the active pane of the window) for those that are not given.
    pub fn defaults(
        &mut self,
        c: Option<ClientId>,
        s: Option<SessionId>,
        wl: Option<WinlinkId>,
        wp: Option<PaneId>,
    ) {
        let client_session = |c: ClientId| client_flags_and_session(c).and_then(|(_, s)| s);
        if log_is_open() {
            format_defaults_log(c, s, wl, wp);
        }
        if let (Some(c), Some(s)) = (c, s)
            && client_session(c) != Some(s)
        {
            log_debug!("format_defaults: session does not match");
        }

        self.type_ = if wp.is_some() {
            format_type::FORMAT_TYPE_PANE
        } else if wl.is_some() {
            format_type::FORMAT_TYPE_WINDOW
        } else if s.is_some() {
            format_type::FORMAT_TYPE_SESSION
        } else {
            format_type::FORMAT_TYPE_UNKNOWN
        };

        let s = s.or_else(|| c.and_then(client_session));
        let wl = wl.or_else(|| s.and_then(session_curw));
        let wp = wp.or_else(|| wl.and_then(winlink_window).and_then(window_active_id));

        if let Some(c) = c {
            self.defaults_client(c);
        }
        if let Some(s) = s {
            self.s = Some(s);
        }
        if let Some(wl) = wl {
            self.defaults_winlink(wl);
        }
        if let Some(wp) = wp {
            self.defaults_pane(wp);
        }

        if let Some(order) = with_paste(|store| store.top().map(|pb| pb.order)) {
            self.pb = Some(order);
        }
    }

    /// Set default format keys for a client: its session, if the tree has none.
    fn defaults_client(&mut self, c: ClientId) {
        if self.s.is_none() {
            self.s = client_flags_and_session(c).and_then(|(_, s)| s);
        }
        self.c = Some(c);
    }

    /// Set default format keys for a window.
    pub fn defaults_window(&mut self, w: WindowId) {
        self.w = Some(w);
    }

    /// Set default format keys for a winlink: its window, if the tree has none.
    fn defaults_winlink(&mut self, wl: WinlinkId) {
        if self.w.is_none() {
            self.w = winlink_window(wl);
        }
        self.wl = Some(wl);
    }

    /// Set default format keys for a window pane: its window, if the tree has none, and the keys
    /// of its first mode.
    pub fn defaults_pane(&mut self, wp: PaneId) {
        if self.w.is_none() {
            self.w = pane_window_id(wp);
        }
        self.wp = Some(wp);

        let pane = pane_ptr_any(wp);
        if !pane.is_null() {
            // SAFETY: the pointer is the one of a pane in the table, and the tree is valid. The
            // mode adds keys through the pointer of the tree, and this function does not use the
            // tree until the call returns.
            unsafe { window_pane_mode_formats(pane, self) };
        }
    }
}

/// Set defaults for any of arguments that are not NULL (adapter for the callers that hold
/// pointers).
///
/// # Safety
/// `ft` is a valid tree. `c`, `s`, `wl` and `wp` are null or point to live or closed objects.
pub unsafe fn format_defaults(
    ft: *mut format_tree,
    c: *mut client,
    s: Option<NonNull<session>>,
    wl: Option<NonNull<winlink>>,
    wp: Option<NonNull<window_pane>>,
) {
    // SAFETY: as the caller says.
    unsafe {
        (*ft).defaults(
            (!c.is_null()).then(|| client_id_of(c)),
            s.map(|s| session_id_of(s.as_ptr())),
            wl.map(|wl| winlink_id_of(wl.as_ptr())),
            wp.map(|wp| pane_id_of(wp.as_ptr())),
        );
    }
}

/// Set default format keys for a window (adapter for the callers that hold pointers).
///
/// # Safety
/// `ft` is a valid tree, and `w` points to a live or closed window.
pub unsafe fn format_defaults_window(ft: *mut format_tree, w: *mut window) {
    // SAFETY: as the caller says.
    unsafe { (*ft).defaults_window(window_id_of(w)) }
}

/// Set default format keys for a window pane (adapter for the callers that hold pointers).
///
/// # Safety
/// `ft` is a valid tree, and `wp` points to a live or closed pane.
pub unsafe fn format_defaults_pane(ft: *mut format_tree, wp: *mut window_pane) {
    // SAFETY: as the caller says.
    unsafe { (*ft).defaults_pane(pane_id_of(wp)) }
}

/// Set default format keys for paste buffer (adapter for the callers that hold pointers).
///
/// # Safety
/// `ft` is a valid tree, and `pb` points to a buffer of the store.
pub unsafe fn format_defaults_paste_buffer(ft: *mut format_tree, pb: *mut paste_buffer) {
    // SAFETY: as the caller says.
    unsafe { (*ft).pb = NonNull::new(pb).map(|pb| paste_buffer_order(pb)) }
}

/// True if a cell separates words: one of the word separators, a tab or a space.
fn format_is_word_separator(ws: &[u8], gc: &grid_cell) -> bool {
    if utf8_cstrhas(ws, &gc.data) {
        return true;
    }
    if gc.flags.intersects(grid_flag::TAB) {
        return true;
    }
    gc.data.size == 1 && gc.data.data[0] == b' '
}

/// Return word at given coordinates (adapter for the old code that has a pointer).
///
/// # Safety
/// `gd` points to a grid that is valid.
pub unsafe fn format_grid_word(gd: *mut grid, x: u32, y: u32) -> Vec<u8> {
    // SAFETY: as the caller says.
    format_grid_word_of(unsafe { &*gd }, x, y)
}

/// Return word at given coordinates.
pub fn format_grid_word_of(gd: &grid, mut x: u32, mut y: u32) -> Vec<u8> {
    let mut ud: Vec<utf8_data> = Vec::new();
    let mut found = false;

    let ws = options_global_s_string("word-separators");

    loop {
        let gc = grid_get_cell(gd, x, y);
        if !gc.flags.intersects(grid_flag::PADDING) && format_is_word_separator(&ws, &gc) {
            found = true;
            break;
        }

        if x == 0 {
            if y == 0 {
                break;
            }
            let gl = grid_peek_line(gd, y - 1);
            if !gl.is_some_and(|gl| gl.flags.intersects(grid_line_flag::WRAPPED)) {
                break;
            }
            y -= 1;
            x = grid_line_length(gd, y);
            if x == 0 {
                break;
            }
        }
        x -= 1;
    }
    loop {
        if found {
            let end = grid_line_length(gd, y);
            if end == 0 || x == end - 1 {
                if y == gd.hsize + gd.sy - 1 {
                    break;
                }
                let gl = grid_peek_line(gd, y);
                if !gl.is_some_and(|gl| gl.flags.intersects(grid_line_flag::WRAPPED)) {
                    break;
                }
                y += 1;
                x = 0;
            } else {
                x += 1;
            }
        }
        found = true;

        let gc = grid_get_cell(gd, x, y);
        if gc.flags.intersects(grid_flag::PADDING) {
            continue;
        }
        if format_is_word_separator(&ws, &gc) {
            break;
        }

        ud.push(gc.data);
    }

    utf8_to_bytes(&ud)
}

/// Return line at given coordinates (adapter for the old code that has a pointer).
///
/// # Safety
/// `gd` points to a grid that is valid.
pub unsafe fn format_grid_line(gd: *mut grid, y: u32) -> Vec<u8> {
    // SAFETY: as the caller says.
    format_grid_line_of(unsafe { &*gd }, y)
}

/// Return line at given coordinates.
pub fn format_grid_line_of(gd: &grid, y: u32) -> Vec<u8> {
    let mut ud: Vec<utf8_data> = Vec::new();
    for x in 0..grid_line_length(gd, y) {
        let gc = grid_get_cell(gd, x, y);
        if gc.flags.intersects(grid_flag::PADDING) {
            continue;
        }

        if gc.flags.intersects(grid_flag::TAB) {
            // SAFETY: a zeroed `utf8_data` is a valid value (no bytes, size 0).
            let mut tab: utf8_data = unsafe { zeroed() };
            utf8_set(&mut tab, b'\t');
            ud.push(tab);
        } else {
            ud.push(gc.data);
        }
    }
    utf8_to_bytes(&ud)
}

/// Return hyperlink at given coordinates (adapter for the old code that has pointers).
///
/// # Safety
/// `gd` points to a grid that is valid, and `s` to a screen that is valid.
pub unsafe fn format_grid_hyperlink(
    gd: *mut grid,
    x: u32,
    y: u32,
    s: *mut screen,
) -> Option<String> {
    // SAFETY: as the caller says.
    format_grid_hyperlink_of(unsafe { &*gd }, x, y, unsafe { &*s })
}

/// Return hyperlink at given coordinates.
pub fn format_grid_hyperlink_of(gd: &grid, mut x: u32, y: u32, s: &screen) -> Option<String> {
    // Skip back over the padding cells of a wide character.
    let gc = loop {
        let gc = grid_get_cell(gd, x, y);
        if !gc.flags.intersects(grid_flag::PADDING) {
            break gc;
        }
        if x == 0 {
            return None;
        }
        x -= 1;
    };
    let hl = s.hyperlinks?;
    if gc.link == 0 {
        return None;
    }
    let link = hyperlinks_get(hl, gc.link)?;
    Some(String::from_utf8_lossy(link.uri.to_bytes()).into_owned())
}

#[cfg(test)]
mod relative_time_tests {
    use super::format_relative_text;

    #[test]
    fn units_without_sign() {
        let now = 1_000_000_000;
        for (offset, want) in [
            (0, "0s"),
            (-1, "1s"),
            (-59, "59s"),
            (-60, "1m"),
            (-125, "2m5s"),
            (-3600, "1h"),
            (-3700, "1h1m"),
            (-86400, "1d"),
            (-(86400 + 3600), "1d1h"),
            (-(2 * 86400 + 3 * 3600 + 59), "2d3h"),
            (-(3 * 86400 + 30), "3d"),
        ] {
            assert_eq!(
                format_relative_text(now, now + offset).as_deref(),
                Some(want),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn a_time_in_the_future_has_no_text() {
        let now = 1_000_000_000;
        for offset in [1, 59, 3600, 86400 + 3600] {
            assert_eq!(
                format_relative_text(now, now + offset),
                None,
                "offset {offset}"
            );
        }
    }

    #[test]
    fn extreme_times_do_not_overflow() {
        assert!(format_relative_text(i64::MAX, i64::MIN).is_some());
        assert_eq!(format_relative_text(i64::MIN, i64::MAX), None);
    }
}

#[cfg(test)]
mod quote_shell_single_tests {
    use super::{quote_command_list, quote_shell_single};

    #[test]
    fn a_single_quote_closes_and_opens_the_quotes() {
        for (value, want) in [
            ("", "''"),
            ("abc", "'abc'"),
            ("a b", "'a b'"),
            ("a'b", "'a'\\''b'"),
            ("'", "''\\'''"),
            ("''", "''\\'''\\'''"),
            (
                "#{pane_id} $(id) `id` \"x\" \\n {}",
                "'#{pane_id} $(id) `id` \"x\" \\n {}'",
            ),
            ("a\nb", "'a\nb'"),
        ] {
            assert_eq!(
                quote_shell_single(value.as_bytes()),
                want.as_bytes(),
                "value {value:?}"
            );
        }
    }

    #[test]
    fn bytes_that_are_not_utf8_are_kept() {
        assert_eq!(quote_shell_single(b"a\xffb'"), b"'a\xffb'\\'''");
    }

    #[test]
    fn a_command_has_each_argument_quoted() {
        let argv: [&[u8]; 4] = [b"sh", b"-c", b"echo 'a b'", b""];
        assert_eq!(
            quote_command_list(argv),
            b"'sh' '-c' 'echo '\\''a b'\\''' ''"
        );
        assert_eq!(quote_command_list([]), b"");
    }
}

#[cfg(test)]
mod client_not_identified_tests {
    use super::*;

    /// The name, terminal name and tty of a client that has not sent its identify messages yet
    /// are not set: the formats for them have no value, not the text "(null)".
    #[test]
    fn a_client_that_is_not_identified_has_no_name_terminal_or_tty() {
        // SAFETY: an all-zero client is a valid blank client; the callbacks only read it.
        unsafe {
            let mut c: Box<client> = Box::new(zeroed());
            // The tree holds the client by its ID: the client is in the table.
            let id = client_id_of(&raw const *c);
            with_state(|st| st.clients.insert_raw(id, NonNull::from(&mut *c)));
            let ft = format_create(null_mut(), null_mut(), 0, format_flags::empty());
            (*ft).c = Some(id);
            assert!(matches!(
                format_cb_client_name(&*ft),
                format_table_type::None
            ));
            assert!(matches!(
                format_cb_client_termname(&*ft),
                format_table_type::None
            ));
            assert!(matches!(
                format_cb_client_tty(&*ft),
                format_table_type::None
            ));

            c.name = c!("main").cast();
            c.term_name = xstrdup(c!("xterm")).as_ptr();
            c.ttyname = xstrdup(c!("/dev/pts/9")).as_ptr();
            assert!(
                matches!(format_cb_client_name(&*ft), format_table_type::String(s) if s == "main")
            );
            assert!(
                matches!(format_cb_client_termname(&*ft), format_table_type::String(s) if s == "xterm")
            );
            assert!(
                matches!(format_cb_client_tty(&*ft), format_table_type::String(s) if s == "/dev/pts/9")
            );
            free_(c.term_name);
            free_(c.ttyname);
            format_free(ft);
            with_state(|st| st.clients.remove_raw(id));
        }
    }
}

#[cfg(test)]
mod skip_tests {
    use super::*;

    fn skip(s: &[u8], end: &[u8]) -> Option<usize> {
        // The C string adapter gives the same position.
        let (cs, cend) = (
            std::ffi::CString::new(s).unwrap(),
            std::ffi::CString::new(end).unwrap(),
        );
        // SAFETY: both are NUL terminated strings.
        let found = unsafe { format_skip(cs.as_ptr().cast(), cend.as_ptr().cast()) };
        let found = (!found.is_null()).then(|| found as usize - cs.as_ptr() as usize);
        assert_eq!(found, format_skip_bytes(s, end));
        format_skip_bytes(s, end)
    }

    // The end is the first byte of the set that is not inside #{...} and not escaped with #.
    #[test]
    fn skip_to_the_end_byte() {
        assert_eq!(skip(b"abc]def", b"]"), Some(3));
        assert_eq!(skip(b"abc", b"]"), None);
        assert_eq!(skip(b"", b"]"), None);
        assert_eq!(skip(b"a]b", b""), None);
        assert_eq!(skip(b"a:b;c", b":;"), Some(1));
        assert_eq!(skip(b"a;b", b":;"), Some(1));
        // A # before a byte that is not one of ,#{}: does not escape it.
        assert_eq!(skip(b"a#]b]", b"]"), Some(2));
        assert_eq!(skip(b"a#", b"]"), None);
        // A # before one of ,#{}: escapes it (also a } that no #{ opened).
        assert_eq!(skip(b"a#,b,", b","), Some(4));
        assert_eq!(skip(b"a##,", b","), Some(3));
        assert_eq!(skip(b"#}]", b"]"), Some(2));
    }

    #[test]
    fn skip_does_not_stop_inside_brackets() {
        // The text ends at the first NUL.
        assert_eq!(format_skip_bytes(b"a\0]", b"]"), None);
        assert_eq!(format_skip_bytes(b"a]\0", b"]\0,"), Some(1));
        assert_eq!(skip(b"#{a,b},c", b","), Some(6));
        assert_eq!(skip(b"x#{y]z}]", b"]"), Some(7));
        assert_eq!(skip(b"#{a,b", b","), None);
        // A } with no #{ before it keeps the count below zero: the end is not found.
        assert_eq!(skip(b"}x,", b","), None);
    }
}

#[cfg(test)]
mod expand_helper_tests {
    use super::*;

    fn tree() -> FormatTree {
        FormatTree::new(None, None, FORMAT_NONE, format_flags::empty())
    }

    #[test]
    fn shell_quoting_puts_a_backslash_before_each_special_byte() {
        assert_eq!(quote_shell(b""), b"");
        assert_eq!(quote_shell(b"abc"), b"abc");
        assert_eq!(quote_shell(b"a b$c\n"), b"a\\ b\\$c\\\n");
        assert_eq!(quote_shell(b"\xff#\t"), b"\xff\\#\\\t");
        assert_eq!(quote_shell(b"|&;<>(){}$`\\\"'*?[# =%"), {
            let mut want = Vec::new();
            for &c in b"|&;<>(){}$`\\\"'*?[# =%" {
                want.extend_from_slice(&[b'\\', c]);
            }
            want
        });
    }

    #[test]
    fn style_quoting_doubles_each_hash() {
        assert_eq!(quote_style(b""), b"");
        assert_eq!(quote_style(b"a#b##"), b"a##b####");
        assert_eq!(quote_style(b"\xff"), b"\xff");
    }

    #[test]
    fn unescape_takes_the_hash_off_an_escape_outside_brackets() {
        let ft = tree();
        let es = format_expand_state::new(ft.tree(), format_expand_flags::empty());
        assert_eq!(format_unescape(&es, b"a#,b#}#:##x"), b"a,b}:#x");
        // Inside #{...} the escapes stay for the expansion of the inner format.
        assert_eq!(format_unescape(&es, b"#{a#,b}#,"), b"#{a#,b},");
        // A # that ends the text, or that is before another byte, stays.
        assert_eq!(format_unescape(&es, b"#"), b"#");
        assert_eq!(format_unescape(&es, b"#x"), b"#x");
        assert_eq!(format_unescape(&es, b"\xff#,\xfe"), b"\xff,\xfe");
    }

    #[test]
    fn strip_takes_the_hash_off_an_escape_but_not_inside_brackets() {
        let ft = tree();
        let es = format_expand_state::new(ft.tree(), format_expand_flags::empty());
        assert_eq!(format_strip(&es, b"a#,b#}c"), b"a,b}c");
        assert_eq!(format_strip(&es, b"#{a#,b}"), b"#{a#,b}");
        // As in C, a # at the end of the text is an escape, and the text ends at a NUL byte.
        assert_eq!(format_strip(&es, b"ab#"), b"ab");
        assert_eq!(format_strip(&es, b"#x"), b"#x");
        assert_eq!(format_strip(&es, b"a#\0b"), b"a");
        assert_eq!(format_strip(&es, b"\xff##"), b"\xff");
    }

    #[test]
    fn choose_splits_at_the_first_comma_that_is_not_escaped_or_inside_brackets() {
        let ft = tree();
        let mut es = format_expand_state::new(ft.tree(), format_expand_flags::empty());
        let mut choose = |s: &[u8]| format_choose(&mut es, s, false);
        assert_eq!(choose(b"a,b,c"), Some((b"a".to_vec(), b"b,c".to_vec())));
        assert_eq!(choose(b",x"), Some((b"".to_vec(), b"x".to_vec())));
        assert_eq!(choose(b"x,"), Some((b"x".to_vec(), b"".to_vec())));
        assert_eq!(choose(b"abc"), None);
        assert_eq!(choose(b"#,a,b"), Some((b"#,a".to_vec(), b"b".to_vec())));
        assert_eq!(
            choose(b"#{x,y},z"),
            Some((b"#{x,y}".to_vec(), b"z".to_vec()))
        );
    }

    #[test]
    fn match_gives_one_or_zero_for_a_glob_and_a_regular_expression() {
        assert_eq!(format_match(b"", b"a*c", b"abc"), b"1");
        assert_eq!(format_match(b"", b"a*c", b"abd"), b"0");
        assert_eq!(format_match(b"", b"ABC", b"abc"), b"0");
        assert_eq!(format_match(b"i", b"ABC", b"abc"), b"1");
        assert_eq!(format_match(b"r", b"^a.c$", b"abc"), b"1");
        assert_eq!(format_match(b"r", b"^a.c$", b"abcd"), b"0");
        assert_eq!(format_match(b"ri", b"B", b"abc"), b"1");
        assert_eq!(format_match(b"r", b"B", b"abc"), b"0");
        // An expression that is not valid does not match.
        assert_eq!(format_match(b"r", b"(", b"abc"), b"0");
        // The text, the pattern and the flags end at their first NUL byte.
        assert_eq!(format_match(b"\0r", b"a\0b", b"a\0c"), b"1");
        assert_eq!(format_match(b"r", b"a\0b", b"a\0c"), b"1");
        // Bytes that are not UTF-8 are matched as they are.
        assert_eq!(format_match(b"", b"\xe9*", b"\xe9a"), b"1");
        assert_eq!(format_match(b"r", b"\xe9", b"a\xe9"), b"1");
    }

    #[test]
    fn match_with_p_and_z_is_the_fuzzy_match() {
        assert_eq!(format_match(b"z", b"abc", b"a-b-c"), b"1");
        assert_eq!(format_match(b"z", b"xyz", b"a-b-c"), b"0");
        assert_eq!(format_match(b"p", b"xyz", b"a-b-c"), b"");
        let columns = format_match(b"p", b"abc", b"a-b-c");
        assert!(columns.split(|&c| c == b',').count() >= 3);
    }

    #[test]
    fn sub_replaces_the_matches_and_keeps_the_text_for_a_bad_expression() {
        assert_eq!(format_sub(None, b"a-b-c", b"-", b"+"), b"a+b+c");
        assert_eq!(format_sub(None, b"aBc", b"b", b"+"), b"aBc");
        assert_eq!(format_sub(Some(b"i"), b"aBc", b"b", b"+"), b"a+c");
        assert_eq!(format_sub(Some(b"x"), b"aBc", b"b", b"+"), b"aBc");
        assert_eq!(format_sub(None, b"abc", b"(", b"+"), b"abc");
        assert_eq!(format_sub(None, b"ab\0c", b"b", b"+"), b"a+");
        assert_eq!(format_sub(None, b"a\xe9b", b"\xe9", b"+"), b"a+b");
    }

    #[test]
    fn modifier_argument_is_none_past_the_arguments() {
        let mut one = [b'x', 0];
        let mut argv = [one.as_mut_ptr(), null_mut()];
        let mut fm: format_modifier = unsafe { zeroed() };
        fm.argv = argv.as_mut_ptr();
        fm.argc = 1;
        assert_eq!(format_modifier_arg(&fm, 0), Some(&b"x"[..]));
        assert_eq!(format_modifier_arg(&fm, 1), None);
        fm.argc = 0;
        assert_eq!(format_modifier_arg(&fm, 0), None);
    }

    fn find(ft: &FormatTree, key: &[u8], modifiers: format_modifiers) -> Option<Vec<u8>> {
        format_find(ft.tree(), key, modifiers, None)
    }

    #[test]
    fn find_gives_the_value_of_a_key_of_the_tree_or_of_the_table() {
        let mut ft = tree();
        ft.add("k", "a/b c.txt");
        let none = format_modifiers::empty();
        assert_eq!(find(&ft, b"k", none).as_deref(), Some(&b"a/b c.txt"[..]));
        assert_eq!(find(&ft, b"nokey", none), None);
        // The key ends at its first NUL byte.
        assert_eq!(find(&ft, b"k\0x", none).as_deref(), Some(&b"a/b c.txt"[..]));
        // A key of the table of the formats comes first.
        assert_eq!(
            find(&ft, b"pid", none),
            Some(std::process::id().to_string().into_bytes())
        );
    }

    #[test]
    fn find_applies_the_modifiers_of_a_text() {
        let mut ft = tree();
        ft.add("k", "/a/b c#.txt");
        let get = |modifiers| find(&ft, b"k", modifiers);
        assert_eq!(
            get(format_modifiers::FORMAT_BASENAME).as_deref(),
            Some(&b"b c#.txt"[..])
        );
        assert_eq!(
            get(format_modifiers::FORMAT_DIRNAME).as_deref(),
            Some(&b"/a"[..])
        );
        assert_eq!(
            get(format_modifiers::FORMAT_QUOTE_SHELL).as_deref(),
            Some(&b"/a/b\\ c\\#.txt"[..])
        );
        assert_eq!(
            get(format_modifiers::FORMAT_QUOTE_SHELL_SQ).as_deref(),
            Some(&b"'/a/b c#.txt'"[..])
        );
        assert_eq!(
            get(format_modifiers::FORMAT_QUOTE_STYLE).as_deref(),
            Some(&b"/a/b c##.txt"[..])
        );
        assert_eq!(
            get(format_modifiers::FORMAT_QUOTE_ARGUMENTS),
            Some(args_escape_bytes(b"/a/b c#.txt"))
        );
        // The modifiers go in order: the name of the file, then the quotes.
        assert_eq!(
            get(format_modifiers::FORMAT_BASENAME | format_modifiers::FORMAT_QUOTE_STYLE)
                .as_deref(),
            Some(&b"b c##.txt"[..])
        );
    }

    #[test]
    fn find_formats_a_time() {
        let mut ft = tree();
        let now = libc::time(null_mut());
        ft.add_tv(
            "past",
            &timeval {
                tv_sec: now - 3 * 86400,
                tv_usec: 0,
            },
        );
        ft.add_tv(
            "future",
            &timeval {
                tv_sec: now + 86400,
                tv_usec: 0,
            },
        );
        ft.add("text", "100");
        ft.add("word", "abc");
        ft.add("zero", "0");
        let time = format_modifiers::FORMAT_TIMESTRING;
        let at = |key: &[u8], modifiers, format: Option<&[u8]>| {
            format_find(ft.tree(), key, modifiers, format)
        };
        // A time is its number of seconds without the modifier of a time.
        assert_eq!(
            at(b"past", format_modifiers::empty(), None),
            Some((now - 3 * 86400).to_string().into_bytes())
        );
        assert_eq!(at(b"text", time, Some(b"%s")), Some(b"100".to_vec()));
        assert_eq!(at(b"word", time, Some(b"%s")), None);
        assert_eq!(at(b"nokey", time, Some(b"%s")), None);
        // A text of 0 is not a time.
        assert_eq!(at(b"zero", time, None), None);
        let relative = time | format_modifiers::FORMAT_RELATIVE;
        assert_eq!(at(b"past", relative, None), Some(b"3d".to_vec()));
        assert_eq!(at(b"future", relative, None), None);
        let difference = time | format_modifiers::FORMAT_DIFFERENCE;
        let age: i64 = String::from_utf8(at(b"past", difference, None).unwrap())
            .unwrap()
            .parse()
            .unwrap();
        assert!((3 * 86400..3 * 86400 + 5).contains(&age));
        // With no time format the text is that of `ctime`.
        assert_eq!(at(b"past", time, None).map(|text| text.len()), Some(24));
    }

    #[test]
    fn a_format_that_has_run_out_of_time_gives_nothing() {
        let ft = tree();
        let mut es = format_expand_state::new(ft.tree(), format_expand_flags::empty());
        assert_eq!(format_skip1(Some(&es), b"a,b", b","), Some(1));
        assert_eq!(
            format_choose(&mut es, b"a,b", false).map(|c| c.0),
            Some(b"a".to_vec())
        );
        // The clock started at the dawn of the monotonic clock: the limit is long past.
        es.start_time = 0;
        assert_eq!(format_skip1(Some(&es), b"a,b", b","), None);
        assert_eq!(format_choose(&mut es, b"a,b", false), None);
        // Without a state there is no limit. The time of a short text is not read at all.
        assert_eq!(format_skip1(None, b"a,b", b","), Some(1));
        assert_eq!(format_unescape(&es, b"a#,b"), b"a,b");
    }
}

#[cfg(test)]
mod format_tree_tests {
    use super::*;

    /// The pairs of the tree that have a key of one byte (the keys of the table of the formats
    /// are longer), in key order.
    fn pairs(ft: &FormatTree) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut pairs = Vec::new();
        // SAFETY: the tree is valid while `ft` lives.
        unsafe {
            format_each(ft.as_ptr(), |key, value| {
                if key.len() == 1 {
                    pairs.push((key.to_vec(), value.to_vec()));
                }
            });
        }
        pairs
    }

    /// A function of a key that counts its calls.
    unsafe fn test_cb(_ft: *mut format_tree) -> format_table_type {
        thread_local!(static CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        let calls = CALLS.with(|calls| {
            calls.set(calls.get() + 1);
            calls.get()
        });
        format_table_type::String(format!("v{calls}").into())
    }

    /// The value of a key (a table key too), in the order that `format_each` gives.
    fn value(ft: &FormatTree, key: &str) -> Option<Vec<u8>> {
        let mut found = None;
        // SAFETY: the tree is valid while `ft` lives.
        unsafe {
            format_each(ft.as_ptr(), |k, value| {
                if k == key.as_bytes() {
                    found = Some(value.to_vec());
                }
            });
        }
        found
    }

    /// A template with no key is expanded as it is, to its first NUL byte (a key needs the global
    /// options, which a test does not have).
    #[test]
    fn single_with_no_keys() {
        let single = |template: &[u8]| FormatTree::single(None, template, None, None, None, None);
        assert_eq!(single(b"abc\xff"), b"abc\xff");
        assert_eq!(single(b"x\0y"), b"x");
        assert_eq!(single(b""), b"");
    }

    /// The function of a key runs once for a tree: a second read gives the first value.
    #[test]
    fn a_function_of_a_key_runs_once() {
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.add_cb("k", test_cb);
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"v1"[..]));
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"v1"[..]));
    }

    /// The pairs of the tree with a key that starts with `prefix`, in the order of `format_each`.
    fn prefixed(ft: &FormatTree, prefix: &str) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        // SAFETY: the tree is valid while `ft` lives.
        unsafe {
            format_each(ft.as_ptr(), |key, value| {
                if key.starts_with(prefix.as_bytes()) {
                    pairs.push((
                        String::from_utf8_lossy(key).into_owned(),
                        String::from_utf8_lossy(value).into_owned(),
                    ));
                }
            });
        }
        pairs
    }

    /// The keys are in the order of `strcmp`: bytes as unsigned numbers, a key before the keys that
    /// it is the start of. The order is the one of `display-message -a`.
    #[test]
    fn the_keys_are_in_byte_order() {
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        for key in [
            "ztest_b",
            "ztest_a",
            "ztest_B",
            "ztest_ab",
            "ztest_a_",
            "ztest_aa",
            "ztest_\u{e9}",
            "ztest_Z",
            "ztest_",
        ] {
            ft.add(key, key.len());
        }
        let keys: Vec<String> = prefixed(&ft, "ztest")
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(
            keys,
            [
                "ztest_",
                "ztest_B",
                "ztest_Z",
                "ztest_a",
                "ztest_a_",
                "ztest_aa",
                "ztest_ab",
                "ztest_b",
                "ztest_\u{e9}"
            ]
        );
    }

    /// A merge copies the keys that have a value now: not the times, and not the functions that
    /// were not read yet. A function that was read is copied with its value.
    #[test]
    fn a_merge_copies_the_keys_that_have_a_value() {
        let mut from = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        from.add("ztest_v", "text");
        from.add_tv(
            "ztest_t",
            &timeval {
                tv_sec: 5,
                tv_usec: 0,
            },
        );
        from.add_cb("ztest_c", test_cb);
        let mut to = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        to.add("ztest_v", "old");
        to.add("ztest_w", "kept");
        to.merge(&from);
        assert_eq!(
            prefixed(&to, "ztest"),
            [
                ("ztest_v".into(), "text".into()),
                ("ztest_w".into(), "kept".into())
            ]
        );
        // Read the function, then merge again.
        assert_eq!(
            prefixed(&from, "ztest_c"),
            [("ztest_c".into(), "v1".into())]
        );
        to.merge(&from);
        assert_eq!(prefixed(&to, "ztest_c"), [("ztest_c".into(), "v1".into())]);
    }

    /// A tree that is not in an owner takes a value and the keys of another tree.
    #[test]
    fn a_tree_takes_a_value_and_a_merge_without_an_owner() {
        let mut from = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        from.add("ztest_m", "from");
        let mut to = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        let tree = to.tree_mut();
        tree.add_value("ztest_k\0x", b"v\0w".to_vec());
        tree.merge(from.tree());
        assert_eq!(
            prefixed(&to, "ztest"),
            [
                ("ztest_k".into(), "v".into()),
                ("ztest_m".into(), "from".into())
            ]
        );
    }

    /// A value and a key end at their first NUL byte, as C strings do.
    #[test]
    fn a_value_and_a_key_end_at_a_nul_byte() {
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.add("ztest_a", "x\0y");
        ft.add_bytes("ztest_b", b"p\0q");
        ft.add("ztest_c\0d", "z");
        assert_eq!(
            prefixed(&ft, "ztest"),
            [
                ("ztest_a".into(), "x".into()),
                ("ztest_b".into(), "p".into()),
                ("ztest_c".into(), "z".into())
            ]
        );
    }

    /// A key that is added again takes the new value, time or function, whatever it had before.
    #[test]
    fn a_key_that_is_added_again_takes_the_last_one() {
        let time = |sec| timeval {
            tv_sec: sec,
            tv_usec: 0,
        };
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.add_tv("k", &time(100));
        ft.add_tv("k", &time(200));
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"200"[..]));
        ft.add("k", "text");
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"text"[..]));
        ft.add_tv("k", &time(300));
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"300"[..]));
        ft.add("k", "again");
        ft.add_cb("k", test_cb);
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"v1"[..]));
        ft.add("k", "last");
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"last"[..]));
        // A function that has a value cached is replaced too.
        ft.add_cb("k", test_cb);
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"v2"[..]));
        ft.add_cb("k", test_cb);
        assert_eq!(value(&ft, "k").as_deref(), Some(&b"v3"[..]));
    }

    /// An object that is gone adds no keys, and a state with no object adds none either.
    #[test]
    fn defaults_of_objects_that_are_gone() {
        let mut ft = FormatTree::from_state(None, None, &cmd_find_state::EMPTY);
        ft.defaults_window(WindowId(4_000_000));
        ft.defaults_pane(PaneId(4_000_000));
        assert_eq!(value(&ft, "window_id"), None);
        assert_eq!(value(&ft, "pane_id"), None);
    }

    /// A tree is made and filled in safe code, a merge adds the keys of another tree (the value
    /// of the tree that is merged in wins), and the owner frees it.
    #[test]
    fn owner_adds_and_merges() {
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.add("a", "one");
        ft.add("b", 2);
        assert_eq!(
            pairs(&ft),
            [
                (b"a".to_vec(), b"one".to_vec()),
                (b"b".to_vec(), b"2".to_vec())
            ]
        );

        let mut other = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        other.add("a", "two");
        other.add("d", "four");
        ft.merge(&other);
        assert_eq!(
            pairs(&ft),
            [
                (b"a".to_vec(), b"two".to_vec()),
                (b"b".to_vec(), b"2".to_vec()),
                (b"d".to_vec(), b"four".to_vec())
            ]
        );
    }
}
