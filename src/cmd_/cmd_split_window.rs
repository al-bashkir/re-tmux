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
use crate::options_::{options_set_number, options_set_string};
use crate::*;

const SPLIT_WINDOW_TEMPLATE: *const u8 = c!("#{session_name}:#{window_index}.#{pane_index}");

pub static CMD_NEW_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "new-pane",
    alias: Some("newp"),

    args: args_parse::new("bc:de:fF:hIkl:Lm:p:PR:s:S:t:vx:X:y:Y:Z", 0, -1, None),
    usage: "[-bdefhIklPvZ] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: cmd_split_window_exec,
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SPLIT_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "split-window",
    alias: Some("splitw"),

    args: args_parse::new("bc:de:fF:hIkl:m:p:PR:s:S:t:vZ", 0, -1, None),
    usage: "[-bdefhIklPvZ] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: cmd_split_window_exec,
    source: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_split_window_get_floating_cell(
    item: *mut cmdq_item,
    args: *mut args,
    w: *mut window,
) -> *mut layout_cell {
    unsafe {
        let mut cause = null_mut();
        let (mut x, mut y, mut sx, mut sy) = (0, 0, 0, 0);

        if window_pane_floating_geometry(
            w,
            &raw mut x,
            &raw mut y,
            &raw mut sx,
            &raw mut sy,
            item,
            args,
            &raw mut cause,
        ) != 0
        {
            cmdq_error!(item, "invalid floating pane geometry {}", _s(cause));
            free_(cause);
            return null_mut();
        }

        // Floating panes sit in layout cells which are not in the layout_root tree so we call it
        // with parent == NULL.
        let lc = layout_create_cell(null_mut());
        (*lc).xoff = x as i32;
        (*lc).yoff = y as i32;
        (*lc).sx = sx;
        (*lc).sy = sy;

        lc
    }
}

unsafe fn cmd_split_window_get_tiled_cell(
    item: *mut cmdq_item,
    args: *mut args,
    w: *mut window,
    wp: *mut window_pane,
    mut flags: spawn_flags,
) -> *mut layout_cell {
    unsafe {
        let mut type_ = layout_type::LAYOUT_TOPBOTTOM;
        let mut cause = null_mut();
        let mut size = 0;

        if (*wp).flags.intersects(window_pane_flags::PANE_FLOATING) {
            cmdq_error!(item, "can't split a floating pane");
            return null_mut();
        }

        if window_pane_tiled_geometry(
            w,
            wp,
            &raw mut size,
            &raw mut flags,
            &raw mut type_,
            item,
            args,
            &raw mut cause,
        ) != 0
        {
            cmdq_error!(item, "invalid tiled geometry {}", _s(cause));
            free_(cause);
            return null_mut();
        }

        window_push_zoom((*wp).window, true, args_has(args, 'Z'));
        let lc = layout_split_pane(wp, type_, size, flags);
        if lc.is_null() {
            cmdq_error!(item, "no space for new pane");
        }
        lc
    }
}

/// Set the styles and what happens on exit for a new pane from -s, -S, -R, -k and -m. Return false
/// (after an error) if a style is not valid.
unsafe fn cmd_split_window_set_options(
    item: *mut cmdq_item,
    args: *mut args,
    new_wp: *mut window_pane,
) -> bool {
    unsafe {
        let style = args_get_(args, 's');
        if !style.is_null() {
            if options_set_string!((*new_wp).options, "window-style", false, "{}", _s(style))
                .is_null()
            {
                cmdq_error!(item, "bad style: {}", _s(style));
                return false;
            }
            options_set_string!(
                (*new_wp).options,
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
                (*new_wp).options,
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
            && options_set_string!((*new_wp).options, "pane-border-style", false, "{}", _s(style))
                .is_null()
        {
            cmdq_error!(item, "bad inactive border style: {}", _s(style));
            return false;
        }
        if args_has(args, 'k') || args_has(args, 'm') {
            options_set_number((*new_wp).options, "remain-on-exit", 3);
            if args_has(args, 'm') {
                options_set_string!(
                    (*new_wp).options,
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

        // Floating panes are not enabled yet: C 3.7 has `!args_has(args, 'L')` here for new-pane.
        let is_floating = false;
        let mut input = args_has(args, 'I') && count == 0;

        let mut flags = if is_floating {
            spawn_flags::SPAWN_FLOATING
        } else {
            spawn_flags::empty()
        };
        if args_has(args, 'b') {
            flags |= SPAWN_BEFORE;
        }
        if args_has(args, 'f') {
            flags |= SPAWN_FULLSIZE;
        }
        if input || (count == 1 && *args_string(args, 0) == b'\0') {
            flags |= SPAWN_EMPTY;
        }

        let lc = if is_floating {
            cmd_split_window_get_floating_cell(item, args, w)
        } else {
            cmd_split_window_get_tiled_cell(item, args, w, wp, flags)
        };
        if lc.is_null() {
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
        if args_has(args, 'd') {
            sc.flags |= SPAWN_DETACHED;
        }
        if args_has(args, 'Z') {
            sc.flags |= SPAWN_ZOOM;
        }

        let new_wp = spawn_pane(&raw mut sc, &raw mut cause);
        if new_wp.is_null() {
            cmdq_error!(item, "create pane failed: {}", _s(cause));
            free_(cause);
            if !sc.argv.is_null() {
                cmd_free_argv(sc.argc, sc.argv);
            }
            environ_free(sc.environ);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if !cmd_split_window_set_options(item, args, new_wp) {
            if !sc.argv.is_null() {
                cmd_free_argv(sc.argc, sc.argv);
            }
            environ_free(sc.environ);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if input {
            match window_pane_start_input(new_wp, item, &raw mut cause) {
                -1 => {
                    server_client_remove_pane(new_wp);
                    if !is_floating {
                        layout_close_pane(new_wp);
                    }
                    window_remove_pane((*wp).window, new_wp);
                    cmdq_error!(item, "{}", _s(cause));
                    free_(cause);
                    if !sc.argv.is_null() {
                        cmd_free_argv(sc.argc, sc.argv);
                    }
                    environ_free(sc.environ);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
                1 => {
                    input = false;
                }
                _ => (),
            }
        }
        if !args_has(args, 'd') {
            cmd_find_from_winlink_pane(current, wl, new_wp, cmd_find_flags::empty());
        }

        if !is_floating {
            window_pop_zoom((*wp).window);
            server_redraw_window((*wp).window);
        }
        server_status_session(s);

        if args_has(args, 'P') {
            let mut template = args_get_(args, 'F');
            if template.is_null() {
                template = SPLIT_WINDOW_TEMPLATE;
            }
            let cp = format_single(item, &cstr_to_str(template), tc, s, wl, new_wp);
            cmdq_print!(item, "{}", _s(cp));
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
        cmd_retval::CMD_RETURN_NORMAL
    }
}
