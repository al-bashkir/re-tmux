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
#![forbid(unsafe_code)]

use crate::*;

const NEW_WINDOW_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}.#{pane_index}";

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
    exec: CmdExec::Safe(cmd_new_window_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_new_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let c = cmdq_get_client_id(item);
    let target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let Some(s) = target.s else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let mut idx = target.idx;
    let count = args.count();
    // The first argument is empty: the pane has no command (`new-window ''`).
    let first_empty = args.string(0).is_some_and(|arg| arg.to_bytes().is_empty());

    if args.has(b'E') && count != 0 && (count != 1 || !first_empty) {
        cmdq_error_id!(item, "command cannot be given for empty pane");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // If -S is given, select an existing window instead of creating a new one: preferring -t if
    // it already points at a window, or otherwise -n if one exists with that name. If neither
    // matches, fall through and create a window as normal.
    let mut wname: Option<String> = None;
    if let Some(name) = args.flag_values(b'n').last().and_then(args_value::as_bytes) {
        let mut ft = FormatTree::new(
            cmdq_get_client_id(item),
            Some(item),
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(c, Some(s), None, None);
        let expanded = ft.expand(name);
        if !check_name_bytes(&expanded) {
            invalid_name_error_id(item, "window", &expanded);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        // check_name has seen it is valid UTF-8, so clean_name gives a name.
        wname = Some(clean_name_bytes(&expanded, false).unwrap_or_default());
    }
    let mut existing = None;
    if args.has(b'S') {
        if idx != -1 {
            existing = session_winlink_at(s, idx);
        } else if let Some(wname) = &wname {
            // The name is expanded already (C expands it a second time here).
            for wl in session_winlink_ids(s) {
                let named = winlink_window(wl).is_some_and(|w| {
                    with_state(|st| {
                        st.windows
                            .with_any(w, |win| win.name_bytes() == wname.as_bytes())
                    }) == Some(true)
                });
                if !named {
                    continue;
                }
                if existing.is_some() {
                    cmdq_error_id!(item, "multiple windows named {}", wname);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
                existing = Some(wl);
            }
        }
    }

    // Found an existing window to select instead of creating a new one.
    if let Some(existing) = existing {
        if args.has(b'd') {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if session_set_current_id(s, Some(existing)) == WindowMove::Moved {
            server_redraw_session_id(s);
        }
        if let Some(c) = c
            && with_state(|st| st.clients.with_any(c, |c| client_session_id(c).is_some()))
                == Some(true)
            && let Some(w) = session_curw(s).and_then(winlink_window)
        {
            window_set_latest_id(w, c);
        }
        recalculate_sizes();
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let before = args.has(b'b');
    if args.has(b'a') || before {
        idx = winlink_shuffle_up_id(s, target.wl, before);
        if idx == -1 {
            idx = target.idx;
        }
    }

    let mut env = Environ::new();
    for av in args.flag_values(b'e') {
        env.put(av.as_string().to_bytes(), environ_flags::empty());
    }

    let mut flags = spawn_flags::empty();
    if args.has(b'E') || (count == 1 && first_empty) {
        flags |= SPAWN_EMPTY;
    }
    if args.has(b'd') {
        flags |= SPAWN_DETACHED;
    }
    if args.has(b'k') {
        flags |= SPAWN_KILL;
    }

    let mut spec = WindowSpec {
        item: Some(item),
        s,
        wl: None,
        tc,
        name: wname.as_deref().map(str::as_bytes),
        argv: args.to_vector(),
        environ: env,
        idx,
        cwd: args.flag_values(b'c').last().map(args_value::as_string),
        flags,
    };
    let new_wl = match spawn_window_spec(&mut spec) {
        Ok(new_wl) => new_wl,
        Err(cause) => {
            cmdq_error_id!(item, "create window failed: {}", cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    if !args.has(b'd') || Some(new_wl) == session_curw(s) {
        cmdq_set_current_id(
            item,
            cmd_find_state::from_winlink(new_wl, cmd_find_flags::empty()),
        );
        server_redraw_session_group_id(s);
    } else {
        server_status_session_group_id(s);
    }

    if args.has(b'P') {
        let template = args
            .flag_values(b'F')
            .last()
            .and_then(args_value::as_bytes)
            .unwrap_or(NEW_WINDOW_TEMPLATE);
        let wp = winlink_window(new_wl)
            .and_then(|w| with_state(|st| st.windows.with_any(w, |win| win.active_id)))
            .flatten();
        let mut ft = FormatTree::new(
            cmdq_get_client_id(item),
            Some(item),
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(tc, Some(s), Some(new_wl), wp);
        cmdq_print_bytes_id(item, &ft.expand(template));
    }

    let fs = cmd_find_state::from_winlink(new_wl, cmd_find_flags::empty());
    cmdq_insert_hook_id(item, Some(&fs), format_args!("after-new-window"));

    cmd_retval::CMD_RETURN_NORMAL
}
