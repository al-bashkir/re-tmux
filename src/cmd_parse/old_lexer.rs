//! The lexer as it was before it worked on bytes (C strings and `i32` characters), kept for a
//! test that runs it and the new lexer on the same inputs and compares what they make.

use super::*;

/// What the old lexer made: the text of a word is a C string that the receiver frees.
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
    /// Make the token of the new lexer: copy the text and free the C string.
    fn into_tok(self) -> lexer::Tok {
        fn take(text: Option<NonNull<u8>>) -> Vec<u8> {
            let Some(text) = text else {
                return Vec::new();
            };
            // SAFETY: the lexer gives a C string that nothing else frees.
            unsafe {
                let bytes = CStr::from_ptr(text.as_ptr().cast()).to_bytes().to_vec();
                free_(text.as_ptr());
                bytes
            }
        }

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

use RawTok as Tok;

/// The state of the old lexer.
#[derive(Default)]
struct OldState<'a> {
    f: Option<&'a mut std::io::BufReader<std::fs::File>>,
    unget_buf: Option<i32>,

    buf: Option<&'a [u8]>,
    off: usize,

    condition: i32,
    eol: i32,
    eof: i32,
    input: Option<&'a cmd_parse_input<'a>>,
    escapes: u32,

    error: *mut u8,
}

macro_rules! yyerror {
   ($ps:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        yyerror_(&mut *$ps, format_args!($fmt $(, $args)*))
    };
}
fn yyerror_(ps: &mut OldState, args: std::fmt::Arguments) -> i32 {
    if !ps.error.is_null() {
        return 0;
    }

    let error = args.to_string();

    ps.error = cmd_parse_get_error(
        ps.input.and_then(|pi| pi.file),
        ps.input.map_or(0, |pi| pi.line.get()),
        error.as_bytes(),
    )
    .into_raw()
    .cast();
    0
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

fn yylex_getc1(ps: &mut OldState) -> i32 {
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

fn yylex_ungetc(ps: &mut OldState, ch: i32) {
    if let Some(_f) = ps.f.as_mut() {
        ps.unget_buf = Some(ch);
    } else if ps.off > 0 && ch != libc::EOF {
        ps.off -= 1;
    }
}

fn yylex_getc(ps: &mut OldState) -> i32 {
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

unsafe fn yylex_get_word(ps: &mut OldState, mut ch: i32) -> *mut u8 {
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
        Box::leak(buf.into_boxed_slice()).as_mut_ptr()
    }
}

unsafe fn yylex_(ps: &mut OldState) -> Option<Tok> {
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
                if ps.eof != 0 {
                    break;
                }
                ps.eof = 1;
                return Some(Tok::Newline);
            }

            if ch == ' ' as i32 || ch == '\t' as i32 {
                continue;
            }

            if ch == '\r' as i32 {
                ch = yylex_getc(ps);
                if ch != '\n' as i32 {
                    yylex_ungetc(ps, ch);
                    ch = '\r' as i32;
                }
            }
            if ch == '\n' as i32 {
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

unsafe fn yylex_format(ps: &mut OldState) -> Option<NonNull<u8>> {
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
        return NonNull::new(Box::leak(buf.into_boxed_slice()).as_mut_ptr());
    }

    None
}

unsafe fn yylex_token_variable(ps: &mut OldState, buf: &mut Vec<u8>) -> bool {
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
            yylex_append(buf, value);
        }
        true
    }
}

unsafe fn yylex_token_tilde(ps: &mut OldState, buf: &mut Vec<u8>) -> bool {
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

        let home_len = strlen(home);
        yylex_append(buf, core::slice::from_raw_parts(home, home_len));
        true
    }
}

unsafe fn yylex_token(ps: &mut OldState, mut ch: i32) -> *mut u8 {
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
                        if ch == libc::EOF {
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
                            break 'aloop;
                        }

                        if state == State::None && (ch == ' ' as i32 || ch == '\t' as i32) {
                            break 'aloop;
                        }
                        if state == State::None && (ch == ';' as i32 || ch == '}' as i32) {
                            break 'aloop;
                        }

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
            return Box::leak(buf.into_boxed_slice()).as_mut_ptr();
        } // error:

        null_mut()
    }
}

unsafe fn yylex_token_escape(ps: &mut OldState, buf: &mut Vec<u8>) -> bool {
    unsafe {
        #[cfg(not(target_os = "macos"))]
        const SIZEOF_M: usize = libc::_SC_MB_LEN_MAX as usize;

        #[cfg(target_os = "macos")]
        const SIZEOF_M: usize = 6;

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

/// What a lexer made for one input: every token with the line of the input after it, then the
/// error text and the line at the end.
#[derive(Debug, Eq, PartialEq)]
struct Trace {
    tokens: Vec<(String, u32)>,
    error: Option<Vec<u8>>,
    line: u32,
}

/// The most tokens that a trace has: a lexer that gives more is stuck.
const MAX_TOKENS: usize = 4096;

/// Take an error text that a lexer made.
fn take_error(error: *mut u8) -> Option<Vec<u8>> {
    // SAFETY: the lexers give a C string that the caller frees, or null.
    unsafe {
        let text = cstr_bytes(error).map(<[u8]>::to_vec);
        free_(error);
        text
    }
}

/// Run the old lexer on a string or a file, with an input that has `file` as its name.
fn run_old(buf: Option<&[u8]>, f: Option<&mut std::io::BufReader<std::fs::File>>) -> Trace {
    let pi = cmd_parse_input {
        file: Some(b"f"),
        ..Default::default()
    };
    let mut ps = OldState {
        input: Some(&pi),
        buf,
        f,
        ..Default::default()
    };
    let mut tokens = Vec::new();
    // SAFETY: the tokens are made, shown and freed here.
    while let Some(tok) = unsafe { yylex_(&mut ps) } {
        tokens.push((format!("{:?}", tok.into_tok()), pi.line.get()));
        if tokens.len() == MAX_TOKENS {
            break;
        }
    }
    Trace {
        tokens,
        error: take_error(ps.error),
        line: pi.line.get(),
    }
}

/// Run the new lexer in the same way.
fn run_new(buf: Option<&[u8]>, f: Option<&mut std::io::BufReader<std::fs::File>>) -> Trace {
    let pi = cmd_parse_input {
        file: Some(b"f"),
        ..Default::default()
    };
    let mut ps = cmd_parse_state {
        input: Some(&pi),
        buf,
        f,
        ..Default::default()
    };
    let mut tokens = Vec::new();
    while let Some(tok) = super::yylex_(&mut ps) {
        tokens.push((format!("{tok:?}"), pi.line.get()));
        if tokens.len() == MAX_TOKENS {
            break;
        }
    }
    Trace {
        tokens,
        error: take_error(ps.error),
        line: pi.line.get(),
    }
}

/// The variables and the locale that the lexers read. Done once for all tests.
fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: the tests set the environment before any lexer reads it, and nothing else in
        // the tests uses `GLOBAL_ENVIRON`. The locale names are C strings.
        unsafe {
            GLOBAL_ENVIRON = environ_create().as_ptr();
            let env = &mut *GLOBAL_ENVIRON;
            env.set(b"HOME", environ_flags::empty(), b"/home/test");
            env.set(b"FOO", environ_flags::empty(), b"bar baz");
            env.set(b"EMPTY", environ_flags::empty(), b"");
            env.set(b"_x1", environ_flags::empty(), b"\xff\xc3\xa9");
            env.clear(b"GONE");
            if libc::setlocale(libc::LC_CTYPE, c!("C.UTF-8")).is_null() {
                libc::setlocale(libc::LC_CTYPE, c!("en_US.UTF-8"));
            }
        }
    });
}

/// Compare the lexers on a string. Gives the number of tokens.
fn compare_buffer(input: &[u8]) -> usize {
    let old = run_old(Some(input), None);
    let new = run_new(Some(input), None);
    assert_eq!(old, new, "input {:?}", String::from_utf8_lossy(input));
    old.tokens.len()
}

/// Compare the lexers on a file with the text.
fn compare_file(input: &[u8], name: &std::path::Path) {
    std::fs::write(name, input).unwrap();
    let open = || std::io::BufReader::new(std::fs::File::open(name).unwrap());
    let old = run_old(None, Some(&mut open()));
    let new = run_new(None, Some(&mut open()));
    assert_eq!(old, new, "file {:?}", String::from_utf8_lossy(input));
}

/// A generator of numbers (xorshift): the same inputs in every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The pieces that the random inputs are made of: the characters and the words that the lexer
/// looks at, bytes over 0x7f, and NUL.
const PIECES: &[&[u8]] = &[
    b"a",
    b"b",
    b"z",
    b"A",
    b"0",
    b"1",
    b"7",
    b"8",
    b"9",
    b"x",
    b"_",
    b"=",
    b"-",
    b"/",
    b".",
    b" ",
    b" ",
    b"\t",
    b"\n",
    b"\n",
    b"\r",
    b"\r\n",
    b";",
    b"{",
    b"}",
    b"#",
    b"#{",
    b"#,",
    b"#:",
    b"%",
    b"%if ",
    b"%elif ",
    b"%else",
    b"%endif",
    b"%hidden ",
    b"%1",
    b"%%",
    b"%x",
    b"$",
    b"${",
    b"$FOO",
    b"${FOO}",
    b"$EMPTY",
    b"$GONE",
    b"$_x1",
    b"${_x1}",
    b"$1",
    b"${",
    b"}",
    b"~",
    b"~root",
    b"~nosuchuser",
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
    b"\\ud800",
    b"\\uZZZZ",
    b"\\0",
    b"\\000",
    b"\\101",
    b"\\377",
    b"\\400",
    b"\\4",
    b"\\a",
    b"\\b",
    b"\\e",
    b"\\f",
    b"\\s",
    b"\\v",
    b"\\r",
    b"\\n",
    b"\\t",
    b"\\q",
    b"\\\r\n",
    b"\0",
    b"\x80",
    b"\xff",
    b"\xc3\xa9",
    b"\xe4\xb8\xad",
    b"A=b",
    b"FOO=1 ",
    b"1A=b",
    b"A-B=c",
    b"A=",
];

#[test]
fn the_new_lexer_makes_what_the_old_lexer_made() {
    setup();
    let mut count = 0;
    let mut tokens = 0;

    // The files of the regress suite are many strings with quotes, escapes, braces and $.
    let regress = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("regress");
    let mut files = Vec::new();
    for dir in [regress.clone(), regress.join("conf")] {
        if let Ok(entries) = std::fs::read_dir(dir) {
            files.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    files.sort();
    for path in files.iter().filter(|path| path.is_file()) {
        let Ok(text) = std::fs::read(path) else {
            continue;
        };
        tokens += compare_buffer(&text);
        count += 1;
        for line in text.split(|b| *b == b'\n') {
            tokens += compare_buffer(line);
            count += 1;
        }
    }

    // Strings that the regress scripts and the manual give to the parser.
    let strings: &[&[u8]] = &[
        b"",
        b"display -p 'a b' \"c d\" e\\ f",
        b"bind -n M-x if -F '#{==:#{pane_mode},copy-mode}' { send -X cancel } { copy-mode }",
        b"%if #{==:1,1}\nset -g a b\n%else\nset -g a c\n%endif",
        b"%if #{?#{==:#{a},b},1,0}\nx\n%endif",
        b"%if \"#{==:a,a}\" x %elif 1 y %else z %endif",
        b"%hidden FOO=bar\nset -g @a \"$FOO\"",
        b"FOO=\"a b\" display ${FOO}",
        b"set -g @a 'it''s'\nset -g @b \"a\nb\"",
        b"set -g @a \"line1\n  # comment\n  line2\n\t#{x}\n #, y\"",
        b"display \\; display \\\\; display",
        b"a \\\nb\nc \\\\\nd\ne \\\\\\\nf",
        b"display \"\\u00e9 \\U0001F600 \\101 \\x\"",
        b"display ~ ~/x ~root \"~\" '~' a~b",
        b"display $HOME \"$HOME\" '$HOME' ${HOME}x $",
        b"display a\r\nb\rc\r\n\r\n",
        b"{ { } } }",
        b"# comment\n#{x}\n%if 1\n#{x}\n%endif",
        b"%if #{a\n%endif",
        b"%if #{a#}b}\nx\n%endif",
        b"%if #{a##{b}}\nx\n%endif",
        b"%elif",
        b"%x",
        b"%%",
        b"%12",
        b"a\0b c\0",
        b"\0",
        b"\xff \xff\"\xff\"",
        b"\"a\\",
        b"\\",
        b"\\u12",
        b"\\U1234567",
        b"~\xff",
        b"$\xff ${\xff}",
    ];
    for input in strings {
        tokens += compare_buffer(input);
        count += 1;
    }

    // Inputs made at random from the pieces.
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..200_000 {
        let mut input = Vec::new();
        for _ in 0..random.below(14) {
            if random.below(10) == 0 {
                input.push(random.next() as u8);
            } else {
                input.extend_from_slice(PIECES[random.below(PIECES.len())]);
            }
        }
        tokens += compare_buffer(&input);
        count += 1;
    }

    // The same strings from a file: the old lexer and the new one read the file byte by byte.
    let name = std::env::temp_dir().join(format!("retmux-lexer-{}", std::process::id()));
    for input in strings {
        compare_file(input, &name);
        count += 1;
    }
    for _ in 0..3000 {
        let mut input = Vec::new();
        for _ in 0..random.below(14) {
            input.extend_from_slice(PIECES[random.below(PIECES.len())]);
        }
        compare_file(&input, &name);
        count += 1;
    }
    _ = std::fs::remove_file(&name);

    c_println!("{count} inputs, {tokens} tokens");
    assert!(count > 200_000);
}
