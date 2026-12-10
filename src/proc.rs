// Copyright (c) 2015 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::compat::{
    getpeereid,
    imsg::{Imsg, ImsgBuf, ImsgHdr},
    setproctitle_,
};
use crate::event_::{signal_add, signal_set};
use crate::libc::{
    EAGAIN, SA_RESTART, SIG_DFL, SIG_IGN, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT,
    SIGTERM, SIGTSTP, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH, gid_t, sigaction, sigemptyset,
    uname, utsname,
};
use crate::sys::Errno;
use crate::*;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

pub struct tmuxproc {
    pub name: CString,
    pub exit: i32,

    pub signalcb: Option<unsafe fn(i32)>,

    pub ev_sigint: event,
    pub ev_sighup: event,
    pub ev_sigchld: event,
    pub ev_sigcont: event,
    pub ev_sigterm: event,
    pub ev_sigusr1: event,
    pub ev_sigusr2: event,
    pub ev_sigwinch: event,
}

pub const PEER_BAD: i32 = 0x1;

/// A socket to the other process. The peers are in `ServerState.peers`, by ID.
pub struct tmuxpeer {
    pub id: PeerId,

    pub ibuf: ImsgBuf,
    pub event: event,
    pub uid: uid_t,
    pub gid: gid_t,

    pub flags: i32,

    pub dispatch: PeerDispatch,
}

/// What handles the messages of a peer (C: a callback and its argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerDispatch {
    /// The peer of a client of the server: `server_client_dispatch` with this client.
    ServerClient(ClientId),
    /// The peer of the server in a client process: `client_dispatch`.
    Client,
}

/// The pointer of the peer with this ID, null when it is gone (adapter for the old code that holds
/// peers by pointer, and for the log lines).
fn peer_ptr(id: PeerId) -> *mut tmuxpeer {
    with_state(|st| st.peers.find(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// Call the dispatcher of a peer. `msg` is null when the peer is lost or has an error. No table
/// scope is open while the dispatcher runs: it can remove the peer.
fn peer_dispatch(id: PeerId, msg: *mut imsg) {
    let Some(dispatch) = with_state(|st| st.peers.with(id, |peer| peer.dispatch)) else {
        return;
    };
    match dispatch {
        PeerDispatch::ServerClient(c) => {
            let c = client_ptr_any(c);
            // A client that is gone gets nothing (C would use the freed client).
            if !c.is_null() {
                // SAFETY: the pointer is of a client in the table, and `msg` is null or points to
                // a message that lives for the call.
                unsafe { server_client_dispatch(msg, c.cast()) };
            }
        }
        // SAFETY: `msg` is null or points to a message that lives for the call.
        PeerDispatch::Client => unsafe { client_dispatch(msg, null_mut()) },
    }
}

/// The libevent callback of a peer: `arg` has the ID of the peer, so a peer that a dispatcher
/// removed is not touched. C reads the peer after the dispatcher, in the loop over the messages
/// and after it (a use after free when the dispatcher freed the peer); here the peer is looked up
/// again, and the callback stops when it is gone.
pub extern "C-unwind" fn proc_event_cb(_fd: i32, events: i16, arg: *mut c_void) {
    let id: PeerId = id_from_bits(arg);

    let Some(bad) = with_state(|st| st.peers.with(id, |peer| peer.flags & PEER_BAD != 0)) else {
        return;
    };
    if !bad && events & EV_READ != 0 {
        match with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.read())) {
            None => return,
            Some(Err(Errno(e))) if e != EAGAIN => {
                peer_dispatch(id, null_mut());
                return;
            }
            Some(Ok(0)) => {
                peer_dispatch(id, null_mut());
                return;
            }
            _ => {}
        }
        loop {
            let mut msg = match with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.get())) {
                None => return,
                Some(Err(_)) => {
                    peer_dispatch(id, null_mut());
                    return;
                }
                Some(Ok(None)) => break,
                Some(Ok(Some(msg))) => msg,
            };
            let msgtype = msgtype::try_from(msg.hdr.type_);
            log_debug!("peer {:p} message {:?}", peer_ptr(id), msgtype);

            if peer_check_version(id, &msg.hdr) {
                // The fd of the message is closed (C: imsg_get_fd and close).
                drop(msg.fd.take());
                break;
            }

            let mut view = imsg_view(&mut msg);
            peer_dispatch(id, &raw mut view);

            // The dispatcher can have removed the peer.
            if peer_ptr(id).is_null() {
                return;
            }
        }
    }

    // C: the write gave 0 or -1 and errno is not EAGAIN. A write of no bytes has errno 0.
    if events & EV_WRITE != 0 {
        match with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.write())) {
            None => return,
            Some(Ok(true) | Err(Errno(EAGAIN))) => {}
            Some(_) => {
                peer_dispatch(id, null_mut());
                return;
            }
        }
    }

    match with_state(|st| {
        st.peers.with(id, |peer| {
            peer.flags & PEER_BAD != 0 && peer.ibuf.queued() == 0
        })
    }) {
        None => return,
        Some(true) => {
            peer_dispatch(id, null_mut());
            return;
        }
        Some(false) => {}
    }

    proc_update_event(id);
}

/// The view of a message that the dispatchers get (adapter for dispatchers that take `*mut imsg`).
/// The view points to the data of `msg`, so it is valid while `msg` lives and is not changed. The
/// fd of `msg` goes into the view as a number and stays open until the dispatcher takes it with
/// `imsg_get_fd`; one that nobody takes stays open, as in tmux 3.8.
fn imsg_view(msg: &mut Imsg) -> imsg {
    imsg {
        hdr: msg.hdr,
        fd: msg.fd.take().map_or(-1, IntoRawFd::into_raw_fd),
        data: if msg.data.is_empty() {
            null_mut()
        } else {
            msg.data.as_mut_ptr().cast()
        },
    }
}

/// Take the fd out of a message (-1 when it has none or it was taken before).
pub unsafe fn imsg_get_fd(imsg: *mut imsg) -> i32 {
    // SAFETY: the caller gives a valid message.
    unsafe { std::ptr::replace(&raw mut (*imsg).fd, -1) }
}

pub unsafe extern "C-unwind" fn proc_signal_cb(signo: i32, _events: i16, arg: *mut c_void) {
    unsafe {
        let tp = arg as *mut tmuxproc;

        ((*tp).signalcb.unwrap())(signo);
    }
}

/// Check the protocol version of a message of the peer. A message of another version, other than
/// `MSG_VERSION`, gets one `MSG_VERSION` answer and makes the peer bad: the result is true.
fn peer_check_version(id: PeerId, hdr: &ImsgHdr) -> bool {
    let version = hdr.peerid & 0xff;
    if hdr.type_ == msgtype::MSG_VERSION as u32 || version == PROTOCOL_VERSION as u32 {
        return false;
    }
    log_debug!("peer {:p} bad version {}", peer_ptr(id), version);

    // C ignores the result.
    let _ = proc_send_id(id, msgtype::MSG_VERSION, None, &[]);
    with_state(|st| st.peers.with_mut(id, |peer| peer.flags |= PEER_BAD));
    true
}

/// Set the event of the peer again: it waits for a read, and for a write when messages are queued.
fn proc_update_event(id: PeerId) {
    with_state(|st| {
        st.peers.with_mut(id, |peer| {
            // SAFETY: the event belongs to the peer, which the table keeps at one address while
            // the peer is in it. libevent runs no callback in these calls.
            unsafe {
                event_del(&raw mut peer.event);

                let mut events: i16 = EV_READ;
                if peer.ibuf.queued() > 0 {
                    events |= EV_WRITE;
                }
                event_set(
                    &raw mut peer.event,
                    peer.ibuf.as_fd().as_raw_fd(),
                    events,
                    Some(proc_event_cb),
                    id_bits(id),
                );

                event_add(&raw mut peer.event, null_mut());
            }
        })
    });
}

/// Queue a message for the peer and set its event. The queue owns the fd from here: it is closed
/// after it was sent, or now when the message is not queued. A bad peer gets nothing (`EPIPE`),
/// and a peer that is gone is `ENOENT`.
pub fn proc_send_id(
    id: PeerId,
    type_: msgtype,
    fd: Option<OwnedFd>,
    data: &[u8],
) -> Result<(), Errno> {
    let queued = with_state(|st| {
        st.peers.with_mut(id, |peer| {
            if peer.flags & PEER_BAD != 0 {
                return Err(Errno(EPIPE));
            }
            peer.ibuf
                .compose(type_ as u32, PROTOCOL_VERSION as u32, -1, fd, data)
        })
    });
    queued.unwrap_or(Err(Errno(ENOENT)))?;
    proc_update_event(id);
    Ok(())
}

/// Queue a message for the peer, with a pointer and a length and an fd number (-1 for none): 0, or
/// -1 when it is not queued (adapter for the callers that hold the peer by pointer).
pub unsafe fn proc_send(
    peer: *mut tmuxpeer,
    type_: msgtype,
    fd: i32,
    buf: *const c_void,
    len: usize,
) -> i32 {
    unsafe {
        // A bad peer leaves the fd open, as C does.
        if (*peer).flags & PEER_BAD != 0 {
            return -1;
        }
        let data = if len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(buf.cast::<u8>(), len)
        };
        // SAFETY: the caller gives up an fd that is open (-1 for none) to the queue.
        let fd = (fd != -1).then(|| OwnedFd::from_raw_fd(fd));
        match proc_send_id((*peer).id, type_, fd, data) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}

pub fn proc_start(name: &CStr) -> *mut tmuxproc {
    unsafe {
        log_open(name);
        let name_ptr: *const u8 = name.as_ptr().cast();
        setproctitle_(c"%s (%s)".as_ptr().cast(), name_ptr, SOCKET_PATH);

        let mut u = MaybeUninit::<utsname>::uninit();
        if uname(u.as_mut_ptr()) < 0 {
            memset0(u.as_mut_ptr());
        }
        let u = u.as_mut_ptr();

        log_debug!(
            "{} started ({}): version {}, socket {}, protocol {}",
            _s(name_ptr),
            std::process::id(),
            getversion(),
            _s(SOCKET_PATH),
            PROTOCOL_VERSION,
        );
        log_debug!(
            "on {} {} {}",
            _s((*u).sysname.as_ptr()),
            _s((*u).release.as_ptr()),
            _s((*u).version.as_ptr()),
        );
        log_debug!(
            "using libevent {} {}",
            _s(event_get_version()),
            _s(event_get_method())
        );
        #[cfg(feature = "utf8proc")]
        {
            log_debug!("using utf8proc {}", _s(utf8proc_version()));
        }

        // The events are zeroed, as xcalloc gave them. Nothing frees the process, as in C.
        Box::into_raw(Box::new(tmuxproc {
            name: name.to_owned(),
            exit: 0,
            signalcb: None,
            ev_sigint: zeroed(),
            ev_sighup: zeroed(),
            ev_sigchld: zeroed(),
            ev_sigcont: zeroed(),
            ev_sigterm: zeroed(),
            ev_sigusr1: zeroed(),
            ev_sigusr2: zeroed(),
            ev_sigwinch: zeroed(),
        }))
    }
}

pub unsafe fn proc_loop(tp: *mut tmuxproc, loopcb: Option<unsafe fn() -> i32>) {
    unsafe {
        log_debug!("{} loop enter", (*tp).name.to_string_lossy());
        match loopcb {
            None => loop {
                event_loop(EVLOOP_ONCE);

                if (*tp).exit != 0 {
                    break;
                }
            },
            Some(loopcb) => loop {
                event_loop(EVLOOP_ONCE);

                if (*tp).exit != 0 {
                    break;
                }

                if loopcb() != 0 {
                    break;
                }
            },
        }
        log_debug!("{} loop exit", (*tp).name.to_string_lossy());
    }
}

pub unsafe fn proc_exit(tp: *mut tmuxproc) {
    // The peers in ID order: the order they were added, as the C list of peers.
    let mut after = None;
    while let Some((id, _)) = with_state(|st| st.peers.next_live(after)) {
        let _ = with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.flush()));
        after = Some(id);
    }
    // SAFETY: the caller gives a valid process.
    unsafe { (*tp).exit = 1 };
}

pub unsafe fn proc_set_signals(tp: *mut tmuxproc, signalcb: Option<unsafe fn(i32)>) {
    unsafe {
        let mut sa: sigaction = zeroed();

        (*tp).signalcb = signalcb;

        sigemptyset(&raw mut sa.sa_mask);
        sa.sa_flags = SA_RESTART;
        sa.sa_sigaction = SIG_IGN;

        sigaction(SIGPIPE, &sa, null_mut());
        sigaction(SIGTSTP, &sa, null_mut());
        sigaction(SIGTTIN, &sa, null_mut());
        sigaction(SIGTTOU, &sa, null_mut());
        sigaction(SIGQUIT, &sa, null_mut());

        signal_set(
            &raw mut (*tp).ev_sigint,
            SIGINT,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigint, null_mut());
        signal_set(
            &raw mut (*tp).ev_sighup,
            SIGHUP,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sighup, null_mut());
        signal_set(
            &raw mut (*tp).ev_sigchld,
            SIGCHLD,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigchld, null_mut());
        signal_set(
            &raw mut (*tp).ev_sigcont,
            SIGCONT,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigcont, null_mut());
        signal_set(
            &raw mut (*tp).ev_sigterm,
            SIGTERM,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigterm, null_mut());
        signal_set(
            &raw mut (*tp).ev_sigusr1,
            SIGUSR1,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigusr1, null_mut());
        signal_set(
            &raw mut (*tp).ev_sigusr2,
            SIGUSR2,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigusr2, null_mut());
        signal_set(
            &raw mut (*tp).ev_sigwinch,
            SIGWINCH,
            Some(proc_signal_cb),
            tp.cast(),
        );
        signal_add(&raw mut (*tp).ev_sigwinch, null_mut());
    }
}

pub unsafe fn proc_clear_signals(tp: *mut tmuxproc, defaults: i32) {
    unsafe {
        let mut sa: sigaction = zeroed();

        sigemptyset(&raw mut sa.sa_mask);
        sa.sa_flags = SA_RESTART;
        sa.sa_sigaction = SIG_DFL;

        sigaction(SIGPIPE, &raw mut sa, null_mut());
        sigaction(SIGTSTP, &raw mut sa, null_mut());

        event_del(&raw mut (*tp).ev_sigint);
        event_del(&raw mut (*tp).ev_sighup);
        event_del(&raw mut (*tp).ev_sigchld);
        event_del(&raw mut (*tp).ev_sigcont);
        event_del(&raw mut (*tp).ev_sigterm);
        event_del(&raw mut (*tp).ev_sigusr1);
        event_del(&raw mut (*tp).ev_sigusr2);
        event_del(&raw mut (*tp).ev_sigwinch);

        if defaults != 0 {
            sigaction(SIGINT, &sa, null_mut());
            sigaction(SIGQUIT, &sa, null_mut());
            sigaction(SIGHUP, &sa, null_mut());
            sigaction(SIGCHLD, &sa, null_mut());
            sigaction(SIGCONT, &sa, null_mut());
            sigaction(SIGTERM, &sa, null_mut());
            sigaction(SIGUSR1, &sa, null_mut());
            sigaction(SIGUSR2, &sa, null_mut());
            sigaction(SIGWINCH, &sa, null_mut());
        }
    }
}

pub unsafe fn proc_add_peer(fd: i32, dispatch: PeerDispatch) -> *mut tmuxpeer {
    unsafe {
        // SAFETY: the caller gives up the socket, which is open, to the peer.
        let ibuf = ImsgBuf::new(OwnedFd::from_raw_fd(fd));
        let id = take_next_peer_id();
        // The event is zeroed, as xcalloc gave it. The table owns the peer: the pointer stays
        // valid until `proc_remove_peer`.
        let peer = with_state(|st| {
            st.peers.insert(
                id,
                Box::new(tmuxpeer {
                    id,
                    ibuf,
                    event: zeroed(),
                    uid: 0,
                    gid: 0,
                    flags: 0,
                    dispatch,
                }),
                0,
            )
        })
        .as_ptr();

        event_set(
            &raw mut (*peer).event,
            fd,
            EV_READ,
            Some(proc_event_cb),
            id_bits(id),
        );

        if getpeereid(fd, &raw mut (*peer).uid, &raw mut (*peer).gid) != 0 {
            (*peer).uid = -1i32 as uid_t;
            (*peer).gid = -1i32 as gid_t;
        }

        log_debug!("add peer {:p}: {} ({:?})", peer, fd, dispatch);

        proc_update_event(id);
        peer
    }
}

pub unsafe fn proc_remove_peer(peer: *mut tmuxpeer) {
    unsafe {
        // SAFETY: the caller gives a peer of the table.
        let id = (*peer).id;
        let removed = with_state(|st| st.peers.remove(id));
        log_debug!("remove peer {:p}", peer);

        event_del(&raw mut (*peer).event);
        (*peer).ibuf.clear();

        // The peer owns its socket: dropping the peer closes it (C: close, then free).
        drop(removed);
    }
}

/// Make the peer bad: it gets no more messages, and it is lost when its queue is written.
fn proc_kill_peer_id(id: PeerId) {
    with_state(|st| st.peers.with_mut(id, |peer| peer.flags |= PEER_BAD));
}

/// (adapter for callers that hold the peer by pointer)
pub unsafe fn proc_kill_peer(peer: *mut tmuxpeer) {
    // SAFETY: the caller gives a peer of the table.
    proc_kill_peer_id(unsafe { (*peer).id });
}

/// Write the queue of the peer until it is empty or a write fails.
fn proc_flush_peer_id(id: PeerId) {
    let _ = with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.flush()));
}

/// (adapter for callers that hold the peer by pointer)
pub unsafe fn proc_flush_peer(peer: *mut tmuxpeer) {
    // SAFETY: the caller gives a peer of the table.
    proc_flush_peer_id(unsafe { (*peer).id });
}

pub unsafe fn proc_toggle_log(tp: *mut tmuxproc) {
    // SAFETY: the caller gives a process from proc_start, which is never freed.
    log_toggle(unsafe { &(*tp).name });
}

/// On success, the PID of the child process is returned in the parent, and 0 is returned in the child.
pub unsafe fn proc_fork_and_daemon(fd: *mut i32) -> pid_t {
    let Ok((parent_end, child_end)) = crate::sys::socketpair() else {
        fatal("socketpair failed")
    };

    // SAFETY: the server and the client process have one thread.
    match unsafe { crate::sys::fork() } {
        Err(_) => fatal("fork failed"),
        Ok(0) => {
            drop(parent_end);
            // SAFETY: the caller gives a place for an int.
            unsafe { *fd = child_end.into_raw_fd() };
            // SAFETY: the process has one thread, and daemon takes no pointer.
            if unsafe { crate::compat::daemon(1, 0) } != 0 {
                fatal("daemon failed");
            }
            0
        }
        Ok(pid) => {
            drop(child_end);
            // SAFETY: the caller gives a place for an int.
            unsafe { *fd = parent_end.into_raw_fd() };
            pid
        }
    }
}

/// The user of the peer (`-1` as an unsigned number when it is not known, or the peer is gone).
fn proc_peer_uid(id: PeerId) -> uid_t {
    with_state(|st| st.peers.with(id, |peer| peer.uid)).unwrap_or(-1i32 as uid_t)
}

/// The group of the peer (`-1` as an unsigned number when it is not known, or the peer is gone).
fn proc_peer_gid(id: PeerId) -> gid_t {
    with_state(|st| st.peers.with(id, |peer| peer.gid)).unwrap_or(-1i32 as gid_t)
}

/// (adapter for callers that hold the peer by pointer)
pub unsafe fn proc_get_peer_uid(peer: *const tmuxpeer) -> uid_t {
    // SAFETY: the caller gives a peer of the table.
    proc_peer_uid(unsafe { (*peer).id })
}

/// (adapter for callers that hold the peer by pointer)
pub unsafe fn proc_get_peer_gid(peer: *const tmuxpeer) -> gid_t {
    // SAFETY: the caller gives a peer of the table.
    proc_peer_gid(unsafe { (*peer).id })
}
