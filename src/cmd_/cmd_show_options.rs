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
    exec: CmdExec::Raw(cmd_show_options_exec),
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
    exec: CmdExec::Raw(cmd_show_options_exec),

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
    exec: CmdExec::Raw(cmd_show_options_exec),

    source: cmd_entry_flag::zeroed(),
};

const SHOW_OPTIONS_TEMPLATE: *const u8 = c!("#{?option_value_only,\
     #{option_value},\
     #{option_name}#{?option_has_array_key,\
     [#{option_array_key}],}\
     #{?option_is_parent,*,}\
     #{?option_has_value, \
     #{?option_is_string,#{q/a:option_value},#{option_value}},}}");
const SHOW_HOOKS_MONITOR_TEMPLATE: *const u8 =
    c!("#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}");

unsafe fn cmd_show_options_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let target = cmdq_get_target(item);
        let mut oo: *mut options = null_mut();
        let argument: *mut u8;
        let mut cause: *mut u8 = null_mut();

        let mut array_key: Option<String> = None;
        let mut ambiguous = 0;
        let parent;
        let mut o: *mut options_entry;

        let window = std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_WINDOW_OPTIONS_ENTRY) as i32;

        'fail: {
            'out: {
                if args_count(args) == 0 {
                    let scope =
                        options_scope_from_flags(args, window, target, &raw mut oo, &raw mut cause);
                    if scope == OPTIONS_TABLE_NONE {
                        if args_has(args, 'q') {
                            return cmd_retval::CMD_RETURN_NORMAL;
                        }
                        cmdq_error!(item, "{}", _s(cause));
                        free_(cause);
                        return cmd_retval::CMD_RETURN_ERROR;
                    }
                    if std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_HOOKS_ENTRY)
                        && args_has(args, 'B')
                    {
                        o = options_first(oo);
                        while !o.is_null() {
                            cmd_show_hooks_print_monitor(self_, item, o);
                            o = options_next(o);
                        }
                        return cmd_retval::CMD_RETURN_NORMAL;
                    }
                    return cmd_show_options_all(self_, item, scope, oo);
                }
                argument = format_single_from_target(item, args_string(args, 0));

                let Some(name) =
                    options_match(&cstr_to_str(argument), &mut array_key, &raw mut ambiguous)
                else {
                    if args_has(args, 'q') {
                        break 'out;
                    }
                    if ambiguous != 0 {
                        cmdq_error!(item, "ambiguous option: {}", _s(argument));
                    } else {
                        cmdq_error!(item, "invalid option: {}", _s(argument));
                    }
                    break 'fail;
                };
                let scope = options_scope_from_name(
                    args,
                    window,
                    &name,
                    target,
                    &raw mut oo,
                    &raw mut cause,
                );
                if scope == OPTIONS_TABLE_NONE {
                    if args_has(args, 'q') {
                        break 'out;
                    }
                    cmdq_error!(item, "{}", _s(cause));
                    free_(cause);
                    break 'fail;
                }
                o = options_get_only(oo, &name);
                if args_has(args, 'A') && o.is_null() {
                    o = options_get(&mut *oo, &name);
                    parent = 1;
                } else {
                    parent = 0;
                }
                if !o.is_null() {
                    if std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_HOOKS_ENTRY)
                        && args_has(args, 'B')
                    {
                        cmd_show_hooks_print_monitor(self_, item, o);
                    } else {
                        let mut print_parent = parent;
                        if array_key.is_none()
                            && options_is_array(o)
                            && options_array_first(o).is_null()
                        {
                            print_parent = 0;
                        }
                        cmd_show_options_print(self_, item, o, array_key.as_deref(), print_parent);
                    }
                } else if name.starts_with('@') {
                    if args_has(args, 'q') {
                        break 'out;
                    }
                    cmdq_error!(item, "invalid option: {}", _s(argument));
                    break 'fail;
                }
            }
            // out:
            free_(argument);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        // fail:
        free_(argument);
        cmd_retval::CMD_RETURN_ERROR
    }
}

/// Print the subscription of a hook, if it has one.
unsafe fn cmd_show_hooks_print_monitor(
    self_: *mut cmd,
    item: *mut cmdq_item,
    o: *mut options_entry,
) {
    unsafe {
        let args = cmd_get_args(self_);
        let mut template = args_get(args, b'F');

        let Some(value) = hooks_monitor_to_string(o) else {
            return;
        };
        let Some((type_, id, format)) = hooks_monitor_get(o) else {
            return;
        };
        if template.is_null() {
            template = SHOW_HOOKS_MONITOR_TEMPLATE;
        }

        let target = match type_ {
            monitor_type::MONITOR_SESSION => String::new(),
            monitor_type::MONITOR_PANE => format!("%{id}"),
            monitor_type::MONITOR_ALL_PANES => "%*".to_string(),
            monitor_type::MONITOR_WINDOW => format!("@{id}"),
            monitor_type::MONITOR_ALL_WINDOWS => "@*".to_string(),
        };

        let ft = format_create_from_target(item);
        format_add!(ft, "option_name", "{}", options_name(o));
        format_add!(ft, "option_value", "{}", value);
        format_add!(ft, "option_value_only", "{}", 0);
        format_add!(ft, "option_is_parent", "{}", 0);
        format_add!(ft, "option_is_array", "{}", 0);
        format_add!(ft, "option_is_string", "{}", 1);
        format_add!(ft, "option_is_hook", "{}", 1);
        format_add!(ft, "option_is_user", "{}", 1);
        format_add!(ft, "option_has_value", "{}", 1);
        format_add!(ft, "option_array_key", "{}", "");
        format_add!(ft, "option_has_array_key", "0");
        format_add!(ft, "hook_monitor_target", "{}", target);
        format_add_cstr(ft, "hook_monitor_format", format.as_ptr().cast());

        let fire_count = hooks_monitor_get_fire_count(o);
        format_add!(ft, "hook_fire_count", "{}", fire_count);

        let fire_time = hooks_monitor_get_fire_time(o);
        if fire_time != 0 {
            let tv = timeval {
                tv_sec: fire_time,
                tv_usec: 0,
            };
            format_add_tv(ft, c!("hook_fire_time"), &tv);
        }

        let line = format_expand(ft, template);
        format_free(ft);

        cmdq_print_bytes(item, CStr::from_ptr(line.cast()).to_bytes());
        free_(line);
    }
}

pub unsafe fn cmd_show_options_print(
    self_: *mut cmd,
    item: *mut cmdq_item,
    o: *mut options_entry,
    array_key: Option<&str>,
    parent: i32,
) {
    unsafe {
        let args = cmd_get_args(self_);
        let name = options_name(o);
        let mut template = args_get(args, b'F');
        let value: *mut u8;
        let mut has_value = 1;
        let oe = options_table_entry(o);

        if array_key.is_some() {
            value = options_to_string(o, array_key, 0);
        } else if options_is_array(o) {
            let mut a = options_array_first(o);
            if !a.is_null() {
                while !a.is_null() {
                    cmd_show_options_print(self_, item, o, Some(options_array_item_key(a)), parent);
                    a = options_array_next(a);
                }
                return;
            }
            if template.is_null() && args_has(args, 'v') {
                return;
            }
            value = xstrdup(c!("")).as_ptr();
            has_value = 0;
        } else {
            value = options_to_string(o, None, 0);
        }

        if template.is_null() {
            template = SHOW_OPTIONS_TEMPLATE;
        }

        let mut is_hook = 0;
        let mut is_user = 0;
        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0 {
            is_hook = 1;
        } else if oe.is_null() {
            is_user = 1;
        }

        let ft = format_create_from_target(item);
        format_add!(ft, "option_name", "{}", name);
        format_add_cstr(ft, "option_value", value);
        format_add!(ft, "option_value_only", "{}", args_has_count(args, b'v'));
        format_add!(ft, "option_is_parent", "{}", parent);
        format_add!(ft, "option_is_array", "{}", options_is_array(o) as i32);
        format_add!(ft, "option_is_string", "{}", options_is_string(o) as i32);
        format_add!(ft, "option_is_hook", "{}", is_hook);
        format_add!(ft, "option_is_user", "{}", is_user);
        format_add!(ft, "option_has_value", "{}", has_value);
        if std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_HOOKS_ENTRY) {
            let fire_count = options_get_fire_count(o);
            format_add!(ft, "hook_fire_count", "{}", fire_count);

            let fire_time = options_get_fire_time(o);
            if fire_time != 0 {
                let tv = timeval {
                    tv_sec: fire_time,
                    tv_usec: 0,
                };
                format_add_tv(ft, c!("hook_fire_time"), &tv);
            }
        }
        if let Some(key) = array_key {
            format_add!(ft, "option_array_key", "{}", key);
            format_add!(ft, "option_has_array_key", "1");
        } else {
            format_add!(ft, "option_array_key", "{}", "");
            format_add!(ft, "option_has_array_key", "0");
        }
        let line = format_expand(ft, template);
        format_free(ft);

        cmdq_print_bytes(item, CStr::from_ptr(line.cast()).to_bytes());
        free_(line);
        free_(value);
    }
}

pub unsafe fn cmd_show_options_all(
    self_: *mut cmd,
    item: *mut cmdq_item,
    scope: i32,
    oo: *mut options,
) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let mut o: *mut options_entry;
        let mut parent;

        o = options_first(oo);
        while !o.is_null() {
            if options_table_entry(o).is_null() {
                let name = options_name(o);
                let is_user_hook = name.starts_with('@')
                    && (hooks_is_event(name) || !options_get_monitor_data(o).is_null());
                if !std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_HOOKS_ENTRY) {
                    if !is_user_hook || args_has(args, 'H') {
                        cmd_show_options_print(self_, item, o, None, 0);
                    }
                } else if is_user_hook {
                    cmd_show_options_print(self_, item, o, None, 0);
                }
            }
            o = options_next(o);
        }

        for oe in &OPTIONS_TABLE {
            if !oe.scope & scope != 0 {
                continue;
            }

            if !std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_HOOKS_ENTRY)
                && !args_has(args, 'H')
                && (oe.flags & OPTIONS_TABLE_IS_HOOK != 0)
                || (std::ptr::eq(cmd_get_entry(self_), &CMD_SHOW_HOOKS_ENTRY)
                    && (!oe.flags & OPTIONS_TABLE_IS_HOOK != 0))
            {
                continue;
            }

            o = options_get_only(oo, oe.name);
            if o.is_null() {
                if !args_has(args, 'A') {
                    continue;
                }
                o = options_get(&mut *oo, oe.name);
                if o.is_null() {
                    continue;
                }
                parent = 1;
            } else {
                parent = 0;
            }

            cmd_show_options_print(self_, item, o, None, parent);
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}
