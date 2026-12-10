use ::core::{
    ffi::{c_int, c_void},
    ptr::{NonNull, null_mut},
};
use ::libc::{EAGAIN, EINTR, EINVAL, ENOBUFS, ERANGE, abort, c_uchar, calloc, close, free, memcpy};
use std::io::IoSlice;
use std::os::fd::BorrowedFd;

use super::imsg::{ibuf, msgbuf};
use super::queue::{
    tailq_first, tailq_foreach, tailq_init, tailq_insert_tail, tailq_next, tailq_remove,
};
use super::{freezero, recallocarray::recallocarray};
use crate::errno;
use crate::sys::{Errno, sendmsg};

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

pub unsafe fn ibuf_dynamic(len: usize, max: usize) -> *mut ibuf {
    unsafe {
        if len == 0 || max < len {
            errno!() = EINVAL;
            return null_mut();
        }
        let buf: *mut ibuf = calloc(1, size_of::<ibuf>()) as *mut ibuf;
        if buf.is_null() {
            return null_mut();
        }
        if len > 0 {
            (*buf).buf = calloc(len, 1) as *mut c_uchar;
            if (*buf).buf.is_null() {
                free(buf as *mut c_void);
                return null_mut();
            }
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

pub unsafe fn ibuf_size(buf: *const ibuf) -> usize {
    unsafe { (*buf).wpos - (*buf).rpos }
}

pub unsafe fn ibuf_close(msgbuf: *mut msgbuf, buf: *mut ibuf) {
    unsafe {
        ibuf_enqueue(msgbuf, buf);
    }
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

pub unsafe fn ibuf_fd_avail(buf: *mut ibuf) -> c_int {
    unsafe { ((*buf).fd != -1) as c_int }
}

pub unsafe fn ibuf_fd_set(buf: *mut ibuf, fd: c_int) {
    unsafe {
        if (*buf).max == 0 {
            // if buf lives on the stack
            abort(); /* abort before causing more harm */
        }
        if (*buf).fd != -1 {
            close((*buf).fd);
        }
        (*buf).fd = fd;
    }
}

pub unsafe fn msgbuf_init(msgbuf: *mut msgbuf) {
    unsafe {
        (*msgbuf).queued = 0;
        (*msgbuf).fd = -1;
        tailq_init(&raw mut (*msgbuf).bufs);
    }
}

unsafe fn msgbuf_drain(msgbuf: *mut msgbuf, mut n: usize) {
    unsafe {
        let mut buf = tailq_first(&raw mut (*msgbuf).bufs);

        while !buf.is_null() && n > 0 {
            let next = tailq_next(buf);
            if n >= ibuf_size(buf) {
                n -= ibuf_size(buf);
                ibuf_dequeue(msgbuf, buf);
            } else {
                (*buf).rpos += n;
                n = 0;
            }
            buf = next;
        }
    }
}

pub unsafe fn msgbuf_clear(msgbuf: *mut msgbuf) {
    unsafe {
        let mut buf;
        while {
            buf = tailq_first(&raw mut (*msgbuf).bufs);
            !buf.is_null()
        } {
            ibuf_dequeue(msgbuf, buf);
        }
    }
}

pub unsafe fn msgbuf_write(msgbuf: *mut msgbuf) -> c_int {
    unsafe {
        let mut iov: Vec<IoSlice<'_>> = Vec::new();
        let mut buf0: *mut ibuf = null_mut();

        for buf in tailq_foreach(&raw mut (*msgbuf).bufs).map(NonNull::as_ptr) {
            if iov.len() >= IOV_MAX {
                break;
            }
            if !iov.is_empty() && (*buf).fd != -1 {
                break;
            }
            iov.push(IoSlice::new(std::slice::from_raw_parts(
                ibuf_data(buf).cast::<u8>(),
                ibuf_size(buf),
            )));
            if (*buf).fd != -1 {
                buf0 = buf;
            }
        }

        // SAFETY: the socket of a msgbuf, and the fd of a buffer, are open while they are queued.
        let sock = BorrowedFd::borrow_raw((*msgbuf).fd);
        let passed = (!buf0.is_null()).then(|| BorrowedFd::borrow_raw((*buf0).fd));

        let n = loop {
            match sendmsg(sock, &iov, passed) {
                Err(Errno(EINTR)) => continue,
                Err(Errno(e)) => {
                    errno!() = if e == ENOBUFS { EAGAIN } else { e };
                    return -1;
                }
                Ok(n) => break n,
            }
        };

        if n == 0 {
            errno!() = 0;
            return 0;
        }

        if !buf0.is_null() {
            close((*buf0).fd);
            (*buf0).fd = -1;
        }

        msgbuf_drain(msgbuf, n);

        1
    }
}

unsafe fn ibuf_enqueue(msgbuf: *mut msgbuf, buf: *mut ibuf) {
    unsafe {
        if (*buf).max == 0 {
            // if buf lives on the stack
            abort(); /* abort before causing more harm */
        }
        tailq_insert_tail::<_, _>(&raw mut (*msgbuf).bufs, buf);
        (*msgbuf).queued += 1;
    }
}

unsafe fn ibuf_dequeue(msgbuf: *mut msgbuf, buf: *mut ibuf) {
    unsafe {
        tailq_remove(&raw mut (*msgbuf).bufs, buf);
        (*msgbuf).queued -= 1;
        ibuf_free(buf);
    }
}
