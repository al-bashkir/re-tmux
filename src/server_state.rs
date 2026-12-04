//! Tables of server objects, keyed by typed IDs.
//!
//! A table holds raw pointers: the allocation and the free of the objects stay with the code that
//! owns them. `insert` runs where the object is linked, `close` where it is unlinked and `remove`
//! right before the free.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ptr::NonNull;

use crate::{window, window_pane};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u32);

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

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used when a table needs the first live entry")
    )]
    /// The first live entry in key order. For clients the key order is arrival order. Sessions
    /// use name order through their own index: they must not use this.
    pub fn first_live(&self) -> Option<NonNull<T>> {
        self.next_live(None).map(|(_, p)| p)
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used when a table needs to know if it has a live entry"
        )
    )]
    /// True if no live entry exists. Follows key order like `first_live` (not for sessions).
    pub fn is_empty_live(&self) -> bool {
        self.first_live().is_none()
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used when a table needs its number of live entries"
        )
    )]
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
}

impl ServerState {
    pub const fn new() -> Self {
        Self {
            windows: Table::new(),
            panes: Table::new(),
        }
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
}
