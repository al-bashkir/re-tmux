// retmux only, tmux 3.8 has no such command.
// No forbid: `agent_sidebar_toggle` takes a raw client pointer.
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

pub static CMD_TOGGLE_AGENTS_ENTRY: cmd_entry = cmd_entry {
    name: "toggle-agents",
    alias: None,

    args: args_parse::new("c:", 0, 0, None),
    usage: "[-c target-client]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: CmdExec::Safe(cmd_toggle_agents_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_toggle_agents_exec(_self_: &cmd, item: CmdqItemId) -> cmd_retval {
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
    // SAFETY: the client has a session (checked above).
    unsafe { agent_sidebar_toggle(client_ptr_any(tc)) };

    cmd_retval::CMD_RETURN_NORMAL
}
