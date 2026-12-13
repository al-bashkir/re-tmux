// retmux only, tmux 3.8 has no such commands.
// No forbid: `agent_sidebar_cycle` takes a raw client pointer.
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

pub static CMD_NEXT_AGENT_ENTRY: cmd_entry = cmd_entry {
    name: "next-agent",
    alias: None,

    args: args_parse::new("ac:", 0, 0, None),
    usage: "[-a] [-c target-client]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: CmdExec::Safe(cmd_next_agent_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_PREVIOUS_AGENT_ENTRY: cmd_entry = cmd_entry {
    name: "previous-agent",
    alias: None,

    args: args_parse::new("ac:", 0, 0, None),
    usage: "[-a] [-c target-client]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: CmdExec::Safe(cmd_next_agent_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_next_agent_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    // CMD_CLIENT_CFLAG without CANFAIL: the target client is found.
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    if with_state(|st| st.clients.with_any(tc, client_session_id))
        .flatten()
        .is_none()
    {
        cmdq_error_id!(item, "no current session");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let forward = std::ptr::eq(self_.entry, &CMD_NEXT_AGENT_ENTRY);
    // SAFETY: the client has a session (checked above), and the session has a current window.
    let result = unsafe { agent_sidebar_cycle(client_ptr_any(tc), self_.args.has(b'a'), forward) };
    if let Err(error) = result {
        cmdq_error_id!(item, "{}", error);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    cmd_retval::CMD_RETURN_NORMAL
}
