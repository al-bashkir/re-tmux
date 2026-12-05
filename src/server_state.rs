//! Tables of server objects, keyed by typed IDs.
//!
//! A table holds raw pointers: the allocation and the free of the objects stay with the code that
//! owns them. `insert` runs where the object is linked, `close` where it is unlinked and `remove`
//! right before the free.
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::ptr::NonNull;
use std::rc::Rc;

use crate::hyperlinks_::HyperlinkStore;
#[cfg(feature = "sixel")]
use crate::image_::ImageStore;
use crate::paste::PasteStore;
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
///
/// Every build counts the active `with` and `with_mut` scopes of a table and panics on a nested
/// call that would give two references to one object, and on `close` or `remove` inside a scope.
/// `find`, `get` and the cursors are not checked. Code inside `f` that reaches the object through
/// a raw pointer is not seen either: that is the duty of the caller (see `with` and `with_mut`).
pub struct Table<K, T> {
    /// Entries sorted by key. IDs come from counters that only go up, so `insert` adds at the
    /// end. For the tens of objects of a server a sorted `Vec` is faster than a tree, also for
    /// the cursor step that `tty_write` does for each drawn cell.
    entries: RefCell<Vec<(K, NonNull<T>, Life)>>,
    /// -1 while a `with_mut` is active, else the number of active `with`.
    borrows: Cell<isize>,
}

/// The index of `id` in the sorted entries, or the index where it goes.
fn position<K: Ord, T>(entries: &[(K, NonNull<T>, Life)], id: &K) -> Result<usize, usize> {
    entries.binary_search_by(|e| e.0.cmp(id))
}

/// Undoes the change of `Table::borrows` on drop, also when `f` panics.
struct BorrowGuard<'a> {
    borrows: &'a Cell<isize>,
    /// What `borrow_guard` added to the counter: 1 for `with`, -1 for `with_mut`.
    delta: isize,
}

impl Drop for BorrowGuard<'_> {
    fn drop(&mut self) {
        self.borrows.set(self.borrows.get() - self.delta);
    }
}

impl<K: Ord + Copy, T> Table<K, T> {
    pub const fn new() -> Self {
        Self {
            entries: RefCell::new(Vec::new()),
            borrows: Cell::new(0),
        }
    }

    /// Panic if a `with_mut` is active (`with`) or any scope is (`with_mut`).
    fn borrow_guard(&self, mutable: bool) -> BorrowGuard<'_> {
        let n = self.borrows.get();
        if mutable {
            assert_eq!(n, 0, "with_mut: table already borrowed");
        } else {
            assert!(n >= 0, "with: table borrowed by with_mut");
        }
        let delta = if mutable { -1 } else { 1 };
        self.borrows.set(n + delta);
        BorrowGuard {
            borrows: &self.borrows,
            delta,
        }
    }

    /// Add a live entry.
    ///
    /// # Safety
    /// `ptr` points to a `T` that is initialized before any `with` or `with_mut` on this ID, and
    /// stays valid until `remove(id)` returns.
    pub unsafe fn insert(&self, id: K, ptr: NonNull<T>) {
        let mut v = self.entries.borrow_mut();
        let old = match position(&v, &id) {
            Ok(i) => Some(std::mem::replace(&mut v[i], (id, ptr, Life::Live))),
            Err(i) => {
                v.insert(i, (id, ptr, Life::Live));
                None
            }
        };
        debug_assert!(old.is_none(), "ID inserted twice");
    }

    /// Mark the entry closed: `find` and the iteration skip it, `get` still sees it. Every build
    /// panics while any `with` or `with_mut` of this table runs.
    pub fn close(&self, id: K) {
        assert_eq!(self.borrows.get(), 0, "close: a with or with_mut is active");
        let mut v = self.entries.borrow_mut();
        if let Ok(i) = position(&v, &id) {
            v[i].2 = Life::Closed;
        }
    }

    /// Every build panics while any `with` or `with_mut` of this table runs.
    pub fn remove(&self, id: K) -> Option<NonNull<T>> {
        assert_eq!(
            self.borrows.get(),
            0,
            "remove: a with or with_mut is active"
        );
        let mut v = self.entries.borrow_mut();
        position(&v, &id).ok().map(|i| v.remove(i).1)
    }

    /// Run `f` on the live object with this ID. The map is not borrowed while `f` runs. Every
    /// build panics on a `with_mut`, and on a `close` or `remove`, of this table (any ID) while
    /// `f` runs. While `f` runs, no code may write this object through a raw pointer: that is
    /// the duty of the caller, no check sees it.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used when rewritten code reads an object by ID")
    )]
    pub fn with<R>(&self, id: K, f: impl FnOnce(&T) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = self.borrow_guard(false);
        let p = self.find(id)?;
        // SAFETY: the entry is live, so `insert` promised a valid `T` until `remove`, and the old
        // code owns the allocation. The guard rejects a `with_mut` of this table while this
        // shared borrow lives, so safe code cannot make a mutable reference to it. A write
        // through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_ref() }))
    }

    /// Run `f` on the live object with this ID, with a mutable reference. The map is not borrowed
    /// while `f` runs. Every build panics on a `with` or `with_mut` of this table (any ID) while
    /// `f` runs, and on a `close` or `remove` of it. While `f` runs, no code may read or write
    /// this object through a raw pointer: that is the duty of the caller, no check sees it.
    /// `find`, `get` and the cursors are not checked.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used when rewritten code changes an object by ID")
    )]
    pub fn with_mut<R>(&self, id: K, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = self.borrow_guard(true);
        let mut p = self.find(id)?;
        // SAFETY: the entry is live, so `insert` promised a valid `T` until `remove`, and the old
        // code owns the allocation. The guard rejects any `with` or `with_mut` of this table while
        // this borrow lives, so safe code cannot make a second reference to it. A read or write
        // through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_mut() }))
    }

    /// The live entry with this ID.
    pub fn find(&self, id: K) -> Option<NonNull<T>> {
        let v = self.entries.borrow();
        match position(&v, &id) {
            Ok(i) if v[i].2 == Life::Live => Some(v[i].1),
            _ => None,
        }
    }

    /// The entry with this ID, live or closed.
    pub fn get(&self, id: K) -> Option<NonNull<T>> {
        let v = self.entries.borrow();
        position(&v, &id).ok().map(|i| v[i].1)
    }

    /// The first live entry with a key greater than `after` (the first live entry for `None`).
    pub fn next_live(&self, after: Option<K>) -> Option<(K, NonNull<T>)> {
        let v = self.entries.borrow();
        let start = after.map_or(0, |k| v.partition_point(|e| e.0 <= k));
        v[start..]
            .iter()
            .find(|e| e.2 == Life::Live)
            .map(|e| (e.0, e.1))
    }

    /// Run `f` on each live entry in key order, under one shared borrow of the table, until `f`
    /// breaks. For a hot loop whose body adds, closes and removes nothing in this table, as C's
    /// plain `TAILQ_FOREACH` loops: if the body does, the `RefCell` panics. Other loops use a
    /// cursor (`all_clients` and the like).
    pub fn for_each_live(&self, mut f: impl FnMut(NonNull<T>) -> ControlFlow<()>) {
        for e in self.entries.borrow().iter() {
            if e.2 == Life::Live && f(e.1).is_break() {
                break;
            }
        }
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
        self.entries
            .borrow()
            .iter()
            .filter(|e| e.2 == Life::Live)
            .count()
    }

    /// True if `p` is the pointer of a live entry. It compares pointers and never reads `*p`.
    pub fn contains_live(&self, p: *const T) -> bool {
        self.entries
            .borrow()
            .iter()
            .any(|e| e.2 == Life::Live && std::ptr::eq(e.1.as_ptr(), p))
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
    /// The paste buffers. Use `with_paste` and `with_paste_mut`.
    paste: RefCell<PasteStore>,
    /// The hyperlinks of all screens. Use `with_hyperlinks` and `with_hyperlinks_mut`.
    hyperlinks: RefCell<HyperlinkStore>,
    /// The sixel images of all screens. Use `with_images` and `with_images_mut`.
    #[cfg(feature = "sixel")]
    images: RefCell<ImageStore>,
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
            paste: RefCell::new(PasteStore::new()),
            hyperlinks: RefCell::new(HyperlinkStore::new()),
            #[cfg(feature = "sixel")]
            images: RefCell::new(ImageStore::new()),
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

/// Run `f` on the paste buffers. Inside `f`, call no other server code and no other `with_paste`
/// or `with_paste_mut`: copy out what you need first. Every build panics on a `with_paste_mut`
/// inside any scope of the store and on a `with_paste` inside a `with_paste_mut`.
pub fn with_paste<R>(f: impl FnOnce(&PasteStore) -> R) -> R {
    with_state(|st| f(&st.paste.borrow()))
}

/// Run `f` on the paste buffers, with a mutable reference. The same rules as `with_paste`.
pub fn with_paste_mut<R>(f: impl FnOnce(&mut PasteStore) -> R) -> R {
    with_state(|st| f(&mut st.paste.borrow_mut()))
}

/// Run `f` on the hyperlinks. Inside `f`, call no other server code and no other
/// `with_hyperlinks` or `with_hyperlinks_mut`: copy out what you need first. Every build panics
/// on a `with_hyperlinks_mut` inside any scope of the store and on a `with_hyperlinks` inside a
/// `with_hyperlinks_mut`.
pub fn with_hyperlinks<R>(f: impl FnOnce(&HyperlinkStore) -> R) -> R {
    with_state(|st| f(&st.hyperlinks.borrow()))
}

/// Run `f` on the hyperlinks, with a mutable reference. The same rules as `with_hyperlinks`.
pub fn with_hyperlinks_mut<R>(f: impl FnOnce(&mut HyperlinkStore) -> R) -> R {
    with_state(|st| f(&mut st.hyperlinks.borrow_mut()))
}

/// Run `f` on the sixel images. Inside `f`, call no other server code and no other `with_images`
/// or `with_images_mut`: copy out what you need first. Every build panics on a `with_images_mut`
/// inside any scope of the store and on a `with_images` inside a `with_images_mut`.
#[cfg(feature = "sixel")]
pub fn with_images<R>(f: impl FnOnce(&ImageStore) -> R) -> R {
    with_state(|st| f(&st.images.borrow()))
}

/// Run `f` on the sixel images, with a mutable reference. The same rules as `with_images`.
#[cfg(feature = "sixel")]
pub fn with_images_mut<R>(f: impl FnOnce(&mut ImageStore) -> R) -> R {
    with_state(|st| f(&mut st.images.borrow_mut()))
}

/// The argument of a libevent callback that gets an object ID, not an object pointer: the
/// callback looks the object up when it runs, so it does not touch an object freed before.
pub fn id_arg<K>(id: K) -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(id)).cast()
}

/// The ID in an argument made by [`id_arg`].
///
/// # Safety
///
/// `arg` comes from `id_arg::<K>`, and this is the only call for it.
pub unsafe fn take_id_arg<K>(arg: *mut std::ffi::c_void) -> K {
    // SAFETY: the caller gives a Box made by id_arg::<K> that was not taken before.
    unsafe { *Box::from_raw(arg.cast::<K>()) }
}

/// The live entries of one table in key order. A cursor, not a copy: each step asks the table
/// again, so the body of a loop can close or remove the current entry or the next one.
fn live_cursor<K: Ord + Copy, T>(
    table: impl Fn(&ServerState) -> &Table<K, T>,
) -> impl Iterator<Item = NonNull<T>> {
    let mut cur = None;
    std::iter::from_fn(move || {
        let (id, p) = with_state(|s| table(s).next_live(cur))?;
        cur = Some(id);
        Some(p)
    })
}

/// All live windows in window ID order (a cursor).
pub fn all_windows() -> impl Iterator<Item = NonNull<window>> {
    live_cursor(|s| &s.windows)
}

/// All live panes in pane ID order (a cursor).
pub fn all_panes() -> impl Iterator<Item = NonNull<window_pane>> {
    live_cursor(|s| &s.panes)
}

/// All live clients in arrival order (a cursor).
pub fn all_clients() -> impl Iterator<Item = NonNull<client>> {
    live_cursor(|s| &s.clients)
}

/// Run `f` on each live client in arrival order until it breaks, under one borrow of the table
/// (see `Table::for_each_live`): only for a body that adds, closes and removes no client.
pub fn for_each_client(f: impl FnMut(NonNull<client>) -> ControlFlow<()>) {
    with_state(|s| s.clients.for_each_live(f));
}

/// Add a session to the table and to the name index.
///
/// # Safety
/// `s` points to a `session` that is initialized before any `with` or `with_mut` on this ID, and
/// stays valid until `remove_session(id)` returns.
pub unsafe fn insert_session(id: SessionId, name: &str, s: NonNull<session>) {
    with_state(|st| {
        // SAFETY: the caller keeps the promise of this function.
        unsafe { st.sessions.insert(id, s) };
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

/// Change the name of a live session in the name index. Change the name of a session only through
/// this function, or the name index goes stale.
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
/// current session or the next one. A loop body that renames a session may skip or repeat
/// sessions, because the cursor keeps the last name.
pub fn all_sessions() -> impl Iterator<Item = NonNull<session>> {
    let mut cur: Option<Rc<str>> = None;
    std::iter::from_fn(move || {
        let (name, p) = with_state(|s| s.next_session(cur.as_deref()))?;
        cur = Some(name);
        Some(p)
    })
}

/// True if `s` is a live session. One pass over the table in one borrow, in ID order. It compares
/// pointers and never reads `*s`: the memory can be freed already.
pub fn session_is_live(s: *const session) -> bool {
    with_state(|st| st.sessions.contains_live(s))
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

    fn insert_fake<K: Ord + Copy, T>(t: &Table<K, T>, id: K, p: NonNull<T>) {
        // SAFETY: a test that uses this never dereferences the pointer: it calls no `with` or
        // `with_mut` on the table.
        unsafe { t.insert(id, p) };
    }

    fn insert_fake_session(id: SessionId, name: &str, p: NonNull<session>) {
        // SAFETY: a test that uses this never dereferences the pointer.
        unsafe { insert_session(id, name, p) };
    }

    fn insert_ref(t: &Table<WindowId, u32>, id: WindowId, v: &mut u32) {
        // SAFETY: the test declares `v` before `t` and does not touch `v` while `t` is used, so
        // the pointer stays valid and no other reference to `v` exists.
        unsafe { t.insert(id, NonNull::from(v)) };
    }

    fn live_keys(t: &Table<WindowId, u32>) -> Vec<u32> {
        walk(t, |_| ())
    }

    /// Walk `t` and run `body` on each key before the next step.
    fn walk(t: &Table<WindowId, u32>, mut body: impl FnMut(u32)) -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = None;
        while let Some((k, _)) = t.next_live(cur) {
            out.push(k.0);
            body(k.0);
            cur = Some(k);
        }
        out
    }

    #[test]
    fn for_each_live_skips_closed_and_stops_on_break() {
        let t = Table::<WindowId, u32>::new();
        // Distinct fake addresses, never dereferenced, as `session_at` does.
        let ps = [1, 2, 3].map(|k| NonNull::new((k * 0x100) as *mut u32).unwrap());
        for (k, p) in [1, 2, 3].into_iter().zip(ps) {
            insert_fake(&t, WindowId(k), p);
        }
        t.close(WindowId(2));
        let mut seen = Vec::new();
        t.for_each_live(|p| {
            seen.push(p);
            ControlFlow::Continue(())
        });
        assert_eq!(seen, [ps[0], ps[2]]);
        seen.clear();
        t.for_each_live(|p| {
            seen.push(p);
            ControlFlow::Break(())
        });
        assert_eq!(seen, [ps[0]]);
    }

    #[test]
    #[should_panic(expected = "already borrowed")]
    fn for_each_live_panics_on_remove_in_body() {
        let t = Table::<WindowId, u32>::new();
        insert_fake(&t, WindowId(1), ptr());
        t.for_each_live(|_| {
            t.remove(WindowId(1));
            ControlFlow::Continue(())
        });
    }

    #[test]
    fn walk_survives_insert_before_current() {
        let t = Table::<WindowId, u32>::new();
        for k in [2, 4, 6] {
            insert_fake(&t, WindowId(k), ptr());
        }
        // The insert moves the current entry to a higher index: the step must not repeat it.
        let out = walk(&t, |k| {
            if k == 4 {
                insert_fake(&t, WindowId(1), ptr());
            }
        });
        assert_eq!(out, [2, 4, 6]);
    }

    #[test]
    fn walk_survives_removal_before_current() {
        let t = Table::<WindowId, u32>::new();
        for k in [1, 2, 3, 4] {
            insert_fake(&t, WindowId(k), ptr());
        }
        // The removal moves the next entry to the index of the current one: it must not be
        // skipped.
        let out = walk(&t, |k| {
            if k == 3 {
                t.close(WindowId(1));
                t.remove(WindowId(1));
            }
        });
        assert_eq!(out, [1, 2, 3, 4]);
    }

    #[test]
    fn find_gives_live_only_get_gives_closed() {
        let t = Table::<WindowId, u32>::new();
        let p = ptr();
        insert_fake(&t, WindowId(1), p);
        assert_eq!(t.find(WindowId(1)), Some(p));
        t.close(WindowId(1));
        assert_eq!(t.find(WindowId(1)), None);
        assert_eq!(t.get(WindowId(1)), Some(p));
    }

    #[test]
    fn remove_ends_entry() {
        let t = Table::<WindowId, u32>::new();
        let p = ptr();
        insert_fake(&t, WindowId(1), p);
        t.close(WindowId(1));
        assert_eq!(t.remove(WindowId(1)), Some(p));
        assert_eq!(t.get(WindowId(1)), None);
    }

    #[test]
    fn iter_live_key_order_without_closed() {
        let t = Table::<WindowId, u32>::new();
        for k in [3, 1, 2] {
            insert_fake(&t, WindowId(k), ptr());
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
            insert_fake(&t, WindowId(k), ptr());
        }
        let out = walk(&t, |k| {
            if k == 2 {
                for g in [2, 3] {
                    t.close(WindowId(g));
                    t.remove(WindowId(g));
                }
            }
        });
        assert_eq!(out, [1, 2, 4, 5]);
    }

    // `insert` checks this with `debug_assert!`.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "ID inserted twice")]
    fn insert_twice_panics() {
        let t = Table::<WindowId, u32>::new();
        insert_fake(&t, WindowId(1), ptr());
        insert_fake(&t, WindowId(1), ptr());
    }

    #[test]
    fn with_mut_none_after_close() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        assert_eq!(
            t.with_mut(WindowId(1), |x| {
                *x += 1;
                *x
            }),
            Some(8)
        );
        assert_eq!(t.with(WindowId(1), |x| *x), Some(8));
        t.close(WindowId(1));
        assert_eq!(t.with_mut(WindowId(1), |x| *x), None);
        assert_eq!(t.with(WindowId(1), |x| *x), None);
        assert_eq!(t.with(WindowId(2), |x| *x), None);
    }

    #[test]
    fn nested_with_ok() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        let r = t.with(WindowId(1), |a| t.with(WindowId(1), |b| *a + *b));
        assert_eq!(r, Some(Some(14)));
        // The guard restored the counter: a mutable borrow works now.
        assert_eq!(t.with_mut(WindowId(1), |x| *x), Some(7));
    }

    #[test]
    #[should_panic(expected = "with_mut: table already borrowed")]
    fn nested_with_mut_panics() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        t.with_mut(WindowId(1), |_| t.with_mut(WindowId(1), |_| ()));
    }

    #[test]
    #[should_panic(expected = "with: table borrowed by with_mut")]
    fn with_inside_with_mut_panics() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        t.with_mut(WindowId(1), |_| t.with(WindowId(1), |_| ()));
    }

    #[test]
    #[should_panic(expected = "close: a with or with_mut is active")]
    fn close_inside_with_mut_panics() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        t.with_mut(WindowId(1), |_| t.close(WindowId(1)));
    }

    #[test]
    fn guard_restores_counter_after_panic() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            t.with_mut(WindowId(1), |_| panic!("in f"))
        }));
        assert!(r.is_err());
        assert_eq!(t.with_mut(WindowId(1), |x| *x), Some(7));
    }

    #[test]
    #[should_panic(expected = "with_mut: table already borrowed")]
    fn with_mut_inside_with_panics() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        t.with(WindowId(1), |_| t.with_mut(WindowId(1), |_| ()));
    }

    #[test]
    #[should_panic(expected = "with: table borrowed by with_mut")]
    fn with_on_other_id_inside_with_mut_panics() {
        let (mut a, mut b) = (1u32, 2u32);
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut a);
        insert_ref(&t, WindowId(2), &mut b);
        t.with_mut(WindowId(1), |_| t.with(WindowId(2), |_| ()));
    }

    #[test]
    #[should_panic(expected = "close: a with or with_mut is active")]
    fn close_other_id_inside_with_mut_panics() {
        let (mut a, mut b) = (1u32, 2u32);
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut a);
        insert_ref(&t, WindowId(2), &mut b);
        t.with_mut(WindowId(1), |_| t.close(WindowId(2)));
    }

    #[test]
    #[should_panic(expected = "remove: a with or with_mut is active")]
    fn remove_inside_with_panics() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        t.with(WindowId(1), |_| t.remove(WindowId(1)));
    }

    #[test]
    #[should_panic(expected = "with_mut: table already borrowed")]
    fn nested_call_on_missing_id_panics() {
        let mut v = 7u32;
        let t = Table::<WindowId, u32>::new();
        insert_ref(&t, WindowId(1), &mut v);
        t.with_mut(WindowId(1), |_| t.with_mut(WindowId(9), |_| ()));
    }

    #[test]
    fn pane_table_is_separate_from_windows() {
        let s = ServerState::new();
        let w = NonNull::<window>::dangling();
        let wp = NonNull::<window_pane>::dangling();
        insert_fake(&s.windows, WindowId(1), w);
        insert_fake(&s.panes, PaneId(1), wp);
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
                insert_fake(&s.windows, WindowId(k as u32), at(k));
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
            insert_fake_session(SessionId(id), name, session_at(id));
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
        insert_fake_session(SessionId(4), "b", session_at(4));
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

    #[test]
    fn session_is_live_by_pointer() {
        insert_fake_session(SessionId(1), "a", session_at(1));
        insert_fake_session(SessionId(2), "b", session_at(2));
        assert!(session_is_live(session_at(1).as_ptr()));
        assert!(session_is_live(session_at(2).as_ptr()));
        close_session(SessionId(1), "a");
        assert!(!session_is_live(session_at(1).as_ptr()));
        assert!(session_is_live(session_at(2).as_ptr()));
        remove_session(SessionId(1));
        assert!(!session_is_live(session_at(1).as_ptr()));
        // A pointer that was never inserted.
        assert!(!session_is_live(session_at(9).as_ptr()));
        close_session(SessionId(2), "b");
        remove_session(SessionId(2));
        assert!(!session_is_live(session_at(2).as_ptr()));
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
            insert_fake_session(SessionId(id), name, session_at(id));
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
                insert_fake(&s.clients, ClientId(id), client_at(id));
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
                insert_fake(&s.clients, ClientId(id), client_at(id));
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
