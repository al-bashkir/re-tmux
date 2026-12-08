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

use crate::compat::HOST_NAME_MAX;
use crate::libc::{
    FNM_CASEFOLD, REG_NOSUB, ctime_r, getpwuid, getuid, ispunct, localtime_r, memcpy, regcomp,
    regex_t, regexec, regfree, strchr, strcmp, strcspn, strftime, strstr, strtod, tm,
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
    /// Call the function.
    ///
    /// # Safety
    /// `ft` points to a valid tree, and no reference to it that can change it is live.
    unsafe fn call(self, ft: *mut format_tree) -> format_table_type {
        match self {
            // SAFETY: as the caller says.
            FormatCb::Raw(cb) => unsafe { cb(ft) },
            // SAFETY: as the caller says. A safe function only reads the tree.
            FormatCb::Safe(cb) => cb(unsafe { &*ft }),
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

    /// The client that the tree holds a reference of, or none.
    pub fn client_id(&self) -> Option<ClientId> {
        self.client.as_ref().map(Held::id)
    }

    /// The client that the tree holds a reference of, or null.
    pub fn client_ptr(&self) -> *mut client {
        self.client_id().map_or(null_mut(), client_ptr_any)
    }
}

/// Format expand state.
#[repr(C)]
pub struct format_expand_state {
    pub ft: *mut format_tree,
    pub loop_: u32,
    pub start_time: u64,
    pub flags: format_expand_flags,

    pub time: time_t,
    pub tm: tm,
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
        let ft: *mut format_tree = (*es).ft;
        let spaces = c"          ";

        if !format_logging(&*ft) {
            return;
        }

        let s = args.to_string();

        log_debug!("{}: {}", _s(from), s);
        if let Some(item) = (*ft).item
            && (*ft).flags.intersects(format_flags::FORMAT_VERBOSE)
        {
            cmdq_print_id!(
                item,
                "#{1:0$}{2}",
                (*es).loop_ as usize,
                _s(spaces.as_ptr()),
                s
            );
        }
    }
}

/// Copy expand state.
pub unsafe fn format_copy_state(
    to: *mut format_expand_state,
    from: *mut format_expand_state,
    flags: format_expand_flags,
) {
    unsafe {
        (*to).ft = (*from).ft;
        (*to).loop_ = (*from).loop_;
        (*to).time = (*from).time;
        memcpy__(&raw mut (*to).tm, &raw const (*from).tm);
        (*to).flags = (*from).flags | flags;
        (*to).start_time = (*from).start_time;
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
        let ft: *mut format_tree = (*es).ft;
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

        (*fj0).tag = (*ft).tag;
        (*fj0).cmd = cmd;
        let mut fj = rb_find(jobs, fj0);
        if fj.is_null() {
            fj = xcalloc1() as *mut format_job;
            (*fj).client = client;
            (*fj).tag = (*ft).tag;
            (*fj).cmd = xstrdup(cmd).as_ptr();

            rb_insert(jobs, fj);
        }

        let mut next = MaybeUninit::<format_expand_state>::uninit();
        let next = next.as_mut_ptr();
        format_copy_state(
            next,
            es,
            format_expand_flags::FORMAT_EXPAND_NOJOBS | format_expand_flags::FORMAT_EXPAND_NOCYCLE,
        );
        (*next).flags &= !format_expand_flags::FORMAT_EXPAND_TIME;

        let expanded = format_expand1(next, cmd);

        let force = if (*fj).expanded.is_null() || strcmp(expanded, (*fj).expanded) != 0 {
            free((*fj).expanded.cast());
            (*fj).expanded = xstrdup(expanded).as_ptr();
            true
        } else {
            (*ft).flags.intersects(format_flags::FORMAT_FORCE)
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

        if (*ft).flags.intersects(format_flags::FORMAT_STATUS) {
            (*fj).status = 1;
        }
        if (*fj).out.is_null() {
            return xstrdup_(c"").as_ptr();
        }

        format_expand1(next, (*fj).out)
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
}

/// The name of this host, or none if the system gives none.
fn format_host_name() -> Option<Vec<u8>> {
    let mut host = [0u8; HOST_NAME_MAX + 1];
    // SAFETY: the buffer has room for HOST_NAME_MAX + 1 bytes, and the call writes at most that many.
    if unsafe { libc::gethostname(host.as_mut_ptr(), HOST_NAME_MAX + 1) } != 0 {
        return None;
    }
    // The buffer starts as zeros, so a name that fills it still ends with a NUL byte.
    Some(until_nul(&host).to_vec())
}

/// Callback for `host`.
pub fn format_cb_host(_ft: &format_tree) -> format_table_type {
    match format_host_name() {
        Some(host) => format!("{}", _b(&host)).into(),
        None => "".into(),
    }
}

/// Callback for `host_short`.
pub fn format_cb_host_short(_ft: &format_tree) -> format_table_type {
    let Some(host) = format_host_name() else {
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
pub unsafe fn format_cb_session_attached_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let s = (*ft).s_ptr();

        if s.is_null() {
            return format_table_type::None;
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        for loop_ in all_clients().map(NonNull::as_ptr) {
            if (*loop_).session == s {
                if EVBUFFER_LENGTH(buffer) > 0 {
                    evbuffer_add(buffer, c!(",").cast(), 1);
                }
                evbuffer_add_printf!(buffer, "{}", _s((*loop_).name));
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

/// Callback for `session_alert`.
pub unsafe fn format_cb_session_alert(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let s: *mut session = (*ft).s_ptr();
        if s.is_null() {
            return format_table_type::None;
        }

        // One character for each kind of alert, once.
        let mut alerted = winlink_flags::empty();
        let mut alerts = String::new();
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            for (flag, ch) in [
                (winlink_flags::WINLINK_ACTIVITY, '#'),
                (winlink_flags::WINLINK_BELL, '!'),
                (winlink_flags::WINLINK_SILENCE, '~'),
            ] {
                if !alerted.intersects(flag) && (*wl).flags.intersects(flag) {
                    alerts.push(ch);
                    alerted |= flag;
                }
            }
        }
        alerts.into()
    }
}

/// Callback for `session_alerts`.
pub unsafe fn format_cb_session_alerts(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let s: *mut session = (*ft).s_ptr();
        const SIZEOF_ALERTS: usize = 1024;
        const SIZEOF_TMP: usize = 16;
        let mut alerts = MaybeUninit::<[u8; 1024]>::uninit();
        let alerts: *mut u8 = alerts.as_mut_ptr().cast();
        let mut tmp = MaybeUninit::<[u8; 16]>::uninit();
        let tmp: *mut u8 = tmp.as_mut_ptr().cast();

        if s.is_null() {
            return format_table_type::None;
        }

        *alerts = b'\0';
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            if !(*wl).flags.intersects(WINLINK_ALERTFLAGS) {
                continue;
            }
            _ = xsnprintf_!(tmp, SIZEOF_TMP, "{}", (*wl).idx);

            if *alerts != b'\0' {
                strlcat(alerts, c!(","), SIZEOF_ALERTS);
            }
            strlcat(alerts, tmp, SIZEOF_ALERTS);
            if (*wl).flags.intersects(winlink_flags::WINLINK_ACTIVITY) {
                strlcat(alerts, c!("#"), SIZEOF_ALERTS);
            }
            if (*wl).flags.intersects(winlink_flags::WINLINK_BELL) {
                strlcat(alerts, c!("!"), SIZEOF_ALERTS);
            }
            if (*wl).flags.intersects(winlink_flags::WINLINK_SILENCE) {
                strlcat(alerts, c!("~"), SIZEOF_ALERTS);
            }
        }
        format!("{}", _s(alerts)).into()
    }
}

/// Callback for `session_stack`.
pub unsafe fn format_cb_session_stack(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let s = (*ft).s_ptr();
        const SIZEOF_RESULT: usize = 1024;
        const SIZEOF_TMP: usize = 16;

        let mut result = MaybeUninit::<[u8; 1024]>::uninit();
        let result: *mut u8 = result.as_mut_ptr().cast();
        let mut tmp = MaybeUninit::<[u8; 16]>::uninit();
        let tmp: *mut u8 = tmp.as_mut_ptr().cast();

        if s.is_null() {
            return format_table_type::None;
        }

        _ = xsnprintf_!(result, SIZEOF_RESULT, "{}", (*(*s).curw).idx);
        for wl in session_lastw(s).map(NonNull::as_ptr) {
            _ = xsnprintf_!(tmp, SIZEOF_TMP, "{}", (*wl).idx);

            if *result != b'\0' {
                strlcat(result, c!(","), SIZEOF_RESULT);
            }
            strlcat(result, tmp, SIZEOF_RESULT);
        }
        format!("{}", _s(result)).into()
    }
}

/// Callback for `window_stack_index`.
pub unsafe fn format_cb_window_stack_index(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let s = (*(*ft).wl_ptr()).session;

        let mut idx: u32 = 0;
        let mut found = false;
        for wl in session_lastw(s).map(NonNull::as_ptr) {
            idx += 1;
            if wl == (*ft).wl_ptr() {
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
pub unsafe fn format_cb_window_linked_sessions_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*(*ft).wl_ptr()).window;

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        for wl in window_winlinks(w).map(NonNull::as_ptr) {
            if EVBUFFER_LENGTH(buffer) > 0 {
                evbuffer_add(buffer, c!(",").cast(), 1);
            }
            evbuffer_add_printf!(buffer, "{}", (*(*wl).session).name);
        }

        let size = EVBUFFER_LENGTH(buffer);
        let mut value = format_table_type::None;
        if size != 0 {
            value = format_table_type::String(evbuffer_to_string(buffer).into());
        }
        evbuffer_free(buffer);
        value
    }
}

/// Callback for `window_active_sessions`.
pub unsafe fn format_cb_window_active_sessions(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*(*ft).wl_ptr()).window;

        let n = window_winlinks(w)
            .filter(|wl| (*(*wl.as_ptr()).session).curw == wl.as_ptr())
            .count() as u32;

        format!("{n}").into()
    }
}

/// Callback for `window_active_sessions_list`.
pub unsafe fn format_cb_window_active_sessions_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*(*ft).wl_ptr()).window;

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        for wl in window_winlinks(w).map(NonNull::as_ptr) {
            if (*(*wl).session).curw == wl {
                if EVBUFFER_LENGTH(buffer) > 0 {
                    evbuffer_add(buffer, c!(",").cast(), 1);
                }
                evbuffer_add_printf!(buffer, "{}", (*(*wl).session).name);
            }
        }

        let size = EVBUFFER_LENGTH(buffer);
        let mut value = format_table_type::None;
        if size != 0 {
            value = format_table_type::String(evbuffer_to_string(buffer).into());
        }
        evbuffer_free(buffer);
        value
    }
}

/// Callback for `window_active_clients`.
pub unsafe fn format_cb_window_active_clients(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*(*ft).wl_ptr()).window;

        let mut n = 0u32;
        for loop_ in all_clients().map(NonNull::as_ptr) {
            let client_session = (*loop_).session;
            if client_session.is_null() {
                continue;
            }

            if w == (*(*client_session).curw).window {
                n += 1;
            }
        }

        format!("{n}").into()
    }
}

/// Callback for `window_active_clients_list`.
pub unsafe fn format_cb_window_active_clients_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*(*ft).wl_ptr()).window;

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        for loop_ in all_clients().map(NonNull::as_ptr) {
            let client_session = (*loop_).session;
            if client_session.is_null() {
                continue;
            }

            if w == (*(*client_session).curw).window {
                if EVBUFFER_LENGTH(buffer) > 0 {
                    evbuffer_add(buffer, c!(",").cast(), 1);
                }
                evbuffer_add_printf!(buffer, "{}", _s((*loop_).name));
            }
        }

        let size = EVBUFFER_LENGTH(buffer);
        let mut value = format_table_type::None;
        if size != 0 {
            value = format_table_type::String(evbuffer_to_string(buffer).into());
        }
        evbuffer_free(buffer);
        value
    }
}

/// Callback for `window_layout`.
pub unsafe fn format_cb_window_layout(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let c = (*ft).client_ptr();
        let w = (*ft).w_ptr();

        if w.is_null() {
            return format_table_type::None;
        }

        layout_dump(window_id_of(w), false, layout_client_flags(c)).map_or_default(Into::into)
    }
}

/// Callback for `window_visible_layout`.
pub unsafe fn format_cb_window_visible_layout(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let c = (*ft).client_ptr();
        let w = (*ft).w_ptr();

        if w.is_null() {
            return format_table_type::None;
        }

        layout_dump(window_id_of(w), true, layout_client_flags(c)).map_or_default(Into::into)
    }
}

/// Callback for `pane_start_command`.
pub unsafe fn format_cb_start_command(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }

        cmd_stringify_argv((*wp).argc, (*wp).argv).into()
    }
}

/// The arguments of a command in single quotes, separated by blanks.
fn quote_command_list<'a>(argv: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let quoted: Vec<Vec<u8>> = argv.into_iter().map(quote_shell_single).collect();
    quoted.join(&b' ')
}

/// Callback for `pane_start_command_list`.
pub unsafe fn format_cb_start_command_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }
        if (*wp).argc <= 0 || (*wp).argv.is_null() {
            return "".into();
        }

        // SAFETY: argv has argc strings, each ends with a NUL.
        let argv = (0..(*wp).argc as usize)
            .map(|i| CStr::from_ptr((*(*wp).argv.add(i)).cast()).to_bytes());
        format_table_type::Bytes(quote_command_list(argv))
    }
}

/// Callback for `pane_start_path`.
pub unsafe fn format_cb_start_path(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }

        if (*wp).cwd.is_null() {
            return "".into();
        }
        format_table_type::Bytes(CStr::from_ptr((*wp).cwd.cast()).to_bytes().to_vec())
    }
}

/// Callback for `pane_current_command`.
pub unsafe fn format_cb_current_command(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() || (*wp).shell.is_null() {
            return format_table_type::None;
        }

        let mut cmd = osdep_get_name((*wp).fd, (*wp).tty.as_ptr());
        if cmd.is_null() || *cmd == b'\0' {
            free_(cmd);
            cmd = CString::new(cmd_stringify_argv((*wp).argc, (*wp).argv))
                .unwrap()
                .into_raw()
                .cast();
            if cmd.is_null() || *cmd == b'\0' {
                free_(cmd);
                cmd = xstrdup((*wp).shell).as_ptr().cast();
            }
        }
        let value = parse_window_name(CStr::from_ptr(cmd.cast()).to_bytes());
        free_(cmd);
        value.into()
    }
}

/// Callback for `pane_current_path`.
pub unsafe fn format_cb_current_path(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }

        let cwd = osdep_get_cwd((*wp).fd);
        if cwd.is_null() {
            return format_table_type::None;
        }
        format_table_type::Bytes(CStr::from_ptr(cwd.cast()).to_bytes().to_vec())
    }
}

/// The size of a grid line in tmux 3.8. A line of retmux has more bytes, but the formats
/// `history_bytes` and `history_all_bytes` count the size of C, so that their numbers stay the
/// same.
const C_GRID_LINE_SIZE: usize = 40;

/// Callback for `history_bytes`.
pub unsafe fn format_cb_history_bytes(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }

        let gd = screen_grid(&raw mut (*wp).base);
        let mut size: usize = 0;

        for i in 0..((*gd).hsize + (*gd).sy) {
            let gl = grid_get_line(&mut *gd, i);
            size += gl.cellsize as usize * std::mem::size_of::<grid_cell_entry>();
            size += gl.extdsize() as usize * std::mem::size_of::<grid_extd_entry>();
        }
        size += ((*gd).hsize + (*gd).sy) as usize * C_GRID_LINE_SIZE;

        format!("{size}").into()
    }
}

/// Callback for `history_all_bytes`.
pub unsafe fn format_cb_history_all_bytes(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }

        let gd = screen_grid(&raw mut (*wp).base);
        let lines = (*gd).hsize + (*gd).sy;
        let mut cells = 0u32;
        let mut extended_cells = 0;

        for i in 0..lines {
            let gl = grid_get_line(&mut *gd, i);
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
    }
}

/// Callback for `pane_tabs`.
pub unsafe fn format_cb_pane_tabs(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if wp.is_null() {
            return format_table_type::None;
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let mut first = true;
        for i in 0..(*screen_grid(&raw mut (*wp).base)).sx {
            if !(*wp).base.tabs.as_ref().unwrap().bit_test(i) {
                continue;
            }

            if !first {
                evbuffer_add(buffer, c!(",").cast(), 1);
            }
            evbuffer_add_printf!(buffer, "{i}");
            first = false;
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

/// Callback for `pane_fg`.
pub unsafe fn format_cb_pane_fg(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        let mut gc = MaybeUninit::<grid_cell>::uninit();

        if wp.is_null() {
            return format_table_type::None;
        }

        tty_default_colours(gc.as_mut_ptr(), wp, null_mut());

        colour_tostring((*gc.as_ptr()).fg).into()
    }
}

/// Callback for `pane_flags`.
pub unsafe fn format_cb_pane_flags(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return window_pane_printable_flags((*ft).wp_ptr()).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_floating_flag`.
pub unsafe fn format_cb_pane_floating_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if !wp.is_null() {
            if window_pane_is_floating(wp) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_modal_flag`.
pub unsafe fn format_cb_pane_modal_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if !wp.is_null() {
            if wp == (*(*wp).window).modal {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_bg`.
pub unsafe fn format_cb_pane_bg(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        let mut gc = MaybeUninit::<grid_cell>::uninit();

        if wp.is_null() {
            return format_table_type::None;
        }

        tty_default_colours(gc.as_mut_ptr(), wp, null_mut());

        colour_tostring((*gc.as_ptr()).bg).into()
    }
}

/// Callback for `session_group_list`.
pub unsafe fn format_cb_session_group_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let s = (*ft).s_ptr();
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
pub unsafe fn format_cb_session_group_attached_list(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let s = (*ft).s_ptr();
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
pub unsafe fn format_cb_pane_in_mode(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }

        let n = window_pane_mode_count(wp);

        format!("{n}").into()
    }
}

/// Callback for `pane_at_top`.
pub unsafe fn format_cb_pane_at_top(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }

        let status = i64::from(window_pane_get_pane_status(wp));
        let flag = if status == pane_status::PANE_STATUS_TOP as i64 {
            (*wp).yoff == 1
        } else {
            (*wp).yoff == 0
        };

        if flag { "1" } else { "0" }.into()
    }
}

/// Callback for `pane_at_bottom`.
pub unsafe fn format_cb_pane_at_bottom(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }

        let w = (*wp).window;
        let status = i64::from(window_pane_get_pane_status(wp));
        let bottom = (*wp).yoff as i64 + (*wp).sy as i64;
        let flag = if status == pane_status::PANE_STATUS_BOTTOM as i64 {
            bottom == (*w).sy as i64 - 1
        } else {
            bottom == (*w).sy as i64
        };

        if flag { "1" } else { "0" }.into()
    }
}

/// Callback for `cursor_character`.
pub unsafe fn format_cb_cursor_character(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        let gc = grid_view_get_cell(
            &*screen_grid(&raw mut (*wp).base),
            (*wp).base.cx,
            (*wp).base.cy,
        );
        if !gc.flags.intersects(grid_flag::PADDING) {
            format!(
                "{1:0$}",
                gc.data.size as usize,
                _s((&raw const gc.data.data).cast::<u8>())
            )
            .into()
        } else {
            format_table_type::None
        }
    }
}

/// Callback for `mouse_word`.
pub unsafe fn format_cb_mouse_word(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        let Some(wp) = cmd_mouse_pane(&raw mut (*ft).m, null_mut(), null_mut()) else {
            return format_table_type::None;
        };
        let mut x = 0;
        let mut y = 0;
        if cmd_mouse_at(wp.as_ptr(), &raw mut (*ft).m, &mut x, &mut y, 0) != 0 {
            return format_table_type::None;
        }

        if !window_pane_mode_first(wp.as_ptr()).is_null() {
            if window_pane_mode(wp.as_ptr()) != WINDOW_PANE_NO_MODE {
                return window_copy_get_word(wp.as_ptr(), x, y).into();
            }
            return format_table_type::None;
        }
        let gd = screen_grid(&raw mut (*wp.as_ptr()).base);
        format_grid_word(gd, x, (*gd).hsize + y).into()
    }
}

/// Callback for `mouse_hyperlink`.
pub unsafe fn format_cb_mouse_hyperlink(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        let Some(wp) = cmd_mouse_pane(&raw mut (*ft).m, null_mut(), null_mut()) else {
            return format_table_type::None;
        };
        let mut x = 0;
        let mut y = 0;
        if cmd_mouse_at(wp.as_ptr(), &raw mut (*ft).m, &mut x, &mut y, 0) != 0 {
            return format_table_type::None;
        }

        if !window_pane_mode_first(wp.as_ptr()).is_null() {
            if window_pane_mode(wp.as_ptr()) != WINDOW_PANE_NO_MODE {
                return window_copy_get_hyperlink(wp.as_ptr(), x, y).map_or_default(Into::into);
            }
            return format_table_type::None;
        }
        let gd = screen_grid(&raw mut (*wp.as_ptr()).base);
        format_grid_hyperlink(gd, x, (*gd).hsize + y, (*wp.as_ptr()).screen)
            .map_or_default(Into::into)
    }
}

/// Callback for `mouse_line`.
pub unsafe fn format_cb_mouse_line(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        let Some(wp) = cmd_mouse_pane(&raw mut (*ft).m, null_mut(), null_mut()) else {
            return format_table_type::None;
        };
        let mut x = 0;
        let mut y = 0;
        if cmd_mouse_at(wp.as_ptr(), &raw mut (*ft).m, &mut x, &mut y, 0) != 0 {
            return format_table_type::None;
        }

        if !window_pane_mode_first(wp.as_ptr()).is_null() {
            if window_pane_mode(wp.as_ptr()) != WINDOW_PANE_NO_MODE {
                return window_copy_get_line(wp.as_ptr(), y).into();
            }
            return format_table_type::None;
        }
        let gd = screen_grid(&raw mut (*wp.as_ptr()).base);
        format_grid_line(gd, (*gd).hsize + y).into()
    }
}

/// Callback for `mouse_status_line`.
pub unsafe fn format_cb_mouse_status_line(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        if (*ft).c_ptr().is_null()
            || !(*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            return format_table_type::None;
        }

        let y = if (*ft).m.statusat == 0 && (*ft).m.y < (*ft).m.statuslines {
            (*ft).m.y
        } else if (*ft).m.statusat > 0 && (*ft).m.y >= (*ft).m.statusat as u32 {
            (*ft).m.y - (*ft).m.statusat as u32
        } else {
            return format_table_type::None;
        };

        format!("{y}").into()
    }
}

/// Callback for `mouse_status_range`.
pub unsafe fn format_cb_mouse_status_range(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        if (*ft).c_ptr().is_null()
            || !(*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            return format_table_type::None;
        }

        let (x, y) = if (*ft).m.statusat == 0 && (*ft).m.y < (*ft).m.statuslines {
            ((*ft).m.x, (*ft).m.y)
        } else if (*ft).m.statusat > 0 && (*ft).m.y >= (*ft).m.statusat as u32 {
            ((*ft).m.x, (*ft).m.y - (*ft).m.statusat as u32)
        } else {
            return format_table_type::None;
        };

        let Some(sr) = status_get_range((*ft).c_ptr(), x, y) else {
            return format_table_type::None;
        };

        match sr.type_ {
            style_range_type::STYLE_RANGE_NONE => format_table_type::None,
            style_range_type::STYLE_RANGE_LEFT => "left".into(),
            style_range_type::STYLE_RANGE_RIGHT => "right".into(),
            style_range_type::STYLE_RANGE_PANE => "pane".into(),
            style_range_type::STYLE_RANGE_WINDOW => "window".into(),
            style_range_type::STYLE_RANGE_SESSION => "session".into(),
            style_range_type::STYLE_RANGE_USER => format!("{}", _s(sr.string.as_ptr())).into(),
            style_range_type::STYLE_RANGE_CONTROL => "control".into(),
        }
    }
}

pub unsafe fn format_cb_alternate_on(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).base.saved_grid.is_some() {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_alternate_saved_x(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.saved_cx).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_alternate_saved_y(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.saved_cy).into();
        }
        format_table_type::None
    }
}

/// Callback for `bracket_paste_flag`.
pub unsafe fn format_cb_bracket_paste_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() && !(*(*ft).wp_ptr()).screen.is_null() {
            if (*(*(*ft).wp_ptr()).screen)
                .mode
                .intersects(mode_flag::MODE_BRACKETPASTE)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_buffer_name(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if let Some(pb) = NonNull::new((*ft).pb_ptr()) {
            return paste_buffer_name(pb).to_string().into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_buffer_sample(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).pb_ptr().is_null() {
            return paste_make_sample((*ft).pb_ptr()).into();
        }
        format_table_type::None
    }
}

/// Callback for `buffer_full`.
pub unsafe fn format_cb_buffer_full(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).pb_ptr().is_null() {
            let mut size = 0usize;
            let s = paste_buffer_data((*ft).pb_ptr(), &mut size);
            if !s.is_null() {
                // SAFETY: the paste buffer owns size bytes at s. Like xstrndup, stop at a NUL.
                let data = std::slice::from_raw_parts(s, size);
                let end = data.iter().position(|&b| b == 0).unwrap_or(size);
                return String::from_utf8_lossy(&data[..end]).into_owned().into();
            }
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_buffer_size(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).pb_ptr().is_null() {
            let mut size = 0usize;
            paste_buffer_data((*ft).pb_ptr(), &mut size);
            return format!("{size}").into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_cell_height(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null()
            && (*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            return format!("{}", (*(*ft).c_ptr()).tty.ypixel).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_cell_width(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null()
            && (*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            return format!("{}", (*(*ft).c_ptr()).tty.xpixel).into();
        }
        format_table_type::None
    }
}

/// Callback for `client_colours`.
pub unsafe fn format_cb_client_colours(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).c_ptr().is_null()
            || !(*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            return format_table_type::None;
        }
        let term = (*(*ft).c_ptr()).tty.term;

        let colours = if (*term).flags.intersects(term_flags::TERM_RGBCOLOURS) {
            16777216
        } else if (*term).flags.intersects(term_flags::TERM_256COLOURS) {
            256
        } else {
            match tty_term_number(term, tty_code_code::TTYC_COLORS) as u32 {
                0..8 => 2,
                8..16 => 8,
                _ => 16,
            }
        };
        format!("{colours}").into()
    }
}

pub unsafe fn format_cb_client_control_mode(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            if (*(*ft).c_ptr()).flags.intersects(client_flag::CONTROL) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_discarded(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format!("{}", (*(*ft).c_ptr()).discarded).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_flags(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format!("{}", _s(server_client_get_flags((*ft).c_ptr()))).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_height(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null()
            && (*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            return format!("{}", (*(*ft).c_ptr()).tty.sy).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_key_table(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format!("{}", _s((*(*(*ft).c_ptr()).keytable).name_ptr())).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_last_session(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null()
            && !(*(*ft).c_ptr()).last_session.is_null()
            && session_alive((*(*ft).c_ptr()).last_session)
        {
            return format!("{}", (*(*(*ft).c_ptr()).last_session).name).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_name(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() && !(*(*ft).c_ptr()).name.is_null() {
            return format!("{}", _s((*(*ft).c_ptr()).name)).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_pid(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format!("{}", (*(*ft).c_ptr()).pid as c_long).into();
        }
        format_table_type::None
    }
}

/// Callback for `client_prefix`.
pub unsafe fn format_cb_client_prefix(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            let name = server_client_get_key_table((*ft).c_ptr());
            if strcmp((*(*(*ft).c_ptr()).keytable).name_ptr(), name) == 0 {
                return "0".into();
            }
            return "1".into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_readonly(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            if (*(*ft).c_ptr()).flags.intersects(client_flag::READONLY) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_session(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() && !(*(*ft).c_ptr()).session.is_null() {
            return format!("{}", (*(*(*ft).c_ptr()).session).name).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_termfeatures(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return tty_get_features((*(*ft).c_ptr()).term_features).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_termname(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() && !(*(*ft).c_ptr()).term_name.is_null() {
            return format!("{}", _s((*(*ft).c_ptr()).term_name)).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_termtype(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            if (*(*ft).c_ptr()).term_type.is_null() {
                return "".into();
            }
            return format!("{}", _s((*(*ft).c_ptr()).term_type)).into();
        }
        format_table_type::None
    }
}

/// Callback for `client_theme`.
pub unsafe fn format_cb_client_theme(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            match (*(*ft).c_ptr()).theme {
                client_theme::THEME_DARK => return "dark".into(),
                client_theme::THEME_LIGHT => return "light".into(),
                client_theme::THEME_UNKNOWN => return format_table_type::None,
            }
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_tty(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() && !(*(*ft).c_ptr()).ttyname.is_null() {
            return format!("{}", _s((*(*ft).c_ptr()).ttyname)).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_uid(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            let uid = proc_get_peer_uid((*(*ft).c_ptr()).peer);
            if uid != -1_i32 as uid_t {
                return format!("{}", uid as c_long).into();
            }
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_user(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let c = (*ft).c_ptr();
        if !c.is_null() {
            if !(*c).user.is_null() {
                return format!("{}", _s((*c).user)).into();
            }
            let uid = proc_get_peer_uid((*c).peer);
            if uid != -1_i32 as uid_t
                && let Some(pw) = NonNull::new(libc::getpwuid(uid))
            {
                (*c).user = xstrdup((*pw.as_ptr()).pw_name.cast()).as_ptr();
                return format!("{}", _s((*c).user)).into();
            }
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_utf8(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            if (*(*ft).c_ptr()).flags.intersects(client_flag::UTF8) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_width(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format!("{}", (*(*ft).c_ptr()).tty.sx).into();
        }
        format_table_type::None
    }
}

pub unsafe fn format_cb_client_written(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format!("{}", (*(*ft).c_ptr()).written).into();
        }
        format_table_type::None
    }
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
pub unsafe fn format_cb_cursor_colour(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() || (*wp).screen.is_null() {
            return format_table_type::None;
        }

        let screen = (*wp).screen;
        if (*screen).ccolour != -1 {
            colour_tostring((*screen).ccolour).into_owned().into()
        } else {
            colour_tostring((*screen).default_ccolour)
                .into_owned()
                .into()
        }
    }
}

/// Callback for `cursor_shape`.
pub unsafe fn format_cb_cursor_shape(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() || (*wp).screen.is_null() {
            return format_table_type::None;
        }

        match (*(*wp).screen).cstyle {
            screen_cursor_style::SCREEN_CURSOR_BLOCK => "block".into(),
            screen_cursor_style::SCREEN_CURSOR_UNDERLINE => "underline".into(),
            screen_cursor_style::SCREEN_CURSOR_BAR => "bar".into(),
            _ => "default".into(),
        }
    }
}

/// Callback for `cursor_very_visible`.
pub unsafe fn format_cb_cursor_very_visible(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() || (*wp).screen.is_null() {
            return format_table_type::None;
        }

        if (*(*wp).screen)
            .mode
            .intersects(mode_flag::MODE_CURSOR_VERY_VISIBLE)
        {
            "1".into()
        } else {
            "0".into()
        }
    }
}

/// Callback for `cursor_blinking`.
pub unsafe fn format_cb_cursor_blinking(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() || (*wp).screen.is_null() {
            return format_table_type::None;
        }

        if (*(*wp).screen)
            .mode
            .intersects(mode_flag::MODE_CURSOR_BLINKING)
        {
            "1".into()
        } else {
            "0".into()
        }
    }
}

/// Callback for `cursor_flag`.
pub unsafe fn format_cb_cursor_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_CURSOR)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `cursor_x`.
pub unsafe fn format_cb_cursor_x(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.cx).into();
        }
        format_table_type::None
    }
}

/// Callback for `cursor_y`.
pub unsafe fn format_cb_cursor_y(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.cy).into();
        }
        format_table_type::None
    }
}

/// Callback for `history_added`.
pub unsafe fn format_cb_history_added(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!(
                "{}",
                (*screen_grid(&raw mut (*(*ft).wp_ptr()).base)).scroll_added
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `history_collected`.
pub unsafe fn format_cb_history_collected(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!(
                "{}",
                (*screen_grid(&raw mut (*(*ft).wp_ptr()).base)).scroll_collected
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `history_generation`.
pub unsafe fn format_cb_history_generation(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!(
                "{}",
                (*screen_grid(&raw mut (*(*ft).wp_ptr()).base)).scroll_generation
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `history_limit`.
pub unsafe fn format_cb_history_limit(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*screen_grid(&raw mut (*(*ft).wp_ptr()).base)).hlimit).into();
        }
        format_table_type::None
    }
}

/// Callback for `history_size`.
pub unsafe fn format_cb_history_size(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*screen_grid(&raw mut (*(*ft).wp_ptr()).base)).hsize).into();
        }
        format_table_type::None
    }
}

/// Callback for `insert_flag`.
pub unsafe fn format_cb_insert_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_INSERT)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `keypad_cursor_flag`.
pub unsafe fn format_cb_keypad_cursor_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_KCURSOR)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `keypad_flag`.
pub unsafe fn format_cb_keypad_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_KKEYPAD)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_all_flag`.
pub unsafe fn format_cb_mouse_all_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_MOUSE_ALL)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_any_flag`.
pub unsafe fn format_cb_mouse_any_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).base.mode.intersects(ALL_MOUSE_MODES) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_button_flag`.
pub unsafe fn format_cb_mouse_button_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_MOUSE_BUTTON)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_pane`.
pub unsafe fn format_cb_mouse_pane(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).m.valid {
            if let Some(wp) = cmd_mouse_pane(&raw mut (*ft).m, null_mut(), null_mut()) {
                return format!("%{}", (*wp.as_ptr()).id).into();
            }
            return format_table_type::None;
        }
        format_table_type::None
    }
}

/// Callback for `mouse_sgr_flag`.
pub unsafe fn format_cb_mouse_sgr_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_MOUSE_SGR)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_standard_flag`.
pub unsafe fn format_cb_mouse_standard_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_MOUSE_STANDARD)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_utf8_flag`.
pub unsafe fn format_cb_mouse_utf8_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .base
                .mode
                .intersects(mode_flag::MODE_MOUSE_UTF8)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `mouse_x`.
pub unsafe fn format_cb_mouse_x(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        let wp = cmd_mouse_pane(&raw mut (*ft).m, null_mut(), null_mut());
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        if let Some(wp) = wp
            && cmd_mouse_at(wp.as_ptr(), &raw mut (*ft).m, &mut x, &mut y, 0) == 0
        {
            return format!("{x}").into();
        }
        if !(*ft).c_ptr().is_null()
            && (*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            if (*ft).m.statusat == 0 && (*ft).m.y < (*ft).m.statuslines {
                return format!("{}", (*ft).m.x).into();
            }
            if (*ft).m.statusat > 0 && (*ft).m.y >= (*ft).m.statusat as u32 {
                return format!("{}", (*ft).m.x).into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `mouse_y`.
pub unsafe fn format_cb_mouse_y(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).m.valid {
            return format_table_type::None;
        }
        let wp = cmd_mouse_pane(&raw mut (*ft).m, null_mut(), null_mut());
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        if let Some(wp) = wp
            && cmd_mouse_at(wp.as_ptr(), &raw mut (*ft).m, &mut x, &mut y, 0) == 0
        {
            return format!("{y}").into();
        }
        if !(*ft).c_ptr().is_null()
            && (*(*ft).c_ptr())
                .tty
                .flags
                .intersects(tty_flags::TTY_STARTED)
        {
            if (*ft).m.statusat == 0 && (*ft).m.y < (*ft).m.statuslines {
                return format!("{}", (*ft).m.y).into();
            }
            if (*ft).m.statusat > 0 && (*ft).m.y >= (*ft).m.statusat as u32 {
                return format!("{}", (*ft).m.y - (*ft).m.statusat as u32).into();
            }
        }
        format_table_type::None
    }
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
pub unsafe fn format_cb_synchronized_output_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).base.mode.intersects(mode_flag::MODE_SYNC) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_private_modes`: the DEC private modes that are on, in table order.
pub unsafe fn format_cb_pane_private_modes(ft: *mut format_tree) -> format_table_type {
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

    unsafe {
        if (*ft).wp_ptr().is_null() {
            return format_table_type::None;
        }
        let mode = (*(*ft).wp_ptr()).base.mode;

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
    }
}

/// Callback for `pane_active`.
pub unsafe fn format_cb_pane_active(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*ft).wp_ptr() == (*(*(*ft).wp_ptr()).window).active {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_agent_session` (retmux only): the session ID that the agent of the pane
/// reported, empty when there is none.
pub unsafe fn format_cb_pane_agent_session(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return agent_session(PaneId((*(*ft).wp_ptr()).id))
                .map_or_else(String::new, |(_, id)| {
                    String::from_utf8_lossy(&id).into_owned()
                })
                .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_agent_state` (retmux only): empty when the pane is not an agent.
pub unsafe fn format_cb_pane_agent_state(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return agent_state(PaneId((*(*ft).wp_ptr()).id))
                .map_or("", AgentState::as_str)
                .into();
        }
        format_table_type::None
    }
}

/// Callback for `window_agent_state` (retmux only): the most urgent state of the agents of the
/// window, empty when it has no agent.
pub unsafe fn format_cb_window_agent_state(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return window_agent_state((*ft).w_ptr())
                .map_or("", AgentState::as_str)
                .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_at_left`.
pub unsafe fn format_cb_pane_at_left(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).xoff == 0 {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_at_right`.
pub unsafe fn format_cb_pane_at_right(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).xoff as i64 + (*(*ft).wp_ptr()).sx as i64
                == (*(*(*ft).wp_ptr()).window).sx as i64
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_bottom`.
pub unsafe fn format_cb_pane_bottom(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!(
                "{}",
                (*(*ft).wp_ptr()).yoff + (*(*ft).wp_ptr()).sy as i32 - 1
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_dead`.
pub unsafe fn format_cb_pane_dead(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if !wp.is_null() {
            if (*wp).fd == -1 && (*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_dead_signal`.
pub unsafe fn format_cb_pane_dead_signal(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if !wp.is_null() {
            if (*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY)
                && WIFSIGNALED((*wp).status)
            {
                return format!("{}", WTERMSIG((*wp).status)).into();
            }
            return format_table_type::None;
        }
        format_table_type::None
    }
}

/// Callback for `pane_dead_status`.
pub unsafe fn format_cb_pane_dead_status(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if !wp.is_null() {
            if (*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY)
                && WIFEXITED((*wp).status)
            {
                return format!("{}", WEXITSTATUS((*wp).status)).into();
            }
            return format_table_type::None;
        }
        format_table_type::None
    }
}

/// Callback for `pane_dead_time`.
pub unsafe fn format_cb_pane_dead_time(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if !wp.is_null() && (*wp).flags.intersects(window_pane_flags::PANE_STATUSDRAWN) {
            return format_table_type::Time((*wp).dead_time);
        }
        format_table_type::None
    }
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
pub unsafe fn format_cb_pane_last_output_time(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        format_pane_time((*wp).last_output_time)
    }
}

/// Callback for `pane_output_generation`.
pub unsafe fn format_cb_pane_output_generation(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        format!("{}", (*wp).output_generation).into()
    }
}

/// Callback for `pane_last_prompt_time`.
pub unsafe fn format_cb_pane_last_prompt_time(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        format_pane_time((*wp).last_prompt_time)
    }
}

/// Callback for `pane_command_start_time`.
pub unsafe fn format_cb_pane_command_start_time(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        format_pane_time((*wp).cmd_start_time)
    }
}

/// Callback for `pane_command_end_time`.
pub unsafe fn format_cb_pane_command_end_time(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        format_pane_time((*wp).cmd_end_time)
    }
}

/// Callback for `pane_command_running`.
pub unsafe fn format_cb_pane_command_running(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if !wp.is_null() {
            return format!(
                "{}",
                (*wp).flags.intersects(window_pane_flags::PANE_CMDRUNNING) as i32
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_command_duration`.
pub unsafe fn format_cb_pane_command_duration(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() || (*wp).cmd_start_time == 0 {
            return format_table_type::None;
        }
        let mut end = if (*wp).flags.intersects(window_pane_flags::PANE_CMDRUNNING) {
            libc::time(null_mut())
        } else {
            (*wp).cmd_end_time
        };
        if end < (*wp).cmd_start_time {
            end = (*wp).cmd_start_time;
        }
        // end >= start, and both are positive times: no overflow
        format!("{}", end - (*wp).cmd_start_time).into()
    }
}

/// Callback for `pane_command_status`.
pub unsafe fn format_cb_pane_command_status(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if !wp.is_null() && (*wp).cmd_status != -1 {
            return format!("{}", (*wp).cmd_status).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_format`.
pub fn format_cb_pane_format(ft: &format_tree) -> format_table_type {
    format_flag(ft.type_ == format_type::FORMAT_TYPE_PANE)
}

/// Callback for `pane_height`.
pub unsafe fn format_cb_pane_height(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).sy).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_id`.
pub unsafe fn format_cb_pane_id(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("%{}", (*(*ft).wp_ptr()).id).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_index`.
pub unsafe fn format_cb_pane_index(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let mut idx: u32 = 0;
        if !(*ft).wp_ptr().is_null() && window_pane_index((*ft).wp_ptr(), &mut idx) == 0 {
            return format!("{idx}").into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_input_off`.
pub unsafe fn format_cb_pane_input_off(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .flags
                .intersects(window_pane_flags::PANE_INPUTOFF)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_unseen_changes`.
pub unsafe fn format_cb_pane_unseen_changes(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr())
                .flags
                .intersects(window_pane_flags::PANE_UNSEENCHANGES)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_key_mode`.
pub unsafe fn format_cb_pane_key_mode(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() && !(*(*ft).wp_ptr()).screen.is_null() {
            match (*(*(*ft).wp_ptr()).screen).mode & EXTENDED_KEY_MODES {
                mode_flag::MODE_KEYS_EXTENDED => return "Ext 1".into(),
                mode_flag::MODE_KEYS_EXTENDED_2 => {
                    return "Ext 2".into();
                }
                _ => return "VT10x".into(),
            }
        }
        format_table_type::None
    }
}

/// Callback for `pane_last`.
pub unsafe fn format_cb_pane_last(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*ft).wp_ptr() == window_last_pane_first((*(*ft).wp_ptr()).window) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_left`.
pub unsafe fn format_cb_pane_left(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).xoff).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_marked`.
pub unsafe fn format_cb_pane_marked(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if server_check_marked() && marked_wp() == (*ft).wp_ptr() {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_marked_set`.
pub unsafe fn format_cb_pane_marked_set(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if server_check_marked() {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_mode`.
pub unsafe fn format_cb_pane_mode(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if let Some(name) = window_pane_mode_name((*ft).wp_ptr()) {
                return name.into();
            }
            return format_table_type::None;
        }
        format_table_type::None
    }
}

/// Callback for `pane_path`.
pub unsafe fn format_cb_pane_path(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            let Some(path) = (*(*ft).wp_ptr()).base.path() else {
                return "".into();
            };
            return format!("{}", String::from_utf8_lossy(path)).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_pb_progress`.
pub unsafe fn format_cb_pane_pb_progress(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.progress_bar.progress).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_pb_state`.
pub unsafe fn format_cb_pane_pb_state(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return match (*(*ft).wp_ptr()).base.progress_bar.state {
                progress_bar_state::PROGRESS_BAR_HIDDEN => "hidden",
                progress_bar_state::PROGRESS_BAR_NORMAL => "normal",
                progress_bar_state::PROGRESS_BAR_ERROR => "error",
                progress_bar_state::PROGRESS_BAR_INDETERMINATE => "indeterminate",
                progress_bar_state::PROGRESS_BAR_PAUSED => "paused",
            }
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_pid`.
pub unsafe fn format_cb_pane_pid(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() && (*(*ft).wp_ptr()).fd != -1 {
            return format!("{}", (*(*ft).wp_ptr()).pid as i64).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_pipe`.
pub unsafe fn format_cb_pane_pipe(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).pipe_fd != -1 {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_pipe_pid`.
pub unsafe fn format_cb_pane_pipe_pid(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() && (*(*ft).wp_ptr()).pipe_fd != -1 {
            return format!("{}", (*(*ft).wp_ptr()).pipe_pid as i64).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_right`.
pub unsafe fn format_cb_pane_right(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!(
                "{}",
                (*(*ft).wp_ptr()).xoff + (*(*ft).wp_ptr()).sx as i32 - 1
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_search_string`.
pub unsafe fn format_cb_pane_search_string(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            let searchstr = (*(*ft).wp_ptr()).searchstr_ptr();
            if searchstr.is_null() {
                return "".into();
            }
            return format!("{}", _s(searchstr)).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_synchronized`.
pub unsafe fn format_cb_pane_synchronized(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if options_get_number___::<i64>(&*(*(*ft).wp_ptr()).options_ptr(), "synchronize-panes")
                != 0
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_title`.
pub unsafe fn format_cb_pane_title(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!(
                "{}",
                String::from_utf8_lossy((*(*ft).wp_ptr()).base.title())
            )
            .into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_top`.
pub unsafe fn format_cb_pane_top(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).yoff).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_tty`.
pub unsafe fn format_cb_pane_tty(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", _s((*(*ft).wp_ptr()).tty.as_ptr())).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_unzoomed_height`.
pub unsafe fn format_cb_pane_unzoomed_height(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }
        let w = (*wp).window;
        let wpid = pane_id_of(wp);

        let Some((cw, lc, saved)) = layout_pane_unzoomed_cell(wpid) else {
            return format_table_type::None;
        };
        let (Some(g), Some(flags)) = (layout_cell_geometry(cw, lc), layout_cell_flags(cw, lc))
        else {
            return format_table_type::None;
        };
        let mut sy = g.sy;
        let floating = flags & LAYOUT_CELL_FLOATING != 0;

        let root = layout_unzoomed_root(cw);
        let status = if saved && !floating {
            window_get_pane_status(w)
        } else {
            window_pane_get_pane_status(wp)
        };
        let status: pane_status = pane_status::try_from(status).unwrap();
        if !floating
            && root.is_some()
            && layout_add_horizontal_border(cw, root, lc, status)
            && sy > 1
        {
            sy -= 1;
        }

        format!("{sy}").into()
    }
}

/// Callback for `pane_unzoomed_width`.
pub unsafe fn format_cb_pane_unzoomed_width(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();
        if wp.is_null() {
            return format_table_type::None;
        }

        let Some((cw, lc, saved)) = layout_pane_unzoomed_cell(pane_id_of(wp)) else {
            return format_table_type::None;
        };
        let Some(g) = layout_cell_geometry(cw, lc) else {
            return format_table_type::None;
        };
        let mut sx = g.sx;

        if (saved
            && !SCREEN_IS_ALTERNATE(&raw mut (*wp).base)
            && (*(*wp).window).sb == PANE_SCROLLBARS_ALWAYS)
            || (!saved && window_pane_scrollbar_reserve(wp))
        {
            let sb_w = (*wp).scrollbar_style.width.max(1);
            let sb_pad = (*wp).scrollbar_style.pad.max(0);
            if i64::from(sx) - i64::from(sb_w) - i64::from(sb_pad) < i64::from(PANE_MINIMUM) {
                sx = PANE_MINIMUM;
            } else {
                sx -= (sb_w + sb_pad) as u32;
            }
        }

        format!("{sx}").into()
    }
}

/// Callback for `pane_width`.
pub unsafe fn format_cb_pane_width(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).sx).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_x`.
pub unsafe fn format_cb_pane_x(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).xoff).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_y`.
pub unsafe fn format_cb_pane_y(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).yoff).into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_z`.
pub unsafe fn format_cb_pane_z(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let mut idx = 0;

        if !(*ft).wp_ptr().is_null() && window_pane_zindex((*ft).wp_ptr(), &raw mut idx) == 0 {
            return format!("{idx}").into();
        }
        format_table_type::None
    }
}

/// Callback for `pane_zoomed_flag`.
pub unsafe fn format_cb_pane_zoomed_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = (*ft).wp_ptr();

        if !wp.is_null() {
            if (*wp).flags.intersects(window_pane_flags::PANE_ZOOMED) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `scroll_region_lower`.
pub unsafe fn format_cb_scroll_region_lower(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.rlower).into();
        }
        format_table_type::None
    }
}

/// Callback for `scroll_region_upper`.
pub unsafe fn format_cb_scroll_region_upper(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            return format!("{}", (*(*ft).wp_ptr()).base.rupper).into();
        }
        format_table_type::None
    }
}

/// Callback for `server_sessions`.
pub fn format_cb_server_sessions(_ft: &format_tree) -> format_table_type {
    let n: u32 = with_state(|s| s.sessions.count_live()) as u32;
    format!("{n}").into()
}

/// Callback for `session_active`.
pub unsafe fn format_cb_session_active(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).s_ptr().is_null() || (*ft).c_ptr().is_null() {
            return format_table_type::None;
        }
        if (*(*ft).c_ptr()).session == (*ft).s_ptr() {
            return "1".into();
        }
        "0".into()
    }
}

/// Is any window of the session of `ft` flagged with `flag`? (None without a session.)
unsafe fn format_session_alert_flag(
    ft: *mut format_tree,
    flag: winlink_flags,
) -> format_table_type {
    unsafe {
        if (*ft).s_ptr().is_null() {
            return format_table_type::None;
        }
        if session_winlinks((*ft).s_ptr()).any(|wl| (*wl.as_ptr()).flags.intersects(flag)) {
            return "1".into();
        }
        "0".into()
    }
}

/// Callback for `session_activity_flag`.
pub unsafe fn format_cb_session_activity_flag(ft: *mut format_tree) -> format_table_type {
    unsafe { format_session_alert_flag(ft, winlink_flags::WINLINK_ACTIVITY) }
}

/// Callback for `session_bell_flag`.
pub unsafe fn format_cb_session_bell_flag(ft: *mut format_tree) -> format_table_type {
    unsafe { format_session_alert_flag(ft, winlink_flags::WINLINK_BELL) }
}

/// Callback for `session_silence_flag`.
pub unsafe fn format_cb_session_silence_flag(ft: *mut format_tree) -> format_table_type {
    unsafe { format_session_alert_flag(ft, winlink_flags::WINLINK_SILENCE) }
}

/// Callback for `session_attached`.
pub unsafe fn format_cb_session_attached(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format!("{}", (*(*ft).s_ptr()).attached).into();
        }
        format_table_type::None
    }
}

/// Callback for `session_format`.
pub fn format_cb_session_format(ft: &format_tree) -> format_table_type {
    format_flag(ft.type_ == format_type::FORMAT_TYPE_SESSION)
}

/// Callback for `session_group`.
pub unsafe fn format_cb_session_group(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            let sg = session_group_contains((*ft).s_ptr());
            if !sg.is_null() {
                return format!("{}", (*sg).name).into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `session_group_attached`.
pub unsafe fn format_cb_session_group_attached(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            let sg = session_group_contains((*ft).s_ptr());
            if !sg.is_null() {
                return format!("{}", session_group_attached_count(sg)).into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `session_group_many_attached`.
pub unsafe fn format_cb_session_group_many_attached(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            let sg = session_group_contains((*ft).s_ptr());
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
pub unsafe fn format_cb_session_group_size(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            let sg = session_group_contains((*ft).s_ptr());
            if !sg.is_null() {
                return format!("{}", session_group_count(sg)).into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `session_grouped`.
pub unsafe fn format_cb_session_grouped(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            if !session_group_contains((*ft).s_ptr()).is_null() {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `session_id`.
pub unsafe fn format_cb_session_id(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format!("${}", (*(*ft).s_ptr()).id).into();
        }
        format_table_type::None
    }
}

/// Callback for `session_many_attached`.
pub unsafe fn format_cb_session_many_attached(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            if (*(*ft).s_ptr()).attached > 1 {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `session_marked`.
pub unsafe fn format_cb_session_marked(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            if server_check_marked() && marked_s() == (*ft).s_ptr() {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `session_name`.
pub unsafe fn format_cb_session_name(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format!("{}", (*(*ft).s_ptr()).name).into();
        }
        format_table_type::None
    }
}

/// Callback for `session_path`.
pub unsafe fn format_cb_session_path(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format_table_type::Bytes(
                (*(*ft).s_ptr())
                    .cwd
                    .as_ref()
                    .map_or_else(Vec::new, |c| c.to_bytes().to_vec()),
            );
        }
        format_table_type::None
    }
}

/// Callback for `session_windows`.
pub unsafe fn format_cb_session_windows(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format!("{}", winlink_count(&raw mut (*(*ft).s_ptr()).windows)).into();
        }
        format_table_type::None
    }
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
pub unsafe fn format_cb_active_window_index(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format!("{}", (*(*(*ft).s_ptr()).curw).idx).into();
        }
        format_table_type::None
    }
}

/// Callback for `last_window_index`.
pub unsafe fn format_cb_last_window_index(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            let wl = session_winlink_last((*ft).s_ptr());
            return format!("{}", (*wl).idx).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_active`.
pub unsafe fn format_cb_window_active(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*ft).wl_ptr() == (*(*(*ft).wl_ptr()).session).curw {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_activity_flag`.
pub unsafe fn format_cb_window_activity_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*(*ft).wl_ptr())
                .flags
                .intersects(winlink_flags::WINLINK_ACTIVITY)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_bell_flag`.
pub unsafe fn format_cb_window_bell_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*(*ft).wl_ptr())
                .flags
                .intersects(winlink_flags::WINLINK_BELL)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_bigger`.
pub unsafe fn format_cb_window_bigger(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            let mut ox: u32 = 0;
            let mut oy: u32 = 0;
            let mut sx: u32 = 0;
            let mut sy: u32 = 0;
            if tty_window_offset(
                &raw mut (*(*ft).c_ptr()).tty,
                &mut ox,
                &mut oy,
                &mut sx,
                &mut sy,
            ) != 0
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_cell_height`.
pub unsafe fn format_cb_window_cell_height(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("{}", (*(*ft).w_ptr()).ypixel).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_cell_width`.
pub unsafe fn format_cb_window_cell_width(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("{}", (*(*ft).w_ptr()).xpixel).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_end_flag`.
pub unsafe fn format_cb_window_end_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*ft).wl_ptr() == session_winlink_last((*(*ft).wl_ptr()).session) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_flags`.
pub unsafe fn format_cb_window_flags(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            return window_printable_flags((*ft).wl_ptr(), 1).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_format`.
pub fn format_cb_window_format(ft: &format_tree) -> format_table_type {
    format_flag(ft.type_ == format_type::FORMAT_TYPE_WINDOW)
}

/// Callback for `window_height`.
pub unsafe fn format_cb_window_height(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("{}", (*(*ft).w_ptr()).sy).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_id`.
pub unsafe fn format_cb_window_id(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("@{}", (*(*ft).w_ptr()).id).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_index`.
pub unsafe fn format_cb_window_index(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            return format!("{}", (*(*ft).wl_ptr()).idx).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_last_flag`.
pub unsafe fn format_cb_window_last_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*ft).wl_ptr() == session_lastw_first((*(*ft).wl_ptr()).session) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_linked`.
pub unsafe fn format_cb_window_linked(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            // Do not use the window reference count: it is also held by notifications.
            let mut found = false;
            for s in all_sessions().map(NonNull::as_ptr) {
                for wl in session_winlinks(s).map(NonNull::as_ptr) {
                    if (*wl).window == (*(*ft).wl_ptr()).window {
                        if found {
                            return "1".into();
                        }
                        found = true;
                    }
                }
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_linked_sessions`.
pub unsafe fn format_cb_window_linked_sessions(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if (*ft).wl_ptr().is_null() {
            return format_table_type::None;
        }
        let w = (*(*ft).wl_ptr()).window;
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
pub unsafe fn format_cb_window_marked_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if server_check_marked() && marked_wl() == (*ft).wl_ptr() {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_modal_pane`.
pub unsafe fn format_cb_window_modal_pane(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() && !(*(*ft).w_ptr()).modal.is_null() {
            return format!("%{}", (*(*(*ft).w_ptr()).modal).id).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_name`.
pub unsafe fn format_cb_window_name(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("{}", _s((*(*ft).w_ptr()).name_ptr())).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_offset_x`.
pub unsafe fn format_cb_window_offset_x(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            let mut ox: u32 = 0;
            let mut oy: u32 = 0;
            let mut sx: u32 = 0;
            let mut sy: u32 = 0;
            if tty_window_offset(
                &raw mut (*(*ft).c_ptr()).tty,
                &mut ox,
                &mut oy,
                &mut sx,
                &mut sy,
            ) != 0
            {
                return format!("{ox}").into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `window_offset_y`.
pub unsafe fn format_cb_window_offset_y(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            let mut ox: u32 = 0;
            let mut oy: u32 = 0;
            let mut sx: u32 = 0;
            let mut sy: u32 = 0;
            if tty_window_offset(
                &raw mut (*(*ft).c_ptr()).tty,
                &mut ox,
                &mut oy,
                &mut sx,
                &mut sy,
            ) != 0
            {
                return format!("{oy}").into();
            }
        }
        format_table_type::None
    }
}

/// Callback for `window_panes`.
pub unsafe fn format_cb_window_panes(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("{}", window_count_panes((*ft).w_ptr(), true)).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_raw_flags`.
pub unsafe fn format_cb_window_raw_flags(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            return window_printable_flags((*ft).wl_ptr(), 0).into();
        }
        format_table_type::None
    }
}

/// Callback for `window_silence_flag`.
pub unsafe fn format_cb_window_silence_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*(*ft).wl_ptr())
                .flags
                .intersects(winlink_flags::WINLINK_SILENCE)
            {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_start_flag`.
pub unsafe fn format_cb_window_start_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wl_ptr().is_null() {
            if (*ft).wl_ptr() == session_winlink_first((*(*ft).wl_ptr()).session) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `window_width`.
pub unsafe fn format_cb_window_width(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format!("{}", (*(*ft).w_ptr()).sx).into();
        }
        format_table_type::None
    }
}

/// The manual size of the window, as text; empty if window-size is not manual.
unsafe fn format_window_manual_size(
    ft: *mut format_tree,
    size: fn(*mut window) -> u32,
) -> format_table_type {
    unsafe {
        let w = (*ft).w_ptr();
        if w.is_null() {
            return format_table_type::None;
        }
        if options_get_number_((*w).options_ptr(), "window-size")
            != window_size_option::WINDOW_SIZE_MANUAL as i64
        {
            return "".into();
        }
        size(w).to_string().into()
    }
}

/// Callback for `window_manual_height`.
pub unsafe fn format_cb_window_manual_height(ft: *mut format_tree) -> format_table_type {
    // SAFETY: the window is valid while the format tree has it.
    unsafe { format_window_manual_size(ft, |w| (*w).manual_sy) }
}

/// Callback for `window_manual_width`.
pub unsafe fn format_cb_window_manual_width(ft: *mut format_tree) -> format_table_type {
    // SAFETY: the window is valid while the format tree has it.
    unsafe { format_window_manual_size(ft, |w| (*w).manual_sx) }
}

/// Callback for `window_zoomed_flag`.
pub unsafe fn format_cb_window_zoomed_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            if (*(*ft).w_ptr()).flags.intersects(window_flag::ZOOMED) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `wrap_flag`.
pub unsafe fn format_cb_wrap_flag(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).wp_ptr().is_null() {
            if (*(*ft).wp_ptr()).base.mode.intersects(mode_flag::MODE_WRAP) {
                return "1".into();
            }
            return "0".into();
        }
        format_table_type::None
    }
}

/// Callback for `buffer_created`.
pub unsafe fn format_cb_buffer_created(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if let Some(pb) = NonNull::new((*ft).pb_ptr()) {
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
pub unsafe fn format_cb_client_activity(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format_table_type::Time((*(*ft).c_ptr()).activity_time);
        }
        format_table_type::None
    }
}

/// Callback for `client_created`.
pub unsafe fn format_cb_client_created(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).c_ptr().is_null() {
            return format_table_type::Time((*(*ft).c_ptr()).creation_time);
        }
        format_table_type::None
    }
}

/// Callback for `session_activity`.
pub unsafe fn format_cb_session_activity(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format_table_type::Time((*(*ft).s_ptr()).activity_time);
        }
        format_table_type::None
    }
}

/// Callback for `session_created`.
pub unsafe fn format_cb_session_created(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format_table_type::Time((*(*ft).s_ptr()).creation_time);
        }
        format_table_type::None
    }
}

/// Callback for `session_last_attached`.
pub unsafe fn format_cb_session_last_attached(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).s_ptr().is_null() {
            return format_table_type::Time((*(*ft).s_ptr()).last_attached_time);
        }
        format_table_type::None
    }
}

/// Callback for `start_time`.
pub fn format_cb_start_time(_ft: &format_tree) -> format_table_type {
    format_table_type::Time(start_time())
}

/// Callback for `window_activity`.
pub unsafe fn format_cb_window_activity(ft: *mut format_tree) -> format_table_type {
    unsafe {
        if !(*ft).w_ptr().is_null() {
            return format_table_type::Time((*(*ft).w_ptr()).activity_time);
        }
        format_table_type::None
    }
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
        // SAFETY: getuid has no precondition. getpwuid gives null or a record that stays valid
        // until the next call of a getpw function, and the name in it is read before that.
        let name = unsafe {
            NonNull::new(getpwuid(getuid()))
                .map(|pw| cstr_to_str((*pw.as_ptr()).pw_name.cast()).into_owned())
        };
        if let Some(name) = name {
            let _ = CACHED.set(name);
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

    /// The value as a C string for the format tree. A time has no text.
    fn into_c_string(self) -> *mut u8 {
        match self {
            format_table_type::None => CString::default().into_raw().cast(),
            format_table_type::String(cow) => {
                CString::new(cow.into_owned()).unwrap().into_raw().cast()
            }
            // SAFETY: the pointer and the length are those of the vector, which lives for the call.
            format_table_type::Bytes(bytes) => unsafe {
                xstrndup(bytes.as_ptr(), bytes.len()).as_ptr()
            },
            format_table_type::Time(_timeval) => unreachable!("unreachable?"),
        }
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
    /// An entry with a raw function.
    pub const fn new(key: &'static str, cb: format_cb) -> Self {
        Self {
            key,
            cb: FormatCb::Raw(cb),
        }
    }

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
    format_table_entry::new("active_window_index", format_cb_active_window_index),
    format_table_entry::new("alternate_on", format_cb_alternate_on),
    format_table_entry::new("alternate_saved_x", format_cb_alternate_saved_x),
    format_table_entry::new("alternate_saved_y", format_cb_alternate_saved_y),
    format_table_entry::new("bracket_paste_flag", format_cb_bracket_paste_flag),
    format_table_entry::new("buffer_created", format_cb_buffer_created),
    format_table_entry::new("buffer_full", format_cb_buffer_full),
    format_table_entry::safe("buffer_mode_format", format_cb_buffer_mode_format),
    format_table_entry::new("buffer_name", format_cb_buffer_name),
    format_table_entry::new("buffer_sample", format_cb_buffer_sample),
    format_table_entry::new("buffer_size", format_cb_buffer_size),
    format_table_entry::new("client_activity", format_cb_client_activity),
    format_table_entry::new("client_cell_height", format_cb_client_cell_height),
    format_table_entry::new("client_cell_width", format_cb_client_cell_width),
    format_table_entry::new("client_colours", format_cb_client_colours),
    format_table_entry::new("client_control_mode", format_cb_client_control_mode),
    format_table_entry::new("client_created", format_cb_client_created),
    format_table_entry::new("client_discarded", format_cb_client_discarded),
    format_table_entry::new("client_flags", format_cb_client_flags),
    format_table_entry::new("client_height", format_cb_client_height),
    format_table_entry::new("client_key_table", format_cb_client_key_table),
    format_table_entry::new("client_last_session", format_cb_client_last_session),
    format_table_entry::safe("client_mode_format", format_cb_client_mode_format),
    format_table_entry::new("client_name", format_cb_client_name),
    format_table_entry::new("client_pid", format_cb_client_pid),
    format_table_entry::new("client_prefix", format_cb_client_prefix),
    format_table_entry::new("client_readonly", format_cb_client_readonly),
    format_table_entry::new("client_session", format_cb_client_session),
    format_table_entry::new("client_termfeatures", format_cb_client_termfeatures),
    format_table_entry::new("client_termname", format_cb_client_termname),
    format_table_entry::new("client_termtype", format_cb_client_termtype),
    format_table_entry::new("client_theme", format_cb_client_theme),
    format_table_entry::new("client_tty", format_cb_client_tty),
    format_table_entry::new("client_uid", format_cb_client_uid),
    format_table_entry::new("client_user", format_cb_client_user),
    format_table_entry::new("client_utf8", format_cb_client_utf8),
    format_table_entry::new("client_width", format_cb_client_width),
    format_table_entry::new("client_written", format_cb_client_written),
    format_table_entry::safe("config_files", format_cb_config_files),
    format_table_entry::new("cursor_blinking", format_cb_cursor_blinking),
    format_table_entry::new("cursor_character", format_cb_cursor_character),
    format_table_entry::new("cursor_colour", format_cb_cursor_colour),
    format_table_entry::new("cursor_flag", format_cb_cursor_flag),
    format_table_entry::new("cursor_shape", format_cb_cursor_shape),
    format_table_entry::new("cursor_very_visible", format_cb_cursor_very_visible),
    format_table_entry::new("cursor_x", format_cb_cursor_x),
    format_table_entry::new("cursor_y", format_cb_cursor_y),
    format_table_entry::new("history_added", format_cb_history_added),
    format_table_entry::new("history_all_bytes", format_cb_history_all_bytes),
    format_table_entry::new("history_bytes", format_cb_history_bytes),
    format_table_entry::new("history_collected", format_cb_history_collected),
    format_table_entry::new("history_generation", format_cb_history_generation),
    format_table_entry::new("history_limit", format_cb_history_limit),
    format_table_entry::new("history_size", format_cb_history_size),
    format_table_entry::safe("host", format_cb_host),
    format_table_entry::safe("host_short", format_cb_host_short),
    format_table_entry::new("insert_flag", format_cb_insert_flag),
    format_table_entry::new("keypad_cursor_flag", format_cb_keypad_cursor_flag),
    format_table_entry::new("keypad_flag", format_cb_keypad_flag),
    format_table_entry::new("last_window_index", format_cb_last_window_index),
    format_table_entry::new("mouse_all_flag", format_cb_mouse_all_flag),
    format_table_entry::new("mouse_any_flag", format_cb_mouse_any_flag),
    format_table_entry::new("mouse_button_flag", format_cb_mouse_button_flag),
    format_table_entry::new("mouse_hyperlink", format_cb_mouse_hyperlink),
    format_table_entry::new("mouse_line", format_cb_mouse_line),
    format_table_entry::new("mouse_pane", format_cb_mouse_pane),
    format_table_entry::new("mouse_sgr_flag", format_cb_mouse_sgr_flag),
    format_table_entry::new("mouse_standard_flag", format_cb_mouse_standard_flag),
    format_table_entry::new("mouse_status_line", format_cb_mouse_status_line),
    format_table_entry::new("mouse_status_range", format_cb_mouse_status_range),
    format_table_entry::new("mouse_utf8_flag", format_cb_mouse_utf8_flag),
    format_table_entry::new("mouse_word", format_cb_mouse_word),
    format_table_entry::new("mouse_x", format_cb_mouse_x),
    format_table_entry::new("mouse_y", format_cb_mouse_y),
    format_table_entry::safe("next_session_id", format_cb_next_session_id),
    format_table_entry::safe("origin_flag", format_cb_origin_flag),
    format_table_entry::new("pane_active", format_cb_pane_active),
    format_table_entry::new("pane_agent_session", format_cb_pane_agent_session),
    format_table_entry::new("pane_agent_state", format_cb_pane_agent_state),
    format_table_entry::new("pane_at_bottom", format_cb_pane_at_bottom),
    format_table_entry::new("pane_at_left", format_cb_pane_at_left),
    format_table_entry::new("pane_at_right", format_cb_pane_at_right),
    format_table_entry::new("pane_at_top", format_cb_pane_at_top),
    format_table_entry::new("pane_bg", format_cb_pane_bg),
    format_table_entry::new("pane_bottom", format_cb_pane_bottom),
    format_table_entry::new("pane_command_duration", format_cb_pane_command_duration),
    format_table_entry::new("pane_command_end_time", format_cb_pane_command_end_time),
    format_table_entry::new("pane_command_running", format_cb_pane_command_running),
    format_table_entry::new("pane_command_start_time", format_cb_pane_command_start_time),
    format_table_entry::new("pane_command_status", format_cb_pane_command_status),
    format_table_entry::new("pane_current_command", format_cb_current_command),
    format_table_entry::new("pane_current_path", format_cb_current_path),
    format_table_entry::new("pane_dead", format_cb_pane_dead),
    format_table_entry::new("pane_dead_signal", format_cb_pane_dead_signal),
    format_table_entry::new("pane_dead_status", format_cb_pane_dead_status),
    format_table_entry::new("pane_dead_time", format_cb_pane_dead_time),
    format_table_entry::new("pane_fg", format_cb_pane_fg),
    format_table_entry::new("pane_flags", format_cb_pane_flags),
    format_table_entry::new("pane_floating_flag", format_cb_pane_floating_flag),
    format_table_entry::safe("pane_format", format_cb_pane_format),
    format_table_entry::new("pane_height", format_cb_pane_height),
    format_table_entry::new("pane_id", format_cb_pane_id),
    format_table_entry::new("pane_in_mode", format_cb_pane_in_mode),
    format_table_entry::new("pane_index", format_cb_pane_index),
    format_table_entry::new("pane_input_off", format_cb_pane_input_off),
    format_table_entry::new("pane_key_mode", format_cb_pane_key_mode),
    format_table_entry::new("pane_last", format_cb_pane_last),
    format_table_entry::new("pane_last_output_time", format_cb_pane_last_output_time),
    format_table_entry::new("pane_last_prompt_time", format_cb_pane_last_prompt_time),
    format_table_entry::new("pane_left", format_cb_pane_left),
    format_table_entry::new("pane_marked", format_cb_pane_marked),
    format_table_entry::new("pane_marked_set", format_cb_pane_marked_set),
    format_table_entry::new("pane_modal_flag", format_cb_pane_modal_flag),
    format_table_entry::new("pane_mode", format_cb_pane_mode),
    format_table_entry::new("pane_output_generation", format_cb_pane_output_generation),
    format_table_entry::new("pane_path", format_cb_pane_path),
    format_table_entry::new("pane_pb_progress", format_cb_pane_pb_progress),
    format_table_entry::new("pane_pb_state", format_cb_pane_pb_state),
    format_table_entry::new("pane_pid", format_cb_pane_pid),
    format_table_entry::new("pane_pipe", format_cb_pane_pipe),
    format_table_entry::new("pane_pipe_pid", format_cb_pane_pipe_pid),
    format_table_entry::new("pane_private_modes", format_cb_pane_private_modes),
    format_table_entry::new("pane_right", format_cb_pane_right),
    format_table_entry::new("pane_search_string", format_cb_pane_search_string),
    format_table_entry::new("pane_start_command", format_cb_start_command),
    format_table_entry::new("pane_start_command_list", format_cb_start_command_list),
    format_table_entry::new("pane_start_path", format_cb_start_path),
    format_table_entry::new("pane_synchronized", format_cb_pane_synchronized),
    format_table_entry::new("pane_tabs", format_cb_pane_tabs),
    format_table_entry::new("pane_title", format_cb_pane_title),
    format_table_entry::new("pane_top", format_cb_pane_top),
    format_table_entry::new("pane_tty", format_cb_pane_tty),
    format_table_entry::new("pane_unseen_changes", format_cb_pane_unseen_changes),
    format_table_entry::new("pane_unzoomed_height", format_cb_pane_unzoomed_height),
    format_table_entry::new("pane_unzoomed_width", format_cb_pane_unzoomed_width),
    format_table_entry::new("pane_width", format_cb_pane_width),
    format_table_entry::new("pane_x", format_cb_pane_x),
    format_table_entry::new("pane_y", format_cb_pane_y),
    format_table_entry::new("pane_z", format_cb_pane_z),
    format_table_entry::new("pane_zoomed_flag", format_cb_pane_zoomed_flag),
    format_table_entry::safe("pid", format_cb_pid),
    format_table_entry::safe("retmux_version", format_cb_retmux_version),
    format_table_entry::new("scroll_region_lower", format_cb_scroll_region_lower),
    format_table_entry::new("scroll_region_upper", format_cb_scroll_region_upper),
    format_table_entry::safe("server_sessions", format_cb_server_sessions),
    format_table_entry::new("session_active", format_cb_session_active),
    format_table_entry::new("session_activity", format_cb_session_activity),
    format_table_entry::new("session_activity_flag", format_cb_session_activity_flag),
    format_table_entry::new("session_alert", format_cb_session_alert),
    format_table_entry::new("session_alerts", format_cb_session_alerts),
    format_table_entry::new("session_attached", format_cb_session_attached),
    format_table_entry::new("session_attached_list", format_cb_session_attached_list),
    format_table_entry::new("session_bell_flag", format_cb_session_bell_flag),
    format_table_entry::new("session_created", format_cb_session_created),
    format_table_entry::safe("session_format", format_cb_session_format),
    format_table_entry::new("session_group", format_cb_session_group),
    format_table_entry::new("session_group_attached", format_cb_session_group_attached),
    format_table_entry::new(
        "session_group_attached_list",
        format_cb_session_group_attached_list,
    ),
    format_table_entry::new("session_group_list", format_cb_session_group_list),
    format_table_entry::new(
        "session_group_many_attached",
        format_cb_session_group_many_attached,
    ),
    format_table_entry::new("session_group_size", format_cb_session_group_size),
    format_table_entry::new("session_grouped", format_cb_session_grouped),
    format_table_entry::new("session_id", format_cb_session_id),
    format_table_entry::new("session_last_attached", format_cb_session_last_attached),
    format_table_entry::new("session_many_attached", format_cb_session_many_attached),
    format_table_entry::new("session_marked", format_cb_session_marked),
    format_table_entry::new("session_name", format_cb_session_name),
    format_table_entry::new("session_path", format_cb_session_path),
    format_table_entry::new("session_silence_flag", format_cb_session_silence_flag),
    format_table_entry::new("session_stack", format_cb_session_stack),
    format_table_entry::new("session_windows", format_cb_session_windows),
    format_table_entry::safe("sixel_support", format_cb_sixel_support),
    format_table_entry::safe("socket_path", format_cb_socket_path),
    format_table_entry::safe("start_time", format_cb_start_time),
    format_table_entry::new(
        "synchronized_output_flag",
        format_cb_synchronized_output_flag,
    ),
    format_table_entry::safe("tree_mode_format", format_cb_tree_mode_format),
    format_table_entry::safe("uid", format_cb_uid),
    format_table_entry::safe("user", format_cb_user),
    format_table_entry::safe("version", format_cb_version),
    format_table_entry::new("window_active", format_cb_window_active),
    format_table_entry::new("window_active_clients", format_cb_window_active_clients),
    format_table_entry::new(
        "window_active_clients_list",
        format_cb_window_active_clients_list,
    ),
    format_table_entry::new("window_active_sessions", format_cb_window_active_sessions),
    format_table_entry::new(
        "window_active_sessions_list",
        format_cb_window_active_sessions_list,
    ),
    format_table_entry::new("window_activity", format_cb_window_activity),
    format_table_entry::new("window_activity_flag", format_cb_window_activity_flag),
    format_table_entry::new("window_agent_state", format_cb_window_agent_state),
    format_table_entry::new("window_bell_flag", format_cb_window_bell_flag),
    format_table_entry::new("window_bigger", format_cb_window_bigger),
    format_table_entry::new("window_cell_height", format_cb_window_cell_height),
    format_table_entry::new("window_cell_width", format_cb_window_cell_width),
    format_table_entry::new("window_end_flag", format_cb_window_end_flag),
    format_table_entry::new("window_flags", format_cb_window_flags),
    format_table_entry::safe("window_format", format_cb_window_format),
    format_table_entry::new("window_height", format_cb_window_height),
    format_table_entry::new("window_id", format_cb_window_id),
    format_table_entry::new("window_index", format_cb_window_index),
    format_table_entry::new("window_last_flag", format_cb_window_last_flag),
    format_table_entry::new("window_layout", format_cb_window_layout),
    format_table_entry::new("window_linked", format_cb_window_linked),
    format_table_entry::new("window_linked_sessions", format_cb_window_linked_sessions),
    format_table_entry::new(
        "window_linked_sessions_list",
        format_cb_window_linked_sessions_list,
    ),
    format_table_entry::new("window_manual_height", format_cb_window_manual_height),
    format_table_entry::new("window_manual_width", format_cb_window_manual_width),
    format_table_entry::new("window_marked_flag", format_cb_window_marked_flag),
    format_table_entry::new("window_modal_pane", format_cb_window_modal_pane),
    format_table_entry::new("window_name", format_cb_window_name),
    format_table_entry::new("window_offset_x", format_cb_window_offset_x),
    format_table_entry::new("window_offset_y", format_cb_window_offset_y),
    format_table_entry::new("window_panes", format_cb_window_panes),
    format_table_entry::new("window_raw_flags", format_cb_window_raw_flags),
    format_table_entry::new("window_silence_flag", format_cb_window_silence_flag),
    format_table_entry::new("window_stack_index", format_cb_window_stack_index),
    format_table_entry::new("window_start_flag", format_cb_window_start_flag),
    format_table_entry::new("window_visible_layout", format_cb_window_visible_layout),
    format_table_entry::new("window_width", format_cb_window_width),
    format_table_entry::new("window_zoomed_flag", format_cb_window_zoomed_flag),
    format_table_entry::new("wrap_flag", format_cb_wrap_flag),
];

pub unsafe fn format_table_compare(
    key: *const u8,
    entry: *const format_table_entry,
) -> std::cmp::Ordering {
    unsafe { strcmp_(key, (*entry).key) }
}

pub unsafe fn format_table_get(key: *const u8) -> Option<&'static format_table_entry> {
    unsafe {
        match FORMAT_TABLE.binary_search_by(|e| format_table_compare(key, e).reverse()) {
            Ok(idx) => Some(&FORMAT_TABLE[idx]),
            Err(_) => None,
        }
    }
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
            match fte.cb.call(ft) {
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
                    (None, Some(fe_cb)) => format_entry_value(ft, &key, fe_cb.call(ft)),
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
unsafe fn format_entry_value(
    ft: *mut format_tree,
    key: &[u8],
    value: format_table_type,
) -> Vec<u8> {
    unsafe {
        match (*ft).tree.get(key) {
            Some(fe) => {
                // The cell is not in use now, and `set` fails if it has a value.
                _ = fe.value.set(value.into_bytes());
                fe.value.get().cloned().unwrap_or_default()
            }
            None => value.into_bytes(),
        }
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

/// Quote shell special characters in string.
pub unsafe fn format_quote_shell(s: *const u8) -> *mut u8 {
    unsafe {
        let out: *mut u8 = xmalloc(strlen(s) * 2 + 1).as_ptr().cast();
        let mut at = out;
        let mut cp = s;
        while *cp != b'\0' {
            if !strchr(c!("|&;<>(){}$`\\\"'*?[# =%\n\t"), *cp as i32).is_null() {
                *at = b'\\';
                at = at.add(1);
            }
            *at = *cp;
            at = at.add(1);
            cp = cp.add(1);
        }
        *at = b'\0';
        out
    }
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

/// Quote string with POSIX shell single quotes.
pub unsafe fn format_quote_shell_single(s: *const u8) -> *mut u8 {
    unsafe {
        let quoted = quote_shell_single(CStr::from_ptr(s.cast()).to_bytes());
        xstrndup(quoted.as_ptr(), quoted.len()).as_ptr()
    }
}

/// Quote #s in string.
pub unsafe fn format_quote_style(s: *const u8) -> *mut u8 {
    unsafe {
        let out: *mut u8 = xmalloc(strlen(s) * 2 + 1).as_ptr().cast();
        let mut at = out;

        let mut cp = s;
        while *cp != b'\0' {
            if *cp == b'#' {
                *at = b'#';
                at = at.add(1);
            }
            *at = *cp;
            at = at.add(1);
            cp = cp.add(1);
        }
        *at = b'\0';
        out
    }
}

/// Make a prettier time.
pub unsafe fn format_pretty_time(t: time_t, seconds: i32) -> *mut u8 {
    unsafe {
        let mut now: time_t = libc::time(null_mut());
        if now < t {
            now = t;
        }
        let age = now - t;

        let mut now_tm = MaybeUninit::<tm>::uninit();
        let now_tm = now_tm.as_mut_ptr();
        let mut tm = MaybeUninit::<tm>::uninit();
        let tm = tm.as_mut_ptr();

        if localtime_r(&raw const now, now_tm).is_null() || localtime_r(&raw const t, tm).is_null()
        {
            return xstrdup(c!("")).as_ptr();
        }

        // Last 24 hours.
        const SIZEOF_S: usize = 9;
        let mut s = [0u8; 9];
        if age < 24 * 3600 {
            if seconds != 0 {
                strftime(s.as_mut_ptr(), SIZEOF_S, c!("%H:%M:%S"), tm);
            } else {
                strftime(s.as_mut_ptr(), SIZEOF_S, c!("%H:%M"), tm);
            }
            return xstrdup(s.as_ptr()).as_ptr();
        }

        // This month or last 28 days.
        if ((*tm).tm_year == (*now_tm).tm_year && (*tm).tm_mon == (*now_tm).tm_mon)
            || age < 28 * 24 * 3600
        {
            strftime(s.as_mut_ptr(), SIZEOF_S, c!("%a%d"), tm);
            return xstrdup(s.as_ptr()).as_ptr();
        }

        // Last 12 months.
        if ((*tm).tm_year == (*now_tm).tm_year && (*tm).tm_mon < (*now_tm).tm_mon)
            || ((*tm).tm_year == (*now_tm).tm_year - 1 && (*tm).tm_mon > (*now_tm).tm_mon)
        {
            strftime(s.as_mut_ptr(), SIZEOF_S, c!("%d%b"), tm);
            return xstrdup(s.as_ptr()).as_ptr();
        }

        // Older than that.
        strftime(s.as_mut_ptr(), SIZEOF_S, c!("%h%y"), tm);
        xstrdup(s.as_ptr()).as_ptr()
    }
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

/// Make a relative time, null for a time in the future.
fn format_relative_time(t: time_t) -> *mut u8 {
    match format_relative_text(libc::time(null_mut()), t) {
        Some(text) => xstrdup__(&text),
        None => null_mut(),
    }
}

/// Make a time difference in seconds.
fn format_time_difference(t: time_t) -> *mut u8 {
    xstrdup__(&format!("{}", libc::time(null_mut()).wrapping_sub(t)))
}

/// Find a format entry.
fn format_find(
    ft: *mut format_tree,
    key: *const u8,
    modifiers: format_modifiers,
    time_format: *const u8,
) -> *mut u8 {
    unsafe {
        let mut s = MaybeUninit::<[u8; 512]>::uninit();
        let s = s.as_mut_ptr() as *mut u8;

        const SIZEOF_S: usize = 512;
        let mut t: time_t = 0;
        let mut array_key = None;
        let mut found = null_mut();

        'found: {
            // The key is bytes: the name of a user option can have bytes that are not UTF-8.
            let key_bytes = cstr_bytes(key).unwrap_or_default();
            let mut o = options_parse_get(GLOBAL_OPTIONS, key_bytes, &mut array_key, 0);
            if o.is_null() && !(*ft).wp_ptr().is_null() {
                o = options_parse_get(
                    (*(*ft).wp_ptr()).options_ptr(),
                    key_bytes,
                    &mut array_key,
                    0,
                );
            }
            if o.is_null() && !(*ft).w_ptr().is_null() {
                o = options_parse_get((*(*ft).w_ptr()).options_ptr(), key_bytes, &mut array_key, 0);
            }
            if o.is_null() {
                o = options_parse_get(GLOBAL_W_OPTIONS, key_bytes, &mut array_key, 0);
            }
            if o.is_null() && !(*ft).s_ptr().is_null() {
                o = options_parse_get((*(*ft).s_ptr()).options_ptr(), key_bytes, &mut array_key, 0);
            }
            if o.is_null() {
                o = options_parse_get(GLOBAL_S_OPTIONS, key_bytes, &mut array_key, 0);
            }
            if !o.is_null() {
                found = options_to_string(o, array_key.as_deref(), 1);
                break 'found;
            }

            if let Some(fte) = format_table_get(key) {
                match fte.cb.call(ft) {
                    format_table_type::Time(tv) => t = tv.tv_sec,
                    value @ (format_table_type::String(_) | format_table_type::Bytes(_)) => {
                        found = value.into_c_string();
                    }
                    format_table_type::None => found = null_mut(),
                }
                break 'found;
            }

            // The function runs with no borrow of the tree: it can read the tree again.
            let fe = (*ft)
                .tree
                .get(key_bytes)
                .map(|fe| (fe.time, fe.cb, fe.value.get().is_some()));
            if let Some((time, cb, has_value)) = fe {
                if time != 0 {
                    t = time;
                    break 'found;
                }
                if !has_value && let Some(cb) = cb {
                    format_entry_value(ft, key_bytes, cb.call(ft));
                }
                let value = (*ft).tree.get(key_bytes).and_then(|fe| fe.value.get());
                found = xstrdup_bytes(value.map_or(&[][..], Vec::as_slice)).as_ptr();
                break 'found;
            }

            if !modifiers.intersects(format_modifiers::FORMAT_TIMESTRING) {
                let mut envent = null();
                if !(*ft).s_ptr().is_null() {
                    envent = environ_find((*(*ft).s_ptr()).environ, key);
                }
                if envent.is_null() {
                    envent = environ_find(GLOBAL_ENVIRON, key);
                }
                if !envent.is_null()
                    && let Some(value) = (*envent).value()
                {
                    found = xstrdup_bytes(value).as_ptr();
                    break 'found;
                }
            }

            return null_mut();
        }
        // found
        if modifiers.intersects(format_modifiers::FORMAT_TIMESTRING) {
            if t == 0 && !found.is_null() {
                t = strtonum(found, 0, i64::MAX).unwrap_or_default();
                free_(found);
            }
            if t == 0 {
                return null_mut();
            }
            if modifiers.intersects(format_modifiers::FORMAT_RELATIVE) {
                found = format_relative_time(t);
            } else if modifiers.intersects(format_modifiers::FORMAT_DIFFERENCE) {
                found = format_time_difference(t);
            } else if modifiers.intersects(format_modifiers::FORMAT_PRETTY) {
                found = format_pretty_time(t, 0);
            } else {
                if !time_format.is_null() {
                    let mut tm = MaybeUninit::<tm>::uninit();
                    let tm = tm.as_mut_ptr();

                    if localtime_r(&raw const t, tm).is_null() {
                        return null_mut();
                    }
                    strftime(s, SIZEOF_S, time_format, tm);
                } else {
                    if ctime_r(&raw const t, s.cast()).is_null() {
                        return null_mut();
                    }
                    *s.add(strcspn(s, c!("\n"))) = b'\0';
                }
                found = xstrdup(s).as_ptr();
            }
            return found;
        }

        if t != 0 {
            found = format_nul!("{t}");
        } else if found.is_null() {
            return null_mut();
        }
        let mut saved: *mut u8;
        if modifiers.intersects(format_modifiers::FORMAT_BASENAME) {
            saved = found;
            found = xstrdup__(basename(&cstr_to_str(saved)));
            free_(saved);
        }
        if modifiers.intersects(format_modifiers::FORMAT_DIRNAME) {
            saved = found;
            found = xstrdup(libc::dirname(saved.cast()).cast()).as_ptr();
            free_(saved);
        }
        if modifiers.intersects(format_modifiers::FORMAT_QUOTE_SHELL) {
            saved = found;
            found = format_quote_shell(saved);
            free_(saved);
        }
        if modifiers.intersects(format_modifiers::FORMAT_QUOTE_SHELL_SQ) {
            saved = found;
            found = format_quote_shell_single(saved);
            free_(saved);
        }
        if modifiers.intersects(format_modifiers::FORMAT_QUOTE_STYLE) {
            saved = found;
            found = format_quote_style(saved);
            free_(saved);
        }
        if modifiers.intersects(format_modifiers::FORMAT_QUOTE_ARGUMENTS) {
            saved = found;
            found = args_escape(saved);
            free_(saved);
        }
        found
    }
}

/// Unescape escaped characters.
pub unsafe fn format_unescape(es: *mut format_expand_state, mut s: *const u8, n: usize) -> *mut u8 {
    unsafe {
        let end = s.add(n);
        let mut cp = xmalloc(n + 1).as_ptr().cast();
        let out = cp;
        let mut brackets = 0;
        let mut check = 0;
        while s != end {
            if !format_check_time(es, Some(&mut check)) {
                free_(out);
                return xstrdup(c!("")).as_ptr();
            }
            if *s == b'#' && s.add(1) != end && *s.add(1) == b'{' {
                brackets += 1;
            }
            // strchr also matches the NUL, so the end of the text is tested first.
            if brackets == 0
                && *s == b'#'
                && s.add(1) != end
                && !strchr(c!(",#{}:"), *s.add(1) as i32).is_null()
            {
                s = s.add(1);
                *cp = *s;
                cp = cp.add(1);
                s = s.add(1);
                continue;
            }
            if *s == b'}' {
                brackets -= 1;
            }
            *cp = *s;
            cp = cp.add(1);
            s = s.add(1);
        }
        *cp = b'\0';
        out
    }
}

/// Remove escaped characters.
pub unsafe fn format_strip(es: *mut format_expand_state, mut s: *const u8) -> *mut u8 {
    unsafe {
        let out = xmalloc(strlen(s) + 1).as_ptr().cast();
        let mut cp = out;
        let mut brackets = 0;
        let mut check = 0;

        while *s != b'\0' {
            if !format_check_time(es, Some(&mut check)) {
                free_(out);
                return xstrdup(c!("")).as_ptr();
            }
            if *s == b'#' && *s.add(1) == b'{' {
                brackets += 1;
            }
            if *s == b'#' && !strchr(c!(",#{}:"), *s.add(1) as i32).is_null() {
                if brackets != 0 {
                    *cp = *s;
                    cp = cp.add(1);
                }
                s = s.add(1);
                continue;
            }
            if *s == b'}' {
                brackets -= 1;
            }
            *cp = *s;
            cp = cp.add(1);
            s = s.add(1);
        }
        *cp = b'\0';
        out
    }
}

/// Skip until end, giving up (NULL) if es is not NULL and the format has run out of time.
unsafe fn format_skip1(
    es: *mut format_expand_state,
    mut s: *const u8,
    end: *const u8,
) -> *const u8 {
    unsafe {
        let mut brackets = 0;
        let mut check = 0;

        if !es.is_null() && !format_check_time(es, None) {
            return null_mut();
        }

        while *s != b'\0' {
            if !es.is_null() && !format_check_time(es, Some(&mut check)) {
                return null_mut();
            }
            if *s == b'#' && *s.add(1) == b'{' {
                brackets += 1;
            }
            if *s == b'#' && *s.add(1) != b'\0' && !strchr(c!(",#{}:"), *s.add(1) as i32).is_null()
            {
                s = s.add(2);
                continue;
            }
            if *s == b'}' {
                brackets -= 1;
            }
            if !strchr(end, *s as i32).is_null() && brackets == 0 {
                break;
            }
            s = s.add(1);
        }
        if *s == b'\0' {
            return null_mut();
        }
        s
    }
}

/// The position of the first byte of `end` in `s` that is not inside `#{...}` and not escaped
/// with `#` (before one of `,#{}:`). None if there is none before the end of `s`, or its first NUL.
pub fn format_skip_bytes(s: &[u8], end: &[u8]) -> Option<usize> {
    let s = until_nul(s);
    let end = until_nul(end);
    let mut brackets = 0;
    let mut i = 0;
    while let Some(&c) = s.get(i) {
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

/// Return left and right alternatives separated by commas.
pub unsafe fn format_choose(
    es: *mut format_expand_state,
    s: *const u8,
    left: *mut *mut u8,
    right: *mut *mut u8,
    expand: c_int,
) -> c_int {
    unsafe {
        let cp: *const u8 = format_skip1(es, s, c!(","));
        if cp.is_null() {
            return -1;
        }
        let left0 = xstrndup(s, cp.offset_from(s) as usize).as_ptr();
        let right0 = xstrdup(cp.add(1)).as_ptr();

        if expand != 0 {
            *left = format_expand1(es, left0);
            free_(left0);
            *right = format_expand1(es, right0);
            free_(right0);
        } else {
            *left = left0;
            *right = right0;
        }
        0
    }
}

/// Check format has not taken too long. With a loop counter, the time is read only once in
/// `FORMAT_TIME_LOOP_CHECK` calls.
unsafe fn format_check_time(es: *mut format_expand_state, check: Option<&mut u32>) -> bool {
    unsafe {
        if let Some(check) = check {
            *check = check.wrapping_add(1);
            if *check % FORMAT_TIME_LOOP_CHECK != 0 {
                return true;
            }
        }

        let t = get_timer().wrapping_sub((*es).start_time);
        if t < FORMAT_TIME_LIMIT {
            return true;
        }
        format_log1!(es, c!("format_check_time"), "reached time limit ({})", t);
        false
    }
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
                end = format_skip1(es, cp.add(1), c!(":;"));
                if end.is_null() {
                    break;
                }

                argv = xcalloc1();
                let value = format_unescape(es, cp.add(1), end.offset_from(cp.add(1)) as usize);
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
                end = format_skip1(es, cp.add(1), last);
                if end.is_null() {
                    break;
                }
                cp = cp.add(1);

                argv = xreallocarray_(argv, argc as usize + 1).as_ptr();
                let value = format_unescape(es, cp, end.offset_from(cp) as usize);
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
unsafe fn format_match_fuzzy(pattern: *const u8, text: *const u8, positions: bool) -> *mut u8 {
    // SAFETY: both are C strings.
    let (pattern, text) = unsafe {
        (
            CStr::from_ptr(pattern.cast()).to_bytes(),
            CStr::from_ptr(text.cast()).to_bytes(),
        )
    };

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
    xstrdup__(&value)
}

pub unsafe fn format_match(
    fm: *mut format_modifier,
    pattern: *const u8,
    text: *const u8,
) -> *mut u8 {
    unsafe {
        let mut s = c!("");
        let mut r = MaybeUninit::<regex_t>::uninit();
        let r = r.as_mut_ptr();
        let mut flags: i32 = 0;

        if (*fm).argc >= 1 {
            s = *(*fm).argv;
        }
        if !strchr(s, b'p' as i32).is_null() {
            return format_match_fuzzy(pattern, text, true);
        }
        if !strchr(s, b'z' as i32).is_null() {
            return format_match_fuzzy(pattern, text, false);
        }
        if strchr(s, b'r' as i32).is_null() {
            if !strchr(s, b'i' as i32).is_null() {
                flags |= FNM_CASEFOLD;
            }
            if libc::fnmatch(pattern, text, flags) != 0 {
                return xstrdup(c!("0")).as_ptr();
            }
        } else {
            flags = REG_EXTENDED | REG_NOSUB;
            if !strchr(s, b'i' as i32).is_null() {
                flags |= REG_ICASE;
            }
            if regcomp(r, pattern, flags) != 0 {
                return xstrdup(c!("0")).as_ptr();
            }
            if regexec(r, text, 0, null_mut(), 0) != 0 {
                regfree(r);
                return xstrdup(c!("0")).as_ptr();
            }
            regfree(r);
        }
        xstrdup(c!("1")).as_ptr()
    }
}

pub unsafe fn format_sub(
    fm: *mut format_modifier,
    text: *const u8,
    pattern: *const u8,
    with: *const u8,
) -> *mut u8 {
    unsafe {
        let mut flags: i32 = REG_EXTENDED;

        if (*fm).argc >= 3 && !strchr(*(*fm).argv.add(2), b'i' as i32).is_null() {
            flags |= REG_ICASE;
        }
        let value = regsub(
            cstr_bytes(pattern).unwrap_or_default(),
            cstr_bytes(with).unwrap_or_default(),
            cstr_bytes(text).unwrap_or_default(),
            flags,
        );
        match value {
            Some(value) => xstrdup_bytes(&value).as_ptr(),
            None => xstrdup(text).as_ptr(),
        }
    }
}

pub unsafe fn format_search(
    fm: *mut format_modifier,
    wp: *mut window_pane,
    s: *const u8,
) -> *mut u8 {
    unsafe {
        let mut ignore = 0;
        let mut regex = 0;

        if (*fm).argc >= 1 {
            if !strchr(*(*fm).argv, b'i' as i32).is_null() {
                ignore = 1;
            }
            if !strchr(*(*fm).argv, b'r' as i32).is_null() {
                regex = 1;
            }
        }
        format_nul!("{}", window_pane_search(wp, s, regex, ignore))
    }
}

/// Handle unary boolean operators, "!" and "!!".
unsafe fn format_bool_op_1(es: *mut format_expand_state, fmt: *const u8, not: bool) -> *mut u8 {
    unsafe {
        let expanded = format_expand1(es, fmt);
        let result = format_true(expanded) != not;
        free_(expanded);

        xstrdup(if result { c!("1") } else { c!("0") }).as_ptr()
    }
}

/// Handle n-ary boolean operators, "&&" and "||".
unsafe fn format_bool_op_n(es: *mut format_expand_state, fmt: *const u8, and: bool) -> *mut u8 {
    unsafe {
        let mut result = and;
        let mut cp1 = fmt;

        // Stop at the first operand that decides the result.
        while result == and {
            let cp2 = format_skip1(es, cp1, c!(","));

            let raw = if cp2.is_null() {
                xstrdup(cp1).as_ptr()
            } else {
                xstrndup(cp1, cp2.offset_from(cp1) as usize).as_ptr()
            };
            let expanded = format_expand1(es, raw);
            free_(raw);
            format_log1!(
                es,
                c!("format_bool_op_n"),
                "operator {} has operand: {}",
                if and { "&&" } else { "||" },
                _s(expanded),
            );

            result = format_true(expanded);
            free_(expanded);

            if cp2.is_null() {
                break;
            }
            cp1 = cp2.add(1);
        }

        xstrdup(if result { c!("1") } else { c!("0") }).as_ptr()
    }
}

pub unsafe fn format_session_name(es: *mut format_expand_state, fmt: *const u8) -> *mut u8 {
    unsafe {
        let name = format_expand1(es, fmt);

        for s in all_sessions().map(NonNull::as_ptr) {
            if streq_(name, &(*s).name) {
                free_(name);
                return xstrdup(c!("1")).as_ptr();
            }
        }

        free_(name);
        xstrdup(c!("0")).as_ptr()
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

/// Add `loop_index` and `loop_last_flag` to the format of item `i` of `n` in a loop.
unsafe fn format_loop_add(nft: *mut format_tree, i: usize, n: usize) {
    unsafe {
        format_add!(nft, "loop_index", "{}", i);
        format_add!(nft, "loop_last_flag", "{}", (i + 1 == n) as i32);
    }
}

/// Loop over sessions.
/// Copy the text of the buffer of a loop to a new string and free the buffer.
unsafe fn format_loop_value(buffer: *mut evbuffer) -> *mut u8 {
    unsafe {
        let size = EVBUFFER_LENGTH(buffer);
        let value = if size != 0 {
            xstrndup(EVBUFFER_DATA(buffer), size).as_ptr()
        } else {
            xstrdup(c!("")).as_ptr()
        };
        evbuffer_free(buffer);
        value
    }
}

pub unsafe fn format_loop_sessions(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let c = (*ft).client_id();
        let item = (*ft).item;
        let mut all: *mut u8 = null_mut();
        let mut active: *mut u8 = null_mut();

        if format_choose(es, fmt, &mut all, &mut active, 0) != 0 {
            all = xstrdup(fmt).as_ptr();
            active = null_mut();
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let l = sort_get_sessions(sc);
        let n = l.len();
        for (i, s) in l.into_iter().enumerate() {
            format_log1!(es, c!("format_loop_sessions"), "session loop: ${}", (*s).id,);
            // The session of the client, if there is one.
            let use_ = if !active.is_null()
                && !(*ft).c_ptr().is_null()
                && !(*(*ft).c_ptr()).session.is_null()
                && (*s).id == (*(*(*ft).c_ptr()).session).id
            {
                active
            } else {
                all
            };
            let nft = format_create_ids(c, item, FORMAT_NONE, (*ft).flags);
            format_loop_add(nft, i, n);
            format_defaults(nft, (*ft).c_ptr(), NonNull::new(s), None, None);
            let mut next = zeroed();
            format_copy_state(&mut next, es, format_expand_flags::empty());
            next.ft = nft;
            let expanded = format_expand1(&mut next, use_);
            format_free(next.ft);

            evbuffer_add(buffer, expanded.cast(), strlen(expanded));
            free_(expanded);
        }

        free_(active);
        free_(all);
        format_loop_value(buffer)
    }
}

pub unsafe fn format_window_name(es: *mut format_expand_state, fmt: *const u8) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        if (*ft).s_ptr().is_null() {
            format_log1!(es, c!("format_window_name"), "window name but no session",);
            return null_mut();
        }

        let name = format_expand1(es, fmt);
        for wl in session_winlinks((*ft).s_ptr()).map(NonNull::as_ptr) {
            if strcmp((*(*wl).window).name_ptr(), name) == 0 {
                free_(name);
                return xstrdup(c!("1")).as_ptr();
            }
        }
        free_(name);
        xstrdup(c!("0")).as_ptr()
    }
}

/// Add neighbour window variables to the format tree.
unsafe fn format_add_window_neighbour(
    nft: *mut format_tree,
    wl: *mut winlink,
    s: *mut session,
    prefix: &str,
) {
    unsafe {
        format_add!(nft, &format!("{prefix}_window_index"), "{}", (*wl).idx);
        format_add!(
            nft,
            &format!("{prefix}_window_active"),
            "{}",
            (wl == (*s).curw) as i32
        );

        let mut o = options_first((*(*wl).window).options_ptr());
        while !o.is_null() {
            let oname = options_name_bytes(o);
            if is_user_option_name(oname) {
                let oval = options_to_string(o, None, 1);
                format_add_cstr(nft, [prefix.as_bytes(), b"_", oname].concat(), oval);
                free_(oval);
            }
            o = options_next(o);
        }
    }
}

pub unsafe fn format_loop_windows(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let c = (*ft).client_id();
        let item = (*ft).item;
        let mut all: *mut u8 = null_mut();
        let mut active: *mut u8 = null_mut();

        if (*ft).s_ptr().is_null() {
            format_log1!(es, c!("format_loop_windows"), "window loop but no session",);
            return null_mut();
        }

        if format_choose(es, fmt, &mut all, &mut active, 0) != 0 {
            all = xstrdup(fmt).as_ptr();
            active = null_mut();
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let l = sort_get_winlinks_session((*ft).s_ptr(), sc);
        let n = l.len();
        for (i, wl) in l.iter().copied().enumerate() {
            let w = (*wl).window;
            format_log1!(
                es,
                c!("format_loop_windows"),
                "window loop: {} @{}",
                (*wl).idx,
                (*w).id,
            );
            let use_ = if !active.is_null() && wl == (*(*ft).s_ptr()).curw {
                active
            } else {
                all
            };

            let nft =
                format_create_ids(c, item, FORMAT_WINDOW as i32 | (*w).id as i32, (*ft).flags);
            format_loop_add(nft, i, n);
            format_defaults(
                nft,
                (*ft).c_ptr(),
                NonNull::new((*ft).s_ptr()),
                NonNull::new(wl),
                None,
            );

            // Add neighbour window data to the format tree.
            let curw = (*(*ft).s_ptr()).curw;
            format_add!(
                nft,
                "window_after_active",
                "{}",
                (i > 0 && l[i - 1] == curw) as i32
            );
            format_add!(
                nft,
                "window_before_active",
                "{}",
                (i + 1 < n && l[i + 1] == curw) as i32
            );
            if i + 1 < n {
                format_add_window_neighbour(nft, l[i + 1], (*ft).s_ptr(), "next");
            }
            if i > 0 {
                format_add_window_neighbour(nft, l[i - 1], (*ft).s_ptr(), "prev");
            }

            let mut next = zeroed();
            format_copy_state(&raw mut next, es, format_expand_flags::empty());
            next.ft = nft;
            let expanded = format_expand1(&mut next, use_);
            format_free(nft);

            evbuffer_add(buffer, expanded.cast(), strlen(expanded));
            free_(expanded);
        }

        free_(active);
        free_(all);
        format_loop_value(buffer)
    }
}

/// Loop over panes.
pub unsafe fn format_loop_panes(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let c = (*ft).client_id();
        let item = (*ft).item;

        if (*ft).w_ptr().is_null() {
            format_log1!(es, c!("format_loop_panes"), "pane loop but no window");
            return null_mut();
        }

        let mut all: *mut u8 = null_mut();
        let mut active: *mut u8 = null_mut();
        if format_choose(es, fmt, &raw mut all, &raw mut active, 0) != 0 {
            all = xstrdup(fmt).as_ptr();
            active = null_mut();
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let mut next = MaybeUninit::<format_expand_state>::uninit();
        let next = next.as_mut_ptr();
        let l = sort_get_panes_window((*ft).w_ptr(), sc);
        let n = l.len();
        for (i, wp) in l.into_iter().enumerate() {
            format_log1!(es, c!("format_loop_panes"), "pane loop: %{}", (*wp).id,);
            let use_ = if !active.is_null() && wp == (*(*ft).w_ptr()).active {
                active
            } else {
                all
            };
            let nft = format_create_ids(c, item, FORMAT_PANE as i32 | (*wp).id as i32, (*ft).flags);
            format_loop_add(nft, i, n);
            format_defaults(
                nft,
                (*ft).c_ptr(),
                NonNull::new((*ft).s_ptr()),
                NonNull::new((*ft).wl_ptr()),
                NonNull::new(wp),
            );
            format_copy_state(next, es, format_expand_flags::empty());
            (*next).ft = nft;
            let expanded = format_expand1(next, use_);
            format_free(nft);

            evbuffer_add(buffer, expanded.cast(), strlen(expanded));
            free_(expanded);
        }

        free_(active);
        free_(all);

        format_loop_value(buffer)
    }
}

/// Expand `fmt` for one item of a loop, in a tree with the values added by `add`, and append the
/// text to `buffer`.
unsafe fn format_loop_expand(
    es: *mut format_expand_state,
    fmt: *const u8,
    buffer: *mut evbuffer,
    add: impl FnOnce(*mut format_tree),
) {
    unsafe {
        let ft = (*es).ft;
        let nft = format_create_ids((*ft).client_id(), (*ft).item, FORMAT_NONE, (*ft).flags);
        add(nft);
        format_defaults(
            nft,
            (*ft).c_ptr(),
            NonNull::new((*ft).s_ptr()),
            NonNull::new((*ft).wl_ptr()),
            NonNull::new((*ft).wp_ptr()),
        );

        let mut next = MaybeUninit::<format_expand_state>::uninit();
        let next = next.as_mut_ptr();
        format_copy_state(next, es, format_expand_flags::empty());
        (*next).ft = nft;
        let expanded = format_expand1(next, fmt);
        format_free(nft);

        evbuffer_add(buffer, expanded.cast(), strlen(expanded));
        free_(expanded);
    }
}

/// Add the values that are the same for an option or an item of an array option.
unsafe fn format_loop_add_option_values(
    nft: *mut format_tree,
    o: *mut options_entry,
    value: *const u8,
) {
    unsafe {
        let oe = options_table_entry(o);
        let name = CString::new(until_nul(options_name_bytes(o))).unwrap_or_default();
        format_add_cstr(nft, "option_name", name.as_ptr().cast());
        format_add_cstr(nft, "option_value", value);
        format_add!(
            nft,
            "option_is_hook",
            "{}",
            (!oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0) as i32
        );
        format_add!(nft, "option_is_user", "{}", oe.is_null() as i32);
    }
}

/// Add an option to an options loop.
unsafe fn format_loop_add_option(
    es: *mut format_expand_state,
    fmt: *const u8,
    buffer: *mut evbuffer,
    o: *mut options_entry,
    n: u32,
    i: u32,
) {
    unsafe {
        format_log1!(
            es,
            c!("format_loop_options"),
            "option loop: {}",
            _b(options_name_bytes(o))
        );
        let is_array = options_is_array(o) as i32;
        format_loop_expand(es, fmt, buffer, |nft| {
            let s = options_to_string(o, None, 0);
            format_loop_add_option_values(nft, o, s);
            free_(s);

            format_add!(nft, "option_is_array", "{}", is_array);
            format_add!(nft, "option_array_key", "");
            format_add!(nft, "option_array_index", "");
            format_add!(nft, "option_array_first", "{}", is_array);
            format_add!(nft, "option_array_last", "{}", is_array);
            format_add!(nft, "option_array_count", "{}", n);

            format_add!(
                nft,
                "loop_last_flag",
                "{}",
                options_next(o).is_null() as i32
            );
            format_add!(nft, "loop_index", "{}", i);
        });
    }
}

/// Add an array option item to an options loop.
unsafe fn format_loop_add_array_item(
    es: *mut format_expand_state,
    fmt: *const u8,
    buffer: *mut evbuffer,
    o: *mut options_entry,
    a: *mut options_array_item,
    n: u32,
    i: u32,
) {
    unsafe {
        let array_key = options_array_item_key(a);
        format_log1!(
            es,
            c!("format_loop_options"),
            "option loop: {}[{}]",
            _b(options_name_bytes(o)),
            array_key
        );
        format_loop_expand(es, fmt, buffer, |nft| {
            let s = options_to_string(o, Some(array_key), 0);
            format_loop_add_option_values(nft, o, s);
            free_(s);

            format_add!(nft, "option_is_array", "1");
            format_add!(nft, "option_array_key", "{}", array_key);
            format_add!(nft, "option_array_index", "{}", array_key);
            format_add!(
                nft,
                "option_array_first",
                "{}",
                (a == options_array_first(o)) as i32
            );
            format_add!(
                nft,
                "option_array_last",
                "{}",
                options_array_next(a).is_null() as i32
            );
            format_add!(nft, "option_array_count", "{}", n);

            let last = options_array_next(a).is_null() && options_next(o).is_null();
            format_add!(nft, "loop_last_flag", "{}", last as i32);
            format_add!(nft, "loop_index", "{}", i);
        });
    }
}

/// The options that a loop over options (O) goes through: `flags` is v for the server options, or
/// g for the global ones and s, w or p for the session, window or pane options (s is the default).
/// Null if there are none.
unsafe fn format_loop_options_tree(ft: *mut format_tree, flags: &[u8]) -> *mut options {
    unsafe {
        let flags = if flags.is_empty() {
            b"s".as_slice()
        } else {
            flags
        };
        let has = |ch: u8| flags.contains(&ch);

        if has(b'v') {
            return GLOBAL_OPTIONS;
        }
        let global = has(b'g');
        if has(b'w') {
            if global {
                GLOBAL_W_OPTIONS
            } else if !(*ft).w_ptr().is_null() {
                (*(*ft).w_ptr()).options_ptr()
            } else {
                null_mut()
            }
        } else if has(b's') {
            if global {
                GLOBAL_S_OPTIONS
            } else if !(*ft).s_ptr().is_null() {
                (*(*ft).s_ptr()).options_ptr()
            } else {
                null_mut()
            }
        } else if has(b'p') {
            // There are no global pane options.
            if !global && !(*ft).wp_ptr().is_null() {
                (*(*ft).wp_ptr()).options_ptr()
            } else {
                null_mut()
            }
        } else if global {
            GLOBAL_S_OPTIONS
        } else {
            null_mut()
        }
    }
}

/// Loop over options.
unsafe fn format_loop_options(
    es: *mut format_expand_state,
    fmt: *const u8,
    flags: *const u8,
) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let oo = format_loop_options_tree(ft, CStr::from_ptr(flags.cast()).to_bytes());
        if oo.is_null() {
            return xstrdup(c!("")).as_ptr();
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let mut i = 0;
        let mut o = options_first(oo);
        while !o.is_null() {
            let mut n = 0;
            let mut a = options_array_first(o);
            while !a.is_null() {
                n += 1;
                a = options_array_next(a);
            }

            if !options_is_array(o) || n == 0 {
                format_loop_add_option(es, fmt, buffer, o, n, i);
                i += 1;
            } else {
                let mut a = options_array_first(o);
                while !a.is_null() {
                    format_loop_add_array_item(es, fmt, buffer, o, a, n, i);
                    i += 1;
                    a = options_array_next(a);
                }
            }
            o = options_next(o);
        }

        format_loop_value(buffer)
    }
}

/// Loop over an environment.
unsafe fn format_loop_environ(
    es: *mut format_expand_state,
    fmt: *const u8,
    flags: *const u8,
) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let env = match CStr::from_ptr(flags.cast()).to_bytes() {
            b"" | b"s" if !(*ft).s_ptr().is_null() => (*(*ft).s_ptr()).environ,
            b"g" => GLOBAL_ENVIRON,
            b"c" if !(*ft).client_ptr().is_null() => (*(*ft).client_ptr()).environ,
            _ => null_mut(),
        };
        if env.is_null() {
            return xstrdup(c!("")).as_ptr();
        }

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let mut i = 0;
        // The expansion does not change the environment, so the borrow can last the whole loop.
        let mut entries = (*env).iter().peekable();
        while let Some(envent) = entries.next() {
            let name = envent.name_ptr();
            let value = envent.value_ptr();
            format_log1!(
                es,
                c!("format_loop_environ"),
                "environment loop: {}",
                _s(name)
            );
            let hidden = envent.flags.intersects(environ_flags::ENVIRON_HIDDEN);
            let last = entries.peek().is_none();
            format_loop_expand(es, fmt, buffer, |nft| {
                format_add_cstr(nft, "environ_name", name);
                format_add_cstr(
                    nft,
                    "environ_value",
                    if value.is_null() { c!("") } else { value },
                );
                format_add!(nft, "environ_hidden", "{}", hidden as i32);
                format_add!(nft, "environ_removed", "{}", value.is_null() as i32);

                format_add!(nft, "loop_last_flag", "{}", last as i32);
                format_add!(nft, "loop_index", "{}", i);
            });

            i += 1;
        }

        format_loop_value(buffer)
    }
}

/// Loop over clients.
pub unsafe fn format_loop_clients(
    es: *mut format_expand_state,
    fmt: *const u8,
    sc: &sort_criteria,
) -> *mut u8 {
    unsafe {
        let ft = (*es).ft;
        let item = (*ft).item;
        let mut next = MaybeUninit::<format_expand_state>::uninit();
        let next = next.as_mut_ptr();

        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx("out of memory");
        }

        let l = sort_get_clients(sc);
        let n = l.len();
        for (i, c) in l.into_iter().enumerate() {
            format_log1!(
                es,
                c!("format_loop_clients"),
                "client loop: {}",
                _s((*c).name),
            );
            let nft = format_create_ids(Some(client_id_of(c)), item, 0, (*ft).flags);
            format_loop_add(nft, i, n);
            format_defaults(
                nft,
                c,
                NonNull::new((*ft).s_ptr()),
                NonNull::new((*ft).wl_ptr()),
                NonNull::new((*ft).wp_ptr()),
            );
            format_copy_state(next, es, format_expand_flags::empty());
            (*next).ft = nft;
            let expanded = format_expand1(next, fmt);
            format_free(nft);

            evbuffer_add(buffer, expanded.cast(), strlen(expanded));
            free_(expanded);
        }

        format_loop_value(buffer)
    }
}

pub unsafe fn format_replace_expression(
    mexp: *mut format_modifier,
    es: *mut format_expand_state,
    copy: *const u8,
) -> *mut u8 {
    unsafe {
        let argc = (*mexp).argc;

        let mut endch: *mut u8 = null_mut();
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

            if format_choose(es, copy, &raw mut left, &raw mut right, 1) != 0 {
                format_log1!(
                    es,
                    c!("format_replace_expression"),
                    "expression syntax error"
                );
                break 'fail;
            }

            mleft = strtod(left, &raw mut endch);
            if *endch != b'\0' {
                format_log1!(
                    es,
                    c!("format_replace_expression"),
                    "expression left side is invalid: {}",
                    _s(left),
                );
                break 'fail;
            }

            mright = strtod(right, &raw mut endch);
            if *endch != b'\0' {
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
        if !(*ft).flags.intersects(format_flags::FORMAT_STATUS)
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

        let mut next = MaybeUninit::<format_expand_state>::uninit();
        let next = next.as_mut_ptr();

        'fail: {
            'done: {
                // Make a copy of the key.
                copy0 = xstrndup(key, keylen).as_ptr();
                copy = copy0;

                // Process modifier list.
                list = format_build_modifiers(es, &raw mut copy, &raw mut count);
                for i in 0..count {
                    let fm = list.add(i as usize);
                    if format_logging(&*ft) {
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
                                        time_format = format_strip(es, *(*fm).argv.add(1));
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
                    value = format_unescape(es, copy, strlen(copy));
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
                    value = format_loop_sessions(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_WINDOWS) {
                    value = format_loop_windows(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_PANES) {
                    value = format_loop_panes(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_CLIENTS) {
                    value = format_loop_clients(es, copy, &sort_crit);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_OPTIONS) {
                    value = format_loop_options(es, copy, loop_flags);
                } else if modifiers.intersects(format_modifiers::FORMAT_ENVIRON) {
                    value = format_loop_environ(es, copy, loop_flags);
                } else if modifiers.intersects(format_modifiers::FORMAT_WINDOW_NAME) {
                    value = format_window_name(es, copy);
                    if value.is_null() {
                        break 'fail;
                    }
                } else if modifiers.intersects(format_modifiers::FORMAT_SESSION_NAME) {
                    value = format_session_name(es, copy);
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
                        value = format_search(search, wp, new);
                    }
                    free_(new);
                } else if modifiers.intersects(format_modifiers::FORMAT_REPEAT) {
                    // Repeat multiple times.
                    if format_choose(es, copy, &raw mut left, &raw mut right, 1) != 0 {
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
                    value = format_bool_op_1(es, copy, true);
                } else if modifiers.intersects(format_modifiers::FORMAT_NOT_NOT) {
                    value = format_bool_op_1(es, copy, false);
                } else if !bool_op_n.is_null() {
                    // n-ary boolean operator.
                    if streq_((*bool_op_n).modifier.as_ptr(), "||") {
                        value = format_bool_op_n(es, copy, false);
                    } else if streq_((*bool_op_n).modifier.as_ptr(), "&&") {
                        value = format_bool_op_n(es, copy, true);
                    }
                } else if !cmp.is_null() {
                    // Comparison of left and right.
                    if format_choose(es, copy, &raw mut left, &raw mut right, 1) != 0 {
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
                        value = format_match(cmp, left, right);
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
                        let mut cp2 = format_skip1(es, cp, c!(","));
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

                        found = format_find(ft, condition, modifiers, time_format);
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
                        cp2 = format_skip1(es, cp, c!(","));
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
                    value = format_find(ft, copy, modifiers, time_format);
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
                format_copy_state(next, es, format_expand_flags::FORMAT_EXPAND_TIME);
                new = format_expand1(next, value);
                free_(value);
                value = new;
            }

            // Perform substitution if any.
            for i in 0..nsub {
                left = format_expand1(es, *(**sub.add(i as usize)).argv);
                right = format_expand1(es, *(**sub.add(i as usize)).argv.add(1));
                new = format_sub(*sub.add(i as usize), value, left, right);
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

        if fmt.is_null() || *fmt == b'\0' || !format_check_time(es, None) {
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
            if format_logging(&*ft) && strcmp(expanded, fmt) != 0 {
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

                    if ((*ft).flags.intersects(format_flags::FORMAT_NOJOBS))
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
                    ptr = format_skip1(es, fmt.sub(2), c!("}"));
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
                        style_end = format_skip1(es, fmt.sub(2), c!("]"));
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
        let mut es = MaybeUninit::<format_expand_state>::uninit();
        let es = es.as_mut_ptr();

        memset0(es);
        (*es).ft = ft;
        (*es).flags = format_expand_flags::FORMAT_EXPAND_TIME;
        (*es).start_time = get_timer();
        format_expand1(es, fmt)
    }
}

/// Expand keys in a template.
pub unsafe fn format_expand(ft: *mut format_tree, fmt: *const u8) -> *mut u8 {
    unsafe {
        let mut es = MaybeUninit::<format_expand_state>::uninit();
        let es = es.as_mut_ptr();

        memset0(es);
        (*es).ft = ft;
        (*es).flags = format_expand_flags::empty();
        (*es).start_time = get_timer();
        format_expand1(es, fmt)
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

unsafe fn format_is_word_separator(ws: *const u8, gc: *const grid_cell) -> bool {
    unsafe {
        if utf8_cstrhas(CStr::from_ptr(ws.cast()).to_bytes(), &(*gc).data) {
            return true;
        }
        if (*gc).flags.intersects(grid_flag::TAB) {
            return true;
        }
        (*gc).data.size == 1 && (*gc).data.data[0] == b' '
    }
}

/// Return word at given coordinates. Caller frees.
pub unsafe fn format_grid_word(gd: *mut grid, mut x: u32, mut y: u32) -> Vec<u8> {
    unsafe {
        let mut ud: Vec<utf8_data> = Vec::new();
        let mut gc = MaybeUninit::<grid_cell>::uninit();
        let gc = gc.as_mut_ptr();
        let mut found = false;

        let ws: *const u8 = options_get_string_(GLOBAL_S_OPTIONS, "word-separators");

        loop {
            *gc = grid_get_cell(&*gd, x, y);
            if !(*gc).flags.intersects(grid_flag::PADDING) && format_is_word_separator(ws, gc) {
                found = true;
                break;
            }

            if x == 0 {
                if y == 0 {
                    break;
                }
                let gl = grid_peek_line(&*gd, y - 1);
                if !gl.is_some_and(|gl| gl.flags.intersects(grid_line_flag::WRAPPED)) {
                    break;
                }
                y -= 1;
                x = grid_line_length(&*gd, y);
                if x == 0 {
                    break;
                }
            }
            x -= 1;
        }
        loop {
            if found {
                let end = grid_line_length(&*gd, y);
                if end == 0 || x == end - 1 {
                    if y == (*gd).hsize + (*gd).sy - 1 {
                        break;
                    }
                    let gl = grid_peek_line(&*gd, y);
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

            *gc = grid_get_cell(&*gd, x, y);
            if (*gc).flags.intersects(grid_flag::PADDING) {
                continue;
            }
            if format_is_word_separator(ws, gc) {
                break;
            }

            ud.push((*gc).data);
        }

        utf8_to_bytes(&ud)
    }
}

/// Return line at given coordinates. Caller frees.
pub unsafe fn format_grid_line(gd: *mut grid, y: u32) -> Vec<u8> {
    unsafe {
        let mut ud: Vec<utf8_data> = Vec::new();
        let mut gc = MaybeUninit::<grid_cell>::uninit();
        let gc = gc.as_mut_ptr();
        for x in 0..grid_line_length(&*gd, y) {
            *gc = grid_get_cell(&*gd, x, y);
            if (*gc).flags.intersects(grid_flag::PADDING) {
                continue;
            }

            if (*gc).flags.intersects(grid_flag::TAB) {
                let mut tab: utf8_data = zeroed();
                utf8_set(&mut tab, b'\t');
                ud.push(tab);
            } else {
                ud.push((*gc).data);
            }
        }
        utf8_to_bytes(&ud)
    }
}

/// Return hyperlink at given coordinates. Caller frees.
pub unsafe fn format_grid_hyperlink(
    gd: *mut grid,
    mut x: u32,
    y: u32,
    s: *mut screen,
) -> Option<String> {
    unsafe {
        let mut gc = MaybeUninit::<grid_cell>::uninit();
        let gc = gc.as_mut_ptr();

        // Skip back over the padding cells of a wide character.
        loop {
            *gc = grid_get_cell(&*gd, x, y);
            if !(*gc).flags.intersects(grid_flag::PADDING) {
                break;
            }
            if x == 0 {
                return None;
            }
            x -= 1;
        }
        let hl = (*s).hyperlinks?;
        if (*gc).link == 0 {
            return None;
        }
        let link = hyperlinks_get(hl, (*gc).link)?;
        Some(String::from_utf8_lossy(link.uri.to_bytes()).into_owned())
    }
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
            assert!(matches!(format_cb_client_name(ft), format_table_type::None));
            assert!(matches!(
                format_cb_client_termname(ft),
                format_table_type::None
            ));
            assert!(matches!(format_cb_client_tty(ft), format_table_type::None));

            c.name = c!("main").cast();
            c.term_name = xstrdup(c!("xterm")).as_ptr();
            c.ttyname = xstrdup(c!("/dev/pts/9")).as_ptr();
            assert!(
                matches!(format_cb_client_name(ft), format_table_type::String(s) if s == "main")
            );
            assert!(
                matches!(format_cb_client_termname(ft), format_table_type::String(s) if s == "xterm")
            );
            assert!(
                matches!(format_cb_client_tty(ft), format_table_type::String(s) if s == "/dev/pts/9")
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
