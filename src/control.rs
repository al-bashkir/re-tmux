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
#![expect(unsafe_code, reason = "not converted yet")]
use crate::*;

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

pub unsafe fn control_get_pane(c: *mut client, wp: *mut window_pane) -> *mut ControlPane {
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

pub unsafe fn control_add_pane(c: *mut client, wp: *mut window_pane) -> NonNull<ControlPane> {
    unsafe {
        let cs = control_state_ptr(c);

        if let Some(cp) = NonNull::new(control_get_pane(c, wp)) {
            return cp;
        }

        let mut cp = ControlPane::new((*wp).id, (*wp).offset);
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

pub unsafe fn control_discard_pane(c: *mut client, cp: *mut ControlPane) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }
        (*cs).discard_pane((*cp).pane);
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
        (*c).session?;
        let wp = NonNull::new(window_pane_find_by_id(pane))?;

        winlink_find_by_window(
            &raw mut (*(*c).session_ptr()).windows,
            (*wp.as_ptr()).window_ptr(),
        )?;

        Some(wp)
    }
}

/// Drop the panes and the pending lines of the control state of a client. A client that is gone, or
/// has no control state, changes nothing.
pub fn control_reset_offsets(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            let Some(cs) = c.control_state.as_deref_mut() else {
                return;
            };

            // The panes go in the order of their IDs.
            while let Some(&id) = cs.panes.keys().next() {
                cs.discard_pane(id);
                cs.panes.remove(&id);
            }

            cs.pending.clear();
        })
    });
}

/// Give `f` the offset of a pane for a control client, and the `off` flag (the pane is off, or the
/// output of the client is over the low mark). The offset is None if the client has no output, no
/// control state, no such pane, or a paused or off pane. None if the client is gone. `f` calls no
/// server code.
pub fn control_pane_offset_with<R>(
    c: ClientId,
    wp: PaneId,
    f: impl FnOnce(Option<&mut window_pane_offset>, i32) -> R,
) -> Option<R> {
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            if c.flags.intersects(client_flag::CONTROL_NOOUTPUT) {
                return f(None, 0);
            }
            let Some(cs) = c.control_state.as_deref_mut() else {
                return f(None, 0);
            };
            let Some(pane_flags) = cs.panes.get(&wp.0).map(|cp| cp.flags) else {
                return f(None, 0);
            };
            if pane_flags & CONTROL_PANE_PAUSED != 0 {
                return f(None, 0);
            }
            if pane_flags & CONTROL_PANE_OFF != 0 {
                return f(None, 1);
            }
            // The write event is read only now: a client with no event stops the process here, as
            // in C only when the pane is not paused or off.
            let low = cs.write_event().output().len() >= CONTROL_BUFFER_LOW as usize;
            f(
                cs.panes.get_mut(&wp.0).map(|cp| &mut cp.offset),
                i32::from(low),
            )
        })
    })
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
/// large and kill it if so. Returns true if further output for the client should be dropped.
fn control_check_reply_buffer(c: ClientId, added: usize) -> bool {
    let __func__ = "control_check_reply_buffer";
    let Some(c) = control_client(c) else {
        return true;
    };
    let c = c.as_ptr();
    // SAFETY: `control_client` gave a client of the table that has a control state.
    unsafe {
        let cs = control_state_ptr(c);

        if (*c).flags.intersects(client_flag::CONTROL_DISCARD) {
            return true;
        }
        let size = (*cs)
            .write_event()
            .output()
            .len()
            .wrapping_add((*cs).queued_reply_bytes)
            .wrapping_add(added);
        if size < CONTROL_MAXIMUM_REPLY_BUFFER {
            return false;
        }

        log_debug!(
            "{}: {}: {} bytes of replies buffered",
            __func__,
            _b(client_name_of(&(*c).name)),
            size
        );
        if !(*c).flags.intersects(client_flag::EXIT) {
            (*c).exit_message = Some(Box::from(*b"too far behind"));
            (*c).flags |= client_flag::EXIT;
            control_discard(c);
        }
        (*c).flags |= client_flag::CONTROL_DISCARD;
        true
    }
}

/// The client of an ID that has a control state, or none.
fn control_client(c: ClientId) -> Option<NonNull<client>> {
    let (c, has_state) = control_state_of(c);
    if has_state { NonNull::new(c) } else { None }
}

/// Write an already-formatted line (it has no NUL), queueing it behind %output if needed.
fn control_write_line(c: ClientId, line: Vec<u8>) {
    let size = line.len() + 1;
    if control_check_reply_buffer(c, size) {
        return;
    }
    let Some(c) = control_client(c) else {
        return;
    };
    let c = c.as_ptr();
    // SAFETY: `control_client` gave a client of the table that has a control state.
    unsafe {
        let cs = control_state_ptr(c);

        if (*cs).all_blocks.is_empty() {
            log_debug!(
                "{}: {}: writing line: {}",
                "control_write_line",
                _b(client_name_of(&(*c).name)),
                _b(&line)
            );

            (*cs).write_event().write(&line);
            (*cs).write_event().write(b"\n");

            (*cs).write_event().enable(EV_WRITE);
            return;
        }

        log_debug!(
            "{}: {}: storing line: {}",
            "control_write_line",
            _b(client_name_of(&(*c).name)),
            _b(&line)
        );
        (*cs).push_block(ControlBlock {
            size: 0,
            line: Some(line),
            t: get_timer(),
        });
        (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_add(size);
        (*cs).write_event().enable(EV_WRITE);
    }
}

/// Flush notifications that were deferred while a guard block was open.
fn control_flush_deferred(c: ClientId) {
    // One line at a time: no borrow of the queue is open while a line is written.
    while let Some(line) = control_client(c).and_then(|cl| {
        // SAFETY: `control_client` gave a client of the table that has a control state.
        unsafe { (*control_state_ptr(cl.as_ptr())).deferred.pop_front() }
    }) {
        control_write_line(c, line);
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

pub unsafe fn control_write_(c: *mut client, args: std::fmt::Arguments) {
    unsafe { control_write_bytes(c, args.to_string().as_bytes()) }
}

/// Write a line as it is, without a check that it is valid UTF-8. The line ends at the first NUL.
pub unsafe fn control_write_bytes(c: *mut client, msg: &[u8]) {
    // SAFETY: the caller gives a valid client.
    control_write_bytes_id(unsafe { client_id_of(c) }, msg);
}

/// `control_write_bytes` for a client by ID (nothing happens if the client is gone or has no
/// control state).
pub fn control_write_bytes_id(c: ClientId, msg: &[u8]) {
    if control_client(c).is_some() {
        control_write_line(c, until_nul(msg).to_vec());
    }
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
    // SAFETY: the caller gives a valid client and a C string.
    unsafe {
        control_write_guard_id(
            client_id_of(c),
            CStr::from_ptr(guard.cast()).to_bytes(),
            t,
            number,
            flags,
        );
    }
}

/// `control_write_guard` for a client by ID (nothing happens if the client is gone or has no
/// control state).
pub fn control_write_guard_id(c: ClientId, guard: &[u8], t: time_t, number: u32, flags: i32) {
    let Some(cl) = control_client(c) else {
        return;
    };
    // SAFETY: `control_client` gave a client of the table that has a control state.
    let cs = unsafe { control_state_ptr(cl.as_ptr()) };

    let begin = guard == b"begin";
    if begin {
        // SAFETY: as above.
        unsafe { (*cs).guard_depth += 1 };
    }

    let mut line = b"%".to_vec();
    line.extend_from_slice(guard);
    line.extend_from_slice(format!(" {t} {number} {flags}").as_bytes());
    control_write_line(c, line);

    // SAFETY: as above: the line does not drop the state (only `control_stop` does).
    unsafe {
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
    // SAFETY: the caller gives a valid client.
    control_notify_write_bytes_id(unsafe { client_id_of(c) }, text);
}

/// `control_notify_write_bytes` for a client by ID (nothing happens if the client is gone or has
/// no control state).
pub fn control_notify_write_bytes_id(c: ClientId, text: &[u8]) {
    let Some(cl) = control_client(c) else {
        return;
    };
    let cl = cl.as_ptr();
    // SAFETY: `control_client` gave a client of the table that has a control state.
    unsafe {
        let cs = control_state_ptr(cl);
        let line = until_nul(text).to_vec();

        if (*cs).guard_depth == 0 {
            control_write_line(c, line);
            return;
        }

        log_debug!(
            "{}: {}: deferring notification: {}",
            "control_notify_write",
            _b(client_name_of(&(*cl).name)),
            _b(&line)
        );
        (*cs).deferred.push_back(line);
    }
}

/// Check the age of the first block of a pane of a client: the state decides (see
/// `ControlState::check_age`), and this tells the client. Returns 1 if the pane is paused or the
/// client ends.
pub unsafe fn control_check_age(c: *mut client, wp: *mut window_pane, cp: *mut ControlPane) -> i32 {
    // SAFETY: the caller gives a valid client that has a control state, a pane of that client, and
    // the window pane of it.
    unsafe {
        let cs = control_state_ptr(c);
        let pause_age = (*c)
            .flags
            .intersects(client_flag::CONTROL_PAUSEAFTER)
            .then(|| u64::from((*c).pause_age));
        let name = client_name_of(&(*c).name);

        match (*cs).check_age((*cp).pane, get_timer(), pause_age, name) {
            None => return 0,
            Some(AgeCheck::Paused) => {
                control_notify_write!(c, "%pause %{}", (*wp).id);
            }
            Some(AgeCheck::Behind) => {
                (*c).exit_message = Some(Box::from(*b"too far behind"));
                (*c).flags |= client_flag::EXIT;
            }
        }
    }

    1
}

/// Queue the new output of a pane for a control client. Nothing happens if the client or the pane
/// is gone, or the client has no control state.
pub fn control_write_output_id(c: ClientId, wp: PaneId) {
    let __func__ = "control_write_output";
    let Some(c) = control_client(c) else {
        return;
    };
    let c = c.as_ptr();
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: the tables gave a client that has a control state and a live or closed pane.
    unsafe {
        let cs = control_state_ptr(c);
        let cp: *mut ControlPane;
        let mut new_size = 0usize;

        'ignore: {
            if winlink_find_by_window(&raw mut (*(*c).session_ptr()).windows, (*wp).window_ptr())
                .is_none()
            {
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

            let seq = (*cs).push_block(ControlBlock {
                size: new_size,
                line: None,
                t: get_timer(),
            });
            (*cp).blocks.push_back(seq);
            log_debug!(
                "{}: {}: new output block of {} for %%{}",
                __func__,
                _b(client_name_of(&(*c).name)),
                new_size,
                (*wp).id,
            );

            if !(*cp).pending {
                log_debug!(
                    "{}: {}: %%{} now pending",
                    __func__,
                    _b(client_name_of(&(*c).name)),
                    (*wp).id
                );
                (*cs).pending.push_back((*cp).pane);
                (*cp).pending = true;
            }
            (*cs).write_event().enable(EV_WRITE);
            return;
        }
        // ignore:
        log_debug!(
            "{}: {}: ignoring pane %%{}",
            __func__,
            _b(client_name_of(&(*c).name)),
            (*wp).id
        );
        window_pane_update_used_data(wp, &raw mut (*cp).offset, usize::MAX);
        window_pane_update_used_data(wp, &raw mut (*cp).queued, usize::MAX);
    }
}

/// Tell the client of the item about the error of its command line (the text ends at its first
/// NUL byte, as a C string does).
fn control_error(item: CmdqItemId, error: &[u8]) -> cmd_retval {
    let c = cmdq_get_client_id(item).map_or(null_mut(), client_ptr_any);

    cmdq_guard_id(item, c"begin", true);
    let mut text = b"parse error: ".to_vec();
    text.extend_from_slice(until_nul(error));
    // SAFETY: `c` is the pointer of the client entry of the item, which lives until the client is
    // freed, and nothing here frees it.
    unsafe { control_write_bytes(c, &text) };
    cmdq_guard_id(item, c"error", true);

    cmd_retval::CMD_RETURN_NORMAL
}

/// Refuse a command line from a read-only control client.
fn control_read_only(item: CmdqItemId) -> cmd_retval {
    let c = cmdq_get_client_id(item).map_or(null_mut(), client_ptr_any);

    cmdq_guard_id(item, c"begin", true);
    // SAFETY: as in `control_error`.
    unsafe { control_write!(c, "client is read-only") };
    cmdq_guard_id(item, c"error", true);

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

/// Queue the command line of a control client.
///
/// # Safety
/// `c` is a valid client.
unsafe fn control_run_line(c: *mut client, text: &[u8]) {
    // SAFETY: the caller gives a valid client.
    unsafe {
        let id = client_id_of(c);
        match cmd_parse_bytes(text, None) {
            Err(err) => {
                // The callback owns the text of the error.
                let item =
                    cmdq_new_callback("control_error", move |item| control_error(item, &err));
                cmdq_append_id(Some(id), item);
            }
            Ok(cmdlist) => {
                // A read-only client runs only read-only commands, as on the command line.
                if (*c).flags.intersects(client_flag::READONLY)
                    && !cmdlist.all_have(cmd_flag::CMD_READONLY)
                {
                    let item = cmdq_new_callback("control_read_only", control_read_only);
                    cmdq_append_id(Some(id), item);
                } else {
                    let state = std::rc::Rc::new(cmdq_state::new(
                        None,
                        None,
                        cmdq_state_flags::CMDQ_STATE_CONTROL,
                    ));
                    cmdq_append_list(Some(id), &cmdlist, &state);
                }
            }
        }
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
        loop {
            // One line at a time, as the commands that it queues may change the state.
            let cs = control_state_ptr(c);
            if cs.is_null() {
                break;
            }
            let Some(bev) = (*cs).read_event.as_ref() else {
                break;
            };
            let mut input = bev.input();
            let Some((text, used)) = control_split_line(input.data()) else {
                break;
            };
            input.drain(used);

            log_debug!(
                "{}: {}: {}",
                __func__,
                _b(client_name_of(&(*c).name)),
                _b(&text)
            );
            if text.is_empty() {
                (*c).flags |= client_flag::EXIT;
                break;
            }
            control_run_line(c, &text);
        }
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

/// Write the lines at the front of the queue of a client.
fn control_flush_all_blocks(c: ClientId) {
    let Some(c) = control_client(c) else {
        return;
    };
    let c = c.as_ptr();
    // SAFETY: `control_client` gave a client of the table that has a control state.
    unsafe {
        let name = client_name_of(&(*c).name);
        (*control_state_ptr(c)).flush_lines(name);
    }
}

/// Add `size` bytes of the new output of a pane to the message of a client (a new message has the
/// %output or %extended-output start).
unsafe fn control_append_data(
    c: *mut client,
    cp: *mut ControlPane,
    age: u64,
    message: Option<Vec<u8>>,
    wp: *mut window_pane,
    size: usize,
) -> Vec<u8> {
    // SAFETY: the caller gives a valid client, pane of the client, and window pane.
    unsafe {
        let mut message = message.unwrap_or_else(|| {
            if (*c).flags.intersects(client_flag::CONTROL_PAUSEAFTER) {
                format!("%extended-output %{} {} : ", (*wp).id, age).into_bytes()
            } else {
                format!("%output %{} ", (*wp).id).into_bytes()
            }
        });

        let mut new_size = 0usize;
        let new_data: *const u8 =
            window_pane_get_new_data(wp, &raw mut (*cp).offset, &raw mut new_size).cast();
        if new_size < size {
            fatalx_!("not enough data: {} < {}", new_size, size);
        }
        if size != 0 {
            control_escape_into(&mut message, std::slice::from_raw_parts(new_data, size));
        }
        window_pane_update_used_data(wp, &raw mut (*cp).offset, size);
        message
    }
}

/// Write a message of output to the client, with its end of line.
fn control_write_data(c: ClientId, mut message: Vec<u8>) {
    let Some(c) = control_client(c) else {
        return;
    };
    let c = c.as_ptr();
    // SAFETY: `control_client` gave a client of the table that has a control state.
    unsafe {
        let cs = control_state_ptr(c);

        log_debug!(
            "control_write_data: {}: {}",
            _b(client_name_of(&(*c).name)),
            _b(&message)
        );

        message.push(b'\n');
        (*cs).write_event().write(&message);
    }
}

/// Write the output that waits for a pane of a client, up to `limit` bytes. Returns true if the
/// pane has more.
fn control_write_pending(id: ClientId, pane: u32, limit: usize) -> bool {
    let Some(c) = control_client(id) else {
        return false;
    };
    let c = c.as_ptr();
    // SAFETY: `control_client` gave a client of the table that has a control state. The pane is
    // in a box of the state that does not move until `control_reset_offsets`.
    unsafe {
        let cs = control_state_ptr(c);
        let Some(cp) = (*cs).panes.get_mut(&pane).map(|cp| &raw mut **cp) else {
            return false;
        };
        let mut message: Option<Vec<u8>> = None;
        let mut used = 0;
        let t = get_timer();

        let wp = control_window_pane(c, (*cp).pane);
        if wp.is_none() || !(*wp.unwrap().as_ptr()).has_pty() {
            (*cs).discard_pane((*cp).pane);
            control_flush_all_blocks(id);
            return false;
        }

        while used != limit && !(*cp).blocks.is_empty() {
            if control_check_age(c, transmute_ptr(wp), cp) != 0 {
                message = None;
                break;
            }

            let Some(&seq) = (*cp).blocks.front() else {
                break;
            };
            let Some(block) = (*cs).all_blocks.get_mut(&seq) else {
                break;
            };
            let age = t.saturating_sub(block.t);
            log_debug!(
                "{}: {}: output block {} (age {}) for %%{} (used {}/{})",
                "control_write_pending",
                _b(client_name_of(&(*c).name)),
                block.size,
                age,
                (*cp).pane,
                used,
                limit,
            );

            let size = block.size.min(limit - used);
            used += size;
            block.size -= size;
            let done = block.size == 0;

            message = Some(control_append_data(
                c,
                cp,
                age,
                message,
                transmute_ptr(wp),
                size,
            ));

            if done {
                (*cp).blocks.pop_front();
                (*cs).remove_block(seq);

                if (*cs).first_block_is_line() {
                    if let Some(message) = message.take() {
                        control_write_data(id, message);
                    }
                    control_flush_all_blocks(id);
                }
            }
        }
        if let Some(message) = message {
            control_write_data(id, message);
        }
        !(*cp).blocks.is_empty()
    }
}

extern "C-unwind" fn control_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let Some(c) = control_callback_client(data) else {
        return;
    };
    let c = c.as_ptr();

    // SAFETY: see `control_callback_client`.
    unsafe {
        let id = client_id_of(c);
        let cs = control_state_ptr(c);
        // The size of the output now. It is read each time: the writes below change it.
        let cs_copy = cs;
        let out_len = move || (*cs_copy).write_event().output().len();

        control_flush_all_blocks(id);

        while out_len() < CONTROL_BUFFER_HIGH as usize {
            let pending_count = (*cs).pending.len();
            if pending_count == 0 {
                break;
            }
            let space = CONTROL_BUFFER_HIGH as usize - out_len();
            log_debug!(
                "{}: {}: {} bytes available, {} panes",
                "control_write_callback",
                _b(client_name_of(&(*c).name)),
                space,
                pending_count,
            );

            let mut limit: usize = space / pending_count / 3;
            if limit < CONTROL_WRITE_MINIMUM as usize {
                limit = CONTROL_WRITE_MINIMUM as usize;
            }

            // Walk a copy of the list: a pane that has no more output leaves the real one.
            let panes: Vec<u32> = (*cs).pending.iter().copied().collect();
            for pane in panes {
                if out_len() >= CONTROL_BUFFER_HIGH as usize {
                    break;
                }
                let Some(cp) = (*cs).panes.get_mut(&pane).map(|cp| &raw mut **cp) else {
                    continue;
                };
                if control_write_pending(id, pane, limit) {
                    continue;
                }
                (*cs).pending.retain(|&queued| queued != pane);
                (*cp).pending = false;
            }
        }
        if out_len() == 0 {
            (*cs).write_event().disable(EV_WRITE);
        }
    }
}

/// Write a subscription change.
unsafe fn control_sub_change(change: *mut monitor_change<'_>, _data: *mut c_void) {
    unsafe {
        let c = (*change).c;
        let s = (*change).s;
        let wl = (*change).wl;
        let wp = (*change).wp;

        let place = if !wp.is_null() {
            let w = (*wp).window_ptr();
            format!("${} @{} {} %{}", (*s).id, (*w).id, (*wl).idx, (*wp).id)
        } else if !wl.is_null() {
            let w = (*wl).window_ptr();
            format!("${} @{} {} -", (*s).id, (*w).id, (*wl).idx)
        } else {
            format!("${} - - -", (*s).id)
        };
        // The name and the value are written as they are, also when they are not valid UTF-8.
        let mut text = b"%subscription-changed ".to_vec();
        text.extend_from_slice((*change).name);
        text.push(b' ');
        text.extend_from_slice(place.as_bytes());
        text.extend_from_slice(b" : ");
        text.extend_from_slice((*change).value);
        control_notify_write_bytes(c, &text);
    }
}

pub unsafe fn control_start(c: *mut client) {
    unsafe {
        if (*c).flags.intersects(client_flag::CONTROLCONTROL) {
            drop((*c).out_fd.take());
        } else {
            setblocking((*c).out_fd_raw(), 0);
        }
        setblocking((*c).fd_raw(), 0);

        (*c).control_state = Some(ControlState::new());
        let cs = control_state_ptr(c);
        (*cs).subs = monitor_create_client(c, control_sub_change, null_mut());

        let bits = id_bits(client_id_of(c));
        // SAFETY: the descriptors of the client are open until `server_client_lost` closes them,
        // which is after `control_stop` has dropped the events. A `-CC` client has no output
        // descriptor (it is closed above).
        (*cs).read_event = Some(BufferEvent::new(
            std::os::fd::BorrowedFd::borrow_raw((*c).fd_raw()),
            Some(control_read_callback),
            Some(control_write_callback),
            Some(control_error_callback),
            bits,
        ));

        if !(*c).flags.intersects(client_flag::CONTROLCONTROL) {
            (*cs).write_event = Some(BufferEvent::new(
                std::os::fd::BorrowedFd::borrow_raw((*c).out_fd_raw()),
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

/// Start to read the commands of a control client. A client that is gone, or has no control state,
/// is left as it is.
pub fn control_ready(c: ClientId) {
    with_state(|st| {
        st.clients.with_any(c, |c| {
            if let Some(cs) = c.control_state.as_deref()
                && let Some(bev) = cs.read_event.as_ref()
            {
                bev.enable(EV_READ);
            }
        })
    });
}

/// Drop the queued output of all the panes of a client and stop reading its commands (by ID). A
/// client that is gone, or has no control state, is left as it is.
pub fn control_discard_id(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            if let Some(cs) = c.control_state.as_deref_mut() {
                cs.discard();
            }
        })
    });
}

/// Discard all tmux-owned queued control blocks and stop writing (by ID). A client that is gone, or
/// has no control state, is left as it is.
pub fn control_discard_all(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            if let Some(cs) = c.control_state.as_deref_mut() {
                cs.discard_all();
            }
        })
    });
}

/// Is all the output of a control client written (no queued block, nothing in the output buffer)?
/// A client that is gone, or has no control state, has nothing to write.
pub fn control_all_done(c: ClientId) -> bool {
    with_state(|st| {
        st.clients.with_any(c, |c| {
            c.control_state
                .as_deref()
                .is_none_or(|cs| cs.all_blocks.is_empty() && cs.write_event().output().is_empty())
        })
    })
    .unwrap_or(true)
}

/// Drop the queued output of all the panes of a client and stop reading its commands. A client
/// that has no control state is left as it is (C reads a null pointer: AGENTS rule 2).
pub unsafe fn control_discard(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    if let Some(cs) = unsafe { (*c).control_state.as_deref_mut() } {
        cs.discard();
    }
}

pub unsafe fn control_stop(c: *mut client) {
    unsafe {
        let cs = control_state_ptr(c);
        if cs.is_null() {
            return;
        }

        monitor_destroy((*cs).subs);

        (*cs).deferred.clear();

        // The drop frees the events: the write event first, as C does. A `-CC` client has no
        // write event of its own.
        (*cs).write_event = None;
        (*cs).read_event = None;

        // The scope of the reset changes the client, so the pointer of the state is read again.
        control_reset_offsets(client_id_of(c));
        let cs = control_state_ptr(c);
        (*cs).windows.clear();
        (*cs).all_blocks.clear();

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
    use std::mem::MaybeUninit;

    use super::*;

    // A control client that is stopped before control_start made its state (it was lost while
    // identifying) has no control_state: stopping it does nothing.
    #[test]
    fn control_stop_without_state() {
        // A new client has no state, no peer and no events.
        let mut c = client::new(TEST_CLIENT);
        c.flags = client_flag::CONTROL;
        stop_client(&mut c);
        assert!(c.control_state.is_none());
    }

    // The offset of a pane for a client is none if the client has no output, no state, no such
    // pane, or a pane that is paused or off. A pane that is off sets the flag. (The case that
    // reads the write event needs an event.)
    #[test]
    fn control_pane_offset_with_gives_no_offset_for_a_pane_that_cannot_be_read() {
        let get = |pane: u32| {
            control_pane_offset_with(ClientId(TEST_CLIENT), PaneId(pane), |wpo, flag| {
                (wpo.is_some(), flag)
            })
        };
        assert_eq!(get(5), None, "no client");

        let c = table_client();
        c.flags = client_flag::CONTROL;
        assert_eq!(get(5), Some((false, 0)), "no state");

        client_with_block(c, 0);
        assert_eq!(get(6), Some((false, 0)), "no such pane");

        c.control_state
            .as_mut()
            .unwrap()
            .panes
            .get_mut(&5)
            .unwrap()
            .flags = CONTROL_PANE_PAUSED;
        assert_eq!(get(5), Some((false, 0)), "paused");

        c.control_state
            .as_mut()
            .unwrap()
            .panes
            .get_mut(&5)
            .unwrap()
            .flags = CONTROL_PANE_OFF;
        assert_eq!(get(5), Some((false, 1)), "off");

        c.flags |= client_flag::CONTROL_NOOUTPUT;
        assert_eq!(get(5), Some((false, 0)), "no output");
        stop_client(c);
    }

    /// The ID of the client that `client_with_block` puts in the table.
    const TEST_CLIENT: u64 = 7;

    /// Stop a client and take it out of the table, which drops it (nothing happens to the table
    /// if it is not in). The reference is not used after this for a client of `table_client`.
    fn stop_client(c: &mut client) {
        // SAFETY: the client has no events, and its state is dropped here.
        unsafe { control_stop(c) };
        drop(with_state(|st| st.clients.remove(ClientId(TEST_CLIENT))));
    }

    /// A new client in the table of this thread, so that the code that looks a client up by ID
    /// finds it. `stop_client` takes it out and drops it.
    fn table_client() -> &'static mut client {
        let c = client::new(TEST_CLIENT);
        let p = with_state(|st| st.clients.insert(ClientId(TEST_CLIENT), c, 0));
        // SAFETY: the client is in the table until `stop_client` drops it, and the test does not
        // use the reference after that.
        unsafe { &mut *p.as_ptr() }
    }

    /// Give a client a control state with no events and a pane (ID 5) with one block of 10 bytes
    /// that was queued at the time `t`. A guard block is open, so a notification is deferred and
    /// no event is needed to write it.
    fn client_with_block(c: &mut client, t: u64) {
        let mut state = ControlState::new();
        state.guard_depth = 1;
        let mut cp = ControlPane::new(5, window_pane_offset { used: 0 });
        let seq = state.push_block(ControlBlock {
            size: 10,
            line: None,
            t,
        });
        cp.blocks.push_back(seq);
        state.panes.insert(5, cp);
        c.control_state = Some(state);
    }

    /// The pane (ID 5) of the client, as a pointer.
    ///
    /// # Safety
    /// `c` has a control state that has the pane.
    unsafe fn test_pane(c: &mut client) -> *mut ControlPane {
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
        unsafe { (*test_pane(c)).blocks.is_empty() }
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
            (*test_pane(c)).blocks.pop_front();
        }
    }

    /// Whether the client has no queued block.
    ///
    /// # Safety
    /// `c` has a control state.
    unsafe fn all_blocks_empty(c: &mut client) -> bool {
        // SAFETY: the caller gives a state.
        unsafe { (*control_state_ptr(c)).all_blocks.is_empty() }
    }

    /// The text of the first line that is deferred for the client.
    ///
    /// # Safety
    /// `c` has a control state.
    unsafe fn first_deferred(c: &mut client) -> Option<Vec<u8>> {
        // SAFETY: the caller gives a state.
        unsafe { (*control_state_ptr(c)).deferred.front().cloned() }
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
            let c = table_client();
            c.flags = client_flag::CONTROL;
            client_with_block(c, now + 100_000);
            assert_eq!(check_age(c, wp), 0);
            assert!(!pane_blocks_empty(c));
            forget_first_pane_block(c);
            assert_eq!(check_age(c, wp), 0);
            stop_client(c);

            // With pause-after: a block that is younger than the pause age stays.
            let c = table_client();
            c.flags = client_flag::CONTROL | client_flag::CONTROL_PAUSEAFTER;
            c.pause_age = 100_000;
            client_with_block(c, now - 1);
            assert_eq!(check_age(c, wp), 0);
            assert_eq!(pane_flags(c), 0);
            assert!(!pane_blocks_empty(c));
            assert!(first_deferred(c).is_none());
            // The pause age is passed (the block is at least 1 ms old): the pane is paused, its
            // blocks go, and the client is told.
            c.pause_age = 1;
            assert_eq!(check_age(c, wp), 1);
            assert_eq!(pane_flags(c), CONTROL_PANE_PAUSED);
            assert!(pane_blocks_empty(c));
            assert!(all_blocks_empty(c));
            assert_eq!(first_deferred(c).as_deref(), Some(&b"%pause %5"[..]));
            assert!(!c.flags.intersects(client_flag::EXIT));
            stop_client(c);

            // Without pause-after: a block under the maximum age stays.
            let c = table_client();
            c.flags = client_flag::CONTROL;
            client_with_block(c, now - 1);
            assert_eq!(check_age(c, wp), 0);
            assert!(!c.flags.intersects(client_flag::EXIT));
            stop_client(c);

            // A block over the maximum age ends the client with a message and drops its blocks.
            // The clock counts from the start of the host: a host that is up for less than the
            // maximum age has no such block.
            if now > CONTROL_MAXIMUM_AGE + 10 {
                let c = table_client();
                c.flags = client_flag::CONTROL;
                client_with_block(c, now - CONTROL_MAXIMUM_AGE - 10);
                assert_eq!(check_age(c, wp), 1);
                assert!(c.flags.intersects(client_flag::EXIT));
                assert_eq!(c.exit_message.as_deref(), Some(&b"too far behind"[..]));
                assert_eq!(pane_flags(c), 0);
                assert!(pane_blocks_empty(c));
                assert!(all_blocks_empty(c));
                assert!(first_deferred(c).is_none());
                stop_client(c);
            }
        }
    }
}
