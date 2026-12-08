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

#![deny(clippy::undocumented_unsafe_blocks)]

use crate::cmd_::cmd_command_prompt::c_string;
use crate::compat::queue::tailq_foreach;
use crate::options_::{
    options_find_choice, options_get, options_get_number___, options_get_string_,
    options_table_entry,
};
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

    let c = client_ptr_any(tc);
    if c.is_null() {
        return None;
    }
    // SAFETY: `c` is the pointer of a client that the table holds, and nothing here changes a
    // client or runs other server code. The session of the client is read as it is: it is
    // checked to be not null. The ranges of a status line are a list that the status code
    // owns, and the list is only read.
    unsafe {
        let s = (*c).session;
        let (mut ox, mut oy, mut osx, mut osy) = (0, 0, 0, 0);
        tty_window_offset(&raw mut (*c).tty, &mut ox, &mut oy, &mut osx, &mut osy);
        let lines = status_line_size(c);
        let mut window_range = None;
        for line in 0..lines {
            let Some(entry) = (*c).status.entries.get_mut(line as usize) else {
                break;
            };
            let found = tailq_foreach(&raw mut entry.ranges)
                .map(std::ptr::NonNull::as_ptr)
                .find(|&sr| {
                    (*sr).type_ == style_range_type::STYLE_RANGE_WINDOW
                        && (*sr).argument == wl_idx as u32
                });
            if let Some(sr) = found {
                window_range = Some((line, (*sr).start));
                break;
            }
        }
        Some(PlaceView {
            sx: (*c).tty.sx,
            sy: (*c).tty.sy,
            ox,
            oy,
            osy,
            status_at: status_at_line(c),
            lines,
            position: (!s.is_null())
                .then(|| options_get_number___::<i64>(&*(*s).options_ptr(), "status-position")),
            window_range,
            win_sx: win.0,
            win_sy: win.1,
            menu_last_px: win.2,
            menu_last_py: win.3,
            wp_xoff,
            wp_yoff,
            wp_sx,
            wp_sy,
        })
    }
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
        (view.wp_xoff as u32).wrapping_sub(view.ox),
    );
    n = i64::from(view.wp_xoff) + i64::from(view.wp_sx) - i64::from(view.ox) - i64::from(w);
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
        mouse_x = i64::from(m.x.wrapping_add(ox));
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
            ft.add("popup_window_status_line_x", start.wrapping_add(ox));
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

/// The pointer of the last value of a flag as a C string, or null (for the functions that take
/// the style strings as C strings). The arguments own the string.
fn flag_c_ptr(args: &args, flag: u8) -> *const u8 {
    args.flag_values(flag)
        .last()
        .map_or(null(), args_value::string_ptr)
}

/// The border lines that the value (of -b) names, by the choices of an option of the current
/// window of the session, or the text of the error.
fn find_border_lines(s: SessionId, option: &str, value: &[u8]) -> Result<i32, String> {
    // SAFETY: the session is live (the command runs on it), and so are its current winlink and
    // window. The options of the window are used here only.
    unsafe {
        let o = (*(*(*session_ptr_any(s)).curw).window).options_ptr();
        let oe = options_get(&mut *o, option);
        options_find_choice(&*options_table_entry(oe), value)
            .map_err(|cause| cause.to_str().unwrap().to_string())
    }
}

fn cmd_display_menu_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let mut target = cmdq_get_target_id(item);
    let event = cmdq_get_event_id(item);
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let tc_ptr = client_ptr_any(tc);
    let item_ptr = cmdq_item_ptr(item);

    let style = flag_c_ptr(args, b's');
    let border_style = flag_c_ptr(args, b'S');
    let selected_style = flag_c_ptr(args, b'H');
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
    let menu = Box::leak(menu_create(&String::from_utf8_lossy(&title)));

    let mut i: u32 = 0;
    while i != count {
        let name = args.string(i).unwrap_or_default();
        i += 1;
        if name.is_empty() {
            // SAFETY: `menu` is the menu that this function owns; the item, the client and the
            // target are the ones of the command, which the function only reads.
            unsafe { menu_add_item(menu, None, item_ptr, tc_ptr, &raw mut target) };
            continue;
        }

        if count - i < 2 {
            cmdq_error_id!(item, "not enough arguments");
            // SAFETY: `menu` is the menu that this function owns, and nothing uses it after this.
            unsafe { menu_free(menu) };
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let key = args.string(i).unwrap_or_default();
        i += 1;
        let command = args.string(i).unwrap_or_default();
        i += 1;

        let menu_item = menu_item {
            name: std::borrow::Cow::Owned(String::from_utf8_lossy(name.to_bytes()).into_owned()),
            key: key_string_lookup_string(key.to_bytes()),
            command: SyncCharPtr::from_ptr(command.as_ptr().cast()),
        };
        // SAFETY: as above. The function copies what it needs of the item, whose strings the
        // arguments own.
        unsafe { menu_add_item(menu, Some(&menu_item), item_ptr, tc_ptr, &raw mut target) };
    }
    if menu.items.is_empty() {
        // SAFETY: `menu` is the menu that this function owns, and nothing uses it after this.
        unsafe { menu_free(menu) };
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some((px, py)) =
        cmd_display_menu_get_menu_pos(tc, item, args, menu.width + 4, menu.items.len() as u32 + 2)
    else {
        // SAFETY: as above.
        unsafe { menu_free(menu) };
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if let Some(value) = args.flag_values(b'b').last().and_then(args_value::as_bytes)
        && let Some(sid) = target.s
    {
        match find_border_lines(sid, "menu-border-lines", value) {
            Ok(ok) => lines = box_lines::try_from(ok).unwrap(),
            Err(cause) => {
                cmdq_error_id!(item, "menu-border-lines {}", cause);
                // SAFETY: as above.
                unsafe { menu_free(menu) };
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
    // SAFETY: the pointers are the ones of the item, the client and the target that the tables
    // hold, the strings are owned by the arguments, and the menu is the one made above; on
    // failure this function frees it, on success the display owns it.
    unsafe {
        if menu_display(
            menu,
            flags,
            starting_choice,
            item_ptr,
            px,
            py,
            tc_ptr,
            lines,
            style,
            selected_style,
            border_style,
            &raw mut target,
            None,
            null_mut(),
        ) != 0
        {
            menu_free(menu);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// An argument vector of C strings that `cmd_append_argv` and `args_to_vector` make. They are
/// freed with it.
struct RawArgv {
    argc: i32,
    argv: *mut *mut u8,
}

impl Drop for RawArgv {
    fn drop(&mut self) {
        // SAFETY: the vector is empty, or it was made by `cmd_append_argv` or `args_to_vector`,
        // and nothing else frees it.
        unsafe { cmd_free_argv(self.argc, self.argv) };
    }
}

/// What a new popup runs.
struct PopupLaunch {
    env: Option<Environ>,
    shellcmd: Option<CString>,
    argv: RawArgv,
    cwd: CString,
}

/// The last value of the flag as a number of cells or a percentage of `max`, or the text of the
/// error (the text that tmux 3.8 gives).
fn size_flag(args: &args, flag: u8, max: u32) -> Result<u32, Vec<u8>> {
    let mut cause: *mut u8 = null_mut();
    // SAFETY: `args` is a valid arguments value that the function only reads, and `cause` is a
    // valid out pointer.
    let n = unsafe {
        args_percentage(
            std::ptr::from_ref(args).cast_mut(),
            flag,
            1,
            i64::from(max),
            i64::from(max),
            &raw mut cause,
        )
    };
    if cause.is_null() {
        return Ok(n as u32);
    }
    // SAFETY: `args_percentage` gives a C string that this function frees.
    unsafe {
        let text = CStr::from_ptr(cause.cast()).to_bytes().to_vec();
        free_(cause);
        Err(text)
    }
}

fn cmd_display_popup_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(sid), Some(tc)) = (target.s, cmdq_get_target_client_id(item)) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let s = session_ptr_any(sid);
    let tc_ptr = client_ptr_any(tc);
    let item_ptr = cmdq_item_ptr(item);
    let style = flag_c_ptr(args, b's');
    let border_style = flag_c_ptr(args, b'S');
    let mut lines = box_lines::BOX_LINES_DEFAULT as i32;
    let (mut px, mut py) = (0, 0);
    let count = args.count();
    let mut h: u32 = 0;
    let mut w: u32 = 0;
    let mut launch = None;

    // SAFETY: `tc_ptr` is the pointer of the target client, which the table holds; the fields
    // are only read.
    let (tty_sx, tty_sy, control, overlay, modify) = unsafe {
        (
            (*tc_ptr).tty.sx,
            (*tc_ptr).tty.sy,
            (*tc_ptr).flags.intersects(client_flag::CONTROL),
            (*tc_ptr).overlay_draw.is_some(),
            popup_present(tc_ptr),
        )
    };

    if args.has(b'C') {
        // SAFETY: `tc_ptr` is the pointer of the target client, which the table holds.
        unsafe { server_client_clear_overlay(tc_ptr) };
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

        let mut argv = RawArgv {
            argc: 0,
            argv: null_mut(),
        };
        // SAFETY: `s` is the pointer of the target session, which the table holds; the options
        // give C strings that live until the options change, and they are copied here. The
        // vector is the empty one above, and `args` is only read.
        let shellcmd = unsafe {
            let oo = (*s).options_ptr();
            let mut shellcmd = match count {
                0 => options_get_string_(oo, "default-command"),
                1 => args
                    .string(0)
                    .map_or(null(), |command| command.as_ptr().cast()),
                _ => null(),
            };
            if count <= 1 && (shellcmd.is_null() || *shellcmd == b'\0') {
                shellcmd = null();
                let mut shell = options_get_string_(oo, "default-shell");
                if !checkshell_(shell) {
                    shell = _PATH_BSHELL;
                }
                cmd_append_argv(&raw mut argv.argc, &raw mut argv.argv, shell);
            } else {
                args_to_vector(args, &raw mut argv.argc, &raw mut argv.argv);
            }
            (!shellcmd.is_null()).then(|| CStr::from_ptr(shellcmd.cast()).to_owned())
        };

        let env = args.has(b'e').then(|| {
            let mut env = Environ::new();
            for av in args.flag_values(b'e') {
                env.put(av.as_bytes().unwrap_or_default(), environ_flags::empty());
            }
            env
        });
        launch = Some(PopupLaunch {
            env,
            shellcmd,
            argv,
            cwd,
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
        // SAFETY: `tc_ptr` is the pointer of the target client, which has a popup; the function
        // copies the strings.
        unsafe {
            popup_modify(
                tc_ptr,
                title.as_ptr().cast(),
                style,
                border_style,
                box_lines::try_from(lines).unwrap(),
                flags,
            );
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some(mut launch) = launch else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    // SAFETY: the pointers are the ones of the item, the client and the session that the tables
    // hold, and the strings of `launch`, `title` and the arguments, which live for the call; the
    // function copies them. The vector of `launch` has `argc` C strings.
    let failed = unsafe {
        popup_display(
            flags.unwrap_or_else(popup_flag::empty),
            box_lines::try_from(lines).unwrap(),
            item_ptr,
            px,
            py,
            w,
            h,
            launch.env.as_mut().map_or(null_mut(), std::ptr::from_mut),
            launch
                .shellcmd
                .as_ref()
                .map_or(null(), |command| command.as_ptr().cast()),
            launch.argv.argc,
            launch.argv.argv,
            launch.cwd.as_ptr().cast(),
            title.as_ptr().cast(),
            tc_ptr,
            s,
            style,
            border_style,
            None,
            null_mut(),
        )
    } != 0;
    if failed {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    cmd_retval::CMD_RETURN_WAIT
}
