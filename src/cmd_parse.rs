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
    pub unget_buf: Option<i32>,

    pub buf: Option<&'a [u8]>,
    pub off: usize,

    pub condition: i32,
    pub eol: i32,
    pub eof: i32,
    pub input: Option<&'a cmd_parse_input<'a>>,
    pub escapes: u32,

    pub error: *mut u8,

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
}

pub fn cmd_parse_get_error(file: Option<&[u8]>, line: u32, error: &[u8]) -> CString {
    match file {
        None => CString::new(error).unwrap(),
        Some(file) => {
            CString::new([file, b":", line.to_string().as_bytes(), b": ", error].concat()).unwrap()
        }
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
    let fmt = CString::new(until_nul(fmt)).unwrap_or_default();

    // SAFETY: the client and the item come from IDs that are looked up now (null if gone). The
    // format tree is made, used and freed in this block, and the expanded string is a new C string
    // that is copied and freed.
    unsafe {
        let c = pi.c.map_or(null_mut(), client_ptr_any);
        let item = pi.item.map_or(null_mut(), cmdq_item_ptr);

        let mut fs = MaybeUninit::<cmd_find_state>::uninit();
        let fsp = if cmd_find_valid_state(&raw const pi.fs) {
            &pi.fs
        } else {
            cmd_find_from_client(fs.as_mut_ptr(), c, cmd_find_flags::empty());
            &*fs.as_ptr()
        };
        let ft = format_create(c, item, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
        format_defaults(
            ft,
            c,
            NonNull::new(fsp.s_ptr()),
            NonNull::new(fsp.wl_ptr()),
            NonNull::new(fsp.wp_ptr()),
        );

        let value = format_expand(ft, fmt.as_ptr().cast());
        format_free(ft);
        let expanded = cstr_bytes(value).unwrap_or_default().to_vec();
        free_(value);
        expanded
    }
}

/// Is the expanded format of an %if true? An empty text and "0" are false.
pub fn cmd_parse_format_true(s: &[u8]) -> bool {
    let s = until_nul(s);
    !s.is_empty() && s != b"0"
}

pub fn cmd_parse_run_parser(ps: &RefCell<cmd_parse_state>) -> Result<cmd_parse_commands, *mut u8> {
    match yyparse(ps) {
        Ok(cmds) => Ok(cmds),
        Err(()) => Err(ps.borrow().error),
    }
}

pub fn cmd_parse_do_file<'a>(
    f: &'a mut std::io::BufReader<std::fs::File>,
    pi: &'a cmd_parse_input<'a>,
) -> Result<cmd_parse_commands, *mut u8> {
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
) -> Result<cmd_parse_commands, *mut u8> {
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

pub fn cmd_parse_expand_alias<'a>(
    cmd: &mut cmd_parse_command,
    pi: &'a cmd_parse_input<'a>,
    pr: &mut cmd_parse_result,
) -> bool {
    let __func__ = "cmd_parse_expand_alias";
    if pi.has_flags(cmd_parse_input_flags::CMD_PARSE_NOALIAS) {
        return false;
    }
    *pr = Err(null_mut());

    let Some(cmd_parse_argument::String(name)) = cmd.arguments.first() else {
        *pr = Ok(cmd_list_into_raw(cmd_list_new()));
        return true;
    };

    let Some(alias) = cmd_get_alias(name) else {
        return false;
    };
    log_debug!(
        "{}: {} alias {} = {}",
        __func__,
        pi.line.get(),
        _b(name),
        _b(&alias)
    );

    let result = cmd_parse_do_buffer(&alias, pi);
    let mut cmds = match result {
        Ok(cmds) => cmds,
        Err(cause) => {
            *pr = Err(cause);
            return true;
        }
    };

    let Some(last) = cmds.last_mut() else {
        *pr = Ok(cmd_list_into_raw(cmd_list_new()));
        return true;
    };

    // The arguments after the name of the alias go to the last command of the alias.
    last.arguments
        .extend(std::mem::take(&mut cmd.arguments).into_iter().skip(1));
    cmd_parse_log_commands(&cmds, __func__);

    pi.add_flags(cmd_parse_input_flags::CMD_PARSE_NOALIAS);
    // SAFETY: the lists that the build gives are lists of `cmd_list_into_raw`, as it says.
    unsafe { cmd_parse_build_commands(&mut cmds, pi, pr) };
    pi.remove_flags(cmd_parse_input_flags::CMD_PARSE_NOALIAS);
    true
}

pub unsafe fn cmd_parse_build_command(
    cmd: &mut cmd_parse_command,
    pi: &cmd_parse_input,
    pr: &mut cmd_parse_result,
) {
    unsafe {
        let mut values: Vec<args_value> = Vec::new();
        *pr = cmd_parse_result::Err(null_mut());

        if cmd_parse_expand_alias(cmd, pi, pr) {
            return;
        }

        'out: {
            for arg in &mut cmd.arguments {
                match arg {
                    cmd_parse_argument::String(string) => {
                        values.push(args_value::string(string));
                    }
                    cmd_parse_argument::Commands(commands) => {
                        cmd_parse_build_commands(commands, pi, pr);
                        match *pr {
                            Err(_) => break 'out,
                            Ok(cmdlist) => values.push(args_value::commands(cmdlist)),
                        }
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
                    *pr = Ok(cmd_list_into_raw(cmdlist));
                }
                Err(cause) => {
                    *pr = Err(cmd_parse_get_error(pi.file, pi.line.get(), &cause)
                        .into_raw()
                        .cast());
                    break 'out;
                }
            }
        }
    }
}

pub unsafe fn cmd_parse_build_commands(
    cmds: &mut [cmd_parse_command],
    pi: &cmd_parse_input,
    pr: &mut cmd_parse_result,
) {
    unsafe {
        let mut line = u32::MAX;
        let mut current: Option<cmd_list> = None;

        *pr = Err(null_mut());

        // Check for an empty list.
        if cmds.is_empty() {
            *pr = Ok(cmd_list_into_raw(cmd_list_new()));
            return;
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

            cmd_parse_build_command(cmd, pi, pr);
            match *pr {
                Err(_err) => return,
                Ok(cmdlist) => current.append_all(&mut cmd_list_take(cmdlist)),
            }
        }

        if let Some(mut current) = current {
            cmd_parse_print_commands(pi, &current);
            result.move_from(&mut current);
        }

        log_debug!("cmd_parse_build_commands: {}", _b(&result.print(0)));

        *pr = Ok(cmd_list_into_raw(result));
    }
}

pub unsafe fn cmd_parse_from_file<'a>(
    f: &'a mut std::io::BufReader<std::fs::File>,
    pi: Option<&'a cmd_parse_input<'a>>,
) -> cmd_parse_result {
    unsafe {
        let input = cmd_parse_input::default();
        let pi = pi.unwrap_or(&input);

        let mut cmds = cmd_parse_do_file(f, pi)?;
        let mut pr = Err(null_mut());
        cmd_parse_build_commands(&mut cmds, pi, &mut pr);
        pr
    }
}

/// Parse a command string (adapter for the callers that have text; see `cmd_parse_from_bytes`).
pub unsafe fn cmd_parse_from_string(s: &str, pi: Option<&cmd_parse_input>) -> cmd_parse_result {
    unsafe { cmd_parse_from_bytes(s.as_bytes(), pi) }
}

/// Parse a command string. The bytes that are not valid UTF-8 stay as they are.
pub unsafe fn cmd_parse_from_bytes(s: &[u8], pi: Option<&cmd_parse_input>) -> cmd_parse_result {
    unsafe {
        let input = cmd_parse_input::default();
        let pi = pi.unwrap_or(&input);

        pi.add_flags(cmd_parse_input_flags::CMD_PARSE_ONEGROUP);
        cmd_parse_from_buffer(s, Some(pi))
    }
}

/// Parse a command string and queue it (adapter for the callers that have text).
pub unsafe fn cmd_parse_and_append(
    s: &str,
    pi: Option<&cmd_parse_input>,
    c: *mut client,
    state: *mut cmdq_state,
    error: *mut *mut u8,
) -> cmd_parse_status {
    unsafe { cmd_parse_and_append_bytes(s.as_bytes(), pi, c, state, error) }
}

/// Parse a command string and queue it. The bytes that are not valid UTF-8 stay as they are.
pub unsafe fn cmd_parse_and_append_bytes(
    s: &[u8],
    pi: Option<&cmd_parse_input>,
    c: *mut client,
    state: *mut cmdq_state,
    error: *mut *mut u8,
) -> cmd_parse_status {
    unsafe {
        match cmd_parse_from_bytes(s, pi) {
            Err(err) => {
                if !error.is_null() {
                    *error = err;
                } else {
                    free_(err);
                }
                cmd_parse_status::CMD_PARSE_ERROR
            }
            Ok(cmdlist) => {
                let item = cmdq_get_command(cmdlist, state);
                cmdq_append(c, item);
                cmd_list_free(cmdlist);
                cmd_parse_status::CMD_PARSE_SUCCESS
            }
        }
    }
}

pub unsafe fn cmd_parse_from_buffer(buf: &[u8], pi: Option<&cmd_parse_input>) -> cmd_parse_result {
    unsafe {
        let input = cmd_parse_input::default();
        let pi = pi.unwrap_or(&input);

        if buf.is_empty() {
            return Ok(cmd_list_into_raw(cmd_list_new()));
        }

        let mut cmds = match cmd_parse_do_buffer(buf, pi) {
            Ok(cmds) => cmds,
            Err(cause) => {
                return Err(cause);
            }
        };
        let mut pr = Err(null_mut());
        cmd_parse_build_commands(&mut cmds, pi, &mut pr);
        pr
    }
}

pub unsafe fn cmd_parse_from_arguments(
    values: *mut args_value,
    count: u32,
    pi: Option<&mut cmd_parse_input>,
) -> cmd_parse_result {
    unsafe {
        let mut input = cmd_parse_input::default();
        let pi = pi.unwrap_or(&mut input);
        let mut pr = Err(null_mut());
        let mut cmds = cmd_parse_commands::new();

        let mut cmd = cmd_parse_command {
            line: pi.line.get(),
            arguments: Vec::new(),
        };

        for i in 0..count {
            let mut end = false;
            // SAFETY: the caller gives `count` valid values.
            let value = &*values.add(i as usize);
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

        cmd_parse_build_commands(&mut cmds, pi, &mut pr);
        pr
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

    /// A token for the grammar.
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
            // SAFETY: the lexer gives every token it makes to this caller, once.
            unsafe { super::yylex_(&mut ps).map(|tok| Ok((0, tok.into_tok(), 0))) }
        }
    }
}

/// A token as the lexer makes it: the text of a word is a C string that the lexer allocated, and
/// the receiver of the token owns it.
#[derive(Copy, Clone, Debug)]
enum RawTok {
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

    Format(Option<NonNull<u8>>),
    Token(Option<NonNull<u8>>),
    Equals(Option<NonNull<u8>>),
}

impl RawTok {
    /// Make the token for the grammar: the text is copied and the C string is freed.
    ///
    /// # Safety
    ///
    /// The token comes from the lexer, and nobody else frees its text or makes a token of it.
    unsafe fn into_tok(self) -> lexer::Tok {
        /// Take the bytes of a C string and free it.
        ///
        /// # Safety
        ///
        /// `text` is null or a C string from the lexer that is not freed yet.
        unsafe fn take(text: Option<NonNull<u8>>) -> Vec<u8> {
            let Some(text) = text else {
                return Vec::new();
            };
            // SAFETY: the caller gives a C string that is not freed.
            unsafe {
                let bytes = CStr::from_ptr(text.as_ptr().cast()).to_bytes().to_vec();
                free_(text.as_ptr());
                bytes
            }
        }

        // SAFETY: as the caller says.
        unsafe {
            match self {
                RawTok::Newline => lexer::Tok::Newline,
                RawTok::Semicolon => lexer::Tok::Semicolon,
                RawTok::LeftBrace => lexer::Tok::LeftBrace,
                RawTok::RightBrace => lexer::Tok::RightBrace,
                RawTok::Error => lexer::Tok::Error,
                RawTok::Hidden => lexer::Tok::Hidden,
                RawTok::If => lexer::Tok::If,
                RawTok::Else => lexer::Tok::Else,
                RawTok::Elif => lexer::Tok::Elif,
                RawTok::Endif => lexer::Tok::Endif,
                RawTok::Format(text) => lexer::Tok::Format(take(text)),
                RawTok::Token(text) => lexer::Tok::Token(take(text)),
                RawTok::Equals(text) => lexer::Tok::Equals(take(text)),
            }
        }
    }
}

macro_rules! yyerror {
   ($ps:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_parse::yyerror_(&mut *$ps, format_args!($fmt $(, $args)*))
    };
}
fn yyerror_(ps: &mut cmd_parse_state, args: std::fmt::Arguments) -> i32 {
    if !ps.error.is_null() {
        return 0;
    }

    let error = args.to_string();

    ps.error = cmd_parse_get_error(ps.input.and_then(|pi| pi.file), ps.line(), error.as_bytes())
        .into_raw()
        .cast();
    0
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
        let value = CString::new(value).unwrap_or_default();
        // SAFETY: `GLOBAL_ENVIRON` is set up before a command is parsed, and the C string lives
        // until the call returns (the environment copies it).
        unsafe { environ_put(GLOBAL_ENVIRON, value.as_ptr().cast(), flags) };
    }
    Ok(())
}

fn yylex_is_var(ch: u8, first: bool) -> bool {
    if ch == b'=' || (first && ch.is_ascii_digit()) {
        false
    } else {
        ch.is_ascii_alphanumeric() || ch == b'_'
    }
}

fn yylex_append(buf: &mut Vec<u8>, add: &[u8]) {
    if add.len() > usize::MAX - 1 || buf.len() > usize::MAX - 1 - add.len() {
        fatalx("buffer is too big");
    }
    buf.extend_from_slice(add);
}

fn yylex_append1(buf: &mut Vec<u8>, add: u8) {
    yylex_append(buf, &[add]);
}

fn yylex_getc1(ps: &mut cmd_parse_state) -> i32 {
    let ch;
    if let Some(f) = ps.f.as_mut() {
        if let Some(c) = ps.unget_buf.take() {
            return c;
        }
        let mut buf: [u8; 1] = [0];
        match f.read(&mut buf) {
            Ok(count) => {
                assert!(count == 0 || count == 1, "unexpected read size");
                if count == 0 {
                    ch = libc::EOF;
                } else {
                    ch = buf[0] as i32;
                }
            }
            Err(_) => {
                ch = libc::EOF;
            }
        }
    } else if ps.off == ps.buf.unwrap().len() {
        ch = libc::EOF;
    } else {
        ch = ps.buf.unwrap()[ps.off] as i32;
        ps.off += 1;
    }

    ch
}

fn yylex_ungetc(ps: &mut cmd_parse_state, ch: i32) {
    if let Some(_f) = ps.f.as_mut() {
        ps.unget_buf = Some(ch);
    } else if ps.off > 0 && ch != libc::EOF {
        ps.off -= 1;
    }
}

fn yylex_getc(ps: &mut cmd_parse_state) -> i32 {
    if ps.escapes != 0 {
        ps.escapes -= 1;
        return '\\' as i32;
    }
    loop {
        let ch = yylex_getc1(ps);
        if ch == '\\' as i32 {
            ps.escapes += 1;
            continue;
        }
        if ch == '\n' as i32 && ps.escapes % 2 == 1 {
            ps.input.as_ref().unwrap().next_line();
            ps.escapes -= 1;
            continue;
        }

        if ps.escapes != 0 {
            yylex_ungetc(ps, ch);
            ps.escapes -= 1;
            return '\\' as i32;
        }
        return ch;
    }
}

unsafe fn yylex_get_word(ps: &mut cmd_parse_state, mut ch: i32) -> *mut u8 {
    unsafe {
        let mut buf = Vec::new();

        loop {
            yylex_append1(&mut buf, ch as u8);
            ch = yylex_getc(ps);
            if ch == libc::EOF || !libc::strchr(c!(" \t\n"), ch).is_null() {
                break;
            }
        }
        yylex_ungetc(ps, ch);

        buf.push(b'\0');
        // log_debug("%s: %s", __func__, buf.as_ptr());
        Box::leak(buf.into_boxed_slice()).as_mut_ptr()
    }
}

use RawTok as Tok;

unsafe fn yylex_(ps: &mut cmd_parse_state) -> Option<Tok> {
    unsafe {
        if ps.eol != 0 {
            ps.input.as_ref().unwrap().next_line();
        }
        ps.eol = 0;

        let condition = ps.condition;
        ps.condition = 0;

        loop {
            let mut ch = yylex_getc(ps);

            if ch == libc::EOF {
                // Ensure every file or string is terminated by a
                // newline. This keeps the parser simpler and avoids
                // having to add a newline to each string.
                if ps.eof != 0 {
                    break;
                }
                ps.eof = 1;
                return Some(Tok::Newline);
            }

            if ch == ' ' as i32 || ch == '\t' as i32 {
                // Ignore whitespace.
                continue;
            }

            if ch == '\r' as i32 {
                // Treat \r\n as \n.
                ch = yylex_getc(ps);
                if ch != '\n' as i32 {
                    yylex_ungetc(ps, ch);
                    ch = '\r' as i32;
                }
            }
            if ch == '\n' as i32 {
                // End of line. Update the line number.
                ps.eol = 1;
                return Some(Tok::Newline);
            }

            if ch == ';' as i32 {
                return Some(Tok::Semicolon);
            }
            if ch == '{' as i32 {
                return Some(Tok::LeftBrace);
            }
            if ch == '}' as i32 {
                return Some(Tok::RightBrace);
            }

            if ch == '#' as i32 {
                // #{ after a condition opens a format; anything else
                // is a comment, ignore up to the end of the line.
                let mut next = yylex_getc(ps);
                if condition != 0 && next == '{' as i32 {
                    let yylval_token = yylex_format(ps);
                    if yylval_token.is_none() {
                        return Some(Tok::Error);
                    }
                    return Some(Tok::Format(yylval_token));
                }
                while next != '\n' as i32 && next != libc::EOF {
                    next = yylex_getc(ps);
                }
                if next == '\n' as i32 {
                    ps.input.as_ref().unwrap().next_line();
                    return Some(Tok::Newline);
                }
                continue;
            }

            if ch == '%' as i32 {
                // % is a condition unless it is all % or all numbers,
                // then it is a token.
                let yylval_token = yylex_get_word(ps, '%' as i32);
                let mut cp = yylval_token;
                while *cp != b'\0' {
                    if *cp != b'%' && !(*cp).is_ascii_digit() {
                        break;
                    }
                    cp = cp.add(1);
                }
                if *cp == b'\0' {
                    return Some(Tok::Token(NonNull::new(yylval_token)));
                }
                ps.condition = 1;
                if streq_(yylval_token, "%hidden") {
                    free_(yylval_token);
                    return Some(Tok::Hidden);
                }
                if streq_(yylval_token, "%if") {
                    free_(yylval_token);
                    return Some(Tok::If);
                }
                if streq_(yylval_token, "%else") {
                    free_(yylval_token);
                    return Some(Tok::Else);
                }
                if streq_(yylval_token, "%elif") {
                    free_(yylval_token);
                    return Some(Tok::Elif);
                }
                if streq_(yylval_token, "%endif") {
                    free_(yylval_token);
                    return Some(Tok::Endif);
                }
                free_(yylval_token);
                return Some(Tok::Error);
            }

            // Otherwise this is a token.
            let token = yylex_token(ps, ch);
            if token.is_null() {
                return Some(Tok::Error);
            }
            let yylval_token = token;

            if !libc::strchr(token, b'=' as i32).is_null() && yylex_is_var(*token, true) {
                let mut cp = token.add(1);
                while *cp != b'=' {
                    if !yylex_is_var(*cp, false) {
                        break;
                    }
                    cp = cp.add(1);
                }
                if *cp == b'=' {
                    return Some(Tok::Equals(NonNull::new(yylval_token)));
                }
            }
            return Some(Tok::Token(NonNull::new(yylval_token)));
        }

        None
    }
}

unsafe fn yylex_format(ps: &mut cmd_parse_state) -> Option<NonNull<u8>> {
    let mut brackets = 1;
    let mut buf = Vec::new();

    'error: {
        yylex_append(&mut buf, b"#{");
        loop {
            let mut ch = yylex_getc(ps);
            if ch == libc::EOF || ch == '\n' as i32 {
                break 'error;
            }
            if ch == '#' as i32 {
                ch = yylex_getc(ps);
                if ch == libc::EOF || ch == '\n' as i32 {
                    break 'error;
                }
                if ch == '{' as i32 {
                    brackets += 1;
                }
                yylex_append1(&mut buf, b'#');
            } else if (ch == '}' as i32)
                && brackets != 0
                && ({
                    brackets -= 1;
                    brackets == 0
                })
            {
                yylex_append1(&mut buf, ch as u8);
                break;
            }
            yylex_append1(&mut buf, ch as u8);
        }
        if brackets != 0 {
            break 'error;
        }

        buf.push(b'\0');
        // log_debug("%s: %s", __func__, buf.as_ptr());
        return NonNull::new(Box::leak(buf.into_boxed_slice()).as_mut_ptr());
    } // error:

    None
}

unsafe fn yylex_token_variable(ps: &mut cmd_parse_state, buf: &mut Vec<u8>) -> bool {
    unsafe {
        let mut namelen: usize = 0;
        let mut name: [u8; 1024] = [0; 1024];
        const SIZEOF_NAME: usize = 1024;
        let mut brackets = 0;

        let mut ch = yylex_getc(ps);
        if ch == libc::EOF {
            return false;
        }
        if ch == '{' as i32 {
            brackets = 1;
        } else {
            if !yylex_is_var(ch as u8, true) {
                yylex_append1(buf, b'$');
                yylex_ungetc(ps, ch);
                return true;
            }
            name[namelen] = ch as u8;
            namelen += 1;
        }

        loop {
            ch = yylex_getc(ps);
            if brackets != 0 && ch == '}' as i32 {
                break;
            }
            if ch == libc::EOF || !yylex_is_var(ch as u8, false) {
                if brackets == 0 {
                    yylex_ungetc(ps, ch);
                    break;
                }
                yyerror!(ps, "invalid environment variable");
                return false;
            }
            if namelen == SIZEOF_NAME - 2 {
                yyerror!(ps, "environment variable is too long");
                return false;
            }
            name[namelen] = ch as u8;
            namelen += 1;
        }
        name[namelen] = b'\0';

        let envent = environ_find(GLOBAL_ENVIRON, (&raw const name).cast());
        if !envent.is_null()
            && let Some(value) = (*envent).value()
        {
            // log_debug("%s: %s -> %s", __func__, name, value);
            yylex_append(buf, value);
        }
        true
    }
}

unsafe fn yylex_token_tilde(ps: &mut cmd_parse_state, buf: &mut Vec<u8>) -> bool {
    unsafe {
        let mut home = null();
        let mut namelen: usize = 0;
        let mut name: [u8; 1024] = [0; 1024];
        const SIZEOF_NAME: usize = 1024;

        loop {
            let ch = yylex_getc(ps);
            if ch == libc::EOF || !libc::strchr(c!("/ \t\n\"'"), ch).is_null() {
                yylex_ungetc(ps, ch);
                break;
            }
            if namelen == SIZEOF_NAME - 2 {
                yyerror!(ps, "user name is too long");
                return false;
            }
            name[namelen] = ch as u8;
            namelen += 1;
        }
        name[namelen] = b'\0';

        if name[0] == b'\0' {
            let envent = environ_find(GLOBAL_ENVIRON, c!("HOME"));
            if let Some(value) = (!envent.is_null())
                .then(|| (*envent).value_ptr())
                .filter(|value| !value.is_null())
                && *value != b'\0'
            {
                home = value;
            } else if let Some(pw) = NonNull::new(libc::getpwuid(libc::getuid())) {
                home = (*pw.as_ptr()).pw_dir.cast();
            }
        } else if let Some(pw) = NonNull::new(libc::getpwnam((&raw const name).cast())) {
            home = (*pw.as_ptr()).pw_dir.cast();
        }
        if home.is_null() {
            return false;
        }

        // log_debug("%s: ~%s -> %s", __func__, name, home);
        let home_len = strlen(home);
        yylex_append(buf, core::slice::from_raw_parts(home, home_len));
        true
    }
}

unsafe fn yylex_token(ps: &mut cmd_parse_state, mut ch: i32) -> *mut u8 {
    unsafe {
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

        'error: {
            'aloop: loop {
                'next: {
                    'skip: {
                        // EOF or \n are always the end of the token.
                        if ch == libc::EOF {
                            // log_debug("%s: end at EOF", __func__);
                            break 'aloop;
                        }
                        if state == State::None && ch == '\r' as i32 {
                            ch = yylex_getc(ps);
                            if ch != '\n' as i32 {
                                yylex_ungetc(ps, ch);
                                ch = '\r' as i32;
                            }
                        }
                        if state == State::None && ch == '\n' as i32 {
                            // log_debug("%s: end at EOL", __func__);
                            break 'aloop;
                        }

                        // Whitespace or ; or } ends a token unless inside quotes.
                        if state == State::None && (ch == ' ' as i32 || ch == '\t' as i32) {
                            // log_debug("%s: end at WS", __func__);
                            break 'aloop;
                        }
                        if state == State::None && (ch == ';' as i32 || ch == '}' as i32) {
                            // log_debug("%s: end at %c", __func__, ch);
                            break 'aloop;
                        }

                        // Spaces and comments inside quotes after \n are removed but
                        // the \n is left.
                        if ch == '\n' as i32 && state != State::None {
                            ps.input.as_ref().unwrap().next_line();
                            yylex_append1(&mut buf, b'\n');
                            while ({
                                ch = yylex_getc(ps);
                                ch == b' ' as i32
                            }) || ch == '\t' as i32
                            {}
                            if ch != '#' as i32 {
                                continue 'aloop;
                            }
                            ch = yylex_getc(ps);
                            if !libc::strchr(c!(",#{}:"), ch).is_null() {
                                yylex_ungetc(ps, ch);
                                ch = '#' as i32;
                            } else {
                                while {
                                    ch = yylex_getc(ps);
                                    ch != '\n' as i32 && ch != libc::EOF
                                } { /* nothing */ }
                            }
                            continue 'aloop;
                        }

                        // \ ~ and $ are expanded except in single quotes.
                        if ch == '\\' as i32 && state != State::SingleQuotes {
                            if !yylex_token_escape(ps, &mut buf) {
                                break 'error;
                            }
                            break 'skip;
                        }
                        if ch == '~' as i32 && last != state && state != State::SingleQuotes {
                            if !yylex_token_tilde(ps, &mut buf) {
                                break 'error;
                            }
                            break 'skip;
                        }
                        if ch == '$' as i32 && state != State::SingleQuotes {
                            if !yylex_token_variable(ps, &mut buf) {
                                break 'error;
                            }
                            break 'skip;
                        }
                        if ch == '}' as i32 && state == State::None {
                            break 'error; /* unmatched (matched ones were handled) */
                        }

                        // ' and " starts or end quotes (and is consumed).
                        if ch == '\'' as i32 {
                            if state == State::None {
                                state = State::SingleQuotes;
                                break 'next;
                            }
                            if state == State::SingleQuotes {
                                state = State::None;
                                break 'next;
                            }
                        }
                        if ch == b'"' as i32 {
                            if state == State::None {
                                state = State::DoubleQuotes;
                                break 'next;
                            }
                            if state == State::DoubleQuotes {
                                state = State::None;
                                break 'next;
                            }
                        }

                        // Otherwise add the character to the buffer.
                        yylex_append1(&mut buf, ch as u8);
                    }
                    // skip:
                    last = state;
                }
                // next:
                ch = yylex_getc(ps);
            }
            yylex_ungetc(ps, ch);

            buf.push(b'\0');
            // log_debug("%s: %s", __func__, buf.as_ptr());
            return Box::leak(buf.into_boxed_slice()).as_mut_ptr();
        } // error:

        null_mut()
    }
}

unsafe fn yylex_token_escape(ps: &mut cmd_parse_state, buf: &mut Vec<u8>) -> bool {
    unsafe {
        #[cfg(not(target_os = "macos"))]
        const SIZEOF_M: usize = libc::_SC_MB_LEN_MAX as usize;

        // TODO determine a more stable way to get this value on mac
        #[cfg(target_os = "macos")]
        const SIZEOF_M: usize = 6; // compiled and printed constant from C

        let mut tmp: u32 = 0;
        let mut s: [u8; 9] = [0; 9];
        let mut m: [u8; SIZEOF_M] = [0; SIZEOF_M];
        let size: usize;
        let type_: i32;

        'unicode: {
            let mut ch = yylex_getc(ps);

            if ch >= '4' as i32 && ch <= '7' as i32 {
                yyerror!(ps, "invalid octal escape");
                return false;
            }
            if ch >= '0' as i32 && ch <= '3' as i32 {
                let o2 = yylex_getc(ps);
                if o2 >= '0' as i32 && o2 <= '7' as i32 {
                    let o3 = yylex_getc(ps);
                    if o3 >= '0' as i32 && o3 <= '7' as i32 {
                        ch = 64 * (ch - '0' as i32) + 8 * (o2 - '0' as i32) + (o3 - '0' as i32);
                        yylex_append1(buf, ch as u8);
                        return true;
                    }
                }
                yyerror!(ps, "invalid octal escape");
                return false;
            }

            if ch == libc::EOF {
                return false;
            }

            match ch as u8 as char {
                'a' => ch = '\x07' as i32,
                'b' => ch = '\x08' as i32,
                'e' => ch = '\x1B' as i32,
                'f' => ch = '\x0C' as i32,
                's' => ch = ' ' as i32,
                'v' => ch = '\x0B' as i32,
                'r' => ch = '\r' as i32,
                'n' => ch = '\n' as i32,
                't' => ch = '\t' as i32,
                'u' => {
                    type_ = 'u' as i32;
                    size = 4;
                    break 'unicode;
                }
                'U' => {
                    type_ = 'U' as i32;
                    size = 8;
                    break 'unicode;
                }
                _ => (),
            }

            yylex_append1(buf, ch as u8);
            return true;
        } // unicode:
        for slot in s.iter_mut().take(size) {
            let ch = yylex_getc(ps);
            if ch == libc::EOF || ch == '\n' as i32 {
                return false;
            }
            if !(ch as u8).is_ascii_hexdigit() {
                yyerror!(ps, "invalid \\{} argument", type_ as u8 as char);
                return false;
            }
            *slot = ch as u8;
        }
        s[size] = b'\0';

        if (size == 4 && libc::sscanf((&raw mut s).cast(), c"%4x".as_ptr(), &raw mut tmp) != 1)
            || (size == 8 && libc::sscanf((&raw mut s).cast(), c"%8x".as_ptr(), &raw mut tmp) != 1)
        {
            yyerror!(ps, "invalid \\{} argument", type_ as u8 as char);
            return false;
        }
        let mlen = wctomb((&raw mut m).cast(), tmp as i32);
        if mlen <= 0 || mlen > SIZEOF_M as i32 {
            yyerror!(ps, "invalid \\{} argument", type_ as u8 as char);
            return false;
        }
        yylex_append(buf, &m[..mlen as usize]);

        true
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
            Err(error) => {
                // SAFETY: the parser gives a C string that the caller frees.
                unsafe {
                    let text = format!("error: {}", _s(error));
                    free_(error);
                    text
                }
            }
        }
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
