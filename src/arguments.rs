// Copyright (c) 2010 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use std::{cell::OnceCell, collections::BTreeMap};

use crate::*;

const ARGS_ENTRY_OPTIONAL_VALUE: c_int = 1;

/// What an argument value holds.
pub enum ArgsKind {
    None,
    String(CString),
    /// One reference of the list (the list is a raw pointer until `cmd_list` is rewritten).
    Commands(*mut cmd_list),
}

/// An argument value: a string or a list of commands.
pub struct args_value {
    kind: ArgsKind,
    /// The text of a list of commands, made when it is first needed.
    cached: OnceCell<CString>,
}

impl Default for args_value {
    fn default() -> Self {
        Self {
            kind: ArgsKind::None,
            cached: OnceCell::new(),
        }
    }
}

impl Drop for args_value {
    fn drop(&mut self) {
        if let ArgsKind::Commands(cmdlist) = self.kind {
            // SAFETY: the value owns one reference of the list (see `commands`).
            unsafe { cmd_list_free(cmdlist) };
        }
    }
}

impl args_value {
    /// A string value. A C string ends at the first NUL, so does the value.
    pub fn string(s: &[u8]) -> Self {
        let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        Self {
            kind: ArgsKind::String(CString::new(&s[..end]).unwrap_or_default()),
            cached: OnceCell::new(),
        }
    }

    /// A value of commands. The value takes over one reference of the list.
    ///
    /// # Safety
    ///
    /// `cmdlist` is a live list and the caller owns a reference of it.
    pub unsafe fn commands(cmdlist: *mut cmd_list) -> Self {
        Self {
            kind: ArgsKind::Commands(cmdlist),
            cached: OnceCell::new(),
        }
    }

    pub fn kind(&self) -> &ArgsKind {
        &self.kind
    }

    /// The text of a string value.
    pub fn as_c_str(&self) -> Option<&CStr> {
        match &self.kind {
            ArgsKind::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        self.as_c_str().map(CStr::to_bytes)
    }

    /// The text of a string value as a C string (adapter for old callers), or null.
    pub fn string_ptr(&self) -> *const u8 {
        self.as_c_str().map_or(null(), |s| s.as_ptr().cast())
    }

    /// The value as a string: empty for none, the text of the commands for a list.
    pub fn as_string(&self) -> &CStr {
        match &self.kind {
            ArgsKind::None => c"",
            ArgsKind::String(s) => s,
            ArgsKind::Commands(cmdlist) => self.cached.get_or_init(|| {
                // SAFETY: the value owns a reference, so the list is live; the text is a C string
                // from cmd_list_print that is freed after the copy.
                unsafe {
                    let s = cmd_list_print(&**cmdlist, 0);
                    let out = CStr::from_ptr(s.cast()).to_owned();
                    free_(s);
                    out
                }
            }),
        }
    }

    /// Copy the value: a list is shared (one more reference), a string is copied.
    pub fn copy(&self) -> Self {
        match &self.kind {
            ArgsKind::None => Self::default(),
            ArgsKind::String(s) => Self {
                kind: ArgsKind::String(s.clone()),
                cached: OnceCell::new(),
            },
            ArgsKind::Commands(cmdlist) => {
                // SAFETY: the value owns a reference, so the list is live.
                unsafe { (**cmdlist).references += 1 };
                Self {
                    kind: ArgsKind::Commands(*cmdlist),
                    cached: OnceCell::new(),
                }
            }
        }
    }

    fn type_name(&self) -> &'static str {
        match self.kind {
            ArgsKind::None => "NONE",
            ArgsKind::String(_) => "STRING",
            ArgsKind::Commands(_) => "COMMANDS",
        }
    }
}

/// The values of a flag.
#[derive(Default)]
struct args_entry {
    values: Vec<args_value>,
    count: u32,
    flags: c_int,
}

/// The arguments of a command: the flags in the order of their characters, and the arguments.
#[derive(Default)]
pub struct args {
    values: Vec<args_value>,
    entries: BTreeMap<u8, args_entry>,
}

impl args {
    /// How many times the flag is given (zero if it is not).
    pub fn has_count(&self, flag: u8) -> u32 {
        self.entries.get(&flag).map_or(0, |entry| entry.count)
    }

    pub fn has(&self, flag: u8) -> bool {
        self.has_count(flag) != 0
    }

    /// The values of the flag, in the order they were given.
    pub fn flag_values(&self, flag: u8) -> &[args_value] {
        self.entries
            .get(&flag)
            .map_or(&[][..], |entry| &entry.values)
    }

    /// The flags in the order of their characters, with their values.
    pub fn flag_entries(&self) -> impl Iterator<Item = (u8, &[args_value])> {
        self.entries
            .iter()
            .map(|(&flag, entry)| (flag, entry.values.as_slice()))
    }

    pub fn count(&self) -> u32 {
        self.values.len() as u32
    }

    pub fn value(&self, idx: u32) -> Option<&args_value> {
        self.values.get(idx as usize)
    }

    /// The argument as a string.
    pub fn string(&self, idx: u32) -> Option<&CStr> {
        self.value(idx).map(args_value::as_string)
    }

    /// Add one to the count of the flag, with a value if there is one.
    pub fn set(&mut self, flag: u8, value: Option<args_value>, flags: c_int) {
        let entry = self
            .entries
            .entry(flag)
            .and_modify(|entry| entry.count += 1)
            .or_insert_with(|| args_entry {
                values: Vec::new(),
                count: 1,
                flags,
            });
        if let Some(value) = value
            && !matches!(value.kind, ArgsKind::None)
        {
            entry.values.push(value);
        }
    }
}

#[repr(C)]
pub struct args_command_state<'a> {
    pub cmdlist: *mut cmd_list,
    pub cmd: *mut u8,
    pub pi: cmd_parse_input<'a>,
}

/// The pointer forms of the readers (adapters for the callers that hold `*mut args`).
pub unsafe fn args_count(args: *const args) -> u32 {
    unsafe { (*args).count() }
}

pub unsafe fn args_values(args: *mut args) -> *mut args_value {
    unsafe { (*args).values.as_mut_ptr() }
}

pub unsafe fn args_string(args: *mut args, idx: u32) -> *const u8 {
    unsafe { (*args).string(idx).map_or(null(), |s| s.as_ptr().cast()) }
}

// a better name for this might be args_count, but that name already exists
// so it would be confusing to use
pub unsafe fn args_has_count(args: *mut args, flag: u8) -> i32 {
    unsafe { (*args).has_count(flag) as i32 }
}

pub unsafe fn args_has(args: *mut args, flag: char) -> bool {
    debug_assert!(flag.is_ascii());

    unsafe { (*args).has(flag as u8) }
}

pub unsafe fn args_get(args: *mut args, flag: u8) -> *const u8 {
    unsafe {
        (*args)
            .flag_values(flag)
            .last()
            .map_or(null(), args_value::string_ptr)
    }
}

pub unsafe fn args_parse_flag_argument(
    values: *const args_value,
    count: u32,
    cause: *mut *mut u8,
    args: *mut args,
    i: *mut u32,
    string: *const u8,
    flag: i32,
    optional_argument: bool,
) -> i32 {
    unsafe {
        let new = 'out: {
            if *string != b'\0' {
                break 'out args_value::string(CStr::from_ptr(string.cast()).to_bytes());
            }

            let argument = if *i == count {
                None
            } else {
                let argument = &*values.add(*i as usize);
                if !matches!(argument.kind(), ArgsKind::String(_)) {
                    *cause = format_nul!("-{} argument must be a string", flag as u8 as char);
                    return -1;
                }
                Some(argument)
            };

            let Some(argument) = argument else {
                if optional_argument {
                    log_debug!("{}: -{} (optional)", "args_parse_flag_argument", flag);
                    (*args).set(flag as c_uchar, None, ARGS_ENTRY_OPTIONAL_VALUE);
                    return 0; /* either - or end */
                }
                *cause = format_nul!("-{} expects an argument", flag as u8 as char);
                return -1;
            };

            // A word that looks like another flag (- then - or a letter) is not the value.
            if optional_argument
                && let Some([b'-', next, ..]) = argument.as_bytes()
                && (*next == b'-' || next.is_ascii_alphabetic())
            {
                log_debug!("{}: -{} (optional)", "args_parse_flag_argument", flag);
                (*args).set(flag as c_uchar, None, ARGS_ENTRY_OPTIONAL_VALUE);
                return 0;
            }
            (*i) += 1;
            argument.copy()
        };
        let s = new.as_string();
        log_debug!(
            "{}: -{} = {}",
            "args_parse_flag_argument",
            flag,
            _s(s.as_ptr().cast::<u8>())
        );
        (*args).set(flag as c_uchar, Some(new), 0);
    }

    0
}

#[expect(clippy::needless_borrow, reason = "false positive")]
pub unsafe fn args_parse_flags(
    parse: *const args_parse,
    values: *const args_value,
    count: u32,
    cause: *mut *mut u8,
    args: *mut args,
    i: *mut u32,
) -> i32 {
    let __func__ = "args_parse_flags";
    unsafe {
        let value = &*values.add(*i as usize);
        if !matches!(value.kind(), ArgsKind::String(_)) {
            return 1;
        }

        let mut string = value.string_ptr();
        log_debug!("{}: next {}", __func__, _s(string));
        if ({
            let tmp = *string != b'-';
            string = string.add(1);
            tmp
        }) || *string == b'\0'
        {
            return 1;
        }
        (*i) += 1;
        if *string == b'-' && *string.add(1) == b'\0' {
            return 1;
        }

        loop {
            let flag = *string as c_uchar;
            string = string.add(1);
            if flag == b'\0' {
                return 0;
            }
            if flag == b'?' {
                return -1;
            }
            if !flag.is_ascii_alphanumeric() {
                *cause = format_nul!("invalid flag -{}", flag as char);
                return -1;
            }

            let Some(found) = (*parse).template.bytes().position(|ch| ch == flag) else {
                *cause = format_nul!("unknown flag -{}", flag as char);
                return -1;
            };
            if found + 1 >= (&(*parse).template).len()
                || (*parse).template.as_bytes()[found + 1] != b':'
            {
                log_debug!("{}: -{}", __func__, flag as char);
                (*args).set(flag, None, 0);
                continue;
            }
            let optional_argument = found + 2 < (&(*parse).template).len()
                && (*parse).template.as_bytes()[found + 2] == b':';
            return args_parse_flag_argument(
                values,
                count,
                cause,
                args,
                i,
                string,
                flag as i32,
                optional_argument,
            );
        }
    }
}

/// Parse arguments into a new argument set.
pub unsafe fn args_parse(
    parse: *const args_parse,
    values: *mut args_value,
    count: u32,
    cause: *mut *mut u8,
) -> *mut args {
    let __func__ = "args_parse";
    unsafe {
        let mut args = Box::new(args::default());
        if count == 0 {
            return Box::into_raw(args);
        }

        let mut i: u32 = 1;
        while i < count {
            let stop = args_parse_flags(parse, values, count, cause, &raw mut *args, &raw mut i);
            if stop == -1 {
                return null_mut();
            }
            if stop == 1 {
                break;
            }
        }
        log_debug!("{}: flags end at {} of {}", __func__, i, count);
        while i < count {
            let value = &*values.add(i as usize);

            log_debug!(
                "{}: {} = {} (type {})",
                __func__,
                i,
                _s(value.as_string().as_ptr().cast::<u8>()),
                value.type_name(),
            );

            let type_ = if let Some(cb) = (*parse).cb {
                let type_ = cb(&raw mut *args, args.count(), cause);
                if type_ == args_parse_type::ARGS_PARSE_INVALID {
                    return null_mut();
                }
                type_
            } else {
                args_parse_type::ARGS_PARSE_STRING
            };

            let number = args.count() + 1;
            match type_ {
                args_parse_type::ARGS_PARSE_INVALID => fatalx("unexpected argument type"),
                args_parse_type::ARGS_PARSE_STRING => {
                    if !matches!(value.kind(), ArgsKind::String(_)) {
                        *cause = format_nul!("argument {} must be \"string\"", number);
                        return null_mut();
                    }
                }
                args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING => (),
                args_parse_type::ARGS_PARSE_COMMANDS => {
                    if !matches!(value.kind(), ArgsKind::Commands(_)) {
                        *cause = format_nul!("argument {} must be {{ commands }}", number);
                        return null_mut();
                    }
                }
            }
            args.values.push(value.copy());
            i += 1;
        }

        if (*parse).lower != -1 && args.count() < (*parse).lower as u32 {
            *cause = format_nul!("too few arguments (need at least {})", (*parse).lower);
            return null_mut();
        }
        if (*parse).upper != -1 && args.count() > (*parse).upper as u32 {
            *cause = format_nul!("too many arguments (need at most {})", (*parse).upper);
            return null_mut();
        }
        Box::into_raw(args)
    }
}

unsafe fn args_copy_copy_value(from: &args_value, argc: i32, argv: *mut *mut u8) -> args_value {
    unsafe {
        match from.kind() {
            ArgsKind::None => args_value::default(),
            ArgsKind::String(s) => {
                let mut expanded = xstrdup(s.as_ptr().cast()).as_ptr();
                for i in 0..argc {
                    let s = cmd_template_replace(
                        expanded,
                        cstr_to_str_(*argv.add(i as usize)).as_deref(),
                        i + 1,
                    );
                    free_(expanded);
                    expanded = s;
                }
                let value = args_value::string(CStr::from_ptr(expanded.cast()).to_bytes());
                free_(expanded);
                value
            }
            ArgsKind::Commands(cmdlist) => {
                args_value::commands(cmd_list_copy(&**cmdlist, argc, argv))
            }
        }
    }
}

/// Copy an arguments set.
pub unsafe fn args_copy(args: *mut args, argc: i32, argv: *mut *mut u8) -> *mut args {
    let __func__ = "args_copy";
    unsafe {
        cmd_log_argv!(argc, argv, "{__func__}");

        let mut new_args = Box::new(args::default());
        for (&flag, entry) in &(*args).entries {
            if entry.values.is_empty() {
                for _ in 0..entry.count {
                    new_args.set(flag, None, 0);
                }
                continue;
            }
            for value in &entry.values {
                new_args.set(flag, Some(args_copy_copy_value(value, argc, argv)), 0);
            }
        }
        for value in &(*args).values {
            new_args
                .values
                .push(args_copy_copy_value(value, argc, argv));
        }

        Box::into_raw(new_args)
    }
}

/// Free arguments that `args_parse` or `args_copy` made.
pub unsafe fn args_free(args: *mut args) {
    // SAFETY: the caller gives a pointer from Box::into_raw that nobody frees again.
    drop(unsafe { Box::from_raw(args) });
}

pub unsafe fn args_to_vector(args: *const args, argc: *mut i32, argv: *mut *mut *mut u8) {
    unsafe {
        *argc = 0;
        *argv = null_mut();

        for value in &(*args).values {
            match value.kind() {
                ArgsKind::None => (),
                ArgsKind::String(s) => cmd_append_argv(argc, argv, s.as_ptr().cast()),
                ArgsKind::Commands(cmdlist) => {
                    let s = cmd_list_print(&**cmdlist, 0);
                    cmd_append_argv(argc, argv, s);
                    free_(s);
                }
            }
        }
    }
}

pub unsafe fn args_from_vector(argc: i32, argv: *const *mut u8) -> Vec<args_value> {
    unsafe {
        (0..argc as usize)
            .map(|i| args_value::string(CStr::from_ptr((*argv.add(i)).cast()).to_bytes()))
            .collect()
    }
}

// TODO change this to use &mut String
macro_rules! args_print_add {
   ($buf:expr, $len:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::arguments::args_print_add_($buf, $len, format_args!($fmt $(, $args)*))
    };
}
pub unsafe fn args_print_add_(buf: *mut *mut u8, len: *mut usize, fmt: std::fmt::Arguments) {
    unsafe {
        let s = CString::new(fmt.to_string()).unwrap();

        *len += s.as_bytes().len();
        *buf = xrealloc(*buf as *mut c_void, *len).cast().as_ptr();

        strlcat(*buf, s.as_ptr().cast(), *len);
    }
}

pub unsafe fn args_print_add_value(buf: *mut *mut u8, len: *mut usize, value: &args_value) {
    unsafe {
        if **buf != b'\0' {
            args_print_add!(buf, len, " ");
        }

        match value.kind() {
            ArgsKind::None => (),
            ArgsKind::Commands(cmdlist) => {
                let expanded = cmd_list_print(&**cmdlist, 0);
                args_print_add!(buf, len, "{{ {} }}", _s(expanded));
                free_(expanded);
            }
            ArgsKind::String(s) => {
                let expanded = args_escape(s.as_ptr().cast());
                args_print_add!(buf, len, "{}", _s(expanded));
                free_(expanded);
            }
        }
    }
}

pub unsafe fn args_print(args: *mut args) -> *mut u8 {
    unsafe {
        let mut last: Option<&args_entry> = None;

        let mut len: usize = 1;
        let mut buf: *mut u8 = xcalloc(1, len).cast().as_ptr();

        // Process the flags first.
        for (&flag, entry) in &(*args).entries {
            if entry.flags & ARGS_ENTRY_OPTIONAL_VALUE != 0 {
                continue;
            }
            if !entry.values.is_empty() {
                continue;
            }

            if *buf == b'\0' {
                args_print_add!(&raw mut buf, &raw mut len, "-");
            }
            for _ in 0..entry.count {
                args_print_add!(&raw mut buf, &raw mut len, "{}", flag as char);
            }
        }

        // Then the flags with arguments.
        for (&flag, entry) in &(*args).entries {
            if entry.flags & ARGS_ENTRY_OPTIONAL_VALUE != 0 {
                if *buf != b'\0' {
                    args_print_add!(&raw mut buf, &raw mut len, " -{}", flag as char);
                } else {
                    args_print_add!(&raw mut buf, &raw mut len, "-{}", flag as char,);
                }
                last = Some(entry);
                continue;
            }
            if entry.values.is_empty() {
                continue;
            }
            for value in &entry.values {
                if *buf != b'\0' {
                    args_print_add!(&raw mut buf, &raw mut len, " -{}", flag as char,);
                } else {
                    args_print_add!(&raw mut buf, &raw mut len, "-{}", flag as char,);
                }
                args_print_add_value(&raw mut buf, &raw mut len, value);
            }
            last = Some(entry);
        }
        if last.is_some_and(|entry| entry.flags & ARGS_ENTRY_OPTIONAL_VALUE != 0) {
            args_print_add!(&raw mut buf, &raw mut len, " --");
        }

        // And finally the argument vector.
        for value in &(*args).values {
            args_print_add_value(&raw mut buf, &raw mut len, value);
        }

        buf
    }
}

/// Escape an argument.
pub unsafe fn args_escape(s: *const u8) -> *mut u8 {
    unsafe {
        let dquoted: *const u8 = c!(" #';${}%");
        let squoted: *const u8 = c!(" \"");

        if *s == b'\0' {
            return format_nul!("''");
        }
        let quotes = if *s.add(libc::strcspn(s, dquoted)) != b'\0' {
            Some('"')
        } else if *s.add(libc::strcspn(s, squoted)) != b'\0' {
            Some('\'')
        } else {
            None
        };

        if *s != b' ' && *s.add(1) == b'\0' && (quotes.is_some() || *s == b'~') {
            let escaped: *mut u8 = format_nul!("\\{}", *s as char);
            return escaped;
        }

        let mut flags =
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL;
        if quotes == Some('"') {
            flags |= vis_flags::VIS_DQ;
        }
        let escaped: *mut u8 =
            xstrdup_bytes(&utf8_stravis(CStr::from_ptr(s.cast()).to_bytes(), flags)).as_ptr();

        let result = if quotes == Some('\'') {
            format_nul!("'{}'", _s(escaped))
        } else if quotes == Some('"') {
            if *escaped == b'~' {
                format_nul!("\"\\{}\"", _s(escaped))
            } else {
                format_nul!("\"{}\"", _s(escaped))
            }
        } else if *escaped == b'~' {
            format_nul!("\\{}", _s(escaped))
        } else {
            xstrdup(escaped).as_ptr()
        };
        free_(escaped);

        result
    }
}

/// Make a command now.
pub unsafe fn args_make_commands_now(
    self_: *mut cmd,
    item: *mut cmdq_item,
    idx: u32,
    expand: bool,
) -> *mut cmd_list {
    unsafe {
        let mut error = null_mut();
        let state = args_make_commands_prepare(self_, item, idx, null_mut(), false, expand);
        let cmdlist = args_make_commands(state, 0, null_mut(), &raw mut error);
        if cmdlist.is_null() {
            cmdq_error!(item, "{}", _s(error));
            free_(error);
        }
        args_make_commands_free(state);
        cmdlist
    }
}

/// Save bits to make a command later.
pub unsafe fn args_make_commands_prepare<'a>(
    self_: *mut cmd,
    item: *mut cmdq_item,
    idx: u32,
    default_command: *const u8,
    wait: bool,
    expand: bool,
) -> *mut args_command_state<'a> {
    let __func__ = "args_make_commands_prepare";
    unsafe {
        let args = cmd_get_args(self_);
        let target = cmdq_get_target(item);
        let tc = cmdq_get_target_client(item);

        let state = xcalloc1::<args_command_state>() as *mut args_command_state;

        let cmd = if let Some(value) = (*args).value(idx) {
            if let ArgsKind::Commands(cmdlist) = value.kind() {
                (*state).cmdlist = *cmdlist;
                (*(*state).cmdlist).references += 1;
                return state;
            }
            value.string_ptr()
        } else {
            if default_command.is_null() {
                fatalx("argument out of range");
            }
            default_command
        };

        if expand {
            (*state).cmd = format_single_from_target(item, cmd);
        } else {
            (*state).cmd = xstrdup(cmd).as_ptr();
        }
        log_debug!("{}: {}", __func__, _s((*state).cmd));

        if wait {
            (*state).pi.item = item;
        }
        let mut file = null();
        cmd_get_source(self_, &raw mut file, &(*state).pi.line);
        if !file.is_null() {
            (*state).pi.file = Some(cstr_to_str(file).into_owned().leak());
        }
        (*state).pi.c = tc;
        if !(*state).pi.c.is_null() {
            (*(*state).pi.c).references += 1;
        }
        cmd_find_copy_state(&raw mut (*state).pi.fs, target);

        state
    }
}

/// Return argument as command.
pub unsafe fn args_make_commands(
    state: *mut args_command_state,
    argc: i32,
    argv: *mut *mut u8,
    error: *mut *mut u8,
) -> *mut cmd_list {
    let __func__ = "args_make_commands";
    unsafe {
        if !(*state).cmdlist.is_null() {
            if argc == 0 {
                (*(*state).cmdlist).references += 1;
                return (*state).cmdlist;
            }
            return cmd_list_copy(&*(*state).cmdlist, argc, argv);
        }

        let mut cmd = xstrdup((*state).cmd).as_ptr();
        log_debug!("{}: {}", __func__, _s(cmd));
        cmd_log_argv!(argc, argv, "args_make_commands");
        for i in 0..argc {
            let new_cmd =
                cmd_template_replace(cmd, cstr_to_str_(*argv.add(i as usize)).as_deref(), i + 1);
            log_debug!(
                "{}: %%{} {}: {}",
                __func__,
                i + 1,
                _s(*argv.add(i as usize)),
                _s(new_cmd)
            );
            free_(cmd);
            cmd = new_cmd;
        }
        log_debug!("{}: {}", __func__, _s(cmd));

        let pr = cmd_parse_from_string(&cstr_to_str(cmd), Some(&(*state).pi));
        free_(cmd);

        match pr {
            Err(err) => {
                *error = err;
                null_mut()
            }
            Ok(cmdlist) => cmdlist,
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "this usage is okay, getting pointer to call free"
)]
/// Free commands state.
pub unsafe fn args_make_commands_free(state: *mut args_command_state) {
    unsafe {
        if !(*state).cmdlist.is_null() {
            cmd_list_free((*state).cmdlist);
        }
        if !(*state).pi.c.is_null() {
            server_client_unref((*state).pi.c);
        }
        free_((*state).pi.file.map_or_default(str::as_ptr).cast_mut()); // TODO casting away const
        free_((*state).cmd);
        free_(state);
    }
}

/// Get prepared command.
pub unsafe fn args_make_commands_get_command(state: *mut args_command_state) -> *mut u8 {
    unsafe {
        if !(*state).cmdlist.is_null() {
            let first = cmd_list_first((*state).cmdlist);
            if first.is_null() {
                return xstrdup_(c"").as_ptr();
            }
            return xstrdup__(cmd_get_entry(first).name);
        }
        let n = libc::strcspn((*state).cmd, c!(" ,"));
        format_nul!("{1:0$}", n, _s((*state).cmd))
    }
}

/// Convert an argument value to a number.
pub unsafe fn args_strtonum(
    args: *mut args,
    flag: u8,
    minval: i64,
    maxval: i64,
    cause: *mut *mut u8,
) -> i64 {
    unsafe {
        let Some(value) = (*args)
            .flag_values(flag)
            .last()
            .and_then(args_value::as_c_str)
        else {
            *cause = xstrdup_(c"missing").as_ptr();
            return 0;
        };

        match strtonum(value.as_ptr().cast(), minval, maxval) {
            Ok(ll) => {
                *cause = null_mut();
                ll
            }
            Err(errstr) => {
                *cause = xstrdup(errstr.as_ptr().cast()).as_ptr();
                0
            }
        }
    }
}

/// Convert an argument value to a number, and expand formats.
pub unsafe fn args_strtonum_and_expand(
    args: *mut args,
    flag: u8,
    minval: c_longlong,
    maxval: c_longlong,
    item: *mut cmdq_item,
    cause: *mut *mut u8,
) -> c_longlong {
    unsafe {
        let Some(value) = (*args)
            .flag_values(flag)
            .last()
            .and_then(args_value::as_c_str)
        else {
            *cause = xstrdup_(c"missing").as_ptr();
            return 0;
        };

        let formatted = format_single_from_target(item, value.as_ptr().cast());
        let tmp = strtonum(formatted, minval, maxval);
        free_(formatted);
        match tmp {
            Ok(ll) => {
                *cause = null_mut();
                ll
            }
            Err(errstr) => {
                *cause = xstrdup_(errstr).as_ptr();
                0
            }
        }
    }
}

/// Convert an argument to a number which may be a percentage.
pub unsafe fn args_percentage(
    args: *mut args,
    flag: u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    cause: *mut *mut u8,
) -> i64 {
    unsafe {
        let value = match args_percentage_value(&*args, flag) {
            Ok(value) => value,
            Err(reason) => {
                *cause = xstrdup_(reason).as_ptr();
                return 0;
            }
        };
        args_string_percentage(value.as_ptr().cast(), minval, maxval, curval, cause)
    }
}

/// The last value of a flag that is a number or a percentage, or why there is none.
fn args_percentage_value(args: &args, flag: u8) -> Result<&CStr, &'static CStr> {
    let entry = args.entries.get(&flag).ok_or(c"missing")?;
    Ok(entry.values.last().ok_or(c"empty")?.as_string())
}

/// Convert a string to a number which may be a percentage.
pub unsafe fn args_string_percentage(
    value: *const u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    cause: *mut *mut u8,
) -> i64 {
    unsafe {
        let mut ll: i64;
        let valuelen: usize = strlen(value);
        let copy;

        if valuelen == 0 {
            *cause = xstrdup_(c"empty").as_ptr();
            return 0;
        }
        if *value.add(valuelen - 1) == b'%' {
            copy = xstrdup(value).as_ptr();
            *copy.add(valuelen - 1) = b'\0';

            let tmp = strtonum(copy, 0, 1000);
            free_(copy);
            ll = match tmp {
                Ok(n) => n,
                Err(errstr) => {
                    *cause = xstrdup_(errstr).as_ptr();
                    return 0;
                }
            };
            ll = (curval * ll) / 100;
            if ll < minval {
                *cause = xstrdup_(c"too small").as_ptr();
                return 0;
            }
            if ll > maxval {
                *cause = xstrdup_(c"too large").as_ptr();
                return 0;
            }
        } else {
            ll = match strtonum(value, minval, maxval) {
                Ok(n) => n,
                Err(errstr) => {
                    *cause = xstrdup_(errstr).as_ptr();
                    return 0;
                }
            };
        }

        *cause = null_mut();
        ll
    }
}

/// Convert an argument to a number which may be a percentage, and expand formats.
pub unsafe fn args_percentage_and_expand(
    args: *mut args,
    flag: u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    item: *mut cmdq_item,
    cause: *mut *mut u8,
) -> i64 {
    unsafe {
        let value = match args_percentage_value(&*args, flag) {
            Ok(value) => value,
            Err(reason) => {
                *cause = xstrdup_(reason).as_ptr();
                return 0;
            }
        };
        args_string_percentage_and_expand(
            value.as_ptr().cast(),
            minval,
            maxval,
            curval,
            item,
            cause,
        )
    }
}

/// Convert a string to a number which may be a percentage, and expand formats.
pub unsafe fn args_string_percentage_and_expand(
    value: *const u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    item: *mut cmdq_item,
    cause: *mut *mut u8,
) -> i64 {
    unsafe {
        let valuelen = strlen(value);
        let mut ll: i64;
        let f: *mut u8;

        // C reads value[-1] for an empty value; here it is a number like any other (invalid).
        if valuelen != 0 && *value.add(valuelen - 1) == b'%' {
            let copy = xstrdup(value).as_ptr();
            *copy.add(valuelen - 1) = b'\0';

            f = format_single_from_target(item, copy);
            let tmp = strtonum(f, 0, 1000);
            free_(f);
            free_(copy);
            ll = match tmp {
                Ok(n) => n,
                Err(errstr) => {
                    *cause = xstrdup_(errstr).as_ptr();
                    return 0;
                }
            };
            ll = (curval * ll) / 100;
            if ll < minval {
                *cause = xstrdup_(c"too small").as_ptr();
                return 0;
            }
            if ll > maxval {
                *cause = xstrdup_(c"too large").as_ptr();
                return 0;
            }
        } else {
            f = format_single_from_target(item, value);
            let tmp = strtonum(f, minval, maxval);
            free_(f);
            ll = match tmp {
                Ok(n) => n,
                Err(errstr) => {
                    *cause = xstrdup_(errstr).as_ptr();
                    return 0;
                }
            };
        }

        *cause = null_mut();
        ll
    }
}
