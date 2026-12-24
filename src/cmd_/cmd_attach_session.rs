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

use super::*;

pub static CMD_ATTACH_SESSION_ENTRY: cmd_entry = cmd_entry {
    name: "attach-session",
    alias: Some("attach"),

    args: args_parse::new("c:dEf:rt:x", 0, 0, None),
    usage: "[-dErx] [-c working-directory] [-f flags] [-t target-session]",

    flags: cmd_flag::CMD_STARTSERVER.union(cmd_flag::CMD_READONLY),
    exec: CmdExec::Safe(cmd_attach_session_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_attach_session_is_readonly(c: ClientId) -> bool {
    client_flags_and_session(c).is_some_and(|(flags, _)| flags.intersects(client_flag::READONLY))
}

/// Detach the clients of a session but one (`-d` and `-x`).
fn cmd_attach_session_detach_others(s: SessionId, c: ClientId, msgtype: msgtype) {
    for c_loop in all_client_ids() {
        let session = with_state(|st| st.clients.with_any(c_loop, client_session_id)).flatten();
        if session != Some(s) || c == c_loop {
            continue;
        }
        server_client_detach_id(c_loop, msgtype);
    }
}

/// Attach the client of an item to the session that a target names. `cflag` is the working
/// directory of the session (a format), `fflag` the flags of the client.
#[expect(clippy::too_many_arguments, reason = "the arguments of the command")]
pub fn cmd_attach_session(
    item: CmdqItemId,
    tflag: Option<&[u8]>,
    dflag: bool,
    xflag: bool,
    rflag: bool,
    cflag: Option<&CStr>,
    eflag: bool,
    fflag: Option<&CStr>,
) -> cmd_retval {
    let c = cmdq_get_client_id(item);

    if all_session_ids().next().is_none() {
        cmdq_error_id!(item, "no sessions");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let Some(c) = c else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // A read-only client detaches nothing and changes no directory, window or pane.
    let readonly = cmd_attach_session_is_readonly(c);
    if readonly && (dflag || xflag || cflag.is_some()) {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if server_client_check_nested_id(c) {
        cmdq_error_id!(
            item,
            "sessions should be nested with care, unset $TMUX to force",
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let (type_, flags) = if tflag.is_some_and(|tflag| tflag.iter().any(|&b| b == b':' || b == b'.'))
    {
        (cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty())
    } else {
        (
            cmd_find_type::CMD_FIND_SESSION,
            cmd_find_flags::CMD_FIND_PREFER_UNATTACHED,
        )
    };
    let mut target = cmd_find_state::default();
    if target.find_target(item, tflag, type_, flags) != 0 {
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let Some(s) = target.s else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (wl, wp) = (target.wl, target.wp);

    if readonly
        && (wl != session_curw(s)
            || wp.is_some_and(|wp| {
                wl.and_then(winlink_window).and_then(window_active_id) != Some(wp)
            }))
    {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if let Some(wl) = wl {
        if let Some(wp) = wp
            && let Some(w) = pane_window_id(wp)
        {
            window_redraw_active_switch_id(w, wp, true);
            window_set_active_pane_id(w, wp, true);
        }
        session_set_current_id(s, Some(wl));
        let current = match wp {
            Some(wp) => cmd_find_state::from_winlink_pane(wl, wp, cmd_find_flags::empty()),
            None => cmd_find_state::from_winlink(wl, cmd_find_flags::empty()),
        };
        cmdq_set_current_id(item, current);
    }

    if let Some(cflag) = cflag {
        let mut ft = FormatTree::new(
            cmdq_get_client_id(item),
            Some(item),
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(Some(c), Some(s), wl, wp);
        let cwd = CString::new(until_nul(&ft.expand(cflag.to_bytes()))).unwrap_or_default();
        session_set_cwd(s, &cwd);
    }
    if let Some(fflag) = fflag {
        server_client_set_flags_id(c, fflag);
    }
    if rflag {
        if readonly && server_client_is_other_user_id(c) {
            cmdq_error_id!(item, "client is read-only");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                c.flags |= client_flag::READONLY | client_flag::IGNORESIZE;
            })
        });
    }

    client_save_last_session_id(c);
    let has_session = client_flags_and_session(c).is_some_and(|(_, s)| s.is_some());
    let msgtype = if xflag {
        msgtype::MSG_DETACHKILL
    } else {
        msgtype::MSG_DETACH
    };
    if has_session {
        if dflag || xflag {
            cmd_attach_session_detach_others(s, c, msgtype);
        }
        if !eflag && !cmd_attach_session_is_readonly(c) {
            environ_update_session_id(c, s);
        }

        server_client_set_session(c, Some(s));
        if !cmdq_get_flags_id(item).intersects(cmdq_state_flags::CMDQ_STATE_REPEAT) {
            server_client_set_key_table(c, None);
        }
    } else {
        if let Err(cause) = server_client_open(c) {
            cmdq_error_id!(item, "open terminal failed: {}", _b(&cause));
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if dflag || xflag {
            cmd_attach_session_detach_others(s, c, msgtype);
        }
        if !eflag && !cmd_attach_session_is_readonly(c) {
            environ_update_session_id(c, s);
        }

        server_client_set_session(c, Some(s));
        server_client_set_key_table(c, None);

        server_client_send_ready_id(c);
        events_fire_client("client-attached", c);
        with_state(|st| {
            st.clients
                .with_mut_any(c, |c| c.flags |= client_flag::ATTACHED)
        });

        if CFG_FINISHED.load(atomic::Ordering::Acquire) {
            cfg_show_causes_id(Some(s), cmd_attach_session_is_readonly(c));
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_attach_session_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let value = |flag| args.flag_values(flag).last();

    cmd_attach_session(
        item,
        value(b't').and_then(args_value::as_bytes),
        args.has(b'd'),
        args.has(b'x'),
        args.has(b'r'),
        value(b'c').and_then(args_value::as_c_str),
        args.has(b'E'),
        value(b'f').and_then(args_value::as_c_str),
    )
}
