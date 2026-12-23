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

#![forbid(unsafe_code)]

use crate::options_::{OptionsOwner, options_find_choice, options_read, options_search};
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

    args: args_parse::new("Bb:Cc:d:e:Eh:ks:S:t:T:w:x:y:", 0, -1, None),
    usage: "[-BCEk] [-b border-lines] [-c target-client] [-d start-directory] [-e environment] [-h height] [-s style] [-S border-style] [-t target-pane] [-T title] [-w width] [-x position] [-y position] [shell-command [argument ...]]",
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

/// What the place of a popup or a menu depends on: the client (the offset of the window on its
/// screen and its status line), the window, and the pane of the target. It is read once, so the
/// code that works out the place has no pointer.
struct PlaceView {
    /// The offset and the size of the window on the screen (`tty_window_offset`).
    ox: u32,
    oy: u32,
    osx: u32,
    osy: u32,
    /// The columns of the sidebar: they are left of the window area (`sidebar_width`).
    sidebar: u32,
    /// The line of the screen where the status lines start (`status_at_line`): -1 if there is none.
    status_at: i32,
    /// The number of status lines.
    lines: u32,
    /// The first column, the width and the rows of the side status line (column -1: off).
    side: (i32, u32, u32),
    /// The row of the first range of the window of the target in the side status line.
    side_window_row: Option<u32>,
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

/// Read the view for a client and a target. It is none if the client or the target is gone.
fn place_view(
    tc: ClientId,
    target: &cmd_find_state,
    window: Option<WindowId>,
) -> Option<PlaceView> {
    let (wl_idx, win) = with_state(|st| {
        let idx = st.winlinks.with_any(target.wl?, |wl| wl.idx)?;
        let win = st
            .windows
            .with_any(window?, |w| (w.sx, w.sy, w.menu_last_px, w.menu_last_py))?;
        Some((idx, win))
    })?;
    let (wp_xoff, wp_yoff, wp_sx, wp_sy) = with_state(|st| {
        st.panes
            .with_any(target.wp?, |wp| (wp.xoff, wp.yoff, wp.sx, wp.sy))
    })?;

    // The scope of the client table reads plain values only (the session tables are read through
    // the forms for a client in a scope). The options are read after it.
    with_state(|st| {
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
            let side_window_row = c.side_status.rows.iter().position(|row| {
                row.as_deref().unwrap_or_default().iter().any(|sr| {
                    sr.type_ == style_range_type::STYLE_RANGE_WINDOW && sr.argument == wl_idx as u32
                })
            });
            PlaceView {
                // The offset and the size of the window on the screen.
                ox: c.tty.oox,
                oy: c.tty.ooy,
                osx: c.tty.osx,
                osy: c.tty.osy,
                sidebar: sidebar_width(c),
                status_at: status_at_line_in(st, c),
                lines,
                side: (
                    status_side_at_column(c),
                    status_side_size(c),
                    status_side_rows(c),
                ),
                side_window_row: side_window_row.map(|row| row as u32),
                window_range,
                win_sx: win.0,
                win_sy: win.1,
                menu_last_px: win.2,
                menu_last_py: win.3,
                wp_xoff,
                wp_yoff,
                wp_sx,
                wp_sy,
            }
        })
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

/// The row of the side status line that a menu for the window of the target is placed beside:
/// the row of the click if it was on the window there, else (when the status lines do not show
/// the window) its first row. None if there is no such row.
fn side_window_row(
    tc: ClientId,
    view: &PlaceView,
    m: &mouse_event,
    wl: Option<WinlinkId>,
) -> Option<u32> {
    let (side, width, rows) = view.side;
    let side = u32::try_from(side).ok()?;
    let top = if view.status_at == 0 { view.lines } else { 0 };
    let clicked = m.valid && m.x >= side && m.x < side + width && m.y >= top && m.y - top < rows;
    if clicked {
        let idx = with_state(|st| st.winlinks.with_any(wl?, |wl| wl.idx))?;
        let y = m.y - top;
        let sr = status_side_get_range(tc, m.x - side, y)?;
        (sr.type_ == style_range_type::STYLE_RANGE_WINDOW && sr.argument == idx as u32).then_some(y)
    } else if view.status_at != -1 && view.lines != 0 && view.window_range.is_some() {
        None
    } else {
        view.side_window_row
    }
}

/// The place of a menu or a popup of the size `w` by `h` in its window, from -x and -y, or none if the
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
    // The mouse opens a menu on the current window of the client (see `menu_open`).
    let window = m.valid.then(|| client_window(tc)).flatten().or(target.w);
    let view = place_view(tc, &target, window)?;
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
        // The menu is in the window: its columns start after a side status line at the left
        // edge and after the sidebar. A side status line at the right edge counts as the last
        // column that shows.
        mouse_x = match u32::try_from(m.sideat) {
            Ok(at) if at > 0 && m.x >= at => i64::from(ox.wrapping_add(view.osx).wrapping_sub(1)),
            Ok(0) => i64::from(
                m.x.saturating_sub(m.sidewidth)
                    .saturating_sub(m.sidebar)
                    .wrapping_add(ox),
            ),
            _ => i64::from(m.x.saturating_sub(m.sidebar).wrapping_add(ox)),
        };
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
    if view.status_at != -1 && view.lines != 0 {
        let y = if view.status_at == 0 { h } else { view.win_sy };
        if let Some((_, start)) = view.window_range {
            ft.add(
                "popup_window_status_line_x",
                start.saturating_sub(view.sidebar).wrapping_add(ox),
            );
            ft.add("popup_window_status_line_y", y);
        }
        ft.add("popup_status_line_y", y);
    }
    if let Some(row) = side_window_row(tc, &view, &m, target.wl) {
        let (side, ..) = view.side;
        // Beside the side status line: at its edge of the window.
        let mut x = ox;
        if side != 0 && view.osx > w {
            x += view.osx - w;
        }
        ft.add("popup_window_status_line_x", x);
        ft.add(
            "popup_window_status_line_y",
            oy.wrapping_add(row).wrapping_add(h),
        );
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
/// window of the session, or the bytes of the text of the error.
fn find_border_lines(s: SessionId, option: &str, value: &[u8]) -> Result<i32, Vec<u8>> {
    let w = session_curw(s)
        .and_then(winlink_window)
        .ok_or_else(|| b"no current window".to_vec())?;
    options_read(&[OptionsOwner::Window(w)], |oo| {
        let oe = oo
            .first()
            .and_then(|oo| oo.table_entry(option))
            .ok_or_else(|| format!("unknown option: {option}").into_bytes())?;
        options_find_choice(oe, value).map_err(CString::into_bytes)
    })
    .unwrap_or_else(|| Err(b"no current window".to_vec()))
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
    if let Some(value) = args.flag_values(b'b').last().and_then(args_value::as_bytes)
        && let Some(sid) = target.s
    {
        match find_border_lines(sid, "menu-border-lines", value) {
            Ok(ok) => lines = box_lines::try_from(ok).unwrap(),
            Err(cause) => {
                cmdq_error_bytes_id(item, &[b"menu-border-lines ", cause.as_slice()].concat());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    } else if let Some(n) = target
        .w
        .and_then(|w| OptionsSource::Window(w).number("menu-border-lines"))
        && let Ok(value) = box_lines::try_from(n as i32)
    {
        lines = value;
    }
    let (sx, sy) = menu.size(lines);
    let Some((px, py)) = cmd_display_menu_get_menu_pos(tc, item, args, sx, sy) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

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

/// The border lines of a popup that the value of -b names, as the choices of `pane-border-lines`
/// (with the two old names of the popup lines), or the bytes of the text of the error.
fn popup_pane_lines(value: &[u8]) -> Result<pane_lines, Vec<u8>> {
    let value = match value {
        b"rounded" => b"single",
        b"padded" => b"spaces",
        other => other,
    };
    let oe = options_search("pane-border-lines").ok_or_else(Vec::new)?;
    options_find_choice(oe, value)
        .map(|choice| pane_lines::try_from(choice).unwrap_or_default())
        .map_err(CString::into_bytes)
}

/// The popup is a floating pane that is modal: it takes the keys until it closes.
fn cmd_display_popup_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(s), Some(wl), Some(wp)) = (target.s, target.wl, target.wp) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let value = |flag| args.flag_values(flag).last().and_then(args_value::as_bytes);

    if args.has(b'C') {
        if let Some(modal) = window_modal_id(w) {
            server_kill_pane_id(modal);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let control = with_client(tc, |c| c.flags.intersects(client_flag::CONTROL));
    if control != Some(false) || window_modal_id(w).is_some() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let mut border_lines = pane_lines::PANE_LINES_SINGLE;
    if args.has(b'B') {
        border_lines = pane_lines::PANE_LINES_NONE;
    } else if let Some(name) = value(b'b') {
        match popup_pane_lines(name) {
            Ok(ok) => border_lines = ok,
            Err(cause) => {
                cmdq_error_bytes_id(item, &[b"pane-border-lines ", cause.as_slice()].concat());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    let Some((wsx, wsy)) = with_state(|st| st.windows.with_any(w, |w| (w.sx, w.sy))) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let mut sy = wsy / 2;
    if args.has(b'h') {
        match size_flag(args, b'h', wsy) {
            Ok(n) => sy = n,
            Err(cause) => {
                cmdq_error_id!(item, "height {}", _b(&cause));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }
    let mut sx = wsx / 2;
    if args.has(b'w') {
        match size_flag(args, b'w', wsx) {
            Ok(n) => sx = n,
            Err(cause) => {
                cmdq_error_id!(item, "width {}", _b(&cause));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }
    sx = sx.min(wsx);
    sy = sy.min(wsy);

    let bordered = border_lines != pane_lines::PANE_LINES_NONE;
    let min = if bordered { 3 } else { 1 };
    if sx < min || sy < min {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some((px, py)) = cmd_display_menu_get_menu_pos(tc, item, args, sx, sy) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let border = u32::from(bordered);
    let lg = layout_geometry {
        sx: sx - 2 * border,
        sy: sy - 2 * border,
        xoff: px as i32 + border as i32,
        yoff: py as i32 + border as i32,
    };

    window_push_zoom_id(w, false, true);
    let Some(lc) = layout_floating_pane(w, Some(wp), lg) else {
        window_pop_zoom_id(w);
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // One empty argument is no command: the pane runs default-command or default-shell.
    let no_command = args.count() == 1 && args.string(0).is_some_and(CStr::is_empty);
    let mut env = Environ::new();
    for av in args.flag_values(b'e') {
        env.put(av.as_string().to_bytes(), environ_flags::empty());
    }
    let spec = PaneSpec {
        item: Some(item),
        s,
        wl,
        tc: Some(tc),
        wp0: Some(wp),
        cell: Some(lc),
        argv: if no_command {
            Vec::new()
        } else {
            args.to_vector()
        },
        environ: env,
        cwd: args.flag_values(b'd').last().map(args_value::as_string),
        flags: spawn_flags::SPAWN_FLOATING
            | spawn_flags::SPAWN_MODAL
            | spawn_flags::SPAWN_FLOATOVERZOOM,
    };
    let new_wp = match spawn_pane_spec(&spec) {
        Ok(new_wp) => new_wp,
        Err(cause) => {
            cmdq_error_id!(item, "create pane failed: {}", cause);
            window_pop_zoom_id(w);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    window_pop_zoom_id(w);

    let mut flags = window_pane_flags::PANE_CAPTUREALLKEYS;
    if !args.has(b'E') {
        flags |= window_pane_flags::PANE_CLOSEONCANCEL;
    }
    window_pane_set_flags_id(new_wp, flags);

    window_pane_set_number_option_id(new_wp, "pane-border-lines", border_lines as i64);
    let keep = args.has(b'k');
    let remain_on_exit = match args.has_count(b'E') {
        0 if keep => 3,
        0 => 1,
        1 => 0,
        _ if keep => 4,
        _ => 2,
    };
    window_pane_set_number_option_id(new_wp, "remain-on-exit", remain_on_exit);
    window_pane_set_string_option_id(new_wp, "remain-on-exit-format", b"");

    if let Some(style) = value(b's') {
        window_pane_set_string_option_id(new_wp, "window-style", style);
        window_pane_set_string_option_id(new_wp, "window-active-style", style);
        window_pane_set_flags_id(
            new_wp,
            window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED,
        );
    }
    if let Some(style) = value(b'S') {
        window_pane_set_string_option_id(new_wp, "pane-border-style", style);
        window_pane_set_string_option_id(new_wp, "pane-active-border-style", style);
    }
    if let Some(template) = value(b'T') {
        let title = format_single_from_target_bytes(item, template);
        window_pane_set_number_option_id(
            new_wp,
            "pane-border-status",
            pane_status::PANE_STATUS_TOP as i64,
        );
        window_pane_set_string_option_id(new_wp, "pane-border-format", b"#{pane_title}");
        window_pane_set_title_id(new_wp, &title);
        window_pane_fire_title_changed_id(new_wp, &title);
    }

    window_pane_set_wait_item_id(new_wp, item);
    server_redraw_session_id(s);
    cmd_retval::CMD_RETURN_WAIT_DEFER
}
