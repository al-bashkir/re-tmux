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
use std::rc::Rc;

use crate::options_::*;
use crate::xmalloc::xreallocarray_;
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
use cmd_unbind_key::CMD_UNBIND_KEY_ENTRY;
use cmd_wait_for::CMD_WAIT_FOR_ENTRY;

pub static CMD_TABLE: [&cmd_entry; 92] = [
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
    &CMD_NEXT_LAYOUT_ENTRY,
    &CMD_NEXT_WINDOW_ENTRY,
    &CMD_PASTE_BUFFER_ENTRY,
    &CMD_PIPE_PANE_ENTRY,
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
    &CMD_UNBIND_KEY_ENTRY,
    &CMD_UNLINK_WINDOW_ENTRY,
    &CMD_WAIT_FOR_ENTRY,
];

// Instance of a command.
pub struct cmd {
    pub entry: &'static cmd_entry,
    pub args: args,
    pub group: u32,
    /// The name of the file the command was read from.
    pub file: Option<Rc<[u8]>>,
    pub line: u32,
    pub parse_flags: cmd_parse_input_flags,
}

impl cmd {
    /// The text of the command: its name, then its arguments.
    pub fn print(&self) -> Vec<u8> {
        let mut out = self.entry.name.as_bytes().to_vec();
        let args = self.args.print();
        if !args.is_empty() {
            out.push(b' ');
            out.extend_from_slice(&args);
        }
        out
    }

    /// The file and line the command was read from.
    pub fn source(&self) -> (Option<&[u8]>, u32) {
        (self.file.as_deref(), self.line)
    }

    /// Copy the command, and put the arguments of the caller in its strings.
    ///
    /// # Safety
    ///
    /// `argv` has `argc` valid C strings.
    pub unsafe fn copy(&self, argc: c_int, argv: *mut *mut u8) -> cmd {
        // SAFETY: as the caller says.
        let args = unsafe { self.args.copy(argc, argv) };
        cmd {
            entry: self.entry,
            args,
            group: 0,
            file: self.file.clone(),
            line: self.line,
            parse_flags: cmd_parse_input_flags::empty(),
        }
    }
}

/// List of commands. A list is built as an owned value, then shared as an `Rc` that holds the
/// references (see `cmd_list_into_raw`); nobody changes it after it is shared.
pub struct cmd_list {
    pub group: u32,
    pub cmds: Vec<cmd>,
}

/// Next group number for new command list.
static CMD_LIST_NEXT_GROUP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

macro_rules! cmd_log_argv {
   ($argc:expr, $argv:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_log_argv_($argc, $argv, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmd_log_argv;

/// An argument vector that does not pack or unpack.
#[derive(Debug, Eq, PartialEq)]
pub struct ArgvError;

/// Log an argument vector.
pub fn argv_log<A: AsRef<[u8]>>(prefix: &str, argv: &[A]) {
    for (i, arg) in argv.iter().enumerate() {
        log_debug!("{}: argv[{}]{}", prefix, i, _b(arg.as_ref()));
    }
}

/// Pack the arguments in `buf` as C strings, one after the other. The text and the NUL of each one
/// must fit in what is left of `buf`.
pub fn argv_pack<A: AsRef<[u8]>>(argv: &[A], buf: &mut [u8]) -> Result<(), ArgvError> {
    if argv.is_empty() {
        return Ok(());
    }
    argv_log("cmd_pack_argv", argv);

    let mut rest = buf;
    for arg in argv {
        let arg = until_nul(arg.as_ref());
        let Some((out, tail)) = rest.split_at_mut_checked(arg.len() + 1) else {
            return Err(ArgvError);
        };
        let (nul, text) = out.split_last_mut().ok_or(ArgvError)?;
        text.copy_from_slice(arg);
        *nul = b'\0';
        rest = tail;
    }
    Ok(())
}

/// Unpack `argc` C strings from `buf`. The last byte of `buf` is made a NUL, so that the last
/// string ends there.
pub fn argv_unpack(buf: &mut [u8], argc: c_int) -> Result<Vec<Vec<u8>>, ArgvError> {
    if argc == 0 {
        return Ok(Vec::new());
    }
    if !(0..=1000).contains(&argc) {
        return Err(ArgvError);
    }
    // There must be a byte to terminate the last string with.
    let last = buf.last_mut().ok_or(ArgvError)?;
    *last = b'\0';

    let mut argv = Vec::with_capacity(argc as usize);
    let mut rest: &[u8] = buf;
    for _ in 0..argc {
        if rest.is_empty() {
            return Err(ArgvError);
        }
        let (arg, tail) = rest.split_at(rest.iter().position(|&b| b == 0).unwrap_or(rest.len()));
        argv.push(arg.to_vec());
        rest = tail.get(1..).unwrap_or_default();
    }
    argv_log("cmd_unpack_argv", &argv);

    Ok(argv)
}

/// The arguments as one line, each one quoted so that it reads back as one argument.
pub fn argv_stringify<A: AsRef<[u8]>>(argv: &[A]) -> Vec<u8> {
    let mut buf = Vec::new();
    for (i, arg) in argv.iter().enumerate() {
        let arg = arg.as_ref();
        let s = args_escape_bytes(arg);
        log_debug!("{}: {} {} = {}", "cmd_stringify_argv", i, _b(arg), _b(&s));

        if i != 0 {
            buf.push(b' ');
        }
        buf.extend_from_slice(&s);
    }
    buf
}

/// The strings of a C vector: none for a null one.
///
/// # Safety
///
/// `argv` has `argc` entries, each one null or a valid C string that lives as long as `'a`.
unsafe fn argv_from_raw<'a>(argc: c_int, argv: *const *mut u8) -> Vec<Option<&'a [u8]>> {
    (0..argc.max(0) as usize)
        // SAFETY: as the caller says.
        .map(|i| unsafe { cstr_bytes(*argv.add(i)) })
        .collect()
}

/// Log an argument vector (adapter for the callers that hold `argc` and `argv`).
///
/// # Safety
///
/// `argv` has `argc` entries, each one null or a valid C string.
pub unsafe fn cmd_log_argv_(argc: i32, argv: *mut *mut u8, args: std::fmt::Arguments) {
    // SAFETY: as the caller says.
    let argv = unsafe { argv_from_raw(argc, argv) };
    let argv: Vec<&[u8]> = argv
        .into_iter()
        .map(|arg| arg.unwrap_or(b"(null)"))
        .collect();
    argv_log(&args.to_string(), &argv);
}

/// Add a copy of `arg` to a C vector (adapter for the callers that hold `argc` and `argv`).
///
/// # Safety
///
/// `argc` and `argv` are the count and the pointer of a vector from `cmd_append_argv` or
/// `cmd_copy_argv` (or null and 0), and `arg` is a valid C string.
pub unsafe fn cmd_append_argv(argc: *mut c_int, argv: *mut *mut *mut u8, arg: *const u8) {
    // SAFETY: as the caller says.
    unsafe {
        *argv = xreallocarray_::<*mut u8>(*argv, (*argc) as usize + 1).as_ptr();
        *(*argv).add((*argc) as usize) = xstrdup(arg).as_ptr();
        *argc += 1;
    }
}

/// Pack a C vector in `buf` of `len` bytes (adapter for the client).
///
/// # Safety
///
/// `argv` has `argc` valid C strings, and `buf` has `len` bytes that can be written.
pub unsafe fn cmd_pack_argv(argc: c_int, argv: *mut *mut u8, buf: *mut u8, len: usize) -> c_int {
    if argc == 0 {
        return 0;
    }
    // SAFETY: as the caller says.
    let (argv, buf) = unsafe {
        (
            argv_from_raw(argc, argv),
            std::slice::from_raw_parts_mut(buf, len),
        )
    };
    let argv: Vec<&[u8]> = argv.into_iter().map(Option::unwrap_or_default).collect();
    match argv_pack(&argv, buf) {
        Ok(()) => 0,
        Err(ArgvError) => -1,
    }
}

/// Unpack `argc` strings from `buf` of `len` bytes into a new C vector (adapter for the server).
/// `argv` is not changed when the result is not 0.
///
/// # Safety
///
/// `buf` has `len` bytes that can be written, and `argv` is valid for a write.
pub unsafe fn cmd_unpack_argv(
    buf: *mut u8,
    len: usize,
    argc: c_int,
    argv: *mut *mut *mut u8,
) -> c_int {
    if argc == 0 {
        return 0;
    }
    if !(0..=1000).contains(&argc) || len == 0 {
        return -1;
    }
    // SAFETY: as the caller says; `len` is not 0, so `buf` is not null.
    let buf = unsafe { std::slice::from_raw_parts_mut(buf, len) };
    let Ok(strings) = argv_unpack(buf, argc) else {
        return -1;
    };

    let out = xcalloc_::<*mut u8>(argc as usize).as_ptr();
    for (i, s) in strings.iter().enumerate() {
        // SAFETY: `out` has `argc` entries, and `strings` has `argc` strings.
        unsafe { *out.add(i) = xstrdup_bytes(s).as_ptr() };
    }
    // SAFETY: the caller gives a valid `argv`.
    unsafe { *argv = out };
    0
}

/// Copy a C vector, with a null at the end.
///
/// # Safety
///
/// `argv` has `argc` entries, each one null or a valid C string.
pub unsafe fn cmd_copy_argv(argc: c_int, argv: *const *mut u8) -> *mut *mut u8 {
    if argc == 0 {
        return null_mut();
    }
    let new_argv: *mut *mut u8 = xcalloc(argc as usize + 1, size_of::<*mut u8>())
        .cast()
        .as_ptr();
    for i in 0..argc {
        // SAFETY: as the caller says; `new_argv` has `argc` + 1 entries.
        unsafe {
            if !(*argv.add(i as usize)).is_null() {
                *new_argv.add(i as usize) = xstrdup(*argv.add(i as usize)).as_ptr();
            }
        }
    }
    new_argv
}

/// Free a C vector from `cmd_copy_argv`, `cmd_unpack_argv` or `cmd_append_argv`.
///
/// # Safety
///
/// `argv` has `argc` strings that nothing else owns, and the caller does not use it after.
pub unsafe fn cmd_free_argv(argc: c_int, argv: *mut *mut u8) {
    if argc == 0 {
        return;
    }
    for i in 0..argc {
        // SAFETY: as the caller says.
        unsafe { free(*argv.add(i as usize) as _) };
    }
    // SAFETY: as the caller says.
    unsafe { free(argv as _) };
}

/// The arguments of a C vector as one line (adapter for the callers that hold `argc` and `argv`).
///
/// # Safety
///
/// `argv` has `argc` valid C strings.
pub unsafe fn cmd_stringify_argv(argc: c_int, argv: *mut *mut u8) -> String {
    // SAFETY: as the caller says.
    let argv = unsafe { argv_from_raw(argc, argv) };
    let argv: Vec<&[u8]> = argv.into_iter().map(Option::unwrap_or_default).collect();
    String::from_utf8_lossy(&argv_stringify(&argv)).into_owned()
}

pub unsafe fn cmd_get_entry(cmd: *const cmd) -> &'static cmd_entry {
    unsafe { (*cmd).entry }
}

pub unsafe fn cmd_get_args(cmd: *mut cmd) -> *mut args {
    // SAFETY: the caller gives a valid command; `args` is a field of it.
    unsafe { &raw mut (*cmd).args }
}

pub unsafe fn cmd_get_group(cmd: *const cmd) -> c_uint {
    unsafe { (*cmd).group }
}

/// Get parse flags for command.
pub unsafe fn cmd_get_parse_flags(cmd: *mut cmd) -> cmd_parse_input_flags {
    unsafe { (*cmd).parse_flags }
}

/// The text that the alias `name` stands for: an item `name=text` of the option `command-alias`.
pub fn cmd_get_alias(name: &[u8]) -> Option<Vec<u8>> {
    let name = until_nul(name);

    // SAFETY: the global options and the items of the array are live; nothing here changes them.
    unsafe {
        let o = options_get_only(GLOBAL_OPTIONS, "command-alias");
        if o.is_null() {
            return None;
        }

        let mut a = options_array_first(o);
        while !a.is_null() {
            let ov = options_array_item_value(a);

            if let Some(item) = cstr_bytes((*ov).string_ptr())
                && let Some(n) = item.iter().position(|&b| b == b'=')
                && let (key, [_, value @ ..]) = item.split_at(n)
                && key == name
            {
                return Some(value.to_vec());
            }

            a = options_array_next(a);
        }
        None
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

/// Make a command from its arguments (the first is its name), or the text of why it is not one.
pub fn cmd_parse(
    values: &[args_value],
    file: Option<&str>,
    line: c_uint,
    parse_flags: cmd_parse_input_flags,
) -> Result<cmd, Vec<u8>> {
    let Some(name) = values.first().and_then(args_value::as_c_str) else {
        return Err(b"no command".to_vec());
    };
    let entry = cmd_find(&name.to_string_lossy()).map_err(String::into_bytes)?;

    let args = match args_parse(&entry.args, values) {
        Ok(args) => args,
        Err(ArgsError::Usage) => {
            return Err(format!("usage: {} {}", entry.name, entry.usage).into_bytes());
        }
        Err(ArgsError::Cause(cause)) => {
            return Err(format!("command {}: {}", entry.name, _b(&cause)).into_bytes());
        }
    };

    Ok(cmd {
        entry,
        args,
        group: 0,
        file: file.map(|file| Rc::from(file.as_bytes())),
        line,
        parse_flags,
    })
}

pub fn cmd_list_new() -> cmd_list {
    let group = CMD_LIST_NEXT_GROUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

    cmd_list {
        group,
        cmds: Vec::new(),
    }
}

/// Share a list that is built: the raw pointer holds the first reference (adapter for the
/// callers that hold `*mut cmd_list`). Give a reference back with `cmd_list_free`.
pub fn cmd_list_into_raw(cmdlist: cmd_list) -> *mut cmd_list {
    Rc::into_raw(Rc::new(cmdlist)).cast_mut()
}

/// Take one more reference of a shared list and give it as a raw pointer (adapter for the
/// callers that hold `*mut cmd_list`).
pub fn cmd_list_to_raw(cmdlist: &Rc<cmd_list>) -> *mut cmd_list {
    Rc::into_raw(Rc::clone(cmdlist)).cast_mut()
}

/// Take one more reference of a list.
///
/// # Safety
///
/// `cmdlist` is a list from `cmd_list_into_raw` or `cmd_list_to_raw` that is live.
pub unsafe fn cmd_list_ref(cmdlist: *mut cmd_list) {
    // SAFETY: the caller gives a live shared list.
    unsafe { Rc::increment_strong_count(cmdlist.cast_const()) }
}

/// Give a reference of a list back. The last one frees the list and its commands.
///
/// # Safety
///
/// `cmdlist` is a list from `cmd_list_into_raw` or `cmd_list_to_raw` that the caller holds a
/// reference of, and does not use after the call.
pub unsafe fn cmd_list_free(cmdlist: *mut cmd_list) {
    // SAFETY: the caller holds a reference.
    drop(unsafe { Rc::from_raw(cmdlist.cast_const()) });
}

/// The number of references of a shared list.
///
/// # Safety
///
/// `cmdlist` is a live shared list.
#[cfg(test)]
pub unsafe fn cmd_list_references(cmdlist: *mut cmd_list) -> usize {
    // SAFETY: the caller gives a live shared list; the reference made here is given back.
    unsafe {
        let rc = std::mem::ManuallyDrop::new(Rc::from_raw(cmdlist.cast_const()));
        Rc::strong_count(&rc)
    }
}

/// Take the commands of a list that the caller holds a reference of (the reference is given
/// up). The parser holds the only reference of the lists it makes, so the commands move; a list
/// that is shared is copied (C moved its commands out of it).
///
/// # Safety
///
/// `cmdlist` is a live shared list that the caller holds a reference of, and does not use after
/// the call.
pub unsafe fn cmd_list_take(cmdlist: *mut cmd_list) -> cmd_list {
    // SAFETY: the caller holds a reference of the live list.
    let rc = unsafe { Rc::from_raw(cmdlist.cast_const()) };
    match Rc::try_unwrap(rc) {
        Ok(list) => list,
        // SAFETY: `argc` is 0, so `argv` is not read.
        Err(rc) => unsafe { cmd_list_copy(&rc, 0, null_mut()) },
    }
}

pub const CMD_LIST_PRINT_ESCAPED: c_int = 0x1;
pub const CMD_LIST_PRINT_NO_GROUPS: c_int = 0x2;

impl cmd_list {
    /// Add a command at the end, in the group of the list.
    pub fn append(&mut self, mut cmd: cmd) {
        cmd.group = self.group;
        self.cmds.push(cmd);
    }

    /// Move all the commands of `from` to the end, in the group of the list.
    pub fn append_all(&mut self, from: &mut cmd_list) {
        for cmd in &mut from.cmds {
            cmd.group = self.group;
        }
        self.cmds.append(&mut from.cmds);
    }

    /// Move all the commands of `from` to the end (they keep their groups), then start a new
    /// group.
    pub fn move_from(&mut self, from: &mut cmd_list) {
        self.cmds.append(&mut from.cmds);
        self.group = CMD_LIST_NEXT_GROUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// The text of the list: the commands, one group after the other.
    pub fn print(&self, flags: c_int) -> Vec<u8> {
        let escaped = flags & CMD_LIST_PRINT_ESCAPED;
        let no_groups = flags & CMD_LIST_PRINT_NO_GROUPS;

        let single_separator: &[u8] = if escaped != 0 { b" \\; " } else { b" ; " };
        let double_separator: &[u8] = if escaped != 0 { b" \\;\\; " } else { b" ;; " };

        let mut buf = Vec::new();
        for (i, cmd) in self.cmds.iter().enumerate() {
            buf.extend_from_slice(&cmd.print());

            if let Some(next) = self.cmds.get(i + 1) {
                buf.extend_from_slice(if no_groups == 0 && cmd.group != next.group {
                    double_separator
                } else {
                    single_separator
                });
            }
        }
        buf
    }

    /// Whether every command has one of the flags.
    pub fn all_have(&self, flag: cmd_flag) -> bool {
        self.cmds.iter().all(|cmd| cmd.entry.flags.intersects(flag))
    }

    /// Whether some command has one of the flags.
    pub fn any_have(&self, flag: cmd_flag) -> bool {
        self.cmds.iter().any(|cmd| cmd.entry.flags.intersects(flag))
    }
}

/// The text of the list (adapter for the callers that hold a reference).
pub fn cmd_list_print(cmdlist: &cmd_list, flags: c_int) -> Vec<u8> {
    cmdlist.print(flags)
}

/// The text of the list as a C string for the caller to free (adapter for the mode that keeps C
/// strings).
pub fn cmd_list_print_c(cmdlist: &cmd_list, flags: c_int) -> *mut u8 {
    xstrdup_bytes(&cmdlist.print(flags)).as_ptr()
}

/// Copy a list, and put the arguments of the command in the strings of its commands.
pub unsafe fn cmd_list_copy(cmdlist: &cmd_list, argc: c_int, argv: *mut *mut u8) -> cmd_list {
    let mut group: u32 = cmdlist.group;
    log_debug!("{}: {}", "cmd_list_copy", _b(&cmdlist.print(0)));

    let mut new_cmdlist = cmd_list_new();
    for cmd in &cmdlist.cmds {
        if cmd.group != group {
            new_cmdlist.group =
                CMD_LIST_NEXT_GROUP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            group = cmd.group;
        }
        // SAFETY: the caller gives `argc` valid C strings in `argv`.
        let new_cmd = unsafe { cmd.copy(argc, argv) };
        new_cmdlist.append(new_cmd);
    }

    log_debug!("{}: {}", "cmd_list_copy", _b(&new_cmdlist.print(0)));

    new_cmdlist
}

/// The first command of a list, or null (adapter for confirm-before).
pub unsafe fn cmd_list_first(cmdlist: *mut cmd_list) -> *mut cmd {
    // SAFETY: the caller gives a live shared list.
    unsafe {
        (*cmdlist)
            .cmds
            .first()
            .map_or(null_mut(), |cmd| std::ptr::from_ref(cmd).cast_mut())
    }
}

/// Whether every command of the list has one of the flags (adapter for the callers that hold
/// `*mut cmd_list`).
pub unsafe fn cmd_list_all_have(cmdlist: *mut cmd_list, flag: cmd_flag) -> bool {
    // SAFETY: the caller gives a live shared list.
    unsafe { (*cmdlist).all_have(flag) }
}

/// Whether some command of the list has one of the flags (adapter for the callers that hold
/// `*mut cmd_list`).
pub unsafe fn cmd_list_any_have(cmdlist: *mut cmd_list, flag: cmd_flag) -> bool {
    // SAFETY: the caller gives a live shared list.
    unsafe { (*cmdlist).any_have(flag) }
}

/// The place of a mouse event in a pane that has the offsets `xoff` and `yoff` and the size `sx`
/// and `sy`: the column and the line in the pane, or none if the event is not in the pane. The
/// last event is the one before it (`last`).
fn mouse_at_in(
    (xoff, yoff, sx, sy): (i32, i32, u32, u32),
    m: &mouse_event,
    last: bool,
) -> Option<(u32, u32)> {
    // C `u_int` sums, which wrap.
    let x = if last { m.lx } else { m.x }.wrapping_add(m.ox);
    let mut y = if last { m.ly } else { m.y }.wrapping_add(m.oy);
    log_debug!(
        "{}: x={}, y={}{}",
        "cmd_mouse_at",
        x,
        y,
        if last { " (last)" } else { "" }
    );

    if m.statusat == 0 && y >= m.statuslines {
        y -= m.statuslines;
    }

    // The offsets are signed and may be negative; the positions are not.
    if (x as i32) < xoff || (x as i32) >= xoff.wrapping_add(sx as i32) {
        return None;
    }
    if (y as i32) < yoff || (y as i32) >= yoff.wrapping_add(sy as i32) {
        return None;
    }

    Some((x.wrapping_sub(xoff as u32), y.wrapping_sub(yoff as u32)))
}

/// The column and the line of a mouse event in a pane (live or closed), or none if the event is
/// not in the pane.
pub fn mouse_at(wp: PaneId, m: &mouse_event, last: bool) -> Option<(u32, u32)> {
    let place = with_state(|st| st.panes.with_any(wp, |wp| (wp.xoff, wp.yoff, wp.sx, wp.sy)))?;
    mouse_at_in(place, m, last)
}

/// `mouse_at` for a pane pointer (adapter for the callers that hold the pane): the result is 0 and
/// the column and line are in `xp` and `yp` (when they are not null), or -1.
///
/// # Safety
///
/// `wp` is a live or closed pane and `m` a valid mouse event.
pub unsafe fn cmd_mouse_at(
    wp: *mut window_pane,
    m: *mut mouse_event,
    xp: *mut c_uint,
    yp: *mut c_uint,
    last: c_int,
) -> c_int {
    // SAFETY: as the caller says.
    let (wp, m) = unsafe { (pane_id_of(wp), &*m) };
    let Some((x, y)) = mouse_at(wp, m, last != 0) else {
        return -1;
    };

    // SAFETY: the caller gives valid pointers, or null.
    unsafe {
        if !xp.is_null() {
            *xp = x;
        }
        if !yp.is_null() {
            *yp = y;
        }
    }
    0
}

/// The session of a mouse event, and its winlink: the current one, or the one that shows the
/// window of the event. There is no result if the event is not valid or has no session, or if its
/// session or window is gone. The winlink is none if the session has no current winlink, or does
/// not show the window.
pub fn mouse_window(m: &mouse_event) -> Option<(SessionId, Option<WinlinkId>)> {
    if !m.valid || m.s == -1 {
        return None;
    }
    let s = SessionId(m.s as u32);
    with_state(|st| st.sessions.find(s))?;

    let wl = if m.w == -1 {
        session_curw(s)
    } else {
        let w = WindowId(m.w as u32);
        with_state(|st| st.windows.find(w))?;
        session_winlink_ids(s).find(|&wl| winlink_window(wl) == Some(w))
    };
    Some((s, wl))
}

/// The pane of a mouse event in the window of a winlink: the pane of the event or the active pane
/// (which can be none). There is no result if the pane is gone or not in the window, or if another
/// pane is modal.
pub fn mouse_pane_in(wl: WinlinkId, m: &mouse_event) -> Option<Option<PaneId>> {
    let w = winlink_window(wl)?;
    let (active, modal) = with_state(|st| st.windows.with_any(w, |w| (w.active_id, w.modal_id)))?;

    let wp = if m.wp == -1 {
        active
    } else {
        let wp = PaneId(m.wp as u32);
        with_state(|st| st.panes.find(wp))?;
        if !window_has_pane_id(w, wp) {
            return None;
        }
        Some(wp)
    };
    if modal.is_some() && wp != modal {
        return None;
    }
    Some(wp)
}

/// `mouse_window` for pointers (adapter for the callers that hold the session and the winlink):
/// the session is in `sp` (when it is not null) also when there is no winlink.
///
/// # Safety
///
/// `m` is a valid mouse event, and `sp` is valid for a write or null.
pub unsafe fn cmd_mouse_window(
    m: *mut mouse_event,
    sp: *mut *mut session,
) -> Option<NonNull<winlink>> {
    // SAFETY: as the caller says.
    let (s, wl) = mouse_window(unsafe { &*m })?;
    if !sp.is_null() {
        // SAFETY: as the caller says.
        unsafe { *sp = session_ptr(s) };
    }
    wl.and_then(|wl| NonNull::new(winlink_ptr(wl)))
}

/// `mouse_pane` for pointers (adapter for the callers that hold the session, the winlink and the
/// pane): the session is in `sp` and the winlink in `wlp` (when they are not null); the session
/// also when the pane is not found.
///
/// # Safety
///
/// `m` is a valid mouse event, and `sp` and `wlp` are valid for a write or null.
pub unsafe fn cmd_mouse_pane(
    m: *mut mouse_event,
    sp: *mut *mut session,
    wlp: *mut *mut winlink,
) -> Option<NonNull<window_pane>> {
    // SAFETY: as the caller says.
    let (s, wl) = mouse_window(unsafe { &*m })?;
    if !sp.is_null() {
        // SAFETY: as the caller says.
        unsafe { *sp = session_ptr(s) };
    }
    let wl = wl?;
    // SAFETY: as the caller says.
    let wp = mouse_pane_in(wl, unsafe { &*m })?;

    if !wlp.is_null() {
        // SAFETY: as the caller says.
        unsafe { *wlp = winlink_ptr(wl) };
    }
    wp.and_then(|wp| NonNull::new(pane_ptr(wp)))
}

/// Replace the first %% or any %idx in template by s. %% is intended for use in single quotes, so
/// ' is escaped. %%% and %idx% are for double quotes, so a list of special characters is escaped.
/// %idx is left unescaped.
pub fn template_replace(template: &[u8], s: Option<&[u8]>, idx: c_int) -> Vec<u8> {
    #[derive(PartialEq)]
    enum Quote {
        Nq,
        Sq,
        Dq,
    }

    // The text and the template are C strings: they end at the first NUL.
    let template = until_nul(template);
    let s = until_nul(s.unwrap_or_default());

    if !template.contains(&b'%') {
        return template.to_vec();
    }

    let mut out = Vec::with_capacity(template.len() + s.len());
    let mut replaced = false;

    let mut rest = template;
    while let Some((&ch, tail)) = rest.split_first() {
        rest = tail;
        if ch != b'%' {
            out.push(ch);
            continue;
        }

        // %idx is not quoted, %idx% is for double quotes; the first %% is for single quotes,
        // %%% for double quotes. A % that is none of these stays as it is.
        let quote = match rest.split_first() {
            Some((&digit @ b'1'..=b'9', tail)) if i32::from(digit - b'0') == idx => {
                rest = tail;
                match rest.split_first() {
                    Some((b'%', tail)) => {
                        rest = tail;
                        Quote::Dq
                    }
                    _ => Quote::Nq,
                }
            }
            Some((b'%', tail)) if !replaced => {
                replaced = true;
                rest = tail;
                match rest.split_first() {
                    Some((b'%', tail)) => {
                        rest = tail;
                        Quote::Dq
                    }
                    _ => Quote::Sq,
                }
            }
            _ => {
                out.push(ch);
                continue;
            }
        };

        // The bytes of the text, as C: a character of more than one byte is not one of the quote
        // set.
        for &c in s {
            if quote == Quote::Sq && c == b'\'' {
                out.extend_from_slice(b"'\\''");
                continue;
            }
            if quote == Quote::Dq && b"\"\\$;~".contains(&c) {
                out.push(b'\\');
            }
            out.push(c);
        }
    }

    log_debug!("cmd_template_replace: {} -> {}", _b(template), _b(&out));
    out
}

/// `template_replace` for a C string (adapter for the callers that hold C strings): a new C
/// string for the caller to free.
///
/// # Safety
///
/// `template` is a valid C string.
pub unsafe fn cmd_template_replace(template: *const u8, s: Option<&str>, idx: c_int) -> *mut u8 {
    // SAFETY: as the caller says.
    let template = unsafe { CStr::from_ptr(template.cast()) };
    xstrdup_bytes(&template_replace(
        template.to_bytes(),
        s.map(str::as_bytes),
        idx,
    ))
    .as_ptr()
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

    #[test]
    fn argv_unpack_on_slices() {
        let unpack = |buf: &[u8], argc| argv_unpack(&mut buf.to_vec(), argc);
        assert_eq!(
            unpack(b"a\0bc\0", 2),
            Ok(vec![b"a".to_vec(), b"bc".to_vec()])
        );
        assert_eq!(unpack(b"", 0), Ok(vec![]));
        assert_eq!(unpack(b"a\0", 2), Err(ArgvError));
        assert_eq!(unpack(b"", 1), Err(ArgvError));
        assert_eq!(unpack(b"a\0", -1), Err(ArgvError));
        assert_eq!(unpack(&b"a\0".repeat(1001), 1001), Err(ArgvError));
        // The last byte is made a NUL, so the last string ends there.
        assert_eq!(unpack(b"abc", 1), Ok(vec![b"ab".to_vec()]));
    }

    #[test]
    fn argv_pack_on_slices() {
        let pack = |argv: &[&[u8]], len: usize| {
            let mut buf = vec![b'x'; len];
            argv_pack(argv, &mut buf).map(|()| buf)
        };
        assert_eq!(pack(&[b"a", b"bc"], 5), Ok(b"a\0bc\0".to_vec()));
        // The text and its NUL must fit; the bytes after the last string stay as they are.
        assert_eq!(pack(&[b"a", b"bc"], 6), Ok(b"a\0bc\0x".to_vec()));
        assert_eq!(pack(&[b"a", b"bc"], 4), Err(ArgvError));
        assert_eq!(pack(&[b"a"], 0), Err(ArgvError));
        assert_eq!(pack(&[], 0), Ok(vec![]));
        // A string ends at its first NUL.
        assert_eq!(pack(&[b"a\0b"], 2), Ok(b"a\0".to_vec()));
    }

    #[test]
    fn argv_stringify_quotes_each_argument() {
        assert_eq!(argv_stringify::<&[u8]>(&[]), b"");
        assert_eq!(
            argv_stringify(&[b"a".as_slice(), b"b c", b""]),
            b"a \"b c\" ''"
        );
        // A byte that is not UTF-8 is written as its octal escape.
        assert_eq!(argv_stringify(&[b"\xffz".as_slice()]), b"\\377z");
    }

    #[test]
    fn template_replace_on_bytes() {
        assert_eq!(
            template_replace(b"no percent", Some(b"x"), 1),
            b"no percent"
        );
        // Bytes that are not UTF-8 stay as they are, and quotes are put in around them.
        assert_eq!(template_replace(b"a%%b", Some(b"\xff'"), 1), b"a\xff'\\''b");
        // A % that is none of the forms stays, also at the end.
        assert_eq!(template_replace(b"%2 %", Some(b"x"), 1), b"%2 %");
        // The text is a C string: it ends at its first NUL.
        assert_eq!(template_replace(b"%1", Some(b"a\0b"), 1), b"a");
        assert_eq!(template_replace(b"%1", None, 1), b"");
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

    /// A mouse event at (`x`, `y`) with the offsets and the status line given.
    fn mouse_event_at(x: u32, y: u32, ox: u32, oy: u32, statusat: i32) -> mouse_event {
        mouse_event {
            valid: true,
            ignore: 0,
            key: 0,
            statusat,
            statuslines: 1,
            x,
            y,
            b: 0,
            lx: 1,
            ly: 1,
            lb: 0,
            ox,
            oy,
            s: -1,
            w: -1,
            wp: -1,
            sgr_type: 0,
            sgr_b: 0,
        }
    }

    #[test]
    fn mouse_place_in_a_pane() {
        // A pane at column 41, line 2, 40 columns wide and 10 lines high.
        let pane = (41, 2, 40, 10);
        let at = |m: &mouse_event, last| mouse_at_in(pane, m, last);

        assert_eq!(at(&mouse_event_at(41, 2, 0, 0, 1), false), Some((0, 0)));
        assert_eq!(at(&mouse_event_at(80, 11, 0, 0, 1), false), Some((39, 9)));
        // One column or one line outside the pane on each side.
        assert_eq!(at(&mouse_event_at(40, 2, 0, 0, 1), false), None);
        assert_eq!(at(&mouse_event_at(81, 2, 0, 0, 1), false), None);
        assert_eq!(at(&mouse_event_at(41, 1, 0, 0, 1), false), None);
        assert_eq!(at(&mouse_event_at(41, 12, 0, 0, 1), false), None);
        // The offsets move the event; the status line at the top moves the lines back.
        assert_eq!(at(&mouse_event_at(1, 1, 40, 1, 1), false), Some((0, 0)));
        assert_eq!(at(&mouse_event_at(41, 3, 0, 0, 0), false), Some((0, 0)));
        // The last event is the one in `lx` and `ly`.
        assert_eq!(at(&mouse_event_at(41, 2, 0, 0, 1), true), None);
        // A position that wraps (C `u_int`) is outside, and does not panic.
        assert_eq!(at(&mouse_event_at(u32::MAX, 2, 2, 0, 1), false), None);
    }
}
