// Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use std::cell::RefCell;
use std::io::Read as _;
use std::rc::Rc;

use crate::*;

#[expect(unused_imports)]
#[allow(clippy::all)]
#[allow(clippy::pedantic)]
#[allow(clippy::restriction)]
mod lalrpop {
    use lalrpop_util::lalrpop_mod;
    lalrpop_mod!(pub(crate) cmd_parse);
}
use lalrpop::cmd_parse;

fn yyparse(ps: &RefCell<cmd_parse_state>) -> Result<cmd_parse_commands, ()> {
    let parser = cmd_parse::LinesParser::new();

    let lexer = lexer::Lexer::new(ps);

    match parser.parse(ps, lexer) {
        Ok(cmds) => Ok(cmds),
        Err(parse_err) => {
            log_debug!("parsing error {parse_err:?}");
            // C: yacc calls yyerror("syntax error"); the first error wins.
            yyerror_(&mut ps.borrow_mut(), format_args!("syntax error"));
            Err(())
        }
    }
}

/// The value of an %elif (and of the %elif that follow it): whether it is taken and its commands.
pub struct yystype_elif {
    flag: bool,
    commands: cmd_parse_commands,
}

/// An argument of a command.
pub enum cmd_parse_argument {
    /// A string (it has no NUL).
    String(Vec<u8>),
    /// Commands in { }.
    Commands(cmd_parse_commands),
    /// A list that is parsed already (it holds one reference).
    ParsedCommands(Rc<cmd_list>),
}

pub struct cmd_parse_command {
    pub line: u32,
    pub arguments: Vec<cmd_parse_argument>,
}
pub type cmd_parse_commands = Vec<cmd_parse_command>;

#[derive(Default)]
pub struct cmd_parse_state<'a> {
    pub f: Option<&'a mut std::io::BufReader<std::fs::File>>,
    /// The byte (or the end of the input) that was read back, for a file.
    pub unget_buf: Option<Option<u8>>,

    pub buf: Option<&'a [u8]>,
    pub off: usize,

    pub condition: bool,
    pub eol: bool,
    pub eof: bool,
    pub input: Option<&'a cmd_parse_input<'a>>,
    pub escapes: u32,

    /// The text of the first error.
    pub error: Option<Vec<u8>>,

    /// The flag of each %if that is open: the last one is the one that the commands are in.
    pub scopes: Vec<bool>,
}

impl cmd_parse_state<'_> {
    /// True if the commands here are taken: no %if is open, or the one that is open is true.
    pub fn scope_true(&self) -> bool {
        self.scopes.last().is_none_or(|flag| *flag)
    }

    /// True if every %if that is open is true.
    pub fn scopes_true(&self) -> bool {
        self.scopes.iter().all(|flag| *flag)
    }

    /// The line of the input.
    pub fn line(&self) -> u32 {
        self.input.map_or(0, |pi| pi.line.get())
    }

    /// Go on to the next line of the input.
    pub fn next_line(&self) {
        if let Some(pi) = self.input {
            pi.next_line();
        }
    }
}

/// The text of an error: the file and the line of the input, and the cause.
pub fn cmd_parse_get_error(file: Option<&[u8]>, line: u32, error: &[u8]) -> Vec<u8> {
    match file {
        None => error.to_vec(),
        Some(file) => [file, b":", line.to_string().as_bytes(), b": ", error].concat(),
    }
}

pub fn cmd_parse_print_commands(pi: &cmd_parse_input, cmdlist: &cmd_list) {
    let Some(item) = pi.item else {
        return;
    };
    if !pi.has_flags(cmd_parse_input_flags::CMD_PARSE_VERBOSE) {
        return;
    }

    let s = cmdlist.print(0);

    // The item is gone if its command ended while a string of it is parsed later.
    let item = cmdq_item_ptr(item);
    if item.is_null() {
        return;
    }
    // SAFETY: the item is in the queue table, so the pointer is valid.
    unsafe {
        if let Some(file) = pi.file {
            cmdq_print!(item, "{}:{}: {}", _b(file), pi.line.get(), _b(&s));
        } else {
            cmdq_print!(item, "{}: {}", pi.line.get(), _b(&s));
        }
    }
}

/// The text that the grammar needs from the format of an %if or %elif: expand it for the client
/// and the target of the input, as C does.
pub fn cmd_parse_expand_format(ps: &RefCell<cmd_parse_state>, fmt: &[u8]) -> Vec<u8> {
    // The state is not borrowed while the format runs.
    let Some(pi) = ps.borrow().input else {
        return Vec::new();
    };

    let fs = if pi.fs.is_valid() {
        pi.fs
    } else {
        // SAFETY: the pointer is null or the one of a client entry that is in the table.
        unsafe {
            cmd_find_state::from_client(
                pi.c.map_or(null_mut(), client_ptr_any),
                cmd_find_flags::empty(),
            )
        }
        .unwrap_or_default()
    };
    let mut ft = FormatTree::new(pi.c, pi.item, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
    ft.defaults(pi.c, fs.s, fs.wl, fs.wp);
    ft.expand(fmt)
}

/// Is the expanded format of an %if true? An empty text and "0" are false.
pub fn cmd_parse_format_true(s: &[u8]) -> bool {
    let s = until_nul(s);
    !s.is_empty() && s != b"0"
}

/// Parse the input of the state. The error is its text.
pub fn cmd_parse_run_parser(ps: &RefCell<cmd_parse_state>) -> Result<cmd_parse_commands, Vec<u8>> {
    yyparse(ps).map_err(|()| ps.borrow_mut().error.take().unwrap_or_default())
}

pub fn cmd_parse_do_file<'a>(
    f: &'a mut std::io::BufReader<std::fs::File>,
    pi: &'a cmd_parse_input<'a>,
) -> Result<cmd_parse_commands, Vec<u8>> {
    let ps = RefCell::new(cmd_parse_state {
        input: Some(pi),
        f: Some(f),
        ..Default::default()
    });
    cmd_parse_run_parser(&ps)
}

pub fn cmd_parse_do_buffer<'a>(
    buf: &'a [u8],
    pi: &'a cmd_parse_input<'a>,
) -> Result<cmd_parse_commands, Vec<u8>> {
    let ps = RefCell::new(cmd_parse_state {
        input: Some(pi),
        buf: Some(buf),
        ..Default::default()
    });
    cmd_parse_run_parser(&ps)
}

pub fn cmd_parse_log_commands(cmds: &[cmd_parse_command], prefix: &str) {
    for (i, cmd) in cmds.iter().enumerate() {
        for (j, arg) in cmd.arguments.iter().enumerate() {
            match arg {
                cmd_parse_argument::String(string) => {
                    log_debug!("{} {}:{}: {}", prefix, i, j, _b(string));
                }
                cmd_parse_argument::Commands(commands) => {
                    cmd_parse_log_commands(commands, &format!("{prefix} {i}:{j}"));
                }
                cmd_parse_argument::ParsedCommands(cmdlist) => {
                    let s = cmdlist.print(0);
                    log_debug!("{} {}:{}: {}", prefix, i, j, _b(&s));
                }
            }
        }
    }
}

/// Make the commands of the alias that the command names. None if the command is not an alias
/// (or aliases are not expanded): the caller builds the command itself.
pub fn cmd_parse_expand_alias<'a>(
    cmd: &mut cmd_parse_command,
    pi: &'a cmd_parse_input<'a>,
) -> Option<Result<cmd_list, Vec<u8>>> {
    let __func__ = "cmd_parse_expand_alias";
    if pi.has_flags(cmd_parse_input_flags::CMD_PARSE_NOALIAS) {
        return None;
    }

    let Some(cmd_parse_argument::String(name)) = cmd.arguments.first() else {
        return Some(Ok(cmd_list_new()));
    };

    let alias = cmd_get_alias(name)?;
    log_debug!(
        "{}: {} alias {} = {}",
        __func__,
        pi.line.get(),
        _b(name),
        _b(&alias)
    );

    let mut cmds = match cmd_parse_do_buffer(&alias, pi) {
        Ok(cmds) => cmds,
        Err(cause) => return Some(Err(cause)),
    };

    let Some(last) = cmds.last_mut() else {
        return Some(Ok(cmd_list_new()));
    };

    // The arguments after the name of the alias go to the last command of the alias.
    last.arguments
        .extend(std::mem::take(&mut cmd.arguments).into_iter().skip(1));
    cmd_parse_log_commands(&cmds, __func__);

    pi.add_flags(cmd_parse_input_flags::CMD_PARSE_NOALIAS);
    let result = cmd_parse_build_commands(&mut cmds, pi);
    pi.remove_flags(cmd_parse_input_flags::CMD_PARSE_NOALIAS);
    Some(result)
}

/// Make the list of one command (an alias can make more than one command).
pub fn cmd_parse_build_command(
    cmd: &mut cmd_parse_command,
    pi: &cmd_parse_input,
) -> Result<cmd_list, Vec<u8>> {
    if let Some(result) = cmd_parse_expand_alias(cmd, pi) {
        return result;
    }

    let mut values: Vec<args_value> = Vec::new();
    for arg in &mut cmd.arguments {
        match arg {
            cmd_parse_argument::String(string) => {
                values.push(args_value::string(string));
            }
            cmd_parse_argument::Commands(commands) => {
                let cmdlist = cmd_parse_build_commands(commands, pi)?;
                values.push(args_value::from_commands(Rc::new(cmdlist)));
            }
            cmd_parse_argument::ParsedCommands(cmdlist) => {
                values.push(args_value::from_commands(Rc::clone(cmdlist)));
            }
        }
    }

    // (adapter for cmd_parse: it takes the file name as text)
    let file = pi.file.map(String::from_utf8_lossy);
    match cmd_parse(&values, file.as_deref(), pi.line.get(), pi.flags.get()) {
        Ok(add) => {
            let mut cmdlist = cmd_list_new();
            cmdlist.append(add);
            Ok(cmdlist)
        }
        Err(cause) => Err(cmd_parse_get_error(pi.file, pi.line.get(), &cause)),
    }
}

/// Make the list of the commands: one group for each line, or one group for all of them with the
/// flag `CMD_PARSE_ONEGROUP`.
pub fn cmd_parse_build_commands(
    cmds: &mut [cmd_parse_command],
    pi: &cmd_parse_input,
) -> Result<cmd_list, Vec<u8>> {
    let mut line = u32::MAX;
    let mut current: Option<cmd_list> = None;

    // Check for an empty list.
    if cmds.is_empty() {
        return Ok(cmd_list_new());
    }
    cmd_parse_log_commands(cmds, "cmd_parse_build_commands");

    // Parse each command into a command list. Create a new command list
    // for each line (unless the flag is set) so they get a new group (so
    // the queue knows which ones to remove if a command fails when
    // executed).
    let mut result = cmd_list_new();
    for cmd in cmds {
        if !pi.has_flags(cmd_parse_input_flags::CMD_PARSE_ONEGROUP) && cmd.line != line {
            if let Some(mut current) = current.take() {
                cmd_parse_print_commands(pi, &current);
                result.move_from(&mut current);
            }
            current = Some(cmd_list_new());
        }
        let current = current.get_or_insert_with(cmd_list_new);
        line = cmd.line;
        pi.line.set(cmd.line);

        let mut cmdlist = cmd_parse_build_command(cmd, pi)?;
        current.append_all(&mut cmdlist);
    }

    if let Some(mut current) = current {
        cmd_parse_print_commands(pi, &current);
        result.move_from(&mut current);
    }

    log_debug!("cmd_parse_build_commands: {}", _b(&result.print(0)));

    Ok(result)
}

/// The list of the commands in a file, or the text of the error.
pub fn cmd_parse_file<'a>(
    f: &'a mut std::io::BufReader<std::fs::File>,
    pi: Option<&'a cmd_parse_input<'a>>,
) -> Result<Rc<cmd_list>, Vec<u8>> {
    let input = cmd_parse_input::default();
    let pi = pi.unwrap_or(&input);

    let mut cmds = cmd_parse_do_file(f, pi)?;
    cmd_parse_build_commands(&mut cmds, pi).map(Rc::new)
}

/// The list of the commands in a command string, all in one group. The bytes that are not valid
/// UTF-8 stay as they are.
pub fn cmd_parse_bytes(s: &[u8], pi: Option<&cmd_parse_input>) -> Result<Rc<cmd_list>, Vec<u8>> {
    let input = cmd_parse_input::default();
    let pi = pi.unwrap_or(&input);

    pi.add_flags(cmd_parse_input_flags::CMD_PARSE_ONEGROUP);
    cmd_parse_buffer(s, Some(pi))
}

/// The list of the commands in a buffer.
pub fn cmd_parse_buffer(buf: &[u8], pi: Option<&cmd_parse_input>) -> Result<Rc<cmd_list>, Vec<u8>> {
    let input = cmd_parse_input::default();
    let pi = pi.unwrap_or(&input);

    if buf.is_empty() {
        return Ok(Rc::new(cmd_list_new()));
    }

    let mut cmds = cmd_parse_do_buffer(buf, pi)?;
    cmd_parse_build_commands(&mut cmds, pi).map(Rc::new)
}

/// The list of the commands in the arguments of a command line: a word that ends with `;` ends a
/// command, and `\;` is a `;` in a word.
pub fn cmd_parse_arguments(
    values: &[args_value],
    pi: Option<&cmd_parse_input>,
) -> Result<Rc<cmd_list>, Vec<u8>> {
    let input = cmd_parse_input::default();
    let pi = pi.unwrap_or(&input);
    let mut cmds = cmd_parse_commands::new();

    let mut cmd = cmd_parse_command {
        line: pi.line.get(),
        arguments: Vec::new(),
    };

    for value in values {
        let mut end = false;
        match value.kind() {
            ArgsKind::String(string) => {
                let mut copy = string.to_bytes().to_vec();
                if copy.last() == Some(&b';') {
                    copy.pop();
                    if copy.last() == Some(&b'\\') {
                        if let Some(last) = copy.last_mut() {
                            *last = b';';
                        }
                    } else {
                        end = true;
                    }
                }
                if !end || !copy.is_empty() {
                    cmd.arguments.push(cmd_parse_argument::String(copy));
                }
            }
            ArgsKind::Commands(cmdlist) => {
                cmd.arguments
                    .push(cmd_parse_argument::ParsedCommands(Rc::clone(cmdlist)));
            }
            ArgsKind::None => fatalx("unknown argument type"),
        }
        if end {
            cmds.push(std::mem::replace(
                &mut cmd,
                cmd_parse_command {
                    line: pi.line.get(),
                    arguments: Vec::new(),
                },
            ));
        }
    }
    if !cmd.arguments.is_empty() {
        cmds.push(cmd);
    }

    cmd_parse_build_commands(&mut cmds, pi).map(Rc::new)
}

/// Give the list or the error of a parse to a caller that holds raw pointers: the list has one
/// reference that the caller gives back with `cmd_list_free`, and the error is a C string that the
/// caller frees.
fn cmd_parse_raw_result(result: Result<Rc<cmd_list>, Vec<u8>>) -> cmd_parse_result {
    match result {
        Ok(cmdlist) => Ok(Rc::into_raw(cmdlist).cast_mut()),
        Err(error) => Err(xstrdup_bytes(&error).as_ptr()),
    }
}

/// Parse a file (adapter for the callers that hold raw pointers; see `cmd_parse_file`).
pub unsafe fn cmd_parse_from_file<'a>(
    f: &'a mut std::io::BufReader<std::fs::File>,
    pi: Option<&'a cmd_parse_input<'a>>,
) -> cmd_parse_result {
    cmd_parse_raw_result(cmd_parse_file(f, pi))
}

/// Parse a command string (adapter for the callers that have text and hold raw pointers; see
/// `cmd_parse_bytes`).
pub unsafe fn cmd_parse_from_string(s: &str, pi: Option<&cmd_parse_input>) -> cmd_parse_result {
    cmd_parse_from_bytes(s.as_bytes(), pi)
}

/// Parse a command string, with the bytes that are not valid UTF-8 as they are (adapter for the
/// callers that hold raw pointers; see `cmd_parse_bytes`).
pub fn cmd_parse_from_bytes(s: &[u8], pi: Option<&cmd_parse_input>) -> cmd_parse_result {
    cmd_parse_raw_result(cmd_parse_bytes(s, pi))
}

/// Parse a buffer (adapter for the callers that hold raw pointers; see `cmd_parse_buffer`).
pub unsafe fn cmd_parse_from_buffer(buf: &[u8], pi: Option<&cmd_parse_input>) -> cmd_parse_result {
    cmd_parse_raw_result(cmd_parse_buffer(buf, pi))
}

/// Parse the arguments of a command line (adapter for the callers that hold `*mut args_value`; see
/// `cmd_parse_arguments`).
///
/// # Safety
///
/// `values` has `count` valid values.
pub unsafe fn cmd_parse_from_arguments(
    values: *mut args_value,
    count: u32,
    pi: Option<&mut cmd_parse_input>,
) -> cmd_parse_result {
    let values = if count == 0 {
        &[]
    } else {
        // SAFETY: the caller gives `count` valid values.
        unsafe { std::slice::from_raw_parts(values, count as usize) }
    };
    cmd_parse_raw_result(cmd_parse_arguments(values, pi.as_deref()))
}

/// Parse a command string and queue it (adapter for the callers that have text).
pub unsafe fn cmd_parse_and_append(
    s: &str,
    pi: Option<&cmd_parse_input>,
    c: *mut client,
    state: *mut cmdq_state,
    error: *mut *mut u8,
) -> cmd_parse_status {
    // SAFETY: as the caller says.
    unsafe { cmd_parse_and_append_bytes(s.as_bytes(), pi, c, state, error) }
}

/// Parse a command string and queue it (adapter for the callers that hold raw pointers). The
/// bytes that are not valid UTF-8 stay as they are.
///
/// # Safety
///
/// `c` is null or a valid client, `state` is a valid queue state, and `error` is null or a valid
/// pointer for the text of the error (a C string that the caller frees).
pub unsafe fn cmd_parse_and_append_bytes(
    s: &[u8],
    pi: Option<&cmd_parse_input>,
    c: *mut client,
    state: *mut cmdq_state,
    error: *mut *mut u8,
) -> cmd_parse_status {
    match cmd_parse_bytes(s, pi) {
        Err(err) => {
            let err = xstrdup_bytes(&err).as_ptr();
            // SAFETY: the caller gives a valid `error` pointer or null.
            unsafe {
                if !error.is_null() {
                    *error = err;
                } else {
                    free_(err);
                }
            }
            cmd_parse_status::CMD_PARSE_ERROR
        }
        Ok(cmdlist) => {
            let cmdlist = Rc::into_raw(cmdlist).cast_mut();
            // SAFETY: the list has the reference that `into_raw` gave, and the caller gives a
            // valid client and state.
            unsafe {
                let item = cmdq_get_command(cmdlist, state);
                cmdq_append(c, item);
                cmd_list_free(cmdlist);
            }
            cmd_parse_status::CMD_PARSE_SUCCESS
        }
    }
}

mod lexer {
    use std::cell::RefCell;

    use super::cmd_parse_state;

    pub struct Lexer<'a, 'p> {
        ps: &'p RefCell<cmd_parse_state<'a>>,
    }
    impl<'a, 'p> Lexer<'a, 'p> {
        pub fn new(ps: &'p RefCell<cmd_parse_state<'a>>) -> Self {
            Lexer { ps }
        }
    }

    /// A token for the grammar. The text of a word has no NUL byte: it ends at the first one, as
    /// a C string does.
    #[derive(Clone, Debug)]
    pub enum Tok {
        Newline,
        Semicolon,
        LeftBrace,
        RightBrace,

        Error,
        Hidden,
        If,
        Else,
        Elif,
        Endif,

        Format(Vec<u8>),
        Token(Vec<u8>),
        Equals(Vec<u8>),
    }
    impl std::fmt::Display for Tok {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Tok::Newline => write!(f, "\\n"),
                Tok::Semicolon => write!(f, ";"),
                Tok::LeftBrace => write!(f, "{{"),
                Tok::RightBrace => write!(f, "}}"),
                Tok::Error => write!(f, "%error"),
                Tok::Hidden => write!(f, "%hidden"),
                Tok::If => write!(f, "%if"),
                Tok::Else => write!(f, "%else"),
                Tok::Elif => write!(f, "%elif"),
                Tok::Endif => write!(f, "%endif"),
                Tok::Format(text) => write!(f, "format({})", crate::_b(text)),
                Tok::Token(text) => write!(f, "token({})", crate::_b(text)),
                Tok::Equals(text) => write!(f, "equals({})", crate::_b(text)),
            }
        }
    }

    #[derive(Debug)]
    pub enum LexicalError {
        /// An assignment over the length limit (the error text is already set).
        EnvironTooLong,
    }
    type Loc = usize;
    impl Iterator for Lexer<'_, '_> {
        type Item = Result<(Loc, Tok, Loc), LexicalError>;

        fn next(&mut self) -> Option<Result<(Loc, Tok, Loc), LexicalError>> {
            // The state is borrowed while the lexer reads one token: the grammar runs its actions
            // between two calls.
            let mut ps = self.ps.borrow_mut();
            super::yylex_(&mut ps).map(|tok| Ok((0, tok, 0)))
        }
    }
}

use lexer::Tok;

macro_rules! yyerror {
   ($ps:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_parse::yyerror_(&mut *$ps, format_args!($fmt $(, $args)*))
    };
}
/// Set the text of the error, if there is no error yet.
fn yyerror_(ps: &mut cmd_parse_state, args: std::fmt::Arguments) {
    if ps.error.is_none() {
        let error = args.to_string();
        ps.error = Some(cmd_parse_get_error(
            ps.input.and_then(|pi| pi.file),
            ps.line(),
            error.as_bytes(),
        ));
    }
}

const CMD_PARSE_MAX_ENVIRON_LEN: usize = 16384;

/// Handle `NAME=value` (an assignment token): set it in the global environment if every %if
/// that is open is true and this is not a parse-only run.
pub fn cmd_parse_assignment(
    ps: &RefCell<cmd_parse_state>,
    value: Vec<u8>,
    flags: environ_flags,
) -> Result<(), lexer::LexicalError> {
    // The state is not borrowed while the variable is put in the environment.
    let (parse_only, flag) = {
        let ps = ps.borrow();
        (
            ps.input
                .is_some_and(|pi| pi.has_flags(cmd_parse_input_flags::CMD_PARSE_PARSEONLY)),
            ps.scopes_true(),
        )
    };

    let value = until_nul(&value);
    if value.len() > CMD_PARSE_MAX_ENVIRON_LEN {
        yyerror!(ps.borrow_mut(), "environment variable is too long");
        return Err(lexer::LexicalError::EnvironTooLong);
    }
    if !parse_only && flag {
        cmd_parse_environ_put(value, flags);
    }
    Ok(())
}

/// Set a variable of the global environment from `NAME=value` (adapter: `GLOBAL_ENVIRON` is a raw
/// pointer).
fn cmd_parse_environ_put(var: &[u8], flags: environ_flags) {
    // SAFETY: `GLOBAL_ENVIRON` is null or the environment of the server, and nothing else uses it
    // during the call.
    if let Some(env) = unsafe { GLOBAL_ENVIRON.as_mut() } {
        env.put(var, flags);
    }
}

/// The value of a variable of the global environment (adapter: `GLOBAL_ENVIRON` is a raw
/// pointer). A variable that is removed has no value.
fn yylex_environ_value(name: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: `GLOBAL_ENVIRON` is null or the environment of the server, and nothing changes it
    // while this reads it.
    let env = unsafe { GLOBAL_ENVIRON.as_ref() }?;
    env.find(name)?.value().map(<[u8]>::to_vec)
}

/// The home directory from the password database: of the user `name`, or of the user of the
/// process if `name` is empty (adapter for `getpwnam` and `getpwuid`).
fn yylex_passwd_home(name: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: the name is a C string. The record that `getpw*` gives is valid until the next call
    // of one of them, and the directory is copied before that.
    unsafe {
        let pw = if name.is_empty() {
            libc::getpwuid(libc::getuid())
        } else {
            libc::getpwnam(CString::new(name).ok()?.as_ptr())
        };
        let dir = NonNull::new(pw)?.as_ref().pw_dir;
        Some(cstr_bytes(dir.cast())?.to_vec())
    }
}

/// A byte of the input, or `None` at the end of it.
type Ch = Option<u8>;

/// Can a variable name have this byte? (`first`: it is the first byte.)
fn yylex_is_var(ch: u8, first: bool) -> bool {
    if ch == b'=' || (first && ch.is_ascii_digit()) {
        false
    } else {
        ch.is_ascii_alphanumeric() || ch == b'_'
    }
}

/// The text up to its first NUL byte, as a C string.
fn yylex_cut(mut text: Vec<u8>) -> Vec<u8> {
    text.truncate(until_nul(&text).len());
    text
}

fn yylex_getc1(ps: &mut cmd_parse_state) -> Ch {
    if let Some(f) = ps.f.as_mut() {
        if let Some(ch) = ps.unget_buf.take() {
            return ch;
        }
        let mut buf: [u8; 1] = [0];
        // An error ends the input.
        return match f.read(&mut buf) {
            Ok(1) => Some(buf[0]),
            _ => None,
        };
    }
    let ch = ps.buf?.get(ps.off).copied();
    if ch.is_some() {
        ps.off += 1;
    }
    ch
}

fn yylex_ungetc(ps: &mut cmd_parse_state, ch: Ch) {
    if ps.f.is_some() {
        ps.unget_buf = Some(ch);
    } else if ps.off > 0 && ch.is_some() {
        ps.off -= 1;
    }
}

fn yylex_getc(ps: &mut cmd_parse_state) -> Ch {
    if ps.escapes != 0 {
        ps.escapes -= 1;
        return Some(b'\\');
    }
    loop {
        let ch = yylex_getc1(ps);
        if ch == Some(b'\\') {
            ps.escapes = ps.escapes.wrapping_add(1);
            continue;
        }
        if ch == Some(b'\n') && ps.escapes % 2 == 1 {
            ps.next_line();
            ps.escapes -= 1;
            continue;
        }

        if ps.escapes != 0 {
            yylex_ungetc(ps, ch);
            ps.escapes -= 1;
            return Some(b'\\');
        }
        return ch;
    }
}

/// A word of a condition: from `ch` up to a space, a tab, a newline or a NUL byte.
fn yylex_get_word(ps: &mut cmd_parse_state, mut ch: u8) -> Vec<u8> {
    let mut buf = Vec::new();

    loop {
        buf.push(ch);
        let next = yylex_getc(ps);
        match next {
            Some(next_ch) if !matches!(next_ch, b' ' | b'\t' | b'\n' | b'\0') => ch = next_ch,
            _ => {
                yylex_ungetc(ps, next);
                return buf;
            }
        }
    }
}

fn yylex_(ps: &mut cmd_parse_state) -> Option<Tok> {
    if ps.eol {
        ps.next_line();
    }
    ps.eol = false;

    let condition = ps.condition;
    ps.condition = false;

    loop {
        let Some(mut ch) = yylex_getc(ps) else {
            // Ensure every file or string is terminated by a
            // newline. This keeps the parser simpler and avoids
            // having to add a newline to each string.
            if ps.eof {
                return None;
            }
            ps.eof = true;
            return Some(Tok::Newline);
        };

        if ch == b' ' || ch == b'\t' {
            // Ignore whitespace.
            continue;
        }

        if ch == b'\r' {
            // Treat \r\n as \n.
            let next = yylex_getc(ps);
            if next == Some(b'\n') {
                ch = b'\n';
            } else {
                yylex_ungetc(ps, next);
            }
        }
        if ch == b'\n' {
            // End of line. Update the line number.
            ps.eol = true;
            return Some(Tok::Newline);
        }

        if ch == b';' {
            return Some(Tok::Semicolon);
        }
        if ch == b'{' {
            return Some(Tok::LeftBrace);
        }
        if ch == b'}' {
            return Some(Tok::RightBrace);
        }

        if ch == b'#' {
            // #{ after a condition opens a format; anything else
            // is a comment, ignore up to the end of the line.
            let mut next = yylex_getc(ps);
            if condition && next == Some(b'{') {
                return Some(yylex_format(ps).map_or(Tok::Error, Tok::Format));
            }
            while next.is_some() && next != Some(b'\n') {
                next = yylex_getc(ps);
            }
            if next == Some(b'\n') {
                ps.next_line();
                return Some(Tok::Newline);
            }
            continue;
        }

        if ch == b'%' {
            // % is a condition unless it is all % or all numbers,
            // then it is a token.
            let word = yylex_get_word(ps, b'%');
            if word.iter().all(|b| *b == b'%' || b.is_ascii_digit()) {
                return Some(Tok::Token(word));
            }
            ps.condition = true;
            return Some(match word.as_slice() {
                b"%hidden" => Tok::Hidden,
                b"%if" => Tok::If,
                b"%else" => Tok::Else,
                b"%elif" => Tok::Elif,
                b"%endif" => Tok::Endif,
                _ => Tok::Error,
            });
        }

        // Otherwise this is a token.
        let Some(token) = yylex_token(ps, ch) else {
            return Some(Tok::Error);
        };

        // NAME=value: the name is a variable name up to the first byte that is not one.
        if let Some((first, rest)) = token.split_first()
            && yylex_is_var(*first, true)
            && rest.iter().find(|b| !yylex_is_var(**b, false)) == Some(&b'=')
        {
            return Some(Tok::Equals(token));
        }
        return Some(Tok::Token(token));
    }
}

/// A format in #{ }, from the byte after `#{`. None if the line or the input ends first.
fn yylex_format(ps: &mut cmd_parse_state) -> Option<Vec<u8>> {
    let mut brackets: u32 = 1;
    let mut buf = b"#{".to_vec();

    loop {
        let mut ch = yylex_getc(ps)?;
        if ch == b'\n' {
            return None;
        }
        if ch == b'#' {
            ch = yylex_getc(ps)?;
            if ch == b'\n' {
                return None;
            }
            if ch == b'{' {
                brackets += 1;
            }
            buf.push(b'#');
        } else if ch == b'}' && brackets != 0 {
            brackets -= 1;
            if brackets == 0 {
                buf.push(ch);
                return Some(yylex_cut(buf));
            }
        }
        buf.push(ch);
    }
}

/// Add the value of the variable that follows a `$` to `buf`. False for an error.
fn yylex_token_variable(ps: &mut cmd_parse_state, buf: &mut Vec<u8>) -> bool {
    const SIZEOF_NAME: usize = 1024;

    let mut name = Vec::new();
    let mut brackets = false;

    let Some(ch) = yylex_getc(ps) else {
        return false;
    };
    if ch == b'{' {
        brackets = true;
    } else {
        if !yylex_is_var(ch, true) {
            buf.push(b'$');
            yylex_ungetc(ps, Some(ch));
            return true;
        }
        name.push(ch);
    }

    loop {
        let ch = yylex_getc(ps);
        if brackets && ch == Some(b'}') {
            break;
        }
        let Some(ch) = ch.filter(|ch| yylex_is_var(*ch, false)) else {
            if !brackets {
                yylex_ungetc(ps, ch);
                break;
            }
            yyerror!(ps, "invalid environment variable");
            return false;
        };
        if name.len() == SIZEOF_NAME - 2 {
            yyerror!(ps, "environment variable is too long");
            return false;
        }
        name.push(ch);
    }

    if let Some(value) = yylex_environ_value(&name) {
        buf.extend_from_slice(&value);
    }
    true
}

/// Add the home directory that follows a `~` to `buf`. False for an error.
fn yylex_token_tilde(ps: &mut cmd_parse_state, buf: &mut Vec<u8>) -> bool {
    const SIZEOF_NAME: usize = 1024;

    let mut name = Vec::new();

    loop {
        let ch = yylex_getc(ps);
        let Some(ch) =
            ch.filter(|ch| !matches!(ch, b'/' | b' ' | b'\t' | b'\n' | b'"' | b'\'' | b'\0'))
        else {
            yylex_ungetc(ps, ch);
            break;
        };
        if name.len() == SIZEOF_NAME - 2 {
            yyerror!(ps, "user name is too long");
            return false;
        }
        name.push(ch);
    }

    let home = if name.is_empty() {
        yylex_environ_value(b"HOME")
            .filter(|value| !value.is_empty())
            .or_else(|| yylex_passwd_home(&name))
    } else {
        yylex_passwd_home(&name)
    };
    let Some(home) = home else {
        return false;
    };

    buf.extend_from_slice(&home);
    true
}

/// A word of a command: quotes, escapes, `~` and `$` are done. None for an error. The text ends
/// at its first NUL byte.
fn yylex_token(ps: &mut cmd_parse_state, first: u8) -> Option<Vec<u8>> {
    #[derive(Copy, Clone, Eq, PartialEq)]
    enum State {
        Start,
        None,
        DoubleQuotes,
        SingleQuotes,
    }

    let mut state = State::None;
    let mut last = State::Start;

    let mut buf = Vec::new();
    let mut ch = Some(first);

    // EOF or \n are always the end of the token.
    while let Some(mut c) = ch {
        if state == State::None && c == b'\r' {
            let next = yylex_getc(ps);
            if next == Some(b'\n') {
                c = b'\n';
            } else {
                yylex_ungetc(ps, next);
            }
            ch = Some(c);
        }
        if state == State::None && c == b'\n' {
            break;
        }

        // Whitespace or ; or } ends a token unless inside quotes.
        if state == State::None && matches!(c, b' ' | b'\t' | b';' | b'}') {
            break;
        }

        // Spaces and comments inside quotes after \n are removed but
        // the \n is left.
        if c == b'\n' && state != State::None {
            ps.next_line();
            buf.push(b'\n');
            loop {
                ch = yylex_getc(ps);
                if ch != Some(b' ') && ch != Some(b'\t') {
                    break;
                }
            }
            if ch != Some(b'#') {
                continue;
            }
            ch = yylex_getc(ps);
            if ch.is_some_and(|ch| matches!(ch, b',' | b'#' | b'{' | b'}' | b':' | b'\0')) {
                yylex_ungetc(ps, ch);
                ch = Some(b'#');
            } else {
                loop {
                    ch = yylex_getc(ps);
                    if ch.is_none() || ch == Some(b'\n') {
                        break;
                    }
                }
            }
            continue;
        }

        // \ ~ and $ are expanded except in single quotes.
        let mut skip = false;
        if c == b'\\' && state != State::SingleQuotes {
            if !yylex_token_escape(ps, &mut buf) {
                return None;
            }
            skip = true;
        } else if c == b'~' && last != state && state != State::SingleQuotes {
            if !yylex_token_tilde(ps, &mut buf) {
                return None;
            }
            skip = true;
        } else if c == b'$' && state != State::SingleQuotes {
            if !yylex_token_variable(ps, &mut buf) {
                return None;
            }
            skip = true;
        }

        if skip {
            last = state;
        } else if c == b'\'' && state != State::DoubleQuotes {
            // ' and " starts or end quotes (and is consumed).
            state = if state == State::None {
                State::SingleQuotes
            } else {
                State::None
            };
        } else if c == b'"' && state != State::SingleQuotes {
            state = if state == State::None {
                State::DoubleQuotes
            } else {
                State::None
            };
        } else {
            // Otherwise add the character to the buffer.
            buf.push(c);
            last = state;
        }
        ch = yylex_getc(ps);
    }
    yylex_ungetc(ps, ch);

    Some(yylex_cut(buf))
}

/// Do the escape that follows a `\` and add its bytes to `buf`. False for an error.
fn yylex_token_escape(ps: &mut cmd_parse_state, buf: &mut Vec<u8>) -> bool {
    #[cfg(not(target_os = "macos"))]
    const SIZEOF_M: usize = libc::_SC_MB_LEN_MAX as usize;

    // TODO determine a more stable way to get this value on mac
    #[cfg(target_os = "macos")]
    const SIZEOF_M: usize = 6; // compiled and printed constant from C

    let Some(ch) = yylex_getc(ps) else {
        return false;
    };

    if (b'4'..=b'7').contains(&ch) {
        yyerror!(ps, "invalid octal escape");
        return false;
    }
    if (b'0'..=b'3').contains(&ch) {
        let o2 = yylex_getc(ps).filter(|o| (b'0'..=b'7').contains(o));
        let o3 = o2.and_then(|_| yylex_getc(ps).filter(|o| (b'0'..=b'7').contains(o)));
        if let (Some(o2), Some(o3)) = (o2, o3) {
            let value = 64 * u32::from(ch - b'0') + 8 * u32::from(o2 - b'0') + u32::from(o3 - b'0');
            buf.push(value as u8);
            return true;
        }
        yyerror!(ps, "invalid octal escape");
        return false;
    }

    let (type_, size) = match ch {
        b'u' => ('u', 4),
        b'U' => ('U', 8),
        _ => {
            buf.push(match ch {
                b'a' => 0x07,
                b'b' => 0x08,
                b'e' => 0x1B,
                b'f' => 0x0C,
                b's' => b' ',
                b'v' => 0x0B,
                b'r' => b'\r',
                b'n' => b'\n',
                b't' => b'\t',
                _ => ch,
            });
            return true;
        }
    };

    let mut digits: u32 = 0;
    for _ in 0..size {
        let Some(ch) = yylex_getc(ps) else {
            return false;
        };
        if ch == b'\n' {
            return false;
        }
        let Some(digit) = char::from(ch).to_digit(16) else {
            yyerror!(ps, "invalid \\{} argument", type_);
            return false;
        };
        digits = digits.wrapping_mul(16).wrapping_add(digit);
    }

    let mut m = [0u8; SIZEOF_M];
    match wcrtomb(digits as i32, &mut m) {
        Ok(mlen) if mlen > 0 => {
            buf.extend_from_slice(&m[..mlen]);
            true
        }
        _ => {
            yyerror!(ps, "invalid \\{} argument", type_);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands as text: the line, the words, and the commands in { } in brackets.
    fn show(cmds: &[cmd_parse_command]) -> String {
        let cmds: Vec<String> = cmds
            .iter()
            .map(|cmd| {
                let args: Vec<String> = cmd
                    .arguments
                    .iter()
                    .map(|arg| match arg {
                        cmd_parse_argument::String(s) => String::from_utf8_lossy(s).into_owned(),
                        cmd_parse_argument::Commands(c) => format!("[{}]", show(c)),
                        cmd_parse_argument::ParsedCommands(_) => "<list>".to_string(),
                    })
                    .collect();
                format!("{}:{}", cmd.line, args.join(" "))
            })
            .collect();
        cmds.join(";")
    }

    fn parse(text: &[u8]) -> String {
        let pi = cmd_parse_input::default();
        match cmd_parse_do_buffer(text, &pi) {
            Ok(cmds) => show(&cmds),
            Err(error) => format!("error: {}", _b(&error)),
        }
    }

    /// The pieces that the random inputs are made of: the characters and the words that the lexer
    /// and the grammar look at, bytes over 0x7f, and NUL. There is no `%if` and no `%elif`: they
    /// expand a format, and that needs the state of the server.
    const PIECES: &[&[u8]] = &[
        b"a",
        b"b",
        b"z",
        b"0",
        b"1",
        b"8",
        b"x",
        b"_",
        b"=",
        b"-",
        b"/",
        b" ",
        b" ",
        b"\t",
        b"\n",
        b"\n",
        b"\r",
        b"\r\n",
        b";",
        b";",
        b"{",
        b"}",
        b"#",
        b"#{",
        b"%",
        b"%else",
        b"%endif",
        b"%hidden ",
        b"%1",
        b"$",
        b"${",
        b"$a",
        b"${a}",
        b"~",
        b"~/",
        b"'",
        b"\"",
        b"\\",
        b"\\\\",
        b"\\\n",
        b"\\u",
        b"\\U",
        b"\\u00e9",
        b"\\U0001F600",
        b"\\U00110000",
        b"\\uZZZZ",
        b"\\000",
        b"\\101",
        b"\\377",
        b"\\400",
        b"\\n",
        b"\\q",
        b"\0",
        b"\x80",
        b"\xff",
        b"\xc3\xa9",
        b"A=b",
        b"a=",
        b"1a=b",
    ];

    /// Run the parser on `input`. A panic fails the test.
    fn parse_without_panic(input: &[u8]) {
        let pi = cmd_parse_input::default();
        _ = cmd_parse_do_buffer(input, &pi);
    }

    #[test]
    fn random_input_does_not_panic() {
        // A generator of numbers (xorshift): the same inputs in every run.
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };

        // Bytes of any value.
        for _ in 0..50_000 {
            let input: Vec<u8> = (0..next(40)).map(|_| next(256) as u8).collect();
            parse_without_panic(&input);
        }
        // Pieces that the parser looks at.
        for _ in 0..100_000 {
            let mut input = Vec::new();
            for _ in 0..next(16) {
                input.extend_from_slice(PIECES[next(PIECES.len())]);
            }
            parse_without_panic(&input);
        }
    }

    #[test]
    fn a_nul_byte_ends_a_word() {
        assert_eq!(parse(b"a b\0c d"), "0:a b d");
        assert_eq!(parse(b"a \"b\0c\" d"), "0:a b d");
        assert_eq!(parse(b"a b\\000c d"), "0:a b d");
        // The first byte of a word.
        assert_eq!(parse(b"a \0 d"), "0:a  d");
    }

    /// The tokens of a string as text: `t()` a word, `e()` an assignment, `f()` a format. The
    /// bytes of a word are escaped.
    fn lex(input: &[u8]) -> String {
        let pi = cmd_parse_input::default();
        let mut ps = cmd_parse_state {
            input: Some(&pi),
            buf: Some(input),
            ..Default::default()
        };
        let mut tokens = Vec::new();
        while let Some(tok) = yylex_(&mut ps) {
            tokens.push(match tok {
                Tok::Token(text) => format!("t({})", text.escape_ascii()),
                Tok::Equals(text) => format!("e({})", text.escape_ascii()),
                Tok::Format(text) => format!("f({})", text.escape_ascii()),
                other => other.to_string(),
            });
        }
        tokens.join(" ")
    }

    #[test]
    fn a_nul_byte_ends_a_percent_word_a_user_name_and_a_comment() {
        // The NUL byte ends the word that starts with %, and is a word by itself.
        assert_eq!(lex(b"%1\0 b"), "t(%1) t() t(b) \\n");
        assert_eq!(lex(b"%if\0x"), "%if t() \\n");
        // The NUL byte ends the name of a user (no user has that name).
        assert_eq!(lex(b"a ~nosuchuser12345\0 b"), "t(a) %error t() t(b) \\n");
        // After the # in a quote at the start of a line, a NUL byte is one of the bytes that keep
        // the line: it is not skipped as a comment. The text of the word ends at it.
        assert_eq!(lex(b"\"a\n #\0x\" y"), "t(a\\n#) t(y) \\n");
        assert_eq!(lex(b"\"a\n #,x\" y"), "t(a\\n#,x) t(y) \\n");
        // Any other byte after the # makes it a comment, and the newline of the comment stays.
        assert_eq!(lex(b"\"a\n #x\nb\" y"), "t(a\\n\\nb) t(y) \\n");
    }

    #[test]
    fn a_byte_over_0x7f_is_data() {
        assert_eq!(lex(b"a\xffb \xff"), "t(a\\xffb) t(\\xff) \\n");
        assert_eq!(lex(b"\"\xff\" '\xc3\xa9'"), "t(\\xff) t(\\xc3\\xa9) \\n");
    }

    #[test]
    fn the_tree_has_the_words_in_order_and_the_lines() {
        assert_eq!(parse(b""), "");
        assert_eq!(parse(b"\n\n"), "");
        assert_eq!(parse(b"a b c"), "0:a b c");
        assert_eq!(parse(b"a b;c d\ne"), "0:a b;0:c d;1:e");
        assert_eq!(
            parse(b"a b { c d ; e } f\ng { h { i } }"),
            "0:a b [0:c d;0:e] f;1:g [1:h [1:i]]"
        );
        // The line of a command is the line where it ends.
        assert_eq!(parse(b"a {\n b\n\n c\n}\nd"), "4:a [1:b;3:c];5:d");
        assert_eq!(parse(b"a ; ; b ;"), "0:a;0:b");
        assert_eq!(parse(b"a 'b c' \"d e\"f\\ g"), "0:a b c d ef g");
    }

    #[test]
    fn the_tree_drops_the_commands_of_a_false_if() {
        assert_eq!(parse(b"%if 1\na\n%endif"), "1:a");
        assert_eq!(parse(b"%if 0\na\n%endif\nb"), "3:b");
        assert_eq!(parse(b"%if 0\na\n%else\nb\n%endif"), "3:b");
        assert_eq!(
            parse(b"%if 0\na\n%elif 0\nb\n%elif 1\nc\n%else\nd\n%endif"),
            "5:c"
        );
        assert_eq!(
            parse(b"%if 1\n%if 0\na\n%else\nb\n%endif\nc\n%endif"),
            "4:b;6:c"
        );
        assert_eq!(parse(b"%if 0 a %else b %endif ; c"), "0:b;0:c");
        assert_eq!(parse(b"a ; %if 0 b ; c %elif 1 d %endif"), "0:a;0:d");
        assert_eq!(parse(b"x { %if 0 a %else b %endif }"), "0:x [0:b]");
    }

    #[test]
    fn a_parse_error_has_the_text() {
        assert_eq!(parse(b"a }"), "error: syntax error");
        assert_eq!(parse(b"a {"), "error: syntax error");
        assert_eq!(parse(b"%endif"), "error: syntax error");
        assert_eq!(parse(b"%if 1\na"), "error: syntax error");
        assert_eq!(parse(b"%if 1\n%else\n%else\n%endif"), "error: syntax error");
    }
}

// # Notes:
//
// <https://matklad.github.io/2020/04/13/simple-but-powerful-pratt-parsing.html>
// <https://github.com/lalrpop/lalrpop/blob/master/README.md>
