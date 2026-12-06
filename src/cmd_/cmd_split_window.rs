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
use crate::cmd_resize_pane::cmd_resize_pane_mouse_position;
use crate::options_::{
    options_find_choice, options_search, options_set_number, options_set_string,
};
use crate::*;

const SPLIT_WINDOW_TEMPLATE: *const u8 = c!("#{session_name}:#{window_index}.#{pane_index}");

pub static CMD_NEW_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "new-pane",
    alias: Some("newp"),

    args: args_parse::new(
        "AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        0,
        -1,
        None,
    ),
    usage: "[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: cmd_split_window_exec,
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SPLIT_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "split-window",
    alias: Some("splitw"),

    args: args_parse::new("bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ", 0, -1, None),
    usage: "[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: cmd_split_window_exec,
    source: cmd_entry_flag::zeroed(),
};

/// Set the styles and what happens on exit for a new pane from -s, -S, -R, -B, -k and -m. Return
/// false (after an error) if a style is not valid. `lines` is the value of -B (checked before the
/// pane is made).
unsafe fn cmd_split_window_set_options(
    item: *mut cmdq_item,
    args: *mut args,
    new_wp: *mut window_pane,
    lines: pane_lines,
) -> bool {
    unsafe {
        let style = args_get_(args, 's');
        if !style.is_null() {
            if options_set_string!(
                (*new_wp).options_ptr(),
                "window-style",
                false,
                "{}",
                _s(style)
            )
            .is_null()
            {
                cmdq_error!(item, "bad style: {}", _s(style));
                return false;
            }
            options_set_string!(
                (*new_wp).options_ptr(),
                "window-active-style",
                false,
                "{}",
                _s(style)
            );
            (*new_wp).flags |= window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED;
        }
        let style = args_get_(args, 'S');
        if !style.is_null()
            && options_set_string!(
                (*new_wp).options_ptr(),
                "pane-active-border-style",
                false,
                "{}",
                _s(style)
            )
            .is_null()
        {
            cmdq_error!(item, "bad active border style: {}", _s(style));
            return false;
        }
        let style = args_get_(args, 'R');
        if !style.is_null()
            && options_set_string!(
                (*new_wp).options_ptr(),
                "pane-border-style",
                false,
                "{}",
                _s(style)
            )
            .is_null()
        {
            cmdq_error!(item, "bad inactive border style: {}", _s(style));
            return false;
        }
        if args_has(args, 'B') {
            options_set_number((*new_wp).options_ptr(), "pane-border-lines", lines as i64);
        }
        if args_has(args, 'k') || args_has(args, 'm') {
            options_set_number((*new_wp).options_ptr(), "remain-on-exit", 3);
            if args_has(args, 'm') {
                options_set_string!(
                    (*new_wp).options_ptr(),
                    "remain-on-exit-format",
                    false,
                    "{}",
                    _s(args_get_(args, 'm'))
                );
            }
        }
    }
    true
}

/// The error path of `cmd_split_window_exec`: tear down the pane if it was spawned (`new_wp` is
/// null if `spawn_pane` failed, as it has torn the pane down itself), give the zoom back and free
/// what the command made.
unsafe fn cmd_split_window_fail(
    wp: *mut window_pane,
    new_wp: *mut window_pane,
    restore_zoom: bool,
    flags: spawn_flags,
    sc: *mut spawn_context,
) -> cmd_retval {
    unsafe {
        if !new_wp.is_null() {
            server_client_remove_pane(new_wp);
            // A floating cell is in the root layout too.
            layout_close_pane(pane_id_of(new_wp));
            window_remove_pane((*wp).window, new_wp);
        }
        if restore_zoom || !flags.intersects(spawn_flags::SPAWN_FLOATING) {
            window_pop_zoom((*wp).window);
        }
        if !(*sc).argv.is_null() {
            cmd_free_argv((*sc).argc, (*sc).argv);
        }
        environ_free((*sc).environ);
        cmd_retval::CMD_RETURN_ERROR
    }
}

unsafe fn cmd_split_window_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let current = cmdq_get_current(item);
        let target = cmdq_get_target(item);
        let tc = cmdq_get_target_client(item);
        let s = (*target).s;
        let wl = (*target).wl;
        let w = (*wl).window;
        let wp = (*target).wp;
        let mut cause = null_mut();
        let count = args_count(args);

        let mut flags = spawn_flags::empty();
        let mut restore_zoom = window_active_pane_is_over_zoom(w);
        let is_floating = if std::ptr::eq(cmd_get_entry(self_), &CMD_NEW_PANE_ENTRY) {
            !args_has(args, 'L')
        } else {
            if !window_pane_is_visible(wp) {
                restore_zoom = false;
            }
            if !restore_zoom {
                window_unzoom(w, 1);
            }
            flags |= spawn_flags::SPAWN_SPLIT;
            window_pane_is_floating(wp)
        };

        if args_has(args, 'O') {
            if !is_floating {
                cmdq_error!(item, "modal pane must be floating");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if !(*w).modal.is_null() {
                cmdq_error!(item, "window already has a modal pane");
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }

        if args_has(args, 'M') && is_floating {
            let event = cmdq_get_event(item);
            if event.is_null() || !(*event).m.valid || tc.is_null() {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }

        if is_floating {
            flags |= spawn_flags::SPAWN_FLOATING;
        }
        if args_has(args, 'h') {
            flags |= spawn_flags::SPAWN_HORIZONTAL;
        }
        if args_has(args, 'b') {
            flags |= SPAWN_BEFORE;
        }
        if args_has(args, 'f') {
            flags |= SPAWN_FULLSIZE;
        }
        if args_has(args, 'd') {
            flags |= SPAWN_DETACHED;
        }
        if args_has(args, 'Z') {
            flags |= SPAWN_ZOOM;
        }
        if args_has(args, 'O') {
            flags |= spawn_flags::SPAWN_MODAL | spawn_flags::SPAWN_FLOATOVERZOOM;
        }
        if is_floating && args_has(args, 'A') {
            flags |= spawn_flags::SPAWN_FLOATOVERZOOM;
        }
        if (*w).flags.intersects(window_flag::ZOOMED)
            && flags.intersects(spawn_flags::SPAWN_FLOATOVERZOOM)
        {
            restore_zoom = true;
        }

        // An empty pane has no command: -E, -I, or a command that is an empty string.
        let mut input = args_has(args, 'I');
        let no_command = count == 1 && *args_string(args, 0) == b'\0';
        let empty = input || no_command || args_has(args, 'E');
        if empty && count != 0 && !no_command {
            cmdq_error!(item, "command cannot be given for empty pane");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if empty {
            flags |= SPAWN_EMPTY;
        }

        let value = args_get_(args, 'B');
        let lines = if value.is_null() {
            window_get_pane_lines(w)
        } else {
            // pane-border-lines is in the table, and the value is a choice of it.
            let oe = options_search("pane-border-lines").unwrap();
            match options_find_choice(oe, cstr_bytes(value).unwrap_or_default()) {
                Ok(choice) => pane_lines::try_from(choice).unwrap_or_default(),
                Err(cause) => {
                    cmdq_error!(item, "pane-border-lines {}", cause.to_str().unwrap());
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        };

        let lc = if flags.intersects(spawn_flags::SPAWN_FLOATING) {
            layout_get_floating_cell(
                item,
                args,
                lines,
                window_id_of(w),
                pane_id_of(wp),
                flags,
                &raw mut cause,
            )
        } else {
            layout_get_tiled_cell(
                item,
                args,
                window_id_of(w),
                pane_id_of(wp),
                flags,
                &raw mut cause,
            )
        };
        if lc.is_null() {
            cmdq_error!(item, "{}", _s(cause));
            free_(cause);
            if restore_zoom {
                window_pop_zoom(w);
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let mut sc: spawn_context = zeroed();
        sc.item = item;
        sc.s = s;
        sc.wl = wl;

        sc.wp0 = wp;
        sc.lc = lc;

        args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
        sc.environ = environ_create().as_ptr();

        let mut av = args_first_value(args, b'e');
        while !av.is_null() {
            environ_put(sc.environ, (*av).union_.string, environ_flags::empty());
            av = args_next_value(av);
        }

        sc.idx = -1;
        sc.cwd = args_get_(args, 'c');

        sc.flags = flags;

        let new_wp = spawn_pane(&raw mut sc, &raw mut cause);
        if new_wp.is_null() {
            cmdq_error!(item, "create pane failed: {}", _s(cause));
            free_(cause);
            // spawn_pane has already torn the half-built pane down.
            return cmd_split_window_fail(wp, null_mut(), restore_zoom, flags, &raw mut sc);
        }
        if args_has(args, 'K') && args_has(args, 'O') {
            (*new_wp).flags |= window_pane_flags::PANE_CAPTUREALLKEYS;
        }
        if args_has(args, 'C') && args_has(args, 'O') {
            (*new_wp).flags |= window_pane_flags::PANE_CLOSEONCLICK;
        }
        if args_has(args, 'D') && args_has(args, 'O') {
            (*new_wp).flags |= window_pane_flags::PANE_CLOSEONCANCEL;
        }
        if !cmd_split_window_set_options(item, args, new_wp, lines) {
            return cmd_split_window_fail(wp, new_wp, restore_zoom, flags, &raw mut sc);
        }
        if args_has(args, 'T') {
            let title = format_single_from_target(item, args_get_(args, 'T'));
            screen_set_title(
                &mut (*new_wp).base,
                CStr::from_ptr(title.cast()).to_bytes(),
                false,
            );
            input_fire_pane_title_changed(new_wp, title);
            free_(title);
        }
        if input {
            match window_pane_start_input(new_wp, item, &raw mut cause) {
                -1 => {
                    cmdq_error!(item, "{}", _s(cause));
                    free_(cause);
                    return cmd_split_window_fail(wp, new_wp, restore_zoom, flags, &raw mut sc);
                }
                1 => {
                    input = false;
                }
                _ => (),
            }
        }
        if !flags.intersects(SPAWN_DETACHED) {
            cmd_find_from_winlink_pane(current, wl, new_wp, cmd_find_flags::empty());
        }

        if restore_zoom || (!flags.intersects(spawn_flags::SPAWN_FLOATING) && !args_has(args, 'O'))
        {
            window_pop_zoom((*wp).window);
            server_redraw_window((*wp).window);
        }
        server_redraw_session(s);

        if args_has(args, 'M') && is_floating {
            (*tc).tty.mouse_last_pane = (*new_wp).id as i32;
            (*tc).tty.mouse_drag_update = Some(cmd_split_window_mouse_resize);
            cmd_split_window_mouse_resize(tc, &raw mut (*cmdq_get_event(item)).m);
        }

        if args_has(args, 'P') {
            let mut template = args_get_(args, 'F');
            if template.is_null() {
                template = SPLIT_WINDOW_TEMPLATE;
            }
            let cp = format_single_cstr(item, template, tc, s, wl, new_wp);
            cmdq_print_bytes(item, CStr::from_ptr(cp.cast()).to_bytes());
            free_(cp);
        }

        let mut fs: cmd_find_state = zeroed(); // TODO use uninit
        cmd_find_from_winlink_pane(&raw mut fs, wl, new_wp, cmd_find_flags::empty());
        cmdq_insert_hook!(s, item, &raw mut fs, "after-split-window");

        if !sc.argv.is_null() {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        if input {
            return cmd_retval::CMD_RETURN_WAIT;
        }

        if args_has(args, 'W') {
            // With -W, block this command queue item until the command of the pane exits;
            // window_pane_wait_finish continues it.
            (*new_wp).wait_item = item;
            return cmd_retval::CMD_RETURN_WAIT;
        }
        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Size and move the floating pane that new-pane -M made so that it fills the rectangle between
/// the place where the mouse drag started and the mouse. The sums are made in 64 bits and the
/// results are kept in the window: a client can send any position.
unsafe fn cmd_split_window_mouse_resize(c: *mut client, m: *mut mouse_event) {
    unsafe {
        if (*c).tty.mouse_last_pane == -1 {
            return;
        }
        let wp = window_pane_find_by_id((*c).tty.mouse_last_pane as u32);
        if wp.is_null() || !window_pane_is_floating(wp) {
            (*c).tty.mouse_drag_update = None;
            return;
        }
        let w = (*wp).window;
        let lc = (*wp).layout_cell;
        if lc.is_null() {
            return;
        }

        let (x, y) = cmd_resize_pane_mouse_position(&*m, (*m).x, (*m).y);
        let border = i64::from(window_pane_get_pane_lines(wp) != pane_lines::PANE_LINES_NONE);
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
        let (xoff, mut sx) = span((*c).tty.mouse_drag_x, x);
        let (yoff, mut sy) = span((*c).tty.mouse_drag_y, y);

        if border != 0 {
            sx = if sx <= 2 { min } else { sx - 2 };
            sy = if sy <= 2 { min } else { sy - 2 };
        }
        let sx = sx.clamp(min, i64::from((*w).sx).max(min)) as u32;
        let sy = sy.clamp(min, i64::from((*w).sy).max(min)) as u32;
        let xoff = xoff.clamp(0, i64::from((*w).sx)) as i32;
        let yoff = yoff.clamp(0, i64::from((*w).sy)) as i32;

        layout_set_size(lc, sx, sy, xoff, yoff);
        layout_fix_panes(window_id_of(w), None);
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}
