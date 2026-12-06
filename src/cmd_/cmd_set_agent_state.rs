// retmux only, tmux 3.8 has no such command.
use crate::*;

pub static CMD_SET_AGENT_STATE_ENTRY: cmd_entry = cmd_entry {
    name: "set-agent-state",
    alias: None,

    args: args_parse::new("i:t:", 0, 1, None),
    usage: "[-i session-id] [-t target-pane] [state]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: cmd_set_agent_state_exec,
};

unsafe fn cmd_set_agent_state_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    // SAFETY: the command has at most one argument and a target pane; the value of -i is a C
    // string.
    unsafe {
        let args = cmd_get_args(self_);
        let wp = (*cmdq_get_target(item)).wp;

        let id = cstr_bytes(args_get(args, b'i'));
        if args_count(args) == 0 && id.is_none() {
            let entry = cmd_get_entry(self_);
            let usage = format!("usage: {} {}", entry.name, entry.usage);
            cmdq_error_bytes(item, usage.as_bytes());
            return cmd_retval::CMD_RETURN_ERROR;
        }

        // Check both words before anything changes.
        if let Some(id) = id
            && !persist_state::valid_agent_id(id)
        {
            cmdq_error_bytes(item, &[b"invalid session id: ", id].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let state = if args_count(args) == 0 {
            None
        } else {
            let word = CStr::from_ptr(args_string(args, 0).cast()).to_bytes();
            let Ok(state) = AgentState::parse_report(word) else {
                cmdq_error_bytes(item, &[b"invalid agent state: ", word].concat());
                return cmd_retval::CMD_RETURN_ERROR;
            };
            Some(state)
        };

        if let Some(state) = state {
            agents_report(wp, state);
        }
        if let Some(id) = id
            && !agents_report_session(wp, id)
        {
            cmdq_error_bytes(item, b"no agent in pane");
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
