// Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>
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

// No `forbid(unsafe_code)` yet: `cmd_display_popup_exec` calls `checkshell_` (tmux.rs), which has
// no safe form.
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::cmd_::cmd_command_prompt::c_string;
use crate::options_::{OptionsOwner, options_find_choice, options_get_number___, options_read};
use crate::*;

pub static CMD_DISPLAY_MENU_ENTRY: cmd_entry = cmd_entry {
    name: "display-menu",
    alias: Some("menu"),

    args: args_parse::new(
        "b:c:C:H:s:S:MOt:T:x:y:",
        1,
        -1,
        Some(cmd_display_menu_args_parse),
    ),
    usage: "[-MO] [-b border-lines] [-c target-client] [-C starting-choice] [-H selected-style] [-s style] [-S border-style] [-t target-pane] [-T title] [-x position] [-y position] name [key] [command] ...",
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: CmdExec::Safe(cmd_display_menu_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_DISPLAY_POPUP_ENTRY: cmd_entry = cmd_entry {
    name: "display-popup",
    alias: Some("popup"),

    args: args_parse::new("Bb:Cc:d:e:Eh:kNs:S:t:T:w:x:y:", 0, -1, None),
    usage: "[-BCEkN] [-b border-lines] [-c target-client] [-d start-directory] [-e environment] [-h height] [-s style] [-S border-style] [-t target-pane] [-T title] [-w width] [-x position] [-y position] [shell-command [argument ...]]",
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: CmdExec::Safe(cmd_display_popup_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_display_menu_args_parse(args: &args, idx: u32) -> args_parse_type {
    let mut i: u32 = 0;

    let mut type_;
    loop {
        type_ = args_parse_type::ARGS_PARSE_STRING;
        if i == idx {
            break;
        }

        if args.string(i).is_some_and(CStr::is_empty) {
            i += 1;
            continue;
        }
        i += 1;

        type_ = args_parse_type::ARGS_PARSE_STRING;
        if i == idx {
            break;
        }
        i += 1;

        type_ = args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
        if i == idx {
            break;
        }
        i += 1;
    }
    type_
}

/// What the place of a popup or a menu depends on: the client (its screen, the offset of the
/// window on it and its status line), the window, and the pane of the target. It is read once, so
/// the code that works out the place has no pointer.
struct PlaceView {
    /// The size of the screen of the client.
    sx: u32,
    sy: u32,
    /// The offset and the size of the window on the screen (`tty_window_offset`).
    ox: u32,
    oy: u32,
    osy: u32,
    /// The columns of the sidebar: the window area starts after them (`sidebar_width`).
    sidebar: u32,
    /// The line of the screen where the status lines start (`status_at_line`): -1 if there is none.
    status_at: i32,
    /// The number of status lines.
    lines: u32,
    /// The option `status-position` of the session of the client, or none if the client has no
    /// session. tmux 3.8 reads a null pointer then: see `position_of`.
    position: Option<i64>,
    /// The line and the start of the first range of the window of the target in the status
    /// lines.
    window_range: Option<(u32, u32)>,
    /// The size of the window of the target, and the place of its last menu.
    win_sx: u32,
    win_sy: u32,
    menu_last_px: u32,
    menu_last_py: u32,
    /// The place and the size of the pane of the target in the window.
    wp_xoff: i32,
    wp_yoff: i32,
    wp_sx: u32,
    wp_sy: u32,
}

impl PlaceView {
    /// The option `status-position`. A client with no session has none: tmux 3.8 reads a null
    /// pointer there and the server stops, and so does this (kept on purpose).
    fn position_of(&self) -> i64 {
        self.position.expect(
            "display-menu or display-popup on a client with no session (tmux 3.8 reads a null pointer here)",
        )
    }
}

/// Read the view for a client and a target. It is none if the client or the target is gone.
fn place_view(tc: ClientId, target: &cmd_find_state) -> Option<PlaceView> {
    let (wl_idx, win) = with_state(|st| {
        let idx = st.winlinks.with_any(target.wl?, |wl| wl.idx)?;
        let win = st
            .windows
            .with_any(target.w?, |w| (w.sx, w.sy, w.menu_last_px, w.menu_last_py))?;
        Some((idx, win))
    })?;
    let (wp_xoff, wp_yoff, wp_sx, wp_sy) = with_state(|st| {
        st.panes
            .with_any(target.wp?, |wp| (wp.xoff, wp.yoff, wp.sx, wp.sy))
    })?;

    // The scope of the client table reads plain values only (the session tables are read through
    // the forms for a client in a scope). The options are read after it.
    let (client_view, session) = with_state(|st| {
        st.clients.with_any(tc, |c| {
            let lines = status_line_size_in(st, c);
            let mut window_range = None;
            for line in 0..lines {
                let Some(entry) = c.status.entries.get(line as usize) else {
                    break;
                };
                let found = entry
                    .ranges
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .find(|sr| {
                        sr.type_ == style_range_type::STYLE_RANGE_WINDOW
                            && sr.argument == wl_idx as u32
                    });
                if let Some(sr) = found {
                    window_range = Some((line, sr.start));
                    break;
                }
            }
            let view = PlaceView {
                sx: c.tty.sx,
                sy: c.tty.sy,
                // The offset and the size of the window on the screen.
                ox: c.tty.oox,
                oy: c.tty.ooy,
                osy: c.tty.osy,
                sidebar: sidebar_width(c),
                status_at: status_at_line_in(st, c),
                lines,
                position: None,
                window_range,
                win_sx: win.0,
                win_sy: win.1,
                menu_last_px: win.2,
                menu_last_py: win.3,
                wp_xoff,
                wp_yoff,
                wp_sx,
                wp_sy,
            };
            (view, client_session_id(c))
        })
    })?;
    let position = session.and_then(|s| {
        options_read(&[OptionsOwner::Session(s)], |oo| {
            oo.first()
                .map(|oo| options_get_number___::<i64>(oo, "status-position"))
        })
        .flatten()
    });
    Some(PlaceView {
        position,
        ..client_view
    })
}

/// The number at the start of a text as `strtol` with base 10 reads it: white space and a sign
/// first, and then digits up to the first byte that is not one. A text with no number gives 0, and
/// a number that is too large or too small gives the limit.
fn strtol10(s: &[u8]) -> i64 {
    let mut i = 0;
    while s.get(i).is_some_and(|b| matches!(b, b' ' | b'\t'..=b'\r')) {
        i += 1;
    }
    let negative = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut n: i128 = 0;
    while let Some(digit) = s.get(i).filter(|b| b.is_ascii_digit()) {
        // Past this the number is out of range whatever follows.
        if n < 1 << 100 {
            n = n * 10 + i128::from(digit - b'0');
        }
        i += 1;
    }
    let n = if negative { -n } else { n };
    n.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// The template for a horizontal position: the argument of -x, or the format of its letter.
fn place_x_template(args: &args) -> &[u8] {
    match args.flag_values(b'x').last().and_then(args_value::as_bytes) {
        None | Some(b"C") => b"#{popup_centre_x}",
        Some(b"R") => b"#{popup_pane_right}",
        Some(b"P") => b"#{popup_pane_left}",
        Some(b"M") => b"#{popup_mouse_centre_x}",
        Some(b"L") => b"#{popup_last_x}",
        Some(b"W") => b"#{popup_window_status_line_x}",
        Some(other) => other,
    }
}

/// The template for a vertical position: the argument of -y, or the format of its letter.
fn place_y_template(args: &args) -> &[u8] {
    match args.flag_values(b'y').last().and_then(args_value::as_bytes) {
        None | Some(b"C") => b"#{popup_centre_y}",
        Some(b"P") => b"#{popup_pane_bottom}",
        Some(b"M") => b"#{popup_mouse_top}",
        Some(b"L") => b"#{popup_last_y}",
        Some(b"S") => b"#{popup_status_line_y}",
        Some(b"W") => b"#{popup_window_status_line_y}",
        Some(other) => other,
    }
}

/// The place of a popup of the size `w` by `h` on the screen of the client, from -x and -y (the
/// bottom-left corner), or none if the popup is too large for the screen. The sums are done as in
/// C: `long` is i64, and `u_int` wraps.
fn cmd_display_menu_get_popup_pos(
    tc: ClientId,
    item: CmdqItemId,
    args: &args,
    w: u32,
    h: u32,
) -> Option<(u32, u32)> {
    let target = cmdq_get_target_id(item);
    let m = cmdq_get_event_id(item).map_or_else(mouse_event::default, |event| event.m);
    let view = place_view(tc, &target)?;

    // If the popup is too big, stop now.
    if w > view.sx || h > view.sy {
        return None;
    }

    // Create format with mouse position if any.
    let mut ft = FormatTree::from_target(item);
    if m.valid {
        ft.add("popup_mouse_x", m.x);
        ft.add("popup_mouse_y", m.y);
    }

    // Position of the previous menu, for -x/-y L.
    ft.add("popup_last_x", view.menu_last_px);
    ft.add("popup_last_y", view.menu_last_py.wrapping_add(h));

    // If there are any status lines, add this window position and the status line position.
    let mut top = view.status_at;
    if top != -1 {
        let lines = view.lines;
        top = if top == 0 { lines as i32 } else { 0 };
        let position = view.position_of();

        if let Some((line, start)) = view.window_range {
            ft.add("popup_window_status_line_x", start);
            if position == 0 {
                ft.add(
                    "popup_window_status_line_y",
                    line.wrapping_add(1).wrapping_add(h),
                );
            } else {
                ft.add(
                    "popup_window_status_line_y",
                    view.sy.wrapping_sub(lines).wrapping_add(line),
                );
            }
        }

        if position == 0 {
            ft.add("popup_status_line_y", lines.wrapping_add(h));
        } else {
            ft.add("popup_status_line_y", view.sy.wrapping_sub(lines));
        }
    } else {
        top = 0;
    }

    // Popup width and height.
    ft.add("popup_width", w);
    ft.add("popup_height", h);

    // Position so popup is in the centre.
    let mut n: i64 = i64::from(view.sx.wrapping_sub(1)) / 2 - i64::from(w) / 2;
    ft.add("popup_centre_x", n.max(0));
    n = i64::from((view.sy.wrapping_sub(1) / 2).wrapping_add(h / 2));
    if n >= i64::from(view.sy) {
        ft.add("popup_centre_y", view.sy.wrapping_sub(h));
    } else {
        ft.add("popup_centre_y", n);
    }

    // Position of popup relative to mouse.
    if m.valid {
        n = i64::from(m.x) - i64::from(w) / 2;
        ft.add("popup_mouse_centre_x", n.max(0));
        // C does these two sums with u_int, so they wrap.
        n = i64::from(m.y.wrapping_sub(h / 2));
        if n + i64::from(h) >= i64::from(view.sy) {
            ft.add("popup_mouse_centre_y", view.sy.wrapping_sub(h));
        } else {
            ft.add("popup_mouse_centre_y", n);
        }
        n = i64::from(m.y) + i64::from(h);
        if n >= i64::from(view.sy) {
            ft.add("popup_mouse_top", view.sy.wrapping_sub(1));
        } else {
            ft.add("popup_mouse_top", n);
        }
        n = i64::from(m.y.wrapping_sub(h));
        ft.add("popup_mouse_bottom", n.max(0));
    }

    // Position in pane.
    n = i64::from(top) + i64::from(view.wp_yoff) - i64::from(view.oy) + i64::from(h);
    if n >= i64::from(view.sy) {
        ft.add("popup_pane_top", view.sy.wrapping_sub(h));
    } else {
        ft.add("popup_pane_top", n);
    }
    ft.add(
        "popup_pane_bottom",
        top.wrapping_add(view.wp_yoff)
            .wrapping_add(view.wp_sy as i32)
            .wrapping_sub(view.oy as i32),
    );
    ft.add(
        "popup_pane_left",
        (view.wp_xoff as u32)
            .wrapping_sub(view.ox)
            .wrapping_add(view.sidebar),
    );
    n = i64::from(view.wp_xoff) + i64::from(view.wp_sx) - i64::from(view.ox) - i64::from(w)
        + i64::from(view.sidebar);
    ft.add("popup_pane_right", n.max(0));

    // Expand horizontal position.
    let xp = place_x_template(args);
    let p = ft.expand(xp);
    n = strtol10(&p);
    if n.wrapping_add(i64::from(w)) >= i64::from(view.sx) {
        n = i64::from(view.sx) - i64::from(w);
    } else if n < 0 {
        n = 0;
    }
    let px = n as u32;
    log_debug!(
        "{}: -x: {} = {} = {} (-w {})",
        "cmd_display_menu_get_popup_pos",
        _b(xp),
        _b(&p),
        px,
        w,
    );

    // Expand vertical position
    let yp = place_y_template(args);
    let p = ft.expand(yp);
    n = strtol10(&p);
    if n < i64::from(h) {
        n = 0;
    } else {
        n -= i64::from(h);
    }
    if n.wrapping_add(i64::from(h)) >= i64::from(view.sy) {
        n = i64::from(view.sy) - i64::from(h);
    } else if n < 0 {
        n = 0;
    }
    let py = n as u32;
    log_debug!(
        "{}: -y: {} = {} = {} (-h {})",
        "cmd_display_menu_get_popup_pos",
        _b(yp),
        _b(&p),
        py,
        h,
    );

    Some((px, py))
}

/// The place of a menu of the size `w` by `h` in its window, from -x and -y, or none if the
/// target is gone. The sums are done as in C: `long` is i64, and `u_int` wraps.
fn cmd_display_menu_get_menu_pos(
    tc: ClientId,
    item: CmdqItemId,
    args: &args,
    w: u32,
    h: u32,
) -> Option<(u32, u32)> {
    let target = cmdq_get_target_id(item);
    let m = cmdq_get_event_id(item).map_or_else(mouse_event::default, |event| event.m);
    let view = place_view(tc, &target)?;
    let (mut mouse_x, mut mouse_y) = (0i64, 0i64);

    let max_x = if view.win_sx > w {
        i64::from(view.win_sx - w)
    } else {
        0
    };
    let max_y = if view.win_sy > h {
        i64::from(view.win_sy - h)
    } else {
        0
    };
    let (ox, oy) = (view.ox, view.oy);

    let mut ft = FormatTree::from_target(item);
    if m.valid {
        // The menu is in the window: its columns start after the sidebar.
        mouse_x = i64::from(m.x.saturating_sub(m.sidebar).wrapping_add(ox));
        if m.statusat == 0 {
            if m.y >= m.statuslines {
                mouse_y = i64::from(m.y.wrapping_sub(m.statuslines).wrapping_add(oy));
            } else {
                mouse_y = i64::from(oy);
            }
        } else if m.statusat > 0 && m.y >= m.statusat as u32 {
            mouse_y = i64::from(oy.wrapping_add(view.osy).wrapping_sub(1));
        } else {
            mouse_y = i64::from(m.y.wrapping_add(oy));
        }
        ft.add("popup_mouse_x", mouse_x);
        ft.add("popup_mouse_y", mouse_y);
    }

    // Position of the previous menu, for -x/-y L.
    ft.add("popup_last_x", view.menu_last_px);
    ft.add("popup_last_y", view.menu_last_py.wrapping_add(h));

    // If there are any status lines, add this window position and the status line position.
    let position = view.position_of();
    if view.status_at != -1 && view.lines != 0 {
        if let Some((_, start)) = view.window_range {
            ft.add(
                "popup_window_status_line_x",
                start.saturating_sub(view.sidebar).wrapping_add(ox),
            );
            if position == 0 {
                ft.add("popup_window_status_line_y", h);
            } else {
                ft.add("popup_window_status_line_y", view.win_sy);
            }
        }
        if position == 0 {
            ft.add("popup_status_line_y", h);
        } else {
            ft.add("popup_status_line_y", view.win_sy);
        }
    }

    ft.add("popup_width", w);
    ft.add("popup_height", h);

    let mut n: i64 = (i64::from(view.win_sx) - 1) / 2 - i64::from(w / 2);
    ft.add("popup_centre_x", n.max(0));
    n = (i64::from(view.win_sy) - 1) / 2 + i64::from(h / 2);
    if n >= i64::from(view.win_sy) {
        ft.add("popup_centre_y", max_y);
    } else {
        ft.add("popup_centre_y", n);
    }

    if m.valid {
        n = mouse_x - i64::from(w / 2);
        ft.add("popup_mouse_centre_x", n.max(0));
        n = mouse_y - i64::from(h / 2);
        if n + i64::from(h) >= i64::from(view.win_sy) {
            ft.add("popup_mouse_centre_y", max_y);
        } else {
            ft.add("popup_mouse_centre_y", n);
        }
        n = mouse_y + i64::from(h);
        if n >= i64::from(view.win_sy) {
            ft.add("popup_mouse_top", view.win_sy.wrapping_sub(1));
        } else {
            ft.add("popup_mouse_top", n);
        }
        n = mouse_y - i64::from(h);
        ft.add("popup_mouse_bottom", n.max(0));
    }

    n = i64::from((view.wp_yoff as u32).wrapping_add(h));
    if n >= i64::from(view.win_sy) {
        ft.add("popup_pane_top", max_y);
    } else {
        ft.add("popup_pane_top", n);
    }
    ft.add(
        "popup_pane_bottom",
        (view.wp_yoff as u32).wrapping_add(view.wp_sy),
    );
    ft.add("popup_pane_left", view.wp_xoff as u32);
    n = i64::from(view.wp_xoff) + i64::from(view.wp_sx) - i64::from(w);
    ft.add("popup_pane_right", n.max(0));

    // Expand horizontal position.
    let xp = place_x_template(args);
    let p = ft.expand(xp);
    n = strtol10(&p).clamp(0, max_x.max(0));
    let px = n as u32;
    log_debug!(
        "{}: -x: {} = {} = {} (-w {})",
        "cmd_display_menu_get_menu_pos",
        _b(xp),
        _b(&p),
        px,
        w,
    );

    // Expand vertical position.
    let yp = place_y_template(args);
    let p = ft.expand(yp);
    n = strtol10(&p);
    if n < i64::from(h) {
        n = 0;
    } else {
        n -= i64::from(h);
    }
    n = n.clamp(0, max_y.max(0));
    let py = n as u32;
    log_debug!(
        "{}: -y: {} = {} = {} (-h {})",
        "cmd_display_menu_get_menu_pos",
        _b(yp),
        _b(&p),
        py,
        h,
    );

    Some((px, py))
}

/// The border lines that the value (of -b) names, by the choices of an option of the current
/// window of the session, or the text of the error.
fn find_border_lines(s: SessionId, option: &str, value: &[u8]) -> Result<i32, String> {
    let w = session_curw(s)
        .and_then(winlink_window)
        .ok_or_else(|| "no current window".to_string())?;
    options_read(&[OptionsOwner::Window(w)], |oo| {
        let oe = oo
            .first()
            .and_then(|oo| oo.table_entry(option))
            .ok_or_else(|| format!("unknown option: {option}"))?;
        // The cause is valid UTF-8 (see `options_find_choice`).
        options_find_choice(oe, value).map_err(|cause| cause.to_string_lossy().into_owned())
    })
    .unwrap_or_else(|| Err("no current window".to_string()))
}

fn cmd_display_menu_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let event = cmdq_get_event_id(item);
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let style = args.flag_values(b's').last().and_then(args_value::as_bytes);
    let border_style = args.flag_values(b'S').last().and_then(args_value::as_bytes);
    let selected_style = args.flag_values(b'H').last().and_then(args_value::as_bytes);
    let mut lines = box_lines::BOX_LINES_DEFAULT;
    let mut flags = menu_flags::empty();
    let mut starting_choice: i32 = 0;
    let count = args.count();

    if args.has(b'C') {
        if args.flag_values(b'C').last().and_then(args_value::as_bytes) == Some(b"-") {
            starting_choice = -1;
        } else {
            match args.strtonum(b'C', 0, i64::from(u32::MAX)) {
                Ok(n) => starting_choice = n as i32,
                Err(cause) => {
                    cmdq_error_id!(item, "starting choice {}", _b(cause.to_bytes()));
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }
    }

    let title = args
        .flag_values(b'T')
        .last()
        .and_then(args_value::as_bytes)
        .map_or_else(Vec::new, |title| {
            FormatTree::from_target(item).expand(title)
        });
    let mut menu = menu_new(&title);

    let mut i: u32 = 0;
    while i != count {
        let name = args.string(i).unwrap_or_default();
        i += 1;
        if name.is_empty() {
            menu_add_item(&mut menu, None, Some(item), tc, Some(&target));
            continue;
        }

        if count - i < 2 {
            cmdq_error_id!(item, "not enough arguments");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let key = args.string(i).unwrap_or_default();
        i += 1;
        let command = args.string(i).unwrap_or_default();
        i += 1;

        let menu_item = MenuItem {
            name: name.to_bytes(),
            key: key_string_lookup_string(key.to_bytes()),
            command: Some(command.to_bytes()),
        };
        menu_add_item(&mut menu, Some(menu_item), Some(item), tc, Some(&target));
    }
    if menu.items.is_empty() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some((px, py)) =
        cmd_display_menu_get_menu_pos(tc, item, args, menu.width + 4, menu.items.len() as u32 + 2)
    else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if let Some(value) = args.flag_values(b'b').last().and_then(args_value::as_bytes)
        && let Some(sid) = target.s
    {
        match find_border_lines(sid, "menu-border-lines", value) {
            Ok(ok) => lines = box_lines::try_from(ok).unwrap(),
            Err(cause) => {
                cmdq_error_id!(item, "menu-border-lines {}", cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    if args.has(b'O') {
        flags |= menu_flags::MENU_STAYOPEN;
    }
    if !event.is_some_and(|event| event.m.valid) && !args.has(b'M') {
        flags |= menu_flags::MENU_NOMOUSE;
    }
    menu_open(
        menu,
        flags,
        starting_choice,
        Some(item),
        px,
        py,
        tc,
        lines,
        style,
        selected_style,
        border_style,
        Some(&target),
        None,
    );
    cmd_retval::CMD_RETURN_NORMAL
}

/// The last value of the flag as a number of cells or a percentage of `max`, or the text of the
/// error (the text that tmux 3.8 gives).
fn size_flag(args: &args, flag: u8, max: u32) -> Result<u32, Vec<u8>> {
    args.percentage(flag, 1, i64::from(max), i64::from(max))
        .map(|n| n as u32)
        .map_err(|cause| cause.to_bytes().to_vec())
}

fn cmd_display_popup_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(sid), Some(tc)) = (target.s, cmdq_get_target_client_id(item)) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let style = args.flag_values(b's').last().and_then(args_value::as_bytes);
    let border_style = args.flag_values(b'S').last().and_then(args_value::as_bytes);
    let mut lines = box_lines::BOX_LINES_DEFAULT as i32;
    let (mut px, mut py) = (0, 0);
    let count = args.count();
    let mut h: u32 = 0;
    let mut w: u32 = 0;
    let mut launch = None;

    let Some((tty_sx, tty_sy, control, overlay)) = client_fields::with_client(tc, |c| {
        (
            c.tty.sx,
            c.tty.sy,
            c.flags.intersects(client_flag::CONTROL),
            c.overlay.is_some(),
        )
    }) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let modify = popup_present(tc);

    if args.has(b'C') {
        server_client_clear_overlay(tc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if control {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if !modify && overlay {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if !modify {
        h = tty_sy / 2;
        if args.has(b'h') {
            match size_flag(args, b'h', tty_sy) {
                Ok(n) => h = n,
                Err(cause) => {
                    cmdq_error_id!(item, "height {}", _b(&cause));
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }

        w = tty_sx / 2;
        if args.has(b'w') {
            match size_flag(args, b'w', tty_sx) {
                Ok(n) => w = n,
                Err(cause) => {
                    cmdq_error_id!(item, "width {}", _b(&cause));
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }

        w = w.min(tty_sx);
        h = h.min(tty_sy);
        let Some((x, y)) = cmd_display_menu_get_popup_pos(tc, item, args, w, h) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        (px, py) = (x, y);

        let cwd = match args.flag_values(b'd').last().and_then(args_value::as_bytes) {
            Some(value) => c_string(&FormatTree::from_target(item).expand(value)),
            None => server_client_get_cwd_id(Some(tc), Some(sid)),
        };

        let mut argv = Vec::new();
        let session_option = |name: &str| {
            options_read(&[OptionsOwner::Session(sid)], |oo| {
                oo.first().map(|oo| oo.string(name).to_vec())
            })
            .flatten()
        };
        let mut shellcmd = match count {
            0 => session_option("default-command"),
            1 => args.string(0).map(|command| command.to_bytes().to_vec()),
            _ => None,
        };
        if count <= 1 && shellcmd.as_deref().is_none_or(<[u8]>::is_empty) {
            shellcmd = None;
            // The option is a C string up to its NUL, so it has no NUL inside.
            let shell = session_option("default-shell").and_then(|shell| CString::new(shell).ok());
            let usable = shell.as_ref().is_some_and(|shell| {
                // SAFETY: `checkshell_` reads the C string of `shell` and tests the path of the
                // file. It holds no pointer after it returns.
                unsafe { checkshell_(shell.as_ptr().cast()) }
            });
            argv.push(match shell {
                Some(shell) if usable => shell,
                _ => c_string(_PATH_BSHELL_STR.as_bytes()),
            });
        } else {
            argv.extend(args.to_vector().into_iter().map(CStr::to_owned));
        }

        let env = args.has(b'e').then(|| {
            let mut env = Environ::new();
            for av in args.flag_values(b'e') {
                env.put(av.as_bytes().unwrap_or_default(), environ_flags::empty());
            }
            env
        });
        launch = Some(PopupLaunch {
            env,
            cmd: shellcmd,
            argv: argv.into_iter().map(CString::into_bytes).collect(),
            cwd: cwd.into_bytes(),
        });
    }

    if args.has(b'B') {
        lines = box_lines::BOX_LINES_NONE as i32;
    } else if let Some(value) = args.flag_values(b'b').last().and_then(args_value::as_bytes) {
        match find_border_lines(sid, "popup-border-lines", value) {
            Ok(ok) => lines = ok,
            Err(cause) => {
                cmdq_error_id!(item, "popup-border-lines {}", cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    let title = match args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        Some(title) => c_string(&FormatTree::from_target(item).expand(title)),
        None => CString::default(),
    };

    // None leaves the flags of the popup as they are, when it is modified.
    let mut flags = None;
    if args.has(b'N') || !modify {
        flags = Some(popup_flag::empty());
    }
    if args.has_count(b'E') > 1 {
        *flags.get_or_insert(popup_flag::empty()) |= popup_flag::POPUP_CLOSEEXITZERO;
    } else if args.has(b'E') {
        *flags.get_or_insert(popup_flag::empty()) |= popup_flag::POPUP_CLOSEEXIT;
    }
    if args.has(b'k') {
        *flags.get_or_insert(popup_flag::empty()) |= popup_flag::POPUP_CLOSEANYKEY;
    }

    if modify {
        popup_modify(
            tc,
            Some(title.to_bytes()),
            style,
            border_style,
            box_lines::try_from(lines).unwrap(),
            flags,
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some(launch) = launch else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    let shown = popup_display(
        flags.unwrap_or_else(popup_flag::empty),
        box_lines::try_from(lines).unwrap(),
        Some(item),
        px,
        py,
        w,
        h,
        &launch,
        Some(title.to_bytes()),
        tc,
        Some(sid),
        style,
        border_style,
        None,
    );
    if !shown {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    cmd_retval::CMD_RETURN_WAIT
}
