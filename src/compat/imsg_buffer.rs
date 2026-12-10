use ::core::{ffi::c_void, ptr::null_mut};
use ::libc::{EAGAIN, EINTR, EINVAL, ENOBUFS, ERANGE, abort, c_uchar, calloc, close, free, memcpy};
use std::collections::VecDeque;
use std::io::IoSlice;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use super::imsg::ibuf;
use super::{freezero, recallocarray::recallocarray};
use crate::errno;
use crate::sys::{Errno, sendmsg};

/// The most slices that one `sendmsg` gets.
const IOV_MAX: usize = 1024; // TODO find where IOV_MAX is defined

pub unsafe fn ibuf_open(len: usize) -> *mut ibuf {
    unsafe {
        if len == 0 {
            errno!() = EINVAL;
            return null_mut();
        }
        let buf: *mut ibuf = calloc(1, size_of::<ibuf>()) as *mut ibuf;
        if buf.is_null() {
            return null_mut();
        }
        (*buf).buf = calloc(len, 1) as *mut c_uchar;
        if (*buf).buf.is_null() {
            free(buf as *mut c_void);
            return null_mut();
        }

        (*buf).max = len;
        (*buf).size = len;
        (*buf).fd = -1;

        buf
    }
}

pub unsafe fn ibuf_realloc(buf: *mut ibuf, len: usize) -> i32 {
    unsafe {
        // on static buffers max is eq size and so the following fails
        if len > usize::MAX - (*buf).wpos || (*buf).wpos + len > (*buf).max {
            errno!() = ERANGE;
            return -1;
        }

        let b = recallocarray((*buf).buf as *mut c_void, (*buf).size, (*buf).wpos + len, 1);
        if b.is_null() {
            return -1;
        }
        (*buf).buf = b as *mut u8;
        (*buf).size = (*buf).wpos + len;

        0
    }
}

pub unsafe fn ibuf_reserve(buf: *mut ibuf, len: usize) -> *mut c_void {
    unsafe {
        if len > usize::MAX - (*buf).wpos || (*buf).max == 0 {
            errno!() = ERANGE;
            return null_mut();
        }

        if (*buf).wpos + len > (*buf).size && ibuf_realloc(buf, len) == -1 {
            return null_mut();
        }

        let b = (*buf).buf.add((*buf).wpos);
        (*buf).wpos += len;
        b as *mut c_void
    }
}

pub unsafe fn ibuf_add(buf: *mut ibuf, data: *const c_void, len: usize) -> i32 {
    unsafe {
        let b = ibuf_reserve(buf, len);
        if b.is_null() {
            return -1;
        }

        memcpy(b, data, len);
        0
    }
}

pub unsafe fn ibuf_data(buf: *const ibuf) -> *mut c_void {
    unsafe { (*buf).buf.add((*buf).rpos) as *mut c_void }
}

pub unsafe fn ibuf_free(buf: *mut ibuf) {
    unsafe {
        if buf.is_null() {
            return;
        }
        if (*buf).max == 0 {
            // if buf lives on the stack
            abort(); /* abort before causing more harm */
        }
        if (*buf).fd != -1 {
            close((*buf).fd);
        }
        freezero((*buf).buf.cast(), (*buf).size);
        free(buf as *mut c_void);
    }
}

/// One message in the write queue: its bytes (the header and the data), how many of them went
/// to the socket, and the fd that goes with it. Dropping it closes the fd that is left.
pub struct WBuf {
    data: Vec<u8>,
    rpos: usize,
    fd: Option<OwnedFd>,
}

impl WBuf {
    pub fn new(data: Vec<u8>, fd: Option<OwnedFd>) -> WBuf {
        WBuf { data, rpos: 0, fd }
    }

    /// The bytes that did not go to the socket yet.
    fn unsent(&self) -> &[u8] {
        self.data.get(self.rpos..).unwrap_or_default()
    }
}

/// The messages that wait to go to a socket, oldest first (C: `msgbuf`).
#[derive(Default)]
pub struct MsgBuf {
    bufs: VecDeque<WBuf>,
}

impl MsgBuf {
    /// The number of messages in the queue.
    pub fn queued(&self) -> usize {
        self.bufs.len()
    }

    pub fn push(&mut self, buf: WBuf) {
        self.bufs.push_back(buf);
    }

    /// Send as much as one `sendmsg` takes: at most `IOV_MAX` messages, and an fd only with the
    /// first message of the call. The result is `Ok(false)` when it sent no bytes (C gives 0 with
    /// errno 0). An error is the errno, with `ENOBUFS` as `EAGAIN`.
    pub fn write(&mut self, sock: BorrowedFd<'_>) -> Result<bool, Errno> {
        let mut iov: Vec<IoSlice<'_>> = Vec::new();
        let mut passed = None;
        for buf in &self.bufs {
            if iov.len() >= IOV_MAX {
                break;
            }
            if !iov.is_empty() && buf.fd.is_some() {
                break;
            }
            iov.push(IoSlice::new(buf.unsent()));
            if let Some(fd) = &buf.fd {
                passed = Some(fd.as_fd());
            }
        }
        let has_fd = passed.is_some();

        let n = loop {
            match sendmsg(sock, &iov, passed) {
                Err(Errno(EINTR)) => continue,
                Err(Errno(ENOBUFS)) => return Err(Errno(EAGAIN)),
                Err(e) => return Err(e),
                Ok(n) => break n,
            }
        };

        if n == 0 {
            return Ok(false);
        }

        if has_fd && let Some(first) = self.bufs.front_mut() {
            // The fd went with this send: close it.
            first.fd = None;
        }

        self.drain(n);

        Ok(true)
    }

    /// Take `n` sent bytes off the front of the queue.
    fn drain(&mut self, mut n: usize) {
        while n > 0 {
            let Some(front) = self.bufs.front_mut() else {
                break;
            };
            let size = front.unsent().len();
            if n >= size {
                n -= size;
                self.bufs.pop_front();
            } else {
                front.rpos += n;
                n = 0;
            }
        }
    }
}
