// Copyright (c) 2012 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2012 George Nachman <tmux@georgester.com>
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
use std::collections::BTreeMap;

use crate::*;

#[repr(C)]
pub struct control_block {
    pub size: usize,
    pub line: *mut u8,
    pub t: u64,

    pub entry: tailq_entry<control_block>,
    pub all_entry: tailq_entry<control_block>,
}

impl crate::compat::queue::Entry<control_block, discr_entry> for control_block {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<control_block> {
        unsafe { &raw mut (*this).entry }
    }
}

impl crate::compat::queue::Entry<control_block, discr_all_entry> for control_block {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<control_block> {
        unsafe { &raw mut (*this).all_entry }
    }
}

/// A notification line deferred because it was generated while the %begin/%end guard block of a
/// command was open. Notifications must never appear inside a guard block, so they are held here
/// and flushed once the block closes.
#[repr(C)]
pub struct control_line {
    pub line: *mut u8,

    pub entry: tailq_entry<control_line>,
}

impl crate::compat::queue::Entry<control_line, discr_entry> for control_line {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<control_line> {
        unsafe { &raw mut (*this).entry }
    }
}

pub const CONTROL_PANE_OFF: i32 = 1;
pub const CONTROL_PANE_PAUSED: i32 = 2;

#[repr(C)]
pub struct control_pane {
    pub pane: u32,

    pub offset: window_pane_offset,
    pub queued: window_pane_offset,

    pub flags: i32,

    pub pending_flag: i32,
    pub pending_entry: tailq_entry<control_pane>,

    pub blocks: tailq_head<control_block>,
}

impl control_pane {
    /// A pane that starts at `offset`. Its list of blocks is not set up: `tailq_init` sets it up
    /// when the pane is in its place (the head points to itself).
    fn new(pane: u32, offset: window_pane_offset) -> Box<Self> {
        Box::new(Self {
            pane,
            offset,
            queued: offset,
            flags: 0,
            pending_flag: 0,
            pending_entry: tailq_entry::default(),
            blocks: tailq_head {
                tqh_first: null_mut(),
                tqh_last: null_mut(),
            },
        })
    }
}

impl Entry<control_pane, discr_pending_entry> for control_pane {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<control_pane> {
        unsafe { &raw mut (*this).pending_entry }
    }
}

/// The state of a control client. The client owns it from `control_start` to `control_stop`.
/// The lists of blocks and panes point to each other, so the panes are in boxes that do not move.
pub struct ControlState {
    /// The panes by ID (the order of the IDs).
    pub panes: BTreeMap<u32, Box<control_pane>>,
    /// The window sizes that the client set, by window ID.
    pub windows: BTreeMap<u32, (u32, u32)>,

    pub pending_list: tailq_head<control_pane>,

    pub pending_count: u32,

    pub all_blocks: tailq_head<control_block>,
    pub queued_reply_bytes: usize,

    /// Reads the commands of the client. It writes to the client too, in a client that has one
    /// descriptor (`-CC`).
    pub read_event: Option<BufferEvent>,
    /// Writes to the client, in a client that has an output descriptor of its own. In a `-CC`
    /// client it is none: the read event writes (see `write_event`).
    pub write_event: Option<BufferEvent>,

    pub subs: *mut monitor_set,

    /// Depth of open %begin/%end guard blocks and notifications deferred until the outermost
    /// block closes.
    pub guard_depth: i32,
    pub deferred: tailq_head<control_line>,
}

impl ControlState {
    /// A state with no panes, blocks or events. The lists of blocks are not set up: `tailq_init`
    /// sets them up when the state is in its box (a head points to itself).
    fn new() -> Box<Self> {
        fn head<T>() -> tailq_head<T> {
            tailq_head {
                tqh_first: null_mut(),
                tqh_last: null_mut(),
            }
        }
        Box::new(Self {
            panes: BTreeMap::new(),
            windows: BTreeMap::new(),
            pending_list: head(),
            pending_count: 0,
            all_blocks: head(),
            queued_reply_bytes: 0,
            read_event: None,
            write_event: None,
            subs: null_mut(),
            guard_depth: 0,
            deferred: head(),
        })
    }

    /// The bufferevent that writes to the client.
    fn write_event(&self) -> &BufferEvent {
        match self.write_event.as_ref().or(self.read_event.as_ref()) {
            Some(bev) => bev,
            None => fatalx("control client has no event"),
        }
    }
}

/// Low and high watermarks.
pub const CONTROL_BUFFER_LOW: i32 = 512;
pub const CONTROL_BUFFER_HIGH: i32 = 8192;

/// Minimum to write to each client.
pub const CONTROL_WRITE_MINIMUM: i32 = 32;

/// Maximum age for clients that are not using pause mode.
pub const CONTROL_MAXIMUM_AGE: u64 = 300000;

/// Maximum buffered command replies for a client that is not reading.
pub const CONTROL_MAXIMUM_REPLY_BUFFER: usize = 64 * 1024 * 1024;

pub const CONTROL_IGNORE_FLAGS: client_flag =
    client_flag::CONTROL_NOOUTPUT.union(CLIENT_UNATTACHEDFLAGS);

/// The state of a client as a pointer, or null if the client has none. The state is in a box, so
/// the pointer is valid until `control_stop` drops it.
///
/// # Safety
/// `c` points to a valid client.
unsafe fn control_state_ptr(c: *mut client) -> *mut ControlState {
    // SAFETY: the caller gives a valid client.
    unsafe { (*c).control_state.as_deref_mut() }.map_or(null_mut(), std::ptr::from_mut)
}

pub unsafe fn control_free_block(cs: *mut ControlState, cb: *mut control_block) {
    unsafe {
        if (*cb).size == 0 && !(*cb).line.is_null() {
            let size = strlen((*cb).line) + 1;
            if (*cs).queued_reply_bytes > size {
                (*cs).queued_reply_bytes -= size;
            } else {
                (*cs).queued_reply_bytes = 0;
            }
        }
        free_((*cb).line);
        tailq_remove::<_, discr_all_entry>(&raw mut (*cs).all_blocks, cb);
        free_(cb);
    }
}

pub unsafe fn control_get_pane(c: *mut client, wp: *mut window_pane) -> *mut control_pane {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return null_mut();
        }
        (*cs)
            .panes
            .get_mut(&(*wp).id)
            .map_or(null_mut(), |cp| &raw mut **cp)
    }
}

pub unsafe fn control_add_pane(c: *mut client, wp: *mut window_pane) -> NonNull<control_pane> {
    unsafe {
        let cs = control_state_ptr(c);

        if let Some(cp) = NonNull::new(control_get_pane(c, wp)) {
            return cp;
        }

        let mut cp = control_pane::new((*wp).id, (*wp).offset);
        // The box does not move: the head of the list points into it.
        tailq_init(&raw mut cp.blocks);
        let ptr = NonNull::from(&mut *cp);
        (*cs).panes.insert((*wp).id, cp);

        ptr
    }
}

/// Set window size for this client.
pub unsafe fn control_set_window_size(c: *mut client, window: u32, sx: u32, sy: u32) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }
        (*cs).windows.insert(window, (sx, sy));
    }
}

/// Get window size for this client.
pub unsafe fn control_get_window_size(
    c: *mut client,
    window: u32,
    sx: *mut u32,
    sy: *mut u32,
) -> bool {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return false;
        }
        let Some(&(width, height)) = (*cs).windows.get(&window) else {
            return false;
        };
        *sx = width;
        *sy = height;
        true
    }
}

/// Clear window size for this client.
pub unsafe fn control_clear_window_size(c: *mut client, window: u32) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }
        (*cs).windows.remove(&window);
    }
}

pub unsafe fn control_discard_pane(c: *mut client, cp: *mut control_pane) {
    unsafe {
        let cs = control_state_ptr(c);

        for cb in tailq_foreach::<_, discr_entry>(&raw mut (*cp).blocks).map(NonNull::as_ptr) {
            tailq_remove::<_, discr_entry>(&raw mut (*cp).blocks, cb);
            control_free_block(cs, cb);
        }
    }
}

/// Reset a pane after its buffer has been replaced: drop any output still
/// queued from the old buffer and start again from the pane's own offset.
pub unsafe fn control_reset_pane(c: *mut client, wp: *mut window_pane) {
    unsafe {
        if control_state_ptr(c).is_null() {
            return;
        }
        let cp = control_get_pane(c, wp);
        if cp.is_null() {
            return;
        }
        control_discard_pane(c, cp);
        (*cp).offset = (*wp).offset;
        (*cp).queued = (*wp).offset;
    }
}

pub unsafe fn control_window_pane(c: *mut client, pane: u32) -> Option<NonNull<window_pane>> {
    unsafe {
        if (*c).session.is_null() {
            return None;
        }
        let wp = NonNull::new(window_pane_find_by_id(pane))?;

        winlink_find_by_window(&raw mut (*(*c).session).windows, (*wp.as_ptr()).window)?;

        Some(wp)
    }
}

pub unsafe fn control_reset_offsets(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }

        // The panes go in the order of their IDs. The pane is out of the map while its blocks go.
        while let Some((_, mut cp)) = (*cs).panes.pop_first() {
            control_discard_pane(c, &raw mut *cp);
        }

        tailq_init(&raw mut (*cs).pending_list);
        (*cs).pending_count = 0;
    }
}

pub unsafe fn control_pane_offset(
    c: *mut client,
    wp: *mut window_pane,
    off: *mut i32,
) -> *mut window_pane_offset {
    unsafe {
        let cs = control_state_ptr(c);

        if (*c).flags.intersects(client_flag::CONTROL_NOOUTPUT) || cs.is_null() {
            *off = 0;
            return null_mut();
        }

        let cp = control_get_pane(c, wp);
        if cp.is_null() || ((*cp).flags & CONTROL_PANE_PAUSED != 0) {
            *off = 0;
            return null_mut();
        }
        if (*cp).flags & CONTROL_PANE_OFF != 0 {
            *off = 1;
            return null_mut();
        }
        *off = ((*cs).write_event().output().len() >= CONTROL_BUFFER_LOW as usize) as i32;
        &raw mut (*cp).offset
    }
}

pub unsafe fn control_set_pane_on(c: *mut client, wp: *mut window_pane) {
    unsafe {
        let cp = control_get_pane(c, wp);
        if !cp.is_null() && (*cp).flags & CONTROL_PANE_OFF != 0 {
            (*cp).flags &= !CONTROL_PANE_OFF;
            memcpy__(&raw mut (*cp).offset, &raw mut (*wp).offset);
            memcpy__(&raw mut (*cp).queued, &raw mut (*wp).offset);
        }
    }
}

pub unsafe fn control_set_pane_off(c: *mut client, wp: *mut window_pane) {
    unsafe {
        let cp = control_add_pane(c, wp);
        control_discard_pane(c, cp.as_ptr());
        memcpy__(&raw mut (*cp.as_ptr()).offset, &raw const (*wp).offset);
        memcpy__(&raw mut (*cp.as_ptr()).queued, &raw const (*wp).offset);
        (*cp.as_ptr()).flags |= CONTROL_PANE_OFF;
    }
}

pub unsafe fn control_continue_pane(c: *mut client, wp: *mut window_pane) {
    unsafe {
        let cp = control_get_pane(c, wp);
        if !cp.is_null() && ((*cp).flags & CONTROL_PANE_PAUSED) != 0 {
            (*cp).flags &= !CONTROL_PANE_PAUSED;
            memcpy__(&raw mut (*cp).offset, &raw const (*wp).offset);
            memcpy__(&raw mut (*cp).queued, &raw const (*wp).offset);
            control_notify_write!(c, "%continue %{}", (*wp).id);
        }
    }
}

pub unsafe fn control_pause_pane(c: *mut client, wp: *mut window_pane) {
    unsafe {
        let cp = control_add_pane(c, wp).as_ptr();
        if !(*cp).flags & CONTROL_PANE_PAUSED != 0 {
            (*cp).flags |= CONTROL_PANE_PAUSED;
            control_discard_pane(c, cp);
            control_notify_write!(c, "%pause %{}", (*wp).id);
        }
    }
}

/// Check if the replies buffered for a client, including one about to be added, have grown too
/// large and kill it if so. Returns 1 if further output for the client should be dropped.
unsafe fn control_check_reply_buffer(c: *mut client, added: usize) -> i32 {
    let __func__ = "control_check_reply_buffer";
    unsafe {
        let cs = control_state_ptr(c);

        if (*c).flags.intersects(client_flag::CONTROL_DISCARD) {
            return 1;
        }
        let size = (*cs)
            .write_event()
            .output()
            .len()
            .wrapping_add((*cs).queued_reply_bytes)
            .wrapping_add(added);
        if size < CONTROL_MAXIMUM_REPLY_BUFFER {
            return 0;
        }

        log_debug!(
            "{}: {}: {} bytes of replies buffered",
            __func__,
            _s((*c).name),
            size
        );
        if !(*c).flags.intersects(client_flag::EXIT) {
            (*c).exit_message = xstrdup_(c"too far behind").as_ptr();
            (*c).flags |= client_flag::EXIT;
            control_discard(c);
        }
        (*c).flags |= client_flag::CONTROL_DISCARD;
        1
    }
}

/// Write an already-formatted line (a C string that is freed or stored), queueing it behind
/// %output if needed.
unsafe fn control_write_line(c: *mut client, line: *mut u8) {
    unsafe {
        let cs = control_state_ptr(c);
        let size = strlen(line) + 1;

        if control_check_reply_buffer(c, size) != 0 {
            free_(line);
            return;
        }

        if tailq_empty(&raw mut (*cs).all_blocks) {
            log_debug!(
                "{}: {}: writing line: {}",
                "control_write_line",
                _s((*c).name),
                _s(line)
            );

            (*cs)
                .write_event()
                .write(std::slice::from_raw_parts(line, size - 1));
            (*cs).write_event().write(b"\n");

            (*cs).write_event().enable(EV_WRITE);
            free_(line);
            return;
        }

        let cb = xcalloc_::<control_block>(1).as_ptr();
        (*cb).line = line;
        tailq_insert_tail::<_, discr_all_entry>(&raw mut (*cs).all_blocks, cb);
        (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_add(size);
        (*cb).t = get_timer();

        log_debug!(
            "{}: {}: storing line: {}",
            "control_write_line",
            _s((*c).name),
            _s((*cb).line)
        );
        (*cs).write_event().enable(EV_WRITE);
    }
}

/// Flush notifications that were deferred while a guard block was open.
unsafe fn control_flush_deferred(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);

        for cl in tailq_foreach(&raw mut (*cs).deferred).map(NonNull::as_ptr) {
            tailq_remove(&raw mut (*cs).deferred, cl);
            control_write_line(c, (*cl).line);
            free_(cl);
        }
    }
}

/// Write a line of command output or error text. This is a sink for arbitrary user-controlled
/// text (command output, capture-pane, error messages), so it must never try to interpret the
/// content: guard tracking is done only in `control_write_guard`.
macro_rules! control_write {
   ($c:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::control::control_write_($c, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use control_write;

pub unsafe fn control_write_(c: *mut client, args: std::fmt::Arguments) {
    unsafe { control_write_bytes(c, args.to_string().as_bytes()) }
}

/// Write a line as it is, without a check that it is valid UTF-8. The line ends at the first NUL.
pub unsafe fn control_write_bytes(c: *mut client, msg: &[u8]) {
    unsafe {
        if (*c).control_state.is_none() {
            return;
        }

        let mut line = Vec::with_capacity(msg.len() + 1);
        line.extend_from_slice(msg);
        line.push(b'\0');
        control_write_line(c, xstrdup(line.as_ptr()).as_ptr());
    }
}

/// `control_write_bytes` for a client by ID (nothing happens if the client is gone).
pub fn control_write_bytes_id(c: ClientId, msg: &[u8]) {
    let c = client_ptr_any(c);
    if c.is_null() {
        return;
    }
    // SAFETY: the table gave the pointer of a live or closed client just now, and the memory of
    // a client stays valid while it is in the table.
    unsafe { control_write_bytes(c, msg) };
}

/// Write a %begin, %end or %error guard around the output of a command. This is the only place
/// guard lines are produced, so the block depth is maintained here; when the outermost block
/// closes any deferred notifications are flushed after it. `guard` is always one of the fixed
/// strings from `cmdq_guard`, never user text.
pub unsafe fn control_write_guard(
    c: *mut client,
    guard: *const u8,
    t: time_t,
    number: u32,
    flags: i32,
) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }

        let begin = libc::strcmp(guard, c!("begin")) == 0;
        if begin {
            (*cs).guard_depth += 1;
        }

        control_write_line(
            c,
            xstrdup__(&format!("%{} {} {} {}", _s(guard), t, number, flags)),
        );

        if !begin && (*cs).guard_depth > 0 {
            (*cs).guard_depth -= 1;
            if (*cs).guard_depth == 0 {
                control_flush_deferred(c);
            }
        }
    }
}

/// Write a notification line. Notifications must never appear inside the %begin/%end guard block
/// of a command, so if one is open the line is deferred until it closes.
macro_rules! control_notify_write {
   ($c:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::control::control_notify_write_($c, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use control_notify_write;

/// Write a notification line (adapter for the callers that have text).
pub unsafe fn control_notify_write_(c: *mut client, args: std::fmt::Arguments) {
    unsafe { control_notify_write_bytes(c, args.to_string().as_bytes()) }
}

/// Write a notification line as it is, also when it is not valid UTF-8. The line ends at the
/// first NUL.
pub unsafe fn control_notify_write_bytes(c: *mut client, text: &[u8]) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }

        let mut line = Vec::with_capacity(text.len() + 1);
        line.extend_from_slice(text);
        line.push(b'\0');
        let line = xstrdup(line.as_ptr()).as_ptr();

        if (*cs).guard_depth == 0 {
            control_write_line(c, line);
            return;
        }

        log_debug!(
            "{}: {}: deferring notification: {}",
            "control_notify_write",
            _s((*c).name),
            _s(line)
        );
        let cl = xcalloc_::<control_line>(1).as_ptr();
        (*cl).line = line;
        tailq_insert_tail(&raw mut (*cs).deferred, cl);
    }
}

pub unsafe fn control_check_age(
    c: *mut client,
    wp: *mut window_pane,
    cp: *mut control_pane,
) -> i32 {
    let __func__ = "control_check_age";
    unsafe {
        let cb = tailq_first(&raw mut (*cp).blocks);
        if cb.is_null() {
            return 0;
        }
        let t = get_timer();
        if (*cb).t >= t {
            return 0;
        }

        let age = t - (*cb).t;
        log_debug!(
            "{}: {}: %%{} is {} behind",
            __func__,
            _s((*c).name),
            (*wp).id,
            age as c_ulonglong,
        );

        if (*c).flags.intersects(client_flag::CONTROL_PAUSEAFTER) {
            if age < (*c).pause_age as u64 {
                return 0;
            }
            (*cp).flags |= CONTROL_PANE_PAUSED;
            control_discard_pane(c, cp);
            control_notify_write!(c, "%pause %{}", (*wp).id);
        } else {
            if age < CONTROL_MAXIMUM_AGE {
                return 0;
            }
            (*c).exit_message = xstrdup_(c"too far behind").as_ptr();
            (*c).flags |= client_flag::EXIT;
            control_discard(c);
        }
    }

    1
}

pub unsafe fn control_write_output(c: *mut client, wp: *mut window_pane) {
    let __func__ = "control_write_output";
    unsafe {
        let cs = control_state_ptr(c);
        let cp: *mut control_pane;
        let mut new_size = 0usize;

        'ignore: {
            if winlink_find_by_window(&raw mut (*(*c).session).windows, (*wp).window).is_none() {
                return;
            }

            if (*c)
                .flags
                .intersects(CONTROL_IGNORE_FLAGS | client_flag::EXIT)
            {
                cp = control_get_pane(c, wp);
                if !cp.is_null() {
                    break 'ignore;
                }
                return;
            }
            cp = control_add_pane(c, wp).as_ptr();
            if (*cp).flags & (CONTROL_PANE_OFF | CONTROL_PANE_PAUSED) != 0 {
                break 'ignore;
            }
            if control_check_age(c, wp, cp) != 0 {
                return;
            }

            window_pane_get_new_data(wp, &raw mut (*cp).queued, &raw mut new_size);
            if new_size == 0 {
                return;
            }
            window_pane_update_used_data(wp, &raw mut (*cp).queued, new_size);

            let cb = xcalloc_::<control_block>(1).as_ptr();
            (*cb).size = new_size;
            tailq_insert_tail::<_, discr_all_entry>(&raw mut (*cs).all_blocks, cb);
            (*cb).t = get_timer();

            tailq_insert_tail::<_, discr_entry>(&raw mut (*cp).blocks, cb);
            log_debug!(
                "{}: {}: new output block of {} for %%{}",
                __func__,
                _s((*c).name),
                (*cb).size,
                (*wp).id,
            );

            if (*cp).pending_flag == 0 {
                log_debug!(
                    "{}: {}: %%{} now pending",
                    __func__,
                    _s((*c).name),
                    (*wp).id
                );
                tailq_insert_tail::<_, discr_pending_entry>(&raw mut (*cs).pending_list, cp);
                (*cp).pending_flag = 1;
                (*cs).pending_count += 1;
            }
            (*cs).write_event().enable(EV_WRITE);
            return;
        }
        // ignore:
        log_debug!(
            "{}: {}: ignoring pane %%{}",
            __func__,
            _s((*c).name),
            (*wp).id
        );
        window_pane_update_used_data(wp, &raw mut (*cp).offset, usize::MAX);
        window_pane_update_used_data(wp, &raw mut (*cp).queued, usize::MAX);
    }
}

pub unsafe fn control_error(item: *mut cmdq_item, data: *mut c_void) -> cmd_retval {
    unsafe {
        let c = cmdq_get_client(item);
        let error = data as *mut u8;

        cmdq_guard(item, c!("begin"), true);
        let mut text = b"parse error: ".to_vec();
        text.extend_from_slice(CStr::from_ptr(error.cast()).to_bytes());
        control_write_bytes(c, &text);
        cmdq_guard(item, c!("error"), true);

        free_(error);
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Refuse a command line from a read-only control client.
pub unsafe fn control_read_only(item: *mut cmdq_item, _data: *mut c_void) -> cmd_retval {
    unsafe {
        let c = cmdq_get_client(item);

        cmdq_guard(item, c!("begin"), true);
        control_write!(c, "client is read-only");
        cmdq_guard(item, c!("error"), true);
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// The client of a control callback: the ID is in the bits of the argument. None if the client is
/// gone or has no control state.
fn control_callback_client(data: *mut c_void) -> Option<NonNull<client>> {
    let c = NonNull::new(client_ptr_any(id_from_bits(data)))?;
    // SAFETY: the table gave the pointer of a client entry, which lives until the client is freed,
    // and `control_stop` stops the events before that.
    unsafe { (*c.as_ptr()).control_state.is_some() }.then_some(c)
}

extern "C-unwind" fn control_error_callback(
    _bufev: *mut bufferevent,
    _what: i16,
    data: *mut c_void,
) {
    let Some(c) = control_callback_client(data) else {
        return;
    };

    // SAFETY: see `control_callback_client`.
    unsafe {
        (*c.as_ptr()).flags |= client_flag::EXIT;
    }
}

extern "C-unwind" fn control_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let __func__ = "control_read_callback";
    let Some(c) = control_callback_client(data) else {
        return;
    };
    let c = c.as_ptr();

    // SAFETY: see `control_callback_client`.
    unsafe {
        let cs = control_state_ptr(c);
        let Some(bev) = (*cs).read_event.as_ref() else {
            return;
        };
        let buffer = bev.input().as_ptr();

        loop {
            let line = evbuffer_readln(buffer, null_mut(), evbuffer_eol_style::EVBUFFER_EOL_LF);
            if line.is_null() {
                break;
            }
            log_debug!("{}: {}: {}", __func__, _s((*c).name), _s(line));
            if *line == b'\0' {
                free_(line);
                (*c).flags |= client_flag::EXIT;
                break;
            }

            let state =
                cmdq_new_state(null_mut(), null_mut(), cmdq_state_flags::CMDQ_STATE_CONTROL);
            match cmd_parse_from_bytes(CStr::from_ptr(line.cast()).to_bytes(), None) {
                Err(err) => {
                    cmdq_append(c, cmdq_get_callback!(control_error, err).as_ptr());
                }
                Ok(cmdlist) => {
                    // A read-only client runs only read-only commands, as on the
                    // command line.
                    let item = if (*c).flags.intersects(client_flag::READONLY)
                        && !cmd_list_all_have(cmdlist, cmd_flag::CMD_READONLY)
                    {
                        cmdq_get_callback!(control_read_only, null_mut()).as_ptr()
                    } else {
                        cmdq_get_command(cmdlist, state)
                    };
                    cmdq_append(c, item);
                    cmd_list_free(cmdlist);
                }
            }
            cmdq_free_state(state);

            free_(line);
        }
    }
}

pub unsafe fn control_all_done(c: *mut client) -> i32 {
    unsafe {
        let cs = control_state_ptr(c);

        if !tailq_empty(&raw mut (*cs).all_blocks) {
            return 0;
        }
        (*cs).write_event().output().is_empty() as i32
    }
}

/// Wait for the terminal to send an empty line or close, used by a control client after printing
/// %exit so a wrapping terminal (such as iTerm2) can finish reading.
pub unsafe fn control_wait_exit(fd: i32) {
    unsafe {
        let evb = evbuffer_new();
        if evb.is_null() {
            fatalx("out of memory");
        }

        loop {
            let line = evbuffer_readln(evb, null_mut(), evbuffer_eol_style::EVBUFFER_EOL_LF);
            if !line.is_null() {
                let empty = *line == b'\0';
                free_(line);
                if empty {
                    break;
                }
                continue; // drain buffered lines first
            }

            let mut pfd: libc::pollfd = zeroed();
            pfd.fd = fd;
            pfd.events = libc::POLLIN;
            if libc::poll(&raw mut pfd, 1, -1) == -1 {
                if errno!() == EINTR {
                    continue;
                }
                break;
            }

            let n = evbuffer_read(evb, fd, -1);
            if n == 0 {
                break;
            }
            if n == -1 && errno!() != EAGAIN && errno!() != EINTR {
                break;
            }
        }

        evbuffer_free(evb);
    }
}

pub unsafe fn control_flush_all_blocks(c: *mut client) {
    let __func__ = "control_flush_all_blocks";
    unsafe {
        let cs = control_state_ptr(c);

        for cb in
            tailq_foreach::<_, discr_all_entry>(&raw mut (*cs).all_blocks).map(NonNull::as_ptr)
        {
            if (*cb).size != 0 {
                break;
            }
            log_debug!(
                "{}: {}: flushing line: {}",
                __func__,
                _s((*c).name),
                _s((*cb).line)
            );

            (*cs)
                .write_event()
                .write(std::slice::from_raw_parts((*cb).line, strlen((*cb).line)));
            (*cs).write_event().write(b"\n");
            control_free_block(cs, cb);
        }
    }
}

pub unsafe fn control_append_data(
    c: *mut client,
    cp: *mut control_pane,
    age: u64,
    mut message: *mut evbuffer,
    wp: *mut window_pane,
    size: usize,
) -> *mut evbuffer {
    unsafe {
        if message.is_null() {
            message = evbuffer_new();
            if message.is_null() {
                fatalx("out of memory");
            }
            if (*c).flags.intersects(client_flag::CONTROL_PAUSEAFTER) {
                evbuffer_add_printf!(message, "%extended-output %{} {} : ", (*wp).id, age);
            } else {
                evbuffer_add_printf!(message, "%output %{} ", (*wp).id);
            }
        }

        let mut new_size = 0usize;
        let new_data: *mut c_uchar =
            window_pane_get_new_data(wp, &raw mut (*cp).offset, &raw mut new_size).cast();
        if new_size < size {
            fatalx_!("not enough data: {} < {}", new_size, size);
        }
        let mut i = 0;
        while i < size {
            if *new_data.add(i) < b' ' || *new_data.add(i) == b'\\' {
                evbuffer_add_printf!(message, "\\{:03o}", *new_data.add(i) as i32);
            } else {
                // Add a run of printable bytes in one call.
                let start = i;
                while i + 1 < size && *new_data.add(i + 1) >= b' ' && *new_data.add(i + 1) != b'\\'
                {
                    i += 1;
                }
                evbuffer_add(message, new_data.add(start).cast(), i - start + 1);
            }
            i += 1;
        }
        window_pane_update_used_data(wp, &raw mut (*cp).offset, size);
        message
    }
}

pub unsafe fn control_write_data(c: *mut client, message: *mut evbuffer) {
    unsafe {
        let cs = control_state_ptr(c);

        log_debug!(
            "control_write_data: {}: {}",
            _s((*c).name),
            evbuffer_to_string(message),
        );

        evbuffer_add(message, c!("\n").cast(), 1);
        (*cs).write_event().write(std::slice::from_raw_parts(
            EVBUFFER_DATA(message),
            EVBUFFER_LENGTH(message),
        ));
        evbuffer_free(message);
    }
}

pub unsafe fn control_write_pending(c: *mut client, cp: *mut control_pane, limit: usize) -> i32 {
    unsafe {
        let cs = control_state_ptr(c);
        let mut message: *mut evbuffer = null_mut();
        let mut used = 0;
        let mut size;
        let mut cb;
        let t = get_timer();

        let wp = control_window_pane(c, (*cp).pane);
        if wp.is_none() || (*wp.unwrap().as_ptr()).fd == -1 {
            for cb_ in tailq_foreach::<_, discr_entry>(&raw mut (*cp).blocks).map(NonNull::as_ptr) {
                cb = cb_;
                tailq_remove::<_, discr_entry>(&raw mut (*cp).blocks, cb);
                control_free_block(cs, cb);
            }
            control_flush_all_blocks(c);
            return 0;
        }

        while used != limit && !tailq_empty(&raw mut (*cp).blocks) {
            if control_check_age(c, transmute_ptr(wp), cp) != 0 {
                if !message.is_null() {
                    evbuffer_free(message);
                }
                message = null_mut();
                break;
            }

            cb = tailq_first(&raw mut (*cp).blocks);
            let age = t.saturating_sub((*cb).t);
            log_debug!(
                "{}: {}: output block {} (age {}) for %%{} (used {}/{})",
                "control_write_pending",
                _s((*c).name),
                (*cb).size,
                age,
                (*cp).pane,
                used,
                limit,
            );

            size = (*cb).size;
            if size > limit - used {
                size = limit - used;
            }
            used += size;

            message = control_append_data(c, cp, age, message, transmute_ptr(wp), size);

            (*cb).size -= size;
            if (*cb).size == 0 {
                tailq_remove::<_, discr_entry>(&raw mut (*cp).blocks, cb);
                control_free_block(cs, cb);

                cb = tailq_first(&raw mut (*cs).all_blocks);
                if !cb.is_null() && (*cb).size == 0 {
                    if wp.is_some() && !message.is_null() {
                        control_write_data(c, message);
                        message = null_mut();
                    }
                    control_flush_all_blocks(c);
                }
            }
        }
        if !message.is_null() {
            control_write_data(c, message);
        }
        !tailq_empty(&raw mut (*cp).blocks) as i32
    }
}

extern "C-unwind" fn control_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let Some(c) = control_callback_client(data) else {
        return;
    };
    let c = c.as_ptr();

    // SAFETY: see `control_callback_client`.
    unsafe {
        let cs = control_state_ptr(c);
        // The size of the output now. It is read each time: the writes below change it.
        let cs_copy = cs;
        let out_len = move || (*cs_copy).write_event().output().len();

        control_flush_all_blocks(c);

        while out_len() < CONTROL_BUFFER_HIGH as usize {
            if (*cs).pending_count == 0 {
                break;
            }
            let space = CONTROL_BUFFER_HIGH as usize - out_len();
            log_debug!(
                "{}: {}: {} bytes available, {} panes",
                "control_write_callback",
                _s((*c).name),
                space,
                (*cs).pending_count,
            );

            let mut limit: usize = space / (*cs).pending_count as usize / 3;
            if limit < CONTROL_WRITE_MINIMUM as usize {
                limit = CONTROL_WRITE_MINIMUM as usize;
            }

            for cp in tailq_foreach::<_, discr_pending_entry>(&raw mut (*cs).pending_list)
                .map(NonNull::as_ptr)
            {
                if out_len() >= CONTROL_BUFFER_HIGH as usize {
                    break;
                }
                if control_write_pending(c, cp, limit) != 0 {
                    continue;
                }
                tailq_remove::<_, discr_pending_entry>(&raw mut (*cs).pending_list, cp);
                (*cp).pending_flag = 0;
                (*cs).pending_count -= 1;
            }
        }
        if out_len() == 0 {
            (*cs).write_event().disable(EV_WRITE);
        }
    }
}

/// Write a subscription change.
unsafe fn control_sub_change(change: *mut monitor_change, _data: *mut c_void) {
    unsafe {
        let c = (*change).c;
        let s = (*change).s;
        let wl = (*change).wl;
        let wp = (*change).wp;

        let place = if !wp.is_null() {
            let w = (*wp).window;
            format!("${} @{} {} %{}", (*s).id, (*w).id, (*wl).idx, (*wp).id)
        } else if !wl.is_null() {
            let w = (*wl).window;
            format!("${} @{} {} -", (*s).id, (*w).id, (*wl).idx)
        } else {
            format!("${} - - -", (*s).id)
        };
        // The name and the value are written as they are, also when they are not valid UTF-8.
        let mut text = b"%subscription-changed ".to_vec();
        text.extend_from_slice(cstr_bytes((*change).name).unwrap_or(b"(null)"));
        text.push(b' ');
        text.extend_from_slice(place.as_bytes());
        text.extend_from_slice(b" : ");
        text.extend_from_slice(cstr_bytes((*change).value).unwrap_or(b"(null)"));
        control_notify_write_bytes(c, &text);
    }
}

pub unsafe fn control_start(c: *mut client) {
    unsafe {
        if (*c).flags.intersects(client_flag::CONTROLCONTROL) {
            libc::close((*c).out_fd);
            (*c).out_fd = -1;
        } else {
            setblocking((*c).out_fd, 0);
        }
        setblocking((*c).fd, 0);

        (*c).control_state = Some(ControlState::new());
        let cs = control_state_ptr(c);
        // The state is in its box, which does not move: each head points to itself now.
        tailq_init(&raw mut (*cs).pending_list);
        tailq_init(&raw mut (*cs).all_blocks);
        tailq_init(&raw mut (*cs).deferred);
        (*cs).subs = monitor_create_client(c, control_sub_change, null_mut());

        let bits = id_bits(client_id_of(c));
        // SAFETY: the descriptors of the client are open until `server_client_lost` closes them,
        // which is after `control_stop` has dropped the events. A `-CC` client has no output
        // descriptor (it is closed above).
        (*cs).read_event = Some(BufferEvent::new(
            std::os::fd::BorrowedFd::borrow_raw((*c).fd),
            Some(control_read_callback),
            Some(control_write_callback),
            Some(control_error_callback),
            bits,
        ));

        if !(*c).flags.intersects(client_flag::CONTROLCONTROL) {
            (*cs).write_event = Some(BufferEvent::new(
                std::os::fd::BorrowedFd::borrow_raw((*c).out_fd),
                None,
                Some(control_write_callback),
                Some(control_error_callback),
                bits,
            ));
        }
        (*cs)
            .write_event()
            .set_watermark(EV_WRITE, CONTROL_BUFFER_LOW as usize, 0);

        if (*c).flags.intersects(client_flag::CONTROLCONTROL) {
            (*cs).write_event().write(b"\x1bP1000p");
            (*cs).write_event().enable(EV_WRITE);
        }
    }
}

pub unsafe fn control_ready(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);
        if !cs.is_null()
            && let Some(bev) = (*cs).read_event.as_ref()
        {
            bev.enable(EV_READ);
        }
    }
}

pub unsafe fn control_discard(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);
        // The pointers are of boxes: discarding a pane does not change the map.
        let panes: Vec<*mut control_pane> =
            (*cs).panes.values_mut().map(|cp| &raw mut **cp).collect();
        for cp in panes {
            control_discard_pane(c, cp);
        }
        if let Some(bev) = (*cs).read_event.as_ref() {
            bev.disable(EV_READ);
        }
    }
}

/// Discard all tmux-owned queued control blocks and stop writing.
pub unsafe fn control_discard_all(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);

        control_discard(c);
        for cb in
            tailq_foreach::<_, discr_all_entry>(&raw mut (*cs).all_blocks).map(NonNull::as_ptr)
        {
            control_free_block(cs, cb);
        }
        (*cs).queued_reply_bytes = 0;
        (*cs).write_event().disable(EV_WRITE);
    }
}

pub unsafe fn control_stop(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }

        monitor_destroy((*cs).subs);

        for cl in tailq_foreach(&raw mut (*cs).deferred).map(NonNull::as_ptr) {
            tailq_remove(&raw mut (*cs).deferred, cl);
            free_((*cl).line);
            free_(cl);
        }

        // The drop frees the events: the write event first, as C does. A `-CC` client has no
        // write event of its own.
        (*cs).write_event = None;
        (*cs).read_event = None;

        // The panes list their blocks, so reset them before the blocks are freed.
        control_reset_offsets(c);
        (*cs).windows.clear();
        for cb in
            tailq_foreach::<_, discr_all_entry>(&raw mut (*cs).all_blocks).map(NonNull::as_ptr)
        {
            control_free_block(cs, cb);
        }

        (*c).control_state = None;
    }
}

/// Add a subscription.
pub unsafe fn control_add_sub(
    c: *mut client,
    name: *mut u8,
    type_: monitor_type,
    id: i32,
    format: *const u8,
) {
    unsafe {
        let cs = control_state_ptr(c);

        monitor_add((*cs).subs, name, type_, id, format, MONITOR_NOTIFY_INITIAL);
    }
}

/// Remove a subscription.
pub unsafe fn control_remove_sub(c: *mut client, name: *mut u8) {
    unsafe {
        let cs = control_state_ptr(c);

        monitor_remove((*cs).subs, name);
    }
}

/// The pointer of a client and whether it has a control state. A client that is gone gives null and
/// false.
fn control_state_of(c: ClientId) -> (*mut client, bool) {
    let c = client_ptr_any(c);
    // SAFETY: the table gave the pointer of a client just now (or it is null), and nothing frees
    // the client while this reads one field.
    let has_state = !c.is_null() && unsafe { (*c).control_state.is_some() };
    (c, has_state)
}

/// Add a subscription to a control client (adapter for the commands that have a client ID). A
/// client that is gone or has no control state is left as it is.
pub fn control_add_sub_id(c: ClientId, name: &CStr, type_: monitor_type, id: i32, format: &CStr) {
    let (c, has_state) = control_state_of(c);
    if has_state {
        // SAFETY: the client is in the table and has a control state. `name` and `format` are C
        // strings, and `monitor_add` copies both and does not write through them.
        unsafe {
            control_add_sub(
                c,
                name.as_ptr().cast_mut().cast(),
                type_,
                id,
                format.as_ptr().cast(),
            );
        }
    }
}

/// Remove a subscription of a control client (adapter for the commands that have a client ID). A
/// client that is gone or has no control state is left as it is.
pub fn control_remove_sub_id(c: ClientId, name: &CStr) {
    let (c, has_state) = control_state_of(c);
    if has_state {
        // SAFETY: the client is in the table and has a control state. `name` is a C string, and
        // `monitor_remove` only reads it.
        unsafe { control_remove_sub(c, name.as_ptr().cast_mut().cast()) };
    }
}

/// Set the size of a window for a control client (adapter for the commands that have a client
/// ID). A client that is gone or has no control state is left as it is.
pub fn control_set_window_size_id(c: ClientId, window: u32, sx: u32, sy: u32) {
    let (c, has_state) = control_state_of(c);
    if has_state {
        // SAFETY: the client is in the table and has a control state.
        unsafe { control_set_window_size(c, window, sx, sy) };
    }
}

/// Clear the size of a window for a control client (adapter for the commands that have a client
/// ID). A client that is gone or has no control state is left as it is.
pub fn control_clear_window_size_id(c: ClientId, window: u32) {
    let (c, has_state) = control_state_of(c);
    if has_state {
        // SAFETY: the client is in the table and has a control state.
        unsafe { control_clear_window_size(c, window) };
    }
}

/// What `refresh-client -A` does to a pane of a control client.
#[derive(Clone, Copy)]
pub enum ControlPaneState {
    On,
    Off,
    Continue,
    Pause,
}

/// Set the state of a pane for a control client (adapter for the commands that have IDs). A
/// client or pane that is gone, or a client with no control state, is left as it is.
pub fn control_set_pane_state_id(c: ClientId, wp: PaneId, state: ControlPaneState) {
    let (c, has_state) = control_state_of(c);
    let wp = pane_ptr(wp);
    if !has_state || wp.is_null() {
        return;
    }
    // SAFETY: the client and the live pane are in the tables, and the client has a control state.
    unsafe {
        match state {
            ControlPaneState::On => control_set_pane_on(c, wp),
            ControlPaneState::Off => control_set_pane_off(c, wp),
            ControlPaneState::Continue => control_continue_pane(c, wp),
            ControlPaneState::Pause => control_pause_pane(c, wp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A control client that is stopped before control_start made its state (it was lost while
    // identifying) has no control_state: stopping it does nothing.
    #[test]
    fn control_stop_without_state() {
        // SAFETY: a zeroed client has no state, no peer and no events.
        unsafe {
            let mut c: client = zeroed();
            c.flags = client_flag::CONTROL;
            control_stop(&raw mut c);
            assert!(c.control_state.is_none());
        }
    }

    /// Give a client a control state with no events and a pane (ID 5) with one block of 10 bytes
    /// that was queued at the time `t`. A guard block is open, so a notification is deferred and
    /// no event is needed to write it.
    ///
    /// # Safety
    /// `c` is a zeroed client.
    unsafe fn client_with_block(c: &mut client, t: u64) {
        // SAFETY: the caller gives a zeroed client. The state is in its box, so the heads that
        // point to themselves stay valid.
        unsafe {
            c.control_state = Some(ControlState::new());
            let cs = control_state_ptr(c);
            tailq_init(&raw mut (*cs).pending_list);
            tailq_init(&raw mut (*cs).all_blocks);
            tailq_init(&raw mut (*cs).deferred);
            (*cs).guard_depth = 1;

            let mut cp = control_pane::new(5, window_pane_offset { used: 0 });
            tailq_init(&raw mut cp.blocks);
            let cp_ptr = &raw mut *cp;
            (*cs).panes.insert(5, cp);

            let cb = xcalloc_::<control_block>(1).as_ptr();
            (*cb).size = 10;
            (*cb).t = t;
            tailq_insert_tail::<_, discr_all_entry>(&raw mut (*cs).all_blocks, cb);
            tailq_insert_tail::<_, discr_entry>(&raw mut (*cp_ptr).blocks, cb);
        }
    }

    /// The pane (ID 5) of the client, as a pointer.
    ///
    /// # Safety
    /// `c` has a control state that has the pane.
    unsafe fn test_pane(c: &mut client) -> *mut control_pane {
        // SAFETY: the caller gives a state with the pane.
        unsafe { &raw mut **(*control_state_ptr(c)).panes.get_mut(&5).unwrap() }
    }

    /// `control_check_age` for the pane (ID 5) of the client.
    ///
    /// # Safety
    /// `c` has a control state that has the pane, and `wp` is a pane that has the ID 5.
    unsafe fn check_age(c: &mut client, wp: *mut window_pane) -> i32 {
        // SAFETY: the caller gives a state with the pane.
        unsafe {
            let cp = test_pane(c);
            control_check_age(c, wp, cp)
        }
    }

    /// Whether the pane (ID 5) has no queued block.
    ///
    /// # Safety
    /// `c` has a control state that has the pane.
    unsafe fn pane_blocks_empty(c: &mut client) -> bool {
        // SAFETY: the caller gives a state with the pane.
        unsafe { tailq_empty(&raw mut (*test_pane(c)).blocks) }
    }

    /// The flags of the pane (ID 5).
    ///
    /// # Safety
    /// `c` has a control state that has the pane.
    unsafe fn pane_flags(c: &mut client) -> i32 {
        // SAFETY: the caller gives a state with the pane.
        unsafe { (*test_pane(c)).flags }
    }

    /// Take the first block off the list of the pane (ID 5; it stays in the list of the client).
    ///
    /// # Safety
    /// `c` has a control state that has the pane, and the pane has a block.
    unsafe fn forget_first_pane_block(c: &mut client) {
        // SAFETY: the caller gives a state with the pane and a block.
        unsafe {
            let cp = test_pane(c);
            tailq_remove::<_, discr_entry>(&raw mut (*cp).blocks, (*cp).blocks.tqh_first);
        }
    }

    /// Whether the client has no queued block.
    ///
    /// # Safety
    /// `c` has a control state.
    unsafe fn all_blocks_empty(c: &mut client) -> bool {
        // SAFETY: the caller gives a state.
        unsafe { tailq_empty(&raw mut (*control_state_ptr(c)).all_blocks) }
    }

    /// The text of the first line that is deferred for the client.
    ///
    /// # Safety
    /// `c` has a control state.
    unsafe fn first_deferred(c: &mut client) -> Option<Vec<u8>> {
        // SAFETY: the caller gives a state, and its lines are C strings.
        unsafe {
            let cl = (*control_state_ptr(c)).deferred.tqh_first;
            (!cl.is_null()).then(|| CStr::from_ptr((*cl).line.cast()).to_bytes().to_vec())
        }
    }

    // The age of the first block of a pane decides what a control client gets: nothing if it is
    // small, a pause of the pane (a client with pause-after) or an exit (a client without it).
    #[test]
    fn control_check_age_pauses_or_ends_a_client_that_is_behind() {
        let mut wp = MaybeUninit::<window_pane>::uninit();
        // SAFETY: only the ID of the pane is read, and it is written here.
        unsafe { (&raw mut (*wp.as_mut_ptr()).id).write(5) };
        let wp = wp.as_mut_ptr();
        // SAFETY: the clients are zeroed and each one is stopped at the end (it has no events).
        unsafe {
            let now = get_timer();
            // No blocks, or a block that is not older than now, is no age.
            let mut c: client = zeroed();
            c.flags = client_flag::CONTROL;
            client_with_block(&mut c, now + 100_000);
            assert_eq!(check_age(&mut c, wp), 0);
            assert!(!pane_blocks_empty(&mut c));
            forget_first_pane_block(&mut c);
            assert_eq!(check_age(&mut c, wp), 0);
            control_stop(&raw mut c);

            // With pause-after: a block that is younger than the pause age stays.
            let mut c: client = zeroed();
            c.flags = client_flag::CONTROL | client_flag::CONTROL_PAUSEAFTER;
            c.pause_age = 100_000;
            client_with_block(&mut c, now - 1);
            assert_eq!(check_age(&mut c, wp), 0);
            assert_eq!(pane_flags(&mut c), 0);
            assert!(!pane_blocks_empty(&mut c));
            assert!(first_deferred(&mut c).is_none());
            // The pause age is passed (the block is at least 1 ms old): the pane is paused, its
            // blocks go, and the client is told.
            c.pause_age = 1;
            assert_eq!(check_age(&mut c, wp), 1);
            assert_eq!(pane_flags(&mut c), CONTROL_PANE_PAUSED);
            assert!(pane_blocks_empty(&mut c));
            assert!(all_blocks_empty(&mut c));
            assert_eq!(first_deferred(&mut c).as_deref(), Some(&b"%pause %5"[..]));
            assert!(!c.flags.intersects(client_flag::EXIT));
            control_stop(&raw mut c);

            // Without pause-after: a block under the maximum age stays.
            let mut c: client = zeroed();
            c.flags = client_flag::CONTROL;
            client_with_block(&mut c, now - 1);
            assert_eq!(check_age(&mut c, wp), 0);
            assert!(!c.flags.intersects(client_flag::EXIT));
            control_stop(&raw mut c);

            // A block over the maximum age ends the client with a message and drops its blocks.
            // The clock counts from the start of the host: a host that is up for less than the
            // maximum age has no such block.
            if now > CONTROL_MAXIMUM_AGE + 10 {
                let mut c: client = zeroed();
                c.flags = client_flag::CONTROL;
                client_with_block(&mut c, now - CONTROL_MAXIMUM_AGE - 10);
                assert_eq!(check_age(&mut c, wp), 1);
                assert!(c.flags.intersects(client_flag::EXIT));
                assert_eq!(CStr::from_ptr(c.exit_message.cast()), c"too far behind");
                assert_eq!(pane_flags(&mut c), 0);
                assert!(pane_blocks_empty(&mut c));
                assert!(all_blocks_empty(&mut c));
                assert!(first_deferred(&mut c).is_none());
                free_(c.exit_message);
                control_stop(&raw mut c);
            }
        }
    }
}
