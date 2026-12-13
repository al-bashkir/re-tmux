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

//! Files that a command reads or writes for a client.
//!
//! A client has a map of its files by stream number (`client.files`). The files of no client (a
//! command from the configuration file, or from a client that is attached) are in a map of the
//! server. The client process has its own map (`CLIENT_FILES`, in `client_.rs`).
//!
//! A file owns its handler (`FileHandler`): the code that wants the data or the end of the file
//! gives a closure and keeps no pointer. The libevent callbacks of the server side get a
//! `FileId` and look the file up when they run, so a file that is gone is not touched.
//!
//! What stays unsafe here is libevent (`evbuffer`, `bufferevent`, `event_once`), the messages of
//! the client process (`imsg`) and `stdio` for the files that the server reads and writes itself.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::os::fd::{AsFd, OwnedFd};

use crate::compat::imsg::{IMSG_HEADER_SIZE, MAX_IMSGSIZE};
use crate::libc::{
    BUFSIZ, E2BIG, EBADF, EINVAL, EIO, ENOMEM, O_APPEND, O_CREAT, O_NONBLOCK, O_RDONLY, O_WRONLY,
    STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, fclose, ferror, fopen, fread, fwrite, get_errno,
};
use crate::server_state::with_state;
use crate::server_state::{
    ClientId, Held, IdBits, client_id_of, client_ptr_any, id_arg, id_bits, id_from_bits,
    take_id_arg,
};
use crate::sys;
use crate::*;

pub static FILE_NEXT_STREAM: atomic::AtomicI32 = atomic::AtomicI32::new(3);

/// What a handler gets for a read or the end of a file.
pub struct FileCall<'a> {
    pub path: &'a [u8],
    /// An errno, or 0.
    pub error: i32,
    /// The bytes that the file has read, or that the file wrote.
    pub buffer: &'a mut EvBuffer,
}

pub enum FileEvent<'a> {
    /// Data came in and is in the buffer (a read file).
    Read(FileCall<'a>),
    /// The file is done: closed, or it has an error.
    Done(FileCall<'a>),
    /// A write of the client process moved on (the client process has no data to give).
    Check,
}

/// The code that gets the data and the end of a file. It is called once for each read and once
/// at the end (C gives a function and a data pointer). It is a `FnMut` because a read file calls
/// it for each block. It is dropped with the file, so it owns its data.
pub type FileHandler = Box<dyn FnMut(FileEvent<'_>)>;

/// A file of a client or of the server. The server sends the messages of a file to the peer that
/// its client has now (none once the client is lost).
pub struct client_file {
    handler: Option<FileHandler>,
    buffer: EvBuffer,
    path: Vec<u8>,
    stream: i32,
    error: i32,
    closed: bool,
    /// The client of the file: the file holds a reference to it until the file is freed. This
    /// is the last field, so the reference goes after the rest of the file.
    client: Option<Held<ClientId>>,
}

/// The files of a client, of the server or of the client process, by stream number (the order of
/// the tree of C).
pub type client_files = BTreeMap<i32, Box<client_file>>;

/// The key of a file: the client that holds it (none for the files of the server) and its stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId {
    client: Option<ClientId>,
    stream: i32,
}

thread_local! {
    /// The files of no client.
    static SERVER_FILES: RefCell<client_files> = const { RefCell::new(BTreeMap::new()) };
}

/// Run `f` on the files of `owner` (a client, or none for the server). `f` calls no server code,
/// and drops nothing that holds a reference: hand it back and drop it after. `None` if the client
/// is gone.
fn with_files<R>(owner: Option<ClientId>, f: impl FnOnce(&mut client_files) -> R) -> Option<R> {
    match owner {
        Some(c) => with_state(|st| st.clients.with_mut_any(c, |c| f(&mut c.files))),
        None => Some(SERVER_FILES.with_borrow_mut(f)),
    }
}

/// Run `f` on a file, if it is there. The same rules as `with_files`.
fn with_file<R>(id: FileId, f: impl FnOnce(&mut client_file) -> R) -> Option<R> {
    with_files(id.client, |files| files.get_mut(&id.stream).map(|cf| f(cf))).flatten()
}

fn client_flags_of(c: ClientId) -> client_flag {
    with_state(|st| st.clients.with_any(c, |c| c.flags)).unwrap_or_else(client_flag::empty)
}

/// The peer of a client, none if the client is lost.
fn client_peer(c: ClientId) -> Option<PeerId> {
    with_state(|st| st.clients.with_any(c, |c| c.peer)).flatten()
}

/// Send a message to the peer of a client. -1 if the client has no peer (it is lost).
fn file_send(c: ClientId, type_: msgtype, msg: &[u8]) -> i32 {
    client_peer(c).map_or(-1, |peer| {
        proc_send_id(peer, type_, None, msg).map_or(-1, |()| 0)
    })
}

/// Send a message to a peer (of the client process). -1 if there is no peer or the message is not
/// queued; a bad peer gets nothing and keeps no fd, as the message has none.
fn peer_send(peer: Option<PeerId>, type_: msgtype, msg: &[u8]) -> i32 {
    peer.map_or(-1, |peer| {
        proc_send_id(peer, type_, None, msg).map_or(-1, |()| 0)
    })
}

/// The bytes of a message that has these `i32` fields (the messages of the files have no other
/// field), then the bytes `tail`.
fn msg_bytes(fields: &[i32], tail: &[u8]) -> Vec<u8> {
    let mut msg: Vec<u8> = fields
        .iter()
        .flat_map(|field| field.to_ne_bytes())
        .collect();
    msg.extend_from_slice(tail);
    msg
}

/// The client as the owner of files (adapter for the old callers that have a pointer).
///
/// # Safety
/// `c` is null or points to a live or closed client.
unsafe fn client_owner(c: *mut client) -> Option<ClientId> {
    // SAFETY: the caller gives a valid client if it is not null.
    (!c.is_null()).then(|| unsafe { client_id_of(c) })
}

/// The working directory of the commands of client `c` (of no client: of the server).
pub fn file_cwd_id(c: Option<ClientId>) -> Vec<u8> {
    client_cwd_id(c, None)
}

/// The working directory of the commands of client `c` for session `s`
/// (`server_client_get_cwd`).
pub fn client_cwd_id(c: Option<ClientId>, s: Option<SessionId>) -> Vec<u8> {
    let c = c.map_or(null_mut(), client_ptr_any);
    let s = s.map_or(null_mut(), session_ptr_any);
    // SAFETY: `c` and `s` are null or the entries of a client and a session that live until they
    // are freed.
    unsafe { server_client_get_cwd(c, s) }.into_bytes()
}

/// The path of `file` for a command of client `c`. Paths are bytes, so a name that is not valid
/// UTF-8 keeps its bytes.
fn file_get_path_id(c: Option<ClientId>, file: &[u8]) -> Vec<u8> {
    file_path(file, find_home().map(CStr::to_bytes), &file_cwd_id(c))
}

/// `~/` at the start of `file` is the home directory (none: the root), and a relative path is
/// relative to `cwd`. Paths are bytes, so a name that is not valid UTF-8 keeps its bytes.
fn file_path(file: &[u8], home: Option<&[u8]>, cwd: &[u8]) -> Vec<u8> {
    let path = match file.strip_prefix(b"~") {
        Some(rest) if rest.starts_with(b"/") => [home.unwrap_or_default(), rest].concat(),
        _ => file.to_vec(),
    };
    if path.starts_with(b"/") {
        path
    } else {
        [cwd, b"/", &path].concat()
    }
}

/// A new file (not in a map yet). `c` is a client that is not attached: the file holds a
/// reference to it.
fn file_new(c: Option<ClientId>, stream: i32, handler: Option<FileHandler>) -> client_file {
    client_file {
        handler,
        buffer: EvBuffer::new(),
        path: Vec::new(),
        stream,
        error: 0,
        closed: false,
        client: c.map(|c| Held::new(c, "file_create_with_client")),
    }
}

/// Put a file in the map of its client (or of the server).
fn file_insert(cf: client_file) -> FileId {
    let id = FileId {
        client: cf.client.as_ref().map(Held::id),
        stream: cf.stream,
    };
    let mut cf = Some(Box::new(cf));
    // C keeps the file that is there (it leaks the new one). The streams are different, so no file
    // is there.
    let old = with_files(id.client, |files| files.insert(id.stream, cf.take()?));
    drop((old, cf));
    id
}

/// Make a file of a command for client `c`. A client that is attached has no file: the server
/// writes for it. The file is not in a map until `file_insert`.
fn file_create_with_client(
    c: Option<ClientId>,
    stream: i32,
    handler: Option<FileHandler>,
) -> client_file {
    let c = c.filter(|&c| !client_flags_of(c).intersects(client_flag::ATTACHED));
    file_new(c, stream, handler)
}

/// Run the handler of a file at the end, then free the file. A handler of a client that is lost
/// does not run, unless the file is closed.
fn file_done(id: FileId) {
    let spare = EvBuffer::new();
    let taken = with_file(id, |cf| {
        (
            cf.handler.take(),
            std::mem::replace(&mut cf.buffer, spare),
            cf.client.as_ref().map(Held::id),
            cf.path.clone(),
            cf.error,
            cf.closed,
        )
    });
    let Some((handler, mut buffer, client, path, error, closed)) = taken else {
        return;
    };
    if let Some(mut handler) = handler
        && (closed || client.is_none_or(|c| !client_flags_of(c).intersects(client_flag::DEAD)))
    {
        handler(FileEvent::Done(FileCall {
            path: &path,
            error,
            buffer: &mut buffer,
        }));
    }
    drop(buffer);
    // The files drop here, and their reference to the client.
    drop(with_files(id.client, |files| files.remove(&id.stream)));
}

/// Run `cb` once at the next pass of the loop, with the file (the callback looks it up).
fn file_once(cb: unsafe extern "C-unwind" fn(i32, i16, *mut c_void), id: FileId) {
    // SAFETY: libevent calls `cb` once with the boxed ID, and `cb` takes it back.
    unsafe { event_once(-1, EV_TIMEOUT, Some(cb), id_arg(id), null()) };
}

unsafe extern "C-unwind" fn file_fire_done_cb(_fd: i32, _events: i16, arg: *mut c_void) {
    // SAFETY: `arg` comes from `id_arg` in `file_fire_done`, and libevent calls this once for it.
    let id: FileId = unsafe { take_id_arg(arg) };
    file_done(id);
}

/// Run the handler of a file at the end, at the next pass of the loop.
pub fn file_fire_done(id: FileId) {
    file_once(file_fire_done_cb, id);
}

/// Run the handler of a file for the data that came in.
pub fn file_fire_read(id: FileId) {
    let spare = EvBuffer::new();
    let taken = with_file(id, |cf| {
        let handler = cf.handler.take()?;
        Some((
            handler,
            std::mem::replace(&mut cf.buffer, spare),
            cf.path.clone(),
            cf.error,
        ))
    })
    .flatten();
    let Some((mut handler, mut buffer, path, error)) = taken else {
        return;
    };
    handler(FileEvent::Read(FileCall {
        path: &path,
        error,
        buffer: &mut buffer,
    }));
    // Give the handler and the buffer back, with the bytes that came in during the call.
    let mut back = Some((handler, buffer));
    with_file(id, |cf| {
        let (handler, buffer) = back.take()?;
        cf.handler = Some(handler);
        let mut added = std::mem::replace(&mut cf.buffer, buffer);
        if !added.is_empty() {
            cf.buffer.add(added.data());
        }
        Some(())
    });
    drop(back);
}

/// Can the server write to the standard output of this client?
pub fn file_can_print_id(c: ClientId) -> bool {
    !client_flags_of(c).intersects(client_flag::ATTACHED | client_flag::DEAD | client_flag::CONTROL)
}

macro_rules! file_print {
   ($client:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::file::file_vprint($client, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use file_print;

/// Add bytes to a stream of a client and send them. The first time the server asks the client
/// to open the stream (descriptor `fd` of the client process).
fn file_write_stream(c: ClientId, stream: i32, fd: c_int, add: impl Fn(&mut EvBuffer)) {
    if !file_can_print_id(c) {
        return;
    }

    let id = FileId {
        client: Some(c),
        stream,
    };
    if with_file(id, |cf| add(&mut cf.buffer)).is_some() {
        file_push(id);
        return;
    }

    let mut cf = file_create_with_client(Some(c), stream, None);
    cf.path = b"-".to_vec();
    add(&mut cf.buffer);
    file_insert(cf);

    file_send(
        c,
        msgtype::MSG_WRITE_OPEN,
        &msg_bytes(&[stream, fd, 0], b""),
    );
}

/// Write text to the standard output of a client.
pub fn file_vprint_id(c: ClientId, args: std::fmt::Arguments) {
    file_write_stream(c, 1, STDOUT_FILENO, |buffer| {
        buffer.add_fmt(args);
    });
}

/// Write text to the standard output of a client (adapter for the old callers).
///
/// # Safety
/// `c` is null or points to a live or closed client.
pub unsafe fn file_vprint(c: *mut client, args: std::fmt::Arguments) {
    // SAFETY: the caller gives a valid client if it is not null.
    if let Some(c) = unsafe { client_owner(c) } {
        file_vprint_id(c, args);
    }
}

/// Write bytes to the standard output of a client, as they are.
pub fn file_print_bytes(c: ClientId, data: &[u8]) {
    file_write_stream(c, 1, STDOUT_FILENO, |buffer| {
        buffer.add(data);
    });
}

/// Write bytes to the standard error of a client, as they are.
pub fn file_error_bytes(c: ClientId, data: &[u8]) {
    file_write_stream(c, 2, STDERR_FILENO, |buffer| {
        buffer.add(data);
    });
}

/// The bytes at `data` (adapter for the old callers that have a pointer and a size).
///
/// # Safety
/// `data` is valid for `size` bytes, or `size` is 0.
unsafe fn raw_bytes<'a>(data: *mut c_void, size: usize) -> &'a [u8] {
    if size == 0 {
        return &[];
    }
    // SAFETY: the caller gives `size` valid bytes.
    unsafe { std::slice::from_raw_parts(data.cast(), size) }
}

/// Write bytes to the standard output of a client (adapter for the old callers).
///
/// # Safety
/// `c` is null or points to a live or closed client, and `data` is valid for `size` bytes.
pub unsafe fn file_print_buffer(c: *mut client, data: *mut c_void, size: usize) {
    // SAFETY: the caller gives a valid client if it is not null, and `size` valid bytes.
    unsafe {
        if let Some(c) = client_owner(c) {
            file_print_bytes(c, raw_bytes(data, size));
        }
    }
}

/// Write `data` to the file `path` as the server does for a client that has no terminal to
/// send to: `fopen`, `fwrite` and `fclose` (an error of the last one is not seen). The error is
/// an errno, or 0.
fn write_file_direct(path: &[u8], append: bool, data: &[u8]) -> i32 {
    let Ok(path) = CString::new(path) else {
        return EINVAL;
    };
    let mode = if append { c"ab" } else { c"wb" };
    // SAFETY: both strings are NUL-terminated and live for the call. `f` is a file that this
    // function closes, and `data` is valid for its length.
    unsafe {
        let f = fopen(path.as_ptr().cast(), mode.as_ptr().cast());
        if f.is_null() {
            return get_errno();
        }
        if fwrite(data.as_ptr().cast(), 1, data.len(), f) != data.len() {
            fclose(f);
            return EIO;
        }
        fclose(f);
    }
    0
}

/// Read the file `path` into `buffer` as the server does for a client that has no terminal to
/// read from. The error is an errno, or 0.
fn read_file_direct(path: &[u8], buffer: &mut EvBuffer) -> i32 {
    let Ok(path) = CString::new(path) else {
        return EINVAL;
    };
    let mut chunk = [0u8; BUFSIZ as usize];
    // SAFETY: the path is NUL-terminated and lives for the call. `f` is a file that this
    // function closes, and `chunk` is valid for BUFSIZ bytes.
    unsafe {
        let f = fopen(path.as_ptr().cast(), c"rb".as_ptr().cast());
        if f.is_null() {
            return get_errno();
        }
        let error = loop {
            let size = fread(chunk.as_mut_ptr().cast(), 1, BUFSIZ as usize, f);
            if ferror(f) != 0 {
                break get_errno();
            }
            if !buffer.add(chunk.get(..size).unwrap_or_default()) {
                break ENOMEM;
            }
            if size != BUFSIZ as usize {
                break 0;
            }
        };
        fclose(f);
        error
    }
}

/// Write `data` to a file for a command of client `c` (`-` is the standard output of the client).
/// The handler gets the end. A client that has no terminal to send to (no client, or an attached
/// one) writes the file in the server. `flags` has `O_APPEND` or `O_TRUNC`.
pub fn file_write_path(
    c: Option<ClientId>,
    path: &[u8],
    flags: c_int,
    data: &[u8],
    handler: Option<FileHandler>,
) {
    let stream = FILE_NEXT_STREAM.fetch_add(1, atomic::Ordering::Relaxed);
    let c_flags = c.map(client_flags_of);
    let direct = c_flags.is_none_or(|f| f.intersects(client_flag::ATTACHED));
    let mut cf = file_create_with_client(c, stream, handler);
    let mut fd = -1;

    let finished = 'done: {
        if path == b"-" {
            cf.path = b"-".to_vec();

            fd = STDOUT_FILENO;
            if direct || c_flags.is_some_and(|f| f.intersects(client_flag::CONTROL)) {
                cf.error = EBADF;
                break 'done true;
            }
        } else {
            cf.path = file_get_path_id(c, path);

            if direct {
                cf.error = write_file_direct(&cf.path, flags & O_APPEND != 0, data);
                break 'done true;
            }
        }

        cf.buffer.add(data);

        let msglen = cf.path.len() + 1 + 3 * size_of::<i32>();
        if msglen > MAX_IMSGSIZE - IMSG_HEADER_SIZE {
            cf.error = E2BIG;
            break 'done true;
        }
        let msg = msg_bytes(&[stream, fd, flags], &[cf.path.as_slice(), b"\0"].concat());
        let sent = c.map_or(-1, |c| file_send(c, msgtype::MSG_WRITE_OPEN, &msg));
        if sent != 0 {
            cf.error = EINVAL;
            break 'done true;
        }
        false
    };

    let id = file_insert(cf);
    if finished {
        file_fire_done(id);
    }
}

/// Read a file for a command of client `c` (`-` is the standard input of the client). The handler
/// gets the data and the end. A client that has no terminal to read from (no client, or an
/// attached one) reads the file in the server. The file is `None` if it is done already (the
/// handler runs at the next pass of the loop).
pub fn file_read_path(
    c: Option<ClientId>,
    path: &[u8],
    handler: Option<FileHandler>,
) -> Option<FileId> {
    let stream = FILE_NEXT_STREAM.fetch_add(1, atomic::Ordering::Relaxed);
    let c_flags = c.map(client_flags_of);
    let direct = c_flags.is_none_or(|f| f.intersects(client_flag::ATTACHED));
    let mut cf = file_create_with_client(c, stream, handler);
    let mut fd = -1;

    let finished = 'done: {
        if path == b"-" {
            cf.path = b"-".to_vec();

            fd = STDIN_FILENO;
            if direct || c_flags.is_some_and(|f| f.intersects(client_flag::CONTROL)) {
                cf.error = EBADF;
                break 'done true;
            }
        } else {
            cf.path = file_get_path_id(c, path);

            if direct {
                cf.error = read_file_direct(&cf.path, &mut cf.buffer);
                break 'done true;
            }
        }

        let msglen = cf.path.len() + 1 + 2 * size_of::<i32>();
        if msglen > MAX_IMSGSIZE - IMSG_HEADER_SIZE {
            cf.error = E2BIG;
            break 'done true;
        }
        let msg = msg_bytes(&[stream, fd], &[cf.path.as_slice(), b"\0"].concat());
        let sent = c.map_or(-1, |c| file_send(c, msgtype::MSG_READ_OPEN, &msg));
        if sent != 0 {
            cf.error = EINVAL;
            break 'done true;
        }
        false
    };

    let id = file_insert(cf);
    if finished {
        file_fire_done(id);
        return None;
    }
    Some(id)
}

/// Tell the client process to stop reading a file, and do not run the handler for it any more.
pub fn file_cancel_id(id: FileId) {
    log_debug!("read cancel file {}", id.stream);

    let Some(client) = id.client else {
        return;
    };
    let cancel = with_file(id, |cf| {
        if cf.closed {
            return false;
        }
        cf.closed = true;
        true
    });
    if cancel == Some(true) {
        file_send(
            client,
            msgtype::MSG_READ_CANCEL,
            &msg_bytes(&[id.stream], b""),
        );
    }
}

unsafe extern "C-unwind" fn file_push_cb(_fd: i32, _events: i16, arg: *mut c_void) {
    // SAFETY: `arg` comes from `id_arg` in `file_push`, and libevent calls this once for it.
    let id: FileId = unsafe { take_id_arg(arg) };
    let Some(Some(client)) = with_file(id, |cf| cf.client.as_ref().map(Held::id)) else {
        return;
    };
    if !client_flags_of(client).intersects(client_flag::DEAD) {
        file_push(id);
    }
}

/// Send the bytes of a file to the client process, then close the stream if the file is ready
/// to end. A send that fails is tried again at the next pass of the loop.
pub fn file_push(id: FileId) {
    let Some(client) = id.client else {
        return;
    };
    let max = MAX_IMSGSIZE - IMSG_HEADER_SIZE - size_of::<i32>();
    let mut msg: Vec<u8> = Vec::new();
    let Some(mut left) = with_file(id, |cf| cf.buffer.len()) else {
        return;
    };
    while left != 0 {
        let sent = left.min(max);

        let ready = with_file(id, |cf| {
            msg.clear();
            msg.extend_from_slice(&cf.stream.to_ne_bytes());
            msg.extend_from_slice(cf.buffer.data().get(..sent).unwrap_or_default());
        });
        if ready.is_none() || file_send(client, msgtype::MSG_WRITE, &msg) != 0 {
            break;
        }
        let Some(now) = with_file(id, |cf| {
            cf.buffer.drain(sent);
            cf.buffer.len()
        }) else {
            return;
        };
        left = now;
        log_debug!("file {} sent {}, left {}", id.stream, sent, left);
    }
    if left != 0 {
        file_once(file_push_cb, id);
    } else if id.stream > 2 {
        file_send(
            client,
            msgtype::MSG_WRITE_CLOSE,
            &msg_bytes(&[id.stream], b""),
        );
        if !client_flags_of(client).intersects(client_flag::WRITE_ACK) {
            file_fire_done(id);
        }
    }
}

/// End the files of a lost client with an error (`EINTR`): their handlers run at the next pass of
/// the loop.
pub fn file_lost_client(c: ClientId, error: i32) {
    let streams: Vec<i32> =
        with_files(Some(c), |files| files.keys().copied().collect()).unwrap_or_default();
    for stream in streams {
        let id = FileId {
            client: Some(c),
            stream,
        };
        with_file(id, |cf| cf.error = error);
        file_fire_done(id);
    }
}

/// Do the files of a client hold bytes that they did not send?
pub fn file_has_unsent(c: ClientId) -> bool {
    with_files(Some(c), |files| {
        files.values().any(|cf| !cf.buffer.is_empty())
    })
    .unwrap_or(false)
}

/// The `i32` field number `n` of a message.
fn msg_field(msg: &[u8], n: usize) -> Option<i32> {
    let bytes = msg.get(n * 4..n * 4 + 4)?;
    Some(i32::from_ne_bytes(bytes.try_into().ok()?))
}

/// Handle a write ready message (server): `msg` is its data. Returns -1 if the message is not
/// valid.
pub fn file_write_ready(c: ClientId, msg: &[u8]) -> i32 {
    let (Some(stream), Some(error), 8) = (msg_field(msg, 0), msg_field(msg, 1), msg.len()) else {
        return -1;
    };
    let id = FileId {
        client: Some(c),
        stream,
    };
    if with_file(id, |cf| {
        if error != 0 {
            cf.error = error;
        }
    })
    .is_none()
    {
        return 0;
    }
    if error != 0 {
        file_fire_done(id);
    } else {
        file_push(id);
    }
    0
}

/// Handle a write done message (server): `msg` is its data. Returns -1 if the message is not
/// valid.
pub fn file_write_done(c: ClientId, msg: &[u8]) -> i32 {
    let (Some(stream), Some(error), 8) = (msg_field(msg, 0), msg_field(msg, 1), msg.len()) else {
        return -1;
    };
    let id = FileId {
        client: Some(c),
        stream,
    };
    if with_file(id, |_| ()).is_none() || !client_flags_of(c).intersects(client_flag::WRITE_ACK) {
        return 0;
    }

    log_debug!("file {} write done", stream);
    with_file(id, |cf| cf.error = error);
    file_fire_done(id);
    0
}

/// Handle read data message (server): `msg` is its data. Returns -1 if the message is not valid.
pub fn file_read_data(c: ClientId, msg: &[u8]) -> i32 {
    let (Some(stream), Some(data)) = (msg_field(msg, 0), msg.get(4..)) else {
        return -1;
    };
    let id = FileId {
        client: Some(c),
        stream,
    };
    let state = with_file(id, |cf| {
        log_debug!("file {} read {} bytes", stream, data.len());
        if cf.error == 0 && !cf.closed {
            if !cf.buffer.add(data) {
                cf.error = ENOMEM;
                return Some(false);
            }
            return Some(true);
        }
        None
    });
    match state.flatten() {
        Some(true) => file_fire_read(id),
        Some(false) => file_fire_done(id),
        None => (),
    }
    0
}

/// Handle a read done message (server): `msg` is its data. Returns -1 if the message is not
/// valid.
pub fn file_read_done(c: ClientId, msg: &[u8]) -> i32 {
    let (Some(stream), Some(error), 8) = (msg_field(msg, 0), msg_field(msg, 1), msg.len()) else {
        return -1;
    };
    let id = FileId {
        client: Some(c),
        stream,
    };
    if with_file(id, |cf| cf.error = error).is_none() {
        return 0;
    }

    log_debug!("file {} read done", stream);
    file_fire_done(id);
    0
}

// The client process side. A file of the client process is in `PROCESS_FILES`, by its stream
// number. The server asks for it with a message, and the callbacks of its buffered event get the
// stream number, so a file that is gone is not touched.

/// A file that the client process reads or writes for the server.
struct ProcessFile {
    /// What to run when a write moved on (`FileEvent::Check`). It is out of the file while it runs,
    /// so it can look at the files of the client process.
    handler: Option<FileHandler>,
    /// The peer of the client process: the server.
    peer: Option<PeerId>,
    stream: i32,
    /// The buffered event of the descriptor. It comes first, so it is dropped before the descriptor
    /// is closed.
    event: Option<BufferEvent>,
    /// The descriptor of the file. The event does not own it.
    fd: Option<OwnedFd>,
    error: i32,
    closed: bool,
}

/// The stream number of a file of the client process, as the argument of the callbacks of its
/// buffered event. The number is never negative.
#[derive(Clone, Copy)]
struct StreamId(i32);

impl IdBits for StreamId {
    fn to_bits(self) -> u64 {
        u64::from(self.0 as u32)
    }

    fn from_bits(bits: u64) -> Self {
        Self(bits as u32 as i32)
    }
}

thread_local! {
    /// The files of the client process.
    static PROCESS_FILES: RefCell<BTreeMap<i32, ProcessFile>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// Run `f` on the file of the client process with this stream, if it is there. `f` calls no other
/// code that uses the files, and drops nothing that runs code.
fn with_process_file<R>(stream: i32, f: impl FnOnce(&mut ProcessFile) -> R) -> Option<R> {
    PROCESS_FILES.with_borrow_mut(|files| files.get_mut(&stream).map(f))
}

/// Free a file of the client process: it leaves the map, and its event and descriptor go.
fn file_free(stream: i32) {
    let old = PROCESS_FILES.with_borrow_mut(|files| files.remove(&stream));
    drop(old);
}

/// Tell the handler of a file of the client process that a write moved on. The handler is out of
/// the file while it runs, so it can look at the files of the client process.
fn file_check(stream: i32) {
    let Some(Some(mut handler)) = with_process_file(stream, |cf| cf.handler.take()) else {
        return;
    };
    handler(FileEvent::Check);
    let mut back = Some(handler);
    with_process_file(stream, |cf| cf.handler = back.take());
    drop(back);
}

/// Is a write of the client process waiting for its bufferevent to send the bytes?
pub fn file_write_left() -> bool {
    PROCESS_FILES.with_borrow(|files| {
        let mut waiting = false;
        for cf in files.values() {
            let Some(event) = &cf.event else {
                continue;
            };
            let left = event.output().len();
            if left != 0 {
                waiting = true;
                log_debug!("file {} {} bytes left", cf.stream, left);
            }
        }
        waiting
    })
}

/// Finish writing a client file: close it, tell the server how it went and free it.
fn file_write_finished(stream: i32) {
    let Some((peer, error)) = with_process_file(stream, |cf| {
        cf.event = None;
        if let Some(fd) = cf.fd.take()
            && let Err(e) = sys::close_checked(fd)
            && cf.error == 0
        {
            cf.error = e.0;
        }
        (cf.peer, cf.error)
    }) else {
        return;
    };

    let msg = msg_bytes(&[stream, error], b"");
    debug_assert_eq!(msg.len(), size_of::<msg_write_done>());
    peer_send(peer, msgtype::MSG_WRITE_DONE, &msg);

    file_check(stream);
    file_free(stream);
}

/// The bufferevent of a write file of the client process has an error.
extern "C-unwind" fn file_write_error_callback(
    _bev: *mut bufferevent,
    what: i16,
    arg: *mut c_void,
) {
    let stream = id_from_bits::<StreamId>(arg).0;

    let mut error = if what & EVBUFFER_ERROR != 0 {
        get_errno()
    } else {
        EIO
    };
    if error == 0 {
        error = EIO;
    }

    log_debug!("write error file {}", stream);
    let Some(closed) = with_process_file(stream, |cf| {
        cf.error = error;
        cf.event = None;
        if let Some(fd) = cf.fd.take() {
            sys::close(fd);
        }
        cf.closed
    }) else {
        return;
    };

    if closed {
        file_write_finished(stream);
    } else {
        file_check(stream);
    }
}

/// The bufferevent of a write file of the client process wrote its bytes.
extern "C-unwind" fn file_write_callback(_bev: *mut bufferevent, arg: *mut c_void) {
    let stream = id_from_bits::<StreamId>(arg).0;

    log_debug!("write check file {}", stream);

    let Some(finished) = with_process_file(stream, |cf| {
        cf.closed
            && cf
                .event
                .as_ref()
                .is_none_or(|event| event.output().is_empty())
    }) else {
        return;
    };
    if finished {
        file_write_finished(stream);
    } else {
        file_check(stream);
    }
}

/// The standard descriptor of `wanted` that has the number `fd`, if there is one.
fn std_fd(fd: i32, wanted: &[sys::StdFd]) -> Option<sys::StdFd> {
    wanted.iter().copied().find(|std| match std {
        sys::StdFd::In => fd == STDIN_FILENO,
        sys::StdFd::Out => fd == STDOUT_FILENO,
        sys::StdFd::Err => fd == STDERR_FILENO,
    })
}

/// Make the descriptor of a file of the client process: open `path` (`fd` is -1), or copy the
/// standard descriptor that the server named, which only one of `wanted` may be (`allow_streams`
/// says if the client process shares them). The copied descriptor is closed in the process if
/// `close_received` is set. The error is an errno.
fn file_open_fd(
    path: &[u8],
    fd: i32,
    allow_streams: bool,
    close_received: bool,
    wanted: &[sys::StdFd],
    flags: c_int,
) -> Result<OwnedFd, i32> {
    if fd == -1 {
        let path = CString::new(path).map_err(|_| EINVAL)?;
        sys::open(&path, flags, 0o644).map_err(|e| e.0)
    } else if allow_streams {
        let Some(std) = std_fd(fd, wanted) else {
            return Err(EBADF);
        };
        let copy = sys::dup_std(std).map_err(|e| e.0);
        if close_received {
            // The descriptor can be used only once.
            sys::close_std(std);
        }
        copy
    } else {
        Err(EBADF)
    }
}

/// Open a file for writing for the server (a message `MSG_WRITE_OPEN`: `data` is its data), and
/// tell the server. `peer` is the peer of the client process.
pub fn file_write_open(
    peer: Option<PeerId>,
    data: &[u8],
    allow_streams: bool,
    close_received: bool,
    handler: Option<FileHandler>,
) {
    let flags = O_NONBLOCK | O_WRONLY | O_CREAT;
    if data.len() < size_of::<msg_write_open>() {
        fatalx("bad MSG_WRITE_OPEN size");
    }
    let (Some(stream), Some(fd), Some(msg_flags)) =
        (msg_field(data, 0), msg_field(data, 1), msg_field(data, 2))
    else {
        fatalx("bad MSG_WRITE_OPEN size");
    };
    let path = if data.len() == size_of::<msg_write_open>() {
        b"-"
    } else {
        until_nul(data.get(size_of::<msg_write_open>()..).unwrap_or_default())
    };
    log_debug!("open write file {} {}", stream, _b(path));

    let error = 'reply: {
        if PROCESS_FILES.with_borrow(|files| files.contains_key(&stream)) {
            break 'reply EBADF;
        }
        PROCESS_FILES.with_borrow_mut(|files| {
            files.insert(
                stream,
                ProcessFile {
                    handler,
                    peer,
                    stream,
                    event: None,
                    fd: None,
                    error: 0,
                    closed: false,
                },
            )
        });

        let fd = match file_open_fd(
            path,
            fd,
            allow_streams,
            close_received,
            &[sys::StdFd::Out, sys::StdFd::Err],
            msg_flags | flags,
        ) {
            Ok(fd) => fd,
            Err(error) => break 'reply error,
        };
        let event = BufferEvent::new(
            fd.as_fd(),
            None,
            Some(file_write_callback),
            Some(file_write_error_callback),
            id_bits(StreamId(stream)),
        );
        event.enable(EV_WRITE);
        with_process_file(stream, |cf| {
            cf.event = Some(event);
            cf.fd = Some(fd);
        });
        0
    };
    // reply:
    let reply = msg_bytes(&[stream, error], b"");
    debug_assert_eq!(reply.len(), size_of::<msg_write_ready>());
    peer_send(peer, msgtype::MSG_WRITE_READY, &reply);
}

/// The stream number that a message names, if a file of the client process has it: else a fatal
/// error.
fn file_known_stream(data: &[u8]) -> i32 {
    let stream = msg_field(data, 0).unwrap_or_default();
    if !PROCESS_FILES.with_borrow(|files| files.contains_key(&stream)) {
        fatalx("unknown stream number");
    }
    stream
}

/// Write the bytes of a message `MSG_WRITE` (`data` is its data) to a file of the client process.
pub fn file_write_data(data: &[u8]) {
    if data.len() < size_of::<msg_write_data>() {
        fatalx("bad MSG_WRITE size");
    }
    let size = data.len() - size_of::<msg_write_data>();
    let stream = file_known_stream(data);
    log_debug!("write {} to file {}", size, stream);

    with_process_file(stream, |cf| {
        if let Some(event) = &cf.event {
            event.write(data.get(size_of::<msg_write_data>()..).unwrap_or_default());
        }
    });
}

/// Close a file of the client process for a message `MSG_WRITE_CLOSE` (`data` is its data).
pub fn file_write_close(data: &[u8]) {
    if data.len() != size_of::<msg_write_close>() {
        fatalx("bad MSG_WRITE_CLOSE size");
    }
    let stream = file_known_stream(data);
    log_debug!("close file {}", stream);

    let finished = with_process_file(stream, |cf| {
        cf.closed = true;
        cf.event
            .as_ref()
            .is_none_or(|event| event.output().is_empty())
    });
    if finished == Some(true) {
        file_write_finished(stream);
    }
}

/// A read file of the client process has an error or reached the end (`what` is the events of the
/// bufferevent): tell the server and free the file.
fn file_read_finished(stream: i32, what: i16) {
    log_debug!("read error file {}", stream);

    let error = if what & EVBUFFER_ERROR != 0 { EIO } else { 0 };
    let Some(peer) = with_process_file(stream, |cf| cf.peer) else {
        return;
    };
    let msg = msg_bytes(&[stream, error], b"");
    debug_assert_eq!(msg.len(), size_of::<msg_read_done>());
    peer_send(peer, msgtype::MSG_READ_DONE, &msg);

    // The event is dropped first, then the descriptor is closed.
    let fd = with_process_file(stream, |cf| {
        cf.event = None;
        cf.fd.take()
    })
    .flatten();
    if let Some(fd) = fd {
        sys::close(fd);
    }
    file_free(stream);
}

/// The bufferevent of a read file of the client process has an error or reached the end.
extern "C-unwind" fn file_read_error_callback(_bev: *mut bufferevent, what: i16, arg: *mut c_void) {
    file_read_finished(id_from_bits::<StreamId>(arg).0, what);
}

/// Copy the next block of the input of a read file into `msg`, as the bytes of a message
/// `MSG_READ`. It gives the peer and the length of the block, or `None` if the input is empty.
fn file_read_block(cf: &ProcessFile, msg: &mut Vec<u8>) -> Option<(Option<PeerId>, usize)> {
    let input = cf.event.as_ref()?.input();
    let mut bsize = input.len();

    if bsize == 0 {
        return None;
    }
    if bsize > MAX_IMSGSIZE - IMSG_HEADER_SIZE - size_of::<msg_read_data>() {
        bsize = MAX_IMSGSIZE - IMSG_HEADER_SIZE - size_of::<msg_read_data>();
    }
    log_debug!("read {} from file {}", bsize, cf.stream);

    let msglen = size_of::<msg_read_data>() + bsize;
    msg.clear();
    msg.reserve(msglen);
    msg.extend_from_slice(&cf.stream.to_ne_bytes());
    msg.extend_from_slice(input.data().get(..bsize).unwrap_or_default());
    Some((cf.peer, bsize))
}

/// The bufferevent of a read file of the client process has bytes: send them to the server.
extern "C-unwind" fn file_read_callback(_bev: *mut bufferevent, arg: *mut c_void) {
    let stream = id_from_bits::<StreamId>(arg).0;
    let mut msg: Vec<u8> = Vec::with_capacity(size_of::<msg_read_data>());

    // The bytes are copied out, so that no borrow of the files is open while the message is queued.
    while let Some((peer, bsize)) =
        with_process_file(stream, |cf| file_read_block(cf, &mut msg)).flatten()
    {
        peer_send(peer, msgtype::MSG_READ, &msg);

        with_process_file(stream, |cf| {
            if let Some(event) = &cf.event {
                event.input().drain(bsize);
            }
        });
    }
}

/// Open a file for reading for the server (a message `MSG_READ_OPEN`: `data` is its data), and
/// tell the server if it fails. `peer` is the peer of the client process.
pub fn file_read_open(
    peer: Option<PeerId>,
    data: &[u8],
    allow_streams: bool,
    close_received: bool,
    handler: Option<FileHandler>,
) {
    let flags = O_NONBLOCK | O_RDONLY;
    if data.len() < size_of::<msg_read_open>() {
        fatalx("bad MSG_READ_OPEN size");
    }
    let (Some(stream), Some(fd)) = (msg_field(data, 0), msg_field(data, 1)) else {
        fatalx("bad MSG_READ_OPEN size");
    };
    let path = if data.len() == size_of::<msg_read_open>() {
        b"-"
    } else {
        until_nul(data.get(size_of::<msg_read_open>()..).unwrap_or_default())
    };
    log_debug!("open read file {} {}", stream, _b(path));

    let error = 'reply: {
        if PROCESS_FILES.with_borrow(|files| files.contains_key(&stream)) {
            break 'reply EBADF;
        }
        PROCESS_FILES.with_borrow_mut(|files| {
            files.insert(
                stream,
                ProcessFile {
                    handler,
                    peer,
                    stream,
                    event: None,
                    fd: None,
                    error: 0,
                    closed: false,
                },
            )
        });

        let fd = match file_open_fd(
            path,
            fd,
            allow_streams,
            close_received,
            &[sys::StdFd::In],
            flags,
        ) {
            Ok(fd) => fd,
            Err(error) => break 'reply error,
        };
        let event = BufferEvent::new(
            fd.as_fd(),
            Some(file_read_callback),
            None,
            Some(file_read_error_callback),
            id_bits(StreamId(stream)),
        );
        event.enable(EV_READ);
        with_process_file(stream, |cf| {
            cf.event = Some(event);
            cf.fd = Some(fd);
        });
        return;
    };
    // reply:
    peer_send(
        peer,
        msgtype::MSG_READ_DONE,
        &msg_bytes(&[stream, error], b""),
    );
}

/// Stop a read of the client process for a message `MSG_READ_CANCEL` (`data` is its data).
pub fn file_read_cancel(data: &[u8]) {
    if data.len() != size_of::<msg_read_cancel>() {
        fatalx("bad MSG_READ_CANCEL size");
    }
    let stream = file_known_stream(data);
    log_debug!("cancel file {}", stream);

    file_read_finished(stream, 0);
}

#[cfg(test)]
mod tests {
    use super::{file_path, msg_bytes, msg_field};

    #[test]
    fn file_path_keeps_bytes_and_expands_home() {
        let cwd: &[u8] = b"/w/a\xffb";
        assert_eq!(file_path(b"/abs/x", Some(b"/h"), cwd), b"/abs/x");
        assert_eq!(file_path(b"in", Some(b"/h"), cwd), b"/w/a\xffb/in");
        assert_eq!(file_path(b"~/in", Some(b"/h/c\xffd"), cwd), b"/h/c\xffd/in");
        assert_eq!(file_path(b"~/in", None, cwd), b"/in");
        // Only ~/ is the home directory: ~in and ~ are relative names.
        assert_eq!(file_path(b"~in", Some(b"/h"), cwd), b"/w/a\xffb/~in");
        assert_eq!(file_path(b"~", Some(b"/h"), cwd), b"/w/a\xffb/~");
        // A relative home gives a path relative to cwd.
        assert_eq!(file_path(b"~/in", Some(b"h"), cwd), b"/w/a\xffb/h/in");
    }

    #[test]
    fn messages_have_the_fields_in_order() {
        let msg = msg_bytes(&[3, -1, 0x201], b"p\0");
        assert_eq!(msg.len(), 14);
        assert_eq!(msg_field(&msg, 0), Some(3));
        assert_eq!(msg_field(&msg, 1), Some(-1));
        assert_eq!(msg_field(&msg, 2), Some(0x201));
        assert_eq!(msg.get(12..), Some(&b"p\0"[..]));
        // A field that is not all there is none.
        assert_eq!(msg_field(&msg[..11], 2), None);
        // The bytes are the ones of the C structure.
        let open = crate::tmux_protocol::msg_write_open {
            stream: 3,
            fd: -1,
            flags: 0x201,
        };
        // SAFETY: the structure is repr(C) with three i32 fields and no padding.
        let open = unsafe {
            std::slice::from_raw_parts(
                (&raw const open).cast::<u8>(),
                size_of::<crate::tmux_protocol::msg_write_open>(),
            )
        };
        assert_eq!(open, &msg[..12]);
    }
}
