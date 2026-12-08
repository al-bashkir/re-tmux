//! Safe reads of the fields of a client, for the format callbacks.
//!
//! A client is a C-shaped struct: most of its fields are plain values, but the strings, the key
//! table, the peer and the terminal are raw pointers. A callback that has a `ClientId` reads the
//! plain fields in a scope of the table (`with_client`), and the pointer fields through the
//! functions of this file, each with the reason that its read is sound. The file goes when the
//! client struct holds owned types.
use crate::*;

/// Run `f` on a client in the table, live or closed. It gives none if the client is gone (C reads
/// a client that is closed but not freed). The scope of the table lasts for `f` only: `f` calls no
/// server code.
pub(crate) fn with_client<R>(c: ClientId, f: impl FnOnce(&client) -> R) -> Option<R> {
    with_state(|st| st.clients.with_any(c, f))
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
