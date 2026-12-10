//! Safe reads of the fields of a client, for the format callbacks.
//!
//! A client is a C-shaped struct: most of its fields are plain values, but the strings, the key
//! table, the peer and the terminal are raw pointers. A callback that has a `ClientId` reads the
//! plain fields in a scope of the table (`with_client`), and the pointer fields through the
//! functions of this file, each with the reason that its read is sound. The file goes when the
//! client struct holds owned types.
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

/// Run `f` on a client in the table, live or closed. It gives none if the client is gone (C reads
/// a client that is closed but not freed). The scope of the table lasts for `f` only: `f` calls no
/// server code.
pub(crate) fn with_client<R>(c: ClientId, f: impl FnOnce(&client) -> R) -> Option<R> {
    with_state(|st| st.clients.with_any(c, f))
}

/// Run `f` on the environment of a client. It gives none if the client is gone or has no
/// environment. `f` runs in the scope of the table of clients: it calls no server code.
pub(crate) fn with_client_environ<R>(c: ClientId, f: impl FnOnce(&Environ) -> R) -> Option<R> {
    with_client(c, |c| {
        // SAFETY: the environment of a client is made with the client and freed with it, so it is
        // valid while the client is in the table. Nothing changes it while `f` runs.
        unsafe { c.environ.as_ref() }.map(f)
    })
    .flatten()
}

/// A field of a client that holds a C string.
#[derive(Clone, Copy)]
pub(crate) enum ClientText {
    Name,
    User,
    TermName,
    TermType,
    TtyName,
    /// The name of the key table of the client.
    KeyTable,
}

/// The text of a field of a client: none if the client is gone, and some of none if the field is
/// null (the client has not sent it yet). The bytes are those of the C string, up to its NUL.
pub(crate) fn client_text(c: ClientId, which: ClientText) -> Option<Option<Vec<u8>>> {
    with_client(c, |c| {
        let p: *const u8 = match which {
            ClientText::Name => c.name,
            ClientText::User => c.user,
            ClientText::TermName => c.term_name,
            ClientText::TermType => c.term_type,
            ClientText::TtyName => c.ttyname,
            ClientText::KeyTable if c.keytable.is_null() => std::ptr::null(),
            // SAFETY: the client holds a reference to its key table, so the table is valid while
            // the client is in the table of clients, and its name is a C string that is not
            // written.
            ClientText::KeyTable => unsafe { (*c.keytable).name_ptr() },
        };
        // SAFETY: the strings of a client are C strings that `server_client.rs` makes with the
        // client and frees with it (`user` when the first format asks for it). The entry is in the
        // table, so the client is not freed, and nothing writes a string while this runs.
        unsafe { cstr_bytes(p) }.map(<[u8]>::to_vec)
    })
}

/// Keep the name of the user of a client, as the first format that asks for it does (the name is
/// in the client until it is freed). Nothing happens if the client is gone.
pub(crate) fn client_set_user(c: ClientId, name: &[u8]) {
    with_state(|st| {
        st.clients
            .with_mut_any(c, |c| c.user = xstrdup_bytes(name).as_ptr());
    });
}

/// The user ID of the peer of a client: none if the client is gone or has no peer (a client that
/// is not identified).
pub(crate) fn client_peer_uid(c: ClientId) -> Option<uid_t> {
    with_client(c, |c| {
        // SAFETY: a peer of a client is made with the client and freed with it, so it is valid
        // while the client is in the table.
        (!c.peer.is_null()).then(|| unsafe { proc_get_peer_uid(c.peer) })
    })
    .flatten()
}

/// The number of colours of the terminal of a client: none if the client is gone, its terminal is
/// not started or it has no terminal description.
pub(crate) fn client_tty_colours(c: ClientId) -> Option<u32> {
    with_client(c, |c| {
        let term = c.tty.term;
        if !c.tty.flags.intersects(tty_flags::TTY_STARTED) || term.is_null() {
            return None;
        }
        // SAFETY: a terminal that is started has its terminal description, which `tty_term_free`
        // frees when the terminal stops, and the client is in the table.
        unsafe {
            Some(if (*term).flags.intersects(term_flags::TERM_RGBCOLOURS) {
                16777216
            } else if (*term).flags.intersects(term_flags::TERM_256COLOURS) {
                256
            } else {
                match tty_term_number(term, tty_code_code::TTYC_COLORS) as u32 {
                    0..8 => 2,
                    8..16 => 8,
                    _ => 16,
                }
            })
        }
    })
    .flatten()
}

/// The flags of a client as the text of `client_flags`: none if the client is gone.
pub(crate) fn client_flags_text(c: ClientId) -> Option<Vec<u8>> {
    let c = client_ptr_any(c);
    if c.is_null() {
        return None;
    }
    // SAFETY: the pointer is the one of a client in the table. The function reads the flags of
    // the client and gives a static text, which is copied before the next call.
    Some(unsafe { cstr_bytes(server_client_get_flags(c)) }?.to_vec())
}

/// The name of the key table that a client uses when it has no prefix: none if the client is gone.
pub(crate) fn client_default_key_table(c: ClientId) -> Option<Vec<u8>> {
    let c = client_ptr_any(c);
    if c.is_null() {
        return None;
    }
    // SAFETY: the pointer is the one of a client in the table. The function reads the options of
    // the session of the client and gives a C string that lives until the options change, and it
    // is copied at once.
    Some(unsafe { cstr_bytes(server_client_get_key_table(c)) }?.to_vec())
}

/// Is the client attached to a session and able to show a mode (`choose-client` lists these)? It
/// is false if the client is gone.
pub(crate) fn client_attached(c: ClientId) -> bool {
    with_client(c, |c| {
        !c.session.is_null() && !c.flags.intersects(CLIENT_UNATTACHEDFLAGS)
    })
    .unwrap_or(false)
}

/// The window that a client shows: the current window of its session.
pub(crate) fn client_window(c: ClientId) -> Option<WindowId> {
    let session = with_client(c, client_session_id)??;
    winlink_window(session_curw(session)?)
}

/// Does the terminal of a client lack the `Ms` capability in a valid form (`TERM_INVALIDMS`)? It
/// is false if the client is gone or has no terminal description.
pub(crate) fn client_term_invalid_ms(c: ClientId) -> bool {
    with_client(c, |c| {
        let term = c.tty.term;
        // SAFETY: the terminal description of a client is valid while the client is in the table
        // (`tty_term_free` frees it when the terminal stops, and nothing runs in this scope).
        !term.is_null() && unsafe { (*term).flags.intersects(term_flags::TERM_INVALIDMS) }
    })
    .unwrap_or(false)
}

/// The number of lines of the status line of a client (0 for off) and the line of the terminal
/// where it is (-1 for off): none if the client is gone or has no session.
pub(crate) fn client_status_lines(c: ClientId) -> Option<(u32, i32)> {
    // The functions read the table of sessions only, so the scope of the clients can last for both.
    with_state(|st| {
        st.clients.with_any(c, |c| {
            (!c.session.is_null()).then(|| (status_line_size_in(st, c), status_at_line_in(st, c)))
        })
    })
    .flatten()
}

/// The pane that was the active one before the active pane of a window: none if there is none.
pub(crate) fn window_last_pane_first_id(w: WindowId) -> Option<PaneId> {
    let wp = window_ptr_any(w);
    if wp.is_null() {
        return None;
    }
    // SAFETY: the window is in the table, so its pointer is valid.
    let pane = unsafe { window_last_pane_first(wp) };
    // SAFETY: the pane is null or a pane of the table.
    (!pane.is_null()).then(|| unsafe { pane_id_of(pane) })
}

/// The name of the foreground process of the terminal of a pane, as the system gives it (the
/// command line up to its first NUL byte): none if the pane is gone or the system has no name.
pub(crate) fn pane_foreground_name(wp: PaneId) -> Option<Vec<u8>> {
    let (fd, tty) = with_state(|st| st.panes.with_any(wp, |wp| (wp.fd, wp.tty)))?;
    crate::format_ptr::process_name_of(fd, tty)
}

/// A time as the formats show it (see `format_pretty_time`), as bytes.
pub(crate) fn pretty_time_bytes(t: time_t) -> Vec<u8> {
    let p = format_pretty_time(t, 0);
    // SAFETY: the function gives a string that it allocated, and that is freed here.
    unsafe {
        let text = CStr::from_ptr(p.cast()).to_bytes().to_vec();
        free_(p);
        text
    }
}
