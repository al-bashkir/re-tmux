// retmux only, tmux 3.8 has no such command.
use crate::*;

pub static CMD_TOGGLE_AGENTS_ENTRY: cmd_entry = cmd_entry {
    name: "toggle-agents",
    alias: None,

    args: args_parse::new("c:", 0, 0, None),
    usage: "[-c target-client]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: cmd_toggle_agents_exec,
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_toggle_agents_exec(_self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    // SAFETY: CMD_CLIENT_CFLAG without CANFAIL: the target client is not null.
    unsafe {
        let tc = cmdq_get_target_client(item);
        if (*tc).session.is_null() {
            cmdq_error!(item, "no current session");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        agent_sidebar_toggle(tc);
    }

    cmd_retval::CMD_RETURN_NORMAL
}
