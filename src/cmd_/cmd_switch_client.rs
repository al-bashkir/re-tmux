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

pub static CMD_SWITCH_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "switch-client",
    alias: Some("switchc"),

    args: args_parse::new("c:EFlnO:pt:rT:Z", 0, 0, None),
    usage: "[-ElnprZ] [-c target-client] [-t target-session] [-T key-table] [-O order]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: CmdExec::Safe(cmd_switch_client_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_switch_client_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let tflag = args.flag_values(b't').last().and_then(args_value::as_bytes);
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // A read-only client changes no other client.
    let c = cmdq_get_client_id(item);
    let issuer_readonly = c
        .and_then(client_flags_and_session)
        .is_some_and(|(flags, _)| flags.intersects(client_flag::READONLY));
    if issuer_readonly && c != Some(tc) {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let (type_, flags) =
        if tflag.is_some_and(|tflag| tflag.iter().any(|b| b":.%".contains(b)) || tflag == b"=") {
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
    let mut s = target.s;
    let (wl, wp) = (target.wl, target.wp);

    // A read-only client does not change the current window or the active pane.
    if issuer_readonly
        && let Some(s) = s
        && (wl != session_curw(s)
            || wp.is_some_and(|wp| {
                wl.and_then(winlink_window).and_then(window_active_id) != Some(wp)
            }))
    {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'r') {
        // A client of another user that is read-only must not make itself or another client
        // read-write. (C reads the issuing client without a check for NULL.)
        let c = cmdq_get_client_id(item);
        let readonly = client_flags_and_session(tc)
            .is_some_and(|(flags, _)| flags.intersects(client_flag::READONLY));
        if readonly && c.is_some_and(server_client_is_other_user_id) {
            cmdq_error_id!(item, "client is read-only");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        with_state(|st| {
            st.clients.with_mut_any(tc, |tc| {
                if tc.flags.intersects(client_flag::READONLY) {
                    tc.flags &= !(client_flag::READONLY | client_flag::IGNORESIZE);
                } else {
                    tc.flags |= client_flag::READONLY | client_flag::IGNORESIZE;
                }
            });
        });
    }

    if let Some(tablename) = args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        let Some(table) = key_tables_get(tablename, false) else {
            let mut msg = b"table ".to_vec();
            msg.extend_from_slice(tablename);
            msg.extend_from_slice(b" doesn't exist");
            cmdq_error_bytes_id(item, &msg);
            return cmd_retval::CMD_RETURN_ERROR;
        };
        server_client_replace_key_table_id(tc, table);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let Some(sort_crit) = sort_criteria_of_args_checked(args, item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let (session, last_session) = with_state(|st| {
        st.clients
            .with_any(tc, |c| (client_session_id(c), client_last_session_id(c)))
    })
    .unwrap_or_default();

    if args.has(b'n') {
        s = session.and_then(|session| session_next_session_id(session, &sort_crit));
        if s.is_none() {
            cmdq_error_id!(item, "can't find next session");
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args.has(b'p') {
        s = session.and_then(|session| session_previous_session_id(session, &sort_crit));
        if s.is_none() {
            cmdq_error_id!(item, "can't find previous session");
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args.has(b'l') {
        s = last_session.filter(|&last| session_exists(last));
        if s.is_none() {
            cmdq_error_id!(item, "can't find last session");
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        if cmdq_get_client_id(item).is_none() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if let (Some(wl), Some(wp)) = (wl, wp)
            && let Some(w) = winlink_window(wl)
            && Some(wp) != window_active_id(w)
        {
            let visible = if window_modal_id(w).is_some_and(|modal| wp != modal) {
                true
            } else {
                window_pane_is_visible_id(wp)
            };
            if !visible && window_push_zoom_id(w, false, args.has(b'Z')) {
                server_redraw_window_id(w);
            }
            window_redraw_active_switch_id(w, wp);
            window_set_active_pane_id(w, wp, true);
            if !visible && window_pop_zoom_id(w) {
                server_redraw_window_id(w);
            }
        }
        if let (Some(s), Some(wl)) = (s, wl) {
            session_set_current_id(s, Some(wl));
            cmdq_set_current_id(
                item,
                cmd_find_state::from_session(s, cmd_find_flags::empty()),
            );
        }
    }

    let Some(s) = s else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    if !args.has(b'E') {
        // Not for a read-only client: its environment changes no session.
        if client_flags_and_session(tc)
            .is_some_and(|(flags, _)| !flags.intersects(client_flag::READONLY))
        {
            environ_update_session_id(tc, s);
        }
    }

    server_client_set_session(tc, Some(s));
    if !cmdq_get_flags_id(item).intersects(cmdq_state_flags::CMDQ_STATE_REPEAT) {
        server_client_set_key_table(tc, None);
    }

    cmd_retval::CMD_RETURN_NORMAL
}
