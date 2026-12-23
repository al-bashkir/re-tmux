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

pub static CMD_RENAME_SESSION_ENTRY: cmd_entry = cmd_entry {
    name: "rename-session",
    alias: Some("rename"),

    args: args_parse::new("nt:", 1, 1, None),
    usage: "[-n] [-t target-session] new-name",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_rename_session_exec),
};

fn cmd_rename_session_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let Some(s) = cmdq_get_target_id(item).s else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let template = self_.args.string(0).map_or(&[][..], CStr::to_bytes);
    let tmp = if self_.args.has(b'n') {
        template.to_vec()
    } else {
        format_single_from_target_bytes(item, template)
    };
    if !check_name_bytes(&tmp) {
        invalid_name_error_id(item, "session", &tmp);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    // check_name has seen it is valid UTF-8, so clean_name gives a name.
    let newname = clean_name_bytes(&tmp, false).unwrap_or_default();
    let Some(oldname) = with_state(|st| st.sessions.with_any(s, |s| s.name.clone())) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    if newname == oldname {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if find_session_id_by_name(&newname).is_some() {
        cmdq_error_id!(item, "duplicate session: {}", newname);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let mut ep = event_payload_create();
    event_payload_set_target(
        &mut ep,
        &cmd_find_state::from_session(s, cmd_find_flags::empty()),
    );
    event_payload_set_session_id(&mut ep, "session", s);
    event_payload_set_string(&mut ep, "old_name", oldname.as_bytes());
    event_payload_set_string(&mut ep, "new_name", newname.as_bytes());

    rename_session(s, &oldname, &newname);
    with_state(|st| st.sessions.with_mut_any(s, |s| s.name = newname.into()));

    server_status_session_id(s);
    events_fire("session-renamed", ep);

    cmd_retval::CMD_RETURN_NORMAL
}
