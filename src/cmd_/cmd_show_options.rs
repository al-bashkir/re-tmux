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

pub static CMD_SHOW_OPTIONS_ENTRY: cmd_entry = cmd_entry {
    name: "show-options",
    alias: Some("show"),

    args: args_parse::new("AgF:Hpqst:vw", 0, 1, None),
    usage: "[-AgHpqsvw] [-F format] [-t target-pane] [option]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_show_options_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SHOW_WINDOW_OPTIONS_ENTRY: cmd_entry = cmd_entry {
    name: "show-window-options",
    alias: Some("showw"),

    args: args_parse::new("F:gvt:", 0, 1, None),
    usage: "[-gv] [-F format] [-t target-window] [option]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_show_options_exec),

    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SHOW_HOOKS_ENTRY: cmd_entry = cmd_entry {
    name: "show-hooks",
    alias: None,

    args: args_parse::new("BF:gpt:w", 0, 1, None),
    usage: "[-Bgpw] [-F format] [-t target-pane] [hook]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_show_options_exec),

    source: cmd_entry_flag::zeroed(),
};

const SHOW_OPTIONS_TEMPLATE: &[u8] = b"#{?option_value_only,\
     #{option_value},\
     #{option_name}#{?option_has_array_key,\
     [#{option_array_key}],}\
     #{?option_is_parent,*,}\
     #{?option_has_value, \
     #{?option_is_string,#{q/a:option_value},#{option_value}},}}";
const SHOW_HOOKS_MONITOR_TEMPLATE: &[u8] =
    b"#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}";

/// The text of the -F flag, if the command has one.
fn cmd_show_options_template(args: &args) -> Option<&[u8]> {
    args.flag_values(b'F').last().and_then(args_value::as_bytes)
}

fn cmd_show_options_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let window = std::ptr::eq(self_.entry, &CMD_SHOW_WINDOW_OPTIONS_ENTRY);
    let hooks = std::ptr::eq(self_.entry, &CMD_SHOW_HOOKS_ENTRY);
    let flags = OptionsScopeFlags::from_args(args);

    if args.count() == 0 {
        let (scope, owner) = match options_scope_from_flags_state(&flags, window, &target) {
            Ok(found) => found,
            Err(cause) => {
                if args.has(b'q') {
                    return cmd_retval::CMD_RETURN_NORMAL;
                }
                cmdq_error_bytes_id(item, &cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };
        // The scope found the owner a moment ago, so its options are there.
        let Some(oo) = options_owner_ptr(owner) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        // SAFETY: the scope gives the global options or the options of an object of the target,
        // which is live while this command runs. Printing changes no option.
        let set = unsafe { &*oo };
        if hooks && args.has(b'B') {
            for o in set.entries() {
                if let Some(line) = cmd_show_hooks_monitor_line(o) {
                    cmd_show_hooks_print_monitor(args, item, &line);
                }
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        return cmd_show_options_all(args, item, hooks, scope, set);
    }
    let argument =
        format_single_from_target_bytes(item, args.string(0).map_or(&[][..], CStr::to_bytes));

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
    let (_, owner) = match options_scope_from_name_state(&flags, window, &name, &target) {
        Ok(found) => found,
        Err(cause) => {
            if args.has(b'q') {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let Some(oo) = options_owner_ptr(owner) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    // SAFETY: as above.
    let set = unsafe { &*oo };
    // The option of a parent is read in the walk, and printed after it.
    let output = |o: &options_entry, parent: bool| {
        if hooks && args.has(b'B') {
            ShowOutput::Monitor(cmd_show_hooks_monitor_line(o))
        } else {
            // An array with no item is not shown as inherited.
            let empty_array = array_key.is_none() && o.is_array() && o.array_keys().is_empty();
            let print_parent = parent && !empty_array;
            ShowOutput::Options(cmd_show_options_lines(
                args,
                o,
                array_key.as_deref(),
                print_parent,
            ))
        }
    };
    let output = match set.find_only(&name) {
        Some(o) => Some(output(o, false)),
        None if args.has(b'A') => set.find_with(&name, |o| output(o, true)),
        None => None,
    };
    if let Some(output) = output {
        cmd_show_options_print_output(args, item, hooks, &output);
    } else if is_user_option_name(&name) {
        if args.has(b'q') {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        cmdq_error_bytes_id(item, &[b"invalid option: ", argument.as_slice()].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// What the output of the subscription of a hook needs, as owned values: the options are not held
/// while the template expands.
struct ShowMonitorLine {
    name: Vec<u8>,
    value: Vec<u8>,
    target: String,
    format: Vec<u8>,
    fire_count: u32,
    fire_time: time_t,
}

/// What the output of one option, or of one item of an array option, needs, as owned values.
struct ShowLine {
    name: Vec<u8>,
    value: Vec<u8>,
    array_key: Option<Vec<u8>>,
    parent: bool,
    is_array: bool,
    is_string: bool,
    is_hook: u32,
    is_user: u32,
    has_value: u32,
    fire_count: u32,
    fire_time: time_t,
}

/// What a command prints for an option that it found.
enum ShowOutput {
    /// The subscription of a hook, or none if it has none.
    Monitor(Option<ShowMonitorLine>),
    /// The lines of an option.
    Options(Vec<ShowLine>),
}

/// The subscription of a hook, if it has one.
fn cmd_show_hooks_monitor_line(o: &options_entry) -> Option<ShowMonitorLine> {
    let (value, monitor, fire_count, fire_time) = (
        hooks_monitor_to_bytes(o),
        hooks_monitor_get(o),
        hooks_monitor_get_fire_count(o),
        hooks_monitor_get_fire_time(o),
    );
    let (Some(value), Some((type_, id, format))) = (value, monitor) else {
        return None;
    };

    let target = match type_ {
        monitor_type::MONITOR_SESSION => String::new(),
        monitor_type::MONITOR_PANE => format!("%{id}"),
        monitor_type::MONITOR_ALL_PANES => "%*".to_string(),
        monitor_type::MONITOR_WINDOW => format!("@{id}"),
        monitor_type::MONITOR_ALL_WINDOWS => "@*".to_string(),
    };
    Some(ShowMonitorLine {
        name: o.name().to_vec(),
        value,
        target,
        format: format.into_bytes(),
        fire_count,
        fire_time,
    })
}

/// Print the subscription of a hook.
fn cmd_show_hooks_print_monitor(args: &args, item: CmdqItemId, line: &ShowMonitorLine) {
    let template = cmd_show_options_template(args).unwrap_or(SHOW_HOOKS_MONITOR_TEMPLATE);

    let mut ft = FormatTree::from_target(item);
    ft.add_bytes("option_name", &line.name);
    ft.add_bytes("option_value", &line.value);
    ft.add("option_value_only", 0);
    ft.add("option_is_parent", 0);
    ft.add("option_is_array", 0);
    ft.add("option_is_string", 1);
    ft.add("option_is_hook", 1);
    ft.add("option_is_user", 1);
    ft.add("option_has_value", 1);
    ft.add("option_array_key", "");
    ft.add("option_has_array_key", "0");
    ft.add("hook_monitor_target", &line.target);
    ft.add_bytes("hook_monitor_format", &line.format);

    ft.add("hook_fire_count", line.fire_count);
    if line.fire_time != 0 {
        let tv = timeval {
            tv_sec: line.fire_time,
            tv_usec: 0,
        };
        ft.add_tv("hook_fire_time", &tv);
    }

    let line = ft.expand(template);
    cmdq_print_bytes_id(item, &line);
}

/// The lines for an option, or for one item of an array option, or for each item of an array
/// option.
fn cmd_show_options_lines(
    args: &args,
    o: &options_entry,
    array_key: Option<&[u8]>,
    parent: bool,
) -> Vec<ShowLine> {
    let mut has_value = 1;
    let oe = o.table();
    let template = cmd_show_options_template(args);

    let value = if array_key.is_some() {
        o.to_bytes(array_key, 0)
    } else if o.is_array() {
        let keys = o.array_keys();
        if !keys.is_empty() {
            return keys
                .into_iter()
                .flat_map(|key| cmd_show_options_lines(args, o, Some(key), parent))
                .collect();
        }
        if template.is_none() && args.has(b'v') {
            return Vec::new();
        }
        has_value = 0;
        Vec::new()
    } else {
        o.to_bytes(None, 0)
    };

    let mut is_hook = 0;
    let mut is_user = 0;
    if oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0) {
        is_hook = 1;
    } else if oe.is_none() {
        is_user = 1;
    }

    vec![ShowLine {
        name: o.name().to_vec(),
        value,
        array_key: array_key.map(<[u8]>::to_vec),
        parent,
        is_array: o.is_array(),
        is_string: o.is_string(),
        is_hook,
        is_user,
        has_value,
        fire_count: o.fire_count(),
        fire_time: o.fire_time(),
    }]
}

/// Print a line of an option.
fn cmd_show_options_print_line(args: &args, item: CmdqItemId, hooks: bool, line: &ShowLine) {
    let template = cmd_show_options_template(args).unwrap_or(SHOW_OPTIONS_TEMPLATE);

    let mut ft = FormatTree::from_target(item);
    ft.add_bytes("option_name", &line.name);
    ft.add_bytes("option_value", &line.value);
    ft.add("option_value_only", args.has_count(b'v'));
    ft.add("option_is_parent", u32::from(line.parent));
    ft.add("option_is_array", u32::from(line.is_array));
    ft.add("option_is_string", u32::from(line.is_string));
    ft.add("option_is_hook", line.is_hook);
    ft.add("option_is_user", line.is_user);
    ft.add("option_has_value", line.has_value);
    if hooks {
        ft.add("hook_fire_count", line.fire_count);

        if line.fire_time != 0 {
            let tv = timeval {
                tv_sec: line.fire_time,
                tv_usec: 0,
            };
            ft.add_tv("hook_fire_time", &tv);
        }
    }
    if let Some(key) = &line.array_key {
        ft.add_bytes("option_array_key", key);
        ft.add("option_has_array_key", "1");
    } else {
        ft.add("option_array_key", "");
        ft.add("option_has_array_key", "0");
    }
    let line = ft.expand(template);
    cmdq_print_bytes_id(item, &line);
}

/// Print what a command found for an option.
fn cmd_show_options_print_output(args: &args, item: CmdqItemId, hooks: bool, output: &ShowOutput) {
    match output {
        ShowOutput::Monitor(line) => {
            if let Some(line) = line {
                cmd_show_hooks_print_monitor(args, item, line);
            }
        }
        ShowOutput::Options(lines) => {
            for line in lines {
                cmd_show_options_print_line(args, item, hooks, line);
            }
        }
    }
}

/// Print an option, or one item of an array option, or each item of an array option.
fn cmd_show_options_print(
    args: &args,
    item: CmdqItemId,
    hooks: bool,
    o: &options_entry,
    array_key: Option<&[u8]>,
    parent: bool,
) {
    for line in cmd_show_options_lines(args, o, array_key, parent) {
        cmd_show_options_print_line(args, item, hooks, &line);
    }
}

/// Print each option of a set (the options that the set has, then the ones of the table that
/// the scope has).
fn cmd_show_options_all(
    args: &args,
    item: CmdqItemId,
    hooks: bool,
    scope: i32,
    set: &options,
) -> cmd_retval {
    for o in set.entries() {
        if o.table().is_none() {
            let name = o.name();
            let is_user_hook =
                is_user_option_name(name) && (hooks_is_event(name) || o.has_monitor());
            if !hooks {
                if !is_user_hook || args.has(b'H') {
                    cmd_show_options_print(args, item, hooks, o, None, false);
                }
            } else if is_user_hook {
                cmd_show_options_print(args, item, hooks, o, None, false);
            }
        }
    }

    for oe in &OPTIONS_TABLE {
        if !oe.scope & scope != 0 {
            continue;
        }

        if !hooks && !args.has(b'H') && (oe.flags & OPTIONS_TABLE_IS_HOOK != 0)
            || (hooks && (!oe.flags & OPTIONS_TABLE_IS_HOOK != 0))
        {
            continue;
        }

        // The option of a parent is read in the walk, and printed after it.
        let lines = match set.find_only(oe.name) {
            Some(o) => cmd_show_options_lines(args, o, None, false),
            None if args.has(b'A') => {
                match set.find_with(oe.name, |o| cmd_show_options_lines(args, o, None, true)) {
                    Some(lines) => lines,
                    None => continue,
                }
            }
            None => continue,
        };
        for line in &lines {
            cmd_show_options_print_line(args, item, hooks, line);
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}
