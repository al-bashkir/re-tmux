// retmux only, tmux 3.8 has no such command.
#![forbid(unsafe_code)]

use crate::*;

pub static CMD_SET_AGENT_STATE_ENTRY: cmd_entry = cmd_entry {
    name: "set-agent-state",
    alias: None,

    args: args_parse::new("i:t:", 0, 1, None),
    usage: "[-i session-id] [-t target-pane] [state]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_set_agent_state_exec),
};

fn cmd_set_agent_state_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    // The target pane is found: the target flag does not allow a missing pane.
    let Some(wp) = cmdq_get_target_id(item)
        .wp
        .filter(|&wp| !pane_ptr(wp).is_null())
    else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    let id = args.flag_values(b'i').last().and_then(args_value::as_bytes);
    if args.count() == 0 && id.is_none() {
        let usage = format!("usage: {} {}", self_.entry.name, self_.entry.usage);
        cmdq_error_bytes_id(item, usage.as_bytes());
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Check both words before anything changes.
    if let Some(id) = id
        && !persist_state::valid_agent_id(id)
    {
        cmdq_error_bytes_id(item, &[b"invalid session id: ", id].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let state = match args.string(0) {
        None => None,
        Some(word) => {
            let word = word.to_bytes();
            let Ok(state) = AgentState::parse_report(word) else {
                cmdq_error_bytes_id(item, &[b"invalid agent state: ", word].concat());
                return cmd_retval::CMD_RETURN_ERROR;
            };
            Some(state)
        }
    };

    if let Some(state) = state {
        agents_report(wp, state);
    }
    if let Some(id) = id
        && !agents_report_session(wp, id)
    {
        cmdq_error_bytes_id(item, b"no agent in pane");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    cmd_retval::CMD_RETURN_NORMAL
}
