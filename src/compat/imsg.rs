#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use libc::{EINTR, ERANGE, pid_t};

use super::imsg_buffer::{MsgBuf, WBuf};
use crate::sys::{Errno, recvmsg};

pub const IBUF_READ_SIZE: usize = 65535;
pub const IMSG_HEADER_SIZE: usize = size_of::<ImsgHdr>();
pub const MAX_IMSGSIZE: usize = 16384;

/// The high bit of len on the wire says the message carries an fd (as in tmux 3.8).
const IMSG_FD_MARK: u32 = 0x8000_0000;

/// The header of a message on the wire: four `u32` in native byte order.
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct ImsgHdr {
    pub type_: u32,
    /// The size of the message with the header. On the wire it has `IMSG_FD_MARK` when an fd
    /// rides with the message; here the mark is not in it.
    pub len: u32,
    pub peerid: u32,
    pub pid: u32,
}

impl ImsgHdr {
    /// The bytes of the header on the wire.
    fn to_bytes(self) -> [u8; IMSG_HEADER_SIZE] {
        let fields = [self.type_, self.len, self.peerid, self.pid];
        std::array::from_fn(|i| fields[i / 4].to_ne_bytes()[i % 4])
    }

    fn from_bytes(bytes: &[u8; IMSG_HEADER_SIZE]) -> ImsgHdr {
        let field = |n: usize| u32::from_ne_bytes(std::array::from_fn(|i| bytes[n * 4 + i]));
        ImsgHdr {
            type_: field(0),
            len: field(1),
            peerid: field(2),
            pid: field(3),
        }
    }
}

/// A message that was read: the header, the fd that came with it (if any), and the data.
pub struct Imsg {
    pub hdr: ImsgHdr,
    pub fd: Option<OwnedFd>,
    pub data: Vec<u8>,
}

/// A channel of messages on a socket (C: `imsgbuf`): the bytes that were read and wait to be
/// cut into messages, the fds that came with them, and the queue of messages to write.
pub struct ImsgBuf {
    fd: OwnedFd,
    pid: pid_t,
    /// The bytes that were read: `r[..wpos]`. The buffer has the size `IBUF_READ_SIZE`.
    r: Vec<u8>,
    wpos: usize,
    /// The fds that came with the bytes and were not given to a message, oldest first.
    fds: VecDeque<OwnedFd>,
    w: MsgBuf,
}

impl ImsgBuf {
    /// A channel on a socket; it owns the socket and closes it when it is dropped.
    pub fn new(fd: OwnedFd) -> ImsgBuf {
        ImsgBuf {
            fd,
            pid: std::process::id() as i32,
            r: vec![0; IBUF_READ_SIZE],
            wpos: 0,
            fds: VecDeque::new(),
            w: MsgBuf::default(),
        }
    }

    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// Read what the socket has, once (C: `imsgbuf_read`): the count of bytes, 0 at the end of
    /// the stream. An fd that comes with the bytes is queued. The read does not look at the room
    /// in the table of fds (tmux 3.8 does not): a peer that is gone must give its end of stream
    /// also when the table is full.
    pub fn read(&mut self) -> Result<usize, Errno> {
        loop {
            let room = self.r.get_mut(self.wpos..).unwrap_or_default();
            let (n, fd) = match recvmsg(self.fd.as_fd(), room) {
                Err(Errno(EINTR)) => continue,
                Err(e) => return Err(e),
                Ok(read) => read,
            };

            self.wpos += n;
            self.fds.extend(fd);
            return Ok(n);
        }
    }

    /// Take the next whole message out of the bytes that were read (C: `imsg_get`), or none when
    /// more bytes are needed. A size in the header that is below the header or above
    /// `MAX_IMSGSIZE` is `ERANGE`, and the bytes stay. A message with the fd mark gets the oldest
    /// fd in the queue, or none.
    pub fn get(&mut self) -> Result<Option<Imsg>, Errno> {
        let av = self.wpos;
        if IMSG_HEADER_SIZE > av {
            return Ok(None);
        }
        let Some(head) = self.r.first_chunk::<IMSG_HEADER_SIZE>() else {
            return Ok(None);
        };
        let mut hdr = ImsgHdr::from_bytes(head);
        let has_fd = hdr.len & IMSG_FD_MARK != 0;
        hdr.len &= !IMSG_FD_MARK;
        let len = hdr.len as usize;
        if !(IMSG_HEADER_SIZE..=MAX_IMSGSIZE).contains(&len) {
            return Err(Errno(ERANGE));
        }
        if len > av {
            return Ok(None);
        }

        let data = self
            .r
            .get(IMSG_HEADER_SIZE..len)
            .unwrap_or_default()
            .to_vec();
        let fd = if has_fd { self.fds.pop_front() } else { None };

        self.r.copy_within(len..av, 0);
        self.wpos = av - len;

        Ok(Some(Imsg { hdr, fd, data }))
    }

    /// Queue a message (C: `imsg_compose`). The header has `pid`, or the process id when `pid`
    /// is 0, and the fd mark when there is an fd. The queue owns the fd, and closes it after it
    /// went with the first bytes of the message. A message with a header and data above
    /// `MAX_IMSGSIZE` is `ERANGE`, and the fd is closed.
    pub fn compose(
        &mut self,
        type_: u32,
        id: u32,
        pid: pid_t,
        fd: Option<OwnedFd>,
        data: &[u8],
    ) -> Result<(), Errno> {
        let len = match data.len().checked_add(IMSG_HEADER_SIZE) {
            Some(len) if len <= MAX_IMSGSIZE => len,
            _ => return Err(Errno(ERANGE)),
        };

        let hdr = ImsgHdr {
            type_,
            len: len as u32 | if fd.is_some() { IMSG_FD_MARK } else { 0 },
            peerid: id,
            pid: if pid != 0 {
                pid as u32
            } else {
                self.pid as u32
            },
        };
        let mut bytes = Vec::with_capacity(len);
        bytes.extend_from_slice(&hdr.to_bytes());
        bytes.extend_from_slice(data);

        self.w.push(WBuf::new(bytes, fd));
        Ok(())
    }

    /// The number of messages that wait to be written.
    pub fn queued(&self) -> usize {
        self.w.queued()
    }

    /// One write of the queue to the socket (C: `msgbuf_write`): `Ok(false)` when it wrote no
    /// bytes, an error is the errno (`ENOBUFS` is `EAGAIN`).
    pub fn write(&mut self) -> Result<bool, Errno> {
        self.w.write(self.fd.as_fd())
    }

    /// Write until the queue is empty (C: `imsg_flush`). It stops at the first error, also at a
    /// write of no bytes (then the errno is 0, as in C).
    pub fn flush(&mut self) -> Result<(), Errno> {
        while self.w.queued() != 0 {
            if !self.write()? {
                return Err(Errno(0));
            }
        }
        Ok(())
    }

    /// Drop the queue of messages, front to back (each closes its fd), then the fds that came and
    /// were not taken (C: `imsg_clear`).
    pub fn clear(&mut self) {
        drop(std::mem::take(&mut self.w));
        self.fds.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::{IoSlice, Read, Write};
    use std::os::unix::net::UnixStream;

    /// tmux 3.8 marks a message that carries an fd with the high bit of len.
    const FD_MARK: u32 = 0x8000_0000;

    fn devnull() -> OwnedFd {
        File::open("/dev/null").unwrap().into()
    }

    /// Send the bytes of `data` on a socket with the fd `fd` in the control message (as a tmux 3.8
    /// peer does); the fd is closed here.
    fn send_with_fd(sock: BorrowedFd<'_>, data: &[u8], fd: OwnedFd) {
        let sent = crate::sys::sendmsg(sock, &[IoSlice::new(data)], Some(fd.as_fd()));
        assert_eq!(sent, Ok(data.len()));
    }

    #[test]
    fn the_len_of_a_message_with_an_fd_has_the_fd_mark() {
        let (mut a, mut peer) = end_and_stream();
        let data = 7u32.to_ne_bytes();
        a.compose(104, 8, 0, &data, Some(devnull())).unwrap();
        a.compose(200, 8, 0, &data, None).unwrap();
        assert!(a.flush());

        let wire = read_exactly(&mut peer, 40);
        let len = |at: usize| u32::from_ne_bytes(wire[at + 4..at + 8].try_into().unwrap());
        assert_eq!(len(0), FD_MARK | 20);
        assert_eq!(len(20), 20);
    }

    /// A message from tmux 3.8 with the fd mark gets the fd sent with it, and len
    /// without the mark.
    #[test]
    fn a_message_with_the_fd_mark_gets_its_fd() {
        let (a, peer) = UnixStream::pair().unwrap();
        let mut wire = [0u8; 20];
        for (i, v) in [104, FD_MARK | 20, 8, 1, 7].into_iter().enumerate() {
            wire[i * 4..i * 4 + 4].copy_from_slice(&u32::to_ne_bytes(v));
        }
        send_with_fd(peer.as_fd(), &wire, devnull());

        let mut a = End::new(a.into());
        assert!(a.read().unwrap() > 0);
        let m = a.get().unwrap().unwrap();
        assert_eq!(m.len, 20);
        assert_eq!(m.len as usize - IMSG_HEADER_SIZE, 4);
        assert!(m.fd.is_some());
    }

    // The tests below pin the bytes and the results of the message code over a socketpair. They
    // reach the code only through `End`, so a change of the API changes only the code of `End`.

    /// An fd that came with a message. Two of them are equal when they have the same number, so
    /// that a test can compare the fd of a message with `None`.
    #[derive(Debug)]
    struct Fd(OwnedFd);

    impl PartialEq for Fd {
        fn eq(&self, other: &Fd) -> bool {
            std::os::fd::AsRawFd::as_raw_fd(&self.0) == std::os::fd::AsRawFd::as_raw_fd(&other.0)
        }
    }

    impl From<Fd> for OwnedFd {
        fn from(fd: Fd) -> OwnedFd {
            fd.0
        }
    }

    /// A message that `End::get` took out.
    #[derive(Debug)]
    struct Got {
        type_: u32,
        len: u32,
        peerid: u32,
        pid: u32,
        data: Vec<u8>,
        fd: Option<Fd>,
    }

    /// One end of a message channel, on a socket.
    struct End {
        ib: ImsgBuf,
    }

    impl End {
        fn new(fd: OwnedFd) -> End {
            End {
                ib: ImsgBuf::new(fd),
            }
        }

        fn compose(
            &mut self,
            type_: u32,
            id: u32,
            pid: pid_t,
            data: &[u8],
            fd: Option<OwnedFd>,
        ) -> Result<(), i32> {
            self.ib.compose(type_, id, pid, fd, data).map_err(|e| e.0)
        }

        /// Write all that is queued: true when it worked.
        fn flush(&mut self) -> bool {
            self.ib.flush().is_ok()
        }

        /// One write of the queue: `Ok(true)` when it wrote, `Ok(false)` for a write of 0 bytes.
        fn write_once(&mut self) -> Result<bool, i32> {
            self.ib.write().map_err(|e| e.0)
        }

        fn queued(&self) -> usize {
            self.ib.queued()
        }

        /// One read from the socket: the number of bytes, or the errno.
        fn read(&mut self) -> Result<usize, i32> {
            self.ib.read().map_err(|e| e.0)
        }

        /// The next message that was read, none when more bytes are needed, or the errno.
        fn get(&mut self) -> Result<Option<Got>, i32> {
            let msg = self.ib.get().map_err(|e| e.0)?;
            Ok(msg.map(|m| Got {
                type_: m.hdr.type_,
                len: m.hdr.len,
                peerid: m.hdr.peerid,
                pid: m.hdr.pid,
                data: m.data,
                fd: m.fd.map(Fd),
            }))
        }
    }

    /// An `End` on one side of a socketpair, and the other side as a plain stream.
    fn end_and_stream() -> (End, UnixStream) {
        let (a, b) = UnixStream::pair().unwrap();
        (End::new(a.into()), b)
    }

    /// Two `End`s that talk to each other.
    fn two_ends() -> (End, End) {
        let (a, b) = UnixStream::pair().unwrap();
        (End::new(a.into()), End::new(b.into()))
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
    /// Write the queue of `end` and read `n` bytes from `stream` in turns (both do not block): a
    /// socket holds only some KB (about 8 KB on macOS), so one write of all would wait.
    fn write_and_read(end: &mut End, stream: &mut UnixStream, n: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut buf = [0; 4096];
        while bytes.len() < n {
            match end.write_once() {
                Ok(_) | Err(libc::EAGAIN) => {}
                Err(e) => panic!("write: errno {e}"),
            }
            match stream.read(&mut buf) {
                Ok(got) => {
                    assert!(got > 0);
                    bytes.extend_from_slice(&buf[..got]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("read: {e}"),
            }
        }
        bytes
    }

    /// A pipe: the fd of the read end and the fd of the write end.
    fn pipe_fds() -> (OwnedFd, OwnedFd) {
        let (r, w) = std::io::pipe().unwrap();
        (r.into(), w.into())
    }

    /// Write one byte to `fd` and close it.
    fn write_byte_and_close(fd: impl Into<OwnedFd>, byte: u8) {
        File::from(fd.into()).write_all(&[byte]).unwrap();
    }

    /// Read one byte from `fd` and close it.
    fn read_byte_and_close(fd: impl Into<OwnedFd>) -> u8 {
        let mut byte = [0u8];
        File::from(fd.into()).read_exact(&mut byte).unwrap();
        byte[0]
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
        write_byte_and_close(got[0].fd.take().unwrap(), b'x');
        write_byte_and_close(got[2].fd.take().unwrap(), b'y');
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
        write_byte_and_close(fds[1].take().unwrap(), b'z');
        assert_eq!(read_byte_and_close(r), b'z');
        write_byte_and_close(fds[3].take().unwrap(), b'w');
        assert_eq!(read_byte_and_close(r4), b'w');
    }

    #[test]
    fn a_write_sends_at_most_1024_messages() {
        let (a, mut b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        let mut a = End::new(a.into());
        for i in 0..1100 {
            a.compose(i, 0, 1, &[], None).unwrap();
        }
        assert_eq!(a.queued(), 1100);
        assert_eq!(a.write_once(), Ok(true));
        // The 17600 bytes fit in a socket of Linux, so the limit of 1024 is what ends the write
        // there; a socket of macOS takes about 8 KB, fewer messages.
        assert!((1..=1024).contains(&(1100 - a.queued())));
        let bytes = write_and_read(&mut a, &mut b, 1100 * 16);
        assert_eq!(a.queued(), 0);
        // The messages of the second write follow those of the first, in order.
        for (i, message) in bytes.chunks(16).enumerate() {
            assert_eq!(message, &header(i as u32, 16, 0, 1)[..]);
        }
    }

    #[test]
    fn a_partial_write_keeps_the_rest_and_the_bytes_come_out_in_order() {
        let (a, mut b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        let mut a = End::new(a.into());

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
        let mut a = End::new(a.into());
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
        let mut a = End::new(a.into());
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
    fn a_read_with_no_bytes_from_a_socket_that_does_not_block_gives_eagain() {
        let (a, _b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        let mut a = End::new(a.into());
        assert_eq!(a.read(), Err(libc::EAGAIN));
    }

    #[test]
    fn a_read_at_the_end_of_the_stream_gives_0() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into());
        drop(b);
        assert_eq!(a.read(), Ok(0));
    }

    #[test]
    fn a_len_that_is_too_small_or_too_large_gives_erange_and_keeps_the_bytes() {
        for len in [0, 15, 16385, 0x7fff_ffff, FD_MARK | 15, FD_MARK | 16385] {
            let (a, mut b) = UnixStream::pair().unwrap();
            let mut a = End::new(a.into());
            b.write_all(&header(1, len, 0, 0)).unwrap();
            assert_eq!(a.read(), Ok(16));
            assert_eq!(a.get().unwrap_err(), libc::ERANGE, "len {len:#x}");
            assert_eq!(a.get().unwrap_err(), libc::ERANGE, "len {len:#x}");
        }
        for len in [16, FD_MARK | 16, 16384] {
            let (a, mut b) = UnixStream::pair().unwrap();
            let mut a = End::new(a.into());
            b.write_all(&header(1, len, 0, 0)).unwrap();
            assert_eq!(a.read(), Ok(16));
            assert!(a.get().is_ok(), "len {len:#x}");
        }
    }

    #[test]
    fn a_message_of_the_largest_size_works_and_a_larger_one_is_refused() {
        let (a, b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        let (mut a, mut b) = (End::new(a.into()), End::new(b.into()));
        let data = vec![5u8; MAX_IMSGSIZE - IMSG_HEADER_SIZE];
        a.compose(1, 0, 1, &data, None).unwrap();
        assert_eq!(
            a.compose(1, 0, 1, &[0; MAX_IMSGSIZE - IMSG_HEADER_SIZE + 1], None),
            Err(libc::ERANGE)
        );
        assert_eq!(a.queued(), 1);
        // The message goes over in parts, as the socket takes them (about 8 KB on macOS).
        let m = loop {
            match a.write_once() {
                Ok(_) | Err(libc::EAGAIN) => {}
                Err(e) => panic!("write: errno {e}"),
            }
            match b.read() {
                Ok(n) => assert!(n > 0),
                Err(libc::EAGAIN) => {}
                Err(e) => panic!("read: errno {e}"),
            }
            if let Some(m) = b.get().unwrap() {
                break m;
            }
        };
        assert_eq!(a.queued(), 0);
        assert_eq!(m.len as usize, MAX_IMSGSIZE);
        assert!(m.data == data);
    }

    #[test]
    fn the_mark_without_a_queued_fd_gives_a_message_without_an_fd() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into());
        b.write_all(&header(1, FD_MARK | 16, 0, 0)).unwrap();
        assert_eq!(a.read(), Ok(16));
        let m = a.get().unwrap().unwrap();
        assert_eq!((m.len, m.fd), (16, None));
    }

    #[test]
    fn an_fd_without_the_mark_stays_queued_for_the_next_message_with_the_mark() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a = End::new(a.into());
        let (r, w) = pipe_fds();
        send_with_fd(b.as_fd(), &header(1, 16, 0, 0), w);
        b.write_all(&header(2, FD_MARK | 16, 0, 0)).unwrap();
        let mut got = Vec::new();
        while got.len() < 2 {
            assert!(a.read().unwrap() > 0);
            while let Some(m) = a.get().unwrap() {
                got.push(m);
            }
        }
        assert_eq!(got[0].fd, None);
        write_byte_and_close(got[1].fd.take().unwrap(), b'q');
        assert_eq!(read_byte_and_close(r), b'q');
    }

    // No fuzz tool runs on this build, so these tests make bytes with a small generator: the same
    // numbers on every run. `get` must not panic, must give the same messages for any split of
    // the bytes, and must give back a stream of whole messages unchanged.

    /// A generator of numbers (a linear congruential generator).
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }

        /// A number in `0..n` (`n` is not 0).
        fn below(&mut self, n: usize) -> usize {
            self.next() as usize % n
        }
    }

    /// A message as a test sees it: type, len, peerid, pid and data.
    type Seen = (u32, u32, u32, u32, Vec<u8>);

    /// What `get` gave for a stream of bytes: the messages, and the errno that stopped it.
    #[derive(Debug, PartialEq)]
    struct Outcome {
        msgs: Vec<Seen>,
        err: Option<i32>,
    }

    /// Whole messages in a stream: the bytes (some of the messages have the fd mark, but no fd
    /// comes) and the messages that they hold.
    fn message_stream(rng: &mut Lcg) -> (Vec<u8>, Vec<Seen>) {
        let mut wire = Vec::new();
        let mut msgs = Vec::new();
        for _ in 0..rng.below(8) {
            let datalen = match rng.below(4) {
                0 => 0,
                1 => rng.below(8),
                2 => rng.below(300),
                _ => rng.below(MAX_IMSGSIZE - IMSG_HEADER_SIZE + 1),
            };
            let data: Vec<u8> = (0..datalen).map(|_| rng.next() as u8).collect();
            let (type_, peerid, pid) = (rng.next() as u32, rng.next() as u32, rng.next() as u32);
            let len = (IMSG_HEADER_SIZE + datalen) as u32;
            let mark = if rng.below(2) == 0 { FD_MARK } else { 0 };
            wire.extend(header(type_, len | mark, peerid, pid));
            wire.extend(&data);
            msgs.push((type_, len, peerid, pid, data));
        }
        (wire, msgs)
    }

    /// Give `stream` to an `End` in pieces of the sizes in `pieces` (they repeat), read each piece
    /// and take out all the messages after it. It stops at the first error of `get`.
    fn feed(stream: &[u8], pieces: &[usize]) -> Outcome {
        let (a, mut peer) = UnixStream::pair().unwrap();
        // A piece goes over in parts, as the socket takes them (about 8 KB on macOS): a write of
        // the whole piece would wait for this reader.
        peer.set_nonblocking(true).unwrap();
        let mut end = End::new(a.into());
        let mut out = Outcome {
            msgs: Vec::new(),
            err: None,
        };
        let mut sizes = pieces.iter().copied().cycle();
        let mut at = 0;
        while at < stream.len() && out.err.is_none() {
            let n = sizes.next().unwrap_or(1).clamp(1, stream.len() - at);
            let piece = &stream[at..at + n];
            at += n;
            let (mut sent, mut read) = (0, 0);
            while read < n {
                match peer.write(&piece[sent..]) {
                    Ok(k) => sent += k,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("write: {e}"),
                }
                // Only bytes that were sent are read: the end blocks.
                if read < sent {
                    let got = end.read().unwrap();
                    assert!(got > 0);
                    read += got;
                }
            }
            loop {
                match end.get() {
                    Ok(Some(m)) => {
                        assert!(m.fd.is_none());
                        out.msgs.push((m.type_, m.len, m.peerid, m.pid, m.data));
                    }
                    Ok(None) => break,
                    Err(e) => {
                        out.err = Some(e);
                        break;
                    }
                }
            }
        }
        out
    }

    fn get_gives_the_same_messages_for_any_bytes_and_any_split(seed: u64, rounds: usize) {
        let mut rng = Lcg(seed);
        for round in 0..rounds {
            let (mut stream, msgs) = message_stream(&mut rng);
            // 0: whole messages; 1: some bytes of them are changed; 2: random bytes follow them;
            // 3: only random bytes.
            let kind = rng.below(4);
            if kind == 1 {
                for _ in 0..1 + rng.below(3) {
                    if !stream.is_empty() {
                        let at = rng.below(stream.len());
                        stream[at] = rng.next() as u8;
                    }
                }
            } else if kind >= 2 {
                if kind == 3 {
                    stream.clear();
                }
                let n = rng.below(200);
                stream.extend((0..n).map(|_| rng.next() as u8));
            }

            // Pieces of 30000 bytes at most leave room in the buffer of 65535 bytes: what stays
            // after `get` is less than one message (16384 bytes).
            let whole = feed(&stream, &[30000]);
            let pieces: Vec<usize> = (0..1 + rng.below(6))
                .map(|_| {
                    let most = if rng.below(2) == 0 { 20 } else { 30000 };
                    1 + rng.below(most)
                })
                .collect();
            let split = feed(&stream, &pieces);
            assert_eq!(whole, split, "seed {seed} round {round}");

            let mut taken = 0;
            for m in &whole.msgs {
                let len = m.1 as usize;
                assert!((IMSG_HEADER_SIZE..=MAX_IMSGSIZE).contains(&len));
                assert_eq!(m.4.len(), len - IMSG_HEADER_SIZE);
                taken += len;
            }
            assert!(taken <= stream.len());
            if let Some(e) = whole.err {
                assert_eq!(e, libc::ERANGE);
            }
            if kind == 0 {
                let want = Outcome { msgs, err: None };
                assert_eq!(whole, want, "seed {seed} round {round}");
                assert_eq!(taken, stream.len());
            }
        }
    }

    #[test]
    fn get_does_not_panic_and_gives_the_same_messages_for_any_split() {
        get_gives_the_same_messages_for_any_bytes_and_any_split(1, 300);
    }

    #[test]
    #[ignore = "long: run with --ignored"]
    fn get_does_not_panic_and_gives_the_same_messages_for_any_split_long() {
        for seed in 2..12 {
            get_gives_the_same_messages_for_any_bytes_and_any_split(seed, 5000);
        }
    }
}
