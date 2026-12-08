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
#![deny(clippy::undocumented_unsafe_blocks)]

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
    if let Some(s) = target.s.filter(|&s| !session_ptr_any(s).is_null()) {
        event_payload_set_session_id(&mut ep, "session", s);
    }
    if let Some(w) = target.w.filter(|&w| !window_ptr_any(w).is_null()) {
        event_payload_set_window_id(&mut ep, "window", w);
    }
    if let Some(idx) = target.wl.and_then(winlink_idx) {
        event_payload_set_int(&mut ep, "window_index", idx);
    } else if target.idx != -1 {
        event_payload_set_int(&mut ep, "window_index", target.idx);
    }
    if let Some(wp) = target.wp.filter(|&wp| !pane_ptr_any(wp).is_null()) {
        event_payload_set_pane_id(&mut ep, "pane", wp);
    }
    events_fire(&String::from_utf8_lossy(&argument), ep);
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
    let value = String::from_utf8_lossy(value).into_owned();
    let (name, type_, id, format) = match monitor_parse(&value) {
        Some((name, type_, id, format)) if !args.has(b'u') => (name, type_, id, format),
        Some((name, type_, id, _)) => (name, type_, id, String::new()),
        None if args.has(b'u') => (
            value.clone(),
            monitor_type::MONITOR_SESSION,
            -1,
            String::new(),
        ),
        None => {
            cmdq_error_id!(item, "invalid subscription: {}", value);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };

    if !name.starts_with('@') {
        cmdq_error_id!(item, "monitor hook name must start with @");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let flags = OptionsScopeFlags::from_args(args);
    let oo = match options_scope_from_name_state(&flags, false, &name, &target) {
        Ok((_, oo)) => oo,
        Err(cause) => {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let mut fs = cmd_find_state::default();
    fs.copy_from(&target);

    if args.has(b'u') {
        // SAFETY: the scope gives the global options or the options of an object of the target,
        // which is live while this command runs.
        unsafe { hooks_monitor_remove(oo, &name) };
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.count() != 0 {
        let mut command = String::from_utf8_lossy(cmd_set_option_argument(args, 0)).into_owned();
        // SAFETY: as above. The reference ends before the next server call.
        let set = unsafe { &mut *oo };
        if args.has(b'a') && set.is_set(&name) {
            command = format!("{}{command}", _b(set.string(&name)));
        }
        set.set_string(&name, false, command.as_bytes());
        // SAFETY: no reference to options is live here.
        unsafe { options_push_changes(&name) };
    }

    let s = if options_is_global(oo) {
        null_mut()
    } else {
        target.s_ptr()
    };
    let flags = if args.has(b'T') {
        MONITOR_NOTIFY_TRUE
    } else {
        0
    };
    // SAFETY: `oo` is as above, `fs` is a local state, and `s` is null or the session of the
    // target, which is live.
    unsafe { hooks_monitor_add(oo, &name, type_, id, &format, flags, &raw mut fs, s) };
    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_set_option_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let append = args.has(b'a');
    let target = cmdq_get_target_id(item);
    let hook = std::ptr::eq(self_.entry, &CMD_SET_HOOK_ENTRY);
    let window = std::ptr::eq(self_.entry, &CMD_SET_WINDOW_OPTION_ENTRY);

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
        // SAFETY: the item is the item of this command, which is in the queue.
        unsafe { hooks_run(cmdq_item_ptr(item), &String::from_utf8_lossy(&argument)) };
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // Parse option name and array key.
    let (name, array_key) = match options_match_name(&String::from_utf8_lossy(&argument)) {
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
    let (scope, oo) = match options_scope_from_name_state(&flags, window, &name, &target) {
        Ok(found) => found,
        Err(cause) => {
            if args.has(b'q') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };

    // SAFETY: the scope gives the global options or the options of an object of the target, which
    // is live while this command runs. The reference ends before `options_push_changes`.
    let set = unsafe { &mut *oo };
    let array_key = array_key.as_deref();

    // Check that array options and keys match up.
    if array_key.is_some() && (name.starts_with('@') || !set.is_array(&name)) {
        cmdq_error_bytes_id(item, &[b"not an array: ", argument.as_slice()].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // With -o, check this option is not already set.
    if !args.has(b'u') && args.has(b'o') {
        let already = match array_key {
            Some(key) => set.has_array_key(&name, key),
            None => set.is_set(&name),
        };
        if already {
            if args.has(b'q') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error_bytes_id(item, &[b"already set: ", argument.as_slice()].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    // Change the option.
    if args.has(b'U')
        && scope == OPTIONS_TABLE_WINDOW
        && let Some(w) = target.w
    {
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            let Some(po) = options_of_pane_id(wp) else {
                continue;
            };
            // SAFETY: the options of a live pane. They are not the options of `set`, which are
            // the options of a window.
            let po = unsafe { &mut *po.as_ptr() };
            if !po.is_set(&name) {
                continue;
            }
            if let Err(cause) = options_remove_or_default_name(po, &name, array_key) {
                cmdq_error_bytes_id(item, &cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }
    if args.has(b'u') || args.has(b'U') {
        if !set.is_set(&name) {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if let Err(cause) = options_remove_or_default_name(set, &name, array_key) {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if name.starts_with('@') {
        let Some(value) = &value else {
            cmdq_error_id!(item, "empty value");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        set.set_string(&name, append, value);
        if hook {
            hooks_add_event(&name);
        }
    } else if array_key.is_none() && !set.is_array(&name) {
        let oe = set.table_entry(&name);
        let oname = oe.map_or(name.as_str(), |oe| oe.name);
        if let Err(cause) = options_from_string_bytes(set, oe, oname, value.as_deref(), append) {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        let Some(value) = &value else {
            cmdq_error_id!(item, "empty value");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        // The value of an item is text: a byte that is not UTF-8 is lost here.
        let text = String::from_utf8_lossy(until_nul(value));
        if let Err(cause) = set.set_array(&name, array_key, text.as_bytes(), append) {
            cmdq_error_bytes_id(item, cause.to_bytes());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    // SAFETY: no reference to options is live here.
    unsafe { options_push_changes(&name) };
    cmd_retval::CMD_RETURN_NORMAL
}
