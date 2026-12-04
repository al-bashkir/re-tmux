// retmux only, tmux 3.8 has no such command.
use crate::*;

pub static CMD_SET_AGENT_STATE_ENTRY: cmd_entry = cmd_entry {
    name: "set-agent-state",
    alias: None,

    args: args_parse::new("t:", 1, 1, None),
    usage: "[-t target-pane] state",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: cmd_set_agent_state_exec,
};

unsafe fn cmd_set_agent_state_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    // SAFETY: the command has one argument and a target pane.
    unsafe {
        let args = cmd_get_args(self_);
        let wp = (*cmdq_get_target(item)).wp;

        let word = CStr::from_ptr(args_string(args, 0).cast()).to_bytes();
        let Ok(state) = AgentState::parse_report(word) else {
            cmdq_error_bytes(item, &[b"invalid agent state: ", word].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        };

        agents_report(wp, state);
    }

    cmd_retval::CMD_RETURN_NORMAL
}
