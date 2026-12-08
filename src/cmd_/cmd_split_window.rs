// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use crate::cmd_resize_pane::{
    cmd_resize_pane_item_mouse, cmd_resize_pane_mouse_position, cmd_resize_pane_set_drag,
};
use crate::options_::{options_find_choice, options_search};
use crate::*;

const SPLIT_WINDOW_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}.#{pane_index}";

pub static CMD_NEW_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "new-pane",
    alias: Some("newp"),

    args: args_parse::new(
        "AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        0,
        -1,
        None,
    ),
    usage: "[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-X x-position] [-y height] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_split_window_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SPLIT_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "split-window",
    alias: Some("splitw"),

    args: args_parse::new("bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ", 0, -1, None),
    usage: "[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_split_window_exec),
    source: cmd_entry_flag::zeroed(),
};

/// The text of a flag value as `_s` made it: the bytes that are not valid UTF-8 become a marker.
fn cmd_split_window_text(value: &[u8]) -> String {
    format!("{}", _b(value))
}

/// Set the styles and what happens on exit for a new pane from -s, -S, -R, -B, -k and -m. Return
/// false (after an error) if a style is not valid. `lines` is the value of -B (checked before the
/// pane is made).
fn cmd_split_window_set_options(
    item: CmdqItemId,
    args: &args,
    new_wp: PaneId,
    lines: pane_lines,
) -> bool {
    let value = |flag| args.flag_values(flag).last().and_then(args_value::as_bytes);

    if let Some(style) = value(b's') {
        let text = cmd_split_window_text(style);
        if !window_pane_set_string_option_id(new_wp, "window-style", text.as_bytes()) {
            cmdq_error_id!(item, "bad style: {}", text);
            return false;
        }
        window_pane_set_string_option_id(new_wp, "window-active-style", text.as_bytes());
        window_pane_set_flags_id(
            new_wp,
            window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED,
        );
    }
    if let Some(style) = value(b'S') {
        let text = cmd_split_window_text(style);
        if !window_pane_set_string_option_id(new_wp, "pane-active-border-style", text.as_bytes()) {
            cmdq_error_id!(item, "bad active border style: {}", text);
            return false;
        }
    }
    if let Some(style) = value(b'R') {
        let text = cmd_split_window_text(style);
        if !window_pane_set_string_option_id(new_wp, "pane-border-style", text.as_bytes()) {
            cmdq_error_id!(item, "bad inactive border style: {}", text);
            return false;
        }
    }
    if args.has(b'B') {
        window_pane_set_number_option_id(new_wp, "pane-border-lines", lines as i64);
    }
    if args.has(b'k') || args.has(b'm') {
        window_pane_set_number_option_id(new_wp, "remain-on-exit", 3);
        if args.has(b'm') {
            let message = value(b'm').map_or_else(String::new, cmd_split_window_text);
            window_pane_set_string_option_id(new_wp, "remain-on-exit-format", message.as_bytes());
        }
    }
    true
}

/// The error path of `cmd_split_window_exec`: tear down the pane if it was spawned (`new_wp` is
/// none if `spawn_pane_spec` failed, as it has torn the pane down itself), give the zoom back.
fn cmd_split_window_fail(
    w: WindowId,
    new_wp: Option<PaneId>,
    restore_zoom: bool,
    flags: spawn_flags,
) -> cmd_retval {
    if let Some(new_wp) = new_wp {
        server_client_remove_pane_id(new_wp);
        // A floating cell is in the root layout too.
        layout_close_pane(new_wp);
        window_remove_pane_id(w, new_wp);
    }
    if restore_zoom || !flags.intersects(spawn_flags::SPAWN_FLOATING) {
        window_pop_zoom_id(w);
    }
    cmd_retval::CMD_RETURN_ERROR
}

fn cmd_split_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let (Some(s), Some(wl), Some(wp)) = (target.s, target.wl, target.wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let count = args.count();

    let mut flags = spawn_flags::empty();
    let mut restore_zoom = window_active_pane_is_over_zoom_id(w);
    let is_floating = if std::ptr::eq(self_.entry, &CMD_NEW_PANE_ENTRY) {
        !args.has(b'L')
    } else {
        if !window_pane_is_visible_id(wp) {
            restore_zoom = false;
        }
        if !restore_zoom {
            window_unzoom_id(w, true);
        }
        flags |= spawn_flags::SPAWN_SPLIT;
        layout_pane_is_floating(wp)
    };

    if args.has(b'O') {
        if !is_floating {
            cmdq_error_id!(item, "modal pane must be floating");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if window_modal_id(w).is_some() {
            cmdq_error_id!(item, "window already has a modal pane");
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    let mut mouse_client = None;
    if args.has(b'M') && is_floating {
        let valid = cmd_resize_pane_item_mouse(item).is_some_and(|m| m.valid);
        let Some(tc) = tc.filter(|_| valid) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        mouse_client = Some(tc);
    }

    if is_floating {
        flags |= spawn_flags::SPAWN_FLOATING;
    }
    if args.has(b'h') {
        flags |= spawn_flags::SPAWN_HORIZONTAL;
    }
    if args.has(b'b') {
        flags |= SPAWN_BEFORE;
    }
    if args.has(b'f') {
        flags |= SPAWN_FULLSIZE;
    }
    if args.has(b'd') {
        flags |= SPAWN_DETACHED;
    }
    if args.has(b'Z') {
        flags |= SPAWN_ZOOM;
    }
    if args.has(b'O') {
        flags |= spawn_flags::SPAWN_MODAL | spawn_flags::SPAWN_FLOATOVERZOOM;
    }
    if is_floating && args.has(b'A') {
        flags |= spawn_flags::SPAWN_FLOATOVERZOOM;
    }
    if window_is_zoomed_id(w) && flags.intersects(spawn_flags::SPAWN_FLOATOVERZOOM) {
        restore_zoom = true;
    }

    // An empty pane has no command: -E, -I, or a command that is an empty string.
    let mut input = args.has(b'I');
    let no_command = count == 1 && args.string(0).is_some_and(|arg| arg.to_bytes().is_empty());
    let empty = input || no_command || args.has(b'E');
    if empty && count != 0 && !no_command {
        cmdq_error_id!(item, "command cannot be given for empty pane");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if empty {
        flags |= SPAWN_EMPTY;
    }

    let lines = match args.flag_values(b'B').last().and_then(args_value::as_bytes) {
        None => window_get_pane_lines_id(w),
        Some(value) => {
            // pane-border-lines is in the table, and the value is a choice of it.
            let oe = options_search("pane-border-lines").unwrap();
            match options_find_choice(oe, value) {
                Ok(choice) => pane_lines::try_from(choice).unwrap_or_default(),
                Err(cause) => {
                    cmdq_error_id!(item, "pane-border-lines {}", cause.to_string_lossy());
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }
    };

    let mut item_args = ItemArgs::new(item, args);
    let lc = if flags.intersects(spawn_flags::SPAWN_FLOATING) {
        layout_get_floating_cell(&mut item_args, lines, w, wp, flags)
    } else {
        layout_get_tiled_cell_args(&mut item_args, w, wp, flags)
    };
    let lc = match lc {
        Ok(lc) => lc,
        Err(cause) => {
            cmdq_error_id!(item, "{}", cause);
            if restore_zoom {
                window_pop_zoom_id(w);
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };

    let mut env = Environ::new();
    for av in args.flag_values(b'e') {
        env.put(av.as_string().to_bytes(), environ_flags::empty());
    }
    let mut spec = PaneSpec {
        item,
        s,
        wl,
        wp0: Some(wp),
        cell: Some(lc),
        argv: args.to_vector(),
        environ: env,
        cwd: args.flag_values(b'c').last().map(args_value::as_string),
        flags,
    };
    let new_wp = match spawn_pane_spec(&mut spec) {
        Ok(new_wp) => new_wp,
        Err(cause) => {
            cmdq_error_id!(item, "create pane failed: {}", cause);
            // spawn_pane_spec has already torn the half-built pane down.
            return cmd_split_window_fail(w, None, restore_zoom, flags);
        }
    };
    if args.has(b'K') && args.has(b'O') {
        window_pane_set_flags_id(new_wp, window_pane_flags::PANE_CAPTUREALLKEYS);
    }
    if args.has(b'C') && args.has(b'O') {
        window_pane_set_flags_id(new_wp, window_pane_flags::PANE_CLOSEONCLICK);
    }
    if args.has(b'D') && args.has(b'O') {
        window_pane_set_flags_id(new_wp, window_pane_flags::PANE_CLOSEONCANCEL);
    }
    if !cmd_split_window_set_options(item, args, new_wp, lines) {
        return cmd_split_window_fail(w, Some(new_wp), restore_zoom, flags);
    }
    if let Some(template) = args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        let title = format_single_from_target_bytes(item, template);
        window_pane_set_title_id(new_wp, &title);
        window_pane_fire_title_changed_id(new_wp, &title);
    }
    if input {
        match window_pane_start_input_id(new_wp, item) {
            Err(cause) => {
                cmdq_error_id!(item, "{}", cause);
                return cmd_split_window_fail(w, Some(new_wp), restore_zoom, flags);
            }
            Ok(false) => input = false,
            Ok(true) => (),
        }
    }
    if !flags.intersects(SPAWN_DETACHED) {
        cmdq_set_current_id(
            item,
            cmd_find_state::from_winlink_pane(wl, new_wp, cmd_find_flags::empty()),
        );
    }

    if restore_zoom || (!flags.intersects(spawn_flags::SPAWN_FLOATING) && !args.has(b'O')) {
        window_pop_zoom_id(w);
        server_redraw_window_id(w);
    }
    server_redraw_session_id(s);

    if let Some(tc) = mouse_client {
        cmd_split_window_set_drag(tc, new_wp);
        if let Some(m) = cmd_resize_pane_item_mouse(item) {
            cmd_split_window_mouse_move(tc, &m);
        }
    }

    if args.has(b'P') {
        let template = args
            .flag_values(b'F')
            .last()
            .and_then(args_value::as_bytes)
            .unwrap_or(SPLIT_WINDOW_TEMPLATE);
        let mut ft = FormatTree::new(
            cmdq_get_client_id(item),
            Some(item),
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(tc, Some(s), Some(wl), Some(new_wp));
        cmdq_print_bytes_id(item, &ft.expand(template));
    }

    let fs = cmd_find_state::from_winlink_pane(wl, new_wp, cmd_find_flags::empty());
    cmdq_insert_hook_id(item, Some(&fs), format_args!("after-split-window"));

    if input {
        return cmd_retval::CMD_RETURN_WAIT;
    }

    if args.has(b'W') {
        // With -W, block this command queue item until the command of the pane exits;
        // window_pane_wait_finish continues it.
        window_pane_set_wait_item_id(new_wp, item);
        return cmd_retval::CMD_RETURN_WAIT;
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Start the mouse drag of a client that sizes the floating pane that new-pane -M made.
fn cmd_split_window_set_drag(c: ClientId, new_wp: PaneId) {
    with_state(|st| {
        st.clients
            .with_mut_any(c, |c| c.tty.mouse_last_pane = new_wp.0 as i32)
    });
    cmd_resize_pane_set_drag(c, Some(cmd_split_window_mouse_resize));
}

/// The callback of the mouse drag of a client that sizes the floating pane of new-pane -M (adapter
/// for the mouse code of the client, which calls it with pointers).
///
/// # Safety
/// `c` points to a live client and `m` to a valid mouse event.
unsafe fn cmd_split_window_mouse_resize(c: *mut client, m: *mut mouse_event) {
    // SAFETY: as the caller says.
    let (c, m) = unsafe { (client_id_of(c), *m) };
    cmd_split_window_mouse_move(c, &m);
}

/// Size and move the floating pane that new-pane -M made so that it fills the rectangle between
/// the place where the mouse drag started and the mouse. The sums are made in 64 bits and the
/// results are kept in the window: a client can send any position.
fn cmd_split_window_mouse_move(c: ClientId, m: &mouse_event) {
    let Some((last_pane, drag_x, drag_y)) = with_state(|st| {
        st.clients.with_any(c, |c| {
            (
                c.tty.mouse_last_pane,
                c.tty.mouse_drag_x,
                c.tty.mouse_drag_y,
            )
        })
    }) else {
        return;
    };
    if last_pane == -1 {
        return;
    }
    // The pane that has this number, if there is one.
    let wp = Some(PaneId(last_pane as u32)).filter(|&wp| !pane_ptr(wp).is_null());
    let Some(wp) = wp.filter(|&wp| layout_pane_is_floating(wp)) else {
        with_state(|st| {
            st.clients
                .with_mut_any(c, |c| c.tty.mouse_drag_update = None)
        });
        return;
    };
    let Some(w) = pane_window_id(wp) else {
        return;
    };
    if layout_pane_geometry(wp).is_none() {
        return;
    }
    let Some((wsx, wsy)) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))) else {
        return;
    };

    let (x, y) = cmd_resize_pane_mouse_position(m, m.x, m.y);
    let border = i64::from(window_pane_get_pane_lines_id(wp) != pane_lines::PANE_LINES_NONE);
    let min = i64::from(PANE_MINIMUM);

    // The rectangle between the drag start and the mouse, on one axis: where it starts and
    // how long it is.
    let span = |start: u32, pos: i64| {
        let start = i64::from(start);
        if pos >= start {
            (start + border, pos - start + 1)
        } else {
            let size = start - pos + 1;
            (start - size + 1 + border, size)
        }
    };
    let (xoff, mut sx) = span(drag_x, x);
    let (yoff, mut sy) = span(drag_y, y);

    if border != 0 {
        sx = if sx <= 2 { min } else { sx - 2 };
        sy = if sy <= 2 { min } else { sy - 2 };
    }
    let sx = sx.clamp(min, i64::from(wsx).max(min)) as u32;
    let sy = sy.clamp(min, i64::from(wsy).max(min)) as u32;
    let xoff = xoff.clamp(0, i64::from(wsx)) as i32;
    let yoff = yoff.clamp(0, i64::from(wsy)) as i32;

    layout_set_pane_geometry(wp, layout_geometry { sx, sy, xoff, yoff });
    layout_fix_panes(w, None);
    server_redraw_window_id(w);
    server_redraw_window_borders_id(w);
}
