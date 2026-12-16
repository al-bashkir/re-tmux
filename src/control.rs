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
use std::os::fd::AsFd;

use crate::*;

pub const CONTROL_IGNORE_FLAGS: client_flag =
    client_flag::CONTROL_NOOUTPUT.union(CLIENT_UNATTACHEDFLAGS);

/// A control client and its control state, for the code that runs in the scope of the client.
struct Ctl<'a> {
    c: &'a mut client,
    cs: &'a mut ControlState,
}

/// Run `f` on a client (live or closed) that has a control state. None if the client is gone or
/// has no state. The scope of the client table lasts for `f`, and the state is out of the client
/// for that time: `f` calls no server code that reads a client. It reads other tables (the pane
/// and the session of the client), as they are other tables.
fn with_control<R>(id: ClientId, f: impl FnOnce(&mut Ctl<'_>) -> R) -> Option<R> {
    with_state(|st| {
        st.clients.with_mut_any(id, |c| {
            let mut cs = c.control_state.take()?;
            let result = f(&mut Ctl {
                c: &mut *c,
                cs: &mut cs,
            });
            c.control_state = Some(cs);
            Some(result)
        })
    })
    .flatten()
}

/// Run `f` on the control state of a client (live or closed). None if the client is gone or has no
/// state. `f` calls no server code.
fn with_control_state<R>(id: ClientId, f: impl FnOnce(&mut ControlState) -> R) -> Option<R> {
    with_state(|st| {
        st.clients
            .with_mut_any(id, |c| c.control_state.as_deref_mut().map(f))
    })
    .flatten()
}

impl Ctl<'_> {
    /// The name of the client, for the log.
    fn name(&self) -> &[u8] {
        client_name_of(&self.c.name)
    }

    /// Check if the replies buffered for a client, including one about to be added, have grown too
    /// large and kill it if so. Returns true if further output for the client should be dropped.
    fn check_reply_buffer(&mut self, added: usize) -> bool {
        let __func__ = "control_check_reply_buffer";

        if self.c.flags.intersects(client_flag::CONTROL_DISCARD) {
            return true;
        }
        let size = self
            .cs
            .write_event()
            .output()
            .len()
            .wrapping_add(self.cs.queued_reply_bytes)
            .wrapping_add(added);
        if size < CONTROL_MAXIMUM_REPLY_BUFFER {
            return false;
        }

        log_debug!(
            "{}: {}: {} bytes of replies buffered",
            __func__,
            _b(self.name()),
            size
        );
        if !self.c.flags.intersects(client_flag::EXIT) {
            self.c.exit_message = Some(Box::from(*b"too far behind"));
            self.c.flags |= client_flag::EXIT;
            self.cs.discard();
        }
        self.c.flags |= client_flag::CONTROL_DISCARD;
        true
    }

    /// Write an already-formatted line (it has no NUL), queueing it behind %output if needed.
    fn write_line(&mut self, line: Vec<u8>) {
        let size = line.len() + 1;
        if self.check_reply_buffer(size) {
            return;
        }

        if self.cs.all_blocks.is_empty() {
            log_debug!(
                "{}: {}: writing line: {}",
                "control_write_line",
                _b(self.name()),
                _b(&line)
            );

            self.cs.write_event().write(&line);
            self.cs.write_event().write(b"\n");

            self.cs.write_event().enable(EV_WRITE);
            return;
        }

        log_debug!(
            "{}: {}: storing line: {}",
            "control_write_line",
            _b(self.name()),
            _b(&line)
        );
        self.cs.push_block(ControlBlock {
            size: 0,
            line: Some(line),
            t: get_timer(),
        });
        self.cs.queued_reply_bytes = self.cs.queued_reply_bytes.wrapping_add(size);
        self.cs.write_event().enable(EV_WRITE);
    }

    /// Flush notifications that were deferred while a guard block was open.
    fn flush_deferred(&mut self) {
        while let Some(line) = self.cs.deferred.pop_front() {
            self.write_line(line);
        }
    }

    /// Write a %begin, %end or %error guard around the output of a command. This is the only place
    /// guard lines are produced, so the block depth is maintained here; when the outermost block
    /// closes any deferred notifications are flushed after it.
    fn guard(&mut self, guard: &[u8], t: time_t, number: u32, flags: i32) {
        let begin = guard == b"begin";
        if begin {
            self.cs.guard_depth += 1;
        }

        let mut line = b"%".to_vec();
        line.extend_from_slice(guard);
        line.extend_from_slice(format!(" {t} {number} {flags}").as_bytes());
        self.write_line(line);

        if !begin && self.cs.guard_depth > 0 {
            self.cs.guard_depth -= 1;
            if self.cs.guard_depth == 0 {
                self.flush_deferred();
            }
        }
    }

    /// Write a notification line. Notifications must never appear inside the %begin/%end guard
    /// block of a command, so if one is open the line is deferred until it closes. The line ends at
    /// the first NUL.
    fn notify_write(&mut self, text: &[u8]) {
        let line = until_nul(text).to_vec();

        if self.cs.guard_depth == 0 {
            self.write_line(line);
            return;
        }

        log_debug!(
            "{}: {}: deferring notification: {}",
            "control_notify_write",
            _b(self.name()),
            _b(&line)
        );
        self.cs.deferred.push_back(line);
    }

    /// Check the age of the first block of a pane: the state decides (see
    /// `ControlState::check_age`), and this tells the client. Returns true if the pane is paused or
    /// the client ends.
    fn check_age(&mut self, pane: u32) -> bool {
        let pause_age = self
            .c
            .flags
            .intersects(client_flag::CONTROL_PAUSEAFTER)
            .then(|| u64::from(self.c.pause_age));
        let name = client_name_of(&self.c.name);

        match self.cs.check_age(pane, get_timer(), pause_age, name) {
            None => return false,
            Some(AgeCheck::Paused) => {
                self.notify_write(format!("%pause %{pane}").as_bytes());
            }
            Some(AgeCheck::Behind) => {
                self.c.exit_message = Some(Box::from(*b"too far behind"));
                self.c.flags |= client_flag::EXIT;
            }
        }

        true
    }

    /// The pane of the client, new at `offset` if it has none.
    fn add_pane(&mut self, pane: u32, offset: window_pane_offset) -> &mut ControlPane {
        self.cs
            .panes
            .entry(pane)
            .or_insert_with(|| ControlPane::new(offset))
    }

    /// The pane with this ID, if it is live and shown in the session of the client: whether it has
    /// a pty.
    fn pane_in_session(&self, pane: u32) -> Option<bool> {
        let s = client_session_id(self.c)?;
        let (window, has_pty) =
            with_state(|st| st.panes.with(PaneId(pane), |p| (p.window_id, p.has_pty())))?;
        session_has_window(s, window?).then_some(has_pty)
    }

    /// Queue the new output of a pane. Nothing happens if the pane is gone.
    fn write_output(&mut self, wp: PaneId) {
        let __func__ = "control_write_output";
        let Some(buffer) = window_pane_buffer(wp) else {
            return;
        };
        let pane = wp.0;

        let in_session = match (client_session_id(self.c), buffer.window) {
            (Some(s), Some(w)) => session_has_window(s, w),
            _ => false,
        };
        if !in_session {
            return;
        }

        'ignore: {
            if self
                .c
                .flags
                .intersects(CONTROL_IGNORE_FLAGS | client_flag::EXIT)
            {
                if self.cs.panes.contains_key(&pane) {
                    break 'ignore;
                }
                return;
            }
            let cp = self.add_pane(pane, buffer.offset);
            if cp.flags & (CONTROL_PANE_OFF | CONTROL_PANE_PAUSED) != 0 {
                break 'ignore;
            }
            if self.check_age(pane) {
                return;
            }

            let Some(cp) = self.cs.panes.get_mut(&pane) else {
                return;
            };
            let new_size = buffer.new_size(cp.queued);
            if new_size == 0 {
                return;
            }
            buffer.advance(&mut cp.queued, new_size);

            let seq = self.cs.push_block(ControlBlock {
                size: new_size,
                line: None,
                t: get_timer(),
            });
            let Some(cp) = self.cs.panes.get_mut(&pane) else {
                return;
            };
            cp.blocks.push_back(seq);
            log_debug!(
                "{}: {}: new output block of {} for %%{}",
                __func__,
                _b(client_name_of(&self.c.name)),
                new_size,
                pane,
            );

            if !cp.pending {
                log_debug!(
                    "{}: {}: %%{} now pending",
                    __func__,
                    _b(client_name_of(&self.c.name)),
                    pane
                );
                self.cs.pending.push_back(pane);
                cp.pending = true;
            }
            self.cs.write_event().enable(EV_WRITE);
            return;
        }
        // ignore:
        log_debug!(
            "{}: {}: ignoring pane %%{}",
            __func__,
            _b(self.name()),
            pane
        );
        if let Some(cp) = self.cs.panes.get_mut(&pane) {
            buffer.advance(&mut cp.offset, usize::MAX);
            buffer.advance(&mut cp.queued, usize::MAX);
        }
    }

    /// Write the lines at the front of the queue.
    fn flush_all_blocks(&mut self) {
        self.cs.flush_lines(client_name_of(&self.c.name));
    }

    /// Add `size` bytes of the new output of a pane to the message (a new message has the %output
    /// or %extended-output start).
    fn append_data(
        &mut self,
        pane: u32,
        age: u64,
        message: Option<Vec<u8>>,
        size: usize,
    ) -> Vec<u8> {
        let mut message = message.unwrap_or_else(|| {
            if self.c.flags.intersects(client_flag::CONTROL_PAUSEAFTER) {
                format!("%extended-output %{pane} {age} : ").into_bytes()
            } else {
                format!("%output %{pane} ").into_bytes()
            }
        });

        let Some(cp) = self.cs.panes.get_mut(&pane) else {
            return message;
        };
        let offset = cp.offset;
        // A pane that is gone has no data.
        let new_size = window_pane_get_new_data_id(PaneId(pane), offset, |data| {
            if data.len() >= size && size != 0 {
                control_escape_into(&mut message, &data[..size]);
            }
            data.len()
        })
        .unwrap_or(0);
        if new_size < size {
            fatalx_!("not enough data: {} < {}", new_size, size);
        }
        // The size is not more than the new data: the offset does not go past the buffer.
        cp.offset.used = cp.offset.used.wrapping_add(size);
        message
    }

    /// Write a message of output to the client, with its end of line.
    fn write_data(&self, mut message: Vec<u8>) {
        log_debug!("control_write_data: {}: {}", _b(self.name()), _b(&message));

        message.push(b'\n');
        self.cs.write_event().write(&message);
    }

    /// Write the output that waits for a pane, up to `limit` bytes. Returns true if the pane has
    /// more.
    fn write_pending(&mut self, pane: u32, limit: usize) -> bool {
        if !self.cs.panes.contains_key(&pane) {
            return false;
        }
        let mut message: Option<Vec<u8>> = None;
        let mut used = 0;
        let t = get_timer();

        if self.pane_in_session(pane) != Some(true) {
            self.cs.discard_pane(pane);
            self.flush_all_blocks();
            return false;
        }

        while used != limit
            && self
                .cs
                .panes
                .get(&pane)
                .is_some_and(|cp| !cp.blocks.is_empty())
        {
            if self.check_age(pane) {
                message = None;
                break;
            }

            let Some(&seq) = self.cs.panes.get(&pane).and_then(|cp| cp.blocks.front()) else {
                break;
            };
            let Some(block) = self.cs.all_blocks.get_mut(&seq) else {
                break;
            };
            let age = t.saturating_sub(block.t);
            log_debug!(
                "{}: {}: output block {} (age {}) for %%{} (used {}/{})",
                "control_write_pending",
                _b(client_name_of(&self.c.name)),
                block.size,
                age,
                pane,
                used,
                limit,
            );

            let size = block.size.min(limit - used);
            used += size;
            block.size -= size;
            let done = block.size == 0;

            message = Some(self.append_data(pane, age, message, size));

            if done {
                if let Some(cp) = self.cs.panes.get_mut(&pane) {
                    cp.blocks.pop_front();
                }
                self.cs.remove_block(seq);

                if self.cs.first_block_is_line() {
                    if let Some(message) = message.take() {
                        self.write_data(message);
                    }
                    self.flush_all_blocks();
                }
            }
        }
        if let Some(message) = message {
            self.write_data(message);
        }
        self.cs
            .panes
            .get(&pane)
            .is_some_and(|cp| !cp.blocks.is_empty())
    }

    /// The write event of the client wants more: write the lines and the output of the panes that
    /// have some, until the output buffer is at its high mark.
    fn write_callback(&mut self) {
        // The size of the output now. It is read each time: the writes below change it.
        let out_len = |cs: &ControlState| cs.write_event().output().len();

        self.flush_all_blocks();

        while out_len(self.cs) < CONTROL_BUFFER_HIGH as usize {
            let pending_count = self.cs.pending.len();
            if pending_count == 0 {
                break;
            }
            let space = CONTROL_BUFFER_HIGH as usize - out_len(self.cs);
            log_debug!(
                "{}: {}: {} bytes available, {} panes",
                "control_write_callback",
                _b(self.name()),
                space,
                pending_count,
            );

            let mut limit: usize = space / pending_count / 3;
            if limit < CONTROL_WRITE_MINIMUM as usize {
                limit = CONTROL_WRITE_MINIMUM as usize;
            }

            // Walk a copy of the list: a pane that has no more output leaves the real one.
            let panes: Vec<u32> = self.cs.pending.iter().copied().collect();
            for pane in panes {
                if out_len(self.cs) >= CONTROL_BUFFER_HIGH as usize {
                    break;
                }
                if !self.cs.panes.contains_key(&pane) {
                    continue;
                }
                if self.write_pending(pane, limit) {
                    continue;
                }
                self.cs.pending.retain(|&queued| queued != pane);
                if let Some(cp) = self.cs.panes.get_mut(&pane) {
                    cp.pending = false;
                }
            }
        }
        if out_len(self.cs) == 0 {
            self.cs.write_event().disable(EV_WRITE);
        }
    }

    /// What `refresh-client -A` does to a pane. The pane is live. A pane that the client does not
    /// have is left as it is, except for `off` and `pause`, which add it.
    fn set_pane_state(&mut self, pane: u32, offset: window_pane_offset, state: ControlPaneState) {
        match state {
            ControlPaneState::On => {
                if let Some(cp) = self.cs.panes.get_mut(&pane)
                    && cp.flags & CONTROL_PANE_OFF != 0
                {
                    cp.flags &= !CONTROL_PANE_OFF;
                    cp.offset = offset;
                    cp.queued = offset;
                }
            }
            ControlPaneState::Off => {
                self.add_pane(pane, offset);
                self.cs.discard_pane(pane);
                let cp = self.add_pane(pane, offset);
                cp.offset = offset;
                cp.queued = offset;
                cp.flags |= CONTROL_PANE_OFF;
            }
            ControlPaneState::Continue => {
                if let Some(cp) = self.cs.panes.get_mut(&pane)
                    && cp.flags & CONTROL_PANE_PAUSED != 0
                {
                    cp.flags &= !CONTROL_PANE_PAUSED;
                    cp.offset = offset;
                    cp.queued = offset;
                    self.notify_write(format!("%continue %{pane}").as_bytes());
                }
            }
            ControlPaneState::Pause => {
                let cp = self.add_pane(pane, offset);
                if cp.flags & CONTROL_PANE_PAUSED == 0 {
                    cp.flags |= CONTROL_PANE_PAUSED;
                    self.cs.discard_pane(pane);
                    self.notify_write(format!("%pause %{pane}").as_bytes());
                }
            }
        }
    }
}

/// Set window size for this client. A client that is gone or has no control state is left as it
/// is.
pub fn control_set_window_size_id(c: ClientId, window: u32, sx: u32, sy: u32) {
    with_control_state(c, |cs| cs.windows.insert(window, (sx, sy)));
}

/// Get window size for this client: none if the client is gone, has no control state, or has no
/// size for the window.
pub fn control_get_window_size(c: ClientId, window: u32) -> Option<(u32, u32)> {
    with_control_state(c, |cs| cs.windows.get(&window).copied()).flatten()
}

/// Clear window size for this client. A client that is gone or has no control state is left as it
/// is.
pub fn control_clear_window_size_id(c: ClientId, window: u32) {
    with_control_state(c, |cs| cs.windows.remove(&window));
}

/// Reset a pane after its buffer has been replaced: drop any output still queued from the old
/// buffer and start again from the pane's own offset. A client that is gone, has no control state
/// or no such pane, or a pane that is gone, is left as it is.
pub fn control_reset_pane(c: ClientId, wp: PaneId) {
    with_control(c, |ctl| {
        if !ctl.cs.panes.contains_key(&wp.0) {
            return;
        }
        let Some(buffer) = window_pane_buffer(wp) else {
            return;
        };
        ctl.cs.discard_pane(wp.0);
        if let Some(cp) = ctl.cs.panes.get_mut(&wp.0) {
            cp.offset = buffer.offset;
            cp.queued = buffer.offset;
        }
    });
}

/// Drop the panes and the pending lines of the control state of a client. A client that is gone, or
/// has no control state, changes nothing.
pub fn control_reset_offsets(c: ClientId) {
    with_control_state(c, ControlState::reset_offsets);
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

/// Write a line of command output or error text. This is a sink for arbitrary user-controlled
/// text (command output, capture-pane, error messages), so it must never try to interpret the
/// content: guard tracking is done only in `control_write_guard`.
macro_rules! control_write {
   ($c:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::control::control_write_bytes_id($c, format!($fmt $(, $args)*).as_bytes())
    };
}

/// Write a line as it is, without a check that it is valid UTF-8. The line ends at the first NUL.
/// A client that is gone or has no control state is left as it is.
pub fn control_write_bytes_id(c: ClientId, msg: &[u8]) {
    with_control(c, |ctl| ctl.write_line(until_nul(msg).to_vec()));
}

/// Write a line as it is (adapter for the callers that hold a client pointer).
///
/// # Safety
/// `c` points to a valid client.
pub unsafe fn control_write_bytes(c: *mut client, msg: &[u8]) {
    // SAFETY: the caller gives a valid client.
    control_write_bytes_id(unsafe { client_id_of(c) }, msg);
}

/// Write a %begin, %end or %error guard around the output of a command. `guard` is always one of
/// the fixed strings from `cmdq_guard`, never user text. A client that is gone or has no control
/// state is left as it is.
pub fn control_write_guard_id(c: ClientId, guard: &[u8], t: time_t, number: u32, flags: i32) {
    with_control(c, |ctl| ctl.guard(guard, t, number, flags));
}

/// Write a guard line (adapter for the callers that hold a client pointer).
///
/// # Safety
/// `c` points to a valid client, and `guard` to a C string.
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

/// Write a notification line. Notifications must never appear inside the %begin/%end guard block
/// of a command, so if one is open the line is deferred until it closes. The text is written as it
/// is, also when it is not valid UTF-8. A client that is gone or has no control state is left as it
/// is.
pub fn control_notify_write_bytes_id(c: ClientId, text: &[u8]) {
    with_control(c, |ctl| ctl.notify_write(text));
}

/// Write a notification line (adapter for the callers that hold a client pointer).
///
/// # Safety
/// `c` points to a valid client.
pub unsafe fn control_notify_write_bytes(c: *mut client, text: &[u8]) {
    // SAFETY: the caller gives a valid client.
    control_notify_write_bytes_id(unsafe { client_id_of(c) }, text);
}

/// Queue the new output of a pane for a control client. Nothing happens if the client or the pane
/// is gone, or the client has no control state.
pub fn control_write_output_id(c: ClientId, wp: PaneId) {
    with_control(c, |ctl| ctl.write_output(wp));
}

/// Tell the client of the item about the error of its command line (the text ends at its first
/// NUL byte, as a C string does).
fn control_error(item: CmdqItemId, error: &[u8]) -> cmd_retval {
    let c = cmdq_get_client_id(item);

    cmdq_guard_id(item, c"begin", true);
    let mut text = b"parse error: ".to_vec();
    text.extend_from_slice(until_nul(error));
    if let Some(c) = c {
        control_write_bytes_id(c, &text);
    }
    cmdq_guard_id(item, c"error", true);

    cmd_retval::CMD_RETURN_NORMAL
}

/// Refuse a command line from a read-only control client.
fn control_read_only(item: CmdqItemId) -> cmd_retval {
    let c = cmdq_get_client_id(item);

    cmdq_guard_id(item, c"begin", true);
    if let Some(c) = c {
        control_write!(c, "client is read-only");
    }
    cmdq_guard_id(item, c"error", true);

    cmd_retval::CMD_RETURN_NORMAL
}

extern "C-unwind" fn control_error_callback(
    _bufev: *mut bufferevent,
    _what: i16,
    data: *mut c_void,
) {
    with_control(id_from_bits(data), |ctl| ctl.c.flags |= client_flag::EXIT);
}

/// Queue the command line of a control client.
fn control_run_line(id: ClientId, text: &[u8]) {
    match cmd_parse_bytes(text, None) {
        Err(err) => {
            // The callback owns the text of the error.
            let item = cmdq_new_callback("control_error", move |item| control_error(item, &err));
            cmdq_append_id(Some(id), item);
        }
        Ok(cmdlist) => {
            // A read-only client runs only read-only commands, as on the command line.
            let read_only = with_client(id, |c| c.flags.intersects(client_flag::READONLY));
            if read_only == Some(true) && !cmdlist.all_have(cmd_flag::CMD_READONLY) {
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

extern "C-unwind" fn control_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let __func__ = "control_read_callback";
    let id: ClientId = id_from_bits(data);

    loop {
        // One line at a time, as the commands that it queues may change the state. No line, or an
        // empty one (the client is done), ends the loop.
        let line = with_control(id, |ctl| {
            let bev = ctl.cs.read_event.as_ref()?;
            let mut input = bev.input();
            let (text, used) = control_split_line(input.data())?;
            input.drain(used);

            log_debug!("{}: {}: {}", __func__, _b(ctl.name()), _b(&text));
            if text.is_empty() {
                ctl.c.flags |= client_flag::EXIT;
                return None;
            }
            Some(text)
        })
        .flatten();
        let Some(text) = line else {
            break;
        };
        control_run_line(id, &text);
    }
}

/// Wait for the terminal to send an empty line or close, used by a control client after printing
/// %exit so a wrapping terminal (such as iTerm2) can finish reading.
pub fn control_wait_exit(fd: std::os::fd::BorrowedFd<'_>) {
    let mut evb = EvBuffer::new();

    loop {
        // A line of the input that is already read. An empty line, or one that starts with a NUL,
        // ends the wait.
        if let Some((text, used)) = control_split_line(evb.data()) {
            evb.drain(used);
            if text.is_empty() {
                break;
            }
            continue; // drain buffered lines first
        }

        if let Err(error) = sys::wait_readable(fd) {
            if error.0 == EINTR {
                continue;
            }
            break;
        }

        let n = evb.read(fd, -1);
        if n == 0 {
            break;
        }
        let errno = crate::libc::get_errno();
        if n == -1 && errno != EAGAIN && errno != EINTR {
            break;
        }
    }
}

#[expect(
    clippy::redundant_closure_for_method_calls,
    reason = "the method as a function does not take the lifetime of the state that `with_control` gives"
)]
extern "C-unwind" fn control_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    with_control(id_from_bits(data), |ctl| ctl.write_callback());
}

/// The event of a control client for a descriptor, or an event with no descriptor if the client
/// has none.
fn control_event(
    fd: Option<&std::os::fd::OwnedFd>,
    read: Option<BufferEventDataCb>,
    bits: *mut c_void,
) -> BufferEvent {
    let write = Some(control_write_callback as BufferEventDataCb);
    let error = Some(control_error_callback as BufferEventErrorCb);
    match fd {
        Some(fd) => BufferEvent::new(fd.as_fd(), read, write, error, bits),
        None => BufferEvent::without_fd(read, write, error, bits),
    }
}

/// Start the control state of a client: its events and its subscriptions. A client that is gone is
/// left as it is.
pub fn control_start_id(id: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(id, |c| {
            if c.flags.intersects(client_flag::CONTROLCONTROL) {
                drop(c.out_fd.take());
            } else if let Some(fd) = c.out_fd.as_deref() {
                let _ = sys::setblocking(fd.as_fd(), false);
            }
            if let Some(fd) = c.fd.as_deref() {
                let _ = sys::setblocking(fd.as_fd(), false);
            }

            let mut cs = ControlState::new();
            cs.subs = Some(MonitorSet::for_client(id, MonitorTarget::Control(id)));

            // The descriptors of the client stay open until `server_client_lost` closes them,
            // which is after `control_stop` has dropped the events. A `-CC` client has no output
            // descriptor (it is closed above).
            let bits = id_bits(id);
            cs.read_event = Some(control_event(
                c.fd.as_deref(),
                Some(control_read_callback),
                bits,
            ));

            if !c.flags.intersects(client_flag::CONTROLCONTROL) {
                cs.write_event = Some(control_event(c.out_fd.as_deref(), None, bits));
            }
            cs.write_event()
                .set_watermark(EV_WRITE, CONTROL_BUFFER_LOW as usize, 0);

            if c.flags.intersects(client_flag::CONTROLCONTROL) {
                cs.write_event().write(b"\x1bP1000p");
                cs.write_event().enable(EV_WRITE);
            }
            c.control_state = Some(cs);
        })
    });
}

/// Start the control state of a client (adapter for the callers that hold a client pointer).
///
/// # Safety
/// `c` points to a valid client.
pub unsafe fn control_start(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    control_start_id(unsafe { client_id_of(c) });
}

/// Start to read the commands of a control client. A client that is gone, or has no control state,
/// is left as it is.
pub fn control_ready(c: ClientId) {
    with_control_state(c, |cs| {
        if let Some(bev) = cs.read_event.as_ref() {
            bev.enable(EV_READ);
        }
    });
}

/// Drop the queued output of all the panes of a client and stop reading its commands (by ID). A
/// client that is gone, or has no control state, is left as it is.
pub fn control_discard_id(c: ClientId) {
    with_control_state(c, ControlState::discard);
}

/// Discard all tmux-owned queued control blocks and stop writing (by ID). A client that is gone, or
/// has no control state, is left as it is.
pub fn control_discard_all(c: ClientId) {
    with_control_state(c, ControlState::discard_all);
}

/// Is all the output of a control client written (no queued block, nothing in the output buffer)?
/// A client that is gone, or has no control state, has nothing to write.
pub fn control_all_done(c: ClientId) -> bool {
    with_control_state(c, |cs| {
        cs.all_blocks.is_empty() && cs.write_event().output().is_empty()
    })
    .unwrap_or(true)
}

/// Stop the control state of a client: its subscriptions, its events and its panes. The client is
/// freed after this, and the state is out of it while this runs, so nothing that runs here reaches
/// it. A client that is gone, or has no control state, is left as it is.
pub fn control_stop_id(id: ClientId) {
    let Some(mut cs) =
        with_state(|st| st.clients.with_mut_any(id, |c| c.control_state.take())).flatten()
    else {
        return;
    };

    if let Some(subs) = cs.subs.take() {
        subs.end();
    }

    cs.deferred.clear();

    // The drop frees the events: the write event first, as C does. A `-CC` client has no write
    // event of its own.
    cs.write_event = None;
    cs.read_event = None;

    cs.reset_offsets();
    cs.windows.clear();
    cs.all_blocks.clear();
}

/// Stop the control state of a client (adapter for the callers that hold a client pointer).
///
/// # Safety
/// `c` points to a valid client.
pub unsafe fn control_stop(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    control_stop_id(unsafe { client_id_of(c) });
}

/// Write a subscription change.
pub fn control_sub_change(c: ClientId, change: &MonitorChange<'_>) {
    // The objects are those that the check found: the session is there for a session check.
    let s = change.s.map_or(0, |s| s.0);
    let idx = change.wl.and_then(winlink_idx).unwrap_or(0);
    let place = if let Some(wp) = change.wp {
        let w = pane_window_id(wp).map_or(0, |w| w.0);
        format!("${s} @{w} {idx} %{}", wp.0)
    } else if let Some(wl) = change.wl {
        let w = winlink_window(wl).map_or(0, |w| w.0);
        format!("${s} @{w} {idx} -")
    } else {
        format!("${s} - - -")
    };
    // The name and the value are written as they are, also when they are not valid UTF-8.
    let mut text = b"%subscription-changed ".to_vec();
    text.extend_from_slice(change.name);
    text.push(b' ');
    text.extend_from_slice(place.as_bytes());
    text.extend_from_slice(b" : ");
    text.extend_from_slice(change.value);
    control_notify_write_bytes_id(c, &text);
}

/// Add a subscription to a control client. A client that is gone or has no control state is left as
/// it is. The set only keeps the subscription: it calls no server code.
pub fn control_add_sub_id(c: ClientId, name: &CStr, type_: monitor_type, id: i32, format: &CStr) {
    with_state(|st| {
        st.clients.with_any(c, |c| {
            if let Some(subs) = c.control_state.as_deref().and_then(|cs| cs.subs.as_ref()) {
                subs.add(
                    name.to_bytes(),
                    type_,
                    id,
                    format.to_bytes(),
                    MONITOR_NOTIFY_INITIAL,
                );
            }
        })
    });
}

/// Remove a subscription of a control client. A client that is gone or has no control state is left
/// as it is.
pub fn control_remove_sub_id(c: ClientId, name: &CStr) {
    with_state(|st| {
        st.clients.with_any(c, |c| {
            if let Some(subs) = c.control_state.as_deref().and_then(|cs| cs.subs.as_ref()) {
                subs.remove(name.to_bytes());
            }
        })
    });
}

/// What `refresh-client -A` does to a pane of a control client.
#[derive(Clone, Copy)]
pub enum ControlPaneState {
    On,
    Off,
    Continue,
    Pause,
}

/// Set the state of a pane for a control client. A client or pane that is gone, or a client with no
/// control state, is left as it is.
pub fn control_set_pane_state_id(c: ClientId, wp: PaneId, state: ControlPaneState) {
    // The pane is live: a pane that is closed has no state to set.
    let Some(offset) = with_state(|st| st.panes.with(wp, |p| p.offset)) else {
        return;
    };
    with_control(c, |ctl| ctl.set_pane_state(wp.0, offset, state));
}

#[cfg(test)]
mod tests {
    use super::*;

    // A control client that is stopped before control_start made its state (it was lost while
    // identifying) has no control_state: stopping it does nothing.
    #[test]
    fn control_stop_without_state() {
        // A new client has no state, no peer and no events.
        table_client();
        with_test_client(|c| c.flags = client_flag::CONTROL);
        control_stop_id(ClientId(TEST_CLIENT));
        assert!(with_test_client(|c| c.control_state.is_none()));
        remove_client();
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

        table_client();
        with_test_client(|c| c.flags = client_flag::CONTROL);
        assert_eq!(get(5), Some((false, 0)), "no state");

        with_test_client(|c| client_with_block(c, 0));
        assert_eq!(get(6), Some((false, 0)), "no such pane");

        set_pane_flags(CONTROL_PANE_PAUSED);
        assert_eq!(get(5), Some((false, 0)), "paused");

        set_pane_flags(CONTROL_PANE_OFF);
        assert_eq!(get(5), Some((false, 1)), "off");

        with_test_client(|c| c.flags |= client_flag::CONTROL_NOOUTPUT);
        assert_eq!(get(5), Some((false, 0)), "no output");
        stop_client();
    }

    /// The ID of the client that `table_client` puts in the table.
    const TEST_CLIENT: u64 = 7;

    /// Stop a client (nothing happens if it has no state).
    fn stop_client() {
        control_stop_id(ClientId(TEST_CLIENT));
        remove_client();
    }

    /// Take the client out of the table, which drops it.
    fn remove_client() {
        drop(with_state(|st| st.clients.remove(ClientId(TEST_CLIENT))));
    }

    /// A new client in the table of this thread, so that the code that looks a client up by ID
    /// finds it. `remove_client` takes it out and drops it.
    fn table_client() {
        let c = client::new(TEST_CLIENT);
        with_state(|st| st.clients.insert(ClientId(TEST_CLIENT), c, 0));
    }

    /// Run `f` on the client of `table_client`.
    fn with_test_client<R>(f: impl FnOnce(&mut client) -> R) -> R {
        with_state(|st| st.clients.with_mut_any(ClientId(TEST_CLIENT), f))
            .expect("the test client is in the table")
    }

    /// Give a client a control state with no events and a pane (ID 5) with one block of 10 bytes
    /// that was queued at the time `t`. A guard block is open, so a notification is deferred and
    /// no event is needed to write it.
    fn client_with_block(c: &mut client, t: u64) {
        let mut state = ControlState::new();
        state.guard_depth = 1;
        let mut cp = ControlPane::new(window_pane_offset { used: 0 });
        let seq = state.push_block(ControlBlock {
            size: 10,
            line: None,
            t,
        });
        cp.blocks.push_back(seq);
        state.panes.insert(5, cp);
        c.control_state = Some(state);
    }

    /// Run `f` on the control state of the test client.
    fn with_test_state<R>(f: impl FnOnce(&mut ControlState) -> R) -> R {
        with_test_client(|c| {
            f(c.control_state
                .as_deref_mut()
                .expect("the test client has a state"))
        })
    }

    /// Set the flags of the pane (ID 5).
    fn set_pane_flags(flags: i32) {
        with_test_state(|cs| cs.panes.get_mut(&5).expect("the pane is there").flags = flags);
    }

    /// `Ctl::check_age` for the pane (ID 5) of the client.
    fn check_age() -> i32 {
        with_test_client(|c| {
            let mut cs = c.control_state.take().expect("the test client has a state");
            let aged = Ctl {
                c: &mut *c,
                cs: &mut cs,
            }
            .check_age(5);
            c.control_state = Some(cs);
            i32::from(aged)
        })
    }

    /// Whether the pane (ID 5) has no queued block.
    fn pane_blocks_empty() -> bool {
        with_test_state(|cs| cs.panes[&5].blocks.is_empty())
    }

    /// The flags of the pane (ID 5).
    fn pane_flags() -> i32 {
        with_test_state(|cs| cs.panes[&5].flags)
    }

    /// Take the first block off the list of the pane (ID 5; it stays in the list of the client).
    fn forget_first_pane_block() {
        with_test_state(|cs| {
            cs.panes
                .get_mut(&5)
                .expect("the pane is there")
                .blocks
                .pop_front();
        });
    }

    /// Whether the client has no queued block.
    fn all_blocks_empty() -> bool {
        with_test_state(|cs| cs.all_blocks.is_empty())
    }

    /// The text of the first line that is deferred for the client.
    fn first_deferred() -> Option<Vec<u8>> {
        with_test_state(|cs| cs.deferred.front().cloned())
    }

    // The age of the first block of a pane decides what a control client gets: nothing if it is
    // small, a pause of the pane (a client with pause-after) or an exit (a client without it).
    #[test]
    fn control_check_age_pauses_or_ends_a_client_that_is_behind() {
        let now = get_timer();
        // No blocks, or a block that is not older than now, is no age.
        table_client();
        with_test_client(|c| {
            c.flags = client_flag::CONTROL;
            client_with_block(c, now + 100_000);
        });
        assert_eq!(check_age(), 0);
        assert!(!pane_blocks_empty());
        forget_first_pane_block();
        assert_eq!(check_age(), 0);
        stop_client();

        // With pause-after: a block that is younger than the pause age stays.
        table_client();
        with_test_client(|c| {
            c.flags = client_flag::CONTROL | client_flag::CONTROL_PAUSEAFTER;
            c.pause_age = 100_000;
            client_with_block(c, now - 1);
        });
        assert_eq!(check_age(), 0);
        assert_eq!(pane_flags(), 0);
        assert!(!pane_blocks_empty());
        assert!(first_deferred().is_none());
        // The pause age is passed (the block is at least 1 ms old): the pane is paused, its
        // blocks go, and the client is told.
        with_test_client(|c| c.pause_age = 1);
        assert_eq!(check_age(), 1);
        assert_eq!(pane_flags(), CONTROL_PANE_PAUSED);
        assert!(pane_blocks_empty());
        assert!(all_blocks_empty());
        assert_eq!(first_deferred().as_deref(), Some(&b"%pause %5"[..]));
        assert!(!with_test_client(|c| c.flags.intersects(client_flag::EXIT)));
        stop_client();

        // Without pause-after: a block under the maximum age stays.
        table_client();
        with_test_client(|c| {
            c.flags = client_flag::CONTROL;
            client_with_block(c, now - 1);
        });
        assert_eq!(check_age(), 0);
        assert!(!with_test_client(|c| c.flags.intersects(client_flag::EXIT)));
        stop_client();

        // A block over the maximum age ends the client with a message and drops its blocks.
        // The clock counts from the start of the host: a host that is up for less than the
        // maximum age has no such block.
        if now > CONTROL_MAXIMUM_AGE + 10 {
            table_client();
            with_test_client(|c| {
                c.flags = client_flag::CONTROL;
                client_with_block(c, now - CONTROL_MAXIMUM_AGE - 10);
            });
            assert_eq!(check_age(), 1);
            assert!(with_test_client(|c| c.flags.intersects(client_flag::EXIT)));
            assert_eq!(
                with_test_client(|c| c.exit_message.clone()).as_deref(),
                Some(&b"too far behind"[..])
            );
            assert_eq!(pane_flags(), 0);
            assert!(pane_blocks_empty());
            assert!(all_blocks_empty());
            assert!(first_deferred().is_none());
            stop_client();
        }
    }

    // A client that is closed but not freed (it is lost, and holds a reference to itself) still
    // takes notifications, and control_stop works on it: the state is taken out of the client for
    // the stop. The scope of the client table is not left open by either.
    #[test]
    fn a_closed_client_takes_a_notification_and_stops() {
        table_client();
        with_test_client(|c| {
            c.flags = client_flag::CONTROL;
            client_with_block(c, 0);
        });
        with_state(|st| st.clients.close(ClientId(TEST_CLIENT)));
        // A guard block is open: the line is deferred, and no event is needed.
        control_notify_write_bytes_id(ClientId(TEST_CLIENT), b"%x");
        assert_eq!(first_deferred().as_deref(), Some(&b"%x"[..]));
        stop_client();
        // The client is gone: nothing happens, and nothing panics.
        control_notify_write_bytes_id(ClientId(TEST_CLIENT), b"%y");
        control_write_bytes_id(ClientId(TEST_CLIENT), b"%y");
        control_stop_id(ClientId(TEST_CLIENT));
    }

    // The state is out of the client while a function of the scope runs: a function that reads the
    // client by ID there would find no state. After the scope the state is back, also when the
    // function has no work to do.
    #[test]
    fn the_state_is_back_in_the_client_after_a_scope() {
        table_client();
        with_test_client(|c| {
            c.flags = client_flag::CONTROL;
            client_with_block(c, 0);
        });
        // A pane that is not in the session of the client (it has none) is no work.
        control_write_output_id(ClientId(TEST_CLIENT), PaneId(5));
        control_reset_pane(ClientId(TEST_CLIENT), PaneId(5));
        assert!(with_test_client(|c| c.control_state.is_some()));
        assert_eq!(with_test_state(|cs| cs.all_blocks.len()), 1);
        stop_client();
    }
}
