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
use std::rc::Rc;

use crate::client_fields;
use crate::options_::*;
use crate::*;

/// Status timer callback.
unsafe extern "C-unwind" fn status_timer_callback(_fd: i32, _events: i16, c: NonNull<client>) {
    unsafe {
        let c = c.as_ptr();
        let s: *mut session = (*c).session;

        evtimer_del(&raw mut (*c).status.timer);

        if s.is_null() {
            return;
        }

        if (*c).message_string.is_null() && (*c).prompt.is_null() {
            (*c).flags |= client_flag::REDRAWSTATUS;
        }

        let mut tv: timeval = zeroed();
        timerclear(&raw mut tv);
        tv.tv_sec = options_get_number_((*s).options_ptr(), "status-interval");

        if tv.tv_sec != 0 {
            evtimer_add(&raw mut (*c).status.timer, &raw const tv);
        }
        log_debug!("client {:p}, status interval {}", c, tv.tv_sec);
    }
}

/// Start status timer for client.
pub unsafe fn status_timer_start(c: NonNull<client>) {
    unsafe {
        let s: *mut session = (*c.as_ptr()).session;

        if event_initialized(&raw mut (*c.as_ptr()).status.timer) != 0 {
            evtimer_del(&raw mut (*c.as_ptr()).status.timer);
        } else {
            evtimer_set(
                &raw mut (*c.as_ptr()).status.timer,
                status_timer_callback,
                c,
            );
        }

        if !s.is_null() && options_get_number_((*s).options_ptr(), "status") != 0 {
            status_timer_callback(-1, 0, c);
        }
    }
}

/// Start status timer for all clients.
pub unsafe fn status_timer_start_all() {
    unsafe {
        for c in all_clients() {
            status_timer_start(c);
        }
    }
}

/// Update the status cache of a session from its options. A session that has no options (after
/// `session_free` took them) is not changed.
pub fn status_update_cache_of(s: &mut session) {
    let Some(oo) = s.options.as_ref().map(OwnedOptions::get) else {
        return;
    };
    let statuslines = oo.number("status") as u32;
    let statusat = if statuslines == 0 {
        -1
    } else {
        i32::from(oo.number("status-position") != 0)
    };
    s.statuslines = statuslines;
    s.statusat = statusat;
}

/// Update status cache (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a valid session, and no reference to it is live.
pub unsafe fn status_update_cache(s: *mut session) {
    // SAFETY: the caller gives a valid session.
    status_update_cache_of(unsafe { &mut *s });
}

/// Get screen line of status line, for code that has a reference to the client in a scope of the
/// client table (the session is read through the session table). -1 means off, also for a client
/// that has no session (C reads a null session).
pub fn status_at_line_in(st: &ServerState, c: &client) -> i32 {
    if c.flags
        .intersects(client_flag::STATUSOFF | client_flag::CONTROL)
    {
        return -1;
    }
    let Some(statusat) = client_session_id(c).and_then(|s| st.sessions.with_any(s, |s| s.statusat))
    else {
        return -1;
    };
    if statusat != 1 {
        return statusat;
    }
    c.tty.sy as i32 - status_line_size_in(st, c) as i32
}

/// Get screen line of status line (adapter for the code that has a client pointer). -1 means off.
///
/// # Safety
/// `c` points to a live client with a session, and no reference to it is live that a read through
/// this pointer breaks.
pub unsafe fn status_at_line(c: *mut client) -> i32 {
    // SAFETY: the caller gives a valid client. Only the table of sessions is read.
    with_state(|st| status_at_line_in(st, unsafe { &*c }))
}

/// Get size of status line for a client, as `status_line_size`, for code that has a reference to
/// the client in a scope of the client table: the session is read through the session table.
pub fn status_line_size_in(st: &ServerState, c: &client) -> u32 {
    if c.flags
        .intersects(client_flag::STATUSOFF | client_flag::CONTROL)
    {
        return 0;
    }
    client_session_id(c)
        .and_then(|s| st.sessions.with_any(s, |s| s.statuslines))
        .unwrap_or_else(|| options_global_s_number("status") as u32)
}

/// Get size of status line for client's session (adapter for the code that has a client pointer).
/// 0 means off.
///
/// # Safety
/// `c` points to a live client, and no reference to it is live that a read through this pointer
/// breaks.
pub unsafe fn status_line_size(c: *mut client) -> u32 {
    // SAFETY: the caller gives a valid client. Only the table of sessions is read.
    with_state(|st| status_line_size_in(st, unsafe { &*c }))
}

/// Get the prompt line number for client's session, for code that has a reference to the client
/// in a scope of the client table. 1 means at the bottom.
fn status_prompt_line_at_in(st: &ServerState, c: &client) -> u32 {
    let lines = status_line_size_in(st, c);
    if lines == 0 {
        return 0;
    }
    let line = client_session_id(c)
        .and_then(|s| {
            st.sessions.with_any(s, |s| {
                s.options.as_ref().map(|oo| oo.get().number("message-line"))
            })
        })
        .flatten()
        // A client with no session shows the global option, as it shows the global `status`.
        .unwrap_or_else(|| options_global_s_number("message-line")) as u32;
    if line >= lines {
        return lines - 1;
    }
    line
}

/// Get the prompt line number for client's session (adapter for the code that has a client
/// pointer).
///
/// # Safety
/// `c` points to a live client, and no reference to it is live that a read through this pointer
/// breaks.
unsafe fn status_prompt_line_at(c: *mut client) -> u32 {
    // SAFETY: the caller gives a valid client. Only the table of sessions is read.
    with_state(|st| status_prompt_line_at_in(st, unsafe { &*c }))
}

/// Get the range at a position of the status lines of a client.
pub fn status_get_range(c: ClientId, x: u32, y: u32) -> Option<style_range> {
    client_fields::with_client(c, |c| {
        style_ranges_get_range(&c.status.entries.get(y as usize)?.ranges, x)
    })
    .flatten()
}

/// Save old status line.
unsafe fn status_push_screen(c: *mut client) {
    unsafe {
        let sl = &raw mut (*c).status;

        if (*sl).active == &raw mut (*sl).screen {
            (*sl).active = Box::leak(Box::new(zeroed())) as *mut screen;
            screen_init((*sl).active, (*c).tty.sx, status_line_size(c), 0);
        }
        (*sl).references += 1;
    }
}

/// Restore old status line.
unsafe fn status_pop_screen(c: *mut client) {
    unsafe {
        let sl = &raw mut (*c).status;

        (*sl).references -= 1;
        if (*sl).references == 0 {
            screen_free(&mut *(*sl).active);
            free_((*sl).active);
            (*sl).active = &raw mut (*sl).screen;
        }
    }
}

/// Initialize status line.
pub unsafe fn status_init(c: *mut client) {
    unsafe {
        let sl = &raw mut (*c).status;

        screen_init(&raw mut (*sl).screen, (*c).tty.sx, 1, 0);
        (*sl).active = &raw mut (*sl).screen;
    }
}

/// Free status line.
pub unsafe fn status_free(c: *mut client) {
    unsafe {
        let sl = &raw mut (*c).status;

        for i in 0..(*sl).entries.len() {
            style_ranges_free(&mut (*sl).entries[i].ranges);
            free_((*sl).entries[i].expanded);
        }

        if event_initialized(&raw mut (*sl).timer) != 0 {
            evtimer_del(&raw mut (*sl).timer);
        }

        if (*sl).active != &raw mut (*sl).screen {
            screen_free(&mut *(*sl).active);
            free_((*sl).active);
        }
        screen_free(&mut (*sl).screen);
    }
}

/// The cell of `status-style`, then `status-fg` and `status-bg`.
pub unsafe fn status_base_cell(oo: &options, ft: *mut format_tree) -> grid_cell {
    // SAFETY: an all-zero grid_cell is valid (it is a plain C struct); style_apply sets it.
    let mut gc: grid_cell = unsafe { zeroed() };

    // SAFETY: `oo` is a live options tree; style_apply only reads it.
    unsafe {
        style_apply(
            &raw mut gc,
            std::ptr::from_ref(oo).cast_mut(),
            c!("status-style"),
            ft,
        );
    }
    // SAFETY: `oo` is a live options tree.
    let fg = unsafe { options_get_number_(oo, "status-fg") } as i32;
    if !COLOUR_DEFAULT(fg) {
        gc.fg = fg;
    }
    // SAFETY: as above.
    let bg = unsafe { options_get_number_(oo, "status-bg") } as i32;
    if !COLOUR_DEFAULT(bg) {
        gc.bg = bg;
    }
    gc
}

impl style_line_entry {
    /// The text that the line was last drawn from, or none if it was not drawn yet.
    fn expanded_text(&self) -> Option<&[u8]> {
        // SAFETY: `expanded` is null, or a C string that `set_expanded` made and nothing frees
        // until the entry sets it again or `status_free` frees it.
        unsafe { cstr_bytes(self.expanded) }
    }

    /// Keep the text that the line is drawn from.
    fn set_expanded(&mut self, text: &[u8]) {
        // SAFETY: the old text is null or a C string that this function made, and nothing reads it
        // after this.
        unsafe { free_(self.expanded) };
        self.expanded = xstrdup_bytes(text).as_ptr();
    }
}

/// Draw one status line from `template`; false when it is the same as the last one and not forced.
pub fn status_draw_line(
    ctx: &mut screen_write_ctx,
    base: &grid_cell,
    width: u32,
    line: u32,
    template: &[u8],
    entry: &mut style_line_entry,
    ft: &format_tree,
    force: bool,
) -> bool {
    let expanded = format_expand_tree(ft, template, true);
    let expanded = until_nul(&expanded);
    if !force && entry.expanded_text() == Some(expanded) {
        return false;
    }

    let mut ranges = Vec::new();
    // SAFETY: `ctx` is a started write context of a screen of a client, and `base` is a cell.
    // `format_draw` reads the text up to its NUL, and gives the ranges to the vector.
    unsafe {
        for _ in 0..width {
            screen_write_putc(ctx, base, b' ');
        }
        screen_write_cursormove(ctx, 0, line as i32, 0);

        format_draw(ctx, base, width, expanded, &raw mut ranges, 0);
    }
    style_ranges_set(&mut entry.ranges, ranges);
    entry.set_expanded(expanded);
    true
}

/// Draw status line for client.
pub unsafe fn status_redraw(c: *mut client) -> i32 {
    unsafe {
        let sl = &raw mut (*c).status;
        // style_line_entry *sle;
        let s = (*c).session;
        let mut ctx: screen_write_ctx = zeroed();

        // u_int lines, i, n;

        let width = (*c).tty.sx;

        let mut force = false;
        let mut changed = false;

        // int flags, force = 0, changed = 0, fg, bg;

        // struct options_entry *o;
        // union options_value *ov;
        // struct format_tree *ft;
        // char *expanded;

        log_debug!("status_redraw enter");

        // Shouldn't get here if not the active screen.
        if (*sl).active != &raw mut (*sl).screen {
            fatalx("not the active screen");
        }

        // No status line?
        let lines = status_line_size(c);
        if (*c).tty.sy == 0 || lines == 0 {
            return 1;
        }

        // Create format tree.
        let mut flags = format_flags::FORMAT_STATUS;
        if (*c).flags.intersects(client_flag::STATUSFORCE) {
            flags |= format_flags::FORMAT_FORCE;
        }
        let ft = format_create(c, null_mut(), FORMAT_NONE, flags);
        format_defaults(ft, c, None, None, None);

        // Set up default colour.
        let gc = status_base_cell(&*(*s).options_ptr(), ft);
        if !grid_cells_equal(&gc, &(*sl).style) {
            force = true;
            memcpy__(&raw mut (*sl).style, &raw const gc);
        }

        // Resize the target screen.
        if screen_size_x(&raw mut (*sl).screen) != width
            || screen_size_y(&raw mut (*sl).screen) != lines
        {
            screen_resize(&mut (*sl).screen, width, lines, false);
            changed = true;
            force = true;
        }
        screen_write_start(&raw mut ctx, &raw mut (*sl).screen);

        // Write the status lines.
        let o = options_get(&mut *(*s).options_ptr(), "status-format");
        if o.is_null() {
            for _ in 0..(width * lines) {
                screen_write_putc(&raw mut ctx, &raw const gc, b' ');
            }
        } else {
            for i in 0..lines {
                screen_write_cursormove(&raw mut ctx, 0, i as i32, 0);

                // Line 0 is the own bar of retmux when @bar is set.
                if i == 0
                    && let Some(input) = bar_input(c)
                {
                    let template = CString::new(bar_line(&input)).unwrap_or_default();
                    if status_draw_line(
                        &mut ctx,
                        &bar_base_cell(c),
                        width,
                        i,
                        template.to_bytes(),
                        &mut (*sl).entries[i as usize],
                        &*ft,
                        force,
                    ) {
                        changed = true;
                    }
                    continue;
                }

                let ov = options_array_get_index(o, i);
                if ov.is_null() {
                    for _ in 0..width {
                        screen_write_putc(&raw mut ctx, &raw const gc, b' ');
                    }
                    continue;
                }
                let template = CStr::from_ptr((*ov).string_ptr().cast());
                if status_draw_line(
                    &mut ctx,
                    &gc,
                    width,
                    i,
                    template.to_bytes(),
                    &mut (*sl).entries[i as usize],
                    &*ft,
                    force,
                ) {
                    changed = true;
                }
            }
        }
        screen_write_stop(&raw mut ctx);

        // Free the format tree.
        format_free(ft);

        // Return if the status line has changed.
        // log_debug("%s exit: force=%d, changed=%d", __func__, force, changed);
        (force || changed) as i32
    }
}

macro_rules! status_message_set {
   ($c:expr, $delay:expr, $ignore_styles:expr, $ignore_keys:expr, $no_freeze:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::status::status_message_set_($c, $delay, $ignore_styles, $ignore_keys, $no_freeze, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use status_message_set;

/// Set a status line message (adapter for the callers that have text).
pub unsafe fn status_message_set_(
    c: *mut client,
    delay: i32,
    ignore_styles: i32,
    ignore_keys: bool,
    no_freeze: bool,
    args: std::fmt::Arguments,
) {
    unsafe {
        status_message_set_bytes(
            c,
            delay,
            ignore_styles,
            ignore_keys,
            no_freeze,
            args.to_string().as_bytes(),
        );
    }
}

/// Set a status line message. The bytes that are not valid UTF-8 stay as they are.
pub unsafe fn status_message_set_bytes(
    c: *mut client,
    mut delay: i32,
    ignore_styles: i32,
    ignore_keys: bool,
    no_freeze: bool,
    text: &[u8],
) {
    unsafe {
        let mut tv: timeval = zeroed();

        // log_debug("%s: %s", __func__, s);

        if c.is_null() {
            server_add_message_bytes(&[b"message: ", text].concat());
            return;
        }

        status_message_clear(NonNull::new_unchecked(c));
        status_push_screen(c);
        let mut s = Vec::with_capacity(text.len() + 1);
        s.extend_from_slice(text);
        s.push(b'\0');
        (*c).message_string = s.leak().as_mut_ptr();
        let name = cstr_bytes((*c).name).unwrap_or(b"(null)");
        server_add_message_bytes(&[name, b" message: ", text].concat());

        // With delay -1, the display-time option is used; zero means wait for
        // key press; more than zero is the actual delay time in milliseconds.
        if delay == -1 {
            delay = options_get_number_((*(*c).session).options_ptr(), "display-time") as i32;
        }
        if delay > 0 {
            tv.tv_sec = (delay / 1000) as libc::time_t;
            tv.tv_usec = (delay as libc::suseconds_t % 1000) * (1000 as libc::suseconds_t);

            if event_initialized(&raw mut (*c).message_timer) != 0 {
                evtimer_del(&raw mut (*c).message_timer);
            }
            evtimer_set(
                &raw mut (*c).message_timer,
                status_message_callback,
                NonNull::new_unchecked(c),
            );

            evtimer_add(&raw mut (*c).message_timer, &raw mut tv);
        }

        if delay != 0 {
            (*c).message_ignore_keys = ignore_keys as i32;
        }
        (*c).message_ignore_styles = ignore_styles;

        if !no_freeze {
            (*c).tty.flags |= tty_flags::TTY_FREEZE;
        }
        (*c).tty.flags |= tty_flags::TTY_NOCURSOR;
        (*c).flags |= client_flag::REDRAWSTATUS;
    }
}

/// Clear status line message.
pub unsafe fn status_message_clear(c: NonNull<client>) {
    unsafe {
        let c = c.as_ptr();
        if (*c).message_string.is_null() {
            return;
        }

        free_((*c).message_string);
        (*c).message_string = null_mut();

        if (*c).prompt.is_null() {
            (*c).tty.flags &= !(tty_flags::TTY_NOCURSOR | tty_flags::TTY_FREEZE);
        }
        (*c).flags |= CLIENT_ALLREDRAWFLAGS; // was frozen and may have changed

        status_pop_screen(c);
    }
}

/// Clear status line message after timer expires.
unsafe extern "C-unwind" fn status_message_callback(_fd: i32, _event: i16, data: NonNull<client>) {
    unsafe {
        status_message_clear(data);
    }
}

/// Calculate prompt/message area geometry from the style's width and align directives: x offset
/// and available width within the status line.
unsafe fn status_message_area(c: *mut client) -> (u32, u32) {
    unsafe {
        let s = (*c).session;
        let sx = (*c).tty.sx;

        // Get width from message-style's width directive.
        let sy = options_string_to_style((*s).options_ptr(), "message-style", null_mut());
        let mut w = if !sy.is_null() && (*sy).width >= 0 {
            if (*sy).width_percentage != 0 {
                ((sx as u64 * (*sy).width as u32 as u64) / 100) as u32
            } else {
                (*sy).width as u32
            }
        } else {
            sx
        };
        if w == 0 || w > sx {
            w = sx;
        }

        // Get horizontal position from message-style's align directive.
        let ax = if sy.is_null() {
            0
        } else {
            match (*sy).align {
                style_align::STYLE_ALIGN_CENTRE | style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => {
                    (sx - w) / 2
                }
                style_align::STYLE_ALIGN_RIGHT => sx - w,
                _ => 0,
            }
        };

        (ax, w)
    }
}

/// Escape # characters in a string so `format_draw` treats them as literal.
fn status_message_escape(s: &str) -> String {
    s.replace('#', "##")
}

/// Draw client message on status line of present else on last line.
pub unsafe fn status_message_redraw(c: *mut client) -> i32 {
    unsafe {
        let sl = &raw mut (*c).status;
        let mut ctx: screen_write_ctx = zeroed();
        let s = (*c).session;
        // size_t len;
        // u_int lines, offset, messageline;
        let mut gc: grid_cell = zeroed();

        if (*c).tty.sx == 0 || (*c).tty.sy == 0 {
            return 0;
        }
        let mut old_screen = screen_take((*sl).active);

        let mut lines = status_line_size(c);
        if lines <= 1 {
            lines = 1;
        }
        screen_init((*sl).active, (*c).tty.sx, lines, 0);

        let mut messageline = status_prompt_line_at(c);
        if messageline > lines - 1 {
            messageline = lines - 1;
        }

        let (ax, aw) = status_message_area(c);

        let ft = format_create_defaults(null_mut(), c, null_mut(), null_mut(), null_mut());
        style_apply(&raw mut gc, (*s).options_ptr(), c!("message-style"), ft);

        // Set #{message} in the format tree. If styles should be ignored in the message
        // content, escape # characters so format_draw treats them as literal text.
        if (*c).message_ignore_styles != 0 {
            format_add!(
                ft,
                "message",
                "{}",
                status_message_escape(&cstr_to_str((*c).message_string))
            );
        } else {
            format_add!(ft, "message", "{}", _s((*c).message_string));
        }
        format_add!(ft, "command_prompt", "{}", 0);

        let msgfmt = options_get_string((*s).options_ptr(), "message-format");
        let expanded = format_expand_time(ft, msgfmt);
        format_free(ft);

        screen_write_start(&raw mut ctx, (*sl).active);
        screen_write_fast_copy(
            &raw mut ctx,
            &raw mut (*sl).screen,
            0,
            0,
            (*c).tty.sx,
            lines,
        );
        screen_write_cursormove(&raw mut ctx, ax as i32, messageline as i32, 0);
        format_draw(
            &raw mut ctx,
            &raw const gc,
            aw,
            cstr_to_str(expanded).as_bytes(),
            null_mut(),
            0,
        );
        screen_write_stop(&raw mut ctx);

        free_(expanded);

        if grid_compare(
            &*screen_grid((*sl).active),
            &*screen_grid(&raw const old_screen),
        ) {
            screen_free(&mut old_screen);
            return 0;
        }
        screen_free(&mut old_screen);
        1
    }
}

/// Set the prompt of a client: the ID and the mirror pointer that other files read (the only
/// writer of both). A client that is gone is not changed.
fn status_store_prompt(c: ClientId, id: Option<PromptId>) {
    let mirror = id.map_or(null_mut(), prompt_ptr);
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.prompt_id = id;
            c.prompt = mirror;
        })
    });
}

/// The prompt of a client, if it has one.
fn status_prompt_id(c: ClientId) -> Option<PromptId> {
    with_state(|st| st.clients.with_any(c, |c| c.prompt_id)).flatten()
}

/// Does the client have a status prompt?
pub fn status_prompt_has(c: ClientId) -> bool {
    status_prompt_id(c).is_some()
}

/// Accept prompt immediately.
fn status_prompt_accept(c: ClientId) -> cmd_retval {
    if status_prompt_id(c).is_some() {
        status_prompt_key_id(c, 'y' as key_code, None);
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Enable status line prompt. The handler owns the callbacks and what they use; its drop is the
/// free callback. A client that is not in the table gets no prompt.
pub fn status_prompt_set(
    c: ClientId,
    fs: Option<cmd_find_state>,
    msg: &[u8],
    input: &[u8],
    handler: Rc<dyn PromptHandler>,
    flags: prompt_flags,
    prompt_type: prompt_type,
) {
    let cp = client_ptr_any(c);
    let Some(cp) = NonNull::new(cp) else {
        return;
    };
    // SAFETY: `cp` is the pointer of a client that the table holds, and nothing frees the client
    // in these calls.
    unsafe {
        server_client_clear_overlay(cp.as_ptr());
        status_message_clear(cp);
    }
    status_prompt_clear_id(c);
    // SAFETY: as above.
    unsafe { status_push_screen(cp.as_ptr()) };

    let mut pd = prompt_create_data::new();
    prompt_set_options_id(&mut pd, client_flags_and_session(c).and_then(|(_, s)| s));
    pd.fs = fs;
    pd.prompt = msg.to_vec();
    pd.input = input.to_vec();
    pd.type_ = prompt_type;
    pd.flags = flags;
    pd.handler = Some(handler);
    let id = prompt_create(&pd);
    status_store_prompt(c, Some(id));

    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            if !flags.intersects(prompt_flags::PROMPT_INCREMENTAL)
                && !flags.intersects(prompt_flags::PROMPT_NOFREEZE)
            {
                c.tty.flags |= tty_flags::TTY_FREEZE;
            }
            c.flags |= client_flag::REDRAWSTATUS;
        })
    });

    prompt_incremental_start(id, Some(c));

    // No caller of the status prompt gives PROMPT_ACCEPT: the modes have their own accept.
    if flags.intersects(prompt_flags::PROMPT_SINGLE)
        && flags.intersects(prompt_flags::PROMPT_ACCEPT)
    {
        cmdq_append_id(
            Some(c),
            cmdq_new_callback("status_prompt_accept", move |_| status_prompt_accept(c)),
        );
    }
}

/// Remove status line prompt.
pub fn status_prompt_clear_id(c: ClientId) {
    let Some(id) = status_prompt_id(c) else {
        return;
    };

    // The free callback runs with no prompt on the client.
    status_store_prompt(c, None);
    prompt_free(id);

    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.tty.flags &= !(tty_flags::TTY_NOCURSOR | tty_flags::TTY_FREEZE);
            c.flags |= CLIENT_ALLREDRAWFLAGS; // was frozen and may have changed
        })
    });

    let cp = client_ptr_any(c);
    if !cp.is_null() {
        // SAFETY: `cp` is the pointer of a client that the table holds.
        unsafe { status_pop_screen(cp) };
    }
}

/// Remove status line prompt (adapter for the code that has a client pointer).
///
/// # Safety
/// `c` points to a live client.
pub unsafe fn status_prompt_clear(c: *mut client) {
    // SAFETY: the caller gives a live client.
    status_prompt_clear_id(unsafe { client_id_of(c) });
}

/// Update status line prompt with a new prompt string.
pub fn status_prompt_update(c: ClientId, msg: &[u8], input: &[u8]) {
    let Some(id) = status_prompt_id(c) else {
        return;
    };
    prompt_update(id, msg, input);
    server_set_client_flags(c, client_flag::REDRAWSTATUS);
}

/// Get the screen line on which the prompt is drawn.
unsafe fn status_prompt_screen_line(c: *mut client) -> u32 {
    unsafe {
        let tty = &raw mut (*c).tty;

        if options_get_number_((*(*c).session).options_ptr(), "status-position") == 0 {
            return status_prompt_line_at(c);
        }
        let n = status_line_size(c) - status_prompt_line_at(c);
        if n <= (*tty).sy {
            return (*tty).sy - n;
        }
        (*tty).sy.saturating_sub(1)
    }
}

/// Draw client prompt on status line of present else on last line.
pub unsafe fn status_prompt_redraw(c: *mut client) -> i32 {
    unsafe {
        let sl = &raw mut (*c).status;
        let mut ctx: screen_write_ctx = zeroed();

        if (*c).tty.sx == 0 || (*c).tty.sy == 0 {
            return 0;
        }
        let mut old_screen = screen_take((*sl).active);

        let mut lines = status_line_size(c);
        if lines <= 1 {
            lines = 1;
        }
        screen_init((*sl).active, (*c).tty.sx, lines, 0);

        let mut promptline = status_prompt_line_at(c);
        if promptline > lines - 1 {
            promptline = lines - 1;
        }

        let (ax, aw) = status_message_area(c);

        screen_write_start(&raw mut ctx, (*sl).active);
        screen_write_fast_copy(
            &raw mut ctx,
            &raw mut (*sl).screen,
            0,
            0,
            (*c).tty.sx,
            lines,
        );

        let mut pdd = prompt_draw_data {
            ctx: &raw mut ctx,
            area_x: ax,
            area_width: aw,
            prompt_line: promptline,
            cursor_x: &raw mut (*sl).prompt_cx,
        };
        if let Some(id) = (*c).prompt_id {
            prompt_draw_id(id, &mut pdd);
        }

        screen_write_stop(&raw mut ctx);

        if grid_compare(
            &*screen_grid((*sl).active),
            &*screen_grid(&raw const old_screen),
        ) {
            screen_free(&mut old_screen);
            return 0;
        }
        screen_free(&mut old_screen);
        1
    }
}

/// Work out the tty cursor position for the prompt: the column and the line.
pub unsafe fn status_prompt_cursor(c: *mut client) -> (u32, u32) {
    unsafe { ((*c).status.prompt_cx, status_prompt_screen_line(c)) }
}

/// Handle keys in prompt. `m` is the mouse event of a mouse key: a click of the first button on
/// the line of the prompt moves the cursor or takes a completion.
pub fn status_prompt_key_id(
    c: ClientId,
    key: key_code,
    m: Option<mouse_event>,
) -> prompt_key_result {
    let Some(id) = status_prompt_id(c) else {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    };
    let cp = client_ptr_any(c);

    // The callback can set another prompt: this one is then freed and the host leaves it.
    let mut redraw = false;
    let result = if KEYC_IS_MOUSE(key) {
        // SAFETY: `cp` is the pointer of a client that the table holds; the functions read it.
        let line = || unsafe { status_prompt_screen_line(cp) };
        let Some(m) = m.filter(|m| {
            MOUSE_BUTTONS(m.b) == MOUSE_BUTTON_1
                && !MOUSE_DRAG(m.b)
                && !MOUSE_RELEASE(m.b)
                && m.y == line()
        }) else {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        };
        // SAFETY: as above.
        let (ax, aw) = unsafe { status_message_area(cp) };
        prompt_mouse(id, m.x, ax, aw, &mut redraw)
    } else {
        prompt_key(id, Some(c), key, &mut redraw)
    };
    if redraw && status_prompt_id(c).is_some() {
        server_set_client_flags(c, client_flag::REDRAWSTATUS);
    }
    if prompt_closed(id) {
        status_prompt_clear_id(c);
    }
    result
}

/// Handle keys in prompt (adapter for the code that has a client pointer and a pointer to the
/// mouse event: `m` is null for a key that is not a mouse key).
///
/// # Safety
/// `c` points to a live client. `m` is null or points to a valid mouse event.
pub unsafe fn status_prompt_key(
    c: *mut client,
    key: key_code,
    m: *mut mouse_event,
) -> prompt_key_result {
    // SAFETY: the caller gives a live client and a null or valid event.
    unsafe { status_prompt_key_id(client_id_of(c), key, (!m.is_null()).then(|| *m)) }
}
