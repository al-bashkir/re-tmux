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
use crate::libc::{getgrgid, getpwuid, getuid, id_t};
use crate::*;

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    pub struct server_acl_flags: i32 {
        const SERVER_ACL_READONLY = 0x1;
        const SERVER_ACL_IS_GROUP = 0x2;
    }
}

/// An entry of the access list: a user id or a group id (`SERVER_ACL_IS_GROUP`). The two kinds of
/// id are different keys even when the numbers are the same.
pub struct server_acl_entry {
    pub id: id_t,

    pub flags: server_acl_flags,

    pub entry: rb_entry<server_acl_entry>,
}

pub fn server_acl_cmp(entry1: &server_acl_entry, entry2: &server_acl_entry) -> cmp::Ordering {
    let (group1, group2) = (
        entry1.flags.contains(server_acl_flags::SERVER_ACL_IS_GROUP),
        entry2.flags.contains(server_acl_flags::SERVER_ACL_IS_GROUP),
    );
    // Users come before groups.
    group1.cmp(&group2).then(entry1.id.cmp(&entry2.id))
}

pub type server_acl_entries = rb_head<server_acl_entry>;
static mut SERVER_ACL_ENTRIES: server_acl_entries = unsafe { zeroed() };

RB_GENERATE!(
    server_acl_entries,
    server_acl_entry,
    entry,
    discr_entry,
    server_acl_cmp
);

unsafe fn server_acl_entry_find(id: id_t, flags: server_acl_flags) -> *mut server_acl_entry {
    unsafe {
        let mut find: server_acl_entry = server_acl_entry {
            id,
            flags: flags & server_acl_flags::SERVER_ACL_IS_GROUP,
            ..zeroed()
        };

        rb_find::<_, _>(&raw mut SERVER_ACL_ENTRIES, &raw mut find)
    }
}

/// The entry for a peer with this user and group id: the entry of the user if there is one, else the
/// entry of the group. A peer whose ids are unknown ((uid_t)-1 or (gid_t)-1) gets none (the group
/// is only looked at for a known group id).
unsafe fn server_acl_check_ids(uid: uid_t, gid: gid_t) -> *mut server_acl_entry {
    unsafe {
        if uid == -1i32 as uid_t {
            return null_mut();
        }

        let entry = server_acl_entry_find(uid, server_acl_flags::empty());
        if !entry.is_null() {
            return entry;
        }

        if gid == -1i32 as gid_t {
            return null_mut();
        }

        server_acl_entry_find(gid, server_acl_flags::SERVER_ACL_IS_GROUP)
    }
}

unsafe fn server_acl_check(c: *mut client) -> *mut server_acl_entry {
    unsafe {
        if (*c).peer.is_null() {
            return null_mut();
        }
        server_acl_check_ids(proc_get_peer_uid((*c).peer), proc_get_peer_gid((*c).peer))
    }
}

/// Apply the list to all the clients: a client with no entry is detached, the others are read-only
/// or not as their entry says.
unsafe fn server_acl_update() {
    unsafe {
        for c in all_clients().map(NonNull::as_ptr) {
            let entry = server_acl_check(c);
            if entry.is_null() {
                free_((*c).exit_message);
                (*c).exit_message = xstrdup_(c"access not allowed").as_ptr();
                (*c).flags |= client_flag::EXIT;
            } else if (*entry)
                .flags
                .contains(server_acl_flags::SERVER_ACL_READONLY)
            {
                (*c).flags |= client_flag::READONLY;
            } else {
                (*c).flags &= !client_flag::READONLY;
            }
        }
    }
}

/// Initialize ACL tree.
pub unsafe fn server_acl_init() {
    unsafe {
        rb_init(&raw mut SERVER_ACL_ENTRIES);

        if getuid() != 0 {
            server_acl_allow(0, server_acl_flags::empty());
        }
        server_acl_allow(getuid(), server_acl_flags::empty());
    }
}

/// Check if an ACL entry exists.
pub unsafe fn server_acl_find(id: id_t, flags: server_acl_flags) -> bool {
    unsafe { !server_acl_entry_find(id, flags).is_null() }
}

/// Display the tree.
pub unsafe fn server_acl_display(item: *mut cmdq_item) {
    unsafe {
        for loop_ in rb_foreach(&raw mut SERVER_ACL_ENTRIES).map(NonNull::as_ptr) {
            let type_;
            let name: *const u8;
            if !(*loop_)
                .flags
                .contains(server_acl_flags::SERVER_ACL_IS_GROUP)
            {
                if (*loop_).id == 0 {
                    continue;
                }
                let pw = getpwuid((*loop_).id);
                name = if !pw.is_null() {
                    (*pw).pw_name.cast()
                } else {
                    c!("unknown")
                };
                type_ = 'U';
            } else {
                let gr = getgrgid((*loop_).id);
                name = if !gr.is_null() {
                    (*gr).gr_name.cast()
                } else {
                    c!("unknown")
                };
                type_ = 'G';
            }
            if (*loop_)
                .flags
                .contains(server_acl_flags::SERVER_ACL_READONLY)
            {
                cmdq_print!(item, "{} ({},R)", _s(name), type_);
            } else {
                cmdq_print!(item, "{} ({},W)", _s(name), type_);
            }
        }
    }
}

/// Allow an ACL entry.
pub unsafe fn server_acl_allow(id: id_t, flags: server_acl_flags) {
    unsafe {
        let mut entry = server_acl_entry_find(id, flags);
        if entry.is_null() {
            entry = xcalloc1();
            (*entry).id = id;
            (*entry).flags = flags & server_acl_flags::SERVER_ACL_IS_GROUP;
            rb_insert(&raw mut SERVER_ACL_ENTRIES, entry);
        }
    }
}

/// Deny an ACL entry (remove it from the tree).
pub unsafe fn server_acl_deny(id: id_t, flags: server_acl_flags) {
    unsafe {
        let entry = server_acl_entry_find(id, flags);
        if !entry.is_null() {
            rb_remove(&raw mut SERVER_ACL_ENTRIES, entry);
            free_(entry);
            server_acl_update();
        }
    }
}

/// Allow this ACL entry write access.
pub unsafe fn server_acl_allow_write(id: id_t, flags: server_acl_flags) {
    unsafe {
        let entry = server_acl_entry_find(id, flags);
        if entry.is_null() {
            return;
        }
        (*entry).flags &= !server_acl_flags::SERVER_ACL_READONLY;
        server_acl_update();
    }
}

/// Deny this ACL entry write access.
pub unsafe fn server_acl_deny_write(id: id_t, flags: server_acl_flags) {
    unsafe {
        let entry = server_acl_entry_find(id, flags);
        if entry.is_null() {
            return;
        }
        (*entry).flags |= server_acl_flags::SERVER_ACL_READONLY;
        server_acl_update();
    }
}

/// Check if the client's UID or GID exists in the ACL list and if so, set as read only if needed.
/// UID entries take precedence over GID entries. Return false if no entry exists.
pub unsafe fn server_acl_join(c: *mut client) -> c_int {
    unsafe {
        let entry = server_acl_check(c);
        if entry.is_null() {
            return 0;
        }
        if (*entry)
            .flags
            .contains(server_acl_flags::SERVER_ACL_READONLY)
        {
            (*c).flags |= client_flag::READONLY;
        }
        1
    }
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
        // SAFETY: only this test uses the list; the client table is empty in the test process, so
        // no client is touched by the updates.
        unsafe {
            rb_init(&raw mut SERVER_ACL_ENTRIES);
            let user_of = |uid, gid| server_acl_check_ids(uid, gid);
            let readonly = |p: *mut server_acl_entry| {
                (*p).flags.contains(server_acl_flags::SERVER_ACL_READONLY)
            };

            // Nothing is allowed in an empty list.
            assert!(user_of(1000, 1000).is_null());

            // A group entry lets in the members of the group, not the user with the same number.
            server_acl_allow(3000, GROUP);
            assert!(!user_of(3010, 3000).is_null());
            assert!(user_of(3000, 4000).is_null(), "uid 3000 is not gid 3000");
            assert!(server_acl_find(3000, GROUP));
            assert!(!server_acl_find(3000, USER));

            // A user entry does not let in the members of the group with the same number.
            server_acl_deny(3000, GROUP);
            server_acl_allow(3000, USER);
            assert!(!user_of(3000, 4000).is_null());
            assert!(user_of(3010, 3000).is_null(), "gid 3000 is not uid 3000");

            // The user entry is checked first: a read-only user in a writable group, and the
            // other way round.
            server_acl_allow(2000, GROUP);
            server_acl_allow(2100, USER);
            server_acl_deny_write(2100, USER);
            let entry = user_of(2100, 2000);
            assert!(
                !entry.is_null() && readonly(entry),
                "the user entry wins (read-only)"
            );
            let entry = user_of(2101, 2000);
            assert!(
                !entry.is_null() && !readonly(entry),
                "the group is used without a user entry"
            );
            server_acl_deny_write(2000, GROUP);
            server_acl_allow_write(2100, USER);
            let entry = user_of(2100, 2000);
            assert!(
                !entry.is_null() && !readonly(entry),
                "the user entry wins (writable)"
            );
            let entry = user_of(2101, 2000);
            assert!(
                !entry.is_null() && readonly(entry),
                "the group entry is read-only"
            );
            server_acl_deny(2100, USER);
            let entry = user_of(2100, 2000);
            assert!(
                !entry.is_null() && readonly(entry),
                "back to the group after the user is gone"
            );

            // An unknown user or group id gets no access, even when an entry has that number.
            server_acl_allow(UNKNOWN, USER);
            server_acl_allow(UNKNOWN, GROUP);
            assert!(user_of(UNKNOWN, 2000).is_null(), "unknown uid");
            assert!(user_of(UNKNOWN, UNKNOWN).is_null(), "unknown uid and gid");
            assert!(user_of(1234, UNKNOWN).is_null(), "unknown gid");
            // A known user entry still counts if only the gid is unknown.
            server_acl_allow(1234, USER);
            assert!(!user_of(1234, UNKNOWN).is_null(), "uid entry, unknown gid");

            // Users sort before groups.
            let mut ids = Vec::new();
            for e in rb_foreach(&raw mut SERVER_ACL_ENTRIES).map(NonNull::as_ptr) {
                ids.push((*e).flags.contains(GROUP));
            }
            assert!(ids.windows(2).all(|w| w[0] <= w[1]));
        }
    }
}
