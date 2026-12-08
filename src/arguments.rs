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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::{cell::OnceCell, collections::BTreeMap, rc::Rc};

use crate::*;

const ARGS_ENTRY_OPTIONAL_VALUE: c_int = 1;

/// What an argument value holds.
pub enum ArgsKind {
    None,
    String(CString),
    /// One reference of the list.
    Commands(Rc<cmd_list>),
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

impl args_value {
    /// A string value. A C string ends at the first NUL, so does the value.
    pub fn string(s: &[u8]) -> Self {
        let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        Self {
            kind: ArgsKind::String(CString::new(&s[..end]).unwrap_or_default()),
            cached: OnceCell::new(),
        }
    }

    /// A value of commands (one reference of the list).
    pub fn from_commands(cmdlist: Rc<cmd_list>) -> Self {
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
                // The text of the list has no NUL, as its commands are printed from C strings.
                CString::new(cmdlist.print(0)).unwrap_or_default()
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
            ArgsKind::Commands(cmdlist) => Self::from_commands(Rc::clone(cmdlist)),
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

    pub fn values(&self) -> &[args_value] {
        &self.values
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

/// What a command that runs another command later (if-shell, run-shell -C, command-prompt, ...)
/// keeps to make the commands: the list that an argument already is, or the text of the command
/// and where it comes from. The fields drop in the order of the C free: the list, the reference of
/// the client, the file name, the text.
pub struct args_command_state<'a> {
    cmdlist: Option<Rc<cmd_list>>,
    /// The reference of the client of the target.
    c: Option<Held<ClientId>>,
    file: Option<Vec<u8>>,
    cmd: Vec<u8>,
    /// The line and the flags of the input: each parse goes on from where the one before ended.
    line: u32,
    flags: cmd_parse_input_flags,
    item: Option<CmdqItemId>,
    fs: cmd_find_state,
    /// The users of the state still name its lifetime.
    _lifetime: std::marker::PhantomData<&'a ()>,
}

/// The pointer forms of the readers (adapters for the callers that hold `*mut args`).
pub unsafe fn args_count(args: *const args) -> u32 {
    // SAFETY: the caller gives a valid `args` pointer.
    unsafe { (*args).count() }
}

pub unsafe fn args_values(args: *mut args) -> *mut args_value {
    // SAFETY: the caller gives a valid `args` pointer.
    unsafe { (*args).values.as_mut_ptr() }
}

pub unsafe fn args_string(args: *mut args, idx: u32) -> *const u8 {
    // SAFETY: the caller gives a valid `args` pointer.
    unsafe { (*args).string(idx).map_or(null(), |s| s.as_ptr().cast()) }
}

// a better name for this might be args_count, but that name already exists
// so it would be confusing to use
pub unsafe fn args_has_count(args: *mut args, flag: u8) -> i32 {
    // SAFETY: the caller gives a valid `args` pointer.
    unsafe { (*args).has_count(flag) as i32 }
}

pub unsafe fn args_has(args: *mut args, flag: char) -> bool {
    debug_assert!(flag.is_ascii());

    // SAFETY: the caller gives a valid `args` pointer.
    unsafe { (*args).has(flag as u8) }
}

pub unsafe fn args_get(args: *mut args, flag: u8) -> *const u8 {
    // SAFETY: the caller gives a valid `args` pointer.
    unsafe {
        (*args)
            .flag_values(flag)
            .last()
            .map_or(null(), args_value::string_ptr)
    }
}

/// Why the arguments of a command do not parse.
pub enum ArgsError {
    /// The command shows its usage (`-?`, or a callback that refuses the arguments).
    Usage,
    /// The text of the cause.
    Cause(Vec<u8>),
}

fn args_cause(cause: String) -> ArgsError {
    ArgsError::Cause(cause.into_bytes())
}

/// Whether the flags go on after this word.
enum ArgsFlags {
    More,
    End,
}

/// The value of a flag: the rest of the word, or the next word.
fn args_parse_flag_argument(
    values: &[args_value],
    args: &mut args,
    i: &mut usize,
    string: &[u8],
    flag: u8,
    optional_argument: bool,
) -> Result<(), ArgsError> {
    let new = 'out: {
        if !string.is_empty() {
            break 'out args_value::string(string);
        }

        let argument = match values.get(*i) {
            None => None,
            Some(argument) => {
                if !matches!(argument.kind(), ArgsKind::String(_)) {
                    return Err(args_cause(format!(
                        "-{} argument must be a string",
                        flag as char
                    )));
                }
                Some(argument)
            }
        };

        let Some(argument) = argument else {
            if optional_argument {
                log_debug!("{}: -{} (optional)", "args_parse_flag_argument", flag);
                args.set(flag, None, ARGS_ENTRY_OPTIONAL_VALUE);
                return Ok(()); /* either - or end */
            }
            return Err(args_cause(format!("-{} expects an argument", flag as char)));
        };

        // A word that looks like another flag (- then - or a letter) is not the value.
        if optional_argument
            && let Some([b'-', next, ..]) = argument.as_bytes()
            && (*next == b'-' || next.is_ascii_alphabetic())
        {
            log_debug!("{}: -{} (optional)", "args_parse_flag_argument", flag);
            args.set(flag, None, ARGS_ENTRY_OPTIONAL_VALUE);
            return Ok(());
        }
        *i += 1;
        argument.copy()
    };
    log_debug!(
        "{}: -{} = {}",
        "args_parse_flag_argument",
        flag,
        _b(new.as_string().to_bytes())
    );
    args.set(flag, Some(new), 0);
    Ok(())
}

/// The flags of one word.
fn args_parse_flags(
    parse: &args_parse,
    values: &[args_value],
    args: &mut args,
    i: &mut usize,
) -> Result<ArgsFlags, ArgsError> {
    let __func__ = "args_parse_flags";
    let Some(value) = values.get(*i).and_then(args_value::as_c_str) else {
        return Ok(ArgsFlags::End);
    };
    log_debug!("{}: next {}", __func__, _b(value.to_bytes()));
    let [b'-', rest @ ..] = value.to_bytes() else {
        return Ok(ArgsFlags::End);
    };
    if rest.is_empty() {
        return Ok(ArgsFlags::End);
    }
    *i += 1;
    if rest == b"-" {
        return Ok(ArgsFlags::End);
    }

    let template = parse.template.as_bytes();
    for (n, &flag) in rest.iter().enumerate() {
        if flag == b'?' {
            return Err(ArgsError::Usage);
        }
        if !flag.is_ascii_alphanumeric() {
            return Err(ArgsError::Cause([b"invalid flag -", &[flag][..]].concat()));
        }

        let Some(found) = template.iter().position(|&ch| ch == flag) else {
            return Err(args_cause(format!("unknown flag -{}", flag as char)));
        };
        if template.get(found + 1) != Some(&b':') {
            log_debug!("{}: -{}", __func__, flag as char);
            args.set(flag, None, 0);
            continue;
        }
        let optional_argument = template.get(found + 2) == Some(&b':');
        args_parse_flag_argument(values, args, i, &rest[n + 1..], flag, optional_argument)?;
        return Ok(ArgsFlags::More);
    }
    Ok(ArgsFlags::More)
}

/// Parse arguments into a new argument set. The first value is the name of the command.
pub fn args_parse(parse: &args_parse, values: &[args_value]) -> Result<args, ArgsError> {
    let __func__ = "args_parse";
    let mut args = args::default();
    if values.is_empty() {
        return Ok(args);
    }

    let mut i = 1;
    while i < values.len() {
        if let ArgsFlags::End = args_parse_flags(parse, values, &mut args, &mut i)? {
            break;
        }
    }
    log_debug!("{}: flags end at {} of {}", __func__, i, values.len());
    for (i, value) in values.iter().enumerate().skip(i) {
        log_debug!(
            "{}: {} = {} (type {})",
            __func__,
            i,
            _b(value.as_string().to_bytes()),
            value.type_name(),
        );

        let type_ = match parse.cb {
            Some(cb) => cb(&args, args.count()),
            None => args_parse_type::ARGS_PARSE_STRING,
        };

        let number = args.count() + 1;
        match type_ {
            args_parse_type::ARGS_PARSE_INVALID => return Err(ArgsError::Usage),
            args_parse_type::ARGS_PARSE_STRING => {
                if !matches!(value.kind(), ArgsKind::String(_)) {
                    return Err(args_cause(format!("argument {number} must be \"string\"")));
                }
            }
            args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING => (),
            args_parse_type::ARGS_PARSE_COMMANDS => {
                if !matches!(value.kind(), ArgsKind::Commands(_)) {
                    return Err(args_cause(format!(
                        "argument {number} must be {{ commands }}"
                    )));
                }
            }
        }
        args.values.push(value.copy());
    }

    if parse.lower != -1 && args.count() < parse.lower as u32 {
        return Err(args_cause(format!(
            "too few arguments (need at least {})",
            parse.lower
        )));
    }
    if parse.upper != -1 && args.count() > parse.upper as u32 {
        return Err(args_cause(format!(
            "too many arguments (need at most {})",
            parse.upper
        )));
    }
    Ok(args)
}

/// Move the arguments to the heap (adapter for the callers that keep `*mut args`: the copy mode).
/// Free them with `args_free`.
pub fn args_into_raw(args: args) -> *mut args {
    Box::into_raw(Box::new(args))
}

unsafe fn args_copy_copy_value(from: &args_value, argc: i32, argv: *mut *mut u8) -> args_value {
    // SAFETY: the caller gives `argc` valid C strings in `argv`.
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
                args_value::from_commands(Rc::new(cmd_list_copy(cmdlist, argc, argv)))
            }
        }
    }
}

impl args {
    /// Copy the arguments, and put the strings of `argv` in place of %1, %2 and so on.
    ///
    /// # Safety
    ///
    /// `argv` has `argc` valid C strings.
    pub unsafe fn copy(&self, argc: i32, argv: *mut *mut u8) -> args {
        let __func__ = "args_copy";
        // SAFETY: as the caller says.
        unsafe {
            cmd_log_argv!(argc, argv, "{__func__}");

            let mut new_args = args::default();
            for (&flag, entry) in &self.entries {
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
            for value in &self.values {
                new_args
                    .values
                    .push(args_copy_copy_value(value, argc, argv));
            }

            new_args
        }
    }
}

/// Free arguments that `args_into_raw` made.
pub unsafe fn args_free(args: *mut args) {
    // SAFETY: the caller gives a pointer from Box::into_raw that nobody frees again.
    drop(unsafe { Box::from_raw(args) });
}

pub unsafe fn args_to_vector(args: *const args, argc: *mut i32, argv: *mut *mut *mut u8) {
    // SAFETY: the caller gives a valid `args` and valid `argc` and `argv` out pointers.
    unsafe {
        *argc = 0;
        *argv = null_mut();

        for s in (*args).to_vector() {
            cmd_append_argv(argc, argv, s.as_ptr().cast());
        }
    }
}

pub unsafe fn args_from_vector(argc: i32, argv: *const *mut u8) -> Vec<args_value> {
    // SAFETY: the caller gives `argc` valid C strings in `argv`.
    unsafe {
        (0..argc as usize)
            .map(|i| args_value::string(CStr::from_ptr((*argv.add(i)).cast()).to_bytes()))
            .collect()
    }
}

/// Add text that C prints with `%s`: bytes that are not UTF-8 give the text that `_s` gives.
fn args_print_add_text(buf: &mut Vec<u8>, text: &[u8]) {
    if std::str::from_utf8(text).is_ok() {
        buf.extend_from_slice(text);
    } else {
        buf.extend_from_slice(b"%s-invalid-utf8");
    }
}

/// Add " -X" (or "-X" at the start) for a flag.
fn args_print_add_flag(buf: &mut Vec<u8>, flag: u8, with_dash: bool) {
    if with_dash {
        if !buf.is_empty() {
            buf.push(b' ');
        }
        buf.push(b'-');
    }
    buf.extend_from_slice(char::from(flag).encode_utf8(&mut [0; 4]).as_bytes());
}

fn args_print_add_value(buf: &mut Vec<u8>, value: &args_value) {
    if !buf.is_empty() {
        buf.push(b' ');
    }

    match value.kind() {
        ArgsKind::None => (),
        ArgsKind::Commands(_) => {
            buf.extend_from_slice(b"{ ");
            args_print_add_text(buf, value.as_string().to_bytes());
            buf.extend_from_slice(b" }");
        }
        ArgsKind::String(s) => args_print_add_text(buf, &args_escape_bytes(s.to_bytes())),
    }
}

impl args {
    /// The text of the arguments, as the command is printed: the flags without a value, then the
    /// flags with values, then the arguments.
    pub fn print(&self) -> Vec<u8> {
        let mut last: Option<&args_entry> = None;
        let mut buf = Vec::new();

        // Process the flags first.
        for (&flag, entry) in &self.entries {
            if entry.flags & ARGS_ENTRY_OPTIONAL_VALUE != 0 {
                continue;
            }
            if !entry.values.is_empty() {
                continue;
            }

            if buf.is_empty() {
                buf.push(b'-');
            }
            for _ in 0..entry.count {
                args_print_add_flag(&mut buf, flag, false);
            }
        }

        // Then the flags with arguments.
        for (&flag, entry) in &self.entries {
            if entry.flags & ARGS_ENTRY_OPTIONAL_VALUE != 0 {
                args_print_add_flag(&mut buf, flag, true);
                last = Some(entry);
                continue;
            }
            if entry.values.is_empty() {
                continue;
            }
            for value in &entry.values {
                args_print_add_flag(&mut buf, flag, true);
                args_print_add_value(&mut buf, value);
            }
            last = Some(entry);
        }
        if last.is_some_and(|entry| entry.flags & ARGS_ENTRY_OPTIONAL_VALUE != 0) {
            buf.extend_from_slice(b" --");
        }

        // And finally the argument vector.
        for value in &self.values {
            args_print_add_value(&mut buf, value);
        }

        buf
    }
}

/// Escape an argument. A C string ends at the first NUL, and so does the argument.
pub fn args_escape_bytes(s: &[u8]) -> Vec<u8> {
    let s = &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())];
    let Some(&first) = s.first() else {
        return b"''".to_vec();
    };
    let quotes = if s.iter().any(|b| b" #';${}%".contains(b)) {
        Some('"')
    } else if s.iter().any(|b| b" \"".contains(b)) {
        Some('\'')
    } else {
        None
    };

    if first != b' ' && s.len() == 1 && (quotes.is_some() || first == b'~') {
        return vec![b'\\', first];
    }

    let mut flags =
        vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL;
    if quotes == Some('"') {
        flags |= vis_flags::VIS_DQ;
    }
    let escaped = utf8_stravis(s, flags);
    let tilde = escaped.first() == Some(&b'~');

    match quotes {
        Some('\'') => format!("'{}'", _b(&escaped)).into_bytes(),
        Some(_) if tilde => format!("\"\\{}\"", _b(&escaped)).into_bytes(),
        Some(_) => format!("\"{}\"", _b(&escaped)).into_bytes(),
        None if tilde => format!("\\{}", _b(&escaped)).into_bytes(),
        None => escaped,
    }
}

/// Escape an argument (adapter for the callers that hold C strings).
pub unsafe fn args_escape(s: *const u8) -> *mut u8 {
    // SAFETY: the caller gives a valid C string.
    unsafe { xstrdup_bytes(&args_escape_bytes(CStr::from_ptr(s.cast()).to_bytes())).as_ptr() }
}

/// Make a command now (adapter for the callers that hold raw pointers; see
/// `args_command_state::make_now`). The list has one reference that the caller gives back with
/// `cmd_list_free`, and the pointer is null after an error.
pub unsafe fn args_make_commands_now(
    self_: *mut cmd,
    item: *mut cmdq_item,
    idx: u32,
    expand: bool,
) -> *mut cmd_list {
    // SAFETY: the caller gives a valid command and a valid queue item.
    let (self_, item) = unsafe { (&*self_, cmdq_item_id_of(item)) };
    match args_command_state::make_now(self_, item, idx, expand) {
        Some(cmdlist) => Rc::into_raw(cmdlist).cast_mut(),
        None => null_mut(),
    }
}

/// Save bits to make a command later (adapter for the callers that hold raw pointers; see
/// `args_command_state::new`). The state is freed with `args_make_commands_free`.
pub unsafe fn args_make_commands_prepare<'a>(
    self_: *mut cmd,
    item: *mut cmdq_item,
    idx: u32,
    default_command: *const u8,
    wait: bool,
    expand: bool,
) -> *mut args_command_state<'a> {
    // SAFETY: the caller gives a valid command, a valid queue item and a C string or null.
    let (self_, item, default_command) =
        unsafe { (&*self_, cmdq_item_id_of(item), cstr_bytes(default_command)) };
    Box::into_raw(Box::new(args_command_state::new(
        self_,
        item,
        idx,
        default_command,
        wait,
        expand,
    )))
}

impl args_command_state<'_> {
    /// Save bits to make a command later: the argument `idx` of the command (a list of commands
    /// is kept as it is, and a text is expanded for the target of the item if `expand` is set),
    /// or `default_command` if the command has no such argument. If `wait` is set the state
    /// names the item, so the commands that it makes are queued after it. The state holds a
    /// reference of the target client.
    pub fn new(
        self_: &cmd,
        item: CmdqItemId,
        idx: u32,
        default_command: Option<&[u8]>,
        wait: bool,
        expand: bool,
    ) -> Self {
        let __func__ = "args_make_commands_prepare";
        let target = cmdq_get_target_id(item);
        let tc = cmdq_get_target_client_id(item);

        let mut state = args_command_state {
            cmdlist: None,
            c: None,
            file: None,
            cmd: Vec::new(),
            line: 0,
            flags: cmd_parse_input_flags::empty(),
            item: None,
            fs: cmd_find_state::default(),
            _lifetime: std::marker::PhantomData,
        };

        let cmd = if let Some(value) = self_.args.value(idx) {
            if let ArgsKind::Commands(cmdlist) = value.kind() {
                state.cmdlist = Some(Rc::clone(cmdlist));
                return state;
            }
            value.as_bytes().unwrap_or_default()
        } else {
            let Some(default_command) = default_command else {
                fatalx("argument out of range");
            };
            default_command
        };

        state.cmd = if expand {
            format_single_from_target_bytes(item, cmd)
        } else {
            cmd.to_vec()
        };
        log_debug!("{}: {}", __func__, _b(&state.cmd));

        if wait {
            state.item = Some(item);
        }
        let (file, line) = self_.source();
        state.line = line;
        state.file = file.map(<[u8]>::to_vec);
        state.c = tc.map(|tc| Held::new(tc, "args_make_commands_prepare"));
        state.fs.copy_from(&target);
        state
    }

    /// Make the commands of an argument now, or show why not as an error of the item and give
    /// `None`.
    pub fn make_now(self_: &cmd, item: CmdqItemId, idx: u32, expand: bool) -> Option<Rc<cmd_list>> {
        let mut state = Self::new(self_, item, idx, None, false, expand);
        match state.make_commands(&[]) {
            Ok(cmdlist) => Some(cmdlist),
            Err(error) => {
                cmdq_error_bytes_id(item, &error);
                None
            }
        }
    }

    /// The commands to run, with the replies of the user in the place of `%1`, `%2`, and so on.
    /// A list that the command already has is shared (or copied, when there are replies). A text
    /// is parsed on each call, from the line and with the flags where the last call ended.
    pub fn make_commands(&mut self, argv: &[&[u8]]) -> Result<Rc<cmd_list>, Vec<u8>> {
        let __func__ = "args_make_commands";

        if let Some(cmdlist) = &self.cmdlist {
            if argv.is_empty() {
                return Ok(Rc::clone(cmdlist));
            }
            let strings: Vec<CString> = argv
                .iter()
                .map(|arg| CString::new(until_nul(arg)).unwrap_or_default())
                .collect();
            let mut pointers: Vec<*mut u8> = strings
                .iter()
                .map(|string| string.as_ptr().cast_mut().cast())
                .collect();
            // SAFETY: `pointers` has the C strings of `strings`, which live until the end of the
            // call, and the copy only reads them.
            let copy =
                unsafe { cmd_list_copy(cmdlist, pointers.len() as c_int, pointers.as_mut_ptr()) };
            return Ok(Rc::new(copy));
        }

        let mut cmd = self.cmd.clone();
        log_debug!("{}: {}", __func__, _b(&cmd));
        argv_log(__func__, argv);
        for (i, arg) in argv.iter().enumerate() {
            let new_cmd = template_replace(&cmd, Some(arg), i as c_int + 1);
            log_debug!("{}: %%{} {}: {}", __func__, i + 1, _b(arg), _b(&new_cmd));
            cmd = new_cmd;
        }
        log_debug!("{}: {}", __func__, _b(&cmd));

        let pi = cmd_parse_input {
            flags: std::cell::Cell::new(self.flags),
            file: self.file.as_deref(),
            line: std::cell::Cell::new(self.line),
            item: self.item,
            c: self.c.as_ref().map(Held::id),
            fs: self.fs,
        };
        let result = cmd_parse_bytes(&cmd, Some(&pi));
        self.flags = pi.flags.get();
        self.line = pi.line.get();
        result
    }

    /// The word that shows what the command is: the name of the first command of a list, or the
    /// text up to the first space or comma.
    pub fn command_name(&self) -> Vec<u8> {
        if let Some(cmdlist) = &self.cmdlist {
            return cmdlist
                .cmds
                .first()
                .map_or_else(Vec::new, |first| first.entry.name.as_bytes().to_vec());
        }
        let n = self
            .cmd
            .iter()
            .position(|b| matches!(b, b' ' | b','))
            .unwrap_or(self.cmd.len());
        format!("{1:0$}", n, _b(&self.cmd)).into_bytes()
    }
}

/// Return argument as command (adapter for the callers that hold raw pointers; see
/// `args_command_state::make_commands`). The list has one reference that the caller gives back
/// with `cmd_list_free`, and the error is a C string that the caller frees.
///
/// # Safety
///
/// `state` is a state from `args_make_commands_prepare` that is not freed. `argv` has `argc` valid
/// C strings. `error` is a valid pointer.
pub unsafe fn args_make_commands(
    state: *mut args_command_state,
    argc: i32,
    argv: *mut *mut u8,
    error: *mut *mut u8,
) -> *mut cmd_list {
    // SAFETY: the caller gives `argc` valid C strings.
    let argv: Vec<&[u8]> = (0..argc.max(0) as usize)
        .map(|i| unsafe { cstr_bytes(*argv.add(i)) }.unwrap_or_default())
        .collect();
    // SAFETY: the caller gives a state that is not freed.
    match unsafe { &mut *state }.make_commands(&argv) {
        Ok(cmdlist) => Rc::into_raw(cmdlist).cast_mut(),
        Err(err) => {
            // SAFETY: the caller gives a valid `error`.
            unsafe { *error = xstrdup_bytes(&err).as_ptr() };
            null_mut()
        }
    }
}

/// Free commands state (adapter for the callers that hold raw pointers).
///
/// # Safety
///
/// `state` is a state from `args_make_commands_prepare`, and nothing uses it after this.
pub unsafe fn args_make_commands_free(state: *mut args_command_state) {
    // SAFETY: the caller gives a state from `args_make_commands_prepare` (a `Box`), freed once.
    drop(unsafe { Box::from_raw(state) });
}

/// Get prepared command (adapter for the callers that hold raw pointers). The text is a C string
/// that the caller frees.
///
/// # Safety
///
/// `state` is a state from `args_make_commands_prepare` that is not freed.
pub unsafe fn args_make_commands_get_command(state: *mut args_command_state) -> *mut u8 {
    // SAFETY: the caller gives a state that is not freed.
    xstrdup_bytes(&unsafe { &*state }.command_name()).as_ptr()
}

/// The number in a text, or why it is not one ("invalid", "too small" or "too large").
fn args_text_to_num(text: &[u8], minval: i64, maxval: i64) -> Result<i64, &'static CStr> {
    strtonum_(
        std::str::from_utf8(text).map_err(|_| c"invalid")?,
        minval,
        maxval,
    )
}

/// A percentage of `curval` (`ll` percent), when it is in the range.
fn args_percent_of(ll: i64, minval: i64, maxval: i64, curval: i64) -> Result<i64, &'static CStr> {
    let ll = (curval * ll) / 100;
    if ll < minval {
        return Err(c"too small");
    }
    if ll > maxval {
        return Err(c"too large");
    }
    Ok(ll)
}

/// Give the number to the caller, or the cause (a C string for the caller to free).
unsafe fn args_result(result: Result<i64, &'static CStr>, cause: *mut *mut u8) -> i64 {
    // SAFETY: the caller gives a valid `cause` out pointer.
    unsafe {
        match result {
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

/// The text of a format for the target of the item.
unsafe fn args_expand(item: *mut cmdq_item, text: &[u8]) -> Vec<u8> {
    // SAFETY: the caller gives a valid queue item; `formatted` is a C string that is freed here.
    unsafe {
        let text = CString::new(text).unwrap_or_default();
        let formatted = format_single_from_target(item, text.as_ptr().cast());
        let out = CStr::from_ptr(formatted.cast()).to_bytes().to_vec();
        free_(formatted);
        out
    }
}

impl args {
    /// The last value of the flag as a number.
    pub fn strtonum(&self, flag: u8, minval: i64, maxval: i64) -> Result<i64, &'static CStr> {
        let value = self.flag_values(flag).last().and_then(args_value::as_bytes);
        args_text_to_num(value.ok_or(c"missing")?, minval, maxval)
    }

    /// The last value of the flag as a number or a percentage.
    pub fn percentage(
        &self,
        flag: u8,
        minval: i64,
        maxval: i64,
        curval: i64,
    ) -> Result<i64, &'static CStr> {
        args_string_percentage_bytes(self.percentage_value(flag)?, minval, maxval, curval)
    }

    /// The last value of the flag as a number, after the formats in it are expanded for the target
    /// of the item.
    pub fn strtonum_expand(
        &self,
        item: CmdqItemId,
        flag: u8,
        minval: i64,
        maxval: i64,
    ) -> Result<i64, &'static CStr> {
        let value = self.flag_values(flag).last().and_then(args_value::as_bytes);
        let value = value.ok_or(c"missing")?;
        args_text_to_num(
            &format_single_from_target_bytes(item, value),
            minval,
            maxval,
        )
    }

    /// The last value of the flag as a number or a percentage, after the formats in it are
    /// expanded for the target of the item.
    pub fn percentage_expand(
        &self,
        item: CmdqItemId,
        flag: u8,
        minval: i64,
        maxval: i64,
        curval: i64,
    ) -> Result<i64, &'static CStr> {
        let value = self.percentage_value(flag)?;
        args_percentage_expanded(value, minval, maxval, curval, |text| {
            format_single_from_target_bytes(item, text)
        })
    }

    /// The last value of a flag that is a number or a percentage, or why there is none.
    fn percentage_value(&self, flag: u8) -> Result<&[u8], &'static CStr> {
        let entry = self.entries.get(&flag).ok_or(c"missing")?;
        Ok(entry.values.last().ok_or(c"empty")?.as_string().to_bytes())
    }

    /// The arguments as an argument vector: the commands are printed, a value of none is left out.
    pub fn to_vector(&self) -> Vec<&CStr> {
        self.values
            .iter()
            .filter(|value| !matches!(value.kind(), ArgsKind::None))
            .map(args_value::as_string)
            .collect()
    }
}

/// A text as a number which may be a percentage.
pub fn args_string_percentage_bytes(
    value: &[u8],
    minval: i64,
    maxval: i64,
    curval: i64,
) -> Result<i64, &'static CStr> {
    if value.is_empty() {
        return Err(c"empty");
    }
    match value {
        [number @ .., b'%'] => {
            args_percent_of(args_text_to_num(number, 0, 1000)?, minval, maxval, curval)
        }
        _ => args_text_to_num(value, minval, maxval),
    }
}

/// Convert an argument value to a number (adapter: the cause is a C string for the caller to free).
pub unsafe fn args_strtonum(
    args: *mut args,
    flag: u8,
    minval: i64,
    maxval: i64,
    cause: *mut *mut u8,
) -> i64 {
    // SAFETY: the caller gives a valid `args` and a valid `cause` out pointer.
    unsafe { args_result((*args).strtonum(flag, minval, maxval), cause) }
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
    // SAFETY: the caller gives a valid `args`, a valid item and a valid `cause` out pointer.
    unsafe {
        let Some(value) = (*args)
            .flag_values(flag)
            .last()
            .and_then(args_value::as_bytes)
        else {
            return args_result(Err(c"missing"), cause);
        };

        args_result(
            args_text_to_num(&args_expand(item, value), minval, maxval),
            cause,
        )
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
    // SAFETY: the caller gives a valid `args` and a valid `cause` out pointer.
    unsafe { args_result((*args).percentage(flag, minval, maxval, curval), cause) }
}

/// Convert a string to a number which may be a percentage.
pub unsafe fn args_string_percentage(
    value: *const u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    cause: *mut *mut u8,
) -> i64 {
    // SAFETY: the caller gives a valid C string and a valid `cause` out pointer.
    unsafe {
        let value = CStr::from_ptr(value.cast()).to_bytes();
        args_result(
            args_string_percentage_bytes(value, minval, maxval, curval),
            cause,
        )
    }
}

/// A text as a number which may be a percentage, after `expand` has expanded the text (the number
/// before the percent sign).
fn args_percentage_expanded(
    value: &[u8],
    minval: i64,
    maxval: i64,
    curval: i64,
    expand: impl Fn(&[u8]) -> Vec<u8>,
) -> Result<i64, &'static CStr> {
    // C reads value[-1] for an empty value; here it is a number like any other (invalid).
    match value {
        [number @ .., b'%'] => args_text_to_num(&expand(number), 0, 1000)
            .and_then(|ll| args_percent_of(ll, minval, maxval, curval)),
        _ => args_text_to_num(&expand(value), minval, maxval),
    }
}
