#![forbid(unsafe_code)]
//! A small D-Bus client for the bus of the user manager of systemd: what retmux needs of `sd-bus`
//! to make one scope (connect, authenticate, `Hello`, `AddMatch`, one method call, and the
//! signals). The wire format is version 1 of the D-Bus specification: it is written little-endian,
//! and read in both byte orders. Only the types that the calls use are written (`s`, `o`, `g`,
//! `b`, `u`, arrays, structs and variants); a body is read with the `Reader`.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::{Duration, Instant};

use crate::sys::Errno;

/// The time that the authentication and the calls of the bus can take (`BUS_AUTH_TIMEOUT` and
/// `BUS_DEFAULT_TIMEOUT` of sd-bus).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(25);
/// The longest message that sd-bus reads (`BUS_MESSAGE_SIZE_MAX`).
const MESSAGE_SIZE_MAX: usize = 128 * 1024 * 1024;
/// The size of `sun_path` of Linux.
const SUN_PATH_LEN: usize = 108;

const METHOD_CALL: u8 = 1;
const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;
const SIGNAL: u8 = 4;

fn errno(e: &std::io::Error) -> Errno {
    Errno(e.raw_os_error().unwrap_or(::libc::EIO))
}

/// The bytes of a message in the form that the wire has them.
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer { buf: Vec::new() }
    }

    /// The bytes, which a body is made of.
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// Pad with zero bytes to a multiple of `n` bytes from the start of the message.
    fn align(&mut self, n: usize) {
        self.buf.resize(self.buf.len().next_multiple_of(n), 0);
    }

    fn byte(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn u32(&mut self, v: u32) {
        self.align(4);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// A boolean is a `u32` of 0 or 1.
    pub fn bool(&mut self, v: bool) {
        self.u32(u32::from(v));
    }

    /// A string or an object path: the length, the bytes and a NUL byte.
    pub fn string(&mut self, s: &[u8]) {
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s);
        self.byte(0);
    }

    /// A signature: the length as one byte, the characters and a NUL byte.
    pub fn signature(&mut self, s: &str) {
        self.byte(s.len() as u8);
        self.buf.extend_from_slice(s.as_bytes());
        self.byte(0);
    }

    /// The start of a struct or of a dictionary entry.
    pub fn begin_struct(&mut self) {
        self.align(8);
    }

    /// An array: the length of its elements in bytes, the padding to the alignment of the
    /// elements (it is there for an empty array too) and what `elements` writes.
    pub fn array(&mut self, element_alignment: usize, elements: impl FnOnce(&mut Writer)) {
        self.u32(0);
        let length_at = self.buf.len() - 4;
        self.align(element_alignment);
        let start = self.buf.len();
        elements(self);
        let length = (self.buf.len() - start) as u32;
        self.buf[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
    }
}

/// The reader of a body or of the fields of a header. An error is `EBADMSG`.
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    big_endian: bool,
}

impl<'a> Reader<'a> {
    /// A reader of a body that is little-endian.
    #[cfg(test)]
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader {
            data,
            pos: 0,
            big_endian: false,
        }
    }

    /// The number of bytes that were read.
    #[cfg(test)]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Skip to a multiple of `n` bytes from the start.
    pub fn align(&mut self, n: usize) -> Result<(), Errno> {
        self.pos = self.pos.next_multiple_of(n);
        if self.pos > self.data.len() {
            return Err(Errno(::libc::EBADMSG));
        }
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Errno> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len());
        let end = end.ok_or(Errno(::libc::EBADMSG))?;
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, Errno> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Result<u32, Errno> {
        self.align(4)?;
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| Errno(::libc::EBADMSG))?;
        Ok(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// A string or an object path. The NUL byte after it must be there.
    pub fn string(&mut self) -> Result<&'a [u8], Errno> {
        let len = self.u32()? as usize;
        let s = self.take(len)?;
        if self.byte()? != 0 {
            return Err(Errno(::libc::EBADMSG));
        }
        Ok(s)
    }

    pub fn signature(&mut self) -> Result<&'a [u8], Errno> {
        let len = usize::from(self.byte()?);
        let s = self.take(len)?;
        if self.byte()? != 0 {
            return Err(Errno(::libc::EBADMSG));
        }
        Ok(s)
    }
}

/// A message that the bus sent.
pub struct Message {
    kind: u8,
    pub path: Vec<u8>,
    pub interface: Vec<u8>,
    pub member: Vec<u8>,
    reply_serial: Option<u32>,
    pub signature: Vec<u8>,
    /// The name of an error reply.
    error_name: Vec<u8>,
    body: Vec<u8>,
    big_endian: bool,
}

impl Message {
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            data: &self.body,
            pos: 0,
            big_endian: self.big_endian,
        }
    }

    pub fn is_signal(&self) -> bool {
        self.kind == SIGNAL
    }

    /// The text of an error reply: the first string of its body, if it has one.
    fn error_message(&self) -> Option<Vec<u8>> {
        if !self.signature.starts_with(b"s") {
            return None;
        }
        self.reader().string().ok().map(<[u8]>::to_vec)
    }
}

/// The header of a message (the part that has a fixed place) and its length.
struct Header {
    big_endian: bool,
    kind: u8,
    body_len: usize,
    fields_len: usize,
}

impl Header {
    /// Read the 16 first bytes of a message. The length of the whole message is
    /// `16 + fields_len` rounded up to 8, plus `body_len`.
    fn parse(bytes: &[u8]) -> Result<Header, Errno> {
        let big_endian = match bytes[0] {
            b'l' => false,
            b'B' => true,
            _ => return Err(Errno(::libc::EBADMSG)),
        };
        if bytes[3] != 1 {
            return Err(Errno(::libc::EBADMSG));
        }
        let word = |at: usize| {
            let w: [u8; 4] = bytes[at..at + 4].try_into().unwrap_or_default();
            if big_endian {
                u32::from_be_bytes(w)
            } else {
                u32::from_le_bytes(w)
            }
        };
        Ok(Header {
            big_endian,
            kind: bytes[1],
            body_len: word(4) as usize,
            fields_len: word(12) as usize,
        })
    }

    fn total(&self) -> usize {
        (16 + self.fields_len).next_multiple_of(8) + self.body_len
    }
}

/// Make a message from its bytes (`bytes` is exactly one message).
fn decode(header: &Header, bytes: &[u8]) -> Result<Message, Errno> {
    let mut message = Message {
        kind: header.kind,
        path: Vec::new(),
        interface: Vec::new(),
        member: Vec::new(),
        reply_serial: None,
        signature: Vec::new(),
        error_name: Vec::new(),
        body: bytes[(16 + header.fields_len).next_multiple_of(8)..].to_vec(),
        big_endian: header.big_endian,
    };
    let mut fields = Reader {
        data: &bytes[..16 + header.fields_len],
        pos: 16,
        big_endian: header.big_endian,
    };
    while fields.pos < fields.data.len() {
        fields.align(8)?;
        let code = fields.byte()?;
        let value_type = fields.signature()?;
        match (code, value_type) {
            (1, b"o") => message.path = fields.string()?.to_vec(),
            (2, b"s") => message.interface = fields.string()?.to_vec(),
            (3, b"s") => message.member = fields.string()?.to_vec(),
            (5, b"u") => message.reply_serial = Some(fields.u32()?),
            (8, b"g") => message.signature = fields.signature()?.to_vec(),
            (4, b"s") => message.error_name = fields.string()?.to_vec(),
            // The destination and the sender.
            (6 | 7, b"s") => {
                fields.string()?;
            }
            // The number of descriptors.
            (9, b"u") => {
                fields.u32()?;
            }
            _ => return Err(Errno(::libc::EBADMSG)),
        }
    }
    Ok(message)
}

/// A method call.
pub struct Call<'a> {
    pub destination: &'a str,
    pub path: &'a str,
    pub interface: &'a str,
    pub member: &'a str,
    /// The types of the body.
    pub signature: &'a str,
    pub body: Vec<u8>,
}

/// The bytes of a method call with a serial number.
fn encode(serial: u32, call: &Call) -> Vec<u8> {
    let mut w = Writer::new();
    for byte in [b'l', METHOD_CALL, 0, 1] {
        w.byte(byte);
    }
    w.u32(call.body.len() as u32);
    w.u32(serial);
    w.array(8, |w| {
        let mut field = |code: u8, kind: &str, value: &str| {
            w.begin_struct();
            w.byte(code);
            w.signature(kind);
            if kind == "g" {
                w.signature(value);
            } else {
                w.string(value.as_bytes());
            }
        };
        field(1, "o", call.path);
        field(2, "s", call.interface);
        field(3, "s", call.member);
        field(6, "s", call.destination);
        if !call.signature.is_empty() {
            field(8, "g", call.signature);
        }
    });
    w.align(8);
    w.buf.extend_from_slice(&call.body);
    w.into_bytes()
}

/// Why a method call did not give a reply.
pub enum CallError {
    /// The connection or the time failed.
    Errno(Errno),
    /// The service answered with an error: its name, and the text that it gave, if it gave one.
    // shortcut: the name of the error is not mapped to an errno (sd-bus does this for the names
    // that it knows); the caller uses its text, or EIO. Upgrade if a caller needs the errno.
    Remote {
        name: Vec<u8>,
        text: Option<Vec<u8>>,
    },
}

impl CallError {
    /// The errno of the error: `EIO` for an error of the service.
    fn into_errno(self) -> Errno {
        match self {
            CallError::Errno(e) => e,
            CallError::Remote { .. } => Errno(::libc::EIO),
        }
    }
}

impl From<Errno> for CallError {
    fn from(e: Errno) -> CallError {
        CallError::Errno(e)
    }
}

/// An address of the bus that this client can connect to.
#[derive(Debug, PartialEq)]
enum Target {
    Path(Vec<u8>),
    Abstract(Vec<u8>),
}

/// One entry of an address, and the guid that it names.
struct Entry {
    target: Target,
    guid: Option<[u8; 16]>,
}

fn unhex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// `parse_address_key` of sd-bus: if the text at `*i` is `key=`, read the value to the next `;`
/// or `,` (the `%XX` escapes are decoded) and skip the `,`. The value is set once only.
fn parse_key(
    a: &[u8],
    i: &mut usize,
    key: &str,
    value: &mut Option<Vec<u8>>,
) -> Result<bool, Errno> {
    let Some(rest) = a[*i..].strip_prefix(key.as_bytes()) else {
        return Ok(false);
    };
    let Some(rest) = rest.strip_prefix(b"=") else {
        return Ok(false);
    };
    if value.is_some() {
        return Err(Errno(::libc::EINVAL));
    }
    let mut out = Vec::new();
    let mut j = 0;
    while !matches!(rest.get(j), None | Some(b';' | b',')) {
        if rest[j] == b'%' {
            let hex = |at: usize| rest.get(at).copied().and_then(unhex);
            let (Some(x), Some(y)) = (hex(j + 1), hex(j + 2)) else {
                return Err(Errno(::libc::EINVAL));
            };
            out.push(x << 4 | y);
            j += 3;
        } else {
            out.push(rest[j]);
            j += 1;
        }
    }
    if rest.get(j) == Some(&b',') {
        j += 1;
    }
    *i = a.len() - rest.len() + j;
    *value = Some(out);
    Ok(true)
}

/// `sd_id128_from_string`: 32 hexadecimal digits, or the form of a UUID with dashes.
fn parse_guid(s: &[u8]) -> Result<[u8; 16], Errno> {
    let digits: Vec<u8> = if s.len() == 36 && [8, 13, 18, 23].iter().all(|&d| s[d] == b'-') {
        s.iter().copied().filter(|&c| c != b'-').collect()
    } else {
        s.to_vec()
    };
    if digits.len() != 32 {
        return Err(Errno(::libc::EINVAL));
    }
    let mut id = [0u8; 16];
    for (byte, pair) in id.iter_mut().zip(digits.chunks(2)) {
        let (Some(x), Some(y)) = (unhex(pair[0]), unhex(pair[1])) else {
            return Err(Errno(::libc::EINVAL));
        };
        *byte = x << 4 | y;
    }
    Ok(id)
}

/// `parse_uid` for the keys `uid` and `gid`: only the check of the value.
fn check_id(value: &[u8]) -> Result<(), Errno> {
    let digits = std::str::from_utf8(value).ok().filter(|s| {
        !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && (!s.starts_with('0') || *s == "0")
    });
    match digits.map(str::parse::<u32>) {
        Some(Ok(id)) if id != 0xFFFF && id != u32::MAX => Ok(()),
        Some(Ok(_)) => Err(Errno(::libc::ENXIO)),
        Some(Err(_)) => Err(Errno(::libc::ERANGE)),
        None => Err(Errno(::libc::EINVAL)),
    }
}

/// `parse_unix_address` of sd-bus: the keys of one `unix:` entry, from `*i` to the next `;`.
fn parse_unix(a: &[u8], i: &mut usize) -> Result<Entry, Errno> {
    let (mut guid, mut path, mut abstract_name, mut uid, mut gid) = (None, None, None, None, None);
    while !matches!(a.get(*i), None | Some(b';')) {
        if parse_key(a, i, "guid", &mut guid)?
            || parse_key(a, i, "path", &mut path)?
            || parse_key(a, i, "abstract", &mut abstract_name)?
            || parse_key(a, i, "uid", &mut uid)?
            || parse_key(a, i, "gid", &mut gid)?
        {
            continue;
        }
        // An unknown key: skip it and its `,`.
        *i += a[*i..]
            .iter()
            .position(|&c| c == b',')
            .map_or(a.len() - *i, |c| c + 1);
    }
    let target = match (path, abstract_name) {
        (Some(path), None) => {
            let path = crate::until_nul(&path);
            // The path needs a NUL byte after it.
            if path.len() >= SUN_PATH_LEN {
                return Err(Errno(::libc::E2BIG));
            }
            Target::Path(path.to_vec())
        }
        (None, Some(name)) => {
            let name = crate::until_nul(&name);
            if name.len() >= SUN_PATH_LEN - 1 {
                return Err(Errno(::libc::E2BIG));
            }
            Target::Abstract(name.to_vec())
        }
        _ => return Err(Errno(::libc::EINVAL)),
    };
    // shortcut: the user and the group of the keys `uid` and `gid` are checked, not used (sd-bus
    // sends them as the credentials of the connection); upgrade if a bus needs them.
    for id in [&uid, &gid].into_iter().flatten() {
        check_id(id)?;
    }
    let guid = guid.map(|g| parse_guid(&g)).transpose()?;
    Ok(Entry { target, guid })
}

/// `bus_parse_next_address` of sd-bus: the next entry that can be connected to, from `*i`, or none.
// shortcut: the entries of the kinds `tcp:`, `unixexec:` and `x-machine-unix:` are skipped (sd-bus
// connects to them); a user bus is on a Unix socket. Upgrade if a user bus is somewhere else.
fn parse_next(a: &[u8], i: &mut usize) -> Result<Option<Entry>, Errno> {
    while *i < a.len() {
        if a[*i] == b';' {
            *i += 1;
        } else if let Some(rest) = a[*i..].strip_prefix(b"unix:") {
            *i = a.len() - rest.len();
            return parse_unix(a, i).map(Some);
        } else {
            match a[*i..].iter().position(|&c| c == b';') {
                Some(semicolon) => *i += semicolon,
                None => *i = a.len(),
            }
        }
    }
    Ok(None)
}

/// `bus_address_escape`: the form of a text that an address can hold.
fn escape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in s {
        if c.is_ascii_alphanumeric() || b"_-/.".contains(&c) {
            out.push(c);
        } else {
            out.extend_from_slice(format!("%{c:02x}").as_bytes());
        }
    }
    out
}

fn connect_to(target: &Target) -> std::io::Result<UnixStream> {
    match target {
        Target::Path(path) => UnixStream::connect(std::ffi::OsStr::from_bytes(path)),
        Target::Abstract(name) => UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?),
    }
}

/// A connection to the bus.
pub struct Bus {
    stream: UnixStream,
    /// The bytes that were read and are not a message that was taken yet.
    buf: Vec<u8>,
    serial: u32,
    /// The messages that came while a call waited for its reply.
    queue: VecDeque<Message>,
    guid: Option<[u8; 16]>,
}

impl Bus {
    /// Connect to the user bus: the addresses of `address` (the variable
    /// `DBUS_SESSION_BUS_ADDRESS`), or the socket `bus` in `runtime_dir` (`XDG_RUNTIME_DIR`). Each
    /// entry is tried in order. The error is the one of the last entry that failed, or
    /// `ECONNREFUSED` if none can be tried, or `ENOMEDIUM` if there is no address at all.
    pub fn connect(address: Option<&[u8]>, runtime_dir: Option<&[u8]>) -> Result<Bus, Errno> {
        let own;
        let address = match (address, runtime_dir) {
            (Some(address), _) => address,
            (None, Some(dir)) => {
                own = [b"unix:path=", &escape(dir)[..], b"/bus"].concat();
                &own[..]
            }
            (None, None) => return Err(Errno(::libc::ENOMEDIUM)),
        };
        let mut i = 0;
        let mut last = Errno(::libc::ECONNREFUSED);
        while let Some(entry) = parse_next(address, &mut i)? {
            match connect_to(&entry.target) {
                Ok(stream) => {
                    return Ok(Bus {
                        stream,
                        buf: Vec::new(),
                        serial: 0,
                        queue: VecDeque::new(),
                        guid: entry.guid,
                    });
                }
                Err(e) => last = errno(&e),
            }
        }
        Err(last)
    }

    /// Authenticate as the user of the process (`EXTERNAL`, with no descriptors) and make the
    /// connection ready (`Hello`).
    pub fn hello(&mut self) -> Result<(), Errno> {
        self.authenticate()?;
        self.call(
            &Call {
                destination: "org.freedesktop.DBus",
                path: "/org/freedesktop/DBus",
                interface: "org.freedesktop.DBus",
                member: "Hello",
                signature: "",
                body: Vec::new(),
            },
            DEFAULT_TIMEOUT,
        )
        .map(|_| ())
        .map_err(CallError::into_errno)
    }

    /// Ask the bus for the messages that match a rule (`AddMatch`).
    pub fn add_match(&mut self, rule: &str) -> Result<(), Errno> {
        let mut body = Writer::new();
        body.string(rule.as_bytes());
        self.call(
            &Call {
                destination: "org.freedesktop.DBus",
                path: "/org/freedesktop/DBus",
                interface: "org.freedesktop.DBus",
                member: "AddMatch",
                signature: "s",
                body: body.into_bytes(),
            },
            DEFAULT_TIMEOUT,
        )
        .map(|_| ())
        .map_err(CallError::into_errno)
    }

    /// The SASL steps of the client: `AUTH EXTERNAL` with the user of the socket, and `BEGIN`,
    /// written at once (the bus handles them in order). The reply is `DATA` and then `OK` with
    /// the guid of the bus. Any other line (`REJECTED`, `ERROR`) is `EPERM`.
    fn authenticate(&mut self) -> Result<(), Errno> {
        self.stream
            .set_write_timeout(Some(DEFAULT_TIMEOUT))
            .map_err(|e| errno(&e))?;
        self.stream
            .write_all(b"\0AUTH EXTERNAL\r\nDATA\r\nBEGIN\r\n")
            .map_err(|e| errno(&e))?;
        let deadline = Instant::now() + DEFAULT_TIMEOUT;
        let mut data_seen = false;
        loop {
            if let Some(end) = self.buf.windows(2).position(|w| w == b"\r\n") {
                let line: Vec<u8> = self.buf.drain(..end + 2).take(end).collect();
                if line == b"DATA" && !data_seen {
                    data_seen = true;
                    continue;
                }
                let Some(guid) = line.strip_prefix(b"OK ") else {
                    return Err(Errno(::libc::EPERM));
                };
                if guid.len() != 32 {
                    return Err(Errno(::libc::EPERM));
                }
                let guid = parse_guid(guid)?;
                if self.guid.is_some_and(|expected| expected != guid) {
                    return Err(Errno(::libc::EPERM));
                }
                return Ok(());
            }
            if !self.read_more(deadline)? {
                return Err(Errno(::libc::ETIMEDOUT));
            }
        }
    }

    /// Read some bytes into the buffer. False if `deadline` came before any byte.
    fn read_more(&mut self, deadline: Instant) -> Result<bool, Errno> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            self.stream
                .set_read_timeout(Some(remaining))
                .map_err(|e| errno(&e))?;
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Errno(::libc::ECONNRESET)),
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(true);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(false);
                }
                Err(e) => return Err(errno(&e)),
            }
        }
    }

    /// The next message from the wire, or none if `deadline` came first.
    fn read_message(&mut self, deadline: Instant) -> Result<Option<Message>, Errno> {
        loop {
            if self.buf.len() >= 16 {
                let header = Header::parse(&self.buf)?;
                let total = header.total();
                if total > MESSAGE_SIZE_MAX {
                    return Err(Errno(::libc::EMSGSIZE));
                }
                if self.buf.len() >= total {
                    let message = decode(&header, &self.buf[..total]);
                    self.buf.drain(..total);
                    return message.map(Some);
                }
            }
            if !self.read_more(deadline)? {
                return Ok(None);
            }
        }
    }

    /// The next message: one that came while a call waited, or one from the wire. None if
    /// `deadline` came before a message.
    pub fn next_message(&mut self, deadline: Instant) -> Result<Option<Message>, Errno> {
        if let Some(message) = self.queue.pop_front() {
            return Ok(Some(message));
        }
        self.read_message(deadline)
    }

    /// Call a method and wait for its reply, at most `timeout` (`ETIMEDOUT`). The messages that
    /// come first are kept for `next_message`.
    pub fn call(&mut self, call: &Call, timeout: Duration) -> Result<Message, CallError> {
        self.serial += 1;
        let serial = self.serial;
        self.stream
            .set_write_timeout(Some(DEFAULT_TIMEOUT))
            .map_err(|e| errno(&e))?;
        self.stream
            .write_all(&encode(serial, call))
            .map_err(|e| errno(&e))?;
        let deadline = Instant::now() + timeout;
        loop {
            let Some(message) = self.read_message(deadline)? else {
                return Err(Errno(::libc::ETIMEDOUT).into());
            };
            if message.reply_serial != Some(serial)
                || !matches!(message.kind, METHOD_RETURN | ERROR)
            {
                self.queue.push_back(message);
            } else if message.kind == ERROR {
                return Err(CallError::Remote {
                    text: message.error_message(),
                    name: message.error_name,
                });
            } else {
                return Ok(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Parsed = Result<Option<(Target, Option<[u8; 16]>)>, i32>;

    fn entry(a: &str) -> Parsed {
        let mut i = 0;
        parse_next(a.as_bytes(), &mut i)
            .map(|e| e.map(|e| (e.target, e.guid)))
            .map_err(|e| e.0)
    }

    fn path(p: &str) -> Target {
        Target::Path(p.as_bytes().to_vec())
    }

    #[test]
    fn the_address_of_a_unix_socket() {
        assert_eq!(
            entry("unix:path=/run/user/1000/bus"),
            Ok(Some((path("/run/user/1000/bus"), None)))
        );
        assert_eq!(
            entry("unix:abstract=/tmp/dbus-x,guid=0123456789abcdef0123456789abcdef"),
            Ok(Some((
                Target::Abstract(b"/tmp/dbus-x".to_vec()),
                Some(parse_guid(b"0123456789abcdef0123456789abcdef").unwrap())
            )))
        );
        // The escapes, an unknown key, and the entries that are skipped.
        assert_eq!(
            entry("unix:foo=1,path=/a%20b%2Fc"),
            Ok(Some((path("/a b/c"), None)))
        );
        assert_eq!(
            entry("tcp:host=x,port=1;;unix:path=/b"),
            Ok(Some((path("/b"), None)))
        );
        assert_eq!(entry("unknown:a=b"), Ok(None));
        assert_eq!(entry(""), Ok(None));
        assert_eq!(entry(";"), Ok(None));
    }

    #[test]
    fn the_address_of_a_unix_socket_has_errors() {
        assert_eq!(entry("unix:"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a,abstract=b"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a,path=/b"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a%zz"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a%4"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a,guid=12"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a,uid=x"), Err(::libc::EINVAL));
        assert_eq!(entry("unix:path=/a,uid=65535"), Err(::libc::ENXIO));
        assert_eq!(entry("unix:path=/a,gid=99999999999"), Err(::libc::ERANGE));
        let long = |n: usize| "a".repeat(n);
        assert_eq!(
            entry(&format!("unix:path=/{}", long(107))),
            Err(::libc::E2BIG)
        );
        assert!(
            entry(&format!("unix:path=/{}", long(106)))
                .unwrap()
                .is_some()
        );
        assert_eq!(
            entry(&format!("unix:abstract={}", long(107))),
            Err(::libc::E2BIG)
        );
        assert!(
            entry(&format!("unix:abstract={}", long(106)))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn the_entries_come_in_order() {
        let a = b"unix:path=/a;tcp:host=x;unix:path=/b,guid=00000000-0000-0000-0000-000000000001;";
        let mut i = 0;
        let first = parse_next(a, &mut i).unwrap().unwrap();
        assert_eq!(first.target, path("/a"));
        let second = parse_next(a, &mut i).unwrap().unwrap();
        assert_eq!(second.target, path("/b"));
        assert_eq!(second.guid.unwrap()[15], 1);
        assert!(parse_next(a, &mut i).unwrap().is_none());
    }

    #[test]
    fn the_address_of_the_runtime_directory_is_escaped() {
        assert_eq!(escape(b"/run/user/1000"), b"/run/user/1000");
        assert_eq!(escape(b"/a b;c"), b"/a%20b%3bc");
    }

    #[test]
    fn a_hello_call_has_the_bytes_of_the_specification() {
        let call = Call {
            destination: "org.freedesktop.DBus",
            path: "/org/freedesktop/DBus",
            interface: "org.freedesktop.DBus",
            member: "Hello",
            signature: "",
            body: Vec::new(),
        };
        let bytes = encode(1, &call);
        let mut expected = vec![b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0];
        // The fields: 4 of them, each aligned to 8 bytes (the fields start at 16).
        let mut fields = Vec::new();
        for (code, kind, value) in [
            (1u8, b'o', "/org/freedesktop/DBus"),
            (2, b's', "org.freedesktop.DBus"),
            (3, b's', "Hello"),
            (6, b's', "org.freedesktop.DBus"),
        ] {
            while fields.len() % 8 != 0 {
                fields.push(0);
            }
            fields.extend([code, 1, kind, 0]);
            fields.extend((value.len() as u32).to_le_bytes());
            fields.extend(value.as_bytes());
            fields.push(0);
        }
        expected.extend((fields.len() as u32).to_le_bytes());
        expected.extend(&fields);
        while expected.len() % 8 != 0 {
            expected.push(0);
        }
        assert_eq!(bytes, expected);
        // And the same bytes are read back.
        let header = Header::parse(&bytes).unwrap();
        assert_eq!(header.total(), bytes.len());
        let message = decode(&header, &bytes).unwrap();
        assert_eq!(message.member, b"Hello");
        assert_eq!(message.path, b"/org/freedesktop/DBus");
        assert_eq!(message.interface, b"org.freedesktop.DBus");
    }

    #[test]
    fn a_body_with_arrays_and_variants_is_aligned() {
        let mut w = Writer::new();
        w.string(b"x");
        w.array(8, |w| {
            w.begin_struct();
            w.string(b"a");
            w.signature("b");
            w.bool(true);
        });
        let bytes = w.into_bytes();
        assert_eq!(
            bytes,
            [
                1, 0, 0, 0, b'x', 0, 0, 0, // "x", and the padding to 8
                16, 0, 0, 0, // the length of the elements (from 16 to 32)
                0, 0, 0, 0, // the padding to the alignment of the elements
                1, 0, 0, 0, b'a', 0, // the string "a"
                1, b'b', 0, 0, 0, 0, // the signature "b" and the padding to 4
                1, 0, 0, 0, // true
            ]
        );
        let mut r = Reader {
            data: &bytes,
            pos: 0,
            big_endian: false,
        };
        assert_eq!(r.string().unwrap(), b"x");
        assert_eq!(r.u32().unwrap(), 16);
    }

    #[test]
    fn an_empty_array_has_the_padding_of_its_elements() {
        let mut w = Writer::new();
        w.array(8, |_| {});
        assert_eq!(w.into_bytes(), [0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_message_is_read_in_both_byte_orders() {
        // A signal with the body "us" in big-endian form.
        let mut body = Vec::new();
        body.extend(7u32.to_be_bytes());
        body.extend(2u32.to_be_bytes());
        body.extend(b"/j\0");
        let mut m = vec![b'B', SIGNAL, 0, 1];
        m.extend((body.len() as u32).to_be_bytes());
        m.extend(9u32.to_be_bytes());
        let mut fields = Vec::new();
        fields.extend([3, 1, b's', 0]);
        fields.extend(10u32.to_be_bytes());
        fields.extend(b"JobRemoved\0");
        while fields.len() % 8 != 0 {
            fields.push(0);
        }
        fields.extend([8, 1, b'g', 0, 2, b'u', b's', 0]);
        m.extend((fields.len() as u32).to_be_bytes());
        m.extend(&fields);
        while m.len() % 8 != 0 {
            m.push(0);
        }
        m.extend(&body);
        let header = Header::parse(&m).unwrap();
        assert_eq!(header.total(), m.len());
        let message = decode(&header, &m).unwrap();
        assert!(message.is_signal());
        assert_eq!(message.member, b"JobRemoved");
        assert_eq!(message.signature, b"us");
        let mut r = message.reader();
        assert_eq!(r.u32().unwrap(), 7);
        assert_eq!(r.string().unwrap(), b"/j");
    }

    #[test]
    fn a_message_that_is_cut_short_is_an_error() {
        let mut w = Writer::new();
        w.string(b"abc");
        let mut bytes = w.into_bytes();
        bytes.truncate(6);
        let mut r = Reader {
            data: &bytes,
            pos: 0,
            big_endian: false,
        };
        assert_eq!(r.string().unwrap_err(), Errno(::libc::EBADMSG));
    }
    /// A message from the bus, as the bus sends it: a method return, an error or a signal.
    fn bus_message(
        kind: u8,
        reply_serial: Option<u32>,
        member: &str,
        signature: &str,
        body: &[u8],
    ) -> Vec<u8> {
        let mut w = Writer::new();
        for byte in [b'l', kind, 0, 1] {
            w.byte(byte);
        }
        w.u32(body.len() as u32);
        w.u32(99);
        w.array(8, |w| {
            if kind == SIGNAL {
                for (code, kind, value) in [
                    (1, "o", "/org/freedesktop/systemd1"),
                    (2, "s", "x.Manager"),
                    (3, "s", member),
                ] {
                    w.begin_struct();
                    w.byte(code);
                    w.signature(kind);
                    w.string(value.as_bytes());
                }
            }
            if kind == ERROR {
                // The member of an error is its name.
                w.begin_struct();
                w.byte(4);
                w.signature("s");
                w.string(member.as_bytes());
            }
            if let Some(serial) = reply_serial {
                w.begin_struct();
                w.byte(5);
                w.signature("u");
                w.u32(serial);
            }
            if !signature.is_empty() {
                w.begin_struct();
                w.byte(8);
                w.signature("g");
                w.signature(signature);
            }
        });
        w.align(8);
        w.buf.extend_from_slice(body);
        w.into_bytes()
    }

    fn string_body(s: &str) -> Vec<u8> {
        let mut w = Writer::new();
        w.string(s.as_bytes());
        w.into_bytes()
    }

    /// Read one method call (the member and the serial) from a client.
    fn read_call(stream: &mut UnixStream) -> Option<(Vec<u8>, u32)> {
        let mut head = [0u8; 16];
        stream.read_exact(&mut head).ok()?;
        let header = Header::parse(&head).ok()?;
        let mut rest = vec![0u8; header.total() - 16];
        stream.read_exact(&mut rest).ok()?;
        let all = [&head[..], &rest[..]].concat();
        let message = decode(&header, &all).ok()?;
        Some((
            message.member,
            u32::from_le_bytes(head[8..12].try_into().ok()?),
        ))
    }

    /// A bus that answers like the real one for the calls of the client, in a thread: the address
    /// of its socket, and what it does after `Hello` and `AddMatch`.
    fn fake_bus(
        name: &str,
        auth: &'static [u8],
        after: fn(&mut UnixStream),
    ) -> (String, std::thread::JoinHandle<()>) {
        let path = std::env::temp_dir().join(format!("retmux-bus-{}-{name}", std::process::id()));
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let address = format!("unix:path={}", path.display());
        let handle = crate::sys::spawn_thread(None, move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            while !seen.ends_with(b"BEGIN\r\n") {
                let mut b = [0u8; 1];
                stream.read_exact(&mut b).unwrap();
                seen.push(b[0]);
            }
            assert_eq!(seen, b"\0AUTH EXTERNAL\r\nDATA\r\nBEGIN\r\n");
            stream.write_all(auth).unwrap();
            while let Some((member, serial)) = read_call(&mut stream) {
                let reply = match &member[..] {
                    b"Hello" => {
                        bus_message(METHOD_RETURN, Some(serial), "", "s", &string_body(":1.7"))
                    }
                    b"AddMatch" => bus_message(METHOD_RETURN, Some(serial), "", "", &[]),
                    _ => {
                        after(&mut stream);
                        bus_message(METHOD_RETURN, Some(serial), "", "s", &string_body("/job/1"))
                    }
                };
                if stream.write_all(&reply).is_err() {
                    break;
                }
            }
            std::fs::remove_file(&path).unwrap();
        });
        (address, handle.unwrap())
    }

    fn other_call() -> Call<'static> {
        Call {
            destination: "d",
            path: "/p",
            interface: "i",
            member: "Other",
            signature: "",
            body: Vec::new(),
        }
    }

    const GOOD_AUTH: &[u8] = b"DATA\r\nOK 0123456789abcdef0123456789abcdef\r\n";

    #[test]
    fn a_call_gets_its_reply_and_the_signals_that_came_first_are_kept() {
        let (address, server) = fake_bus("ok", GOOD_AUTH, |stream| {
            let body = [&7u32.to_le_bytes()[..], &string_body("/job/1")].concat();
            stream
                .write_all(&bus_message(SIGNAL, None, "JobRemoved", "us", &body))
                .unwrap();
        });
        let mut bus = Bus::connect(Some(address.as_bytes()), None).ok().unwrap();
        bus.hello().unwrap();
        bus.add_match("type='signal'").unwrap();
        let reply = bus
            .call(&other_call(), Duration::from_secs(5))
            .ok()
            .unwrap();
        assert_eq!(reply.signature, b"s");
        assert_eq!(reply.reader().string().unwrap(), b"/job/1");
        let signal = bus.next_message(Instant::now()).unwrap().unwrap();
        assert!(signal.is_signal());
        assert_eq!(signal.member, b"JobRemoved");
        let mut body = signal.reader();
        assert_eq!(
            (body.u32().unwrap(), body.string().unwrap()),
            (7, &b"/job/1"[..])
        );
        // Nothing else comes: the time ends.
        assert!(
            bus.next_message(Instant::now() + Duration::from_millis(30))
                .unwrap()
                .is_none()
        );
        drop(bus);
        server.join().unwrap();
    }

    #[test]
    fn an_error_reply_has_its_name_and_its_text() {
        let bytes = bus_message(ERROR, Some(1), "x.Error.ReadOnly", "s", &string_body("no"));
        let header = Header::parse(&bytes).unwrap();
        let message = decode(&header, &bytes).unwrap();
        assert_eq!(message.error_name, b"x.Error.ReadOnly");
        assert_eq!(message.error_message(), Some(b"no".to_vec()));
    }

    #[test]
    fn a_bus_that_rejects_the_user_or_has_another_guid_is_refused() {
        for (name, auth) in [
            ("rej", &b"REJECTED EXTERNAL\r\n"[..]),
            ("err", b"ERROR\r\n"),
            ("guid", b"DATA\r\nOK ffffffffffffffffffffffffffffffff\r\n"),
        ] {
            let (address, server) = fake_bus(name, auth, |_| {});
            let address = if name == "guid" {
                format!("{address},guid=0123456789abcdef0123456789abcdef")
            } else {
                address
            };
            let mut bus = Bus::connect(Some(address.as_bytes()), None).ok().unwrap();
            assert_eq!(bus.hello(), Err(Errno(::libc::EPERM)), "{name}");
            drop(bus);
            server.join().unwrap();
        }
    }

    #[test]
    fn a_bus_that_does_not_answer_gives_a_time_out_and_one_that_closes_gives_a_reset() {
        let (address, server) = fake_bus("slow", GOOD_AUTH, |_| {
            std::thread::sleep(Duration::from_millis(300));
        });
        let mut bus = Bus::connect(Some(address.as_bytes()), None).ok().unwrap();
        bus.hello().unwrap();
        let started = Instant::now();
        let error = bus
            .call(&other_call(), Duration::from_millis(50))
            .err()
            .unwrap();
        assert!(matches!(error, CallError::Errno(Errno(::libc::ETIMEDOUT))));
        assert!(started.elapsed() < Duration::from_millis(250));
        drop(bus);
        server.join().unwrap();

        // The bus ends the connection while the client waits.
        let path = std::env::temp_dir().join(format!("retmux-bus-{}-gone", std::process::id()));
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let thread =
            crate::sys::spawn_thread(None, move || drop(listener.accept().unwrap())).unwrap();
        let mut bus = Bus::connect(
            Some(format!("unix:path={}", path.display()).as_bytes()),
            None,
        )
        .ok()
        .unwrap();
        thread.join().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            bus.next_message(Instant::now() + Duration::from_secs(1))
                .err(),
            Some(Errno(::libc::ECONNRESET))
        );
    }

    #[test]
    fn the_connection_has_the_error_of_the_last_entry() {
        let gone = std::env::temp_dir().join(format!("retmux-bus-{}-none", std::process::id()));
        let address = format!(
            "unix:path={};tcp:host=x;unix:abstract=retmux-no-such-bus",
            gone.display()
        );
        assert_eq!(
            Bus::connect(Some(address.as_bytes()), None).err(),
            Some(Errno(::libc::ECONNREFUSED))
        );
        let address = format!("unix:path={}", gone.display());
        assert_eq!(
            Bus::connect(Some(address.as_bytes()), None).err(),
            Some(Errno(::libc::ENOENT))
        );
        assert_eq!(
            Bus::connect(Some(b"tcp:host=x"), None).err(),
            Some(Errno(::libc::ECONNREFUSED))
        );
        assert_eq!(
            Bus::connect(None, None).err(),
            Some(Errno(::libc::ENOMEDIUM))
        );
    }
}
