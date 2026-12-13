//! Tables of server objects, keyed by typed IDs.
//!
//! A table owns its objects: `insert` takes a `Box` and `remove` gives it back, so the caller
//! drops it at the point where C frees the object. The table keeps a raw pointer from
//! `Box::into_raw`, so the raw pointers of old code stay valid. `insert` runs where the object is
//! linked, `close` where it is unlinked and `remove` right before the free. The tests of the
//! tables keep fake pointers (`insert_raw`, `remove_raw`).
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::Cell;
use std::cell::OnceCell;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::ops::ControlFlow;
use std::os::fd::OwnedFd;
use std::ptr::NonNull;
use std::rc::Rc;

use crate::event_::{Event, Timer};
use crate::events::EventSinks;
use crate::hooks::HookMonitors;
use crate::hyperlinks_::HyperlinkStore;
#[cfg(feature = "sixel")]
use crate::image_::ImageStore;
use crate::job_::job;
use crate::paste::PasteStore;
use crate::server_acl::{server_acl_flags, server_acl_key};
use crate::{
    client, client_flag, cmd_find_state, cmdq_item, cmdq_list, input_request, key_table, menu_data,
    mode_tree_data, options, popup_data, prompt, session, session_group, tmuxpeer, tmuxproc,
    window, window_mode_entry, window_pane, winlink,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u32);

/// The key of a global set of options in `ServerState::global_sets`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GlobalSet {
    /// The global server options.
    Server,
    /// The global session options.
    Session,
    /// The global window options (the parent of the options of a window).
    Window,
}

/// The global sets of options, each in a table of its own: a scope on one set does not stop the
/// code that reads or writes another one (a write of the global session options parses a command,
/// which reads the aliases of the global server options).
pub struct GlobalSets {
    tables: [Table<GlobalSet, options>; 3],
}

impl GlobalSets {
    pub const fn new() -> Self {
        Self {
            tables: [Table::new(), Table::new(), Table::new()],
        }
    }

    /// The table of the set of a kind.
    pub fn table(&self, kind: GlobalSet) -> &Table<GlobalSet, options> {
        &self.tables[kind as usize]
    }
}

/// Internal ID of a client, from a counter: the order of the IDs is the order the clients arrived.
/// It is 64-bit: it does not wrap in practice, so the order holds for the life of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaneId(pub u32);

/// Internal ID of a winlink, from a counter that never repeats (never shown to a user). It is
/// 64-bit: a session group makes new winlinks on every change, so 32 bits could wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WinlinkId(pub u64);

/// Internal ID of a layout cell, from a counter that never repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayoutCellId(pub u64);

/// Internal ID of a key table, from a counter that never repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyTableId(pub u32);

/// Internal ID of an event sink, from a counter that never repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventsSinkId(pub u64);

/// Internal ID of a command queue item: the slot of the item in `CmdqItems` (low 32 bits) and
/// the number of times the slot was used before (high 32 bits). The ID of an item that is gone is
/// not the ID of a later item, unless one slot is used 2^32 times in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CmdqItemId(pub u64);

impl CmdqItemId {
    fn new(index: u32, generation: u32) -> Self {
        Self(u64::from(generation) << 32 | u64::from(index))
    }

    fn index(self) -> usize {
        // The low 32 bits of the ID: the slot.
        (self.0 & u64::from(u32::MAX)) as usize
    }

    fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

/// Internal ID of a job, from a counter that never repeats. The jobs list of C has the newest job
/// first: walk the IDs in reverse for that order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub u64);

/// Internal ID of a prompt, from a counter that never repeats (never shown to a user). It is not
/// zero, so a host that is made from zero bytes holds `None` for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PromptId(pub std::num::NonZeroU64);

/// Internal ID of a pane mode, from a counter that never repeats (never shown to a user). A mode
/// that is gone has no entry, so its ID finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModeId(pub u64);

/// Internal ID of the menu of a window, from a counter that never repeats (never shown to a
/// user). A menu that is gone has no entry, so its ID finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MenuId(pub u64);

/// Internal ID of the popup of a client, from a counter that never repeats (never shown to a
/// user). A popup that is gone has no entry, so its ID finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PopupId(pub u64);

/// Internal ID of a peer (a socket to the other process), from a counter that never repeats (never
/// shown to a user). A peer that is gone has no entry, so its ID finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub u64);

/// Internal ID of an input request (a query of a pane to the terminal of a client, or a reply that
/// waits for such a query), from a counter that never repeats (never shown to a user). A request
/// that is gone has no entry, so its ID finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub u64);

/// An ID that fits in the bits of a pointer, for the argument of a libevent callback (see
/// `id_bits`).
pub trait IdBits: Copy {
    fn to_bits(self) -> u64;
    fn from_bits(bits: u64) -> Self;
}

macro_rules! impl_id_bits {
    ($($id:ident($int:ty)),*) => {$(
        impl IdBits for $id {
            fn to_bits(self) -> u64 {
                u64::from(self.0)
            }

            fn from_bits(bits: u64) -> Self {
                // The bits come from `to_bits`, so they fit.
                Self(bits as $int)
            }
        }
    )*};
}
impl_id_bits!(
    WindowId(u32),
    ClientId(u64),
    SessionId(u32),
    PaneId(u32),
    WinlinkId(u64),
    LayoutCellId(u64),
    KeyTableId(u32),
    EventsSinkId(u64),
    CmdqItemId(u64),
    JobId(u64),
    ModeId(u64),
    PopupId(u64),
    PeerId(u64)
);

// An ID of 64 bits has to fit in a pointer.
const _: () = assert!(
    usize::BITS >= 64,
    "an ID of 64 bits does not fit in a pointer"
);

/// The argument of a libevent callback that gets an object ID, not an object pointer: the ID in
/// the bits of the pointer. Nothing is allocated, so nothing is freed if the callback never runs.
/// The callback looks the object up when it runs (`id_from_bits`), so it does not touch an object
/// freed before.
pub fn id_bits<K: IdBits>(id: K) -> *mut std::ffi::c_void {
    std::ptr::without_provenance_mut(id.to_bits() as usize)
}

/// The ID in an argument made by [`id_bits`].
pub fn id_from_bits<K: IdBits>(arg: *mut std::ffi::c_void) -> K {
    K::from_bits(arg.addr() as u64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    Live,
    Closed,
}

/// Objects by ID, in ID order. No method calls other code while the `RefCell` is borrowed.
///
/// Every build counts the active `with` and `with_mut` scopes of a table and panics on a nested
/// call that would give two references to one object, and on `close`, `remove`, `add_ref` and
/// `remove_ref` inside a scope of any table (see `assert_no_scope`). `find`, `get` and the cursors
/// are not checked. Code inside `f` that reaches the object through a raw pointer is not seen
/// either: that is the duty of the caller (see `with` and `with_mut`).
///
/// The entry of an object has its reference count. The count and the action at the last reference
/// are for the kinds that need them (sessions, windows and panes): the table only counts.
pub struct Table<K, T> {
    /// Entries sorted by key. IDs come from counters that only go up, so `insert` adds at the
    /// end. For the tens of objects of a server a sorted `Vec` is faster than a tree, also for
    /// the cursor step that `tty_write` does for each drawn cell.
    entries: RefCell<Vec<Entry<K, T>>>,
    /// -1 while a `with_mut` is active, else the number of active `with`.
    borrows: Cell<isize>,
}

struct Entry<K, T> {
    id: K,
    ptr: NonNull<T>,
    life: Life,
    /// True if `ptr` comes from `Box::into_raw` in `insert`: only then `remove` may rebuild the
    /// `Box`.
    owned: bool,
    /// The references to the object, for a live and for a closed entry.
    refs: u32,
}

thread_local! {
    /// The number of active `with` and `with_mut` scopes of all tables.
    static SCOPES: Cell<u32> = const { Cell::new(0) };
}

/// Panic if a `with` or `with_mut` scope of any table is active. `what` names the caller. Code
/// that can fire an event, drop a `Held` or end an entry calls it first: inside a scope that code
/// would reach an object that the scope borrows, or run a hook that does. The panic comes at the
/// entry of that code, not deep inside it.
pub fn assert_no_scope(what: &str) {
    assert!(SCOPES.get() == 0, "{what}: a with or with_mut is active");
}

/// The index of `id` in the sorted entries, or the index where it goes.
fn position<K: Ord, T>(entries: &[Entry<K, T>], id: &K) -> Result<usize, usize> {
    entries.binary_search_by(|e| e.id.cmp(id))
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
        SCOPES.set(SCOPES.get() - 1);
    }
}

/// Start a `with` or `with_mut` scope on a borrow counter (-1 while a `with_mut` is active, else
/// the number of active `with`). Panic on a nested call that would give two references to one
/// object. The guard ends the scope on drop.
fn scope_guard(borrows: &Cell<isize>, mutable: bool) -> BorrowGuard<'_> {
    let n = borrows.get();
    if mutable {
        assert_eq!(n, 0, "with_mut: table already borrowed");
    } else {
        assert!(n >= 0, "with: table borrowed by with_mut");
    }
    let delta = if mutable { -1 } else { 1 };
    borrows.set(n + delta);
    SCOPES.set(SCOPES.get() + 1);
    BorrowGuard { borrows, delta }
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
        scope_guard(&self.borrows, mutable)
    }

    /// Add a live entry that owns the object, with `refs` references. The pointer that old code
    /// uses is the one given back: it stays valid until `remove(id)` returns the `Box`.
    pub fn insert(&self, id: K, object: Box<T>, refs: u32) -> NonNull<T> {
        let ptr = NonNull::from(Box::leak(object));
        self.add_entry(id, ptr, true, refs);
        ptr
    }

    /// Add a live entry for an object that the table does not own: the caller allocates and frees
    /// it (adapter for the tests, which keep structs made from zero bytes). `remove` panics
    /// on such an entry, `remove_raw` gives the pointer back.
    ///
    /// # Safety
    /// `ptr` points to a `T` that is initialized before any `with` or `with_mut` on this ID, and
    /// stays valid until `remove_raw(id)` returns.
    #[cfg(test)]
    pub unsafe fn insert_raw(&self, id: K, ptr: NonNull<T>) {
        self.add_entry(id, ptr, false, 0);
    }

    fn add_entry(&self, id: K, ptr: NonNull<T>, owned: bool, refs: u32) {
        let mut v = self.entries.borrow_mut();
        let entry = Entry {
            id,
            ptr,
            life: Life::Live,
            owned,
            refs,
        };
        let old = match position(&v, &id) {
            Ok(i) => Some(std::mem::replace(&mut v[i], entry)),
            Err(i) => {
                v.insert(i, entry);
                None
            }
        };
        debug_assert!(old.is_none(), "ID inserted twice");
    }

    /// Mark the entry closed: `find` and the iteration skip it, `get` still sees it. Every build
    /// panics while any `with` or `with_mut` of any table runs.
    pub fn close(&self, id: K) {
        assert_no_scope("close");
        let mut v = self.entries.borrow_mut();
        if let Ok(i) = position(&v, &id) {
            v[i].life = Life::Closed;
        }
    }

    /// End the entry and give the object back: the caller drops it where C frees it. The table
    /// never drops an object itself. Every build panics while any `with` or `with_mut` of any
    /// table runs, and when the entry was made by `insert_raw`.
    pub fn remove(&self, id: K) -> Option<Box<T>> {
        let (ptr, owned) = self.take_entry(id)?;
        assert!(owned, "remove: the entry was made by insert_raw");
        // SAFETY: an owned entry holds the pointer of `Box::into_raw` (see `insert`). The entry
        // is gone, so no other `Box` is made from it, and the caller gets the only owner. Old raw
        // pointers to the object dangle after the caller drops it, as after a C free.
        Some(unsafe { Box::from_raw(ptr.as_ptr()) })
    }

    /// End the entry of an object that `insert_raw` added, and give its pointer back. Every build
    /// panics while any `with` or `with_mut` of any table runs.
    #[cfg(test)]
    pub fn remove_raw(&self, id: K) -> Option<NonNull<T>> {
        self.take_entry(id).map(|(ptr, _)| ptr)
    }

    fn take_entry(&self, id: K) -> Option<(NonNull<T>, bool)> {
        assert_no_scope("remove");
        let mut v = self.entries.borrow_mut();
        position(&v, &id).ok().map(|i| {
            let e = v.remove(i);
            (e.ptr, e.owned)
        })
    }

    /// The references to the object, live or closed (`None` if the entry is gone).
    pub fn references(&self, id: K) -> Option<u32> {
        let v = self.entries.borrow();
        position(&v, &id).ok().map(|i| v[i].refs)
    }

    /// Add one reference to the entry, live or closed, and give the new count (`None` if the
    /// entry is gone). Every build panics while any `with` or `with_mut` of any table runs.
    pub fn add_ref(&self, id: K) -> Option<u32> {
        assert_no_scope("add_ref");
        let mut v = self.entries.borrow_mut();
        let i = position(&v, &id).ok()?;
        v[i].refs += 1;
        Some(v[i].refs)
    }

    /// Remove one reference from the entry, live or closed, and give the new count (`None` if
    /// the entry is gone, or has no reference: a debug build stops on that). The caller does the
    /// action of its kind when the count is 0. Every build panics while any `with` or `with_mut`
    /// of any table runs.
    pub fn remove_ref(&self, id: K) -> Option<u32> {
        assert_no_scope("remove_ref");
        let mut v = self.entries.borrow_mut();
        let i = position(&v, &id).ok()?;
        debug_assert!(v[i].refs > 0, "remove_ref: no reference to remove");
        let refs = v[i].refs.checked_sub(1)?;
        v[i].refs = refs;
        Some(refs)
    }

    /// Run `f` on the live object with this ID. The map is not borrowed while `f` runs. Every
    /// build panics on a `with_mut`, and on a `close` or `remove`, of this table (any ID) while
    /// `f` runs. While `f` runs, no code may write this object through a raw pointer: that is
    /// the duty of the caller, no check sees it.
    pub fn with<R>(&self, id: K, f: impl FnOnce(&T) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = self.borrow_guard(false);
        let p = self.find(id)?;
        // SAFETY: the entry is live, so the object is valid until `remove` (the table owns it, or
        // `insert_raw` promised it). The guard rejects a `with_mut` of this table while this
        // shared borrow lives, so safe code cannot make a mutable reference to it. A write
        // through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_ref() }))
    }

    /// Run `f` on the live object with this ID, with a mutable reference. The map is not borrowed
    /// while `f` runs. Every build panics on a `with` or `with_mut` of this table (any ID) while
    /// `f` runs, and on a `close` or `remove` of it. While `f` runs, no code may read or write
    /// this object through a raw pointer: that is the duty of the caller, no check sees it.
    /// `find`, `get` and the cursors are not checked.
    pub fn with_mut<R>(&self, id: K, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = self.borrow_guard(true);
        let mut p = self.find(id)?;
        // SAFETY: the entry is live, so the object is valid until `remove` (the table owns it, or
        // `insert_raw` promised it). The guard rejects any `with` or `with_mut` of this table while
        // this borrow lives, so safe code cannot make a second reference to it. A read or write
        // through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_mut() }))
    }

    /// Like `with`, but also for a closed entry (code that holds a reference to a destroyed
    /// object, or that works on one while it is destroyed).
    pub fn with_any<R>(&self, id: K, f: impl FnOnce(&T) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = self.borrow_guard(false);
        let p = self.get(id)?;
        // SAFETY: the entry exists, so the object is valid until `remove` (the table owns it, or
        // `insert_raw` promised it). The guard rejects a `with_mut` of this table while this
        // shared borrow lives, so safe code cannot make a mutable reference to it. A write
        // through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_ref() }))
    }

    /// Like `with_mut`, but also for a closed entry (see `with_any`).
    pub fn with_mut_any<R>(&self, id: K, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = self.borrow_guard(true);
        let mut p = self.get(id)?;
        // SAFETY: the entry exists, so the object is valid until `remove` (the table owns it, or
        // `insert_raw` promised it). The guard rejects any `with` or `with_mut` of this table while
        // this borrow lives, so safe code cannot make a second reference to it. A read or write
        // through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_mut() }))
    }

    /// The live entry with this ID.
    pub fn find(&self, id: K) -> Option<NonNull<T>> {
        let v = self.entries.borrow();
        match position(&v, &id) {
            Ok(i) if v[i].life == Life::Live => Some(v[i].ptr),
            _ => None,
        }
    }

    /// The entry with this ID, live or closed.
    pub fn get(&self, id: K) -> Option<NonNull<T>> {
        let v = self.entries.borrow();
        position(&v, &id).ok().map(|i| v[i].ptr)
    }

    /// The first live entry with a key greater than `after` (the first live entry for `None`).
    pub fn next_live(&self, after: Option<K>) -> Option<(K, NonNull<T>)> {
        let v = self.entries.borrow();
        let start = after.map_or(0, |k| v.partition_point(|e| e.id <= k));
        v[start..]
            .iter()
            .find(|e| e.life == Life::Live)
            .map(|e| (e.id, e.ptr))
    }

    /// Run `f` on each live entry in key order, under one shared borrow of the table, until `f`
    /// breaks. For a hot loop whose body adds, closes and removes nothing in this table, as C's
    /// plain `TAILQ_FOREACH` loops: if the body does, the `RefCell` panics. Other loops use a
    /// cursor (`all_clients` and the like).
    pub fn for_each_live(&self, mut f: impl FnMut(NonNull<T>) -> ControlFlow<()>) {
        for e in self.entries.borrow().iter() {
            if e.life == Life::Live && f(e.ptr).is_break() {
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
            .filter(|e| e.life == Life::Live)
            .count()
    }

    /// True if `p` is the pointer of a live entry. It compares pointers and never reads `*p`.
    pub fn contains_live(&self, p: *const T) -> bool {
        self.entries
            .borrow()
            .iter()
            .any(|e| e.life == Life::Live && std::ptr::eq(e.ptr.as_ptr(), p))
    }
}

/// The command queue items by ID. It is a slab, not a `Table`: a queue holds all the commands of
/// a file (tens of thousands) and takes them from the front, and a sorted `Vec` moves all later
/// entries at each remove of the first one. A slot is found by its index in O(1), as C finds the
/// item by its pointer.
///
/// The item is in a `Box` that the slab owns until `remove`, so the raw pointers of old code stay
/// valid as long as the item is in the slab (as C). The scope rules of `Table` apply: every build
/// panics on a nested `with_mut`, on `with` during `with_mut`, and on `remove` inside a scope.
pub struct CmdqItems {
    slots: RefCell<Vec<CmdqSlot>>,
    /// The slots with no item, the last one freed on top.
    free: RefCell<Vec<u32>>,
    /// -1 while a `with_mut` is active, else the number of active `with`.
    borrows: Cell<isize>,
}

struct CmdqSlot {
    generation: u32,
    item: Option<NonNull<cmdq_item>>,
}

impl CmdqItems {
    pub const fn new() -> Self {
        Self {
            slots: RefCell::new(Vec::new()),
            free: RefCell::new(Vec::new()),
            borrows: Cell::new(0),
        }
    }

    /// Take a slot and give the ID of the item that goes in it. `insert` puts the item there.
    pub fn reserve(&self) -> CmdqItemId {
        let mut slots = self.slots.borrow_mut();
        if let Some(index) = self.free.borrow_mut().pop() {
            return CmdqItemId::new(index, slots[index as usize].generation);
        }
        // A queue never holds 2^32 items, and the C item is as big as the one here.
        let index = slots.len() as u32;
        slots.push(CmdqSlot {
            generation: 0,
            item: None,
        });
        CmdqItemId::new(index, 0)
    }

    /// Put the item in the slot that `reserve` gave. The pointer that old code uses is the one
    /// given back: it stays valid until `remove(id)` returns the `Box`.
    pub fn insert(&self, id: CmdqItemId, item: Box<cmdq_item>) -> NonNull<cmdq_item> {
        let ptr = NonNull::from(Box::leak(item));
        let mut slots = self.slots.borrow_mut();
        match slots.get_mut(id.index()) {
            Some(slot) if slot.generation == id.generation() && slot.item.is_none() => {
                slot.item = Some(ptr);
            }
            _ => debug_assert!(false, "insert: the slot is not reserved"),
        }
        ptr
    }

    /// End the item and give it back: the caller drops it where C frees it. Every build panics
    /// while any `with` or `with_mut` of any table runs.
    pub fn remove(&self, id: CmdqItemId) -> Option<Box<cmdq_item>> {
        assert_no_scope("remove");
        let mut slots = self.slots.borrow_mut();
        let slot = slots.get_mut(id.index())?;
        if slot.generation != id.generation() {
            return None;
        }
        let ptr = slot.item.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.borrow_mut().push(id.index() as u32);
        // SAFETY: the pointer comes from `Box::leak` in `insert`. The slot is empty now, so no
        // other `Box` is made from it, and the caller gets the only owner. Old raw pointers to
        // the item dangle after the caller drops it, as after a C free.
        Some(unsafe { Box::from_raw(ptr.as_ptr()) })
    }

    /// The pointer of the item with this ID, if it is in the slab.
    pub fn find(&self, id: CmdqItemId) -> Option<NonNull<cmdq_item>> {
        let slots = self.slots.borrow();
        let slot = slots.get(id.index())?;
        if slot.generation == id.generation() {
            slot.item
        } else {
            None
        }
    }

    /// Run `f` on the item with this ID. The slab is not borrowed while `f` runs. Every build
    /// panics on a `with_mut` of the slab (any ID) while `f` runs, and on a `remove`.
    pub fn with<R>(&self, id: CmdqItemId, f: impl FnOnce(&cmdq_item) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = scope_guard(&self.borrows, false);
        let p = self.find(id)?;
        // SAFETY: the item is in the slab, so it is valid until `remove`. The guard rejects a
        // `with_mut` while this shared borrow lives, so safe code cannot make a mutable
        // reference to it. A write through a raw pointer while `f` runs is the caller duty.
        Some(f(unsafe { p.as_ref() }))
    }

    /// Run `f` on the item with this ID, with a mutable reference. Every build panics on a `with`
    /// or `with_mut` of the slab (any ID) while `f` runs, and on a `remove`. While `f` runs, no
    /// code may read or write the item through a raw pointer: that is the duty of the caller.
    pub fn with_mut<R>(&self, id: CmdqItemId, f: impl FnOnce(&mut cmdq_item) -> R) -> Option<R> {
        // The guard comes first: a nested call panics whatever the data is.
        let _guard = scope_guard(&self.borrows, true);
        let mut p = self.find(id)?;
        // SAFETY: the item is in the slab, so it is valid until `remove`. The guard rejects any
        // `with` or `with_mut` while this borrow lives, so safe code cannot make a second
        // reference to it. A read or write through a raw pointer while `f` runs is the caller
        // duty.
        Some(f(unsafe { p.as_mut() }))
    }
}

/// An ID of a kind that has a reference count in its table entry. The functions of a kind do the
/// action at the last reference (a session is freed later, a window is destroyed now, a pane is
/// freed now) and write the log line of the kind.
pub trait Counted: Copy {
    /// Add one reference. `from` is the name of the caller for the log.
    fn add_ref(self, from: &'static str);
    /// Remove one reference and do the action of the kind at the last one.
    fn remove_ref(self, from: &'static str);
}

/// One reference to an object, held by its ID. `new` adds the reference and the drop removes
/// it, so the reference goes when the owner goes. The drop can destroy a window and fire its
/// event, so it must not run inside a `with` or `with_mut` scope: every build panics there.
/// Fields of a struct drop in the order they are declared, and the drop order is behaviour.
pub struct Held<K: Counted> {
    id: K,
    /// The name of the caller for the log line of the remove.
    drop_from: &'static str,
}

impl<K: Counted> Held<K> {
    /// Add a reference to the object (live or closed). `from` is the name of the caller for the
    /// log, for the add and for the remove.
    pub fn new(id: K, from: &'static str) -> Self {
        Self::with_drop_from(id, from, from)
    }

    /// Like `new`, but the log line of the remove has the name `drop_from`: the code that adds
    /// the reference and the code that drops it are two places.
    pub fn with_drop_from(id: K, from: &'static str, drop_from: &'static str) -> Self {
        assert_no_scope("Held::new");
        id.add_ref(from);
        Self { id, drop_from }
    }

    pub fn id(&self) -> K {
        self.id
    }

    /// Remove the reference now, with `from` as the name of the caller for the log line of the
    /// remove (in place of the name that `with_drop_from` gave). It is the same as a drop, so it
    /// can destroy a window and fire its event: not inside a `with` or `with_mut` scope.
    pub fn release(mut self, from: &'static str) {
        self.drop_from = from;
    }
}

impl<K: Counted> Drop for Held<K> {
    fn drop(&mut self) {
        // A scope that panicked is being unwound: the panic is the failure, not this drop.
        if std::thread::panicking() {
            return;
        }
        assert_no_scope("Held::drop");
        self.id.remove_ref(self.drop_from);
    }
}

/// An ordered list of IDs that a walk reads again at each step: the owner of the list says what
/// is in it now.
pub trait IdList {
    type Id: Copy + PartialEq;

    /// The first entry.
    fn first(&self) -> Option<Self::Id>;
    /// The entry after `id` (`None` if `id` is the last entry or is not in the list).
    fn after(&self, id: Self::Id) -> Option<Self::Id>;
    fn contains(&self, id: Self::Id) -> bool;

    /// The next step of a walk that is at `cur`, with `next` read before the body ran: the entry
    /// to give now and the entry after it. `next` if it is still in the list, else the entry after
    /// `cur` if `cur` is still in the list, else `None`. A list can answer in one read.
    fn advance(&self, cur: Self::Id, next: Self::Id) -> Option<(Self::Id, Option<Self::Id>)> {
        let n = if self.contains(next) {
            next
        } else if self.contains(cur) {
            self.after(cur)?
        } else {
            return None;
        };
        Some((n, self.after(n)))
    }
}

enum WalkState<I> {
    Start,
    /// `next` is the entry that followed `cur` before the body of the loop ran.
    At {
        cur: I,
        next: Option<I>,
    },
    Done,
}

/// A walk over an `IdList` that keeps the rules of the C loops over a list or a tree
/// (`TAILQ_FOREACH`, `RB_FOREACH`): the entry after the current one is read before the body of
/// the loop runs, so the body can remove the current entry. A body that adds an entry after the
/// current one does not see it in this walk. If the body removed the entry that was read as the
/// next one (C reads freed memory there), the walk goes on after the current entry if that is
/// still in the list, else it ends. A walk allocates nothing.
pub struct IdWalk<L: IdList> {
    list: L,
    state: WalkState<L::Id>,
}

impl<L: IdList> IdWalk<L> {
    pub fn new(list: L) -> Self {
        Self {
            list,
            state: WalkState::Start,
        }
    }

    /// A walk that has given `cur` and has `next` as the entry after it (as `IdWalk` has them
    /// before the body of a loop runs).
    pub fn resume(list: L, cur: L::Id, next: Option<L::Id>) -> Self {
        Self {
            list,
            state: WalkState::At { cur, next },
        }
    }
}

impl<L: IdList> Iterator for IdWalk<L> {
    type Item = L::Id;

    fn next(&mut self) -> Option<L::Id> {
        let step = match self.state {
            WalkState::Start => self.list.first().map(|cur| (cur, self.list.after(cur))),
            WalkState::At { cur, next } => next.and_then(|next| self.list.advance(cur, next)),
            WalkState::Done => None,
        };
        let Some((cur, next)) = step else {
            self.state = WalkState::Done;
            return None;
        };
        self.state = WalkState::At { cur, next };
        Some(cur)
    }
}

/// The state of the server process (see `server.rs`): its process, its socket and the events that
/// belong to them. A borrow of a field lasts for one step: no code that runs while it lasts calls
/// libevent or other server code.
pub struct ServerRuntime {
    /// The process of the server (none before `server_start` makes it). `proc_start` never frees it.
    pub proc: Cell<Option<&'static tmuxproc>>,
    /// The socket that clients connect to (none if it was not made). It is the only owner of the
    /// descriptor: it closes when the socket is replaced and when the thread ends.
    pub socket: RefCell<Option<OwnedFd>>,
    /// The flags of the client that started the server, for the new socket of SIGUSR1.
    pub client_flags: Cell<client_flag>,
    /// True once the server was told to exit by a signal.
    pub exit: Cell<bool>,
    /// The timer of the hourly tidy (set once, by `server_start`).
    pub tidy: OnceCell<Timer>,
    /// The event that waits for a client to connect to the socket (none until `server_add_accept`
    /// makes it).
    pub accept: RefCell<Option<Event>>,
    /// The result of the last check of `server_update_socket`: 1 if a session was attached, 0 if
    /// not, -1 before the first check.
    pub last_attached: Cell<i32>,
}

impl ServerRuntime {
    const fn new() -> Self {
        Self {
            proc: Cell::new(None),
            socket: RefCell::new(None),
            client_flags: Cell::new(client_flag::empty()),
            exit: Cell::new(false),
            tidy: OnceCell::new(),
            accept: RefCell::new(None),
            last_attached: Cell::new(-1),
        }
    }
}

pub struct ServerState {
    /// The process, socket and timers of the server.
    pub server: ServerRuntime,
    pub windows: Table<WindowId, window>,
    pub panes: Table<PaneId, window_pane>,
    pub sessions: Table<SessionId, session>,
    /// The global sets of options: `tmux_main` makes them and `client_main` frees them (the table
    /// owns them in between; the sets of sessions and windows name them as their parent).
    pub global_sets: GlobalSets,
    /// Clients in arrival order.
    pub clients: Table<ClientId, client>,
    /// The key tables. The entry holds the references: one for the name index while the table is
    /// in it, and one for each client or command that uses it.
    pub key_tables: Table<KeyTableId, key_table>,
    /// The key tables that are not removed, by name. A `Vec<u8>` is in byte order, the order of C
    /// `strcmp`.
    pub key_table_names: RefCell<BTreeMap<Vec<u8>, KeyTableId>>,
    /// The winlinks of all the sessions. A session has its winlinks in an index of their window
    /// index, and a window has its winlinks in a list. A winlink has no reference count: the
    /// function that unlinks it frees it.
    pub winlinks: Table<WinlinkId, winlink>,
    /// The jobs (see `job_.rs`): a job stays in the table until `job_free` removes it.
    pub jobs: Table<JobId, job>,
    /// The ID of the next job. It is 64-bit, so it does not wrap in practice.
    pub next_job: Cell<u64>,
    /// The jobs of `#()` in formats (see `format.rs`). The key order is the order of the tidy: the
    /// jobs of the global tree first, then the jobs of each client in the order the clients arrived,
    /// each by tag and command. A borrow lasts for one step: no code that runs while it lasts calls
    /// other server code.
    pub format_jobs: RefCell<BTreeMap<crate::FormatJobKey, crate::format_job>>,
    /// The open prompts of the status line of a client, of a pane and of a mode. The host holds
    /// the ID; the prompt stays in the table until `prompt_free` removes it.
    pub prompts: Table<PromptId, prompt>,
    /// The ID of the next prompt (never 0). It is 64-bit, so it does not wrap in practice.
    pub next_prompt: Cell<u64>,
    /// The modes of all the panes. A pane lists the IDs of its modes (the first is the one that
    /// shows). The entry stays in the table until `window_pane_reset_mode_id` or the free of the
    /// pane removes it.
    pub modes: Table<ModeId, window_mode_entry>,
    /// The trees of the modes that list items (choose-tree and the like), by the ID of their mode.
    /// A tree is closed (not live) when its mode frees it, and stays in the table until the last
    /// reference to it goes (a menu, a prompt or a queued item that waits for it).
    pub mode_trees: Table<ModeId, mode_tree_data>,
    /// The ID of the next mode. It is 64-bit, so it does not wrap in practice.
    pub next_mode: Cell<u64>,
    /// The menus that windows show. A window holds the ID of its menu; the menu stays in the table
    /// until `menu_close` or `menu_destroy` removes it.
    pub menus: Table<MenuId, menu_data>,
    /// The ID of the next menu. It is 64-bit, so it does not wrap in practice.
    pub next_menu: Cell<u64>,
    /// The popups that clients show. The overlay of a client holds the ID of its popup; the popup
    /// stays in the table until its overlay is cleared (`popup_free_cb`) or it does not start.
    pub popups: Table<PopupId, popup_data>,
    /// The ID of the next popup. It is 64-bit, so it does not wrap in practice.
    pub next_popup: Cell<u64>,
    /// The ID of the next winlink. It is 64-bit, so it does not wrap in practice.
    pub next_winlink: Cell<u64>,
    /// The ID of the next layout cell. It is 64-bit, so it does not wrap in practice.
    pub next_layout_cell: Cell<u64>,
    /// The ID of the next session. It wraps like the other 32-bit IDs.
    pub next_session: Cell<u32>,
    /// The ID of the next window. It wraps like the C `u_int` counter.
    pub next_window: Cell<u32>,
    /// The ID of the next pane. It wraps like the C `u_int` counter.
    pub next_pane: Cell<u32>,
    /// The ID of the next key table. It wraps like the other 32-bit IDs.
    pub next_key_table: Cell<u32>,
    /// The `active_point` of the next pane that becomes active. It wraps like the C counter.
    pub next_active_point: Cell<u32>,
    /// Live sessions by name. `str` order is byte order, the order of C `strcmp`.
    session_names: RefCell<BTreeMap<Rc<str>, SessionId>>,
    /// Session groups by name, in `strcmp` order. A group is freed as soon as it is removed, and
    /// its name never changes.
    session_groups: RefCell<BTreeMap<Rc<str>, NonNull<session_group>>>,
    /// The scope counter of the session groups (see `with_session_group`).
    session_groups_borrows: Cell<isize>,
    /// The event sinks. Use `events_add_sink`, `events_remove_sink` and `events_fire`.
    pub events: EventSinks,
    /// The names of the events that have a hook sink, in the order the sinks were added. The
    /// sink of a name is added once.
    pub hook_events: RefCell<Vec<Vec<u8>>>,
    /// The hook monitors of set-hook -B (see `hooks.rs`).
    pub hook_monitors: HookMonitors,
    /// The access list of the server (see `server_acl.rs`): the key is `(is_group, id)`, so the
    /// order is users first, then groups, each by id. A borrow lasts for one step: no code that
    /// runs while it lasts calls other server code.
    pub acl: RefCell<BTreeMap<server_acl_key, server_acl_flags>>,
    /// The windows that wait for the check of their alerts, in the order they were queued. Each
    /// entry holds a reference to its window. A borrow lasts for one step: no code that runs while
    /// it lasts calls other server code.
    pub alerts: RefCell<VecDeque<Held<WindowId>>>,
    /// True while a check of the queued alerts is waiting for the loop.
    pub alerts_fired: Cell<bool>,
    /// The marked pane, as a find state (empty if no pane is marked). A state is a plain value:
    /// read it with `marked_state`, write it with `set_marked_state`. Its objects can go away, so
    /// use `server_check_marked` to know if it is still valid.
    pub marked: Cell<cmd_find_state>,
    /// The command queue items.
    pub cmdq_items: CmdqItems,
    /// The global command queue (for commands that no client runs).
    pub cmdq_global: RefCell<cmdq_list>,
    /// The command queue of each client, made when the client is made and freed when it is freed.
    /// A borrow lasts for one step: no code that runs while it lasts calls other server code.
    pub cmdq_clients: RefCell<BTreeMap<ClientId, cmdq_list>>,
    /// The number of the last command queue item that ran. It wraps like the C `u_int` counter.
    pub cmdq_number: Cell<u32>,
    /// The peers of the process: the clients of the server, or the one server peer of a client
    /// process. The ID order is the order the peers were added. A peer stays in the table until
    /// `proc_remove_peer` removes it.
    pub peers: Table<PeerId, tmuxpeer>,
    /// The ID of the next peer. It is 64-bit, so it does not wrap in practice.
    pub next_peer: Cell<u64>,
    /// The paste buffers. Use `with_paste` and `with_paste_mut`.
    paste: RefCell<PasteStore>,
    /// The hyperlinks of all screens. Use `with_hyperlinks` and `with_hyperlinks_mut`.
    hyperlinks: RefCell<HyperlinkStore>,
    /// The sixel images of all screens. Use `with_images` and `with_images_mut`.
    #[cfg(feature = "sixel")]
    images: RefCell<ImageStore>,
    /// The terminal descriptions of the clients (see `tty_term_.rs`). A description stays in the
    /// table until `tty_term_free` removes it.
    pub terms: Table<TermId, crate::tty_term>,
    /// The ID of the next terminal description. It is 64-bit, so it does not wrap in practice.
    pub next_term: Cell<u64>,
    /// The input requests (see `input.rs`). The parser that holds a request lists its ID, and so
    /// does the client that is asked, each in the order the requests were made. A request stays in
    /// the table until `input_free_request` removes it.
    pub requests: Table<RequestId, input_request>,
    /// The ID of the next input request. It is 64-bit, so it does not wrap in practice.
    pub next_request: Cell<u64>,
}

impl ServerState {
    pub const fn new() -> Self {
        Self {
            server: ServerRuntime::new(),
            windows: Table::new(),
            panes: Table::new(),
            sessions: Table::new(),
            global_sets: GlobalSets::new(),
            clients: Table::new(),
            key_tables: Table::new(),
            key_table_names: RefCell::new(BTreeMap::new()),
            next_key_table: Cell::new(0),
            next_active_point: Cell::new(0),
            winlinks: Table::new(),
            jobs: Table::new(),
            next_job: Cell::new(0),
            format_jobs: RefCell::new(BTreeMap::new()),
            prompts: Table::new(),
            next_prompt: Cell::new(1),
            modes: Table::new(),
            mode_trees: Table::new(),
            next_mode: Cell::new(0),
            menus: Table::new(),
            next_menu: Cell::new(0),
            popups: Table::new(),
            next_popup: Cell::new(0),
            next_winlink: Cell::new(0),
            next_layout_cell: Cell::new(0),
            next_session: Cell::new(0),
            next_window: Cell::new(0),
            next_pane: Cell::new(0),
            session_names: RefCell::new(BTreeMap::new()),
            session_groups: RefCell::new(BTreeMap::new()),
            session_groups_borrows: Cell::new(0),
            events: EventSinks::new(),
            hook_events: RefCell::new(Vec::new()),
            hook_monitors: HookMonitors::new(),
            acl: RefCell::new(BTreeMap::new()),
            alerts: RefCell::new(VecDeque::new()),
            alerts_fired: Cell::new(false),
            marked: Cell::new(cmd_find_state::EMPTY),
            cmdq_items: CmdqItems::new(),
            cmdq_global: RefCell::new(cmdq_list::new()),
            cmdq_clients: RefCell::new(BTreeMap::new()),
            cmdq_number: Cell::new(0),
            peers: Table::new(),
            next_peer: Cell::new(0),
            paste: RefCell::new(PasteStore::new()),
            hyperlinks: RefCell::new(HyperlinkStore::new()),
            #[cfg(feature = "sixel")]
            images: RefCell::new(ImageStore::new()),
            terms: Table::new(),
            next_term: Cell::new(0),
            requests: Table::new(),
            next_request: Cell::new(0),
        }
    }

    /// The first live session with a name greater than `after` (the first one for `None`), with
    /// its name and ID.
    fn next_session(&self, after: Option<&str>) -> Option<(Rc<str>, SessionId, NonNull<session>)> {
        use std::ops::Bound::{Excluded, Unbounded};
        let names = self.session_names.borrow();
        let lower = after.map_or(Unbounded, Excluded);
        names
            .range::<str, _>((lower, Unbounded))
            .find_map(|(name, &id)| self.sessions.find(id).map(|p| (Rc::clone(name), id, p)))
    }

    /// The first session group with a name greater than `after` (the first one for `None`), with
    /// its name. Only the tests of the group map use it.
    #[cfg(test)]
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

impl Drop for ServerState {
    /// The state goes when the thread ends, and then no table can be asked. A `Held` that dropped
    /// now would remove its reference through a table that is gone, so the queued alerts are
    /// forgotten.
    fn drop(&mut self) {
        for held in self.alerts.get_mut().drain(..) {
            std::mem::forget(held);
        }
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

/// Internal ID of a terminal description, from a counter that never repeats (never shown to a
/// user). The order of the IDs is the order of creation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TermId(pub u64);

/// Give the terminal description its ID and add it to the table. The pointer that old code uses is
/// the one given back: it stays valid until `remove_term` returns the `Box`.
pub fn insert_term(mut term: Box<crate::tty_term>) -> NonNull<crate::tty_term> {
    with_state(|st| {
        let id = TermId(st.next_term.get());
        st.next_term.set(id.0 + 1);
        term.id = id;
        st.terms.insert(id, term, 0)
    })
}

/// Take the terminal description out of the table, to drop it.
pub fn remove_term(id: TermId) -> Option<Box<crate::tty_term>> {
    with_state(|st| st.terms.remove(id))
}

/// The terminal descriptions, the newest first (the order of `show-messages -T`). The list is made
/// first, so a caller can walk it while code runs that removes a description.
pub fn all_terms_newest_first() -> Vec<NonNull<crate::tty_term>> {
    with_state(|st| {
        let mut terms = Vec::new();
        let mut after = None;
        while let Some((id, p)) = st.terms.next_live(after) {
            terms.push(p);
            after = Some(id);
        }
        terms.reverse();
        terms
    })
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

/// The IDs of the live entries of one table in key order: a cursor like `live_cursor`.
fn live_id_cursor<K: Ord + Copy, T>(
    table: impl Fn(&ServerState) -> &Table<K, T>,
) -> impl Iterator<Item = K> {
    let mut cur = None;
    std::iter::from_fn(move || {
        let (id, _) = with_state(|s| table(s).next_live(cur))?;
        cur = Some(id);
        Some(id)
    })
}

/// All live windows in window ID order (a cursor).
pub fn all_windows() -> impl Iterator<Item = NonNull<window>> {
    live_cursor(|s| &s.windows)
}

/// All live windows in window ID order, as IDs (a cursor).
pub fn all_window_ids() -> impl Iterator<Item = WindowId> {
    live_id_cursor(|s| &s.windows)
}

/// All live panes in pane ID order, as IDs (a cursor).
pub fn all_pane_ids() -> impl Iterator<Item = PaneId> {
    live_id_cursor(|s| &s.panes)
}

/// All live clients in arrival order, as IDs (a cursor).
pub fn all_client_ids() -> impl Iterator<Item = ClientId> {
    live_id_cursor(|s| &s.clients)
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

/// Add a session to the table and to the name index (under its own ID and name). The pointer that
/// old code uses is the one given back: it stays valid until `remove_session` returns the `Box`.
pub fn insert_session(s: Box<session>) -> NonNull<session> {
    let id = SessionId(s.id);
    let name: Rc<str> = (&*s.name).into();
    with_state(|st| {
        // A new session has one reference, that session_destroy removes.
        let p = st.sessions.insert(id, s, 1);
        let old = st.session_names.borrow_mut().insert(name, id);
        debug_assert!(old.is_none(), "session name inserted twice");
        p
    })
}

/// The ID that the next session gets (a read only look, for the format `next_session_id`).
pub fn peek_next_session_id() -> u32 {
    with_state(|st| st.next_session.get())
}

/// Take the ID of a new session. Each call gives the next ID.
pub fn take_next_session_id() -> u32 {
    with_state(|st| {
        let id = st.next_session.get();
        st.next_session.set(id.wrapping_add(1));
        id
    })
}

/// Take the ID of a new window. Each call gives the next ID; it wraps like the C counter.
pub fn take_next_window_id() -> u32 {
    with_state(|st| {
        let id = st.next_window.get();
        st.next_window.set(id.wrapping_add(1));
        id
    })
}

/// Take the ID of a new pane. Each call gives the next ID; it wraps like the C counter.
pub fn take_next_pane_id() -> u32 {
    with_state(|st| {
        let id = st.next_pane.get();
        st.next_pane.set(id.wrapping_add(1));
        id
    })
}

/// Take the ID of a new prompt. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_prompt_id() -> PromptId {
    with_state(|st| {
        let id = st.next_prompt.get();
        st.next_prompt.set(id + 1);
        // The counter starts at 1 and does not wrap in practice.
        PromptId(std::num::NonZeroU64::new(id).unwrap_or(std::num::NonZeroU64::MIN))
    })
}

/// Take the ID of a new mode. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_mode_id() -> ModeId {
    with_state(|st| {
        let id = st.next_mode.get();
        st.next_mode.set(id + 1);
        ModeId(id)
    })
}

/// Take the ID of a new menu. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_menu_id() -> MenuId {
    with_state(|st| {
        let id = st.next_menu.get();
        st.next_menu.set(id + 1);
        MenuId(id)
    })
}

/// Take the ID of a new popup. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_popup_id() -> PopupId {
    with_state(|st| {
        let id = st.next_popup.get();
        st.next_popup.set(id + 1);
        PopupId(id)
    })
}

/// Take the ID of a new input request. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_request_id() -> RequestId {
    with_state(|st| {
        let id = st.next_request.get();
        st.next_request.set(id + 1);
        RequestId(id)
    })
}

/// Take the ID of a new peer. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_peer_id() -> PeerId {
    with_state(|st| {
        let id = st.next_peer.get();
        st.next_peer.set(id + 1);
        PeerId(id)
    })
}

/// Take the ID of a new layout cell. Each call gives the next ID, and an ID is never used twice.
pub fn take_next_layout_cell_id() -> LayoutCellId {
    with_state(|st| {
        let id = st.next_layout_cell.get();
        st.next_layout_cell.set(id.wrapping_add(1));
        LayoutCellId(id)
    })
}

/// Take a session out of the name index and mark its entry closed. `name` is its current name.
pub fn close_session(id: SessionId, name: &str) {
    with_state(|st| {
        st.sessions.close(id);
        let old = st.session_names.borrow_mut().remove(name);
        debug_assert_eq!(old, Some(id), "closed session has another name");
    });
}

/// End the entry of a session and give the session back: the caller drops it where C frees it.
pub fn remove_session(id: SessionId) -> Option<Box<session>> {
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

/// The ID of the live session with this name.
pub fn find_session_id_by_name(name: &str) -> Option<SessionId> {
    with_state(|st| {
        let id = *st.session_names.borrow().get(name)?;
        st.sessions.find(id).map(|_| id)
    })
}

/// All live sessions in name order. A cursor like `all_windows`: it keeps the name of the last
/// session and asks for the first live name after it, so a loop body can close or remove the
/// current session or the next one. A loop body that renames a session may skip or repeat
/// sessions, because the cursor keeps the last name.
pub fn all_sessions() -> impl Iterator<Item = NonNull<session>> {
    let mut cur: Option<Rc<str>> = None;
    std::iter::from_fn(move || {
        let (name, _, p) = with_state(|s| s.next_session(cur.as_deref()))?;
        cur = Some(name);
        Some(p)
    })
}

/// All live sessions in name order, as IDs: the same cursor as `all_sessions`.
pub fn all_session_ids() -> impl Iterator<Item = SessionId> {
    let mut cur: Option<Rc<str>> = None;
    std::iter::from_fn(move || {
        let (name, id, _) = with_state(|s| s.next_session(cur.as_deref()))?;
        cur = Some(name);
        Some(id)
    })
}

/// The ID of a session (adapter for old code that has a session pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_id_of(s: *const session) -> SessionId {
    // SAFETY: the caller gives a valid session.
    SessionId(unsafe { (*s).id })
}

/// The ID of a window (adapter for old code that has a window pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn window_id_of(w: *const window) -> WindowId {
    // SAFETY: the caller gives a valid window.
    WindowId(unsafe { (*w).id })
}

/// The ID of a pane (adapter for old code that has a pane pointer).
///
/// # Safety
/// `wp` points to a live or closed pane.
pub unsafe fn pane_id_of(wp: *const window_pane) -> PaneId {
    // SAFETY: the caller gives a valid pane.
    PaneId(unsafe { (*wp).id })
}

/// The ID of a winlink (adapter for old code that has a winlink pointer).
///
/// # Safety
/// `wl` points to a live winlink.
pub unsafe fn winlink_id_of(wl: *const winlink) -> WinlinkId {
    // SAFETY: the caller gives a valid winlink.
    unsafe { (*wl).id }
}

/// The ID of a client (adapter for old code that has a client pointer).
///
/// # Safety
/// `c` points to a live or closed client.
pub unsafe fn client_id_of(c: *const client) -> ClientId {
    // SAFETY: the caller gives a valid client.
    ClientId(unsafe { (*c).id })
}

/// The pointer of a live session, or null (adapter for old code that needs a pointer). It
/// dereferences nothing.
pub fn session_ptr(id: SessionId) -> *mut session {
    with_state(|st| st.sessions.find(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// The pointer of a live or closed session, or null (adapter for old code that needs a pointer).
pub fn session_ptr_any(id: SessionId) -> *mut session {
    with_state(|st| st.sessions.get(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// The pointer of a client, or null if its entry is gone (adapter for old code that needs a
/// pointer). It dereferences nothing. A client entry lives until the client is freed.
pub fn client_ptr_any(id: ClientId) -> *mut client {
    with_state(|st| st.clients.get(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// Run `f` on a client in the table, live or closed. It gives none if the client is gone (C reads
/// a client that is closed but not freed). The scope of the table lasts for `f` only: `f` calls no
/// server code.
pub fn with_client<R>(c: ClientId, f: impl FnOnce(&client) -> R) -> Option<R> {
    with_state(|st| st.clients.with_any(c, f))
}

/// The window that a client shows: the current window of its session.
pub fn client_window(c: ClientId) -> Option<WindowId> {
    let session = with_client(c, client_session_id)??;
    crate::winlink_window(crate::session_curw(session)?)
}

/// The mirror of a session pointer: its ID plus 1, or none for null.
///
/// # Safety
/// `s` is null or points to a live or closed session.
unsafe fn session_mirror(s: *const session) -> Option<std::num::NonZeroU64> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the caller gives null or a valid session, and `s` is not null here.
    std::num::NonZeroU64::new(u64::from(unsafe { (*s).id }) + 1)
}

/// The session of a client, from the ID that `client_store_session` keeps with the pointer (the
/// ID plus 1). Safe: it reads no pointer.
pub fn client_session_id(c: &client) -> Option<SessionId> {
    c.session_id.map(|n| SessionId((n.get() - 1) as u32))
}

/// The last session of a client, from the ID that `client_save_last_session` keeps with the
/// pointer (the ID plus 1). Safe: it reads no pointer. The session can be gone already.
pub fn client_last_session_id(c: &client) -> Option<SessionId> {
    c.last_session_id.map(|n| SessionId((n.get() - 1) as u32))
}

/// The name of a client as bytes, or none for a client with no name or that is not in the table.
pub fn client_name_opt(c: ClientId) -> Option<Vec<u8>> {
    with_state(|st| {
        st.clients.with_any(c, |c| {
            if c.name.is_null() {
                None
            } else {
                // SAFETY: the name of a client is a C string that server_client.rs makes when it
                // makes the client and frees when it frees the client. The entry is in the table,
                // so the client is not freed, and nothing writes the name while this runs.
                Some(
                    unsafe { std::ffi::CStr::from_ptr(c.name.cast()) }
                        .to_bytes()
                        .to_vec(),
                )
            }
        })
    })
    .flatten()
}

/// The name of a client as bytes: "(null)" for a client with no name or that is not in the table,
/// as `%s` of C prints a null pointer (adapter for the code that reads the name through the ID).
pub fn client_name_bytes(c: ClientId) -> Vec<u8> {
    client_name_opt(c).unwrap_or_else(|| b"(null)".to_vec())
}

/// The flags and the session of a client, or none if the client is not in the table.
pub fn client_flags_and_session(c: ClientId) -> Option<(crate::client_flag, Option<SessionId>)> {
    with_state(|st| st.clients.with_any(c, |c| (c.flags, client_session_id(c))))
}

/// Set the session of a client and the mirror of its ID (the only writer of `session`).
///
/// # Safety
/// `c` points to a live client. `s` is null or points to a live session.
pub unsafe fn client_store_session(c: *mut client, s: *mut session) {
    // SAFETY: the caller gives a valid client and session.
    unsafe {
        (*c).session = s;
        (*c).session_id = session_mirror(s);
    }
}

/// Take the session and the last session away from a client, with their mirror IDs (a client that
/// is in the table or closed; one that is gone is not changed).
pub fn client_clear_session_id(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.session = std::ptr::null_mut();
            c.session_id = None;
            c.last_session = std::ptr::null_mut();
            c.last_session_id = None;
        })
    });
}

/// Make the last session of a client its current session (the writer of `last_session`).
///
/// # Safety
/// `c` points to a live client.
pub unsafe fn client_save_last_session(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    unsafe {
        (*c).last_session = (*c).session;
        (*c).last_session_id = (*c).session_id;
    }
}

/// Make the last session of a client its current session, for a client in the table (the writer of
/// `last_session`, for code that has the ID).
pub fn client_save_last_session_id(c: ClientId) {
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.last_session = c.session;
            c.last_session_id = c.session_id;
        })
    });
}

/// Clear the last session of a client (the writer of `last_session`).
///
/// # Safety
/// `c` points to a live client.
pub unsafe fn client_clear_last_session(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    unsafe {
        (*c).last_session = std::ptr::null_mut();
        (*c).last_session_id = None;
    }
}

/// Check that the pointers of the server graph agree with their IDs (debug builds only; the
/// server loop calls this once for each pass). A client has the session pointer of its mirror ID,
/// and a null pointer has no mirror ID. The last session can be freed: C leaves it as it is, so
/// it is checked only if the session is still in a table, and it is never dereferenced.
#[cfg(debug_assertions)]
pub fn graph_check() {
    for c in all_clients().map(NonNull::as_ptr) {
        // SAFETY: `all_clients` gives live clients only.
        let (id, session, last_id, last) = unsafe {
            (
                (*c).id,
                (*c).session,
                (*c).last_session_id,
                (*c).last_session,
            )
        };
        // SAFETY: as above.
        let session_id = unsafe { (*c).session_id };
        match session_id {
            None => assert!(session.is_null(), "client {id}: session has no ID"),
            Some(m) => {
                let sid = SessionId((m.get() - 1) as u32);
                assert!(
                    std::ptr::eq(session_ptr_any(sid), session),
                    "client {id}: session is not session ${}",
                    sid.0
                );
            }
        }
        match last_id {
            None => assert!(last.is_null(), "client {id}: last session has no ID"),
            Some(m) => {
                let sid = SessionId((m.get() - 1) as u32);
                let found = session_ptr_any(sid);
                assert!(
                    found.is_null() || std::ptr::eq(found, last),
                    "client {id}: last session is not session ${}",
                    sid.0
                );
            }
        }
    }
    for wl in live_cursor(|s| &s.winlinks).map(NonNull::as_ptr) {
        // SAFETY: `live_cursor` gives winlinks that are in the table.
        let (id, session, session_id, window, window_ref) = unsafe {
            (
                (*wl).id,
                (*wl).session,
                (*wl).session_id,
                (*wl).window,
                (*wl).window_ref.as_ref().map(Held::id),
            )
        };
        match session_id {
            None => assert!(session.is_null(), "winlink {}: session has no ID", id.0),
            Some(sid) => assert!(
                std::ptr::eq(session_ptr_any(sid), session),
                "winlink {}: session is not session ${}",
                id.0,
                sid.0
            ),
        }
        match window_ref {
            None => assert!(
                window.is_null(),
                "winlink {}: window has no reference",
                id.0
            ),
            Some(wid) => assert!(
                std::ptr::eq(window_ptr_any(wid), window),
                "winlink {}: window is not window @{}",
                id.0,
                wid.0
            ),
        }
    }
    for w in all_windows().map(NonNull::as_ptr) {
        // SAFETY: `all_windows` gives live windows only. The lists are only read.
        let (id, lists) = unsafe { ((*w).id, [&(*w).panes, &(*w).z_index, &(*w).last_panes]) };
        // SAFETY: as above.
        let links = unsafe {
            [
                ("active", (*w).active_id, (*w).active),
                ("modal", (*w).modal_id, (*w).modal),
            ]
        };
        for (name, pane_id, ptr) in links {
            match pane_id {
                None => assert!(ptr.is_null(), "window @{id}: {name} pane has no ID"),
                Some(pid) => assert!(
                    std::ptr::eq(pane_ptr_any(pid), ptr),
                    "window @{id}: {name} pane is not pane %{}",
                    pid.0
                ),
            }
        }
        for item in lists.into_iter().flatten() {
            assert!(
                std::ptr::eq(pane_ptr_any(item.id), item.ptr.as_ptr()),
                "window @{id}: pane list item %{} is not the table pointer of its ID",
                item.id.0
            );
        }
        // SAFETY: as above. The tree is only read.
        unsafe { (*w).layout.check(id) };
    }
    for wp in all_panes().map(NonNull::as_ptr) {
        // SAFETY: `all_panes` gives live panes only.
        let (id, window, window_id) = unsafe { ((*wp).id, (*wp).window, (*wp).window_id) };
        // SAFETY: as above.
        let cells = unsafe { [(*wp).layout_cell, (*wp).saved_layout_cell] };
        match window_id {
            None => assert!(window.is_null(), "pane %{id}: window has no ID"),
            Some(wid) => {
                // The window can be freed already, while the pane lives on.
                let found = window_ptr_any(wid);
                assert!(
                    found.is_null() || std::ptr::eq(found, window),
                    "pane %{id}: window is not window @{}",
                    wid.0
                );
                if !found.is_null() {
                    for cell in cells.into_iter().flatten() {
                        // SAFETY: the window is in the table, so it is not freed.
                        let in_layout = unsafe { (*found).layout.get(cell).is_some() };
                        assert!(
                            in_layout,
                            "pane %{id}: cell {} is not in the layout of window @{}",
                            cell.0, wid.0
                        );
                    }
                }
            }
        }
    }
    for s in all_sessions().map(NonNull::as_ptr) {
        // SAFETY: `all_sessions` gives live sessions only.
        let (id, curw, curw_id) = unsafe { ((*s).id, (*s).curw, (*s).curw_id) };
        match curw_id {
            None => assert!(curw.is_null(), "session ${id}: curw has no ID"),
            Some(wid) => assert!(
                std::ptr::eq(winlink_ptr(wid), curw),
                "session ${id}: curw is not winlink {}",
                wid.0
            ),
        }
    }
}

/// The pointer of a live window, or null (adapter for old code that needs a pointer).
pub fn window_ptr(id: WindowId) -> *mut window {
    with_state(|st| st.windows.find(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// The pointer of a live or closed window, or null (adapter for old code that needs a pointer).
pub fn window_ptr_any(id: WindowId) -> *mut window {
    with_state(|st| st.windows.get(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// The pointer of a winlink, or null if it is not in the table (adapter for old code that needs a
/// pointer). It dereferences nothing.
pub fn winlink_ptr(id: WinlinkId) -> *mut winlink {
    with_state(|st| st.winlinks.find(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// The pointer of a live pane, or null (adapter for old code that needs a pointer).
pub fn pane_ptr(id: PaneId) -> *mut window_pane {
    with_state(|st| st.panes.find(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// The pointer of a live or closed pane, or null (adapter for old code that needs a pointer).
pub fn pane_ptr_any(id: PaneId) -> *mut window_pane {
    with_state(|st| st.panes.get(id)).map_or(std::ptr::null_mut(), NonNull::as_ptr)
}

/// True if `s` is a live session. One pass over the table in one borrow, in ID order. It compares
/// pointers and never reads `*s`: the memory can be freed already.
pub fn session_is_live(s: *const session) -> bool {
    with_state(|st| st.sessions.contains_live(s))
}

/// Add a session group under its name (the name in the group). The pointer that old code uses is
/// the one given back: it stays valid until `remove_session_group` returns the `Box`.
pub fn insert_session_group(g: Box<session_group>) -> NonNull<session_group> {
    let name: Rc<str> = (&*g.name).into();
    let p = NonNull::from(Box::leak(g));
    add_session_group(name, p);
    p
}

fn add_session_group(name: Rc<str>, p: NonNull<session_group>) {
    with_state(|st| {
        let old = st.session_groups.borrow_mut().insert(name, p);
        debug_assert!(old.is_none(), "session group name inserted twice");
    });
}

/// Take a session group out of the map and give it back: the caller drops it where C frees it,
/// with the name the group was inserted under. Every build panics while any `with` or `with_mut`
/// scope runs, as a scope can hold a reference to the group.
pub fn remove_session_group(name: &str) -> Option<Box<session_group>> {
    assert_no_scope("remove_session_group");
    let p = with_state(|st| st.session_groups.borrow_mut().remove(name))?;
    // SAFETY: the map holds only pointers of `Box::into_raw` from `insert_session_group`, and
    // the entry is gone, so the caller gets the only owner.
    Some(unsafe { Box::from_raw(p.as_ptr()) })
}

/// The session group with this name.
pub fn find_session_group(name: &str) -> Option<NonNull<session_group>> {
    with_state(|st| st.session_groups.borrow().get(name).copied())
}

/// Run `f` on the session group with this name. Inside `f`, call no other server code: copy out
/// what you need first. Every build panics on a `with_session_group_mut` while `f` runs, and the
/// scope counts like the scope of a table (a fire or a `Held` drop inside it panics). While `f`
/// runs, no code may write the group through a raw pointer: that is the duty of the caller, no
/// check sees it.
pub fn with_session_group<R>(name: &str, f: impl FnOnce(&session_group) -> R) -> Option<R> {
    with_state(|st| {
        let _guard = scope_guard(&st.session_groups_borrows, false);
        let p = find_session_group(name)?;
        // SAFETY: the map holds only pointers of `Box::into_raw` from `insert_session_group`
        // and the entry is there, so the group is valid until `remove_session_group`. The guard
        // rejects a `with_session_group_mut` while this shared borrow lives.
        Some(f(unsafe { p.as_ref() }))
    })
}

/// Run `f` on the session group with this name, with a mutable reference. The same rules as
/// `with_session_group`; every build panics on a `with_session_group` or `with_session_group_mut`
/// while `f` runs.
pub fn with_session_group_mut<R>(name: &str, f: impl FnOnce(&mut session_group) -> R) -> Option<R> {
    with_state(|st| {
        let _guard = scope_guard(&st.session_groups_borrows, true);
        let mut p = find_session_group(name)?;
        // SAFETY: as in `with_session_group`. The guard rejects any other `with_session_group`
        // or `with_session_group_mut` while this borrow lives, so safe code cannot make a second
        // reference to the group.
        Some(f(unsafe { p.as_mut() }))
    })
}

/// The name of the session group that has this session, if any. It reads the groups as
/// `with_session_group` does: every build panics while a `with_session_group_mut` runs.
pub fn session_group_name_of(s: SessionId) -> Option<Rc<str>> {
    with_state(|st| {
        let _guard = scope_guard(&st.session_groups_borrows, false);
        st.session_groups
            .borrow()
            .iter()
            // SAFETY: the map holds only valid groups (see `with_session_group`), and nothing
            // changes the map while this walk runs. The guard rejects a
            // `with_session_group_mut` while these shared references live.
            .find(|(_, p)| unsafe { p.as_ref() }.sessions.contains(&s))
            .map(|(name, _)| Rc::clone(name))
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
        unsafe { t.insert_raw(id, p) };
    }

    fn insert_fake_session(id: SessionId, name: &str, p: NonNull<session>) {
        with_state(|st| {
            // SAFETY: a test that uses this never dereferences the pointer.
            unsafe { st.sessions.insert_raw(id, p) };
            st.session_names.borrow_mut().insert(name.into(), id);
        });
    }

    fn remove_fake_session(id: SessionId) -> Option<NonNull<session>> {
        with_state(|st| st.sessions.remove_raw(id))
    }

    fn insert_fake_group(name: &str, g: NonNull<session_group>) {
        add_session_group(name.into(), g);
    }

    /// Take a group out of the map without making a `Box` of the fake pointer.
    fn remove_fake_group(name: &str) -> Option<NonNull<session_group>> {
        with_state(|st| st.session_groups.borrow_mut().remove(name))
    }

    fn insert_ref(t: &Table<WindowId, u32>, id: WindowId, v: &mut u32) {
        // SAFETY: the test declares `v` before `t` and does not touch `v` while `t` is used, so
        // the pointer stays valid and no other reference to `v` exists.
        unsafe { t.insert_raw(id, NonNull::from(v)) };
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
            t.remove_raw(WindowId(1));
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
                t.remove_raw(WindowId(1));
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
        assert_eq!(t.remove_raw(WindowId(1)), Some(p));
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
                    t.remove_raw(WindowId(g));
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
        t.with(WindowId(1), |_| t.remove_raw(WindowId(1)));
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
                    s.windows.remove_raw(WindowId(2));
                });
            }
        }
        assert_eq!(visited, [at(1), at(3)]);
        with_state(|s| {
            s.windows.remove_raw(WindowId(1));
            s.windows.remove_raw(WindowId(3));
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
            assert_eq!(remove_fake_session(SessionId(id)), Some(session_at(id)));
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
        remove_fake_session(SessionId(1));
        assert!(!session_is_live(session_at(1).as_ptr()));
        // A pointer that was never inserted.
        assert!(!session_is_live(session_at(9).as_ptr()));
        close_session(SessionId(2), "b");
        remove_fake_session(SessionId(2));
        assert!(!session_is_live(session_at(2).as_ptr()));
    }

    // Never dereferenced: the address says which group the cursor gave.
    fn group_at(k: usize) -> NonNull<session_group> {
        NonNull::new((k * 0x100) as *mut session_group).unwrap()
    }

    /// All session groups in name order. A cursor like `all_sessions`.
    fn all_session_groups() -> impl Iterator<Item = NonNull<session_group>> {
        let mut cur: Option<Rc<str>> = None;
        std::iter::from_fn(move || {
            let (name, p) = with_state(|s| s.next_session_group(cur.as_deref()))?;
            cur = Some(name);
            Some(p)
        })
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
            insert_fake_group(name, group_at(k));
        }
        assert_eq!(group_ids(), [3, 2, 1]);
        assert_eq!(find_session_group("a"), Some(group_at(2)));

        assert_eq!(remove_fake_group("a"), Some(group_at(2)));
        assert_eq!(find_session_group("a"), None);
        assert_eq!(group_ids(), [3, 1]);
        assert_eq!(remove_fake_group("a"), None);

        // The name of a removed group is free again.
        insert_fake_group("a", group_at(4));
        assert_eq!(group_ids(), [3, 4, 1]);

        for name in ["a", "b", "B"] {
            assert!(remove_fake_group(name).is_some());
        }
        assert_eq!(group_ids(), Vec::<usize>::new());
    }

    #[test]
    #[should_panic(expected = "with: table borrowed by with_mut")]
    fn group_of_a_session_inside_with_session_group_mut_panics() {
        insert_session_group(Box::new(session_group {
            name: "g".into(),
            sessions: vec![SessionId(1)],
        }));
        // A shared reference to the group while a mutable one lives would be two references.
        with_session_group_mut("g", |_| session_group_name_of(SessionId(1)));
    }

    #[test]
    #[should_panic(expected = "remove_session_group: a with or with_mut is active")]
    fn remove_session_group_inside_with_session_group_panics() {
        insert_session_group(Box::new(session_group {
            name: "g".into(),
            sessions: Vec::new(),
        }));
        // The drop would free the group while the scope holds a reference to it.
        with_session_group("g", |_| drop(remove_session_group("g")));
    }

    #[test]
    fn all_session_groups_survives_remove_in_body() {
        for (k, name) in [(1, "a"), (2, "b"), (3, "c")] {
            insert_fake_group(name, group_at(k));
        }
        let mut visited = Vec::new();
        // take(): a broken cursor fails the test instead of looping for ever.
        for p in all_session_groups().take(5) {
            visited.push(p.as_ptr() as usize / 0x100);
            if visited.len() == 1 {
                // Remove the current group and the next one in the loop body.
                remove_fake_group("a");
                remove_fake_group("b");
            }
        }
        assert_eq!(visited, [1, 3]);
        remove_fake_group("c");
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
            remove_fake_session(SessionId(id));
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
            with_state(|s| s.clients.remove_raw(ClientId(id)));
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
                        s.clients.remove_raw(ClientId(id));
                    }
                });
            }
        }
        assert_eq!(visited, [1, 3]);
        with_state(|s| {
            s.clients.close(ClientId(3));
            s.clients.remove_raw(ClientId(3));
        });
        assert_eq!(client_ids(), Vec::<u64>::new());
    }

    /// Counts its drops.
    struct DropCount(Rc<Cell<u32>>);

    impl Drop for DropCount {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn remove_gives_the_box_back_and_a_drop_runs_once() {
        let drops = Rc::new(Cell::new(0));
        let t = Table::<WindowId, DropCount>::new();
        let p = t.insert(WindowId(1), Box::new(DropCount(Rc::clone(&drops))), 0);
        assert_eq!(t.find(WindowId(1)), Some(p));
        t.close(WindowId(1));
        let b = t.remove(WindowId(1)).unwrap();
        assert!(std::ptr::eq(&*b, p.as_ptr()));
        assert_eq!(t.get(WindowId(1)), None);
        // The table never drops an object: the caller does.
        assert_eq!(drops.get(), 0);
        drop(b);
        assert_eq!(drops.get(), 1);
        assert!(t.remove(WindowId(1)).is_none());
    }

    #[test]
    fn with_mut_changes_the_owned_object() {
        let t = Table::<WindowId, u32>::new();
        let p = t.insert(WindowId(1), Box::new(7), 0);
        assert_eq!(
            t.with_mut(WindowId(1), |x| std::mem::replace(x, 9)),
            Some(7)
        );
        // SAFETY: the object is live and no scope is active.
        assert_eq!(unsafe { *p.as_ptr() }, 9);
        assert_eq!(t.remove(WindowId(1)).as_deref(), Some(&9));
    }

    #[test]
    #[should_panic(expected = "remove: the entry was made by insert_raw")]
    fn remove_of_a_raw_entry_panics() {
        let t = Table::<WindowId, u32>::new();
        insert_fake(&t, WindowId(1), ptr());
        t.remove(WindowId(1));
    }

    /// A kind that gets no drop glue gets none by mistake: a new field with an owner (Vec, Box,
    /// Option<Box>, String) in a kind makes the drop of its Box free that field, so the code
    /// that frees the kind has to be checked first.
    #[test]
    fn drop_glue_of_the_owned_kinds() {
        // The options of the window: window_destroy takes them out of the field, so they are
        // freed at the place where options_free was called.
        assert!(std::mem::needs_drop::<window>());
        // The screens, the palette and the name: freed by their Drop, after the explicit frees.
        assert!(std::mem::needs_drop::<window_pane>());
        assert!(std::mem::needs_drop::<session>());
        assert!(std::mem::needs_drop::<session_group>());
    }

    /// An ID of a test table with a count. The action at the last reference is in the log, as
    /// the window kind does it: a "last" line at count 1 before the decrement, a "zero" line at 0.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Kind(u32);

    thread_local! {
        static KIND: Table<Kind, u32> = const { Table::new() };
        static KIND_LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn kind_log() -> Vec<String> {
        KIND_LOG.with_borrow_mut(std::mem::take)
    }

    fn say(text: String) {
        KIND_LOG.with_borrow_mut(|log| log.push(text));
    }

    fn kind_insert(id: u32, refs: u32) {
        KIND.with(|t| t.insert(Kind(id), Box::new(0), refs));
    }

    impl Counted for Kind {
        fn add_ref(self, from: &'static str) {
            let refs = KIND.with(|t| t.add_ref(self));
            say(format!("add {from} {}: {refs:?}", self.0));
        }

        fn remove_ref(self, from: &'static str) {
            if KIND.with(|t| t.references(self)) == Some(1) {
                say(format!("last {}", self.0));
            }
            let refs = KIND.with(|t| t.remove_ref(self));
            say(format!("remove {from} {}: {refs:?}", self.0));
            if refs == Some(0) {
                say(format!("zero {}", self.0));
            }
        }
    }

    #[test]
    fn held_adds_a_reference_and_the_drop_removes_it() {
        kind_insert(1, 1);
        let h = Held::new(Kind(1), "test");
        assert_eq!(h.id(), Kind(1));
        assert_eq!(KIND.with(|t| t.references(Kind(1))), Some(2));
        drop(h);
        assert_eq!(KIND.with(|t| t.references(Kind(1))), Some(1));
        assert_eq!(
            kind_log(),
            ["add test 1: Some(2)", "remove test 1: Some(1)"]
        );
    }

    #[test]
    fn held_names_the_add_and_the_remove_for_the_log() {
        kind_insert(1, 1);
        drop(Held::with_drop_from(Kind(1), "set", "free"));
        assert_eq!(kind_log(), ["add set 1: Some(2)", "remove free 1: Some(1)"]);
    }

    #[test]
    fn held_release_gives_the_name_of_the_remove_for_the_log() {
        kind_insert(1, 1);
        Held::with_drop_from(Kind(1), "set", "free").release("replace");
        assert_eq!(
            kind_log(),
            ["add set 1: Some(2)", "remove replace 1: Some(1)"]
        );
        assert_eq!(KIND.with(|t| t.references(Kind(1))), Some(1));
    }

    #[test]
    fn held_keeps_a_closed_entry_until_the_last_reference() {
        kind_insert(1, 0);
        KIND.with(|t| t.close(Kind(1)));
        let h = Held::new(Kind(1), "test");
        // The entry is closed: find does not see it, get and the count do.
        assert_eq!(KIND.with(|t| t.find(Kind(1))), None);
        assert!(KIND.with(|t| t.get(Kind(1))).is_some());
        assert_eq!(KIND.with(|t| t.references(Kind(1))), Some(1));
        drop(h);
        // The action at the last reference runs: the count is "last" at 1 and "zero" after.
        assert_eq!(
            kind_log(),
            [
                "add test 1: Some(1)",
                "last 1",
                "remove test 1: Some(0)",
                "zero 1"
            ]
        );
        // The caller of the action takes the entry out.
        assert!(KIND.with(|t| t.remove(Kind(1))).is_some());
        assert_eq!(KIND.with(|t| t.references(Kind(1))), None);
    }

    #[test]
    fn counts_of_a_missing_entry_are_none() {
        let t = Table::<Kind, u32>::new();
        assert_eq!(t.references(Kind(9)), None);
        assert_eq!(t.add_ref(Kind(9)), None);
        assert_eq!(t.remove_ref(Kind(9)), None);
    }

    #[test]
    fn counts_go_up_and_down_for_live_and_closed_entries() {
        let t = Table::<Kind, u32>::new();
        t.insert(Kind(1), Box::new(0), 1);
        assert_eq!(t.add_ref(Kind(1)), Some(2));
        t.close(Kind(1));
        assert_eq!(t.add_ref(Kind(1)), Some(3));
        assert_eq!(t.remove_ref(Kind(1)), Some(2));
        assert_eq!(t.remove_ref(Kind(1)), Some(1));
        assert_eq!(t.remove_ref(Kind(1)), Some(0));
        assert_eq!(t.references(Kind(1)), Some(0));
    }

    /// A debug build stops on a remove below zero (a bug of the caller); a release build gives
    /// `None` and leaves the count.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "remove_ref: no reference to remove")]
    fn remove_ref_below_zero_stops_a_debug_build() {
        let t = Table::<Kind, u32>::new();
        t.insert(Kind(1), Box::new(0), 0);
        t.remove_ref(Kind(1));
    }

    #[test]
    #[should_panic(expected = "remove_ref: a with or with_mut is active")]
    fn remove_ref_inside_a_scope_panics() {
        let t = Table::<Kind, u32>::new();
        t.insert(Kind(1), Box::new(0), 2);
        t.with(Kind(1), |_| t.remove_ref(Kind(1)));
    }

    #[test]
    #[should_panic(expected = "add_ref: a with or with_mut is active")]
    fn add_ref_inside_a_scope_of_another_table_panics() {
        let a = Table::<Kind, u32>::new();
        let b = Table::<Kind, u32>::new();
        a.insert(Kind(1), Box::new(0), 1);
        b.insert(Kind(1), Box::new(0), 1);
        a.with_mut(Kind(1), |_| b.add_ref(Kind(1)));
    }

    #[test]
    #[should_panic(expected = "remove: a with or with_mut is active")]
    fn remove_inside_a_scope_of_another_table_panics() {
        let a = Table::<Kind, u32>::new();
        let b = Table::<Kind, u32>::new();
        a.insert(Kind(1), Box::new(0), 1);
        b.insert(Kind(1), Box::new(0), 1);
        a.with(Kind(1), |_| b.remove(Kind(1)));
    }

    #[test]
    #[should_panic(expected = "Held::drop: a with or with_mut is active")]
    fn held_drop_inside_a_scope_panics() {
        kind_insert(1, 1);
        let h = Held::new(Kind(1), "test");
        KIND.with(|t| t.with(Kind(1), |_| drop(h)));
    }

    #[test]
    fn scope_counter_is_back_at_zero_after_a_scope_and_a_panic() {
        let t = Table::<Kind, u32>::new();
        t.insert(Kind(1), Box::new(0), 1);
        t.with(Kind(1), |_| t.with(Kind(1), |_| ()));
        assert_no_scope("test");
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            t.with_mut(Kind(1), |_| panic!("in f"))
        }));
        assert!(r.is_err());
        assert_no_scope("test");
    }

    /// Three held IDs in one struct: the fields drop in the order they are declared. The
    /// payload of an event relies on it (the target drops its session, window and pane in that
    /// order).
    #[test]
    fn held_fields_drop_in_declaration_order() {
        struct Target {
            _s: Held<Kind>,
            _w: Held<Kind>,
            _wp: Held<Kind>,
        }
        for id in [1, 2, 3] {
            kind_insert(id, 1);
        }
        let target = Target {
            _s: Held::new(Kind(1), "t"),
            _w: Held::new(Kind(2), "t"),
            _wp: Held::new(Kind(3), "t"),
        };
        kind_log();
        drop(target);
        assert_eq!(
            kind_log(),
            [
                "remove t 1: Some(1)",
                "remove t 2: Some(1)",
                "remove t 3: Some(1)"
            ]
        );
    }

    #[test]
    fn ids_round_trip_through_the_bits_of_a_pointer() {
        assert_eq!(
            id_from_bits::<SessionId>(id_bits(SessionId(0))),
            SessionId(0)
        );
        assert!(id_bits(SessionId(0)).is_null());
        assert_eq!(id_bits(PaneId(7)).addr(), 7);
        assert_eq!(
            id_from_bits::<WindowId>(id_bits(WindowId(u32::MAX))),
            WindowId(u32::MAX)
        );
        assert_eq!(
            id_from_bits::<ClientId>(id_bits(ClientId(u64::MAX))),
            ClientId(u64::MAX)
        );
        assert_eq!(
            id_from_bits::<WinlinkId>(id_bits(WinlinkId(1 << 40))),
            WinlinkId(1 << 40)
        );
        assert_eq!(
            id_from_bits::<LayoutCellId>(id_bits(LayoutCellId(9))),
            LayoutCellId(9)
        );
        assert_eq!(
            id_from_bits::<KeyTableId>(id_bits(KeyTableId(3))),
            KeyTableId(3)
        );
        assert_eq!(
            id_from_bits::<EventsSinkId>(id_bits(EventsSinkId(u64::MAX - 1))),
            EventsSinkId(u64::MAX - 1)
        );
    }

    /// A list that the test changes between two steps of the walk.
    struct VecList<'a>(&'a RefCell<Vec<u32>>);

    impl IdList for VecList<'_> {
        type Id = u32;

        fn first(&self) -> Option<u32> {
            self.0.borrow().first().copied()
        }

        fn after(&self, id: u32) -> Option<u32> {
            let v = self.0.borrow();
            let i = v.iter().position(|&e| e == id)?;
            v.get(i + 1).copied()
        }

        fn contains(&self, id: u32) -> bool {
            self.0.borrow().contains(&id)
        }
    }

    /// Walk the list and run `body` on each ID before the next step. `take(10)`: a broken walk
    /// fails the test instead of looping for ever.
    fn id_walk(list: &RefCell<Vec<u32>>, mut body: impl FnMut(u32)) -> Vec<u32> {
        let mut out = Vec::new();
        for id in IdWalk::new(VecList(list)).take(10) {
            out.push(id);
            body(id);
        }
        out
    }

    fn list_of(ids: &[u32]) -> RefCell<Vec<u32>> {
        RefCell::new(ids.to_vec())
    }

    #[test]
    fn id_walk_of_an_empty_list_gives_nothing() {
        let list = list_of(&[]);
        assert_eq!(id_walk(&list, |_| ()), Vec::<u32>::new());
    }

    #[test]
    fn id_walk_visits_all_entries_in_order() {
        let list = list_of(&[3, 1, 2]);
        assert_eq!(id_walk(&list, |_| ()), [3, 1, 2]);
    }

    #[test]
    fn id_walk_survives_removal_of_the_current_entry() {
        let list = list_of(&[1, 2, 3]);
        let out = id_walk(&list, |id| list.borrow_mut().retain(|&e| e != id));
        assert_eq!(out, [1, 2, 3]);
        assert!(list.borrow().is_empty());
    }

    #[test]
    fn id_walk_goes_on_after_the_current_entry_if_the_next_was_removed() {
        let list = list_of(&[1, 2, 3, 4]);
        let out = id_walk(&list, |id| {
            if id == 1 {
                list.borrow_mut().retain(|&e| e != 2);
            }
        });
        assert_eq!(out, [1, 3, 4]);
    }

    #[test]
    fn id_walk_ends_if_the_current_and_the_next_entry_were_removed() {
        let list = list_of(&[1, 2, 3]);
        let out = id_walk(&list, |id| {
            if id == 1 {
                list.borrow_mut().retain(|&e| e > 2);
            }
        });
        assert_eq!(out, [1]);
    }

    #[test]
    fn id_walk_does_not_visit_an_entry_added_after_the_current_one() {
        let list = list_of(&[1, 2]);
        let out = id_walk(&list, |id| {
            if id == 1 {
                list.borrow_mut().insert(1, 9);
            }
        });
        // The next entry was read before the body ran: 2. The new entry 9 is skipped.
        assert_eq!(out, [1, 2]);
        assert_eq!(*list.borrow(), [1, 9, 2]);
    }

    #[test]
    fn id_walk_does_not_visit_an_entry_added_after_the_last_one() {
        let list = list_of(&[1, 2]);
        let out = id_walk(&list, |id| {
            if id == 2 {
                list.borrow_mut().push(9);
            }
        });
        assert_eq!(out, [1, 2]);
    }

    #[test]
    fn id_walk_stays_ended() {
        let list = list_of(&[1]);
        let mut walk = IdWalk::new(VecList(&list));
        assert_eq!(walk.next(), Some(1));
        assert_eq!(walk.next(), None);
        list.borrow_mut().push(2);
        assert_eq!(walk.next(), None);
    }

    #[test]
    fn all_id_cursors_give_the_ids_of_the_all_cursors() {
        // Never dereferenced: the address is only a place holder.
        let at = |k: u32| (k as usize * 0x100) as *mut u8;
        with_state(|s| {
            for k in [1, 2, 3] {
                insert_fake(&s.windows, WindowId(k), NonNull::new(at(k).cast()).unwrap());
                insert_fake(&s.panes, PaneId(k), NonNull::new(at(k).cast()).unwrap());
                insert_fake(&s.clients, ClientId(u64::from(k)), client_at(u64::from(k)));
            }
            s.windows.close(WindowId(2));
            s.panes.close(PaneId(1));
            s.clients.close(ClientId(3));
        });
        assert_eq!(
            all_window_ids().collect::<Vec<_>>(),
            [WindowId(1), WindowId(3)]
        );
        assert_eq!(all_pane_ids().collect::<Vec<_>>(), [PaneId(2), PaneId(3)]);
        assert_eq!(
            all_client_ids().collect::<Vec<_>>(),
            [ClientId(1), ClientId(2)]
        );
        // A step reads the table again: the body can close the next entry.
        let mut seen = Vec::new();
        for id in all_window_ids().take(5) {
            seen.push(id);
            with_state(|s| {
                s.windows.close(WindowId(3));
            });
        }
        assert_eq!(seen, [WindowId(1)]);
        with_state(|s| {
            for k in 1..=3 {
                s.windows.remove_raw(WindowId(k));
                s.panes.remove_raw(PaneId(k));
                s.clients.remove_raw(ClientId(u64::from(k)));
            }
        });
    }

    #[test]
    fn all_session_ids_gives_name_order() {
        for (id, name) in [(1, "b"), (2, "a"), (3, "c")] {
            insert_fake_session(SessionId(id), name, session_at(id));
        }
        close_session(SessionId(3), "c");
        assert_eq!(
            all_session_ids().collect::<Vec<_>>(),
            [SessionId(2), SessionId(1)]
        );
        for (id, name) in [(1, "b"), (2, "a")] {
            close_session(SessionId(id), name);
        }
        for id in 1..=3 {
            remove_fake_session(SessionId(id));
        }
    }

    #[test]
    fn pointer_adapters_find_live_and_closed_objects() {
        with_state(|s| {
            insert_fake(
                &s.windows,
                WindowId(5),
                NonNull::new(0x500 as *mut window).unwrap(),
            );
            insert_fake(
                &s.panes,
                PaneId(5),
                NonNull::new(0x500 as *mut window_pane).unwrap(),
            );
        });
        insert_fake_session(SessionId(5), "five", session_at(5));
        assert_eq!(window_ptr(WindowId(5)) as usize, 0x500);
        assert_eq!(pane_ptr(PaneId(5)) as usize, 0x500);
        assert_eq!(session_ptr(SessionId(5)), session_at(5).as_ptr());
        assert!(window_ptr(WindowId(6)).is_null());
        with_state(|s| {
            s.windows.close(WindowId(5));
            s.panes.close(PaneId(5));
        });
        close_session(SessionId(5), "five");
        assert!(window_ptr(WindowId(5)).is_null());
        assert!(pane_ptr(PaneId(5)).is_null());
        assert!(session_ptr(SessionId(5)).is_null());
        assert_eq!(window_ptr_any(WindowId(5)) as usize, 0x500);
        assert_eq!(pane_ptr_any(PaneId(5)) as usize, 0x500);
        assert_eq!(session_ptr_any(SessionId(5)), session_at(5).as_ptr());
        assert!(window_ptr_any(WindowId(6)).is_null());
        with_state(|s| {
            s.windows.remove_raw(WindowId(5));
            s.panes.remove_raw(PaneId(5));
        });
        remove_fake_session(SessionId(5));
        assert!(session_ptr_any(SessionId(5)).is_null());
    }

    #[test]
    fn id_of_adapters_read_the_id_of_the_object() {
        // SAFETY: all zero bytes are a valid window and pane.
        let (mut w, mut wp) = unsafe {
            (
                crate::xcalloc_box::<window>(),
                crate::xcalloc_box::<window_pane>(),
            )
        };
        // SAFETY: the field is valid for a write, and the zero bytes of a tree are not dropped.
        unsafe { std::ptr::write(&raw mut w.layout, crate::LayoutTree::new()) };
        // SAFETY: as above, for the queue of resizes of the pane.
        unsafe { std::ptr::write(&raw mut wp.resize_queue, std::collections::VecDeque::new()) };
        // SAFETY: as above; the zero bytes of a `CString` are not valid, and are not dropped.
        unsafe { std::ptr::write(&raw mut w.name, std::ffi::CString::default()) };
        w.id = 11;
        wp.id = 12;
        // A session and a client have fields that are not valid as zero bytes (a name, a
        // Box), so the test writes only the ID, through the pointer.
        let mut s = Box::<session>::new_zeroed();
        let mut c = Box::<client>::new_zeroed();
        // SAFETY: the pointers are valid for a write of the ID and nothing reads the rest.
        unsafe {
            (&raw mut (*s.as_mut_ptr()).id).write(13);
            (&raw mut (*c.as_mut_ptr()).id).write(14);
            assert_eq!(window_id_of(&*w), WindowId(11));
            assert_eq!(pane_id_of(&*wp), PaneId(12));
            assert_eq!(session_id_of(s.as_ptr()), SessionId(13));
            assert_eq!(client_id_of(c.as_ptr()), ClientId(14));
        }
    }

    #[cfg(debug_assertions)]
    use std::num::NonZeroU64;

    /// A client and two sessions made from zero bytes, with the IDs of the sessions written, and
    /// the client and the sessions in the tables. The tests below never read the other fields.
    #[cfg(debug_assertions)]
    struct Graph {
        c: *mut client,
        s1: *mut session,
        s2: *mut session,
    }

    #[cfg(debug_assertions)]
    impl Graph {
        fn new() -> Self {
            fn zeroed<T>() -> *mut T {
                Box::into_raw(Box::<T>::new_zeroed()).cast()
            }
            let g = Self {
                c: zeroed(),
                s1: zeroed(),
                s2: zeroed(),
            };
            // SAFETY: the pointers are valid for a write of the ID, and they stay valid until
            // `drop`.
            unsafe {
                (&raw mut (*g.c).id).write(40);
                (&raw mut (*g.s1).id).write(21);
                (&raw mut (*g.s2).id).write(22);
                with_state(|st| {
                    st.clients
                        .insert_raw(ClientId(40), NonNull::new(g.c).unwrap());
                });
            }
            insert_fake_session(SessionId(21), "one", NonNull::new(g.s1).unwrap());
            insert_fake_session(SessionId(22), "two", NonNull::new(g.s2).unwrap());
            g
        }
    }

    #[cfg(debug_assertions)]
    impl Drop for Graph {
        fn drop(&mut self) {
            with_state(|st| st.clients.remove_raw(ClientId(40)));
            remove_fake_session(SessionId(21));
            remove_fake_session(SessionId(22));
            // SAFETY: the boxes came from `Box::new_zeroed` in `new`; they have no drop glue.
            unsafe {
                drop(Box::from_raw(
                    self.c.cast::<std::mem::MaybeUninit<client>>(),
                ));
                drop(Box::from_raw(
                    self.s1.cast::<std::mem::MaybeUninit<session>>(),
                ));
                drop(Box::from_raw(
                    self.s2.cast::<std::mem::MaybeUninit<session>>(),
                ));
            }
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn setters_keep_the_mirror_and_the_graph_check_passes() {
        let g = Graph::new();
        // SAFETY: the pointers are valid, see `Graph`.
        unsafe {
            // A client that is made from zero bytes has no session.
            graph_check();
            client_store_session(g.c, g.s1);
            assert_eq!((*g.c).session_id.map(NonZeroU64::get), Some(22));
            graph_check();
            client_save_last_session(g.c);
            client_store_session(g.c, g.s2);
            assert_eq!((*g.c).session_id.map(NonZeroU64::get), Some(23));
            assert_eq!((*g.c).last_session, g.s1);
            assert_eq!((*g.c).last_session_id.map(NonZeroU64::get), Some(22));
            graph_check();
            // C leaves the last session as it is when that session is freed: the check does not
            // read it.
            remove_fake_session(SessionId(21));
            graph_check();
            insert_fake_session(SessionId(21), "one", NonNull::new(g.s1).unwrap());
            client_clear_last_session(g.c);
            assert!((*g.c).last_session.is_null());
            assert_eq!((*g.c).last_session_id, None);
            client_store_session(g.c, std::ptr::null_mut());
            assert_eq!((*g.c).session_id, None);
            graph_check();
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "session is not session $21")]
    fn graph_check_stops_at_a_session_that_is_not_its_id() {
        let g = Graph::new();
        // SAFETY: the pointers are valid, see `Graph`.
        unsafe {
            client_store_session(g.c, g.s1);
            // The pointer says session 22, the mirror says session 21.
            (*g.c).session = g.s2;
        }
        graph_check();
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "session has no ID")]
    fn graph_check_stops_at_a_session_with_no_mirror() {
        let g = Graph::new();
        // SAFETY: the pointers are valid, see `Graph`.
        unsafe { (*g.c).session = g.s1 };
        graph_check();
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "last session is not session $21")]
    fn graph_check_stops_at_a_last_session_that_is_not_its_id() {
        let g = Graph::new();
        // SAFETY: the pointers are valid, see `Graph`.
        unsafe {
            client_store_session(g.c, g.s1);
            client_save_last_session(g.c);
            (*g.c).last_session = g.s2;
        }
        graph_check();
    }
}
