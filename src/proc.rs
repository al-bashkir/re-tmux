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
use crate::compat::imsg::{Imsg, ImsgBuf, ImsgHdr};
use crate::event_::Event;
use crate::format_ptr::socket_path;
use crate::libc::{
    EAGAIN, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT, SIGTERM, SIGTSTP, SIGTTIN, SIGTTOU,
    SIGUSR1, SIGUSR2, SIGWINCH, gid_t,
};
use crate::sys::{self, Errno, SignalAction, sigaction};
use crate::*;
use std::cell::{Cell, RefCell};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

/// A process of retmux: the client, or the server. `proc_start` makes it and never frees it, so the
/// functions that take it get a `&'static` reference.
pub struct tmuxproc {
    pub name: CString,
    /// `proc_exit` was called: the loop ends.
    exit: Cell<bool>,

    /// The place of the signal callback of this process in `SIGNAL_CBS`. The signal events carry
    /// it as their argument.
    index: usize,
    /// The events of the signals in `PROC_SIGNALS`, in that order. There are none until
    /// `proc_set_signals`.
    signals: RefCell<Vec<Event>>,
}

/// The signals that a process catches with an event, in the order of C `proc_set_signals`.
const PROC_SIGNALS: [i32; 8] = [
    SIGINT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH,
];

/// The function that handles a signal of a process (`server_signal`, `client_signal`).
type SignalCb = fn(i32);

thread_local! {
    /// The signal callbacks of the processes of `proc_start`, by `tmuxproc.index`: the signal
    /// events carry the index, not a pointer to the process.
    static SIGNAL_CBS: RefCell<Vec<Option<SignalCb>>> = const { RefCell::new(Vec::new()) };
}

pub const PEER_BAD: i32 = 0x1;

/// A socket to the other process. The peers are in `ServerState.peers`, by ID.
pub struct tmuxpeer {
    pub id: PeerId,

    pub ibuf: ImsgBuf,
    /// The event of the socket of `ibuf`: none until `proc_update_event`.
    pub event: Option<Event>,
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
pub(crate) fn peer_ptr(id: PeerId) -> *mut tmuxpeer {
    with_state(|st| st.peers.find(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// Call the dispatcher of a peer. `msg` is none when the peer is lost or has an error. No table
/// scope is open while the dispatcher runs: it can remove the peer.
fn peer_dispatch(id: PeerId, msg: Option<&mut Imsg>) {
    let Some(dispatch) = with_state(|st| st.peers.with(id, |peer| peer.dispatch)) else {
        return;
    };
    match dispatch {
        PeerDispatch::ServerClient(c) => server_client_dispatch(c, msg),
        PeerDispatch::Client => match msg {
            // The view points to the data of `msg`, which lives for the call.
            Some(msg) => {
                let mut view = imsg_view(msg);
                // SAFETY: `view` is a valid message for the call.
                unsafe { client_dispatch(&raw mut view, null_mut()) }
            }
            // SAFETY: a null message is the lost peer.
            None => unsafe { client_dispatch(null_mut(), null_mut()) },
        },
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
                peer_dispatch(id, None);
                return;
            }
            Some(Ok(0)) => {
                peer_dispatch(id, None);
                return;
            }
            _ => {}
        }
        loop {
            let mut msg = match with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.get())) {
                None => return,
                Some(Err(_)) => {
                    peer_dispatch(id, None);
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

            peer_dispatch(id, Some(&mut msg));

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
                peer_dispatch(id, None);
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
            peer_dispatch(id, None);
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

/// The libevent callback of the signal events of a process: `arg` has the index of the process, and
/// the callback of the process gets the signal. No borrow is open while it runs.
extern "C-unwind" fn proc_signal_cb(signo: i32, _events: i16, arg: *mut c_void) {
    let cb = SIGNAL_CBS.with_borrow(|cbs| cbs.get(arg.addr()).copied().flatten());
    if let Some(cb) = cb {
        cb(signo);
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
            // The old event is deleted and freed first (C: event_del). libevent runs no callback
            // in these calls.
            peer.event = None;

            let mut events: i16 = EV_READ;
            if peer.ibuf.queued() > 0 {
                events |= EV_WRITE;
            }
            let ev = Event::new_fd(peer.ibuf.as_fd(), events, proc_event_cb, id_bits(id));
            ev.add(None);
            peer.event = Some(ev);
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

/// Start a process of this name: open its log, set its title and log what it runs on. The base of
/// libevent is made before this.
pub fn proc_start(name: &CStr) -> &'static tmuxproc {
    log_open(name);
    // The path of the socket is a C string, or null before the start sets it.
    let socket_path = socket_path();
    let socket_c = socket_path
        .as_deref()
        .and_then(|path| CString::new(path).ok());
    sys::setproctitle(name, socket_c.as_deref());

    // C zeroes the fields when the call fails.
    let u = sys::uname().unwrap_or_default();

    log_debug!(
        "{} started ({}): version {}, socket {}, protocol {}",
        _b(name.to_bytes()),
        std::process::id(),
        getversion(),
        _b(socket_path.as_deref().unwrap_or(b"(null)")),
        PROTOCOL_VERSION,
    );
    log_debug!(
        "on {} {} {}",
        _b(&u.sysname),
        _b(&u.release),
        _b(&u.version),
    );
    log_debug!(
        "using libevent {} {}",
        _b(&sys::event_version()),
        _b(&sys::event_method())
    );
    #[cfg(feature = "utf8proc")]
    {
        log_debug!("using utf8proc {}", _b(&sys::utf8proc_version()));
    }

    let index = SIGNAL_CBS.with_borrow_mut(|cbs| {
        cbs.push(None);
        cbs.len() - 1
    });
    // Nothing frees the process, as in C.
    Box::leak(Box::new(tmuxproc {
        name: name.to_owned(),
        exit: Cell::new(false),
        index,
        signals: RefCell::new(Vec::new()),
    }))
}

/// Run the event loop of the process until `proc_exit`, or until `loopcb` gives a result that is
/// not 0. `loopcb` runs after each pass of the loop.
pub fn proc_loop(tp: &tmuxproc, loopcb: Option<fn() -> i32>) {
    log_debug!("{} loop enter", tp.name.to_string_lossy());
    loop {
        sys::event_loop_once();

        if tp.exit.get() {
            break;
        }

        if let Some(loopcb) = loopcb
            && loopcb() != 0
        {
            break;
        }
    }
    log_debug!("{} loop exit", tp.name.to_string_lossy());
}

/// Write the queues of the peers and end the loop of the process.
pub fn proc_exit(tp: &tmuxproc) {
    // The peers in ID order: the order they were added, as the C list of peers.
    let mut after = None;
    while let Some((id, _)) = with_state(|st| st.peers.next_live(after)) {
        let _ = with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.flush()));
        after = Some(id);
    }
    tp.exit.set(true);
}

/// Ignore the signals that the process does not use and catch the others with `signalcb`.
pub fn proc_set_signals(tp: &tmuxproc, signalcb: Option<SignalCb>) {
    SIGNAL_CBS.with_borrow_mut(|cbs| {
        if let Some(slot) = cbs.get_mut(tp.index) {
            *slot = signalcb;
        }
    });

    // C ignores the results of sigaction here and in proc_clear_signals.
    for sig in [SIGPIPE, SIGTSTP, SIGTTIN, SIGTTOU, SIGQUIT] {
        let _ = sigaction(sig, SignalAction::Ignore);
    }

    // Each event is made and added before the next one, as C does. The events of an earlier call
    // are deleted and freed when they are replaced.
    let mut signals = Vec::with_capacity(PROC_SIGNALS.len());
    for sig in PROC_SIGNALS {
        let ev = Event::new_signal(
            sig,
            proc_signal_cb,
            std::ptr::without_provenance_mut(tp.index),
        );
        ev.add(None);
        signals.push(ev);
    }
    drop(tp.signals.replace(signals));
}

/// Delete the signal events of the process and reset the signals that it ignores (and the ones that
/// it catches, with `defaults`), for a child that runs other code.
pub fn proc_clear_signals(tp: &tmuxproc, defaults: i32) {
    let _ = sigaction(SIGPIPE, SignalAction::Default);
    let _ = sigaction(SIGTSTP, SignalAction::Default);

    for ev in tp.signals.borrow().iter() {
        ev.del();
    }

    if defaults != 0 {
        for sig in [
            SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH,
        ] {
            let _ = sigaction(sig, SignalAction::Default);
        }
    }
}

/// Add a peer for the socket `fd`, which the peer owns from here. The peer waits for a read. Its
/// user and group are `-1` as unsigned numbers when the system does not tell them.
pub fn proc_add_peer(fd: OwnedFd, dispatch: PeerDispatch) -> PeerId {
    let fd_number = fd.as_raw_fd();
    let (uid, gid) = sys::getpeereid(fd.as_fd()).unwrap_or((-1i32 as uid_t, -1i32 as gid_t));
    let ibuf = ImsgBuf::new(fd);
    let id = take_next_peer_id();
    with_state(|st| {
        st.peers.insert(
            id,
            Box::new(tmuxpeer {
                id,
                ibuf,
                event: None,
                uid,
                gid,
                flags: 0,
                dispatch,
            }),
            0,
        )
    });

    log_debug!(
        "add peer {:p}: {} ({:?})",
        peer_ptr(id),
        fd_number,
        dispatch
    );

    proc_update_event(id);
    id
}

/// Remove the peer: its event is deleted, its queue is cleared, and its socket is closed. The
/// pointer of the peer is not valid after this.
pub fn proc_remove_peer(id: PeerId) {
    let ptr = peer_ptr(id);
    let removed = with_state(|st| st.peers.remove(id));
    log_debug!("remove peer {:p}", ptr);

    if let Some(mut peer) = removed {
        peer.event = None;
        peer.ibuf.clear();

        // The peer owns its socket: dropping the peer closes it (C: close, then free).
        drop(peer);
    }
}

/// Make the peer bad: it gets no more messages, and it is lost when its queue is written.
pub(crate) fn proc_kill_peer_id(id: PeerId) {
    with_state(|st| st.peers.with_mut(id, |peer| peer.flags |= PEER_BAD));
}

/// Write the queue of the peer until it is empty or a write fails.
pub fn proc_flush_peer(id: PeerId) {
    let _ = with_state(|st| st.peers.with_mut(id, |peer| peer.ibuf.flush()));
}

/// Open the log if it is closed and close it if it is open.
pub fn proc_toggle_log(tp: &tmuxproc) {
    log_toggle(&tp.name);
}

/// Make a socket pair and fork. In the parent, the result is the PID of the child and the parent
/// end of the pair; in the child (which then becomes a daemon), it is 0 and the child end.
///
/// # Safety
/// The process has one thread (see `sys::fork`).
pub unsafe fn proc_fork_and_daemon() -> (pid_t, OwnedFd) {
    let Ok((parent_end, child_end)) = crate::sys::socketpair() else {
        fatal("socketpair failed")
    };

    // SAFETY: the caller says that the process has one thread.
    match unsafe { crate::sys::fork() } {
        Err(_) => fatal("fork failed"),
        Ok(0) => {
            drop(parent_end);
            // SAFETY: the process has one thread, and daemon takes no pointer.
            if unsafe { crate::compat::daemon(1, 0) } != 0 {
                fatal("daemon failed");
            }
            (0, child_end)
        }
        Ok(pid) => {
            drop(child_end);
            (pid, parent_end)
        }
    }
}

/// The user of the peer: `-1` as an unsigned number when the system did not tell it, none when the
/// peer is gone.
pub(crate) fn proc_peer_uid(id: PeerId) -> Option<uid_t> {
    with_state(|st| st.peers.with(id, |peer| peer.uid))
}

/// The group of the peer: `-1` as an unsigned number when the system did not tell it, none when
/// the peer is gone.
fn proc_peer_gid(id: PeerId) -> Option<gid_t> {
    with_state(|st| st.peers.with(id, |peer| peer.gid))
}

/// (adapter for callers that hold the peer by pointer)
pub unsafe fn proc_get_peer_uid(peer: *const tmuxpeer) -> uid_t {
    // SAFETY: the caller gives a peer of the table.
    proc_peer_uid(unsafe { (*peer).id }).unwrap_or(-1i32 as uid_t)
}

/// (adapter for callers that hold the peer by pointer)
pub unsafe fn proc_get_peer_gid(peer: *const tmuxpeer) -> gid_t {
    // SAFETY: the caller gives a peer of the table.
    proc_peer_gid(unsafe { (*peer).id }).unwrap_or(-1i32 as gid_t)
}
