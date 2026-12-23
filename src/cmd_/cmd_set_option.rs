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

use crate::options_::*;
use crate::*;

pub static CMD_SET_OPTION_ENTRY: cmd_entry = cmd_entry {
    name: "set-option",
    alias: Some("set"),

    args: args_parse::new("aFgopqst:uUw", 1, 2, Some(cmd_set_option_args_parse)),
    usage: "[-aFgopqsuUw] [-t target-pane] option [value]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_set_option_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SET_WINDOW_OPTION_ENTRY: cmd_entry = cmd_entry {
    name: "set-window-option",
    alias: Some("setw"),

    args: args_parse::new("aFgoqt:u", 1, 2, Some(cmd_set_option_args_parse)),
    usage: "[-aFgoqu] [-t target-window] option [value]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_set_option_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SET_HOOK_ENTRY: cmd_entry = cmd_entry {
    name: "set-hook",
    alias: None,

    args: args_parse::new("agpERTt:uB:w", 0, 2, Some(cmd_set_option_args_parse)),
    usage: "[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_set_option_exec),
    source: cmd_entry_flag::zeroed(),
};

pub fn cmd_set_option_args_parse(args: &args, idx: u32) -> args_parse_type {
    // With -B the only argument is the command.
    if args.has(b'B') {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    match idx {
        1 => args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING,
        _ => args_parse_type::ARGS_PARSE_STRING,
    }
}

/// The text of an argument, or nothing if it is not there.
fn cmd_set_option_argument(args: &args, idx: u32) -> &[u8] {
    args.string(idx).map_or(&[][..], CStr::to_bytes)
}

/// set-hook -E: fire a user event (its name starts with @) with the target as its payload.
fn cmd_set_hook_event_exec(args: &args, item: CmdqItemId) -> cmd_retval {
    let target = cmdq_get_target_id(item);

    if args.count() == 0 {
        cmdq_error_id!(item, "missing argument");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args.count() != 1 {
        cmdq_error_id!(item, "too many arguments");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let argument = format_single_from_target_bytes(item, cmd_set_option_argument(args, 0));
    if argument.first() != Some(&b'@') {
        cmdq_error_id!(item, "event name must start with @");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let mut ep = event_payload_create();
    event_payload_set_target(&mut ep, &target);
    if let Some(c) = cmdq_get_client_id(item) {
        event_payload_set_client_id(&mut ep, "client", c);
    }
    if let Some(s) = target.s.filter(|&s| session_exists_any(s)) {
        event_payload_set_session_id(&mut ep, "session", s);
    }
    if let Some(w) = target.w.filter(|&w| window_exists_any(w)) {
        event_payload_set_window_id(&mut ep, "window", w);
    }
    if let Some(idx) = target.wl.and_then(winlink_idx) {
        event_payload_set_int(&mut ep, "window_index", idx);
    } else if target.idx != -1 {
        event_payload_set_int(&mut ep, "window_index", target.idx);
    }
    if let Some(wp) = target.wp.filter(|&wp| pane_exists_any(wp)) {
        event_payload_set_pane_id(&mut ep, "pane", wp);
    }
    events_fire(&argument, ep);
    cmd_retval::CMD_RETURN_NORMAL
}

/// set-hook -B: install a subscription that runs a hook when the value of a format changes, or
/// remove it with -u.
fn cmd_set_hook_monitor_exec(args: &args, item: CmdqItemId) -> cmd_retval {
    let target = cmdq_get_target_id(item);

    if args.count() > 1 {
        cmdq_error_id!(item, "too many arguments");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let value = args
        .flag_values(b'B')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or_default();
    let (name, type_, id, format) = match monitor_parse_bytes(value) {
        Some((name, type_, id, format)) if !args.has(b'u') => (name, type_, id, format),
        Some((name, type_, id, _)) => (name, type_, id, Vec::new()),
        None if args.has(b'u') => (
            value.to_vec(),
            monitor_type::MONITOR_SESSION,
            -1,
            Vec::new(),
        ),
        None => {
            cmdq_error_bytes_id(item, &[b"invalid subscription: ", value].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    if !is_user_option_name(&name) {
        cmdq_error_id!(item, "monitor hook name must start with @");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let flags = OptionsScopeFlags::from_args(args);
    let owner = match options_scope_from_name_state(&flags, false, &name, &target) {
        Ok((_, owner)) => owner,
        Err(cause) => {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let mut fs = cmd_find_state::default();
    fs.copy_from(&target);

    if args.has(b'u') {
        hooks_monitor_remove(owner, &name);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.count() != 0 {
        let command = cmd_set_option_argument(args, 0);
        options_write(owner, |set| {
            let command = if args.has(b'a') && set.is_set(&name) {
                [set.string(&name).as_slice(), command].concat()
            } else {
                command.to_vec()
            };
            set.set_string(&name, false, &command);
        });
        options_changed(&name, owner);
    }

    let s = if owner.is_global() { None } else { target.s };
    let flags = if args.has(b'T') {
        MONITOR_NOTIFY_TRUE
    } else {
        0
    };
    hooks_monitor_add(owner, &name, type_, id, &format, flags, &fs, s);
    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_set_option_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let append = args.has(b'a');
    let target = cmdq_get_target_id(item);
    let hook = std::ptr::eq(self_.entry, &raw const CMD_SET_HOOK_ENTRY);
    let window = std::ptr::eq(self_.entry, &raw const CMD_SET_WINDOW_OPTION_ENTRY);

    if hook && args.has(b'E') {
        return cmd_set_hook_event_exec(args, item);
    }
    if hook && args.has(b'B') {
        return cmd_set_hook_monitor_exec(args, item);
    }
    if args.count() == 0 {
        cmdq_error_id!(item, "missing argument");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Expand argument.
    let argument = format_single_from_target_bytes(item, cmd_set_option_argument(args, 0));

    // If set-hook -R, fire the hook straight away.
    if hook && args.has(b'R') {
        hooks_run(item, &argument);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // Parse option name and array key.
    let (name, array_key) = match options_match_name(&argument) {
        Ok(found) => found,
        Err(why) => {
            if args.has(b'q') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            if why == OptionsMatchError::Ambiguous {
                cmdq_error_bytes_id(item, &[b"ambiguous option: ", argument.as_slice()].concat());
            } else {
                cmdq_error_bytes_id(item, &[b"invalid option: ", argument.as_slice()].concat());
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let mut value = args.string(1).map(|value| value.to_bytes().to_vec());
    if args.has(b'F')
        && let Some(text) = &value
    {
        value = Some(format_single_from_target_bytes(item, text));
    }

    // Get the scope and table for the option.
    let flags = OptionsScopeFlags::from_args(args);
    let (scope, owner) = match options_scope_from_name_state(&flags, window, &name, &target) {
        Ok(found) => found,
        Err(cause) => {
            if args.has(b'q') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let array_key = array_key.as_deref();

    // Read what the checks and the change need. The scope found the owner a moment ago, so its
    // options are there.
    let Some((is_array, is_set, has_key, oe)) = options_read(&[owner], |sets| {
        (
            sets[0].is_array(&name),
            sets[0].is_set(&name),
            array_key.is_some_and(|key| sets[0].has_array_key(&name, key)),
            sets[0].table_entry(&name),
        )
    }) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // Check that array options and keys match up.
    if array_key.is_some() && (is_user_option_name(&name) || !is_array) {
        cmdq_error_bytes_id(item, &[b"not an array: ", argument.as_slice()].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // With -o, check this option is not already set.
    if !args.has(b'u') && args.has(b'o') {
        let already = if array_key.is_some() { has_key } else { is_set };
        if already {
            if args.has(b'q') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error_bytes_id(item, &[b"already set: ", argument.as_slice()].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    // A user option and monitor-silence act only when their effective value changes: a redraw,
    // and a new start of the silence timers, are not free.
    let user = is_user_option_name(&name);
    let silence = name.as_slice() == b"monitor-silence";
    let effective = |owner: OptionsOwner| {
        options_read(&[owner], |sets| options_get_user(sets[0], &name)).flatten()
    };
    let silence_of = |owner: OptionsOwner| {
        silence
            .then(|| options_read(&[owner], |sets| sets[0].number(&name)))
            .flatten()
    };
    let old_value = user.then(|| effective(owner)).flatten();
    let old_silence = silence_of(owner);
    let mut pane_changed = false;

    // Change the option. Each write ends the options that it removed.
    if args.has(b'U')
        && scope == OPTIONS_TABLE_WINDOW
        && let Some(w) = target.w
    {
        let inherited = user.then(|| effective(OptionsOwner::Window(w))).flatten();
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            let removed = options_write(OptionsOwner::Pane(wp), |po| {
                po.is_set(&name).then(|| {
                    if user {
                        pane_changed |= options_get_user(po, &name) != inherited;
                    }
                    options_remove_or_default_name(po, &name, array_key)
                })
            })
            .flatten();
            if let Some(Err(cause)) = removed {
                cmdq_error_bytes_id(item, &cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }
    if args.has(b'u') || args.has(b'U') {
        if !is_set && !pane_changed {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        // A default that is a command is parsed before the write (it reads the aliases).
        let command = is_set.then(|| options_default_command(&name));
        let removed = command.and_then(|command| {
            options_write(owner, |set| {
                options_remove_or_default_parsed(set, &name, array_key, command)
            })
        });
        if let Some(Err(cause)) = removed {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if is_user_option_name(&name) {
        let Some(value) = &value else {
            cmdq_error_id!(item, "empty value");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        options_write(owner, |set| set.set_string(&name, append, value));
        if hook {
            hooks_add_event(&name);
        }
    } else if array_key.is_none() && !is_array {
        let oname = oe.map_or(name.as_slice(), |oe| oe.name.as_bytes());
        if let Some(Err(cause)) =
            options_from_string_bytes(owner, oe, oname, value.as_deref(), append)
        {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        let Some(value) = &value else {
            cmdq_error_id!(item, "empty value");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        let result = options_set_array(owner, &name, array_key, until_nul(value), append);
        if let Some(Err(cause)) = result {
            cmdq_error_bytes_id(item, cause.to_bytes());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    let changed = if user {
        effective(owner) != old_value
    } else if silence {
        silence_of(owner) != old_silence
    } else {
        true
    };
    if changed || pane_changed {
        options_changed(&name, owner);
    } else {
        options_release_removed();
    }
    cmd_retval::CMD_RETURN_NORMAL
}
