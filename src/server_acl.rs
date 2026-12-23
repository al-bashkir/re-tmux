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
#![forbid(unsafe_code)]

use crate::libc::id_t;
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

/// The entry for the user and group of the peer of a client.
fn server_acl_check(c: ClientId) -> Option<server_acl_flags> {
    let peer = with_state(|st| st.clients.with_any(c, |c| c.peer)).flatten()?;
    // A peer that is gone has no user.
    let uid = proc_peer_uid(peer)?;
    let gid = proc_peer_gid(peer)?;
    server_acl_check_ids(uid, gid)
}

/// Apply the list to all the clients: a client with no entry is detached, the others are read-only
/// or not as their entry says.
fn server_acl_update() {
    for c in all_client_ids() {
        let entry = server_acl_check(c);
        with_state(|st| {
            st.clients.with_mut_any(c, |c| match entry {
                None if c.flags.intersects(client_flag::EXIT) => (),
                None => {
                    c.exit_message = Some(Box::from(*b"access not allowed"));
                    c.flags |= client_flag::EXIT;
                }
                Some(entry) if entry.contains(server_acl_flags::SERVER_ACL_READONLY) => {
                    c.flags |= client_flag::READONLY;
                }
                Some(_) => c.flags &= !client_flag::READONLY,
            })
        });
    }
}

/// Initialize ACL tree.
pub fn server_acl_init() {
    with_state(|st| st.acl.borrow_mut().clear());

    let uid = sys::getuid();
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
    crate::libc::user_by_name(name)
}

/// The ID and the name of the group with this name, or none.
pub fn server_acl_group_by_name(name: &CStr) -> Option<(id_t, Vec<u8>)> {
    crate::libc::group_by_name(name)
}

/// Is this user ID the one of root or of the owner of the server?
pub fn server_acl_is_owner(id: id_t) -> bool {
    id == 0 || id == sys::getuid()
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
            name = crate::libc::user_name(id).unwrap_or_else(|| b"unknown".to_vec());
            type_ = 'U';
        } else {
            name = crate::libc::group_name(id).unwrap_or_else(|| b"unknown".to_vec());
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
pub fn server_acl_join(c: ClientId) -> bool {
    let Some(entry) = server_acl_check(c) else {
        return false;
    };
    if entry.contains(server_acl_flags::SERVER_ACL_READONLY) {
        with_state(|st| {
            st.clients
                .with_mut_any(c, |c| c.flags |= client_flag::READONLY)
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: server_acl_flags = server_acl_flags::SERVER_ACL_IS_GROUP;
    const USER: server_acl_flags = server_acl_flags::empty();
    const UNKNOWN: u32 = -1i32 as u32;

    /// A client that already exits keeps its message; another one that has no entry gets one.
    #[test]
    fn an_exiting_client_keeps_its_message() {
        let exiting = ClientId(1);
        let other = ClientId(2);
        with_state(|st| {
            st.clients.insert(exiting, client::new(1), 0);
            st.clients.insert(other, client::new(2), 0);
            st.clients.with_mut_any(exiting, |c| {
                c.flags |= client_flag::EXIT;
                c.exit_message = Some(Box::from(*b"first"));
            });
        });
        server_acl_update();
        let message = |id| with_state(|st| st.clients.with_any(id, |c| c.exit_message.clone()));
        assert_eq!(message(exiting).flatten().as_deref(), Some(&b"first"[..]));
        assert_eq!(
            message(other).flatten().as_deref(),
            Some(&b"access not allowed"[..])
        );
    }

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
        c.exit_message.as_deref().map(<[u8]>::to_vec)
    }

    /// An update of the list ends a client that has no entry in it (here a client with no peer,
    /// which has no user), with the message that C gives.
    #[test]
    fn an_update_ends_a_client_with_no_entry() {
        // A new client has no peer and no session.
        let c = client::new(1);
        let id = ClientId(1);
        with_state(|st| st.clients.insert(id, c, 0));
        server_acl_update();
        let c = with_state(|st| st.clients.remove(id)).expect("the client is in the table");
        let c = c.borrow();
        assert!(c.flags.intersects(client_flag::EXIT));
        assert_eq!(exit_message_of(&c), Some(b"access not allowed".to_vec()));
    }
}
