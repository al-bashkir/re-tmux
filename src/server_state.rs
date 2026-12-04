//! Tables of server objects, keyed by typed IDs.
//!
//! A table holds raw pointers: the allocation and the free of the objects stay with the code that
//! owns them. `insert` runs where the object is linked, `close` where it is unlinked and `remove`
//! right before the free.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ptr::NonNull;
use std::rc::Rc;

use crate::{client, session, session_group, window, window_pane};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u32);

/// Internal ID of a client, from a counter: the order of the IDs is the order the clients arrived.
/// It is 64-bit: it does not wrap in practice, so the order holds for the life of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaneId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    Live,
    Closed,
}

/// Objects by ID, in ID order. No method calls other code while the `RefCell` is borrowed.
pub struct Table<K, T> {
    map: RefCell<BTreeMap<K, (NonNull<T>, Life)>>,
}

impl<K: Ord + Copy, T> Table<K, T> {
    pub const fn new() -> Self {
        Self {
            map: RefCell::new(BTreeMap::new()),
        }
    }

    pub fn insert(&self, id: K, ptr: NonNull<T>) {
        let old = self.map.borrow_mut().insert(id, (ptr, Life::Live));
        debug_assert!(old.is_none(), "ID inserted twice");
    }

    /// Mark the entry closed: `find` and the iteration skip it, `get` still sees it.
    pub fn close(&self, id: K) {
        if let Some(e) = self.map.borrow_mut().get_mut(&id) {
            e.1 = Life::Closed;
        }
    }

    pub fn remove(&self, id: K) -> Option<NonNull<T>> {
        self.map.borrow_mut().remove(&id).map(|e| e.0)
    }

    /// The live entry with this ID.
    pub fn find(&self, id: K) -> Option<NonNull<T>> {
        match self.map.borrow().get(&id) {
            Some(&(p, Life::Live)) => Some(p),
            _ => None,
        }
    }

    /// The entry with this ID, live or closed.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used when a lookup must also see closed entries")
    )]
    pub fn get(&self, id: K) -> Option<NonNull<T>> {
        self.map.borrow().get(&id).map(|e| e.0)
    }

    /// The first live entry with a key greater than `after` (the first live entry for `None`).
    pub fn next_live(&self, after: Option<K>) -> Option<(K, NonNull<T>)> {
        use std::ops::Bound::{Excluded, Unbounded};
        let map = self.map.borrow();
        let lower = after.map_or(Unbounded, Excluded);
        map.range((lower, Unbounded))
            .find(|(_, e)| e.1 == Life::Live)
            .map(|(k, e)| (*k, e.0))
    }

    /// The first live entry in key order. For clients the key order is arrival order. Sessions
    /// use name order through their own index: they must not use this.
    pub fn first_live(&self) -> Option<NonNull<T>> {
        self.next_live(None).map(|(_, p)| p)
    }

    /// True if no live entry exists. Follows key order like `first_live` (not for sessions).
    pub fn is_empty_live(&self) -> bool {
        self.first_live().is_none()
    }

    pub fn count_live(&self) -> usize {
        self.map
            .borrow()
            .values()
            .filter(|e| e.1 == Life::Live)
            .count()
    }
}

pub struct ServerState {
    pub windows: Table<WindowId, window>,
    pub panes: Table<PaneId, window_pane>,
    pub sessions: Table<SessionId, session>,
    /// Clients in arrival order.
    pub clients: Table<ClientId, client>,
    /// Live sessions by name. `str` order is byte order, the order of C `strcmp`.
    session_names: RefCell<BTreeMap<Rc<str>, SessionId>>,
    /// Session groups by name, in `strcmp` order. A group is freed as soon as it is removed, and
    /// its name never changes.
    session_groups: RefCell<BTreeMap<Rc<str>, NonNull<session_group>>>,
}

impl ServerState {
    pub const fn new() -> Self {
        Self {
            windows: Table::new(),
            panes: Table::new(),
            sessions: Table::new(),
            clients: Table::new(),
            session_names: RefCell::new(BTreeMap::new()),
            session_groups: RefCell::new(BTreeMap::new()),
        }
    }

    /// The first live session with a name greater than `after` (the first one for `None`), with
    /// its name.
    fn next_session(&self, after: Option<&str>) -> Option<(Rc<str>, NonNull<session>)> {
        use std::ops::Bound::{Excluded, Unbounded};
        let names = self.session_names.borrow();
        let lower = after.map_or(Unbounded, Excluded);
        names
            .range::<str, _>((lower, Unbounded))
            .find_map(|(name, &id)| self.sessions.find(id).map(|p| (Rc::clone(name), p)))
    }

    /// The first session group with a name greater than `after` (the first one for `None`), with
    /// its name.
    fn next_session_group(&self, after: Option<&str>) -> Option<(Rc<str>, NonNull<session_group>)> {
        use std::ops::Bound::{Excluded, Unbounded};
        let groups = self.session_groups.borrow();
        let lower = after.map_or(Unbounded, Excluded);
        groups
            .range::<str, _>((lower, Unbounded))
            .next()
            .map(|(name, &p)| (Rc::clone(name), p))
    }
}

thread_local! {
    static STATE: ServerState = const { ServerState::new() };
}

pub fn with_state<R>(f: impl FnOnce(&ServerState) -> R) -> R {
    STATE.with(f)
}

/// All live windows in window ID order. A cursor, not a copy: the body of a loop can close or
/// remove the current window or the next one.
pub fn all_windows() -> impl Iterator<Item = NonNull<window>> {
    let mut cur: Option<WindowId> = None;
    std::iter::from_fn(move || {
        let (id, p) = with_state(|s| s.windows.next_live(cur))?;
        cur = Some(id);
        Some(p)
    })
}

/// All live panes in pane ID order. A cursor like `all_windows`.
pub fn all_panes() -> impl Iterator<Item = NonNull<window_pane>> {
    let mut cur: Option<PaneId> = None;
    std::iter::from_fn(move || {
        let (id, p) = with_state(|s| s.panes.next_live(cur))?;
        cur = Some(id);
        Some(p)
    })
}

/// All live clients in arrival order. A cursor like `all_windows`: the body of a loop can close or
/// remove the current client or the next one.
pub fn all_clients() -> impl Iterator<Item = NonNull<client>> {
    let mut cur: Option<ClientId> = None;
    std::iter::from_fn(move || {
        let (id, p) = with_state(|s| s.clients.next_live(cur))?;
        cur = Some(id);
        Some(p)
    })
}

/// Add a session to the table and to the name index.
pub fn insert_session(id: SessionId, name: &str, s: NonNull<session>) {
    with_state(|st| {
        st.sessions.insert(id, s);
        let old = st.session_names.borrow_mut().insert(name.into(), id);
        debug_assert!(old.is_none(), "session name inserted twice");
    });
}

/// Take a session out of the name index and mark its entry closed. `name` is its current name.
pub fn close_session(id: SessionId, name: &str) {
    with_state(|st| {
        st.sessions.close(id);
        let old = st.session_names.borrow_mut().remove(name);
        debug_assert_eq!(old, Some(id), "closed session has another name");
    });
}

/// End the entry of a session: call it right before the free.
pub fn remove_session(id: SessionId) -> Option<NonNull<session>> {
    with_state(|st| st.sessions.remove(id))
}

/// Change the name of a live session in the name index.
pub fn rename_session(id: SessionId, old: &str, new: &str) {
    with_state(|st| {
        let mut names = st.session_names.borrow_mut();
        let removed = names.remove(old);
        debug_assert_eq!(removed, Some(id), "renamed session has another name");
        let prev = names.insert(new.into(), id);
        debug_assert!(prev.is_none(), "session name inserted twice");
    });
}

/// The live session with this name.
pub fn find_session_by_name(name: &str) -> Option<NonNull<session>> {
    with_state(|st| {
        let id = *st.session_names.borrow().get(name)?;
        st.sessions.find(id)
    })
}

/// All live sessions in name order. A cursor like `all_windows`: it keeps the name of the last
/// session and asks for the first live name after it, so a loop body can close or remove the
/// current session or the next one.
pub fn all_sessions() -> impl Iterator<Item = NonNull<session>> {
    let mut cur: Option<Rc<str>> = None;
    std::iter::from_fn(move || {
        let (name, p) = with_state(|s| s.next_session(cur.as_deref()))?;
        cur = Some(name);
        Some(p)
    })
}

/// Add a session group under its name.
pub fn insert_session_group(name: &str, g: NonNull<session_group>) {
    with_state(|st| {
        let old = st.session_groups.borrow_mut().insert(name.into(), g);
        debug_assert!(old.is_none(), "session group name inserted twice");
    });
}

/// Take a session group out of the map: call it right before the free, with the name the group
/// was inserted under.
pub fn remove_session_group(name: &str) -> Option<NonNull<session_group>> {
    with_state(|st| st.session_groups.borrow_mut().remove(name))
}

/// The session group with this name.
pub fn find_session_group(name: &str) -> Option<NonNull<session_group>> {
    with_state(|st| st.session_groups.borrow().get(name).copied())
}

/// All session groups in name order. A cursor like `all_sessions`.
pub fn all_session_groups() -> impl Iterator<Item = NonNull<session_group>> {
    let mut cur: Option<Rc<str>> = None;
    std::iter::from_fn(move || {
        let (name, p) = with_state(|s| s.next_session_group(cur.as_deref()))?;
        cur = Some(name);
        Some(p)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ptr() -> NonNull<u32> {
        NonNull::dangling()
    }

    fn live_keys(t: &Table<WindowId, u32>) -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = None;
        while let Some((k, _)) = t.next_live(cur) {
            out.push(k.0);
            cur = Some(k);
        }
        out
    }

    #[test]
    fn find_gives_live_only_get_gives_closed() {
        let t = Table::<WindowId, u32>::new();
        let p = ptr();
        t.insert(WindowId(1), p);
        assert_eq!(t.find(WindowId(1)), Some(p));
        t.close(WindowId(1));
        assert_eq!(t.find(WindowId(1)), None);
        assert_eq!(t.get(WindowId(1)), Some(p));
    }

    #[test]
    fn remove_ends_entry() {
        let t = Table::<WindowId, u32>::new();
        let p = ptr();
        t.insert(WindowId(1), p);
        t.close(WindowId(1));
        assert_eq!(t.remove(WindowId(1)), Some(p));
        assert_eq!(t.get(WindowId(1)), None);
    }

    #[test]
    fn iter_live_key_order_without_closed() {
        let t = Table::<WindowId, u32>::new();
        for k in [3, 1, 2] {
            t.insert(WindowId(k), ptr());
        }
        t.close(WindowId(2));
        assert_eq!(live_keys(&t), [1, 3]);
        assert_eq!(t.count_live(), 2);
        assert!(!t.is_empty_live());
        assert!(t.first_live().is_some());
    }

    #[test]
    fn iter_live_survives_removal_in_body() {
        let t = Table::<WindowId, u32>::new();
        for k in 1..=5 {
            t.insert(WindowId(k), ptr());
        }
        let mut out = Vec::new();
        let mut cur = None;
        while let Some((k, _)) = t.next_live(cur) {
            out.push(k.0);
            if k.0 == 2 {
                for g in [2, 3] {
                    t.close(WindowId(g));
                    t.remove(WindowId(g));
                }
            }
            cur = Some(k);
        }
        assert_eq!(out, [1, 2, 4, 5]);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "ID inserted twice")]
    fn insert_twice_panics() {
        let t = Table::<WindowId, u32>::new();
        t.insert(WindowId(1), ptr());
        t.insert(WindowId(1), ptr());
    }

    #[test]
    fn pane_table_is_separate_from_windows() {
        let s = ServerState::new();
        let w = NonNull::<window>::dangling();
        let wp = NonNull::<window_pane>::dangling();
        s.windows.insert(WindowId(1), w);
        s.panes.insert(PaneId(1), wp);
        s.panes.close(PaneId(1));
        assert_eq!(s.windows.find(WindowId(1)), Some(w));
        assert_eq!(s.panes.find(PaneId(1)), None);
    }

    #[test]
    fn all_windows_cursor_survives_removal() {
        // Never dereferenced: the address says which window the cursor gave.
        let at = |k: usize| NonNull::new((k * 0x100) as *mut window).unwrap();
        with_state(|s| {
            for k in [1, 2, 3] {
                s.windows.insert(WindowId(k as u32), at(k));
            }
        });
        let mut visited = Vec::new();
        // take(): a broken cursor fails the test instead of looping for ever.
        for w in all_windows().take(5) {
            visited.push(w);
            if visited.len() == 1 {
                // Remove the next window in the loop body.
                with_state(|s| {
                    s.windows.close(WindowId(2));
                    s.windows.remove(WindowId(2));
                });
            }
        }
        assert_eq!(visited, [at(1), at(3)]);
        with_state(|s| {
            s.windows.remove(WindowId(1));
            s.windows.remove(WindowId(3));
        });
        assert!(with_state(|s| s.windows.is_empty_live()));
    }

    // Never dereferenced: the address says which session the cursor gave.
    fn session_at(k: u32) -> NonNull<session> {
        NonNull::new((k as usize * 0x100) as *mut session).unwrap()
    }

    fn session_ids() -> Vec<u32> {
        all_sessions()
            .map(|p| (p.as_ptr() as usize / 0x100) as u32)
            .collect()
    }

    #[test]
    fn sessions_by_name_order_and_rename() {
        // Byte order: "10" < "B" < "a" < "b". Case folding would put "B" after "a".
        for (id, name) in [(1, "b"), (2, "a"), (3, "10"), (5, "B")] {
            insert_session(SessionId(id), name, session_at(id));
        }
        assert_eq!(session_ids(), [3, 5, 2, 1]);

        rename_session(SessionId(2), "a", "z");
        assert_eq!(session_ids(), [3, 5, 1, 2]);
        assert_eq!(find_session_by_name("a"), None);
        assert_eq!(find_session_by_name("z"), Some(session_at(2)));

        close_session(SessionId(1), "b");
        assert_eq!(session_ids(), [3, 5, 2]);
        assert_eq!(find_session_by_name("b"), None);
        assert_eq!(with_state(|s| s.sessions.find(SessionId(1))), None);
        assert_eq!(
            with_state(|s| s.sessions.get(SessionId(1))),
            Some(session_at(1))
        );

        // The name of a closed session is free again.
        insert_session(SessionId(4), "b", session_at(4));
        assert_eq!(session_ids(), [3, 5, 4, 2]);
        assert_eq!(find_session_by_name("b"), Some(session_at(4)));

        for (id, name) in [(1, ""), (2, "z"), (3, "10"), (4, "b"), (5, "B")] {
            if id != 1 {
                close_session(SessionId(id), name);
            }
            assert_eq!(remove_session(SessionId(id)), Some(session_at(id)));
        }
        assert_eq!(session_ids(), Vec::<u32>::new());
    }

    // Never dereferenced: the address says which group the cursor gave.
    fn group_at(k: usize) -> NonNull<session_group> {
        NonNull::new((k * 0x100) as *mut session_group).unwrap()
    }

    fn group_ids() -> Vec<usize> {
        all_session_groups()
            .map(|p| p.as_ptr() as usize / 0x100)
            .collect()
    }

    #[test]
    fn session_groups_by_name() {
        // Byte order: "B" < "a" < "b".
        for (k, name) in [(1, "b"), (2, "a"), (3, "B")] {
            insert_session_group(name, group_at(k));
        }
        assert_eq!(group_ids(), [3, 2, 1]);
        assert_eq!(find_session_group("a"), Some(group_at(2)));

        assert_eq!(remove_session_group("a"), Some(group_at(2)));
        assert_eq!(find_session_group("a"), None);
        assert_eq!(group_ids(), [3, 1]);
        assert_eq!(remove_session_group("a"), None);

        // The name of a removed group is free again.
        insert_session_group("a", group_at(4));
        assert_eq!(group_ids(), [3, 4, 1]);

        for name in ["a", "b", "B"] {
            assert!(remove_session_group(name).is_some());
        }
        assert_eq!(group_ids(), Vec::<usize>::new());
    }

    #[test]
    fn all_session_groups_survives_remove_in_body() {
        for (k, name) in [(1, "a"), (2, "b"), (3, "c")] {
            insert_session_group(name, group_at(k));
        }
        let mut visited = Vec::new();
        // take(): a broken cursor fails the test instead of looping for ever.
        for p in all_session_groups().take(5) {
            visited.push(p.as_ptr() as usize / 0x100);
            if visited.len() == 1 {
                // Remove the current group and the next one in the loop body.
                remove_session_group("a");
                remove_session_group("b");
            }
        }
        assert_eq!(visited, [1, 3]);
        remove_session_group("c");
        assert_eq!(group_ids(), Vec::<usize>::new());
    }

    #[test]
    fn all_sessions_survives_close_in_body() {
        for (id, name) in [(1, "a"), (2, "b"), (3, "c")] {
            insert_session(SessionId(id), name, session_at(id));
        }
        let mut visited = Vec::new();
        // take(): a broken cursor fails the test instead of looping for ever.
        for p in all_sessions().take(5) {
            visited.push((p.as_ptr() as usize / 0x100) as u32);
            if visited.len() == 1 {
                // Close the current session and the next one in the loop body.
                close_session(SessionId(1), "a");
                close_session(SessionId(2), "b");
            }
        }
        assert_eq!(visited, [1, 3]);
        close_session(SessionId(3), "c");
        for id in 1..=3 {
            remove_session(SessionId(id));
        }
        assert_eq!(session_ids(), Vec::<u32>::new());
    }

    // Never dereferenced: the address says which client the cursor gave.
    fn client_at(k: u64) -> NonNull<client> {
        NonNull::new((k as usize * 0x100) as *mut client).unwrap()
    }

    fn client_ids() -> Vec<u64> {
        all_clients()
            .map(|p| (p.as_ptr() as usize / 0x100) as u64)
            .collect()
    }

    #[test]
    fn clients_in_arrival_order() {
        with_state(|s| {
            for id in [5, 6, 7] {
                s.clients.insert(ClientId(id), client_at(id));
            }
        });
        assert_eq!(client_ids(), [5, 6, 7]);
        with_state(|s| s.clients.close(ClientId(6)));
        assert_eq!(client_ids(), [5, 7]);
        assert_eq!(
            with_state(|s| s.clients.get(ClientId(6))),
            Some(client_at(6))
        );
        assert_eq!(with_state(|s| s.clients.first_live()), Some(client_at(5)));
        // A lost client that is not freed yet: the first and the empty checks skip it.
        with_state(|s| s.clients.close(ClientId(5)));
        assert_eq!(with_state(|s| s.clients.first_live()), Some(client_at(7)));
        with_state(|s| s.clients.close(ClientId(7)));
        assert_eq!(with_state(|s| s.clients.first_live()), None);
        assert!(with_state(|s| s.clients.is_empty_live()));
        assert_eq!(
            with_state(|s| s.clients.get(ClientId(7))),
            Some(client_at(7))
        );
        for id in 5..=7 {
            with_state(|s| s.clients.remove(ClientId(id)));
        }
        assert!(with_state(|s| s.clients.is_empty_live()));
    }

    #[test]
    fn all_clients_cursor_survives_removal() {
        with_state(|s| {
            for id in [1, 2, 3] {
                s.clients.insert(ClientId(id), client_at(id));
            }
        });
        let mut visited = Vec::new();
        // take(): a broken cursor fails the test instead of looping for ever.
        for p in all_clients().take(5) {
            visited.push((p.as_ptr() as usize / 0x100) as u64);
            if visited.len() == 1 {
                // Remove the current client and the next one in the loop body.
                with_state(|s| {
                    for id in [1, 2] {
                        s.clients.close(ClientId(id));
                        s.clients.remove(ClientId(id));
                    }
                });
            }
        }
        assert_eq!(visited, [1, 3]);
        with_state(|s| {
            s.clients.close(ClientId(3));
            s.clients.remove(ClientId(3));
        });
        assert_eq!(client_ids(), Vec::<u64>::new());
    }
}
