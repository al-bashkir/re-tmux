// Copyright (c) 2021 Holland Schutte, Jayson Morberg
// Copyright (c) 2021 Dallas Lyons <dallasdlyons@gmail.com>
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
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::libc::{getgrgid, getgrnam, getpwnam, getpwuid, getuid, id_t};
use crate::*;

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    pub struct server_acl_flags: i32 {
        const SERVER_ACL_READONLY = 0x1;
        const SERVER_ACL_IS_GROUP = 0x2;
    }
}

/// The key of an entry of the access list (in `ServerState::acl`): `(is_group, id)`. The map is in
/// key order, so the users come before the groups and each kind is in id order. A user id and a
/// group id with the same number are two keys.
pub type server_acl_key = (bool, id_t);

fn server_acl_key_of(id: id_t, flags: server_acl_flags) -> server_acl_key {
    (flags.contains(server_acl_flags::SERVER_ACL_IS_GROUP), id)
}

/// The flags of the entry with this id, or none.
fn server_acl_entry_find(id: id_t, flags: server_acl_flags) -> Option<server_acl_flags> {
    let key = server_acl_key_of(id, flags);
    with_state(|st| st.acl.borrow().get(&key).copied())
}

/// The entry for a peer with this user and group id: the entry of the user if there is one, else the
/// entry of the group. A peer whose ids are unknown ((uid_t)-1 or (gid_t)-1) gets none (the group
/// is only looked at for a known group id).
fn server_acl_check_ids(uid: uid_t, gid: gid_t) -> Option<server_acl_flags> {
    if uid == -1i32 as uid_t {
        return None;
    }

    if let Some(entry) = server_acl_entry_find(uid, server_acl_flags::empty()) {
        return Some(entry);
    }

    if gid == -1i32 as gid_t {
        return None;
    }

    server_acl_entry_find(gid, server_acl_flags::SERVER_ACL_IS_GROUP)
}

/// The entry for the user and group of the peer of a client (adapter for the client struct).
///
/// # Safety
/// `c` points to a live client.
unsafe fn server_acl_check(c: *mut client) -> Option<server_acl_flags> {
    // SAFETY: the caller gives a live client, and its peer is valid when it is not null.
    let (uid, gid) = unsafe {
        if (*c).peer.is_null() {
            return None;
        }
        (proc_get_peer_uid((*c).peer), proc_get_peer_gid((*c).peer))
    };
    server_acl_check_ids(uid, gid)
}

/// Apply the list to all the clients: a client with no entry is detached, the others are read-only
/// or not as their entry says.
fn server_acl_update() {
    for c in all_clients().map(NonNull::as_ptr) {
        // SAFETY: `all_clients` gives live clients, and the body adds and removes no client. The
        // exit message of a client is a string from `xstrdup` or null (adapter for the client
        // struct).
        unsafe {
            match server_acl_check(c) {
                None => {
                    free_((*c).exit_message);
                    (*c).exit_message = xstrdup_(c"access not allowed").as_ptr();
                    (*c).flags |= client_flag::EXIT;
                }
                Some(entry) if entry.contains(server_acl_flags::SERVER_ACL_READONLY) => {
                    (*c).flags |= client_flag::READONLY;
                }
                Some(_) => (*c).flags &= !client_flag::READONLY,
            }
        }
    }
}

/// Initialize ACL tree.
pub fn server_acl_init() {
    with_state(|st| st.acl.borrow_mut().clear());

    // SAFETY: getuid has no arguments and cannot fail.
    let uid = unsafe { getuid() };
    if uid != 0 {
        server_acl_allow(0, server_acl_flags::empty());
    }
    server_acl_allow(uid, server_acl_flags::empty());
}

/// Check if an ACL entry exists.
pub fn server_acl_find(id: id_t, flags: server_acl_flags) -> bool {
    server_acl_entry_find(id, flags).is_some()
}

/// The ID and the name of the user with this name, or none.
pub fn server_acl_user_by_name(name: &CStr) -> Option<(id_t, Vec<u8>)> {
    // SAFETY: getpwnam takes a C string; its result is null or a valid entry that stays valid until
    // the next call of a getpw function. The name is copied out at once.
    unsafe {
        let pw = getpwnam(name.as_ptr().cast());
        (!pw.is_null()).then(|| {
            (
                (*pw).pw_uid,
                CStr::from_ptr((*pw).pw_name.cast()).to_bytes().to_vec(),
            )
        })
    }
}

/// The ID and the name of the group with this name, or none.
pub fn server_acl_group_by_name(name: &CStr) -> Option<(id_t, Vec<u8>)> {
    // SAFETY: getgrnam takes a C string; its result is null or a valid entry that stays valid until
    // the next call of a getgr function. The name is copied out at once.
    unsafe {
        let gr = getgrnam(name.as_ptr().cast());
        (!gr.is_null()).then(|| {
            (
                (*gr).gr_gid,
                CStr::from_ptr((*gr).gr_name.cast()).to_bytes().to_vec(),
            )
        })
    }
}

/// Is this user ID the one of root or of the owner of the server?
pub fn server_acl_is_owner(id: id_t) -> bool {
    // SAFETY: getuid has no arguments and cannot fail.
    id == 0 || id == unsafe { getuid() }
}

/// Display the tree.
pub fn server_acl_display(item: CmdqItemId) {
    // The entries are copied out: the printing runs with no borrow of the list.
    let entries: Vec<_> = with_state(|st| st.acl.borrow().iter().map(|(&k, &v)| (k, v)).collect());
    for ((is_group, id), flags) in entries {
        let type_;
        let name: Vec<u8>;
        if !is_group {
            if id == 0 {
                continue;
            }
            // SAFETY: getpwuid takes an id; its result is null or a valid entry that stays valid
            // until the next call of a getpw function. The name is copied out at once.
            name = unsafe {
                let pw = getpwuid(id);
                if !pw.is_null() {
                    CStr::from_ptr((*pw).pw_name.cast()).to_bytes().to_vec()
                } else {
                    b"unknown".to_vec()
                }
            };
            type_ = 'U';
        } else {
            // SAFETY: getgrgid takes an id; its result is null or a valid entry that stays valid
            // until the next call of a getgr function. The name is copied out at once.
            name = unsafe {
                let gr = getgrgid(id);
                if !gr.is_null() {
                    CStr::from_ptr((*gr).gr_name.cast()).to_bytes().to_vec()
                } else {
                    b"unknown".to_vec()
                }
            };
            type_ = 'G';
        }
        if flags.contains(server_acl_flags::SERVER_ACL_READONLY) {
            cmdq_print_id!(item, "{} ({},R)", _b(&name), type_);
        } else {
            cmdq_print_id!(item, "{} ({},W)", _b(&name), type_);
        }
    }
}

/// Allow an ACL entry.
pub fn server_acl_allow(id: id_t, flags: server_acl_flags) {
    let key = server_acl_key_of(id, flags);
    with_state(|st| {
        st.acl
            .borrow_mut()
            .entry(key)
            .or_insert(flags & server_acl_flags::SERVER_ACL_IS_GROUP);
    });
}

/// Deny an ACL entry (remove it from the tree).
pub fn server_acl_deny(id: id_t, flags: server_acl_flags) {
    let key = server_acl_key_of(id, flags);
    if with_state(|st| st.acl.borrow_mut().remove(&key)).is_some() {
        server_acl_update();
    }
}

/// Allow this ACL entry write access.
pub fn server_acl_allow_write(id: id_t, flags: server_acl_flags) {
    let key = server_acl_key_of(id, flags);
    let found = with_state(|st| {
        st.acl.borrow_mut().get_mut(&key).map(|entry| {
            *entry &= !server_acl_flags::SERVER_ACL_READONLY;
        })
    });
    if found.is_some() {
        server_acl_update();
    }
}

/// Deny this ACL entry write access.
pub fn server_acl_deny_write(id: id_t, flags: server_acl_flags) {
    let key = server_acl_key_of(id, flags);
    let found = with_state(|st| {
        st.acl.borrow_mut().get_mut(&key).map(|entry| {
            *entry |= server_acl_flags::SERVER_ACL_READONLY;
        })
    });
    if found.is_some() {
        server_acl_update();
    }
}

/// Check if the client's UID or GID exists in the ACL list and if so, set as read only if needed.
/// UID entries take precedence over GID entries. Return false if no entry exists.
///
/// # Safety
/// `c` points to a live client.
pub unsafe fn server_acl_join(c: *mut client) -> c_int {
    // SAFETY: the caller gives a live client.
    let Some(entry) = (unsafe { server_acl_check(c) }) else {
        return 0;
    };
    if entry.contains(server_acl_flags::SERVER_ACL_READONLY) {
        // SAFETY: the caller gives a live client.
        unsafe { (*c).flags |= client_flag::READONLY };
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: server_acl_flags = server_acl_flags::SERVER_ACL_IS_GROUP;
    const USER: server_acl_flags = server_acl_flags::empty();
    const UNKNOWN: u32 = -1i32 as u32;

    /// The state is the global list, so everything is one test.
    #[test]
    fn lookup_rules() {
        // The client table is empty in the test process, so no client is touched by the updates.
        with_state(|st| st.acl.borrow_mut().clear());
        let user_of = |uid, gid| server_acl_check_ids(uid, gid);
        let readonly = |p: Option<server_acl_flags>| {
            p.is_some_and(|f| f.contains(server_acl_flags::SERVER_ACL_READONLY))
        };

        // Nothing is allowed in an empty list.
        assert!(user_of(1000, 1000).is_none());

        // A group entry lets in the members of the group, not the user with the same number.
        server_acl_allow(3000, GROUP);
        assert!(user_of(3010, 3000).is_some());
        assert!(user_of(3000, 4000).is_none(), "uid 3000 is not gid 3000");
        assert!(server_acl_find(3000, GROUP));
        assert!(!server_acl_find(3000, USER));

        // A user entry does not let in the members of the group with the same number.
        server_acl_deny(3000, GROUP);
        server_acl_allow(3000, USER);
        assert!(user_of(3000, 4000).is_some());
        assert!(user_of(3010, 3000).is_none(), "gid 3000 is not uid 3000");

        // The user entry is checked first: a read-only user in a writable group, and the
        // other way round.
        server_acl_allow(2000, GROUP);
        server_acl_allow(2100, USER);
        server_acl_deny_write(2100, USER);
        let entry = user_of(2100, 2000);
        assert!(
            entry.is_some() && readonly(entry),
            "the user entry wins (read-only)"
        );
        let entry = user_of(2101, 2000);
        assert!(
            entry.is_some() && !readonly(entry),
            "the group is used without a user entry"
        );
        server_acl_deny_write(2000, GROUP);
        server_acl_allow_write(2100, USER);
        let entry = user_of(2100, 2000);
        assert!(
            entry.is_some() && !readonly(entry),
            "the user entry wins (writable)"
        );
        let entry = user_of(2101, 2000);
        assert!(
            entry.is_some() && readonly(entry),
            "the group entry is read-only"
        );
        server_acl_deny(2100, USER);
        let entry = user_of(2100, 2000);
        assert!(
            entry.is_some() && readonly(entry),
            "back to the group after the user is gone"
        );

        // An unknown user or group id gets no access, even when an entry has that number.
        server_acl_allow(UNKNOWN, USER);
        server_acl_allow(UNKNOWN, GROUP);
        assert!(user_of(UNKNOWN, 2000).is_none(), "unknown uid");
        assert!(user_of(UNKNOWN, UNKNOWN).is_none(), "unknown uid and gid");
        assert!(user_of(1234, UNKNOWN).is_none(), "unknown gid");
        // A known user entry still counts if only the gid is unknown.
        server_acl_allow(1234, USER);
        assert!(user_of(1234, UNKNOWN).is_some(), "uid entry, unknown gid");

        // Users sort before groups, and each kind is in id order.
        let keys: Vec<server_acl_key> = with_state(|st| st.acl.borrow().keys().copied().collect());
        let ids: Vec<bool> = keys.iter().map(|k| k.0).collect();
        assert!(ids.windows(2).all(|w| w[0] <= w[1]));
        assert!(ids.contains(&true) && ids.contains(&false));
        assert!(
            keys.windows(2).all(|w| w[0] < w[1]),
            "id order in each kind"
        );

        // An entry that exists is not changed by a second allow.
        server_acl_deny_write(1234, USER);
        server_acl_allow(1234, USER);
        assert!(readonly(user_of(1234, UNKNOWN)), "allow keeps the flags");
    }

    /// The exit message of a client.
    fn exit_message_of(c: &client) -> Option<Vec<u8>> {
        // SAFETY: the message is null or a C string that the update made.
        unsafe { cstr_bytes(c.exit_message) }.map(<[u8]>::to_vec)
    }

    /// An update of the list ends a client that has no entry in it (here a client with no peer,
    /// which has no user), with the message that C gives.
    #[test]
    fn an_update_ends_a_client_with_no_entry() {
        // SAFETY: an all-zero client is a valid blank client with no peer and no session.
        let mut c: Box<client> = unsafe { xcalloc_box() };
        let id = ClientId(1);
        // SAFETY: the pointer is of a live box, and the entry goes before the box is dropped.
        with_state(|st| unsafe { st.clients.insert_raw(id, NonNull::from(&mut *c)) });
        server_acl_update();
        with_state(|st| st.clients.remove_raw(id));
        assert!(c.flags.intersects(client_flag::EXIT));
        assert_eq!(exit_message_of(&c), Some(b"access not allowed".to_vec()));
        // SAFETY: the message was made with xstrdup and nothing else holds it.
        unsafe { free_(c.exit_message) };
    }
}
