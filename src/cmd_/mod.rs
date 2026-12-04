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
use crate::compat::{
    queue::{
        tailq_concat, tailq_first, tailq_foreach, tailq_init_, tailq_insert_tail, tailq_next,
        tailq_remove,
    },
    strlcat, strlcpy,
};
use crate::libc::{strchr, strlen, strncmp};
use crate::options_::*;
use crate::xmalloc::{xrealloc_, xreallocarray_};
use crate::*;

pub mod cmd_attach_session;
pub mod cmd_bind_key;
pub mod cmd_break_pane;
pub mod cmd_capture_pane;
pub mod cmd_choose_tree;
pub mod cmd_command_prompt;
pub mod cmd_confirm_before;
pub mod cmd_copy_mode;
pub mod cmd_detach_client;
pub mod cmd_display_menu;
pub mod cmd_display_message;
pub mod cmd_find;
pub mod cmd_find_window;
pub mod cmd_if_shell;
pub mod cmd_join_pane;
pub mod cmd_kill_pane;
pub mod cmd_kill_server;
pub mod cmd_kill_session;
pub mod cmd_kill_window;
pub mod cmd_list_buffers;
pub mod cmd_list_clients;
pub mod cmd_list_commands;
pub mod cmd_list_keys;
pub mod cmd_list_panes;
pub mod cmd_list_sessions;
pub mod cmd_list_windows;
pub mod cmd_load_buffer;
pub mod cmd_lock_server;
pub mod cmd_move_window;
pub mod cmd_new_session;
pub mod cmd_new_window;
pub mod cmd_next_agent;
pub mod cmd_paste_buffer;
pub mod cmd_pipe_pane;
pub mod cmd_queue;
pub mod cmd_refresh_client;
pub mod cmd_rename_session;
pub mod cmd_rename_window;
pub mod cmd_resize_pane;
pub mod cmd_resize_window;
pub mod cmd_respawn_pane;
pub mod cmd_respawn_window;
pub mod cmd_rotate_window;
pub mod cmd_run_shell;
pub mod cmd_save_buffer;
pub mod cmd_select_layout;
pub mod cmd_select_pane;
pub mod cmd_select_window;
pub mod cmd_send_keys;
pub mod cmd_server_access;
pub mod cmd_set_agent_state;
pub mod cmd_set_buffer;
pub mod cmd_set_environment;
pub mod cmd_set_option;
pub mod cmd_show_environment;
pub mod cmd_show_messages;
pub mod cmd_show_options;
pub mod cmd_show_prompt_history;
pub mod cmd_source_file;
pub mod cmd_split_window;
pub mod cmd_swap_pane;
pub mod cmd_swap_window;
pub mod cmd_switch_client;
pub mod cmd_toggle_agents;
pub mod cmd_unbind_key;
pub mod cmd_wait_for;

use cmd_attach_session::CMD_ATTACH_SESSION_ENTRY;
use cmd_bind_key::CMD_BIND_KEY_ENTRY;
use cmd_break_pane::CMD_BREAK_PANE_ENTRY;
use cmd_capture_pane::{CMD_CAPTURE_PANE_ENTRY, CMD_CLEAR_HISTORY_ENTRY};
use cmd_choose_tree::{
    CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CHOOSE_TREE_ENTRY,
    CMD_CUSTOMIZE_MODE_ENTRY, CMD_DISPLAY_PANES_ENTRY, CMD_SWITCH_MODE_ENTRY,
};
use cmd_command_prompt::CMD_COMMAND_PROMPT_ENTRY;
use cmd_confirm_before::CMD_CONFIRM_BEFORE_ENTRY;
use cmd_copy_mode::{CMD_CLOCK_MODE_ENTRY, CMD_COPY_MODE_ENTRY};
use cmd_detach_client::CMD_DETACH_CLIENT_ENTRY;
use cmd_detach_client::CMD_SUSPEND_CLIENT_ENTRY;
use cmd_display_menu::{CMD_DISPLAY_MENU_ENTRY, CMD_DISPLAY_POPUP_ENTRY};
use cmd_display_message::CMD_DISPLAY_MESSAGE_ENTRY;
use cmd_find_window::CMD_FIND_WINDOW_ENTRY;
use cmd_if_shell::CMD_IF_SHELL_ENTRY;
use cmd_join_pane::{CMD_JOIN_PANE_ENTRY, CMD_MOVE_PANE_ENTRY};
use cmd_kill_pane::CMD_KILL_PANE_ENTRY;
use cmd_kill_server::CMD_KILL_SERVER_ENTRY;
use cmd_kill_server::CMD_START_SERVER_ENTRY;
use cmd_kill_session::CMD_KILL_SESSION_ENTRY;
use cmd_kill_window::CMD_KILL_WINDOW_ENTRY;
use cmd_kill_window::CMD_UNLINK_WINDOW_ENTRY;
use cmd_list_buffers::CMD_LIST_BUFFERS_ENTRY;
use cmd_list_clients::CMD_LIST_CLIENTS_ENTRY;
use cmd_list_commands::CMD_LIST_COMMANDS_ENTRY;
use cmd_list_keys::CMD_LIST_KEYS_ENTRY;
use cmd_list_panes::CMD_LIST_PANES_ENTRY;
use cmd_list_sessions::CMD_LIST_SESSIONS_ENTRY;
use cmd_list_windows::CMD_LIST_WINDOWS_ENTRY;
use cmd_load_buffer::CMD_LOAD_BUFFER_ENTRY;
use cmd_lock_server::{CMD_LOCK_CLIENT_ENTRY, CMD_LOCK_SERVER_ENTRY, CMD_LOCK_SESSION_ENTRY};
use cmd_move_window::CMD_LINK_WINDOW_ENTRY;
use cmd_move_window::CMD_MOVE_WINDOW_ENTRY;
use cmd_new_session::CMD_HAS_SESSION_ENTRY;
use cmd_new_session::CMD_NEW_SESSION_ENTRY;
use cmd_new_window::CMD_NEW_WINDOW_ENTRY;
use cmd_next_agent::CMD_NEXT_AGENT_ENTRY;
use cmd_next_agent::CMD_PREVIOUS_AGENT_ENTRY;
use cmd_paste_buffer::CMD_PASTE_BUFFER_ENTRY;
use cmd_pipe_pane::CMD_PIPE_PANE_ENTRY;
use cmd_refresh_client::CMD_REFRESH_CLIENT_ENTRY;
use cmd_rename_session::CMD_RENAME_SESSION_ENTRY;
use cmd_rename_window::CMD_RENAME_WINDOW_ENTRY;
use cmd_resize_pane::CMD_RESIZE_PANE_ENTRY;
use cmd_resize_window::CMD_RESIZE_WINDOW_ENTRY;
use cmd_respawn_pane::CMD_RESPAWN_PANE_ENTRY;
use cmd_respawn_window::CMD_RESPAWN_WINDOW_ENTRY;
use cmd_rotate_window::CMD_ROTATE_WINDOW_ENTRY;
use cmd_run_shell::CMD_RUN_SHELL_ENTRY;
use cmd_save_buffer::CMD_SAVE_BUFFER_ENTRY;
use cmd_save_buffer::CMD_SHOW_BUFFER_ENTRY;
use cmd_select_layout::CMD_NEXT_LAYOUT_ENTRY;
use cmd_select_layout::CMD_PREVIOUS_LAYOUT_ENTRY;
use cmd_select_layout::CMD_SELECT_LAYOUT_ENTRY;
use cmd_select_pane::CMD_LAST_PANE_ENTRY;
use cmd_select_pane::CMD_SELECT_PANE_ENTRY;
use cmd_select_window::CMD_LAST_WINDOW_ENTRY;
use cmd_select_window::CMD_NEXT_WINDOW_ENTRY;
use cmd_select_window::CMD_PREVIOUS_WINDOW_ENTRY;
use cmd_select_window::CMD_SELECT_WINDOW_ENTRY;
use cmd_send_keys::CMD_SEND_KEYS_ENTRY;
use cmd_send_keys::CMD_SEND_PREFIX_ENTRY;
use cmd_server_access::CMD_SERVER_ACCESS_ENTRY;
use cmd_set_agent_state::CMD_SET_AGENT_STATE_ENTRY;
use cmd_set_buffer::CMD_DELETE_BUFFER_ENTRY;
use cmd_set_buffer::CMD_SET_BUFFER_ENTRY;
use cmd_set_environment::CMD_SET_ENVIRONMENT_ENTRY;
use cmd_set_option::CMD_SET_HOOK_ENTRY;
use cmd_set_option::CMD_SET_OPTION_ENTRY;
use cmd_set_option::CMD_SET_WINDOW_OPTION_ENTRY;
use cmd_show_environment::CMD_SHOW_ENVIRONMENT_ENTRY;
use cmd_show_messages::CMD_SHOW_MESSAGES_ENTRY;
use cmd_show_options::CMD_SHOW_HOOKS_ENTRY;
use cmd_show_options::CMD_SHOW_OPTIONS_ENTRY;
use cmd_show_options::CMD_SHOW_WINDOW_OPTIONS_ENTRY;
use cmd_show_prompt_history::{CMD_CLEAR_PROMPT_HISTORY_ENTRY, CMD_SHOW_PROMPT_HISTORY_ENTRY};
use cmd_source_file::CMD_SOURCE_FILE_ENTRY;
use cmd_split_window::{CMD_NEW_PANE_ENTRY, CMD_SPLIT_WINDOW_ENTRY};
use cmd_swap_pane::CMD_SWAP_PANE_ENTRY;
use cmd_swap_window::CMD_SWAP_WINDOW_ENTRY;
use cmd_switch_client::CMD_SWITCH_CLIENT_ENTRY;
use cmd_toggle_agents::CMD_TOGGLE_AGENTS_ENTRY;
use cmd_unbind_key::CMD_UNBIND_KEY_ENTRY;
use cmd_wait_for::CMD_WAIT_FOR_ENTRY;

pub static CMD_TABLE: [&cmd_entry; 96] = [
    &CMD_ATTACH_SESSION_ENTRY,
    &CMD_BIND_KEY_ENTRY,
    &CMD_BREAK_PANE_ENTRY,
    &CMD_CAPTURE_PANE_ENTRY,
    &CMD_CHOOSE_BUFFER_ENTRY,
    &CMD_CHOOSE_CLIENT_ENTRY,
    &CMD_CHOOSE_TREE_ENTRY,
    &CMD_CLEAR_HISTORY_ENTRY,
    &CMD_CLEAR_PROMPT_HISTORY_ENTRY,
    &CMD_CLOCK_MODE_ENTRY,
    &CMD_COMMAND_PROMPT_ENTRY,
    &CMD_CONFIRM_BEFORE_ENTRY,
    &CMD_COPY_MODE_ENTRY,
    &CMD_CUSTOMIZE_MODE_ENTRY,
    &CMD_DELETE_BUFFER_ENTRY,
    &CMD_DETACH_CLIENT_ENTRY,
    &CMD_DISPLAY_MENU_ENTRY,
    &CMD_DISPLAY_MESSAGE_ENTRY,
    &CMD_DISPLAY_POPUP_ENTRY,
    &CMD_DISPLAY_PANES_ENTRY,
    &CMD_FIND_WINDOW_ENTRY,
    &CMD_HAS_SESSION_ENTRY,
    &CMD_IF_SHELL_ENTRY,
    &CMD_JOIN_PANE_ENTRY,
    &CMD_KILL_PANE_ENTRY,
    &CMD_KILL_SERVER_ENTRY,
    &CMD_KILL_SESSION_ENTRY,
    &CMD_KILL_WINDOW_ENTRY,
    &CMD_LAST_PANE_ENTRY,
    &CMD_LAST_WINDOW_ENTRY,
    &CMD_LINK_WINDOW_ENTRY,
    &CMD_LIST_BUFFERS_ENTRY,
    &CMD_LIST_CLIENTS_ENTRY,
    &CMD_LIST_COMMANDS_ENTRY,
    &CMD_LIST_KEYS_ENTRY,
    &CMD_LIST_PANES_ENTRY,
    &CMD_LIST_SESSIONS_ENTRY,
    &CMD_LIST_WINDOWS_ENTRY,
    &CMD_LOAD_BUFFER_ENTRY,
    &CMD_LOCK_CLIENT_ENTRY,
    &CMD_LOCK_SERVER_ENTRY,
    &CMD_LOCK_SESSION_ENTRY,
    &CMD_MOVE_PANE_ENTRY,
    &CMD_MOVE_WINDOW_ENTRY,
    &CMD_NEW_PANE_ENTRY,
    &CMD_NEW_SESSION_ENTRY,
    &CMD_NEW_WINDOW_ENTRY,
    &CMD_NEXT_AGENT_ENTRY,
    &CMD_NEXT_LAYOUT_ENTRY,
    &CMD_NEXT_WINDOW_ENTRY,
    &CMD_PASTE_BUFFER_ENTRY,
    &CMD_PIPE_PANE_ENTRY,
    &CMD_PREVIOUS_AGENT_ENTRY,
    &CMD_PREVIOUS_LAYOUT_ENTRY,
    &CMD_PREVIOUS_WINDOW_ENTRY,
    &CMD_REFRESH_CLIENT_ENTRY,
    &CMD_RENAME_SESSION_ENTRY,
    &CMD_RENAME_WINDOW_ENTRY,
    &CMD_RESIZE_PANE_ENTRY,
    &CMD_RESIZE_WINDOW_ENTRY,
    &CMD_RESPAWN_PANE_ENTRY,
    &CMD_RESPAWN_WINDOW_ENTRY,
    &CMD_ROTATE_WINDOW_ENTRY,
    &CMD_RUN_SHELL_ENTRY,
    &CMD_SAVE_BUFFER_ENTRY,
    &CMD_SELECT_LAYOUT_ENTRY,
    &CMD_SELECT_PANE_ENTRY,
    &CMD_SELECT_WINDOW_ENTRY,
    &CMD_SEND_KEYS_ENTRY,
    &CMD_SEND_PREFIX_ENTRY,
    &CMD_SERVER_ACCESS_ENTRY,
    &CMD_SET_AGENT_STATE_ENTRY,
    &CMD_SET_BUFFER_ENTRY,
    &CMD_SET_ENVIRONMENT_ENTRY,
    &CMD_SET_HOOK_ENTRY,
    &CMD_SET_OPTION_ENTRY,
    &CMD_SET_WINDOW_OPTION_ENTRY,
    &CMD_SHOW_BUFFER_ENTRY,
    &CMD_SHOW_ENVIRONMENT_ENTRY,
    &CMD_SHOW_HOOKS_ENTRY,
    &CMD_SHOW_MESSAGES_ENTRY,
    &CMD_SHOW_OPTIONS_ENTRY,
    &CMD_SHOW_PROMPT_HISTORY_ENTRY,
    &CMD_SHOW_WINDOW_OPTIONS_ENTRY,
    &CMD_SOURCE_FILE_ENTRY,
    &CMD_SPLIT_WINDOW_ENTRY,
    &CMD_START_SERVER_ENTRY,
    &CMD_SUSPEND_CLIENT_ENTRY,
    &CMD_SWAP_PANE_ENTRY,
    &CMD_SWAP_WINDOW_ENTRY,
    &CMD_SWITCH_CLIENT_ENTRY,
    &CMD_SWITCH_MODE_ENTRY,
    &CMD_TOGGLE_AGENTS_ENTRY,
    &CMD_UNBIND_KEY_ENTRY,
    &CMD_UNLINK_WINDOW_ENTRY,
    &CMD_WAIT_FOR_ENTRY,
];

// Instance of a command.
#[repr(C)]
pub struct cmd {
    pub entry: &'static cmd_entry,
    pub args: *mut args,
    pub group: u32,
    pub file: *mut u8,
    pub line: u32,
    pub parse_flags: cmd_parse_input_flags,

    pub qentry: tailq_entry<cmd>,
}
pub type cmds = tailq_head<cmd>;

pub struct qentry;
impl Entry<cmd, qentry> for cmd {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<cmd> {
        unsafe { &raw mut (*this).qentry }
    }
}

/// Next group number for new command list.
static CMD_LIST_NEXT_GROUP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

macro_rules! cmd_log_argv {
   ($argc:expr, $argv:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_log_argv_($argc, $argv, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmd_log_argv;

// Log an argument vector.
pub unsafe fn cmd_log_argv_(argc: i32, argv: *mut *mut u8, args: std::fmt::Arguments) {
    unsafe {
        let prefix = args.to_string();
        for i in 0..argc {
            log_debug!("{}: argv[{}]{}", prefix, i, _s(*argv.add(i as usize)));
        }
    }
}

pub unsafe fn cmd_append_argv(argc: *mut c_int, argv: *mut *mut *mut u8, arg: *const u8) {
    unsafe {
        *argv = xreallocarray_::<*mut u8>(*argv, (*argc) as usize + 1).as_ptr();
        *(*argv).add((*argc) as usize) = xstrdup(arg).as_ptr();
        *argc += 1;
    }
}

pub unsafe fn cmd_pack_argv(
    argc: c_int,
    argv: *mut *mut u8,
    mut buf: *mut u8,
    mut len: usize,
) -> c_int {
    unsafe {
        //
        if argc == 0 {
            return 0;
        }
        cmd_log_argv!(argc, argv, "cmd_pack_argv");

        *buf = b'\0';
        for i in 0..argc {
            if strlcpy(buf, *argv.add(i as usize), len) >= len {
                return -1;
            }
            let arglen = strlen(*argv.add(i as usize)) + 1;
            buf = buf.add(arglen);
            len -= arglen;
        }

        0
    }
}

pub unsafe fn cmd_unpack_argv(
    mut buf: *mut u8,
    mut len: usize,
    argc: c_int,
    argv: *mut *mut *mut u8,
) -> c_int {
    unsafe {
        if argc == 0 {
            return 0;
        }
        if !(0..=1000).contains(&argc) {
            return -1;
        }
        // There must be a byte to terminate the last string with.
        if len == 0 {
            return -1;
        }
        *argv = xcalloc_::<*mut u8>(argc as usize).as_ptr();

        *buf.add(len - 1) = b'\0';
        for i in 0..argc {
            if len == 0 {
                cmd_free_argv(argc, *argv);
                return -1;
            }

            let arglen = strlen(buf) + 1;
            *(*argv).add(i as usize) = xstrdup(buf).as_ptr();

            buf = buf.add(arglen);
            len -= arglen;
        }
        cmd_log_argv!(argc, *argv, "cmd_unpack_argv");

        0
    }
}

pub unsafe fn cmd_copy_argv(argc: c_int, argv: *const *mut u8) -> *mut *mut u8 {
    unsafe {
        if argc == 0 {
            return null_mut();
        }
        let new_argv: *mut *mut u8 = xcalloc(argc as usize + 1, size_of::<*mut u8>())
            .cast()
            .as_ptr();
        for i in 0..argc {
            if !(*argv.add(i as usize)).is_null() {
                *new_argv.add(i as usize) = xstrdup(*argv.add(i as usize)).as_ptr();
            }
        }
        new_argv
    }
}

pub unsafe fn cmd_free_argv(argc: c_int, argv: *mut *mut u8) {
    unsafe {
        if argc == 0 {
            return;
        }
        for i in 0..argc {
            free(*argv.add(i as usize) as _);
        }
        free(argv as _);
    }
}

pub unsafe fn cmd_stringify_argv(argc: c_int, argv: *mut *mut u8) -> String {
    unsafe {
        if argc == 0 {
            return String::new();
        }

        let mut buf = String::new();
        for i in 0..argc {
            let s = args_escape(*argv.add(i as usize));
            log_debug!(
                "{}: {} {} = {}",
                "cmd_stringify_argv",
                i,
                _s(*argv.add(i as usize)),
                _s(s)
            );

            if i != 0 {
                buf.push(' ');
            }
            buf.push_str(&cstr_to_str(s));

            free(s as _);
        }
        buf
    }
}

pub unsafe fn cmd_get_entry(cmd: *const cmd) -> &'static cmd_entry {
    unsafe { (*cmd).entry }
}

pub unsafe fn cmd_get_args(cmd: *mut cmd) -> *mut args {
    unsafe { (*cmd).args }
}

pub unsafe fn cmd_get_group(cmd: *const cmd) -> c_uint {
    unsafe { (*cmd).group }
}

pub unsafe fn cmd_get_source(cmd: *mut cmd, file: *mut *const u8, line: &AtomicU32) {
    unsafe {
        if !file.is_null() {
            *file = (*cmd).file;
        }
        line.store((*cmd).line, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Get parse flags for command.
pub unsafe fn cmd_get_parse_flags(cmd: *mut cmd) -> cmd_parse_input_flags {
    unsafe { (*cmd).parse_flags }
}

pub unsafe fn cmd_get_alias(name: *const u8) -> *mut u8 {
    unsafe {
        let o = options_get_only(GLOBAL_OPTIONS, "command-alias");
        if o.is_null() {
            return null_mut();
        }
        let wanted = strlen(name);

        let mut a = options_array_first(o);
        while !a.is_null() {
            let ov = options_array_item_value(a);

            let equals = strchr((*ov).string, b'=' as i32);
            if !equals.is_null() {
                let n = equals.addr() - (*ov).string.addr();
                if n == wanted && strncmp(name, (*ov).string, n) == 0 {
                    return xstrdup(equals.add(1)).as_ptr();
                }
            }

            a = options_array_next(a);
        }
        null_mut()
    }
}

pub fn cmd_find(name: &str) -> Result<&'static cmd_entry, String> {
    let mut found = None;
    let mut ambiguous: bool = false;

    for entry in CMD_TABLE {
        if entry.alias.is_some_and(|alias| alias == name) {
            ambiguous = false;
            found = Some(entry);
            break;
        }

        if entry.name.starts_with(name) {
            if found.is_some() {
                ambiguous = true;
            }
            found = Some(entry);

            if entry.name == name {
                break;
            }
        }
    }

    if !ambiguous {
        match found {
            Some(value) => {
                log_debug!("cmd_find: {name} found");
                Ok(value)
            }
            None => Err(format!("unknown command: {name}")),
        }
    } else {
        let mut msg = format!("ambiguous command: {name}, could be: ");

        // TODO, once https://github.com/rust-lang/rust/issues/79524 is stabilized rewrite
        for entry in CMD_TABLE {
            if entry.name.starts_with(name) {
                msg.push_str(entry.name);
                msg.push_str(", ");
            }
        }

        // remove last ", "
        msg.truncate(msg.len() - 2);

        Err(msg)
    }
}

pub unsafe fn cmd_parse(
    values: *mut args_value,
    count: c_uint,
    file: Option<&str>,
    line: c_uint,
    parse_flags: cmd_parse_input_flags,
) -> Result<*mut cmd, String> {
    unsafe {
        let mut error: *mut u8 = null_mut();

        if count == 0 || (*values).type_ != args_type::ARGS_STRING {
            return Err("no command".to_string());
        }
        let entry = cmd_find(&cstr_to_str((*values).union_.string))?;

        let args = args_parse(&entry.args, values, count, &raw mut error);
        if args.is_null() && error.is_null() {
            return Err(format!("usage: {} {}", entry.name, entry.usage));
        }
        if args.is_null() {
            let cause = format!("command {}: {}", entry.name, _s(error));
            free(error as _);
            return Err(cause);
        }

        let cmd: *mut cmd = Box::leak(Box::new(cmd {
            entry,
            args,
            group: 0,
            file: null_mut(),
            line: 0,
            parse_flags,
            qentry: tailq_entry {
                tqe_next: null_mut(),
                tqe_prev: null_mut(),
            },
        }));

        if let Some(file) = file {
            let mut file = file.to_string();
            file.push('\0');
            (*cmd).file = file.leak().as_mut_ptr().cast();
        }
        (*cmd).line = line;

        Ok(cmd)
    }
}

pub unsafe fn cmd_free(cmd: *mut cmd) {
    unsafe {
        free((*cmd).file as _);

        args_free((*cmd).args);
        free(cmd as _);
    }
}

pub unsafe fn cmd_copy(cmd: *mut cmd, argc: c_int, argv: *mut *mut u8) -> *mut cmd {
    unsafe {
        let new_cmd: *mut cmd = Box::leak(Box::new(cmd {
            entry: (*cmd).entry,
            args: args_copy((*cmd).args, argc, argv),
            group: 0,
            file: null_mut(),
            line: 0,
            parse_flags: cmd_parse_input_flags::empty(),
            qentry: tailq_entry {
                tqe_next: null_mut(),
                tqe_prev: null_mut(),
            },
        }));

        if !(*cmd).file.is_null() {
            (*new_cmd).file = xstrdup((*cmd).file).as_ptr();
        }
        (*new_cmd).line = (*cmd).line;

        new_cmd
    }
}

pub unsafe fn cmd_print(cmd: *mut cmd) -> *mut u8 {
    unsafe {
        let s = args_print((*cmd).args);
        let out = if *s != b'\0' {
            format_nul!("{} {}", (*cmd).entry.name, _s(s))
        } else {
            xstrdup__((*cmd).entry.name)
        };
        free(s as _);

        out
    }
}

pub fn cmd_list_new<'a>() -> &'a mut cmd_list {
    let group = CMD_LIST_NEXT_GROUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

    let list = Box::leak(Box::new(tailq_head {
        tqh_first: null_mut(),
        tqh_last: null_mut(),
    }));
    tailq_init_(list);

    Box::leak(Box::new(cmd_list {
        references: 1,
        group,
        list: list as _,
    }))
}

pub unsafe fn cmd_list_append(cmdlist: *mut cmd_list, cmd: *mut cmd) {
    unsafe {
        (*cmd).group = (*cmdlist).group;
        tailq_insert_tail::<_, qentry>((*cmdlist).list, cmd);
    }
}

pub unsafe fn cmd_list_append_all(cmdlist: *mut cmd_list, from: *mut cmd_list) {
    unsafe {
        for cmd in tailq_foreach::<_, qentry>((*from).list).map(NonNull::as_ptr) {
            (*cmd).group = (*cmdlist).group;
        }
        tailq_concat::<_, qentry>((*cmdlist).list, (*from).list);
    }
}

pub unsafe fn cmd_list_move(cmdlist: *mut cmd_list, from: *mut cmd_list) {
    unsafe {
        tailq_concat::<_, qentry>((*cmdlist).list, (*from).list);
        (*cmdlist).group = CMD_LIST_NEXT_GROUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub unsafe fn cmd_list_free(cmdlist: *mut cmd_list) {
    unsafe {
        (*cmdlist).references -= 1;
        if (*cmdlist).references != 0 {
            return;
        }

        for cmd in tailq_foreach::<_, qentry>((*cmdlist).list).map(NonNull::as_ptr) {
            tailq_remove::<_, qentry>((*cmdlist).list, cmd);
            cmd_free(cmd);
        }
        free_((*cmdlist).list);
        free_(cmdlist);
    }
}

pub unsafe fn cmd_list_copy(cmdlist: &cmd_list, argc: c_int, argv: *mut *mut u8) -> *mut cmd_list {
    unsafe {
        let mut group: u32 = cmdlist.group;
        let s = cmd_list_print(cmdlist, 0);
        log_debug!("{}: {}", "cmd_list_copy", _s(s));
        free(s as _);

        let new_cmdlist = cmd_list_new();
        for cmd in tailq_foreach_const(cmdlist.list).map(NonNull::as_ptr) {
            if (*cmd).group != group {
                new_cmdlist.group =
                    CMD_LIST_NEXT_GROUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                group = (*cmd).group;
            }
            let new_cmd = cmd_copy(cmd, argc, argv);
            cmd_list_append(new_cmdlist, new_cmd);
        }

        let s = cmd_list_print(new_cmdlist, 0);
        log_debug!("{}: {}", "cmd_list_copy", _s(s));
        free(s as _);

        new_cmdlist
    }
}

pub const CMD_LIST_PRINT_ESCAPED: c_int = 0x1;
pub const CMD_LIST_PRINT_NO_GROUPS: c_int = 0x2;

pub fn cmd_list_print(cmdlist: &cmd_list, flags: c_int) -> *mut u8 {
    unsafe {
        let mut len = 1;
        let mut buf: *mut u8 = xcalloc(1, len).cast().as_ptr();
        let escaped = flags & CMD_LIST_PRINT_ESCAPED;
        let no_groups = flags & CMD_LIST_PRINT_NO_GROUPS;

        let single_separator = if escaped != 0 { c!(" \\; ") } else { c!(" ; ") };
        let double_separator = if escaped != 0 {
            c!(" \\;\\; ")
        } else {
            c!(" ;; ")
        };

        for cmd in tailq_foreach_const::<_, qentry>(cmdlist.list).map(NonNull::as_ptr) {
            let this = cmd_print(cmd);

            len += strlen(this) + 6;
            buf = xrealloc_(buf, len).as_ptr();

            strlcat(buf, this, len);

            let next = tailq_next::<_, _, qentry>(cmd);
            if !next.is_null() {
                let separator = if no_groups == 0 && (*cmd).group != (*next).group {
                    double_separator
                } else {
                    single_separator
                };
                strlcat(buf, separator, len);
            }

            free_(this);
        }

        buf
    }
}

pub unsafe fn cmd_list_first(cmdlist: *mut cmd_list) -> *mut cmd {
    unsafe { tailq_first((*cmdlist).list) }
}

pub unsafe fn cmd_list_next(cmd: *mut cmd) -> *mut cmd {
    unsafe { tailq_next::<_, _, qentry>(cmd) }
}

pub unsafe fn cmd_list_all_have(cmdlist: *mut cmd_list, flag: cmd_flag) -> bool {
    unsafe {
        tailq_foreach((*cmdlist).list).all(|cmd| (*cmd.as_ptr()).entry.flags.intersects(flag))
    }
}

pub unsafe fn cmd_list_any_have(cmdlist: *mut cmd_list, flag: cmd_flag) -> bool {
    unsafe {
        tailq_foreach((*cmdlist).list).any(|cmd| (*cmd.as_ptr()).entry.flags.intersects(flag))
    }
}

/// The cell of the pane that the mouse event points at (x, y), or None when the pointer is outside
/// the pane. With `last` the previous position of the pointer counts.
pub fn mouse_at(wp: &window_pane, m: &mouse_event, last: bool) -> Option<(u32, u32)> {
    let x: u32;
    let mut y: u32;

    // The window area starts after the sidebar; a drag that goes into it stays at the left edge.
    if last {
        x = m.lx.saturating_sub(m.sidebar) + m.ox;
        y = m.ly + m.oy;
    } else {
        x = m.x.saturating_sub(m.sidebar) + m.ox;
        y = m.y + m.oy;
    }
    log_debug!(
        "{}: x={}, y={}{}",
        "mouse_at",
        x,
        y,
        if last { " (last)" } else { "" }
    );

    if m.statusat == 0 && y >= m.statuslines {
        y -= m.statuslines;
    }

    // The offsets are signed and may be negative; the positions are not.
    if (x as i32) < wp.xoff || (x as i32) >= wp.xoff.wrapping_add(wp.sx as i32) {
        return None;
    }

    if (y as i32) < wp.yoff || (y as i32) >= wp.yoff.wrapping_add(wp.sy as i32) {
        return None;
    }

    Some((
        x.wrapping_sub(wp.xoff as u32),
        y.wrapping_sub(wp.yoff as u32),
    ))
}

/// Adapter of `mouse_at` for the callers that keep the C shape: 0 and the position in `xp` and
/// `yp` (each may be null), or -1.
pub unsafe fn cmd_mouse_at(
    wp: *mut window_pane,
    m: *mut mouse_event,
    xp: *mut c_uint,
    yp: *mut c_uint,
    last: c_int,
) -> c_int {
    // SAFETY: the caller gives a valid pane and mouse event, and xp and yp are null or valid.
    unsafe {
        let Some((x, y)) = mouse_at(&*wp, &*m, last != 0) else {
            return -1;
        };
        if !xp.is_null() {
            *xp = x;
        }
        if !yp.is_null() {
            *yp = y;
        }
        0
    }
}

pub unsafe fn cmd_mouse_window(
    m: *mut mouse_event,
    sp: *mut *mut session,
) -> Option<NonNull<winlink>> {
    unsafe {
        let s: *mut session;

        if !(*m).valid {
            return None;
        }
        if (*m).s == -1
            || ({
                s = transmute_ptr(session_find_by_id((*m).s as u32));
                s.is_null()
            })
        {
            return None;
        }
        let wl = if (*m).w == -1 {
            NonNull::new((*s).curw)
        } else {
            let w = window_find_by_id((*m).w as u32);
            if w.is_null() {
                return None;
            }
            winlink_find_by_window(&raw mut (*s).windows, w)
        };
        if !sp.is_null() {
            *sp = s;
        }
        wl
    }
}

pub unsafe fn cmd_mouse_pane(
    m: *mut mouse_event,
    sp: *mut *mut session,
    wlp: *mut *mut winlink,
) -> Option<NonNull<window_pane>> {
    unsafe {
        let wl = cmd_mouse_window(m, sp)?;
        let wp;

        if (*m).wp == -1 {
            wp = NonNull::new((*(*wl.as_ptr()).window).active);
        } else {
            wp = Some(NonNull::new(window_pane_find_by_id((*m).wp as u32))?);
            if !window_has_pane((*wl.as_ptr()).window, wp.unwrap().as_ptr()) {
                return None;
            }
        }
        let modal = (*(*wl.as_ptr()).window).modal;
        if !modal.is_null() && wp.map(NonNull::as_ptr) != Some(modal) {
            return None;
        }

        if !wlp.is_null() {
            *wlp = wl.as_ptr();
        }
        wp
    }
}

/// Replace the first %% or any %idx in template by s. %% is intended for use in single quotes, so
/// ' is escaped. %%% and %idx% are for double quotes, so a list of special characters is escaped.
/// %idx is left unescaped.
pub unsafe fn cmd_template_replace(template: *const u8, s: Option<&str>, idx: c_int) -> *mut u8 {
    #[derive(PartialEq)]
    enum Quote {
        Nq,
        Sq,
        Dq,
    }

    unsafe {
        let dquote = c!("\"\\$;~");

        if strchr(template, b'%' as i32).is_null() {
            return xstrdup(template).as_ptr();
        }

        let mut buf: *mut u8 = xcalloc1::<u8>();
        let mut len = 0;
        let mut replaced = 0;

        let mut ptr = template;
        'outer: while *ptr != b'\0' {
            let ch = *ptr;
            ptr = ptr.add(1);
            'switch: {
                if matches!(ch, b'%') {
                    let mut quote;
                    if *ptr >= b'1' && *ptr <= b'9' && *ptr as i32 - b'0' as i32 == idx {
                        ptr = ptr.add(1);
                        quote = Quote::Nq;
                        if *ptr == b'%' {
                            quote = Quote::Dq;
                            ptr = ptr.add(1);
                        }
                    } else {
                        if *ptr != b'%' || replaced != 0 {
                            break 'switch;
                        }
                        replaced = 1;
                        ptr = ptr.add(1);
                        quote = Quote::Sq;
                        if *ptr == b'%' {
                            quote = Quote::Dq;
                            ptr = ptr.add(1);
                        }
                    }

                    let slen = s.map_or(0, str::len);
                    if slen >= usize::MAX / 4 || len > usize::MAX - (slen * 4) - 1 {
                        fatalx("argument too long");
                    }
                    buf = xrealloc_(buf, len + (slen * 4) + 1).as_ptr();
                    // The bytes of the text, as C: a character of more than one byte is not one
                    // of the quote set.
                    for c in s.unwrap_or_default().bytes() {
                        if quote == Quote::Sq && c == b'\'' {
                            for b in *b"'\\''" {
                                *buf.add(len) = b;
                                len += 1;
                            }
                            continue;
                        }
                        if quote == Quote::Dq && !strchr(dquote, c as i32).is_null() {
                            *buf.add(len) = b'\\';
                            len += 1;
                        }
                        *buf.add(len) = c;
                        len += 1;
                    }
                    *buf.add(len) = b'\0';
                    continue 'outer;
                }
            } // 'switch
            if len > usize::MAX - 2 {
                fatalx("argument too long");
            }
            buf = xrealloc_(buf, len + 2).as_ptr();
            *buf.add(len) = ch;
            len += 1;
            *buf.add(len) = b'\0';
        }

        log_debug!("cmd_template_replace: {} -> {}", _s(template), _s(buf));
        buf
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Unpack `buf` (kept as is) as `argc` arguments: the return value and the arguments.
    fn unpack(buf: &[u8], argc: c_int) -> (c_int, Vec<String>) {
        let mut copy = buf.to_vec();
        let mut argv: *mut *mut u8 = null_mut();
        // SAFETY: copy is a writable buffer of the length passed; the arguments are freed.
        unsafe {
            let rc = cmd_unpack_argv(copy.as_mut_ptr(), copy.len(), argc, &raw mut argv);
            let args = if rc == 0 && argc > 0 {
                (0..argc as usize)
                    .map(|i| cstr_to_str(*argv.add(i)).into_owned())
                    .collect()
            } else {
                Vec::new()
            };
            if rc == 0 {
                cmd_free_argv(argc, argv);
            }
            (rc, args)
        }
    }

    #[test]
    fn unpack_argv() {
        assert_eq!(unpack(b"a\0bc\0", 2), (0, vec!["a".into(), "bc".into()]));
        assert_eq!(unpack(b"", 0), (0, vec![]));
        // Fewer strings than arguments.
        assert_eq!(unpack(b"a\0", 2).0, -1);
        // No data at all for an argument: nothing to read or terminate.
        assert_eq!(unpack(b"", 1).0, -1);
        // The argument count must be between 0 and 1000.
        assert_eq!(unpack(b"a\0", -1).0, -1);
        assert_eq!(unpack(&b"a\0".repeat(1001), 1001).0, -1);
        assert_eq!(unpack(&b"a\0".repeat(1000), 1000).0, 0);
    }

    /// A pane at (xoff, yoff) of sx by sy cells, and a mouse event at (x, y) with the window
    /// scrolled by (ox, oy) and `statuslines` status lines at the top (statusat 0).
    fn mouse_in_pane(
        pane: (i32, i32, u32, u32),
        mouse: (u32, u32),
        scroll: (u32, u32),
        statuslines: u32,
    ) -> Option<(u32, u32)> {
        // SAFETY: an all-zero pane and mouse event are valid; only the fields set here are read.
        let (mut wp, mut m): (window_pane, mouse_event) = unsafe { (zeroed(), zeroed()) };
        (wp.xoff, wp.yoff, wp.sx, wp.sy) = pane;
        (m.x, m.y, m.ox, m.oy) = (mouse.0, mouse.1, scroll.0, scroll.1);
        (m.lx, m.ly) = (mouse.0 + 1, mouse.1 + 1);
        m.statuslines = statuslines;
        mouse_at(&wp, &m, false)
    }

    #[test]
    fn the_mouse_is_in_a_pane_or_outside_it() {
        // The cell is counted from the corner of the pane.
        assert_eq!(
            mouse_in_pane((10, 5, 20, 8), (12, 7), (0, 0), 0),
            Some((2, 2))
        );
        // The window scrolled: the offset is added.
        assert_eq!(
            mouse_in_pane((10, 5, 20, 8), (7, 2), (5, 5), 0),
            Some((2, 2))
        );
        // A status line at the top takes rows.
        assert_eq!(
            mouse_in_pane((10, 5, 20, 8), (12, 8), (0, 0), 1),
            Some((2, 2))
        );
        // The last cell is in; the next one is out.
        assert_eq!(
            mouse_in_pane((10, 5, 20, 8), (29, 12), (0, 0), 0),
            Some((19, 7))
        );
        assert_eq!(mouse_in_pane((10, 5, 20, 8), (30, 12), (0, 0), 0), None);
        assert_eq!(mouse_in_pane((10, 5, 20, 8), (29, 13), (0, 0), 0), None);
        assert_eq!(mouse_in_pane((10, 5, 20, 8), (9, 5), (0, 0), 0), None);
        assert_eq!(mouse_in_pane((10, 5, 20, 8), (10, 4), (0, 0), 0), None);
        // A floating pane can start before the window.
        assert_eq!(
            mouse_in_pane((-3, 0, 10, 4), (0, 0), (0, 0), 0),
            Some((3, 0))
        );
    }

    #[test]
    fn the_window_area_starts_after_the_sidebar() {
        // SAFETY: as in mouse_in_pane.
        let (mut wp, mut m): (window_pane, mouse_event) = unsafe { (zeroed(), zeroed()) };
        (wp.xoff, wp.sx, wp.sy) = (10, 20, 5);
        m.sidebar = 26;
        (m.x, m.lx) = (26 + 12, 26 + 15);
        assert_eq!(mouse_at(&wp, &m, false), Some((2, 0)));
        assert_eq!(mouse_at(&wp, &m, true), Some((5, 0)));
        // A drag that goes into the sidebar stays at the left edge of the window.
        (m.x, m.lx) = (3, 3);
        wp.xoff = 0;
        assert_eq!(mouse_at(&wp, &m, false), Some((0, 0)));
    }

    #[test]
    fn the_last_position_of_the_mouse_can_be_used() {
        // SAFETY: as in mouse_in_pane.
        let (mut wp, mut m): (window_pane, mouse_event) = unsafe { (zeroed(), zeroed()) };
        (wp.sx, wp.sy) = (5, 5);
        (m.x, m.y, m.lx, m.ly) = (1, 1, 3, 4);
        assert_eq!(mouse_at(&wp, &m, true), Some((3, 4)));
        assert_eq!(mouse_at(&wp, &m, false), Some((1, 1)));
    }

    // <https://github.com/richardscollin/tmux-rs/issues/50>
    #[test]
    fn test_template_replace() {
        unsafe {
            let out = cmd_template_replace(c"%1".as_ptr().cast(), Some("resize-pane -D 3"), 1);

            let m = libc::strlen(b"resize-pane -D 3\0junk".as_ptr().cast());

            // note the real test is that the return value is properly nul terminated
            let n = libc::strlen(out);

            free_(out);

            assert_eq!(n, m);
        }
    }

    /// A text of more than one byte per character comes through as it is, and a quoted one gets
    /// a backslash only before the characters of the quote set.
    #[test]
    fn template_replace_keeps_the_bytes_of_a_character() {
        let replace = |template: &[u8], s: &str| {
            let template = [template, b"\0"].concat();
            // SAFETY: the template is NUL-terminated; the result is freed.
            unsafe {
                let out = cmd_template_replace(template.as_ptr(), Some(s), 1);
                let bytes = CStr::from_ptr(out.cast()).to_bytes().to_vec();
                free_(out);
                bytes
            }
        };
        assert_eq!(
            replace(b"set '%%'", "a\u{e9}\u{4e16}b"),
            "set 'a\u{e9}\u{4e16}b'".as_bytes()
        );
        assert_eq!(replace(b"x%1y", "\u{1f600}"), "x\u{1f600}y".as_bytes());
        assert_eq!(
            replace(b"set '%%%'", "a\"b\\c$d;e~f"),
            b"set 'a\\\"b\\\\c\\$d\\;e\\~f'"
        );
        assert_eq!(
            replace(b"set '%%%'", "\u{e9}\"\u{4e16}"),
            "set '\u{e9}\\\"\u{4e16}'".as_bytes()
        );
        assert_eq!(replace(b"%%", ""), b"");
    }

    /// %% escapes a single quote, %%% and %1% escape the double quote set, %1 escapes nothing.
    #[test]
    fn template_replace_quotes() {
        let replace = |template: &[u8], s: &str| {
            let template = [template, b"\0"].concat();
            // SAFETY: the template is NUL-terminated; the result is freed.
            unsafe {
                let out = cmd_template_replace(template.as_ptr(), Some(s), 1);
                let bytes = CStr::from_ptr(out.cast()).to_bytes().to_vec();
                free_(out);
                bytes
            }
        };
        assert_eq!(
            replace(b"set '%%'", "it's \"$x\""),
            b"set 'it'\\''s \"$x\"'"
        );
        assert_eq!(
            replace(b"set \"%%%\"", "it's \"$x\""),
            b"set \"it's \\\"\\$x\\\"\""
        );
        assert_eq!(
            replace(b"set \"%1%\"", "it's \"$x\""),
            b"set \"it's \\\"\\$x\\\"\""
        );
        assert_eq!(replace(b"set %1", "it's \"$x\""), b"set it's \"$x\"");
        // Only the first %% is replaced; another index is left alone.
        assert_eq!(replace(b"'%%' '%%' %2", "a'b"), b"'a'\\''b' '%%' %2");
    }
}
