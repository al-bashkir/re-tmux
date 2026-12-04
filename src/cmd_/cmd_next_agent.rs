// retmux only, tmux 3.8 has no such commands.
use crate::*;

pub static CMD_NEXT_AGENT_ENTRY: cmd_entry = cmd_entry {
    name: "next-agent",
    alias: None,

    args: args_parse::new("ac:", 0, 0, None),
    usage: "[-a] [-c target-client]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: cmd_next_agent_exec,
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_PREVIOUS_AGENT_ENTRY: cmd_entry = cmd_entry {
    name: "previous-agent",
    alias: None,

    args: args_parse::new("ac:", 0, 0, None),
    usage: "[-a] [-c target-client]",

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_CFLAG),
    exec: cmd_next_agent_exec,
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_next_agent_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    // SAFETY: CMD_CLIENT_CFLAG without CANFAIL: the target client is not null.
    unsafe {
        let args = cmd_get_args(self_);
        let tc = cmdq_get_target_client(item);
        if (*tc).session.is_null() {
            cmdq_error!(item, "no current session");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let forward = std::ptr::eq(cmd_get_entry(self_), &CMD_NEXT_AGENT_ENTRY);
        if let Err(error) = agent_sidebar_cycle(tc, args_has(args, 'a'), forward) {
            cmdq_error!(item, "{}", error);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
