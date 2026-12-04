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
use crate::compat::tree::rb_foreach;
use crate::*;

const NEW_WINDOW_TEMPLATE: *const u8 = c!("#{session_name}:#{window_index}.#{pane_index}");

pub static CMD_NEW_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "new-window",
    alias: Some("neww"),

    args: args_parse::new("abc:de:EF:kn:PSt:", 0, -1, None),
    usage: "[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::CMD_FIND_WINDOW_INDEX,
    ),

    flags: cmd_flag::empty(),
    exec: cmd_new_window_exec,
    source: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_new_window_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let c = cmdq_get_client(item);
        let current = cmdq_get_current(item);
        let target = cmdq_get_target(item);
        let mut sc: spawn_context = zeroed();
        let tc = cmdq_get_target_client(item);
        let s = (*target).s;
        let wl = (*target).wl;
        let mut new_wl: *mut winlink = null_mut();
        let mut idx = (*target).idx;
        // before;
        let mut cause = null_mut();
        let count = args_count(args);

        if args_has(args, 'E') && count != 0 && (count != 1 || *args_string(args, 0) != b'\0') {
            cmdq_error!(item, "command cannot be given for empty pane");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        // If -S is given, select an existing window instead of creating a new one: preferring -t if
        // it already points at a window, or otherwise -n if one exists with that name. If neither
        // matches, fall through and create a window as normal.
        let name = args_get(args, b'n');
        let mut wname: *mut u8 = null_mut();
        if !name.is_null() {
            let expanded = format_single_cstr(item, name, c, s, null_mut(), null_mut());
            if !check_name(expanded) {
                invalid_name_error(item, "window", expanded);
                free_(expanded);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            // check_name has seen it is valid UTF-8, so clean_name gives a name.
            wname = xstrdup__(&clean_name(expanded, false).unwrap_or_default());
            free_(expanded);
        }
        if args_has(args, 'S') {
            if idx != -1 {
                new_wl = winlink_find_by_index(&raw mut (*s).windows, idx);
            } else if !wname.is_null() {
                // The name is expanded already (C expands it a second time here).
                for wl in rb_foreach(&raw mut (*s).windows).map(NonNull::as_ptr) {
                    if libc::strcmp((*(*wl).window).name, wname) != 0 {
                        continue;
                    }
                    if new_wl.is_null() {
                        new_wl = wl;
                        continue;
                    }
                    cmdq_error!(item, "multiple windows named {}", _s(wname));
                    free_(wname);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }

        // Found an existing window to select instead of creating a new one.
        if !new_wl.is_null() {
            free_(wname);
            if args_has(args, 'd') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            if session_set_current(s, new_wl) == 0 {
                server_redraw_session(s);
            }
            if !c.is_null() && !(*c).session.is_null() {
                (*(*(*s).curw).window).latest = c as _;
            }
            recalculate_sizes();
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        let before = args_has(args, 'b');
        if args_has(args, 'a') || before {
            idx = winlink_shuffle_up(s, wl, before);
            if idx == -1 {
                idx = (*target).idx;
            }
        }

        sc.item = item;
        sc.s = s;
        sc.tc = tc;

        sc.name = wname;
        args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
        sc.environ = environ_create().as_ptr();

        let mut av = args_first_value(args, b'e');
        while !av.is_null() {
            environ_put(sc.environ, (*av).union_.string, environ_flags::empty());
            av = args_next_value(av);
        }

        sc.idx = idx;
        sc.cwd = args_get_(args, 'c');

        sc.flags = spawn_flags::empty();
        if args_has(args, 'E') || (count == 1 && *args_string(args, 0) == b'\0') {
            sc.flags |= SPAWN_EMPTY;
        }
        if args_has(args, 'd') {
            sc.flags |= SPAWN_DETACHED;
        }
        if args_has(args, 'k') {
            sc.flags |= SPAWN_KILL;
        }

        let new_wl = spawn_window(&raw mut sc, &raw mut cause);
        if new_wl.is_null() {
            cmdq_error!(item, "create window failed: {}", _s(cause));
            free_(cause);
            if !sc.argv.is_null() {
                cmd_free_argv(sc.argc, sc.argv);
            }
            environ_free(sc.environ);
            free_(wname);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if !args_has(args, 'd') || new_wl == (*s).curw {
            cmd_find_from_winlink(current, new_wl, cmd_find_flags::empty());
            server_redraw_session_group(s);
        } else {
            server_status_session_group(s);
        }

        if args_has(args, 'P') {
            let mut template = args_get_(args, 'F');
            if template.is_null() {
                template = NEW_WINDOW_TEMPLATE;
            }
            let cp = format_single(item, &cstr_to_str(template), tc, s, new_wl, (*(*new_wl).window).active);
            cmdq_print_bytes(item, CStr::from_ptr(cp.cast()).to_bytes());
            free_(cp);
        }

        let mut fs: cmd_find_state = zeroed(); //TODO can be uninit
        cmd_find_from_winlink(&raw mut fs, new_wl, cmd_find_flags::empty());
        cmdq_insert_hook!(s, item, &raw mut fs, "after-new-window");

        if !sc.argv.is_null() {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        free_(wname);
        cmd_retval::CMD_RETURN_NORMAL
    }
}
