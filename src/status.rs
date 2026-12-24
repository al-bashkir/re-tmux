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

//! The status line, the message and the prompt. They are used by the client ID, and the options
//! are read by the session ID.
#![forbid(unsafe_code)]

use std::rc::Rc;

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

            if cl.message_string.is_none() && cl.prompt_id.is_none() {
                cl.flags |= client_flag::REDRAWSTATUS;
            }

            let Some(interval) = st
                .sessions
                .with_any(s, |s| {
                    s.options.as_deref().map(|oo| oo.number("status-interval"))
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
                        s.options
                            .as_deref()
                            .map(|oo| oo.number("status") != 0 || oo.number("side-status") != 0)
                    })
                    .flatten()
            })
        })
    })
    .flatten();

    if status == Some(true) {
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
    let Some(oo) = s.options.as_deref() else {
        return;
    };
    let statuslines = oo.number("status") as u32;
    let statusat = if statuslines == 0 {
        -1
    } else {
        i32::from(oo.number("status-position") != 0)
    };
    s.sidestatusat = match oo.number("side-status") {
        1 => 0,
        2 => 1,
        _ => -1,
    };
    s.sidestatuswidth = oo.number("side-status-width") as u32;
    s.statuslines = statuslines;
    s.statusat = statusat;
}

/// Update the status cache of a session by its ID. A session that is gone is not changed.
pub fn status_update_cache_id(s: SessionId) {
    with_state(|st| st.sessions.with_mut_any(s, status_update_cache_of));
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

/// Is `status-position` of the session of a client `top`? It is also so when the status line is
/// off. False for a client that is gone or has no session.
pub fn status_position_top(c: ClientId) -> bool {
    with_state(|st| {
        let s = st.clients.with_any(c, client_session_id)??;
        st.sessions.with_any(s, |s| {
            s.options.as_deref().map(|oo| oo.number("status-position"))
        })?
    }) == Some(0)
}

/// Get screen line of status line of a client by its ID. -1 means off (also for a client that is
/// gone).
pub fn status_at_line_id(c: ClientId) -> i32 {
    with_state(|st| st.clients.with_any(c, |cl| status_at_line_in(st, cl))).unwrap_or(-1)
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

/// Get size of status line for the session of a client by its ID. 0 means off (also for a client
/// that is gone).
pub fn status_line_size_id(c: ClientId) -> u32 {
    with_state(|st| st.clients.with_any(c, |cl| status_line_size_in(st, cl))).unwrap_or(0)
}

/// The side status line of a client.
#[derive(Default)]
pub(crate) struct SideStatus {
    screen: screen,
    /// The cell of `side-status-style` that the screen was drawn with.
    style: Option<grid_cell>,
    /// The text that the screen was drawn from.
    expanded: Option<Vec<u8>>,
    /// The column of the line at the window edge as drawn (-1: none).
    linex: i32,
    /// The ranges of each row.
    pub(crate) rows: Vec<style_ranges>,
}

impl SideStatus {
    /// The screen of the side status line.
    pub(crate) fn screen(&self) -> &screen {
        &self.screen
    }
}

/// The side (-1 off, 0 left, 1 right) and the width of the side status line of a client, as its
/// session and its flags say. It reads the session table.
fn status_side(c: &client) -> (i32, u32) {
    if c.flags
        .intersects(client_flag::SIDESTATUSOFF | client_flag::CONTROL)
    {
        return (-1, 0);
    }
    client_session_id(c)
        .and_then(|s| {
            with_state(|st| {
                st.sessions
                    .with_any(s, |s| (s.sidestatusat, s.sidestatuswidth))
            })
        })
        .filter(|&(at, _)| at != -1)
        .unwrap_or((-1, 0))
}

/// The width of the side status line of a client. 0 means off.
pub fn status_side_size(c: &client) -> u32 {
    status_side(c).1
}

/// The first column of the side status line of a client. -1 means off.
pub fn status_side_at_column(c: &client) -> i32 {
    match status_side(c) {
        (-1, _) => -1,
        (0, _) => 0,
        (_, width) => c.tty.sx.wrapping_sub(width) as i32,
    }
}

/// The rows of the side status line: the terminal less the status lines.
pub fn status_side_rows(c: &client) -> u32 {
    if status_side_size(c) == 0 {
        return 0;
    }
    c.tty
        .sy
        .saturating_sub(with_state(|st| status_line_size_in(st, c)))
}

/// The columns of the terminal left of the window area: a side status line at the left edge, then
/// the agents sidebar.
pub fn status_window_left(c: &client) -> u32 {
    let side = match status_side(c) {
        (0, width) => width,
        _ => 0,
    };
    side + sidebar_width(c)
}

/// The columns of the terminal that the window area does not have: the side status line and the
/// agents sidebar.
pub fn status_window_taken(c: &client) -> u32 {
    status_side_size(c) + sidebar_width(c)
}

/// The column of the line that separates the side status line from the window area: the edge
/// column next to the window area, if the side status line has more than one column.
fn status_side_line_at(side: i32, width: u32) -> i32 {
    match (side, width) {
        (_, 0 | 1) => -1,
        (0, _) => width as i32 - 1,
        _ => 0,
    }
}

/// Get the range at a position of the side status line of a client.
pub fn status_side_get_range(c: ClientId, mut x: u32, y: u32) -> Option<style_range> {
    with_client(c, |cl| {
        let (side, width) = status_side(cl);
        // On a right side status line, the content starts after the line.
        if status_side_line_at(side, width) == 0 {
            x = x.checked_sub(1)?;
        }
        style_ranges_get_range(cl.side_status.rows.get(y as usize)?, x)
    })
    .flatten()
}

/// Draw the side status line of a client on its screen. True if it changed.
pub fn status_side_redraw(c: ClientId) -> bool {
    let Some((cflags, session, (side, width), rows)) = with_client(c, |cl| {
        (
            cl.flags,
            client_session_id(cl),
            status_side(cl),
            status_side_rows(cl),
        )
    }) else {
        return false;
    };
    let Some(session) = session else {
        return false;
    };
    if width == 0 || rows == 0 {
        return false;
    }

    let mut flags = format_flags::FORMAT_STATUS;
    if cflags.intersects(client_flag::STATUSFORCE) {
        flags |= format_flags::FORMAT_FORCE;
    }
    let mut ft = FormatTree::new(Some(c), None, FORMAT_NONE, flags);
    ft.defaults(Some(c), None, None, None);

    let oo = OptionsSource::Session(session);
    let mut gc = grid_cell::ZERO;
    if !oo.style_apply(&mut gc, c"side-status-style", &mut ft) {
        return false;
    }
    // The template is copied out of the options before it is expanded.
    let Some(template) = options_read(&[OptionsOwner::Session(session)], |sets| {
        sets[0].string("side-status-format")
    }) else {
        return false;
    };
    let mut expanded = ft.expand_time(&template);
    expanded.truncate(until_nul(&expanded).len());
    let linex = status_side_line_at(side, width);

    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            let ss = &mut cl.side_status;
            let mut force = false;
            if ss.style.is_none_or(|style| !grid_cells_equal(&gc, &style)) {
                force = true;
                ss.style = Some(gc);
            }
            if ss.screen.grid().sx != width || ss.screen.grid().sy != rows {
                screen_resize(&mut ss.screen, width, rows, false);
                force = true;
            }
            // The line moves if the side status line changes side.
            if linex != ss.linex {
                force = true;
                ss.linex = linex;
            }
            if !force && ss.expanded.as_deref() == Some(expanded.as_slice()) {
                return false;
            }
            status_side_draw(ss, &gc, width, rows, &expanded);
            ss.expanded = Some(expanded);
            true
        })
    })
    .unwrap_or(false)
}

/// Draw the rows of the side status line over a blank background, with the line at the window
/// edge.
fn status_side_draw(ss: &mut SideStatus, gc: &grid_cell, mut width: u32, rows: u32, text: &[u8]) {
    let linex = ss.linex;
    let mut ranges = Vec::new();
    let mut sd = ScreenWriter::start(&mut ss.screen);
    let mut w = sd.draw();
    w.cursormove(0, 0);
    for _ in 0..width * rows {
        w.putc(gc, b' ');
    }
    if linex != -1 {
        let mut line = *gc;
        line.attr |= grid_attr::GRID_ATTR_CHARSET;
        for y in 0..rows {
            w.cursormove(linex, y as i32);
            w.putc(&line, b'x');
        }
        width -= 1;
    }
    w.cursormove(0, 0);
    format_draw_lines(
        &mut w,
        gc,
        u32::from(linex == 0),
        width,
        rows,
        text,
        &mut ranges,
    );
    drop(sd);
    ss.rows = ranges;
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
                s.options.as_deref().map(|oo| oo.number("message-line"))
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
    with_state(|st| {
        st.clients.with_any(c, |c| {
            style_ranges_get_range(&c.status.entries.get(y as usize)?.ranges, x)
        })
    })
    .flatten()
}

/// Save old status line, for a client in a scope of the client table.
fn status_push_screen_in(st: &ServerState, cl: &mut client) {
    let sx = cl.tty.sx;
    let lines = status_line_size_in(st, cl);
    let sl = &mut cl.status;

    if sl.pushed.is_none() {
        sl.pushed = Some(Box::new(screen_new(sx, lines, 0)));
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
    if sl.references == 0
        && let Some(mut pushed) = sl.pushed.take()
    {
        screen_free(&mut pushed);
    }
}

/// Restore old status line.
fn status_pop_screen(c: ClientId) {
    with_state(|st| st.clients.with_mut_any(c, status_pop_screen_in));
}

/// Initialize status line.
pub fn status_init(c: &mut client) {
    c.status.screen = screen_new(c.tty.sx, 1, 0);
    c.side_status.screen = screen_new(1, 1, 0);
}

/// Free status line.
pub fn status_free(c: &mut client) {
    let sl = &mut c.status;

    for entry in &mut sl.entries {
        style_ranges_free(&mut entry.ranges);
        entry.expanded = None;
    }

    sl.timer.del();

    if let Some(mut pushed) = sl.pushed.take() {
        screen_free(&mut pushed);
    }
    screen_free(&mut sl.screen);

    screen_free(&mut c.side_status.screen);
    c.side_status.rows.clear();
    c.side_status.expanded = None;
}

/// The cell of `status-style`, then `status-fg` and `status-bg`, of the options of a session. None
/// if the session is gone.
fn status_base_cell(s: SessionId, ft: &mut FormatTree) -> Option<grid_cell> {
    let oo = OptionsSource::Session(s);
    let mut gc = grid_cell::ZERO;

    if !oo.style_apply(&mut gc, c"status-style", ft) {
        return None;
    }
    let fg = oo.number("status-fg")? as i32;
    if !COLOUR_DEFAULT(fg) {
        gc.fg = fg;
    }
    let bg = oo.number("status-bg")? as i32;
    if !COLOUR_DEFAULT(bg) {
        gc.bg = bg;
    }
    Some(gc)
}

impl style_line_entry {
    /// The text that the line was last drawn from, or none if it was not drawn yet.
    fn expanded_text(&self) -> Option<&[u8]> {
        self.expanded.as_deref().map(CStr::to_bytes)
    }

    /// Keep the text that the line is drawn from (up to its first NUL, as a C string).
    pub(crate) fn set_expanded(&mut self, text: &[u8]) {
        self.expanded = Some(CString::new(until_nul(text)).unwrap_or_default());
    }
}

/// Draw one status line from the text that was expanded for it; false when it is the same as the
/// last one and not forced.
fn status_draw_line(
    w: &mut DrawCtx<'_, '_>,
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
fn status_format_templates(oo: &options, lines: u32) -> Option<Vec<Option<Vec<u8>>>> {
    oo.find_with("status-format", |o| {
        (0..lines)
            .map(|i| {
                o.array_item(i)
                    .map(|value| value.bytes().unwrap_or_default().to_vec())
            })
            .collect()
    })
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
    let mut sd = ScreenWriter::start(&mut sl.screen);
    let mut w = sd.draw();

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
                        if status_draw_line(&mut w, base, width, i as u32, expanded, entry, force) {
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
                cl.status.pushed.is_none(),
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
    let Some(session) = session else {
        return 1;
    };
    // The templates are copied out of the options before anything is expanded.
    let Some(templates) = options_read(&[OptionsOwner::Session(session)], |sets| {
        status_format_templates(sets[0], lines)
    }) else {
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
    let Some(gc) = status_base_cell(session, &mut ft) else {
        return 1;
    };

    // Expand the status lines.
    let rows = templates.map(|mut templates| {
        (0..lines)
            .map(|i| {
                // Line 0 is the own bar of retmux when @bar is set.
                let (template, base) = if i == 0
                    && let Some(input) = bar_input(c)
                {
                    let template = bar_line(&input);
                    let base = bar_base_cell(c);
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

/// The number of an option of the session of a client, for code that has a reference to the client
/// in a scope of the client table. A client with no session reads the global option.
fn status_session_number(st: &ServerState, cl: &client, name: &str) -> i64 {
    client_session_id(cl)
        .and_then(|s| {
            st.sessions
                .with_any(s, |s| s.options.as_deref().map(|oo| oo.number(name)))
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
    // A client with no session has no status line.
    let Some(c) = c.filter(|&c| with_client(c, client_session_id).flatten().is_some()) else {
        server_add_message_bytes(&[b"message: ", text].concat());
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
    server_add_message_bytes(&line);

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

            if cl.prompt_id.is_none() {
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

/// The session of a client, or none if the client has no session or is gone.
fn status_client_session(c: ClientId) -> Option<SessionId> {
    with_state(|st| st.clients.with_any(c, client_session_id)).flatten()
}

/// Calculate prompt/message area geometry from the style's width and align directives: x offset
/// and available width within the status line. A client with no session has no style: the area is
/// the whole line.
fn status_message_area(c: ClientId) -> (u32, u32) {
    let sx = with_state(|st| st.clients.with_any(c, |cl| cl.tty.sx)).unwrap_or(0);

    // Get the width and the align of message-style.
    let style = status_client_session(c)
        .and_then(|s| options_style(OptionsOwner::Session(s), "message-style", None))
        .flatten()
        .map(|sy| (sy.width, sy.width_percentage, sy.align));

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
pub(crate) fn status_screen_replace(s: &mut screen, sx: u32, sy: u32) -> screen {
    std::mem::replace(s, screen_new(sx, sy, 0))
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
    let Some(active) = sl.pushed.as_deref_mut() else {
        return false;
    };
    let mut old = status_screen_replace(active, sx, lines);

    let mut sd = ScreenWriter::start(active);
    let mut w = sd.draw();
    w.fast_copy(&sl.screen, 0, 0, sx, lines);
    w.cursormove(ax as i32, line as i32);
    format_draw_to(&mut w, gc, aw, text, None, false);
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
    let (Some(message), Some(session)) = (message, status_client_session(c)) else {
        return 0;
    };
    let oo = OptionsSource::Session(session);

    let lines = lines.max(1);
    let messageline = with_state(|st| {
        st.clients
            .with_any(c, |cl| status_prompt_line_at_in(st, cl))
    })
    .unwrap_or(0)
    .min(lines - 1);

    let (ax, aw) = status_message_area(c);

    let mut ft = FormatTree::new(Some(c), None, FORMAT_NONE, format_flags::FORMAT_STATUS);
    ft.defaults(Some(c), None, None, None);
    let mut gc: grid_cell = GRID_DEFAULT_CELL;
    if !oo.style_apply(&mut gc, c"message-style", &mut ft) {
        return 0;
    }

    // Set #{message} in the format tree. If styles should be ignored in the message
    // content, escape # characters so format_draw treats them as literal text.
    let message = until_nul(&message);
    if ignore_styles != 0 {
        ft.add_bytes("message", &status_message_escape(message));
    } else {
        ft.add_bytes("message", message);
    }
    ft.add("command_prompt", 0);

    // The text of the option is copied before any other code runs.
    let Some(msgfmt) = oo.string("message-format") else {
        return 0;
    };
    let expanded = ft.expand_time(&msgfmt);

    let redraw = with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            status_draw_over(cl, lines, messageline, ax, aw, &gc, until_nul(&expanded))
        })
    });
    i32::from(redraw.unwrap_or(false))
}

/// Set the prompt of a client (the only writer of `prompt_id`). A client that is gone is not
/// changed.
fn status_store_prompt(c: ClientId, id: Option<PromptId>) {
    with_state(|st| st.clients.with_mut_any(c, |c| c.prompt_id = id));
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
    if !client_exists_any(c) {
        return;
    }
    status_message_clear_id(c);
    status_prompt_clear_id(c);
    status_push_screen(c);

    let mut pd = prompt_create_data::new();
    prompt_set_options_id(&mut pd, client_flags_and_session(c).and_then(|(_, s)| s));
    pd.client = Some(c);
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

/// Begin the redraw of the prompt, for a client in a scope of the client table: the pushed screen
/// gets an empty content that has a copy of the status lines. It gives the pushed screen, which it
/// takes out of the client for the draw, and its old content, or none if the active screen is the
/// own screen (no prompt is shown then).
fn status_redraw_begin(cl: &mut client, lines: u32) -> Option<(Box<screen>, screen)> {
    let sx = cl.tty.sx;
    let sl = &mut cl.status;
    let mut active = sl.pushed.take()?;
    let old = status_screen_replace(&mut active, sx, lines);

    let mut sd = ScreenWriter::start(&mut active);
    sd.fast_copy(&sl.screen, 0, 0, sx, lines);
    drop(sd);
    Some((active, old))
}

/// Give the pushed screen back to a client after the prompt drew on it. The screen is freed if the
/// client is gone or the prompt has been removed meanwhile (the last pop found no pushed screen).
fn status_redraw_end(c: ClientId, active: Box<screen>, cursor: u32, old: &screen) -> bool {
    let mut active = Some(active);
    let same = with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            cl.status.prompt_cx = cursor;
            let same = active
                .as_deref()
                .is_none_or(|a| grid_compare(a.grid(), old.grid()));
            if cl.status.pushed.is_none() && cl.status.references > 0 {
                cl.status.pushed = active.take();
            }
            same
        })
    });
    if let Some(mut active) = active {
        screen_free(&mut active);
    }
    same.unwrap_or(true)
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

    let Some(Some((mut active, mut old))) = with_state(|st| {
        st.clients
            .with_mut_any(c, |cl| status_redraw_begin(cl, lines))
    }) else {
        return 0;
    };

    // The prompt code expands formats, so the client is not held while it draws: the pushed screen
    // is out of the client until the draw ends.
    {
        let mut w = ScreenWriter::start(&mut active);
        if let Some(id) = prompt {
            w.prompt(id, &mut cursor, ax, aw, promptline);
        }
    }

    let same = status_redraw_end(c, active, cursor, &old);
    screen_free(&mut old);
    i32::from(!same)
}

/// Work out the tty cursor position for the prompt: the column and the line.
pub fn status_prompt_cursor(c: ClientId) -> (u32, u32) {
    let cx = with_state(|st| st.clients.with_any(c, |cl| cl.status.prompt_cx)).unwrap_or(0);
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
