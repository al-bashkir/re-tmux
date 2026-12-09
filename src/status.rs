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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::rc::Rc;

use crate::client_fields;
use crate::format_ptr::{DrawCtx, ScreenDraw};
use crate::options_::*;
use crate::*;

/// Status timer callback (`arg` has the ID of the client in the bits, see `id_bits`). A client
/// that is gone is not changed.
extern "C-unwind" fn status_timer_callback(_fd: i32, _events: i16, arg: *mut c_void) {
    status_timer_fire(id_from_bits(arg));
}

/// Ask for a redraw of the status line of a client that shows neither a message nor a prompt, and
/// set the timer again if `status-interval` is not 0.
fn status_timer_fire(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            cl.status.timer.del();

            let Some(s) = client_session_id(cl) else {
                return;
            };

            if cl.message_string.is_none() && cl.prompt.is_null() {
                cl.flags |= client_flag::REDRAWSTATUS;
            }

            let Some(interval) = st
                .sessions
                .with_any(s, |s| {
                    s.options
                        .as_ref()
                        .map(|oo| oo.get().number("status-interval"))
                })
                .flatten()
            else {
                return;
            };
            let tv = timeval {
                tv_sec: interval,
                tv_usec: 0,
            };

            if tv.tv_sec != 0 {
                cl.status.timer.add(Some(&tv));
            }
            log_debug!("client {:p}, status interval {}", cl, tv.tv_sec);
        })
    });
}

/// Start status timer for client.
pub fn status_timer_start(c: ClientId) {
    let status = with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            if cl.status.timer.initialized() {
                cl.status.timer.del();
            } else {
                cl.status.timer.set(status_timer_callback, id_bits(c));
            }

            client_session_id(cl).and_then(|s| {
                st.sessions
                    .with_any(s, |s| {
                        s.options.as_ref().map(|oo| oo.get().number("status"))
                    })
                    .flatten()
            })
        })
    })
    .flatten();

    if status.is_some_and(|n| n != 0) {
        status_timer_fire(c);
    }
}

/// Start status timer for all clients.
pub fn status_timer_start_all() {
    for c in all_client_ids() {
        status_timer_start(c);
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

/// Get the range at a position of the status lines of a client.
pub fn status_get_range(c: ClientId, x: u32, y: u32) -> Option<style_range> {
    client_fields::with_client(c, |c| {
        style_ranges_get_range(&c.status.entries.get(y as usize)?.ranges, x)
    })
    .flatten()
}

/// Save old status line, for a client in a scope of the client table.
fn status_push_screen_in(st: &ServerState, cl: &mut client) {
    let sx = cl.tty.sx;
    let lines = status_line_size_in(st, cl);
    let sl = &mut cl.status;

    if std::ptr::eq(sl.active, &raw const sl.screen) {
        sl.active = Box::leak(Box::new(screen_new(sx, lines, 0)));
    }
    sl.references += 1;
}

/// Save old status line.
fn status_push_screen(c: ClientId) {
    with_state(|st| {
        st.clients
            .with_mut_any(c, |cl| status_push_screen_in(st, cl))
    });
}

/// Restore old status line, for a client in a scope of the client table.
fn status_pop_screen_in(cl: &mut client) {
    let sl = &mut cl.status;

    sl.references -= 1;
    if sl.references == 0 && !std::ptr::eq(sl.active, &raw const sl.screen) {
        // SAFETY: the active screen is not the own screen, so `status_push_screen_in` made it with
        // `Box::leak`, and nothing else frees it. The pointer is not used after this.
        let mut active = unsafe { Box::from_raw(sl.active) };
        screen_free(&mut active);
        sl.active = &raw mut sl.screen;
    }
}

/// Restore old status line.
fn status_pop_screen(c: ClientId) {
    with_state(|st| st.clients.with_mut_any(c, status_pop_screen_in));
}

/// Initialize status line.
pub unsafe fn status_init(c: *mut client) {
    // SAFETY: the caller gives a live client, and no reference to it is live.
    unsafe {
        let sl = &raw mut (*c).status;

        screen_init(&raw mut (*sl).screen, (*c).tty.sx, 1, 0);
        (*sl).active = &raw mut (*sl).screen;
    }
}

/// Free status line.
pub unsafe fn status_free(c: *mut client) {
    // SAFETY: the caller gives a live client that nothing uses after this call. The entries and
    // the pushed screen belong to the status line, and are freed once.
    unsafe {
        let sl = &raw mut (*c).status;

        for i in 0..(*sl).entries.len() {
            style_ranges_free(&mut (*sl).entries[i].ranges);
            free_((*sl).entries[i].expanded);
        }

        (*sl).timer.del();

        if (*sl).active != &raw mut (*sl).screen {
            screen_free(&mut *(*sl).active);
            free_((*sl).active);
        }
        screen_free(&mut (*sl).screen);
    }
}

/// The cell of `status-style`, then `status-fg` and `status-bg`.
fn status_base_cell(oo: &options, ft: &mut FormatTree) -> grid_cell {
    // SAFETY: an all-zero grid_cell is valid (it is a plain C struct); style_apply sets it.
    let mut gc: grid_cell = unsafe { zeroed() };

    // SAFETY: `oo` is a live options tree; style_apply only reads it. The tree is valid, and
    // nothing else uses it during the call (the reference is a mutable one).
    unsafe {
        style_apply(
            &raw mut gc,
            std::ptr::from_ref(oo).cast_mut(),
            c!("status-style"),
            ft.as_ptr(),
        );
    }
    let fg = oo.number("status-fg") as i32;
    if !COLOUR_DEFAULT(fg) {
        gc.fg = fg;
    }
    let bg = oo.number("status-bg") as i32;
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

/// Draw one status line from the text that was expanded for it; false when it is the same as the
/// last one and not forced.
fn status_draw_line(
    w: &mut DrawCtx,
    base: &grid_cell,
    width: u32,
    line: u32,
    expanded: &[u8],
    entry: &mut style_line_entry,
    force: bool,
) -> bool {
    if !force && entry.expanded_text() == Some(expanded) {
        return false;
    }

    let mut ranges = Vec::new();
    for _ in 0..width {
        w.putc(base, b' ');
    }
    w.cursormove(0, line as i32);
    format_draw_to(w, base, width, expanded, Some(&mut ranges), false);
    style_ranges_set(&mut entry.ranges, ranges);
    entry.set_expanded(expanded);
    true
}

/// What a line of the status area shows.
enum StatusLine {
    /// The line has no template: it is cleared.
    Blank,
    /// The text that the template expanded to, and the cell that the line is drawn on.
    Text(Vec<u8>, grid_cell),
}

/// The templates of the lines of `status-format`, in the options of a session: none if there is
/// no such option, and none for a line that has no value.
///
/// # Safety
/// `oo` points to the options of a live session.
unsafe fn status_format_templates(oo: *mut options, lines: u32) -> Option<Vec<Option<Vec<u8>>>> {
    // SAFETY: as the caller says. The values are copied before any other code runs.
    unsafe {
        let o = options_get(&mut *oo, "status-format");
        if o.is_null() {
            return None;
        }
        Some(
            (0..lines)
                .map(|i| {
                    let ov = options_array_get_index(o, i);
                    (!ov.is_null()).then(|| {
                        CStr::from_ptr((*ov).string_ptr().cast())
                            .to_bytes()
                            .to_vec()
                    })
                })
                .collect(),
        )
    }
}

/// Draw the lines of a status area to the status screen of a client: the lines that changed. The
/// text of the lines is expanded before, so that the code does not use the formats while it holds
/// the client. It gives true if something changed or the draw was forced.
fn status_draw_screen(
    cl: &mut client,
    lines: u32,
    gc: &grid_cell,
    rows: Option<&[StatusLine]>,
) -> bool {
    let sl = &mut cl.status;
    let width = cl.tty.sx;
    let mut force = false;
    let mut changed = false;

    // Set up default colour.
    if !grid_cells_equal(gc, &sl.style) {
        force = true;
        sl.style = *gc;
    }

    // Resize the target screen.
    if sl.screen.grid().sx != width || sl.screen.grid().sy != lines {
        screen_resize(&mut sl.screen, width, lines, false);
        changed = true;
        force = true;
    }
    let mut sd = ScreenDraw::start(&mut sl.screen);
    let w = sd.draw();

    // Write the status lines.
    match rows {
        None => {
            for _ in 0..(width * lines) {
                w.putc(gc, b' ');
            }
        }
        Some(rows) => {
            for (i, row) in rows.iter().enumerate() {
                w.cursormove(0, i as i32);
                match row {
                    StatusLine::Blank => {
                        for _ in 0..width {
                            w.putc(gc, b' ');
                        }
                    }
                    StatusLine::Text(expanded, base) => {
                        let Some(entry) = sl.entries.get_mut(i) else {
                            continue;
                        };
                        if status_draw_line(w, base, width, i as u32, expanded, entry, force) {
                            changed = true;
                        }
                    }
                }
            }
        }
    }
    force || changed
}

/// Draw status line for client.
pub fn status_redraw(c: ClientId) -> i32 {
    log_debug!("status_redraw enter");

    let Some((cflags, sy, session, lines, active)) = with_state(|st| {
        st.clients.with_any(c, |cl| {
            (
                cl.flags,
                cl.tty.sy,
                client_session_id(cl),
                status_line_size_in(st, cl),
                std::ptr::eq(cl.status.active, &raw const cl.status.screen),
            )
        })
    }) else {
        return 1;
    };

    // Shouldn't get here if not the active screen.
    if !active {
        fatalx("not the active screen");
    }

    // No status line?
    if sy == 0 || lines == 0 {
        return 1;
    }
    // A client that has no session shows no status line (C reads a null session).
    let Some(oo) = session
        .and_then(|s| {
            with_state(|st| {
                st.sessions
                    .with_any(s, |s| s.options.as_ref().map(OwnedOptions::as_ptr))
            })
        })
        .flatten()
    else {
        return 1;
    };

    // Create format tree.
    let mut flags = format_flags::FORMAT_STATUS;
    if cflags.intersects(client_flag::STATUSFORCE) {
        flags |= format_flags::FORMAT_FORCE;
    }
    let mut ft = FormatTree::new(Some(c), None, FORMAT_NONE, flags);
    ft.defaults(Some(c), None, None, None);

    // Set up default colour.
    // SAFETY: `oo` is the options of the session of the client. Nothing in this function frees a
    // session or its options.
    let gc = status_base_cell(unsafe { &*oo }, &mut ft);

    // Expand the status lines.
    // SAFETY: as above.
    let templates = unsafe { status_format_templates(oo, lines) };
    let cp = client_ptr_any(c);
    let rows = templates.map(|mut templates| {
        (0..lines)
            .map(|i| {
                // Line 0 is the own bar of retmux when @bar is set.
                // SAFETY: `cp` is the pointer of a client that the table holds.
                let (template, base) = if i == 0
                    && let Some(input) = unsafe { bar_input(cp) }
                {
                    let template = bar_line(&input);
                    // SAFETY: as above.
                    let base = unsafe { bar_base_cell(cp) };
                    // A line with a NUL byte is no template (the text was a C string).
                    (
                        if template.contains(&0) {
                            Vec::new()
                        } else {
                            template
                        },
                        base,
                    )
                } else {
                    let Some(template) = templates.get_mut(i as usize).and_then(Option::take)
                    else {
                        return StatusLine::Blank;
                    };
                    (template, gc)
                };
                let mut expanded = format_expand_tree(ft.tree(), &template, true);
                expanded.truncate(until_nul(&expanded).len());
                StatusLine::Text(expanded, base)
            })
            .collect::<Vec<_>>()
    });

    // Draw them, and say if the status line has changed.
    let redraw = with_state(|st| {
        st.clients
            .with_mut_any(c, |cl| status_draw_screen(cl, lines, &gc, rows.as_deref()))
    });
    i32::from(redraw.unwrap_or(false))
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
    // SAFETY: the caller meets the conditions of `status_message_set_bytes`.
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

/// Set a status line message (adapter for the callers that have a client pointer). The bytes
/// that are not valid UTF-8 stay as they are.
///
/// # Safety
/// `c` is null or points to a live or closed client.
pub unsafe fn status_message_set_bytes(
    c: *mut client,
    delay: i32,
    ignore_styles: i32,
    ignore_keys: bool,
    no_freeze: bool,
    text: &[u8],
) {
    // SAFETY: the caller gives null or a valid client.
    let c = (!c.is_null()).then(|| unsafe { client_id_of(c) });
    status_message_set_id(c, delay, ignore_styles, ignore_keys, no_freeze, text);
}

/// The number of an option of the session of a client, for code that has a reference to the client
/// in a scope of the client table. A client with no session reads the global option.
fn status_session_number(st: &ServerState, cl: &client, name: &str) -> i64 {
    client_session_id(cl)
        .and_then(|s| {
            st.sessions
                .with_any(s, |s| s.options.as_ref().map(|oo| oo.get().number(name)))
        })
        .flatten()
        .unwrap_or_else(|| options_global_s_number(name))
}

/// Set a status line message. The bytes that are not valid UTF-8 stay as they are. A message with
/// no client goes to the log of messages.
pub fn status_message_set_id(
    c: Option<ClientId>,
    mut delay: i32,
    ignore_styles: i32,
    ignore_keys: bool,
    no_freeze: bool,
    text: &[u8],
) {
    let Some(c) = c else {
        // SAFETY: the global options are valid.
        unsafe { server_add_message_bytes(&[b"message: ", text].concat()) };
        return;
    };

    status_message_clear_id(c);
    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            status_push_screen_in(st, cl);
            cl.message_string = Some(text.into());
        })
    });
    let line = [client_name_bytes(c).as_slice(), b" message: ", text].concat();
    // SAFETY: the global options are valid.
    unsafe { server_add_message_bytes(&line) };

    // With delay -1, the display-time option is used; zero means wait for
    // key press; more than zero is the actual delay time in milliseconds.
    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            if delay == -1 {
                delay = status_session_number(st, cl, "display-time") as i32;
            }
            if delay > 0 {
                let tv = timeval {
                    tv_sec: (delay / 1000) as libc::time_t,
                    tv_usec: (delay as libc::suseconds_t % 1000) * (1000 as libc::suseconds_t),
                };

                cl.message_timer.set(status_message_callback, id_bits(c));
                cl.message_timer.add(Some(&tv));
            }

            if delay != 0 {
                cl.message_ignore_keys = ignore_keys as i32;
            }
            cl.message_ignore_styles = ignore_styles;

            if !no_freeze {
                cl.tty.flags |= tty_flags::TTY_FREEZE;
            }
            cl.tty.flags |= tty_flags::TTY_NOCURSOR;
            cl.flags |= client_flag::REDRAWSTATUS;
        })
    });
}

/// Clear status line message.
pub fn status_message_clear_id(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            if cl.message_string.is_none() {
                return;
            }

            cl.message_string = None;

            if cl.prompt.is_null() {
                cl.tty.flags &= !(tty_flags::TTY_NOCURSOR | tty_flags::TTY_FREEZE);
            }
            cl.flags |= CLIENT_ALLREDRAWFLAGS; // was frozen and may have changed

            status_pop_screen_in(cl);
        })
    });
}

/// Clear status line message after timer expires (`arg` has the ID of the client in the bits, see
/// `id_bits`). A client that is gone is not changed.
extern "C-unwind" fn status_message_callback(_fd: i32, _event: i16, arg: *mut c_void) {
    status_message_clear_id(id_from_bits(arg));
}

/// The options of the session of a client, or none if the client has no session or its session
/// has no options (adapter for the style and format code, which read the options through a
/// pointer). The pointer is valid as long as the options are in the session.
fn status_session_options(c: ClientId) -> Option<*mut options> {
    with_state(|st| {
        st.clients.with_any(c, |cl| {
            client_session_id(cl).and_then(|s| {
                st.sessions
                    .with_any(s, |s| s.options.as_ref().map(OwnedOptions::as_ptr))
                    .flatten()
            })
        })
    })
    .flatten()
}

/// Calculate prompt/message area geometry from the style's width and align directives: x offset
/// and available width within the status line. A client with no session has no style: the area is
/// the whole line.
fn status_message_area(c: ClientId) -> (u32, u32) {
    let sx = client_fields::with_client(c, |cl| cl.tty.sx).unwrap_or(0);

    // Get the width and the align of message-style.
    let style = status_session_options(c).and_then(|oo| {
        // SAFETY: `oo` is the options of the session of the client, and nothing in this function
        // frees them. The style is cached in the option, and it is copied before any other code
        // runs.
        let sy = unsafe { options_string_to_style(oo, "message-style", null_mut()) };
        // SAFETY: the result is null or the style in the option, which is valid.
        unsafe { sy.as_ref() }.map(|sy| (sy.width, sy.width_percentage, sy.align))
    });

    // Get width from message-style's width directive.
    let mut w = match style {
        Some((width, percentage, _)) if width >= 0 => {
            if percentage != 0 {
                ((sx as u64 * width as u32 as u64) / 100) as u32
            } else {
                width as u32
            }
        }
        _ => sx,
    };
    if w == 0 || w > sx {
        w = sx;
    }

    // Get horizontal position from message-style's align directive.
    let ax = match style {
        Some((
            _,
            _,
            style_align::STYLE_ALIGN_CENTRE | style_align::STYLE_ALIGN_ABSOLUTE_CENTRE,
        )) => (sx - w) / 2,
        Some((_, _, style_align::STYLE_ALIGN_RIGHT)) => sx - w,
        _ => 0,
    };

    (ax, w)
}

/// Escape # characters in a string so `format_draw` treats them as literal.
fn status_message_escape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        out.push(b);
        if b == b'#' {
            out.push(b'#');
        }
    }
    out
}

/// Give a screen an empty content of a new size, and return the old content.
fn status_screen_replace(s: &mut screen, sx: u32, sy: u32) -> screen {
    let p = std::ptr::from_mut(s);
    // SAFETY: `p` is valid for reads and writes, as it comes from a reference. `screen_take` moves
    // the owners out and leaves zero bytes, and `screen_init` writes a new screen over them with no
    // drop, so nothing is owned twice.
    unsafe {
        let old = screen_take(p);
        screen_init(p, sx, sy, 0);
        old
    }
}

/// Draw a text on the status screen of a client over the copy of its lines, at the position that
/// the message or the prompt uses, for a client in a scope of the client table. It gives true if
/// the screen is not the same as it was.
fn status_draw_over(
    cl: &mut client,
    lines: u32,
    line: u32,
    ax: u32,
    aw: u32,
    gc: &grid_cell,
    text: &[u8],
) -> bool {
    let sx = cl.tty.sx;
    let sl = &mut cl.status;
    // The own screen is the one that the lines are copied from: it is never the one that is drawn.
    if std::ptr::eq(sl.active, &raw const sl.screen) {
        return false;
    }
    // SAFETY: the active screen is not the own screen, so it is the one that
    // `status_push_screen_in` made. Nothing else uses it while the client is borrowed.
    let active = unsafe { &mut *sl.active };
    let mut old = status_screen_replace(active, sx, lines);

    let mut sd = ScreenDraw::start(active);
    let w = sd.draw();
    w.fast_copy(&mut sl.screen, 0, 0, sx, lines);
    w.cursormove(ax as i32, line as i32);
    format_draw_to(w, gc, aw, text, None, false);
    drop(sd);

    let same = grid_compare(active.grid(), old.grid());
    screen_free(&mut old);
    !same
}

/// Draw client message on status line of present else on last line.
pub fn status_message_redraw(c: ClientId) -> i32 {
    let Some((sx, sy, lines, message, ignore_styles)) = with_state(|st| {
        st.clients.with_any(c, |cl| {
            (
                cl.tty.sx,
                cl.tty.sy,
                status_line_size_in(st, cl),
                cl.message_string.clone(),
                cl.message_ignore_styles,
            )
        })
    }) else {
        return 0;
    };
    if sx == 0 || sy == 0 {
        return 0;
    }
    let (Some(message), Some(oo)) = (message, status_session_options(c)) else {
        return 0;
    };

    let lines = lines.max(1);
    let messageline = with_state(|st| {
        st.clients
            .with_any(c, |cl| status_prompt_line_at_in(st, cl))
    })
    .unwrap_or(0)
    .min(lines - 1);

    let (ax, aw) = status_message_area(c);

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(Some(c), None, None, None);
    let mut gc: grid_cell = GRID_DEFAULT_CELL;
    // SAFETY: `oo` is the options of the session of the client, and nothing in this function frees
    // them. The tree is valid, and nothing else uses it during the call.
    unsafe { style_apply(&raw mut gc, oo, c!("message-style"), ft.as_ptr()) };

    // Set #{message} in the format tree. If styles should be ignored in the message
    // content, escape # characters so format_draw treats them as literal text.
    let message = until_nul(&message);
    if ignore_styles != 0 {
        ft.add_bytes("message", &status_message_escape(message));
    } else {
        ft.add_bytes("message", message);
    }
    ft.add("command_prompt", 0);

    // SAFETY: as above. The text of the option is copied before any other code runs.
    let msgfmt = unsafe { (*oo).string("message-format") }.to_vec();
    let expanded = ft.expand_time(&msgfmt);

    let redraw = with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            status_draw_over(cl, lines, messageline, ax, aw, &gc, until_nul(&expanded))
        })
    });
    i32::from(redraw.unwrap_or(false))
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
    // in this call.
    unsafe { server_client_clear_overlay(cp.as_ptr()) };
    status_message_clear_id(c);
    status_prompt_clear_id(c);
    status_push_screen(c);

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

    status_pop_screen(c);
}

/// Update status line prompt with a new prompt string.
pub fn status_prompt_update(c: ClientId, msg: &[u8], input: &[u8]) {
    let Some(id) = status_prompt_id(c) else {
        return;
    };
    prompt_update(id, msg, input);
    server_set_client_flags(c, client_flag::REDRAWSTATUS);
}

/// Get the screen line on which the prompt is drawn, for a client in a scope of the client table.
fn status_prompt_screen_line_in(st: &ServerState, cl: &client) -> u32 {
    let sy = cl.tty.sy;

    if status_session_number(st, cl, "status-position") == 0 {
        return status_prompt_line_at_in(st, cl);
    }
    let n = status_line_size_in(st, cl) - status_prompt_line_at_in(st, cl);
    if n <= sy {
        return sy - n;
    }
    sy.saturating_sub(1)
}

/// Get the screen line on which the prompt is drawn.
fn status_prompt_screen_line(c: ClientId) -> u32 {
    with_state(|st| {
        st.clients
            .with_any(c, |cl| status_prompt_screen_line_in(st, cl))
    })
    .unwrap_or(0)
}

/// Begin the redraw of the prompt, for a client in a scope of the client table: the active screen
/// gets an empty content that has a copy of the status lines. It gives the active screen and its
/// old content, or none if the active screen is the own screen (no prompt is shown then).
fn status_redraw_begin(cl: &mut client, lines: u32) -> Option<(NonNull<screen>, screen)> {
    let sx = cl.tty.sx;
    let sl = &mut cl.status;
    if std::ptr::eq(sl.active, &raw const sl.screen) {
        return None;
    }
    // SAFETY: the active screen is not the own screen, so it is the one that
    // `status_push_screen_in` made. Nothing else uses it while the client is borrowed.
    let active = unsafe { &mut *sl.active };
    let old = status_screen_replace(active, sx, lines);

    let mut sd = ScreenDraw::start(active);
    sd.draw().fast_copy(&mut sl.screen, 0, 0, sx, lines);
    drop(sd);
    Some((NonNull::from(active), old))
}

/// Draw client prompt on status line of present else on last line.
pub fn status_prompt_redraw(c: ClientId) -> i32 {
    let Some((sx, sy, lines, prompt, mut cursor)) = with_state(|st| {
        st.clients.with_any(c, |cl| {
            (
                cl.tty.sx,
                cl.tty.sy,
                status_line_size_in(st, cl),
                cl.prompt_id,
                cl.status.prompt_cx,
            )
        })
    }) else {
        return 0;
    };
    if sx == 0 || sy == 0 {
        return 0;
    }

    let lines = lines.max(1);
    let promptline = with_state(|st| {
        st.clients
            .with_any(c, |cl| status_prompt_line_at_in(st, cl))
    })
    .unwrap_or(0)
    .min(lines - 1);

    let (ax, aw) = status_message_area(c);

    let Some(Some((active, mut old))) = with_state(|st| {
        st.clients
            .with_mut_any(c, |cl| status_redraw_begin(cl, lines))
    }) else {
        return 0;
    };

    // The prompt code expands formats, so the client is not held while it draws.
    {
        // SAFETY: the active screen is the one that `status_push_screen_in` made, and it stays
        // until the prompt is removed. The prompt code draws to the context only, and nothing
        // else uses the screen during the draw.
        let sd = ScreenDraw::start(unsafe { &mut *active.as_ptr() });
        if let Some(id) = prompt {
            let mut pdd = prompt_draw_data {
                ctx: sd.ctx_ptr(),
                area_x: ax,
                area_width: aw,
                prompt_line: promptline,
                cursor_x: &raw mut cursor,
            };
            // SAFETY: the context is started, and the cursor is a local.
            unsafe { prompt_draw_id(id, &mut pdd) };
        }
    }

    let same = with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            cl.status.prompt_cx = cursor;
            // SAFETY: as above.
            grid_compare(unsafe { active.as_ref() }.grid(), old.grid())
        })
    })
    .unwrap_or(true);
    screen_free(&mut old);
    i32::from(!same)
}

/// Work out the tty cursor position for the prompt: the column and the line.
pub fn status_prompt_cursor(c: ClientId) -> (u32, u32) {
    let cx = client_fields::with_client(c, |cl| cl.status.prompt_cx).unwrap_or(0);
    (cx, status_prompt_screen_line(c))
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

    // The callback can set another prompt: this one is then freed and the host leaves it.
    let mut redraw = false;
    let result = if KEYC_IS_MOUSE(key) {
        let Some(m) = m.filter(|m| {
            MOUSE_BUTTONS(m.b) == MOUSE_BUTTON_1
                && !MOUSE_DRAG(m.b)
                && !MOUSE_RELEASE(m.b)
                && m.y == status_prompt_screen_line(c)
        }) else {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        };
        let (ax, aw) = status_message_area(c);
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
