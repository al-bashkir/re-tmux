#![allow(dead_code)]
use core::ffi::{c_int, c_uchar, c_void};
use std::ptr::NonNull;
use std::{mem::MaybeUninit, ptr::null_mut};

use libc::{
    CMSG_DATA, CMSG_FIRSTHDR, CMSG_NXTHDR, CMSG_SPACE, EAGAIN, EBADMSG, EINTR, EINVAL, ERANGE,
    SCM_RIGHTS, SOL_SOCKET, calloc, close, cmsghdr, free, getdtablesize, iovec, memcpy, memmove,
    memset, msghdr, pid_t,
};

use super::getdtablecount::getdtablecount;
use super::imsg_buffer::{
    ibuf_add, ibuf_add_buf, ibuf_close, ibuf_data, ibuf_dynamic, ibuf_fd_avail, ibuf_fd_set,
    ibuf_free, ibuf_get, ibuf_get_ibuf, ibuf_open, ibuf_rewind, ibuf_size, msgbuf_clear,
    msgbuf_init, msgbuf_write,
};
use super::queue::{
    Entry, tailq_entry, tailq_first, tailq_head, tailq_init, tailq_insert_tail, tailq_remove,
};
use crate::errno;
// begin imsg.h

pub const IBUF_READ_SIZE: usize = 65535;
pub const IMSG_HEADER_SIZE: usize = size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: usize = 16384;

/// The high bit of len on the wire says the message carries an fd (as in tmux 3.8).
const IMSG_FD_MARK: u32 = 0x8000_0000;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct ibuf {
    pub entry: tailq_entry<ibuf>,
    pub buf: *mut c_uchar,
    pub size: usize,
    pub max: usize,
    pub wpos: usize,
    pub rpos: usize,
    pub fd: c_int,
}
impl Entry<ibuf> for ibuf {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<ibuf> {
        unsafe { &raw mut (*this).entry }
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct msgbuf {
    pub bufs: tailq_head<ibuf>,
    pub queued: u32,
    pub fd: c_int,
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct ibuf_read {
    pub buf: [u8; IBUF_READ_SIZE],
    pub rptr: *mut u8,
    pub wpos: usize,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct imsgbuf {
    pub fds: tailq_head<imsg_fd>,
    pub r: ibuf_read,
    pub w: msgbuf,
    pub fd: c_int,
    pub pid: pid_t,
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct imsg_hdr {
    pub type_: u32,
    pub len: u32,
    pub peerid: u32,
    pub pid: u32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct imsg {
    pub hdr: imsg_hdr,
    pub fd: c_int,
    pub data: *mut c_void,
    pub buf: *mut ibuf,
}
// end imsg.h
// begin imsg.c

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct imsg_fd {
    entry: tailq_entry<imsg_fd>,
    fd: i32,
}
impl super::queue::Entry<imsg_fd> for imsg_fd {
    unsafe fn entry(this: *mut Self) -> *mut tailq_entry<imsg_fd> {
        unsafe { &raw mut (*this).entry }
    }
}

static mut IMSG_FD_OVERHEAD: i32 = 0;

pub unsafe fn imsg_init(imsgbuf: *mut imsgbuf, fd: c_int) {
    unsafe {
        msgbuf_init(&raw mut (*imsgbuf).w);
        memset((&raw mut (*imsgbuf).r).cast(), 0, size_of::<ibuf_read>());
        (*imsgbuf).fd = fd;
        (*imsgbuf).w.fd = fd;
        (*imsgbuf).pid = std::process::id() as i32;
        tailq_init(&raw mut (*imsgbuf).fds);
    }
}

pub unsafe fn imsg_read(imsgbuf: *mut imsgbuf) -> isize {
    const BUFSIZE: usize = unsafe { CMSG_SPACE(size_of::<c_int>() as u32) } as usize;
    union cmsgbuf {
        _hdr: cmsghdr,
        buf: [u8; BUFSIZE],
    }

    unsafe {
        let mut msg: msghdr = core::mem::zeroed();
        let mut cmsgbuf: cmsgbuf = core::mem::zeroed();

        let mut iov: iovec = iovec {
            iov_base: (*imsgbuf).r.buf.as_mut_ptr().add((*imsgbuf).r.wpos) as *mut c_void,
            iov_len: IBUF_READ_SIZE - (*imsgbuf).r.wpos, // size_of(imsgbuf->.r.buf)
        };
        msg.msg_iov = &raw mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = &raw mut cmsgbuf.buf as *mut c_void;
        msg.msg_controllen = BUFSIZE as _;

        let mut ifd: *mut imsg_fd = calloc(1, size_of::<imsg_fd>()) as *mut imsg_fd;
        if ifd.is_null() {
            return -1;
        }

        let mut n: isize;
        // this extra labeled block isn't necessary, but makes the breaks more semantic
        // goto fail => break 'fail
        // goto again => continue 'again
        'fail: {
            'again: loop {
                if getdtablecount()
                    + IMSG_FD_OVERHEAD
                    + ((CMSG_SPACE(size_of::<libc::c_int>() as u32) - CMSG_SPACE(0)) as i32
                        / size_of::<c_int>() as i32)
                    >= getdtablesize()
                {
                    errno!() = EAGAIN;
                    free(ifd as *mut c_void);
                    return -1;
                }

                n = libc::recvmsg((*imsgbuf).fd, &raw mut msg, 0);
                if n == -1 {
                    if errno!() == EINTR {
                        continue 'again;
                    }
                    break 'fail;
                }

                (*imsgbuf).r.wpos += n as usize;

                // really?
                let mut cmsg: *mut cmsghdr = CMSG_FIRSTHDR(&raw const msg);
                while !cmsg.is_null() {
                    if (*cmsg).cmsg_level == SOL_SOCKET && (*cmsg).cmsg_type == SCM_RIGHTS {
                        let j: i32 = (((cmsg as *mut u8).add((*cmsg).cmsg_len as usize).addr()
                            - CMSG_DATA(cmsg).addr())
                            / size_of::<c_int>()) as i32;
                        for i in 0..j {
                            let fd = *(CMSG_DATA(cmsg) as *mut c_int).add(i as usize);
                            if !ifd.is_null() {
                                (*ifd).fd = fd;
                                tailq_insert_tail(&raw mut (*imsgbuf).fds, ifd);
                                ifd = null_mut();
                            } else {
                                close(fd);
                            }
                        }
                    }

                    cmsg = CMSG_NXTHDR(&raw const msg, cmsg);
                }

                break; // no looping on success
            }
        }

        // fail:
        free(ifd as *mut c_void);
        n
    }
}

pub unsafe fn imsg_get(imsgbuf: *mut imsgbuf, imsg: *mut imsg) -> isize {
    unsafe {
        let mut m = MaybeUninit::<imsg>::uninit();
        #[expect(clippy::shadow_reuse)]
        let m = m.as_mut_ptr();
        let av: usize = (*imsgbuf).r.wpos;

        if IMSG_HEADER_SIZE > av {
            return 0;
        }

        memcpy(
            &raw mut (*m).hdr as *mut c_void,
            (*imsgbuf).r.buf.as_ptr() as *const c_void,
            size_of::<imsg_hdr>(),
        );
        let has_fd = (*m).hdr.len & IMSG_FD_MARK != 0;
        (*m).hdr.len &= !IMSG_FD_MARK;
        if ((*m).hdr.len as usize) < IMSG_HEADER_SIZE || (*m).hdr.len as usize > MAX_IMSGSIZE {
            errno!() = ERANGE;
            return -1;
        }
        if ((*m).hdr.len as usize) > av {
            return 0;
        }

        (*m).fd = -1;
        (*m).buf = null_mut();
        (*m).data = null_mut();

        let datalen = (*m).hdr.len as usize - IMSG_HEADER_SIZE;
        (*imsgbuf).r.rptr = (*imsgbuf).r.buf.as_mut_ptr().add(IMSG_HEADER_SIZE);
        if datalen != 0 {
            (*m).buf = ibuf_open(datalen);
            if (*m).buf.is_null() {
                return -1;
            }
            if ibuf_add((*m).buf, (*imsgbuf).r.rptr as *mut c_void, datalen) == -1 {
                // this should never fail
                ibuf_free((*m).buf);
                return -1;
            }
            (*m).data = ibuf_data((*m).buf);
        }

        if has_fd {
            (*m).fd = imsg_dequeue_fd(imsgbuf);
        }

        if ((*m).hdr.len as usize) < av {
            let left = av - (*m).hdr.len as usize;
            memmove(
                &raw mut (*imsgbuf).r.buf as *mut c_void,
                (*imsgbuf).r.buf.as_ptr().add((*m).hdr.len as usize) as *const c_void,
                left,
            );
            (*imsgbuf).r.wpos = left;
        } else {
            (*imsgbuf).r.wpos = 0;
        }

        core::ptr::copy_nonoverlapping(m, imsg, 1);

        (datalen + IMSG_HEADER_SIZE) as isize
    }
}

pub unsafe fn imsg_get_ibuf(imsg: *mut imsg, ibuf: *mut ibuf) -> c_int {
    unsafe {
        if (*imsg).buf.is_null() {
            errno!() = EBADMSG;
            return -1;
        }
        ibuf_get_ibuf((*imsg).buf, ibuf_size((*imsg).buf), ibuf)
    }
}

pub unsafe fn imsg_get_data(imsg: *mut imsg, data: *mut c_void, len: usize) -> i32 {
    unsafe {
        if len == 0 {
            errno!() = EINVAL;
            return -1;
        }
        if (*imsg).buf.is_null() || ibuf_size((*imsg).buf) != len {
            errno!() = EBADMSG;
            return -1;
        }
        ibuf_get((*imsg).buf, data, len)
    }
}

pub unsafe fn imsg_get_fd(imsg: *mut imsg) -> i32 {
    unsafe { std::ptr::replace(&raw mut (*imsg).fd, -1) }
}

pub unsafe fn imsg_get_id(imsg: *const imsg) -> u32 {
    unsafe { (*imsg).hdr.peerid }
}

pub unsafe fn imsg_get_len(imsg: *const imsg) -> usize {
    unsafe {
        if (*imsg).buf.is_null() {
            return 0;
        }
        ibuf_size((*imsg).buf)
    }
}

pub unsafe fn imsg_get_pid(imsg: *const imsg) -> pid_t {
    unsafe { (*imsg).hdr.pid as pid_t }
}

pub unsafe fn imsg_get_type(imsg: *const imsg) -> u32 {
    unsafe { (*imsg).hdr.type_ }
}

pub unsafe fn imsg_compose(
    imsgbuf: *mut imsgbuf,
    type_: u32,
    id: u32,
    pid: pid_t,
    fd: c_int,
    data: *const c_void,
    datalen: usize,
) -> i32 {
    unsafe {
        let wbuf = imsg_create(imsgbuf, type_, id, pid, datalen);
        if wbuf.is_null() {
            return -1;
        }

        if imsg_add(wbuf, data, datalen) == -1 {
            return -1;
        }

        ibuf_fd_set(wbuf, fd);
        imsg_close(imsgbuf, wbuf);

        1
    }
}

pub unsafe fn imsg_composev(
    imsgbuf: *mut imsgbuf,
    type_: u32,
    id: u32,
    pid: pid_t,
    fd: c_int,
    iov: *const iovec,
    iovcnt: c_int,
) -> c_int {
    unsafe {
        let mut datalen: usize = 0;

        for i in 0..iovcnt {
            datalen += (*iov.add(i as usize)).iov_len;
        }

        let wbuf = imsg_create(imsgbuf, type_, id, pid, datalen);
        if wbuf.is_null() {
            return -1;
        }

        for i in 0..iovcnt {
            if imsg_add(
                wbuf,
                (*iov.add(i as usize)).iov_base,
                (*iov.add(i as usize)).iov_len,
            ) == -1
            {
                return -1;
            }
        }

        ibuf_fd_set(wbuf, fd);
        imsg_close(imsgbuf, wbuf);

        1
    }
}

pub unsafe fn imsg_compose_ibuf(
    imsgbuf: *mut imsgbuf,
    type_: u32,
    id: u32,
    pid: pid_t,
    buf: *mut ibuf,
) -> i32 {
    unsafe {
        let mut hdrbuf: *mut ibuf = null_mut();

        'fail: {
            if ibuf_size(buf) + IMSG_HEADER_SIZE > MAX_IMSGSIZE {
                errno!() = ERANGE;
                break 'fail;
            }

            let mut hdr: imsg_hdr = imsg_hdr {
                type_,
                len: (ibuf_size(buf) + IMSG_HEADER_SIZE) as u32,
                peerid: id,
                pid: if pid != 0 {
                    pid as u32
                } else {
                    (*imsgbuf).pid as u32
                },
            };

            hdrbuf = ibuf_open(IMSG_HEADER_SIZE);
            if hdrbuf.is_null() {
                break 'fail;
            }
            if imsg_add(hdrbuf, &raw mut hdr as *mut c_void, size_of::<imsg_hdr>()) == -1 {
                break 'fail;
            }

            ibuf_close(&raw mut (*imsgbuf).w, hdrbuf);
            ibuf_close(&raw mut (*imsgbuf).w, buf);
            return 1;
        }

        let save_errno = errno!();
        ibuf_free(buf);
        ibuf_free(hdrbuf);
        errno!() = save_errno;
        -1
    }
}

pub unsafe fn imsg_forward(imsgbuf: *mut imsgbuf, msg: *mut imsg) -> c_int {
    unsafe {
        let mut len = 0;

        if (*msg).fd != -1 {
            close((*msg).fd);
            (*msg).fd = -1;
        }

        if !(*msg).buf.is_null() {
            ibuf_rewind((*msg).buf);
            len = ibuf_size((*msg).buf);
        }

        let wbuf = imsg_create(
            imsgbuf,
            (*msg).hdr.type_,
            (*msg).hdr.peerid,
            (*msg).hdr.pid as pid_t,
            len,
        );
        if wbuf.is_null() {
            return -1;
        }

        if !(*msg).buf.is_null() && ibuf_add_buf(wbuf, (*msg).buf) == -1 {
            ibuf_free(wbuf);
            return -1;
        }

        imsg_close(imsgbuf, wbuf);
        1
    }
}

pub unsafe fn imsg_create(
    imsgbuf: *mut imsgbuf,
    type_: u32,
    id: u32,
    pid: pid_t,
    mut datalen: usize,
) -> *mut ibuf {
    unsafe {
        datalen += IMSG_HEADER_SIZE;
        if datalen > MAX_IMSGSIZE {
            errno!() = ERANGE;
            return null_mut();
        }

        let hdr: imsg_hdr = imsg_hdr {
            type_,
            peerid: id,
            pid: if pid != 0 {
                pid as u32
            } else {
                (*imsgbuf).pid as u32
            },
            len: 0, // TODO can be uninit
        };

        let wbuf = ibuf_dynamic(datalen, MAX_IMSGSIZE);
        if wbuf.is_null() {
            return null_mut();
        }
        if imsg_add(wbuf, &raw const hdr as *const c_void, size_of::<imsg_hdr>()) == -1 {
            return null_mut();
        }

        wbuf
    }
}

pub unsafe fn imsg_add(msg: *mut ibuf, data: *const c_void, datalen: usize) -> i32 {
    unsafe {
        if datalen != 0 && ibuf_add(msg, data, datalen) == -1 {
            ibuf_free(msg);
            return -1;
        }
        datalen as i32
    }
}

pub unsafe fn imsg_close(imsgbuf: *mut imsgbuf, msg: *mut ibuf) {
    unsafe {
        let hdr: *mut imsg_hdr = (*msg).buf as *mut imsg_hdr;

        (*hdr).len = ibuf_size(msg) as u32;
        if ibuf_fd_avail(msg) != 0 {
            (*hdr).len |= IMSG_FD_MARK;
        }

        ibuf_close(&raw mut (*imsgbuf).w, msg);
    }
}

pub unsafe fn imsg_free(imsg: *mut imsg) {
    unsafe { ibuf_free((*imsg).buf) }
}

unsafe fn imsg_dequeue_fd(imsgbuf: *mut imsgbuf) -> i32 {
    unsafe {
        let Some(ifd) = NonNull::new(tailq_first(&raw mut (*imsgbuf).fds)) else {
            return -1;
        };
        #[expect(clippy::shadow_reuse)]
        let ifd = ifd.as_ptr();

        let fd = (*ifd).fd;
        tailq_remove(&raw mut (*imsgbuf).fds, ifd);
        free(ifd as *mut c_void);

        fd
    }
}

pub unsafe fn imsg_flush(imsgbuf: *mut imsgbuf) -> c_int {
    unsafe {
        while (*imsgbuf).w.queued != 0 {
            if msgbuf_write(&raw mut (*imsgbuf).w) <= 0 {
                return -1;
            }
        }
        0
    }
}

pub unsafe fn imsg_clear(imsgbuf: *mut imsgbuf) {
    unsafe {
        msgbuf_clear(&raw mut (*imsgbuf).w);

        let mut fd;
        while {
            fd = imsg_dequeue_fd(imsgbuf);
            fd != -1
        } {
            close(fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;

    /// tmux 3.8 marks a message that carries an fd with the high bit of len.
    const FD_MARK: u32 = 0x8000_0000;

    fn socketpair() -> [c_int; 2] {
        let mut sv = [-1; 2];
        let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, sv.as_mut_ptr()) };
        assert_eq!(rc, 0);
        sv
    }

    fn devnull() -> c_int {
        let fd = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY) };
        assert_ne!(fd, -1);
        fd
    }

    /// An imsgbuf in zeroed memory, as `proc_add_peer` gets it from xcalloc.
    fn new_imsgbuf(fd: c_int) -> *mut imsgbuf {
        let ibuf = Box::into_raw(Box::new(MaybeUninit::<imsgbuf>::zeroed())).cast::<imsgbuf>();
        unsafe { imsg_init(ibuf, fd) };
        ibuf
    }

    unsafe fn free_imsgbuf(ibuf: *mut imsgbuf) {
        unsafe {
            imsg_clear(ibuf);
            close((*ibuf).fd);
            drop(Box::from_raw(ibuf.cast::<MaybeUninit<imsgbuf>>()));
        }
    }

    unsafe fn send_with_fd(sock: c_int, data: &[u8], fd: c_int) {
        unsafe {
            let mut iov = iovec {
                iov_base: data.as_ptr() as *mut c_void,
                iov_len: data.len(),
            };
            let mut cbuf = [0u64; 4];
            let mut msg: msghdr = core::mem::zeroed();
            msg.msg_iov = &raw mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = cbuf.as_mut_ptr().cast();
            msg.msg_controllen = CMSG_SPACE(size_of::<c_int>() as u32) as _;
            let cmsg = CMSG_FIRSTHDR(&raw const msg);
            (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<c_int>() as u32) as _;
            (*cmsg).cmsg_level = SOL_SOCKET;
            (*cmsg).cmsg_type = SCM_RIGHTS;
            *CMSG_DATA(cmsg).cast::<c_int>() = fd;
            assert_eq!(libc::sendmsg(sock, &raw const msg, 0), data.len() as isize);
            close(fd);
        }
    }

    #[test]
    fn the_len_of_a_message_with_an_fd_has_the_fd_mark() {
        unsafe {
            let sv = socketpair();
            let ibuf = new_imsgbuf(sv[0]);
            let data = 7u32;
            let p = (&raw const data).cast();
            assert_eq!(imsg_compose(ibuf, 104, 8, 0, devnull(), p, 4), 1);
            assert_eq!(imsg_compose(ibuf, 200, 8, 0, -1, p, 4), 1);
            assert_eq!(imsg_flush(ibuf), 0);

            let mut wire = [0u8; 40];
            let mut got = 0;
            while got < wire.len() {
                let n = libc::read(sv[1], wire[got..].as_mut_ptr().cast(), wire.len() - got);
                assert!(n > 0);
                got += n as usize;
            }
            let len = |at: usize| u32::from_ne_bytes(wire[at + 4..at + 8].try_into().unwrap());
            assert_eq!(len(0), FD_MARK | 20);
            assert_eq!(len(20), 20);

            free_imsgbuf(ibuf);
            close(sv[1]);
        }
    }

    /// A message from tmux 3.8 with the fd mark gets the fd sent with it, and len
    /// without the mark.
    #[test]
    fn a_message_with_the_fd_mark_gets_its_fd() {
        unsafe {
            let sv = socketpair();
            let mut wire = [0u8; 20];
            for (i, v) in [104, FD_MARK | 20, 8, 1, 7].into_iter().enumerate() {
                wire[i * 4..i * 4 + 4].copy_from_slice(&u32::to_ne_bytes(v));
            }
            send_with_fd(sv[1], &wire, devnull());

            let ibuf = new_imsgbuf(sv[0]);
            assert!(imsg_read(ibuf) > 0);
            let mut m = MaybeUninit::<imsg>::zeroed();
            let m = m.as_mut_ptr();
            assert_eq!(imsg_get(ibuf, m), 20);
            assert_eq!((*m).hdr.len, 20);
            assert_eq!(imsg_get_len(m), 4);
            let fd = imsg_get_fd(m);
            assert_ne!(fd, -1);
            close(fd);
            imsg_free(m);

            free_imsgbuf(ibuf);
            close(sv[1]);
        }
    }

    // The tests below pin the bytes and the results of the message code over a socketpair. They
    // reach the code only through `End`, so a change of the API changes only the code of `End`.

    /// The errno of the last call that failed.
    fn last_errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    /// A message that `End::get` took out.
    #[derive(Debug)]
    struct Got {
        type_: u32,
        len: u32,
        peerid: u32,
        pid: u32,
        data: Vec<u8>,
        fd: Option<c_int>,
    }

    /// One end of a message channel, on a socket.
    struct End {
        ib: *mut imsgbuf,
    }

    impl End {
        fn new(fd: c_int) -> End {
            End {
                ib: new_imsgbuf(fd),
            }
        }

        fn compose(
            &mut self,
            type_: u32,
            id: u32,
            pid: pid_t,
            data: &[u8],
            fd: Option<c_int>,
        ) -> Result<(), i32> {
            // SAFETY: `ib` is a valid imsgbuf, and `data` is valid for its length.
            let rc = unsafe {
                imsg_compose(
                    self.ib,
                    type_,
                    id,
                    pid,
                    fd.unwrap_or(-1),
                    data.as_ptr().cast(),
                    data.len(),
                )
            };
            if rc == 1 { Ok(()) } else { Err(last_errno()) }
        }

        /// Write all that is queued: true when it worked.
        fn flush(&mut self) -> bool {
            // SAFETY: `ib` is a valid imsgbuf.
            unsafe { imsg_flush(self.ib) == 0 }
        }

        /// One write of the queue: `Ok(true)` when it wrote, `Ok(false)` for a write of 0 bytes.
        fn write_once(&mut self) -> Result<bool, i32> {
            // SAFETY: `ib` is a valid imsgbuf.
            match unsafe { msgbuf_write(&raw mut (*self.ib).w) } {
                -1 => Err(last_errno()),
                0 => {
                    assert_eq!(last_errno(), 0);
                    Ok(false)
                }
                _ => Ok(true),
            }
        }

        fn queued(&self) -> usize {
            // SAFETY: `ib` is a valid imsgbuf.
            unsafe { (*self.ib).w.queued as usize }
        }

        /// One read from the socket: the number of bytes, or the errno.
        fn read(&mut self) -> Result<usize, i32> {
            // SAFETY: `ib` is a valid imsgbuf.
            let n = unsafe { imsg_read(self.ib) };
            if n == -1 {
                Err(last_errno())
            } else {
                Ok(n as usize)
            }
        }

        /// The next message that was read, none when more bytes are needed, or the errno.
        fn get(&mut self) -> Result<Option<Got>, i32> {
            // SAFETY: `ib` is a valid imsgbuf; `m` is filled when imsg_get gives more than 0, and
            // then `data` points to `hdr.len` minus the header bytes (or is null for none).
            unsafe {
                let mut m = MaybeUninit::<imsg>::zeroed();
                let m = m.as_mut_ptr();
                match imsg_get(self.ib, m) {
                    -1 => return Err(last_errno()),
                    0 => return Ok(None),
                    _ => {}
                }
                let datalen = (*m).hdr.len as usize - IMSG_HEADER_SIZE;
                let data = if datalen == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts((*m).data.cast::<u8>(), datalen).to_vec()
                };
                let got = Got {
                    type_: (*m).hdr.type_,
                    len: (*m).hdr.len,
                    peerid: (*m).hdr.peerid,
                    pid: (*m).hdr.pid,
                    data,
                    fd: Some(imsg_get_fd(m)).filter(|fd| *fd != -1),
                };
                imsg_free(m);
                Ok(Some(got))
            }
        }
    }

    impl Drop for End {
        fn drop(&mut self) {
            // SAFETY: `ib` is a valid imsgbuf, made by `new_imsgbuf`, and it is freed once.
            unsafe { free_imsgbuf(self.ib) }
        }
    }

    /// An `End` on one side of a socketpair, and the other side as a plain stream.
    fn end_and_stream() -> (End, UnixStream) {
        let (a, b) = UnixStream::pair().unwrap();
        (End::new(a.into_raw_fd()), b)
    }

    /// Two `End`s that talk to each other.
    fn two_ends() -> (End, End) {
        let (a, b) = UnixStream::pair().unwrap();
        (End::new(a.into_raw_fd()), End::new(b.into_raw_fd()))
    }

    /// The bytes of a message header (native byte order, as on the wire).
    fn header(type_: u32, len: u32, peerid: u32, pid: u32) -> Vec<u8> {
        [type_, len, peerid, pid]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect()
    }

    fn read_exactly(stream: &mut UnixStream, n: usize) -> Vec<u8> {
        let mut bytes = vec![0; n];
        stream.read_exact(&mut bytes).unwrap();
        bytes
    }

    /// A pipe: the fd of the read end and the fd of the write end.
    fn pipe_fds() -> (c_int, c_int) {
        let (r, w) = std::io::pipe().unwrap();
        (
            std::os::fd::OwnedFd::from(r).into_raw_fd(),
            std::os::fd::OwnedFd::from(w).into_raw_fd(),
        )
    }

    /// Write one byte to `fd` and close it.
    fn write_byte_and_close(fd: c_int, byte: u8) {
        // SAFETY: the pointer is valid for one byte; `fd` is open and the caller gives it up.
        unsafe {
            assert_eq!(libc::write(fd, (&raw const byte).cast(), 1), 1);
            close(fd);
        }
    }

    /// Read one byte from `fd` and close it.
    fn read_byte_and_close(fd: c_int) -> u8 {
        let mut byte = 0u8;
        // SAFETY: the pointer is valid for one byte; `fd` is open and the caller gives it up.
        unsafe {
            assert_eq!(libc::read(fd, (&raw mut byte).cast(), 1), 1);
            close(fd);
        }
        byte
    }

    #[test]
    fn the_header_and_the_data_go_on_the_wire_in_native_byte_order() {
        let (mut a, mut b) = end_and_stream();
        a.compose(101, 7, 4242, &[1, 2, 3, 4, 5], None).unwrap();
        a.compose(102, 8, 4243, &[], None).unwrap();
        assert_eq!(a.queued(), 2);
        assert!(a.flush());
        assert_eq!(a.queued(), 0);

        let mut want = header(101, 21, 7, 4242);
        want.extend([1, 2, 3, 4, 5]);
        want.extend(header(102, 16, 8, 4243));
        assert_eq!(read_exactly(&mut b, want.len()), want);
    }

    #[test]
    fn a_pid_of_0_is_the_process_id_and_other_pids_are_kept() {
        let (mut a, mut b) = end_and_stream();
        a.compose(1, 2, 0, &[], None).unwrap();
        a.compose(1, 2, -1, &[], None).unwrap();
        assert!(a.flush());

        let mut want = header(1, 16, 2, std::process::id());
        want.extend(header(1, 16, 2, u32::MAX));
        assert_eq!(read_exactly(&mut b, want.len()), want);
    }

    #[test]
    fn the_len_on_the_wire_has_the_fd_mark_only_for_a_message_with_an_fd() {
        let (mut a, mut b) = end_and_stream();
        a.compose(104, 8, 5, &[9, 9], Some(devnull())).unwrap();
        a.compose(105, 8, 5, &[], None).unwrap();
        assert!(a.flush());

        let mut want = header(104, FD_MARK | 18, 8, 5);
        want.extend([9, 9]);
        want.extend(header(105, 16, 8, 5));
        assert_eq!(read_exactly(&mut b, want.len()), want);
    }

    #[test]
    fn the_messages_that_one_end_wrote_come_out_at_the_other_end() {
        let (mut a, mut b) = two_ends();
        a.compose(1, 10, 100, &[1, 2, 3], None).unwrap();
        a.compose(2, 11, 101, &[], None).unwrap();
        a.compose(3, 12, 0, &[0xff; 100], None).unwrap();
        assert!(a.flush());

        assert_eq!(b.read(), Ok(19 + 16 + 116));
        let m = b.get().unwrap().unwrap();
        assert_eq!((m.type_, m.len, m.peerid, m.pid), (1, 19, 10, 100));
        assert_eq!((m.data, m.fd), (vec![1, 2, 3], None));
        let m = b.get().unwrap().unwrap();
        assert_eq!((m.type_, m.len, m.peerid, m.pid), (2, 16, 11, 101));
        assert_eq!((m.data, m.fd), (vec![], None));
        let m = b.get().unwrap().unwrap();
        assert_eq!(
            (m.type_, m.len, m.peerid, m.pid),
            (3, 116, 12, std::process::id())
        );
        assert_eq!((m.data, m.fd), (vec![0xff; 100], None));
        assert!(b.get().unwrap().is_none());
    }

    #[test]
    fn a_message_with_an_fd_brings_the_fd_and_the_fds_keep_their_order() {
        let (mut a, mut b) = two_ends();
        let (r1, w1) = pipe_fds();
        let (r2, w2) = pipe_fds();
        a.compose(1, 0, 1, &[1], Some(w1)).unwrap();
        a.compose(2, 0, 1, &[2], None).unwrap();
        a.compose(3, 0, 1, &[3], Some(w2)).unwrap();
        assert!(a.flush());

        let mut got = Vec::new();
        while got.len() < 3 {
            assert!(b.read().unwrap() > 0);
            while let Some(m) = b.get().unwrap() {
                got.push(m);
            }
        }
        assert_eq!(got.iter().map(|m| m.type_).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(got[0].len, 17);
        assert_eq!(got[1].fd, None);
        write_byte_and_close(got[0].fd.unwrap(), b'x');
        write_byte_and_close(got[2].fd.unwrap(), b'y');
        assert_eq!(read_byte_and_close(r1), b'x');
        assert_eq!(read_byte_and_close(r2), b'y');
    }

    #[test]
    fn a_write_stops_before_a_message_with_an_fd_and_the_next_one_starts_with_it() {
        let (mut a, mut b) = two_ends();
        let (r, w) = pipe_fds();
        let (r4, w4) = pipe_fds();
        a.compose(1, 0, 1, &[], None).unwrap();
        a.compose(2, 0, 1, &[], Some(w)).unwrap();
        a.compose(3, 0, 1, &[], None).unwrap();
        a.compose(4, 0, 1, &[], Some(w4)).unwrap();
        assert_eq!(a.write_once(), Ok(true));
        assert_eq!(a.queued(), 3);
        assert_eq!(a.write_once(), Ok(true));
        assert_eq!(a.queued(), 1);
        assert_eq!(a.write_once(), Ok(true));
        assert_eq!(a.queued(), 0);

        let mut types = Vec::new();
        let mut fds = Vec::new();
        while types.len() < 4 {
            assert!(b.read().unwrap() > 0);
            while let Some(m) = b.get().unwrap() {
                types.push(m.type_);
                fds.push(m.fd);
            }
        }
        assert_eq!(types, [1, 2, 3, 4]);
        assert_eq!(fds[0], None);
        assert_eq!(fds[2], None);
        write_byte_and_close(fds[1].unwrap(), b'z');
        assert_eq!(read_byte_and_close(r), b'z');
        write_byte_and_close(fds[3].unwrap(), b'w');
        assert_eq!(read_byte_and_close(r4), b'w');
    }

    #[test]
    fn a_write_sends_at_most_1024_messages() {
        let (mut a, mut b) = end_and_stream();
        for i in 0..1100 {
            a.compose(i, 0, 1, &[], None).unwrap();
        }
        assert_eq!(a.queued(), 1100);
        assert_eq!(a.write_once(), Ok(true));
        assert_eq!(a.queued(), 76);
        assert_eq!(read_exactly(&mut b, 1024 * 16).len(), 1024 * 16);
        assert!(a.flush());
        assert_eq!(a.queued(), 0);
        let rest = read_exactly(&mut b, 76 * 16);
        assert_eq!(&rest[..16], &header(1024, 16, 0, 1)[..]);
    }

    #[test]
    fn a_partial_write_keeps_the_rest_and_the_bytes_come_out_in_order() {
        let (a, mut b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        let mut a = End::new(a.into_raw_fd());

        let mut want = Vec::new();
        for i in 0..900u32 {
            let data = vec![i as u8; 1000];
            a.compose(i, 0, 1, &data, None).unwrap();
            want.extend(header(i, 1016, 0, 1));
            want.extend(data);
        }
        // The socket takes less than all of it: the first write leaves messages in the queue.
        assert_eq!(a.write_once(), Ok(true));
        assert!(a.queued() > 0);

        let mut got = Vec::new();
        let mut chunk = [0u8; 65536];
        while a.queued() > 0 {
            match a.write_once() {
                Ok(true) => {}
                Err(libc::EAGAIN) => {}
                other => panic!("{other:?}"),
            }
            while let Ok(n) = b.read(&mut chunk) {
                got.extend_from_slice(&chunk[..n]);
            }
        }
        while let Ok(n) = b.read(&mut chunk) {
            got.extend_from_slice(&chunk[..n]);
        }
        assert_eq!(got.len(), want.len());
        assert!(got == want);
    }

    #[test]
    fn a_write_of_an_empty_queue_gives_0_and_a_full_socket_gives_eagain() {
        let (a, _b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        let mut a = End::new(a.into_raw_fd());
        assert_eq!(a.write_once(), Ok(false));
        assert!(a.flush());

        let data = vec![0u8; MAX_IMSGSIZE - IMSG_HEADER_SIZE];
        while a.write_once() != Err(libc::EAGAIN) {
            a.compose(1, 0, 1, &data, None).unwrap();
        }
        assert!(!a.flush());
        assert!(a.queued() > 0);
    }

    #[test]
    fn a_message_split_over_two_reads_comes_out_whole() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into_raw_fd());
        let mut wire = header(7, 26, 3, 4);
        wire.extend(1..=10);

        b.write_all(&wire[..5]).unwrap();
        assert_eq!(a.read(), Ok(5));
        assert!(a.get().unwrap().is_none());
        b.write_all(&wire[5..20]).unwrap();
        assert_eq!(a.read(), Ok(15));
        assert!(a.get().unwrap().is_none());
        b.write_all(&wire[20..]).unwrap();
        assert_eq!(a.read(), Ok(6));
        let m = a.get().unwrap().unwrap();
        assert_eq!((m.type_, m.len, m.peerid, m.pid), (7, 26, 3, 4));
        assert_eq!(m.data, (1..=10).collect::<Vec<u8>>());
        assert!(a.get().unwrap().is_none());
    }

    #[test]
    fn a_read_at_the_end_of_the_stream_gives_0() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into_raw_fd());
        drop(b);
        assert_eq!(a.read(), Ok(0));
    }

    #[test]
    fn a_len_that_is_too_small_or_too_large_gives_erange_and_keeps_the_bytes() {
        for len in [0, 15, 16385, 0x7fff_ffff, FD_MARK | 15, FD_MARK | 16385] {
            let (a, mut b) = UnixStream::pair().unwrap();
            let mut a = End::new(a.into_raw_fd());
            b.write_all(&header(1, len, 0, 0)).unwrap();
            assert_eq!(a.read(), Ok(16));
            assert_eq!(a.get().unwrap_err(), libc::ERANGE, "len {len:#x}");
            assert_eq!(a.get().unwrap_err(), libc::ERANGE, "len {len:#x}");
        }
        for len in [16, FD_MARK | 16, 16384] {
            let (a, mut b) = UnixStream::pair().unwrap();
            let mut a = End::new(a.into_raw_fd());
            b.write_all(&header(1, len, 0, 0)).unwrap();
            assert_eq!(a.read(), Ok(16));
            assert!(a.get().is_ok(), "len {len:#x}");
        }
    }

    #[test]
    fn a_message_of_the_largest_size_works_and_a_larger_one_is_refused() {
        let (mut a, mut b) = two_ends();
        let data = vec![5u8; MAX_IMSGSIZE - IMSG_HEADER_SIZE];
        a.compose(1, 0, 1, &data, None).unwrap();
        assert_eq!(
            a.compose(1, 0, 1, &[0; MAX_IMSGSIZE - IMSG_HEADER_SIZE + 1], None),
            Err(libc::ERANGE)
        );
        assert_eq!(a.queued(), 1);
        assert!(a.flush());
        assert_eq!(b.read(), Ok(MAX_IMSGSIZE));
        let m = b.get().unwrap().unwrap();
        assert_eq!(m.len as usize, MAX_IMSGSIZE);
        assert!(m.data == data);
    }

    #[test]
    fn the_mark_without_a_queued_fd_gives_a_message_without_an_fd() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into_raw_fd());
        b.write_all(&header(1, FD_MARK | 16, 0, 0)).unwrap();
        assert_eq!(a.read(), Ok(16));
        let m = a.get().unwrap().unwrap();
        assert_eq!((m.len, m.fd), (16, None));
    }

    #[test]
    fn an_fd_without_the_mark_stays_queued_for_the_next_message_with_the_mark() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into_raw_fd());
        let (r, w) = pipe_fds();
        // SAFETY: the socket is open and `send_with_fd` gives `w` up.
        unsafe { send_with_fd(std::os::fd::AsRawFd::as_raw_fd(&b), &header(1, 16, 0, 0), w) };
        b.write_all(&header(2, FD_MARK | 16, 0, 0)).unwrap();
        let mut got = Vec::new();
        while got.len() < 2 {
            assert!(a.read().unwrap() > 0);
            while let Some(m) = a.get().unwrap() {
                got.push(m);
            }
        }
        assert_eq!(got[0].fd, None);
        write_byte_and_close(got[1].fd.unwrap(), b'q');
        assert_eq!(read_byte_and_close(r), b'q');
    }
}
