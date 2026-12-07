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

use crate::compat::imsg::{IMSG_HEADER_SIZE, MAX_IMSGSIZE};
use crate::libc::{
    BUFSIZ, E2BIG, EBADF, EINVAL, EIO, ENOMEM, O_APPEND, O_CREAT, O_NONBLOCK, O_RDONLY, O_WRONLY,
    STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, close, dup, fclose, ferror, fopen, fread, fwrite,
    get_errno, open,
};
use crate::server_state::with_state;
use crate::server_state::{ClientId, Held, client_id_of, client_ptr_any, id_arg, take_id_arg};
use crate::*;

pub static FILE_NEXT_STREAM: atomic::AtomicI32 = atomic::AtomicI32::new(3);

/// The bytes that a file holds (an evbuffer). It is freed at drop.
pub struct FileBuffer(NonNull<evbuffer>);

impl FileBuffer {
    pub fn new() -> Self {
        // SAFETY: evbuffer_new has no precondition.
        let evb = unsafe { evbuffer_new() };
        match NonNull::new(evb) {
            Some(evb) => Self(evb),
            None => fatalx("out of memory"),
        }
    }

    /// Add bytes at the end. False if libevent cannot grow the buffer.
    pub fn add(&mut self, data: &[u8]) -> bool {
        // SAFETY: the buffer is valid, and `data` is valid for its length.
        unsafe { evbuffer_add(self.0.as_ptr(), data.as_ptr().cast(), data.len()) == 0 }
    }

    /// Add text at the end. False if libevent cannot grow the buffer.
    pub fn add_fmt(&mut self, args: std::fmt::Arguments) -> bool {
        // SAFETY: the buffer is valid.
        unsafe { evbuffer_add_vprintf(self.0.as_ptr(), args) == 0 }
    }

    pub fn len(&self) -> usize {
        // SAFETY: the buffer is valid.
        unsafe { EVBUFFER_LENGTH(self.0.as_ptr()) }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes of the buffer. libevent makes them one run first.
    pub fn data(&mut self) -> &[u8] {
        let len = self.len();
        if len == 0 {
            return &[];
        }
        // SAFETY: the buffer is valid. The pullup of the whole buffer gives a pointer to `len`
        // bytes that stay valid until the next change of the buffer (a `&mut self` method).
        unsafe {
            let data = EVBUFFER_DATA(self.0.as_ptr());
            if data.is_null() {
                return &[];
            }
            std::slice::from_raw_parts(data, len)
        }
    }

    /// Remove `len` bytes from the start.
    pub fn drain(&mut self, len: usize) {
        // SAFETY: the buffer is valid.
        unsafe { evbuffer_drain(self.0.as_ptr(), len) };
    }

    /// The evbuffer (adapter for the old callbacks that take one).
    pub fn as_ptr(&self) -> *mut evbuffer {
        self.0.as_ptr()
    }
}

impl Default for FileBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FileBuffer {
    fn drop(&mut self) {
        // SAFETY: the buffer is valid, and nothing uses it after this.
        unsafe { evbuffer_free(self.0.as_ptr()) };
    }
}

/// What a handler gets for a read or the end of a file.
pub struct FileCall<'a> {
    /// The client of the file (none for a file of no client, or of an attached client).
    pub client: Option<ClientId>,
    pub path: &'a [u8],
    /// An errno, or 0.
    pub error: i32,
    /// The bytes that the file has read, or that the file wrote.
    pub buffer: &'a mut FileBuffer,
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

/// The C form of a file callback: the client, the path, the error, 1 at the end or 0 for a read
/// (-1 in the client process), the buffer and the data pointer.
pub type client_file_cb =
    Option<unsafe fn(*mut client, *mut u8, i32, i32, *mut evbuffer, *mut c_void)>;

/// A handler that calls a C callback with its data pointer (adapter for the callers that have a
/// function and a data pointer). `None` if there is no callback.
///
/// # Safety
/// `cb` is valid to call with `data` for as long as the file lives.
pub unsafe fn file_handler_raw(cb: client_file_cb, data: *mut c_void) -> Option<FileHandler> {
    let cb = cb?;
    Some(Box::new(move |event| {
        let (call, closed) = match event {
            FileEvent::Read(call) => (call, 0),
            FileEvent::Done(call) => (call, 1),
            FileEvent::Check => {
                // SAFETY: the caller of file_handler_raw promised that `cb` takes `data`. The
                // callback of the client process takes no other argument.
                unsafe { cb(null_mut(), null_mut(), 0, -1, null_mut(), data) };
                return;
            }
        };
        let c = call.client.map_or(null_mut(), client_ptr_any);
        let path = CString::new(call.path).unwrap_or_default();
        // SAFETY: the caller of file_handler_raw promised that `cb` takes `data`. The client is
        // null or a client entry that lives until it is freed, the path is NUL-terminated and
        // lives for the call, and the buffer is valid.
        unsafe {
            cb(
                c,
                path.as_ptr().cast_mut().cast(),
                call.error,
                closed,
                call.buffer.as_ptr(),
                data,
            );
        }
    }))
}

/// A file of a client, of the server, or of the client process.
pub struct client_file {
    handler: Option<FileHandler>,
    buffer: FileBuffer,
    path: Vec<u8>,
    /// The peer for the messages of a file of the client process. A file of the server side sends
    /// to the peer that its client has now (none once the client is lost).
    peer: *mut tmuxpeer,
    /// The map that holds this file, for a file of the client process.
    tree: *mut client_files,
    stream: i32,
    /// The write or read of the client process, with its descriptor.
    event: *mut bufferevent,
    fd: i32,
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

/// The peer of a client, null if the client is lost.
fn client_peer(c: ClientId) -> *mut tmuxpeer {
    with_state(|st| st.clients.with_any(c, |c| c.peer)).unwrap_or(null_mut())
}

/// Send a message to the peer of a client. -1 if the client has no peer (it is lost).
fn file_send(c: ClientId, type_: msgtype, msg: &[u8]) -> i32 {
    let peer = client_peer(c);
    if peer.is_null() {
        return -1;
    }
    // SAFETY: `server_client_lost` removes the peer and sets the field to null, so a peer that is
    // not null is valid. `msg` is valid for its length.
    unsafe { proc_send(peer, type_, -1, msg.as_ptr().cast(), msg.len()) }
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

/// The path of `file` for a command of client `c`. Paths are bytes, so a name that is not valid
/// UTF-8 keeps its bytes.
fn file_get_path_id(c: Option<ClientId>, file: &[u8]) -> Vec<u8> {
    let c = c.map_or(null_mut(), client_ptr_any);
    // SAFETY: `c` is null or a client entry that lives until it is freed. The working directory
    // is a NUL-terminated string that lives as long as the client or its session.
    let cwd = unsafe { CStr::from_ptr(server_client_get_cwd(c, null_mut()).cast()) };
    file_path(file, find_home().map(CStr::to_bytes), cwd.to_bytes())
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
        buffer: FileBuffer::new(),
        path: Vec::new(),
        peer: null_mut(),
        tree: null_mut(),
        stream,
        event: null_mut(),
        fd: -1,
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
    let spare = FileBuffer::new();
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
            client,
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
    let spare = FileBuffer::new();
    let taken = with_file(id, |cf| {
        let handler = cf.handler.take()?;
        Some((
            handler,
            std::mem::replace(&mut cf.buffer, spare),
            cf.client.as_ref().map(Held::id),
            cf.path.clone(),
            cf.error,
        ))
    })
    .flatten();
    let Some((mut handler, mut buffer, client, path, error)) = taken else {
        return;
    };
    handler(FileEvent::Read(FileCall {
        client,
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

/// Can the server write to the standard output of this client? (adapter for the old callers)
///
/// # Safety
/// `c` is null or points to a live or closed client.
pub unsafe fn file_can_print(c: *mut client) -> bool {
    // SAFETY: the caller gives a valid client if it is not null.
    unsafe { client_owner(c) }.is_some_and(file_can_print_id)
}

macro_rules! file_print {
   ($client:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::file::file_vprint($client, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use file_print;

/// Add bytes to a stream of a client and send them. The first time the server asks the client
/// to open the stream (descriptor `fd` of the client process).
fn file_write_stream(c: ClientId, stream: i32, fd: c_int, add: impl Fn(&mut FileBuffer)) {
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

/// Write bytes to the standard error of a client (adapter for the old callers).
///
/// # Safety
/// `c` is null or points to a live or closed client, and `data` is valid for `size` bytes.
pub unsafe fn file_error_buffer(c: *mut client, data: *mut c_void, size: usize) {
    // SAFETY: the caller gives a valid client if it is not null, and `size` valid bytes.
    unsafe {
        if let Some(c) = client_owner(c) {
            file_error_bytes(c, raw_bytes(data, size));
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
fn read_file_direct(path: &[u8], buffer: &mut FileBuffer) -> i32 {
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

/// The file at `id` as a pointer (adapter for the old callers that keep one), null if it is
/// not there. The pointer is valid until the file is freed.
fn file_ptr(id: FileId) -> *mut client_file {
    with_file(id, |cf| cf as *mut client_file).unwrap_or(null_mut())
}

/// The key of a file (adapter for the old callers that keep a pointer).
///
/// # Safety
/// `cf` points to a file that is not freed.
unsafe fn file_id_of(cf: *const client_file) -> FileId {
    // SAFETY: the caller gives a valid file.
    unsafe {
        FileId {
            client: (*cf).client.as_ref().map(Held::id),
            stream: (*cf).stream,
        }
    }
}

/// Write a file (adapter for the old callers that have C strings and a callback with a data
/// pointer).
///
/// # Safety
/// `c` is null or points to a live or closed client, `path` is a NUL-terminated string, `bdata`
/// is valid for `bsize` bytes, and `cb` is valid to call with `cbdata` until the file ends.
pub unsafe fn file_write(
    c: *mut client,
    path: *const u8,
    flags: c_int,
    bdata: *const c_void,
    bsize: usize,
    cb: client_file_cb,
    cbdata: *mut c_void,
) {
    // SAFETY: the caller gives the values that the safe code needs.
    unsafe {
        file_write_path(
            client_owner(c),
            CStr::from_ptr(path.cast()).to_bytes(),
            flags,
            raw_bytes(bdata.cast_mut(), bsize),
            file_handler_raw(cb, cbdata),
        );
    }
}

/// Read a file (adapter for the old callers that have C strings and a callback with a data
/// pointer). The result is null if the file is done already.
///
/// # Safety
/// `c` is null or points to a live or closed client, `path` is a NUL-terminated string, and `cb`
/// is valid to call with `cbdata` until the file ends.
pub unsafe fn file_read(
    c: *mut client,
    path: *const u8,
    cb: client_file_cb,
    cbdata: *mut c_void,
) -> *mut client_file {
    // SAFETY: the caller gives the values that the safe code needs.
    let id = unsafe {
        file_read_path(
            client_owner(c),
            CStr::from_ptr(path.cast()).to_bytes(),
            file_handler_raw(cb, cbdata),
        )
    };
    id.map_or(null_mut(), file_ptr)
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

/// Cancel a read (adapter for the old callers that keep a pointer).
///
/// # Safety
/// `cf` points to a file that is not freed.
pub unsafe fn file_cancel(cf: *mut client_file) {
    // SAFETY: the caller gives a valid file.
    file_cancel_id(unsafe { file_id_of(cf) });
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

/// The data of a message (not the header), for the functions that handle the messages of the
/// client process.
///
/// # Safety
/// `imsg` points to a message that is valid for the call.
pub unsafe fn imsg_payload<'a>(imsg: *mut imsg) -> &'a [u8] {
    // SAFETY: the caller gives a valid message: `data` points to `hdr.len` minus the header
    // bytes (it can be null when there are none).
    unsafe {
        let len = ((*imsg).hdr.len as usize).saturating_sub(IMSG_HEADER_SIZE);
        if len == 0 || (*imsg).data.is_null() {
            return &[];
        }
        std::slice::from_raw_parts((*imsg).data.cast(), len)
    }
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

// The client process side. These functions keep the pointers and the C shapes.

/// The file with this stream in a map of the client process, or null.
///
/// # Safety
/// `files` points to a map that is valid and that nothing else uses now.
unsafe fn file_find(files: *mut client_files, stream: i32) -> *mut client_file {
    // SAFETY: the caller gives a valid map. The pointer stays valid while the file is in the map.
    unsafe {
        (*files)
            .get_mut(&stream)
            .map_or(null_mut(), |cf| &raw mut **cf)
    }
}

/// Make a file of the client process in `files`.
///
/// # Safety
/// `files` points to a map that is valid and that nothing else uses now, and that lives as long
/// as the file. `peer` is the peer of the client process.
unsafe fn file_create_with_peer(
    peer: *mut tmuxpeer,
    files: *mut client_files,
    stream: c_int,
    handler: Option<FileHandler>,
) -> *mut client_file {
    // SAFETY: the caller gives a valid map.
    unsafe {
        let mut cf = file_new(None, stream, handler);
        cf.peer = peer;
        cf.tree = files;
        (*files).insert(stream, Box::new(cf));
        file_find(files, stream)
    }
}

/// Free a file of the client process: it leaves its map.
///
/// # Safety
/// `cf` points to a file of the map that it holds. The caller does not use `cf` after this.
unsafe fn file_free(cf: *mut client_file) {
    // SAFETY: the caller gives a valid file, and its map is valid while the file is in it.
    unsafe {
        let tree = (*cf).tree;
        let stream = (*cf).stream;
        if !tree.is_null() {
            drop((*tree).remove(&stream));
        }
    }
}

/// Tell the handler of a file of the client process that a write moved on. The handler is out of
/// the file while it runs, so it can look at the files of the client process.
///
/// # Safety
/// `cf` points to a file of the client process that is valid. The handler does not free it.
unsafe fn file_check(cf: *mut client_file) {
    // SAFETY: the caller gives a valid file that the handler does not free.
    unsafe {
        if let Some(mut handler) = (*cf).handler.take() {
            handler(FileEvent::Check);
            (*cf).handler = Some(handler);
        }
    }
}

/// Is a write of the client process waiting for its bufferevent to send the bytes? (1 or 0)
///
/// # Safety
/// `files` points to a map of the client process that is valid. The bufferevents of its files
/// are valid or null.
pub unsafe fn file_write_left(files: *mut client_files) -> c_int {
    let mut left;
    let mut waiting: i32 = 0;

    // SAFETY: the caller gives a valid map, and a file clears `event` when it frees the
    // bufferevent.
    unsafe {
        for cf in (*files).values() {
            if cf.event.is_null() {
                continue;
            }
            left = EVBUFFER_LENGTH((*cf.event).output);
            if left != 0 {
                waiting += 1;
                log_debug!("file {} {} bytes left", cf.stream, left);
            }
        }
    }

    (waiting != 0) as i32
}

/// Finish writing a client file: close it, tell the server how it went and free it.
///
/// # Safety
/// `cf` points to a file of the client process that is valid. The caller does not use it after
/// this.
unsafe fn file_write_finished(cf: *mut client_file) {
    // SAFETY: the caller gives a valid file. Its `event` and `fd` are valid or cleared, and its
    // peer is the peer of the client process.
    unsafe {
        if !(*cf).event.is_null() {
            bufferevent_free((*cf).event);
            (*cf).event = null_mut();
        }
        if (*cf).fd != -1 {
            if close((*cf).fd) != 0 && (*cf).error == 0 {
                (*cf).error = errno!();
            }
            (*cf).fd = -1;
        }

        let msg = msg_write_done {
            stream: (*cf).stream,
            error: (*cf).error,
        };
        proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE_DONE,
            -1,
            &raw const msg as *const c_void,
            size_of::<msg_write_done>(),
        );

        file_check(cf);
        file_free(cf);
    }
}

/// The bufferevent of a write file of the client process has an error.
///
/// # Safety
/// libevent calls this with the `arg` that `file_write_open` gave: a file of the client process
/// that is valid, with a valid bufferevent.
pub unsafe extern "C-unwind" fn file_write_error_callback(
    _bev: *mut bufferevent,
    what: i16,
    arg: *mut c_void,
) {
    // SAFETY: the caller gives a valid file with a valid bufferevent and descriptor.
    unsafe {
        let cf = arg as *mut client_file;

        let mut error = if what & EVBUFFER_ERROR != 0 {
            errno!()
        } else {
            EIO
        };
        if error == 0 {
            error = EIO;
        }

        log_debug!("write error file {}", (*cf).stream);
        (*cf).error = error;

        bufferevent_free((*cf).event);
        (*cf).event = null_mut();

        close((*cf).fd);
        (*cf).fd = -1;

        if (*cf).closed {
            file_write_finished(cf);
        } else {
            file_check(cf);
        }
    }
}

/// The bufferevent of a write file of the client process wrote its bytes.
///
/// # Safety
/// libevent calls this with the `arg` that `file_write_open` gave: a file of the client process
/// that is valid, with a valid bufferevent.
pub unsafe extern "C-unwind" fn file_write_callback(_bev: *mut bufferevent, arg: *mut c_void) {
    // SAFETY: the caller gives a valid file with a valid bufferevent.
    unsafe {
        let cf = arg as *mut client_file;

        log_debug!("write check file {}", (*cf).stream);

        if (*cf).closed && EVBUFFER_LENGTH((*(*cf).event).output) == 0 {
            file_write_finished(cf);
        } else {
            file_check(cf);
        }
    }
}

/// Open a file for writing for the server (a message `MSG_WRITE_OPEN`), and tell the server.
///
/// # Safety
/// `files` points to the map of the client process, `peer` to its peer and `imsg` to a message
/// that is valid for the call. `cb` is valid to call with `cbdata` for as long as the file lives.
pub unsafe fn file_write_open(
    files: *mut client_files,
    peer: *mut tmuxpeer,
    imsg: *mut imsg,
    allow_streams: i32,
    close_received: i32,
    cb: client_file_cb,
    cbdata: *mut c_void,
) {
    // SAFETY: the caller gives the valid pointers. The data of the message is the structure and
    // a NUL-terminated path (the message is as long as the header says).
    unsafe {
        let msg = (*imsg).data as *mut msg_write_open;
        let msglen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;
        let path: *const u8;
        let flags = O_NONBLOCK | O_WRONLY | O_CREAT;
        let mut error: i32 = 0;
        'reply: {
            if msglen < size_of::<msg_write_open>() {
                fatalx("bad MSG_WRITE_OPEN size");
            }
            if msglen == size_of::<msg_write_open>() {
                path = c!("-");
            } else {
                path = msg.add(1).cast();
            }
            log_debug!("open write file {} {}", (*msg).stream, _s(path));

            if !file_find(files, (*msg).stream).is_null() {
                error = EBADF;
                break 'reply;
            }
            let cf =
                file_create_with_peer(peer, files, (*msg).stream, file_handler_raw(cb, cbdata));
            if (*cf).closed {
                error = EBADF;
                break 'reply;
            }

            (*cf).fd = -1;
            if (*msg).fd == -1 {
                (*cf).fd = open(path, (*msg).flags | flags, 0o644);
            } else if allow_streams != 0 {
                if (*msg).fd != STDOUT_FILENO && (*msg).fd != STDERR_FILENO {
                    errno!() = EBADF;
                } else {
                    (*cf).fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    } /* can only be used once */
                }
            } else {
                errno!() = EBADF;
            }
            if (*cf).fd == -1 {
                error = errno!();
                break 'reply;
            }

            (*cf).event = bufferevent_new(
                (*cf).fd,
                None,
                Some(file_write_callback),
                Some(file_write_error_callback),
                cf.cast(),
            );
            if (*cf).event.is_null() {
                fatalx("out of memory");
            }
            bufferevent_enable((*cf).event, EV_WRITE);
            break 'reply;
        }
        // reply:
        let reply: msg_write_ready = msg_write_ready {
            stream: (*msg).stream,
            error,
        };

        proc_send(
            peer,
            msgtype::MSG_WRITE_READY,
            -1,
            &raw const reply as _,
            size_of::<msg_write_ready>(),
        );
    }
}

/// Write the bytes of a message `MSG_WRITE` to a file of the client process.
///
/// # Safety
/// `files` points to the map of the client process and `imsg` to a message that is valid for the
/// call.
pub unsafe fn file_write_data(files: *mut client_files, imsg: *mut imsg) {
    // SAFETY: the caller gives the valid pointers, and the files of the map are valid.
    unsafe {
        let msg = (*imsg).data as *mut msg_write_data;
        let msglen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;

        if msglen < size_of::<msg_write_data>() {
            fatalx("bad MSG_WRITE size");
        }
        let size = msglen - size_of::<msg_write_data>();
        let cf = file_find(files, (*msg).stream);
        if cf.is_null() {
            fatalx("unknown stream number");
        }
        log_debug!("write {} to file {}", size, (*cf).stream);

        if !(*cf).event.is_null() {
            bufferevent_write((*cf).event, msg.add(1).cast(), size);
        }
    }
}

/// Close a file of the client process for a message `MSG_WRITE_CLOSE`.
///
/// # Safety
/// `files` points to the map of the client process and `imsg` to a message that is valid for the
/// call.
pub unsafe fn file_write_close(files: *mut client_files, imsg: *mut imsg) {
    // SAFETY: the caller gives the valid pointers, and the files of the map are valid.
    unsafe {
        let msg = (*imsg).data as *mut msg_write_close;
        let msglen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;

        if msglen != size_of::<msg_write_close>() {
            fatalx("bad MSG_WRITE_CLOSE size");
        }
        let cf = file_find(files, (*msg).stream);
        if cf.is_null() {
            fatalx("unknown stream number");
        }
        log_debug!("close file {}", (*cf).stream);
        (*cf).closed = true;

        if (*cf).event.is_null() || EVBUFFER_LENGTH((*(*cf).event).output) == 0 {
            file_write_finished(cf);
        }
    }
}

/// The bufferevent of a read file of the client process has an error or reached the end.
///
/// # Safety
/// libevent calls this with the `arg` that `file_read_open` gave: a file of the client process
/// that is valid, with a valid bufferevent and descriptor. The caller does not use the file after
/// this.
pub unsafe extern "C-unwind" fn file_read_error_callback(
    _bev: *mut bufferevent,
    what: i16,
    arg: *mut c_void,
) {
    // SAFETY: the caller gives a valid file with a valid bufferevent and descriptor.
    unsafe {
        let cf = arg as *mut client_file;

        log_debug!("read error file {}", (*cf).stream);

        let msg: msg_read_done = msg_read_done {
            stream: (*cf).stream,
            error: if what & EVBUFFER_ERROR != 0 { EIO } else { 0 },
        };
        proc_send(
            (*cf).peer,
            msgtype::MSG_READ_DONE,
            -1,
            &raw const msg as *const c_void,
            size_of::<msg_read_done>(),
        );

        bufferevent_free((*cf).event);
        close((*cf).fd);
        file_free(cf);
    }
}

/// The bufferevent of a read file of the client process has bytes: send them to the server.
///
/// # Safety
/// libevent calls this with the `arg` that `file_read_open` gave: a file of the client process
/// that is valid, with a valid bufferevent.
pub unsafe extern "C-unwind" fn file_read_callback(_bev: *mut bufferevent, arg: *mut c_void) {
    let cf = arg as *mut client_file;
    // SAFETY: the caller gives a valid file with a valid bufferevent. The bytes that
    // `EVBUFFER_DATA` gives are `EVBUFFER_LENGTH` long, and the stream field of the file is
    // an `i32` (the `msg_read_data` structure has only that).
    unsafe {
        let mut msg: Vec<u8> = Vec::with_capacity(size_of::<msg_read_data>());

        loop {
            let bdata = EVBUFFER_DATA((*(*cf).event).input);
            let mut bsize = EVBUFFER_LENGTH((*(*cf).event).input);

            if bsize == 0 {
                break;
            }
            if bsize > MAX_IMSGSIZE - IMSG_HEADER_SIZE - size_of::<msg_read_data>() {
                bsize = MAX_IMSGSIZE - IMSG_HEADER_SIZE - size_of::<msg_read_data>();
            }
            log_debug!("read {} from file {}", bsize, (*cf).stream);

            let msglen = size_of::<msg_read_data>() + bsize;
            msg.clear();
            msg.reserve(msglen);
            msg.extend_from_slice(std::slice::from_raw_parts(
                &raw const (*cf).stream as *const u8,
                size_of::<msg_read_data>(),
            ));
            msg.extend_from_slice(std::slice::from_raw_parts(bdata, bsize));
            proc_send(
                (*cf).peer,
                msgtype::MSG_READ,
                -1,
                msg.as_ptr().cast(),
                msglen,
            );

            evbuffer_drain((*(*cf).event).input, bsize);
        }
    }
}

/// Open a file for reading for the server (a message `MSG_READ_OPEN`), and tell the server if
/// it fails.
///
/// # Safety
/// `files` points to the map of the client process, `peer` to its peer and `imsg` to a message
/// that is valid for the call. `cb` is valid to call with `cbdata` for as long as the file lives.
pub unsafe fn file_read_open(
    files: *mut client_files,
    peer: *mut tmuxpeer,
    imsg: *mut imsg,
    allow_streams: c_int,
    close_received: c_int,
    cb: client_file_cb,
    cbdata: *mut c_void,
) {
    // SAFETY: the caller gives the valid pointers. The data of the message is the structure and
    // a NUL-terminated path (the message is as long as the header says).
    unsafe {
        let msg = (*imsg).data as *mut msg_read_open;
        let msglen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;
        let path: *const u8;
        let cf: *mut client_file;
        let flags = O_NONBLOCK | O_RDONLY;
        let error;

        'reply: {
            if msglen < size_of::<msg_read_done>() {
                fatalx("bad MSG_READ_OPEN size");
            }
            if msglen == size_of::<msg_read_done>() {
                path = c!("-");
            } else {
                path = msg.add(1).cast();
            }
            log_debug!("open read file {} {}", (*msg).stream, _s(path));

            if !file_find(files, (*msg).stream).is_null() {
                error = EBADF;
                break 'reply;
            }
            cf = file_create_with_peer(peer, files, (*msg).stream, file_handler_raw(cb, cbdata));
            if (*cf).closed {
                error = EBADF;
                break 'reply;
            }

            (*cf).fd = -1;
            if (*msg).fd == -1 {
                (*cf).fd = open(path, flags, 0);
            } else if allow_streams != 0 {
                if (*msg).fd != STDIN_FILENO {
                    errno!() = EBADF;
                } else {
                    (*cf).fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                errno!() = EBADF;
            }
            if (*cf).fd == -1 {
                error = errno!();
                break 'reply;
            }

            (*cf).event = bufferevent_new(
                (*cf).fd,
                Some(file_read_callback),
                None,
                Some(file_read_error_callback),
                cf.cast(),
            );
            if (*cf).event.is_null() {
                fatalx("out of memory");
            }
            bufferevent_enable((*cf).event, EV_READ);
            return;
        }
        // reply:
        let reply = msg_read_done {
            stream: (*msg).stream,
            error,
        };
        proc_send(
            peer,
            msgtype::MSG_READ_DONE,
            -1,
            &raw const reply as _,
            size_of::<msg_read_done>(),
        );
    }
}

/// Stop a read of the client process for a message `MSG_READ_CANCEL`.
///
/// # Safety
/// `files` points to the map of the client process and `imsg` to a message that is valid for the
/// call.
pub unsafe fn file_read_cancel(files: *mut client_files, imsg: *mut imsg) {
    // SAFETY: the caller gives the valid pointers, and the files of the map are valid.
    unsafe {
        let msg = (*imsg).data as *mut msg_read_cancel;
        let msglen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;

        if msglen != size_of::<msg_read_cancel>() {
            fatalx("bad MSG_READ_CANCEL size");
        }
        let cf = file_find(files, (*msg).stream);
        if cf.is_null() {
            fatalx("unknown stream number");
        }
        log_debug!("cancel file {}", (*cf).stream);

        file_read_error_callback(null_mut(), 0, cf.cast());
    }
}

#[cfg(test)]
mod tests {
    use super::{FileBuffer, file_path, msg_bytes, msg_field};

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

    #[test]
    fn a_file_buffer_adds_and_drains() {
        let mut buffer = FileBuffer::new();
        assert!(buffer.is_empty());
        assert_eq!(buffer.data(), b"");
        assert!(buffer.add(b"ab\xff"));
        assert!(buffer.add_fmt(format_args!("{}-{}", 1, "x")));
        assert_eq!(buffer.len(), 6);
        assert_eq!(buffer.data(), b"ab\xff1-x");
        buffer.drain(3);
        assert_eq!(buffer.data(), b"1-x");
        buffer.drain(3);
        assert!(buffer.is_empty());
    }
}
