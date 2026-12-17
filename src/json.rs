// Copyright (c) 2026 Dane Jensen <dhcjensen@gmail.com>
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
//
// Parse a subset of JSON. The subset accepted is:
//
// - Arrays may only hold objects.
// - The top-level value must be an object.
// - Numbers are 64-bit signed integers in base 10; there are no fractions and
//   no exponents.
// - There is no null, and a string may not be empty.
// - Escapes are validated but not decoded.
// - A key may not appear twice in the same object. Note that because escapes
//   are not decoded, duplicate keys may go undetected.
// - Objects may only be parsed to a fixed maximum depth.
//
// The input is first split into tokens and the tokens are then parsed. The
// tokenizer is as lax as the C one (a value is read up to the next comma,
// bracket, brace or white space), so the error texts and the places they point
// at are the same as in tmux 3.8.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

const ERROR_CTX_LEN: usize = 8;
const PARSE_DEPTH_MAX: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenType {
    OpenObject,
    CloseObject,
    OpenArray,
    CloseArray,
    Comma,
    Colon,
    Quote,
    Value,
    Eof,
}

#[derive(Clone, Copy, Debug)]
struct Token {
    ty: TokenType,
    offset: usize,
    len: usize,
}

impl Token {
    const EOF: Token = Token {
        ty: TokenType::Eof,
        offset: 0,
        len: 0,
    };
}

/// A parsed JSON value. Strings keep their escapes as written and an object
/// keeps its keys in byte order.
#[derive(Debug, PartialEq, Eq)]
pub enum JsonNode {
    String(Vec<u8>),
    Number(i64),
    Boolean(bool),
    Object(BTreeMap<Vec<u8>, JsonNode>),
    Array(Vec<JsonNode>),
}

/// Read a byte of the input, with a NUL after the end like a C string.
fn byte_at(input: &[u8], i: usize) -> u8 {
    input.get(i).copied().unwrap_or(0)
}

/// Same set as C isspace.
pub(crate) fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | 0x09..=0x0d)
}

/// Build an error text: the reason and up to eight bytes of the input from the
/// place of the error.
fn json_error(reason: &str, input: &[u8], loc: usize) -> String {
    let rest = input.get(loc..).unwrap_or_default();
    if rest.is_empty() {
        return reason.to_string();
    }
    let ellipsis = if rest.len() > ERROR_CTX_LEN {
        "..."
    } else {
        ""
    };
    let ctx = &rest[..rest.len().min(ERROR_CTX_LEN)];
    format!("{reason}: {}{ellipsis}", String::from_utf8_lossy(ctx))
}

/// The token a byte starts, or None for white space that is skipped. Inside a
/// string everything but the closing quote is a value.
fn classify(c: u8, in_string: bool) -> Option<TokenType> {
    if in_string && c != b'"' {
        Some(TokenType::Value)
    } else if matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
        None
    } else {
        Some(punctuation(c))
    }
}

fn punctuation(c: u8) -> TokenType {
    match c {
        b'{' => TokenType::OpenObject,
        b'}' => TokenType::CloseObject,
        b'[' => TokenType::OpenArray,
        b']' => TokenType::CloseArray,
        b'"' => TokenType::Quote,
        b':' => TokenType::Colon,
        b',' => TokenType::Comma,
        _ => TokenType::Value,
    }
}

/// The length of a string body: up to the closing quote, which has to follow
/// valid escapes only and no control character.
fn scan_string(input: &[u8], loc: usize) -> Option<usize> {
    let mut scan = 0;
    loop {
        let c = byte_at(input, loc + scan);
        if c == b'"' {
            return Some(scan);
        }
        if c < 0x20 {
            return None;
        }
        scan += 1;
        if c != b'\\' {
            continue;
        }
        match byte_at(input, loc + scan) {
            b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => scan += 1,
            b'u' => {
                if !(1..=4).all(|i| byte_at(input, loc + scan + i).is_ascii_hexdigit()) {
                    return None;
                }
                scan += 5;
            }
            _ => return None,
        }
    }
}

/// The length of a number or boolean: up to a comma, bracket, brace or white
/// space.
fn scan_literal(input: &[u8], loc: usize) -> Option<usize> {
    let mut scan = 0;
    loop {
        if byte_at(input, loc + scan) == 0 {
            return None;
        }
        scan += 1;
        let c = byte_at(input, loc + scan);
        if matches!(c, b']' | b'}' | b',') || is_c_space(c) {
            return Some(scan);
        }
    }
}

/// Tokenize a value. What it is depends only on the previous token: a string
/// body after a quote, a number or boolean after a colon, else it is an error.
fn scan_value(input: &[u8], loc: usize, prev: Option<TokenType>) -> Option<usize> {
    match prev {
        Some(TokenType::Quote) => scan_string(input, loc),
        Some(TokenType::Colon) => scan_literal(input, loc),
        _ => None,
    }
}

/// Split the input into tokens. The end token has the offset of the start of
/// the last token read (or of the last white space), as in C.
fn tokenize(input: &[u8]) -> Result<Vec<Token>, String> {
    let mut toks: Vec<Token> = Vec::new();
    let mut in_string = false;
    let mut i = 0;
    let mut loc = 0;

    while i < input.len() {
        loc = i;
        let Some(ty) = classify(input[i], in_string) else {
            i += 1;
            continue;
        };
        let len = if ty == TokenType::Value {
            let prev = toks.last().map(|t| t.ty);
            scan_value(input, loc, prev)
                .ok_or_else(|| json_error("tokenization error", input, loc))?
        } else {
            1
        };
        toks.push(Token {
            ty,
            offset: loc,
            len,
        });
        if ty == TokenType::Quote {
            in_string = !in_string;
        }
        i += len;
    }
    toks.push(Token {
        ty: TokenType::Eof,
        offset: loc,
        len: 0,
    });
    Ok(toks)
}

struct Parser<'a> {
    input: &'a [u8],
    toks: Vec<Token>,
    pos: usize,
    depth: u32,
}

impl Parser<'_> {
    fn tok(&self, ahead: usize) -> Token {
        self.toks
            .get(self.pos + ahead)
            .copied()
            .unwrap_or(Token::EOF)
    }

    fn fail<T>(&self, reason: &str, tok: Token) -> Result<T, String> {
        Err(json_error(reason, self.input, tok.offset))
    }

    fn text(&self, tok: Token) -> &[u8] {
        self.input
            .get(tok.offset..tok.offset + tok.len)
            .unwrap_or_default()
    }

    /// Parse a quoted string and return the text between the quotes.
    fn parse_quoted(&mut self, reason: &str) -> Result<Vec<u8>, String> {
        let start = self.tok(0);
        if start.ty != TokenType::Quote || self.tok(1).ty != TokenType::Value {
            return self.fail(reason, start);
        }
        let value = self.tok(1);
        if self.tok(2).ty != TokenType::Quote {
            return self.fail(reason, start);
        }
        self.pos += 3;
        Ok(self.text(value).to_vec())
    }

    fn parse_number(&mut self) -> Result<JsonNode, String> {
        let tok = self.tok(0);
        let text = self.text(tok);
        let leading_zero = text.first() == Some(&b'0') && tok.len != 1;
        let negative_zero = text.starts_with(b"-0") && tok.len != 2;
        let num = std::str::from_utf8(text)
            .ok()
            .and_then(|s| s.parse::<i64>().ok());
        match num {
            Some(num) if !leading_zero && !negative_zero => {
                self.pos += 1;
                Ok(JsonNode::Number(num))
            }
            _ => self.fail("invalid number", tok),
        }
    }

    fn parse_boolean(&mut self) -> Result<JsonNode, String> {
        let tok = self.tok(0);
        let boolean = match self.text(tok) {
            b"true" => true,
            b"false" => false,
            _ => return self.fail("invalid boolean", tok),
        };
        self.pos += 1;
        Ok(JsonNode::Boolean(boolean))
    }

    /// A value token is a number if it starts with a digit or a minus sign and
    /// a digit, else it has to be a boolean.
    fn parse_literal(&mut self) -> Result<JsonNode, String> {
        let at = self.tok(0).offset;
        let first = byte_at(self.input, at);
        let is_number = first.is_ascii_digit()
            || (first == b'-' && byte_at(self.input, at + 1).is_ascii_digit());
        if is_number {
            self.parse_number()
        } else {
            self.parse_boolean()
        }
    }

    /// After a member: a comma followed by another member, or the close.
    fn parse_separator(&mut self, close: TokenType, reason: &str) -> Result<(), String> {
        let tok = self.tok(0);
        if tok.ty == TokenType::Comma {
            if self.tok(1).ty == close {
                return self.fail(reason, tok);
            }
            self.pos += 1;
        } else if tok.ty != close {
            return self.fail(reason, tok);
        }
        Ok(())
    }

    fn parse_field(&mut self) -> Result<JsonNode, String> {
        match self.tok(0).ty {
            TokenType::Quote => self.parse_quoted("invalid string").map(JsonNode::String),
            TokenType::Value => self.parse_literal(),
            TokenType::OpenObject => self.parse_object(),
            TokenType::OpenArray => self.parse_array(),
            _ => self.fail("unexpected value when parsing object", self.tok(0)),
        }
    }

    fn parse_object(&mut self) -> Result<JsonNode, String> {
        self.depth += 1;
        if self.depth > PARSE_DEPTH_MAX {
            return self.fail("parse depth exceeded", self.tok(0));
        }
        self.pos += 1;

        let mut fields = BTreeMap::new();
        while self.tok(0).ty != TokenType::CloseObject {
            let key = self.parse_quoted("invalid key")?;
            if fields.contains_key(&key) {
                return self.fail("duplicate key", self.tok(0));
            }
            if self.tok(0).ty != TokenType::Colon {
                return self.fail("missing colon", self.tok(0));
            }
            self.pos += 1;

            let field = self.parse_field()?;
            fields.insert(key, field);
            self.parse_separator(TokenType::CloseObject, "invalid object")?;
        }
        self.pos += 1;
        self.depth -= 1;
        Ok(JsonNode::Object(fields))
    }

    fn parse_array(&mut self) -> Result<JsonNode, String> {
        self.pos += 1;

        let mut members = Vec::new();
        while self.tok(0).ty != TokenType::CloseArray {
            if self.tok(0).ty != TokenType::OpenObject {
                return self.fail("invalid array member", self.tok(0));
            }
            members.push(self.parse_object()?);
            self.parse_separator(TokenType::CloseArray, "invalid array")?;
        }
        self.pos += 1;
        Ok(JsonNode::Array(members))
    }

    fn parse_tokens(&mut self) -> Result<JsonNode, String> {
        if self.tok(0).ty != TokenType::OpenObject {
            return self.fail("expected object", self.tok(0));
        }
        let jn = self.parse_object()?;
        if self.tok(0).ty != TokenType::Eof {
            return self.fail("unexpected trailing data", self.tok(0));
        }
        Ok(jn)
    }
}

/// Parse an input string into JSON. The input ends at a NUL byte, like a C
/// string. On error the text says what was wrong and where.
pub fn json_parse(input: &[u8]) -> Result<JsonNode, String> {
    let input = input.split(|&b| b == 0).next().unwrap_or_default();
    if input.is_empty() {
        return Err("empty input".to_string());
    }
    let toks = tokenize(input)?;
    Parser {
        input,
        toks,
        pos: 0,
        depth: 0,
    }
    .parse_tokens()
}

/// Append a node as JSON: no white space, keys in byte order, strings as
/// they were read.
fn json_string_append(out: &mut Vec<u8>, node: &JsonNode) {
    match node {
        JsonNode::String(s) => {
            out.push(b'"');
            out.extend_from_slice(s);
            out.push(b'"');
        }
        JsonNode::Number(n) => out.extend_from_slice(n.to_string().as_bytes()),
        JsonNode::Boolean(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        JsonNode::Object(fields) => append_list(out, *b"{}", fields.iter(), |out, (key, field)| {
            out.push(b'"');
            out.extend_from_slice(key);
            out.extend_from_slice(b"\":");
            json_string_append(out, field);
        }),
        JsonNode::Array(members) => append_list(out, *b"[]", members.iter(), json_string_append),
    }
}

/// Append the items between the two brackets, with a comma between them.
fn append_list<T>(
    out: &mut Vec<u8>,
    brackets: [u8; 2],
    items: impl Iterator<Item = T>,
    mut append: impl FnMut(&mut Vec<u8>, T),
) {
    out.push(brackets[0]);
    for (i, item) in items.enumerate() {
        if i != 0 {
            out.push(b',');
        }
        append(out, item);
    }
    out.push(brackets[1]);
}

/// Convert a node back to JSON.
pub fn json_to_string(node: &JsonNode) -> Vec<u8> {
    let mut out = Vec::new();
    json_string_append(&mut out, node);
    out
}

/// Find a field of an object node. None if the node is not an object or has no such field.
pub fn json_find<'a>(jn: &'a JsonNode, key: &str) -> Option<&'a JsonNode> {
    match jn {
        JsonNode::Object(fields) => fields.get(key.as_bytes()),
        _ => None,
    }
}

/// Find a field and read it with `get`. The errors say that the key is missing or what type it was
/// expected to have.
fn json_find_as<'a, T>(
    jn: &'a JsonNode,
    key: &str,
    expected: &str,
    get: impl FnOnce(&'a JsonNode) -> Option<T>,
) -> Result<T, String> {
    let field = json_find(jn, key).ok_or_else(|| format!("key \"{key}\" not found"))?;
    get(field).ok_or_else(|| format!("key \"{key}\" expected {expected}"))
}

/// The string value of a field of an object node, as written (escapes are not decoded).
pub fn json_find_string<'a>(jn: &'a JsonNode, key: &str) -> Result<&'a [u8], String> {
    json_find_as(jn, key, "a string", |field| match field {
        JsonNode::String(s) => Some(s.as_slice()),
        _ => None,
    })
}

/// The number value of a field of an object node.
pub fn json_find_number(jn: &JsonNode, key: &str) -> Result<i64, String> {
    json_find_as(jn, key, "a number", |field| match field {
        JsonNode::Number(n) => Some(*n),
        _ => None,
    })
}

/// The boolean value of a field of an object node.
pub fn json_find_boolean(jn: &JsonNode, key: &str) -> Result<bool, String> {
    json_find_as(jn, key, "a boolean", |field| match field {
        JsonNode::Boolean(b) => Some(*b),
        _ => None,
    })
}

/// A field of an object node that is an object itself.
pub fn json_find_object<'a>(jn: &'a JsonNode, key: &str) -> Result<&'a JsonNode, String> {
    json_find_as(jn, key, "an object", |field| match field {
        JsonNode::Object(_) => Some(field),
        _ => None,
    })
}

/// The members of a field of an object node that is an array.
pub fn json_find_array<'a>(jn: &'a JsonNode, key: &str) -> Result<&'a [JsonNode], String> {
    json_find_as(jn, key, "an array", |field| match field {
        JsonNode::Array(members) => Some(members.as_slice()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // In the test inputs and the results a ~ stands for a backslash.
    fn bs(s: &str) -> Vec<u8> {
        s.replace('~', "\\").into_bytes()
    }

    fn unbs(s: &str) -> String {
        s.replace('\\', "~")
    }

    fn ok(input: &str) -> String {
        let jn = json_parse(&bs(input)).expect("input is rejected");
        unbs(&String::from_utf8(json_to_string(&jn)).unwrap())
    }

    fn err(input: &str) -> String {
        unbs(&json_parse(&bs(input)).expect_err("input is accepted"))
    }

    // Objects nested n deep, each in the field x of the next, around an empty object.
    fn deep(n: usize) -> String {
        format!("{}{{}}{}", "{\"x\":".repeat(n - 1), "}".repeat(n - 1))
    }

    // The same with an array between each object.
    fn deep_array(n: usize) -> String {
        format!("{}{{}}{}", "{\"x\":[".repeat(n - 1), "]}".repeat(n - 1))
    }

    #[test]
    fn prints_without_white_space_and_sorts_keys() {
        assert_eq!(ok("{}"), "{}");
        assert_eq!(
            ok(r#" { "z":true, "a":-9223372036854775808, "m":[{}, {"x":false}] } "#),
            r#"{"a":-9223372036854775808,"m":[{},{"x":false}],"z":true}"#
        );
        assert_eq!(ok("\t{\n\"a\" :\r1 ,\"b\":[ ] }\n"), r#"{"a":1,"b":[]}"#);
        // Keys sort as bytes, like strcmp.
        assert_eq!(
            ok(r#"{"b":1,"a":2,"B":3,"_":5,"0":6,"a1":7}"#),
            r#"{"0":6,"B":3,"_":5,"a":2,"a1":7,"b":1}"#
        );
        assert_eq!(
            ok(r#"{"z":{"b":{"d":1,"c":2},"a":[{"y":1,"x":2},{}]},"y":"s"}"#),
            r#"{"y":"s","z":{"a":[{"x":2,"y":1},{}],"b":{"c":2,"d":1}}}"#
        );
    }

    #[test]
    fn numbers() {
        assert_eq!(
            ok(r#"{"max":9223372036854775807,"min":-9223372036854775808}"#),
            r#"{"max":9223372036854775807,"min":-9223372036854775808}"#
        );
        assert_eq!(
            ok(r#"{"a":0,"b":-0,"c":10,"d":-10}"#),
            r#"{"a":0,"b":0,"c":10,"d":-10}"#
        );
        for bad in [
            "00", "01", "-00", "-01", "1.0", "1.", "1e2", "1E2", "0x10", "1_0", "1a", "-1-", "1\"",
            "1:2", "1{", "1[",
        ] {
            let want = format!("invalid number: {bad}}}");
            assert_eq!(err(&format!("{{\"x\":{bad}}}")), want);
        }
        // Too big for 64 bits.
        assert_eq!(
            err(r#"{"x":9223372036854775808}"#),
            "invalid number: 92233720..."
        );
        assert_eq!(
            err(r#"{"x":-9223372036854775809}"#),
            "invalid number: -9223372..."
        );
        assert_eq!(
            err(r#"{"x":99999999999999999999}"#),
            "invalid number: 99999999..."
        );
        // Not a number at all: it has to be a boolean.
        for bad in ["-", "-a", ".5", "+1", "--1"] {
            let want = format!("invalid boolean: {bad}}}");
            assert_eq!(err(&format!("{{\"x\":{bad}}}")), want);
        }
    }

    #[test]
    fn booleans() {
        assert_eq!(ok(r#"{"a":true,"b":false}"#), r#"{"a":true,"b":false}"#);
        assert_eq!(
            ok("{\"a\":true\n,\"b\":false\t}"),
            r#"{"a":true,"b":false}"#
        );
        for bad in ["tru", "True", "falsee", "null", "x", "\u{e9}"] {
            let input = format!("{{\"x\":{bad}}}");
            assert_eq!(err(&input), format!("invalid boolean: {bad}}}"));
        }
        assert_eq!(err(r#"{"x":truefalse}"#), "invalid boolean: truefals...");
        // A value ends at white space, so the second part is not a value.
        assert_eq!(err(r#"{"x":tr ue}"#), "tokenization error: ue}");
    }

    #[test]
    fn strings_keep_their_escapes() {
        let input = r#"{"esc":"~"~~~/~b~f~n~r~t~u0041","unicode":"~u0123~uabcd~uABCD"}"#;
        assert_eq!(ok(input), input);
        assert_eq!(ok(r#"{"x":"{}[],: "}"#), r#"{"x":"{}[],: "}"#);
        // A surrogate pair, a lone surrogate and a NUL escape are only checked.
        let input = r#"{"x":"~uD83D~uDE00~uDE00~u0000~u00411"}"#;
        assert_eq!(ok(input), input);
        // The keys are not decoded either, so these two do not clash.
        assert_eq!(ok(r#"{"~u0041":1,"A":2}"#), r#"{"A":2,"~u0041":1}"#);
        assert_eq!(ok(r#"{"a~"b":"c~"d"}"#), r#"{"a~"b":"c~"d"}"#);
        // Bytes of any value above 0x1f go through, also if they are not UTF-8.
        let jn = json_parse(b"{\"x\":\"\xff\x7f\xc3\xa9\"}").unwrap();
        assert_eq!(json_to_string(&jn), b"{\"x\":\"\xff\x7f\xc3\xa9\"}");
    }

    #[test]
    fn bad_strings() {
        assert_eq!(err(r#"{"x":""}"#), r#"invalid string: ""}"#);
        assert_eq!(err(r#"{"":1}"#), r#"invalid key: "":1}"#);
        // The error is at the start of the string body.
        for bad in [
            "~q", "~x20", "~a", "~u123", "~u12", "~u1", "~u", "~u12x4", "~uGGGG",
        ] {
            let input = format!("{{\"x\":\"{bad}\"}}");
            let want = format!("tokenization error: {bad}\"}}");
            assert_eq!(err(&input), want);
        }
        assert_eq!(err(r#"{"x":"~"}"#), r#"tokenization error: ~"}"#);
        assert_eq!(err(r#"{"x":"~~~"}"#), r#"tokenization error: ~~~"}"#);
        assert_eq!(err(r#"{"x":"~"#), "tokenization error: ~");
        assert_eq!(
            err(r#"{"x":"unterminated}"#),
            "tokenization error: untermin..."
        );
        assert_eq!(
            err(r#"{"x":"unterminated"#),
            "tokenization error: untermin..."
        );
        assert_eq!(err(r#"{"x":""#), r#"invalid string: ""#);
        // A control character is not allowed in a string, but DEL is.
        assert_eq!(err("{\"x\":\"a\nb\"}"), "tokenization error: a\nb\"}");
        assert_eq!(err("{\"x\":\"a\tb\"}"), "tokenization error: a\tb\"}");
        assert_eq!(err("{\"x\":\"a\x01b\"}"), "tokenization error: a\x01b\"}");
        assert_eq!(ok("{\"x\":\"a\x7fb\"}"), "{\"x\":\"a\x7fb\"}");
        // The body of a string is read after any quote, also one that closes a string.
        assert_eq!(err(r#"{"x"y":1}"#), "tokenization error: :1}");
        assert_eq!(err(r#"{"x":"a"b"}"#), "tokenization error: }");
        assert_eq!(err(r#"{"x""y":1}"#), r#"missing colon: "y":1}"#);
        assert_eq!(err(r#"{"x"y"z":1}"#), r#"missing colon: y"z":1}"#);
        assert_eq!(err(r#"{"x":"a""b"}"#), r#"invalid object: "b"}"#);
        assert_eq!(err(r#"{"x":"a" "b"}"#), r#"invalid object: "b"}"#);
        // Format characters are not special.
        assert_eq!(
            ok(r##"{"x":"#{session_name}%H"}"##),
            r##"{"x":"#{session_name}%H"}"##
        );
    }

    #[test]
    fn shape_errors() {
        assert_eq!(err(""), "empty input");
        assert_eq!(err("   "), "expected object:  ");
        assert_eq!(err("[]"), "expected object: []");
        assert_eq!(err("[{}]"), "expected object: [{}]");
        assert_eq!(err("true"), "tokenization error: true");
        assert_eq!(err("\"s\""), "expected object: \"s\"");
        assert_eq!(err("{}{}"), "unexpected trailing data: {}");
        assert_eq!(err("{} x"), "tokenization error: x");
        assert_eq!(err(r#"{"x":{}}{}"#), "unexpected trailing data: {}");
        assert_eq!(err("{"), "invalid key: {");
        assert_eq!(err(&format!("{{x:{}}}", 1)), "tokenization error: x:1}");
        assert_eq!(err(r#"{"x" 1}"#), "tokenization error: 1}");
        assert_eq!(err(r#"{"x",1}"#), "tokenization error: 1}");
        assert_eq!(err(r#"{"x""#), "missing colon: \"");
        assert_eq!(err(r#"{"x":"#), "unexpected value when parsing object: :");
        assert_eq!(err(r#"{"x":}"#), "unexpected value when parsing object: }");
        assert_eq!(
            err(r#"{"x":,}"#),
            "unexpected value when parsing object: ,}"
        );
        assert_eq!(err(r#"{"x":1"#), "tokenization error: 1");
        assert_eq!(err(r#"{"x":1 "y":2}"#), "invalid object: \"y\":2}");
        assert_eq!(err(r#"{"x":1,,"y":2}"#), "invalid key: ,\"y\":2}");
        assert_eq!(err(r#"{"x":1,}"#), "invalid object: ,}");
        assert_eq!(err(r#"{,}"#), "invalid key: ,}");
        assert_eq!(err(r#"{"x":1,"#), "invalid key: ,");
        assert_eq!(err(r#"{"x":1, "#), "invalid key:  ");
        assert_eq!(err(r#"{"x":1,"x":2}"#), "duplicate key: :2}");
        assert_eq!(err(r#"{"a":1,"a"}"#), "duplicate key: }");
        assert_eq!(
            err(r#"{"a":1,"a":2,"b":3}"#),
            "duplicate key: :2,\"b\":3..."
        );
        assert_eq!(err(r#"{"x":{"#), "invalid key: {");
        assert_eq!(err(r#"{"x":{}"#), "invalid object: }");
        assert_eq!(err(r#"{"x":{"y":1,}}"#), "invalid object: ,}}");
        assert_eq!(err(r#"{"x":{}} trailing"#), "tokenization error: trailing");
    }

    #[test]
    fn arrays() {
        assert_eq!(
            ok(r#"{"x":[{},{"y":1},{"z":[{}]}]}"#),
            r#"{"x":[{},{"y":1},{"z":[{}]}]}"#
        );
        assert_eq!(err(r#"{"x":["#), "invalid array member: [");
        assert_eq!(err(r#"{"x":[}"#), "invalid array member: }");
        assert_eq!(err(r#"{"x":[{}"#), "invalid array: }");
        assert_eq!(err(r#"{"x":[{},}"#), "invalid array member: }");
        assert_eq!(err(r#"{"x":[{},]}"#), "invalid array: ,]}");
        assert_eq!(err(r#"{"x":[{}{}]}"#), "invalid array: {}]}");
        assert_eq!(err(r#"{"x":[{},,{}]}"#), "invalid array member: ,{}]}");
        assert_eq!(err(r#"{"x":[,]}"#), "invalid array member: ,]}");
        assert_eq!(
            err(r#"{"x":[{"y":}]}"#),
            "unexpected value when parsing object: }]}"
        );
        assert_eq!(err(r#"{"x":[{}]"#), "invalid object: ]");
        assert_eq!(err(r#"{"x":[{}],}"#), "invalid object: ,}");
        assert_eq!(err(r#"{"x":[{"y":1,}]}"#), "invalid object: ,}]}");
        assert_eq!(err(r#"{"x":[{"y":1}   ,   ]}"#), "invalid array: ,   ]}");
        // Only objects are members, and a value token is only read after a colon.
        assert_eq!(err(r#"{"x":["s"]}"#), "invalid array member: \"s\"]}");
        assert_eq!(err(r#"{"x":[[]]}"#), "invalid array member: []]}");
        assert_eq!(err(r#"{"x":[null]}"#), "tokenization error: null]}");
        assert_eq!(err(r#"{"x":[true]}"#), "tokenization error: true]}");
        assert_eq!(err(r#"{"x":[1]}"#), "tokenization error: 1]}");
    }

    #[test]
    fn error_context_is_8_bytes() {
        assert_eq!(err("abcdefg"), "tokenization error: abcdefg");
        assert_eq!(err("abcdefgh"), "tokenization error: abcdefgh");
        assert_eq!(err("abcdefghi"), "tokenization error: abcdefgh...");
        assert_eq!(err("[abcdefgh]"), "tokenization error: abcdefgh...");
        assert_eq!(err(r#"{"x":abcdefg}"#), "invalid boolean: abcdefg}");
        assert_eq!(err(r#"{"x":abcdefgh}"#), "invalid boolean: abcdefgh...");
        // The context is cut in bytes: a multibyte character may be cut in two.
        assert_eq!(
            err("{\"x\":\u{65e5}\u{672c}\u{8a9e}}"),
            "invalid boolean: \u{65e5}\u{672c}\u{fffd}..."
        );
    }

    #[test]
    fn depth_limit_is_200_objects() {
        for n in [1, 2, 100, 199, 200] {
            assert_eq!(ok(&deep(n)), deep(n));
            assert_eq!(ok(&deep_array(n)), deep_array(n));
        }
        // The error points at the 201st object.
        assert_eq!(err(&deep(201)), "parse depth exceeded: {}}}}}}}...");
        assert_eq!(err(&deep(202)), "parse depth exceeded: {\"x\":{}}...");
        assert_eq!(err(&deep(1000)), "parse depth exceeded: {\"x\":{\"x...");
        assert_eq!(err(&deep_array(201)), "parse depth exceeded: {}]}]}]}...");
        assert_eq!(err(&deep_array(202)), "parse depth exceeded: {\"x\":[{}...");
        assert_eq!(
            err(&deep_array(1000)),
            "parse depth exceeded: {\"x\":[{\"..."
        );
        // Siblings do not add up.
        let wide = format!("{{\"a\":{},\"b\":{}}}", deep(199), deep(199));
        assert_eq!(ok(&wide), wide);
        // Open objects with no close stop at the limit, not at a stack overflow.
        assert_eq!(
            err(&"{\"x\":".repeat(5000)),
            "parse depth exceeded: {\"x\":{\"x..."
        );
        assert_eq!(err(&"[".repeat(5000)), "expected object: [[[[[[[[...");
        assert_eq!(
            err(&"{\"x\":[".repeat(5000)),
            "parse depth exceeded: {\"x\":[{\"..."
        );
    }

    #[test]
    fn input_ends_at_a_nul() {
        assert_eq!(
            json_parse(b"{}\0junk"),
            Ok(JsonNode::Object(BTreeMap::new()))
        );
        assert_eq!(json_parse(b"\0{}"), Err("empty input".to_string()));
    }

    #[test]
    fn long_inputs() {
        let long = "a".repeat(20000);
        let input = format!("{{\"x\":\"{long}\"}}");
        assert_eq!(ok(&input), input);
        let input = format!("{{\"{long}\":1}}");
        assert_eq!(ok(&input), input);
        let many: String = (0..3000).map(|i| format!("\"k{i}\":[{{}}],")).collect();
        let jn = json_parse(format!("{{{many}\"z\":1}}").as_bytes()).unwrap();
        assert!(matches!(jn, JsonNode::Object(f) if f.len() == 3001));
    }

    #[test]
    fn find_gives_the_field_of_an_object_only() {
        let jn = json_parse(br#"{"s":"a","l":[{"n":1},{}]}"#).unwrap();
        assert_eq!(json_find(&jn, "s"), Some(&JsonNode::String(b"a".to_vec())));
        assert_eq!(json_find(&jn, "x"), None);
        assert_eq!(json_find(&jn, ""), None);
        let JsonNode::Array(members) = json_find(&jn, "l").unwrap() else {
            panic!("not an array")
        };
        assert_eq!(json_find(&members[0], "n"), Some(&JsonNode::Number(1)));
        assert_eq!(json_find(&members[1], "n"), None);
        assert_eq!(json_find(json_find(&jn, "s").unwrap(), "s"), None);
        assert_eq!(json_find(json_find(&jn, "l").unwrap(), "n"), None);
    }

    #[test]
    fn find_typed_fields() {
        let jn = json_parse(br#"{"s":"a~n","n":-7,"b":false,"o":{"k":true},"a":[{},{}]}"#).unwrap();
        assert_eq!(json_find_string(&jn, "s"), Ok(&b"a~n"[..]));
        assert_eq!(json_find_number(&jn, "n"), Ok(-7));
        assert_eq!(json_find_boolean(&jn, "b"), Ok(false));
        assert_eq!(
            json_find_boolean(json_find_object(&jn, "o").unwrap(), "k"),
            Ok(true)
        );
        assert_eq!(json_find_array(&jn, "a").map(<[JsonNode]>::len), Ok(2));
    }

    #[test]
    fn find_typed_errors_name_the_key_and_the_type() {
        let jn = json_parse(br#"{"s":"a","n":1,"b":true,"o":{},"a":[]}"#).unwrap();
        assert_eq!(
            json_find_string(&jn, "x"),
            Err("key \"x\" not found".to_string())
        );
        assert_eq!(
            json_find_number(&jn, "x"),
            Err("key \"x\" not found".to_string())
        );
        assert_eq!(
            json_find_boolean(&jn, "x"),
            Err("key \"x\" not found".to_string())
        );
        assert_eq!(
            json_find_object(&jn, "x").map(drop),
            Err("key \"x\" not found".to_string())
        );
        assert_eq!(
            json_find_array(&jn, "x"),
            Err("key \"x\" not found".to_string())
        );
        assert_eq!(
            json_find_string(&jn, "n"),
            Err("key \"n\" expected a string".to_string())
        );
        assert_eq!(
            json_find_number(&jn, "s"),
            Err("key \"s\" expected a number".to_string())
        );
        assert_eq!(
            json_find_boolean(&jn, "n"),
            Err("key \"n\" expected a boolean".to_string())
        );
        assert_eq!(
            json_find_object(&jn, "a").map(drop),
            Err("key \"a\" expected an object".to_string())
        );
        assert_eq!(
            json_find_array(&jn, "o"),
            Err("key \"o\" expected an array".to_string())
        );
        // A node that is not an object has no fields.
        assert_eq!(
            json_find_number(json_find(&jn, "s").unwrap(), "n"),
            Err("key \"n\" not found".to_string())
        );
    }
}
