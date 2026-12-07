// Copyright (c) 2013 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use crate::cfg_::cfg_add_cause_bytes;
use crate::*;

// #define cmdq_get_callback(cb, data) cmdq_get_callback1(#cb, cb, data)
// The macro is for the callers that have a C-style callback with a data pointer: see
// `cmdq_get_callback_raw`. A new caller uses `cmdq_new_callback`.
macro_rules! cmdq_get_callback {
    ($cb:ident, $data:expr) => {
        $crate::cmd_::cmd_queue::cmdq_get_callback_raw(stringify!($cb), $cb, $data)
    };
}
pub(crate) use cmdq_get_callback;

use crate::libc::{getpwuid, getuid};

// Command queue flags.
pub const CMDQ_FIRED: i32 = 0x1;
pub const CMDQ_WAITING: i32 = 0x2;

// Command queue item type.
#[repr(i32)]
#[derive(Copy, Clone)]
pub enum cmdq_type {
    CMDQ_COMMAND,
    CMDQ_CALLBACK,
}

/// An item of a command queue: a command, or a callback that runs in the order of the commands.
/// The items are in `ServerState::cmdq_items` by ID. An item is in the queue of a client or in
/// the global queue (`queue`) from `cmdq_append` or `cmdq_insert_after` to `cmdq_remove`.
pub struct cmdq_item {
    /// The reference that the item holds on its client from the append to the remove. It is the
    /// first field, so it goes first when the item is dropped (as C gives the client back first).
    client_ref: Option<Held<ClientId>>,

    pub id: CmdqItemId,
    /// The name of the command or of the callback, for the log.
    name: &'static str,
    /// The client whose queue has the item, or none for the global queue.
    queue: Option<ClientId>,
    /// The next item of the chain that is not in a queue yet.
    next: Option<CmdqItemId>,

    /// The client of the item: the client of its queue, or the client that the command found
    /// while it runs.
    client: Option<ClientId>,
    target_client: Option<ClientId>,

    type_: cmdq_type,
    group: u32,

    number: u32,
    time: time_t,

    flags: i32,

    state: Rc<cmdq_state>,
    source: cmd_find_state,
    target: cmd_find_state,

    /// The list that has the command of the item (the item holds a reference), and the place of
    /// the command in it. A callback item has no list.
    cmdlist: Option<Rc<cmd_list>>,
    index: usize,

    /// What a callback item runs. It runs once (the item is marked as fired), and the callback
    /// owns its data: the data goes with the callback, after the call or if the item is removed
    /// before it ran.
    callback: Option<CmdqCallback>,
}

/// The callback of a queue item. It gets the ID of its item.
type CmdqCallback = Box<dyn FnOnce(CmdqItemId) -> cmd_retval>;

impl cmdq_item {
    /// The item before it is in a queue.
    fn new(
        id: CmdqItemId,
        name: &'static str,
        type_: cmdq_type,
        group: u32,
        state: Rc<cmdq_state>,
    ) -> Self {
        Self {
            client_ref: None,
            id,
            name,
            queue: None,
            next: None,
            client: None,
            target_client: None,
            type_,
            group,
            number: 0,
            time: 0,
            flags: 0,
            state,
            source: cmd_find_state::EMPTY,
            target: cmd_find_state::EMPTY,
            cmdlist: None,
            index: 0,
            callback: None,
        }
    }

    /// The command of the item, or null for a callback. The pointer is valid while the item is.
    fn cmd(&self) -> *mut cmd {
        let cmd = self
            .cmdlist
            .as_ref()
            .and_then(|list| list.cmds.get(self.index));
        cmd.map_or(null_mut(), |cmd| std::ptr::from_ref(cmd).cast_mut())
    }

    /// The name of the item for the log, as `[NAME/ADDRESS]`.
    fn name(&self) -> impl fmt::Display + '_ {
        ItemName(self)
    }
}

struct ItemName<'a>(&'a cmdq_item);

impl fmt::Display for ItemName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}/{:p}]", self.0.name, self.0)
    }
}

/// The name of an item for the log (nothing for an item that is gone).
struct LogItem(CmdqItemId);

impl fmt::Display for LogItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match with_state(|st| {
            st.cmdq_items
                .with(self.0, |item| write!(f, "{}", item.name()))
        }) {
            Some(result) => result,
            None => Ok(()),
        }
    }
}

/// The pointer of an item (adapter for old code that has `*mut cmdq_item`). It dereferences
/// nothing. It is null if the item is gone.
pub fn cmdq_item_ptr(id: CmdqItemId) -> *mut cmdq_item {
    with_state(|st| st.cmdq_items.find(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// The ID of an item (adapter for old code that has `*mut cmdq_item`).
///
/// # Safety
/// `item` points to an item that is in a queue or was made and not removed yet.
pub unsafe fn cmdq_item_id_of(item: *const cmdq_item) -> CmdqItemId {
    // SAFETY: the caller gives a valid item.
    unsafe { (*item).id }
}

/// The items of a queue in the order they run, and the item that runs now.
pub struct cmdq_list {
    pub item: Option<CmdqItemId>,
    pub list: VecDeque<CmdqItemId>,
}

impl cmdq_list {
    pub const fn new() -> Self {
        Self {
            item: None,
            list: VecDeque::new(),
        }
    }
}

/// The name of a queue for the log: `<global>`, `<NAME>` of a client, or `<ADDRESS>` of a client
/// that has no name. It makes the text only when the log is open.
#[derive(Clone, Copy)]
pub struct QueueName(pub Option<ClientId>);

impl fmt::Display for QueueName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(id) = self.0 else {
            return f.write_str("<global>");
        };
        let name = with_state(|st| st.clients.with_any(id, |c| c.name)).unwrap_or(null());
        if name.is_null() {
            write!(f, "<{:p}>", client_ptr_any(id))
        } else {
            // SAFETY: the name of a client is a C string until the client is freed.
            write!(f, "<{}>", unsafe { _s(name) })
        }
    }
}

/// Run `f` on the queue of a client, or on the global queue (`None`). A queue that a client has
/// not got (it is made with the client) is made empty. No code that `f` calls may use a queue.
fn with_queue<R>(queue: Option<ClientId>, f: impl FnOnce(&mut cmdq_list) -> R) -> R {
    with_state(|st| match queue {
        None => f(&mut st.cmdq_global.borrow_mut()),
        Some(id) => f(st
            .cmdq_clients
            .borrow_mut()
            .entry(id)
            .or_insert_with(cmdq_list::new)),
    })
}

/// Run `f` on an item. None if the item is gone. No code that `f` calls may use an item.
fn with_item<R>(item: CmdqItemId, f: impl FnOnce(&cmdq_item) -> R) -> Option<R> {
    with_state(|st| st.cmdq_items.with(item, f))
}

/// Run `f` on an item and change it. None if the item is gone. No code that `f` calls may use an
/// item.
fn with_item_mut<R>(item: CmdqItemId, f: impl FnOnce(&mut cmdq_item) -> R) -> Option<R> {
    with_state(|st| st.cmdq_items.with_mut(item, f))
}

/// The flags of a client, none if its entry is gone.
fn client_flags_of(c: ClientId) -> client_flag {
    with_state(|st| st.clients.with_any(c, |c| c.flags)).unwrap_or_else(client_flag::empty)
}

/// Make the queue of a client.
pub fn cmdq_new(client: ClientId) {
    with_state(|st| {
        st.cmdq_clients
            .borrow_mut()
            .insert(client, cmdq_list::new())
    });
}

/// Free the queue of a client. A queue that has items is a fatal error.
pub fn cmdq_free(client: ClientId) {
    let empty = with_queue(Some(client), |queue| queue.list.is_empty());
    if !empty {
        fatalx("queue not empty");
    }
    with_state(|st| st.cmdq_clients.borrow_mut().remove(&client));
}

/// The client of an adapter argument: none for null.
///
/// # Safety
/// `c` is null or points to a live or closed client.
unsafe fn client_key(c: *const client) -> Option<ClientId> {
    // SAFETY: the caller gives null or a valid client.
    (!c.is_null()).then(|| unsafe { client_id_of(c) })
}

// The readers by pointer (adapters for the commands that hold an item pointer). Each one needs an
// item that is in the table.

/// The command of an item, or null for a callback.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_cmd(item: *mut cmdq_item) -> *mut cmd {
    // SAFETY: as the caller says.
    unsafe { (*item).cmd() }
}

/// The client of an item, or null if it has none (or its entry is gone).
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_client(item: *mut cmdq_item) -> *mut client {
    // SAFETY: as the caller says.
    unsafe { (*item).client.map_or(null_mut(), client_ptr_any) }
}

/// The target client of an item, or null if it has none (or its entry is gone).
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_target_client(item: *mut cmdq_item) -> *mut client {
    // SAFETY: as the caller says.
    unsafe { (*item).target_client.map_or(null_mut(), client_ptr_any) }
}

/// The state of an item as a pointer (for the callers that pass it on, for example to
/// `cmdq_copy_state`). The item holds the reference.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_state(item: *mut cmdq_item) -> *mut cmdq_state {
    // SAFETY: as the caller says.
    unsafe { Rc::as_ptr(&(*item).state).cast_mut() }
}

/// The target of the command of an item.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_target(item: *mut cmdq_item) -> *mut cmd_find_state {
    // SAFETY: as the caller says.
    unsafe { &raw mut (*item).target }
}

/// The source of the command of an item.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_source(item: *mut cmdq_item) -> *mut cmd_find_state {
    // SAFETY: as the caller says.
    unsafe { &raw mut (*item).source }
}

/// The key event of the state of an item. The items of a group share the state, so a write is
/// seen by all of them, as in C.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_event(item: *mut cmdq_item) -> *mut key_event {
    // SAFETY: as the caller says.
    let state: &cmdq_state = unsafe { &(*item).state };
    state.event.as_ptr()
}

/// The current state of the state of an item. The items of a group share the state, so a command
/// that sets it changes it for the later commands of the group, as in C.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_current(item: *mut cmdq_item) -> *mut cmd_find_state {
    // SAFETY: as the caller says.
    let state: &cmdq_state = unsafe { &(*item).state };
    state.current.as_ptr()
}

/// The flags of the state of an item.
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_get_flags(item: *const cmdq_item) -> cmdq_state_flags {
    // SAFETY: as the caller says.
    unsafe { (*Rc::as_ptr(&(*item).state)).flags }
}

// The readers by ID. They give copies, so the caller holds no borrow of the item. An item that is
// gone has no client, no target, no event and no flags (C reads the freed item).

/// The client of an item. The client can have no entry any more: use it by ID.
pub fn cmdq_get_client_id(item: CmdqItemId) -> Option<ClientId> {
    with_item(item, |item| item.client).flatten()
}

/// The target client of an item (the client that the command named with `-c` or `-t`).
pub fn cmdq_get_target_client_id(item: CmdqItemId) -> Option<ClientId> {
    with_item(item, |item| item.target_client).flatten()
}

/// The state of an item, with one more reference (the items of a group share it).
#[expect(dead_code, reason = "no command uses it yet")]
pub fn cmdq_get_state_id(item: CmdqItemId) -> Option<Rc<cmdq_state>> {
    with_item(item, |item| Rc::clone(&item.state))
}

/// The target of the command of an item.
pub fn cmdq_get_target_id(item: CmdqItemId) -> cmd_find_state {
    with_item(item, |item| item.target).unwrap_or(cmd_find_state::EMPTY)
}

/// The source of the command of an item.
#[expect(dead_code, reason = "no command uses it yet")]
pub fn cmdq_get_source_id(item: CmdqItemId) -> cmd_find_state {
    with_item(item, |item| item.source).unwrap_or(cmd_find_state::EMPTY)
}

/// The current state of the state of an item. The commands of a group share it: a command that
/// sets it changes it for the later commands.
pub fn cmdq_get_current_id(item: CmdqItemId) -> cmd_find_state {
    with_item(item, |item| item.state.current.get()).unwrap_or(cmd_find_state::EMPTY)
}

/// Set the current state of the state of an item (C writes the state that `cmdq_get_current`
/// gives). An item that is gone changes nothing.
pub fn cmdq_set_current_id(item: CmdqItemId, current: cmd_find_state) {
    with_item(item, |item| item.state.current.set(current));
}

/// The key event of the state of an item.
#[expect(dead_code, reason = "no command uses it yet")]
pub fn cmdq_get_event_id(item: CmdqItemId) -> Option<key_event> {
    with_item(item, |item| item.state.event.get())
}

/// The flags of the state of an item.
#[expect(dead_code, reason = "no command uses it yet")]
pub fn cmdq_get_flags_id(item: CmdqItemId) -> cmdq_state_flags {
    with_item(item, |item| item.state.flags).unwrap_or_else(cmdq_state_flags::empty)
}

/// The state that the commands of a queue share: the flags, the key that made them, the target
/// that they take as the current one, and the formats that they add to what they expand. The
/// state is built as a value, then shared as an `Rc` (an item holds one reference). As in C, the
/// items of a group share one state: a command that sets `current` (select-window, new-window,
/// and so on) changes it for the later commands, so `current` and `event` are cells. The formats
/// are added before the state is shared (`cfg_` and the hooks make a new state for them).
pub struct cmdq_state {
    pub flags: cmdq_state_flags,

    /// The formats are freed with the state.
    formats: Option<FormatTree>,

    /// A copy of the key event: it does not own the client reference or the bytes of it (as C).
    pub event: Cell<key_event>,
    pub current: Cell<cmd_find_state>,
}

impl cmdq_state {
    /// A state with a copy of the event (or no key), and a copy of the objects of `current` if
    /// it is a valid state (else the state with no object).
    pub fn new(
        current: Option<&cmd_find_state>,
        event: Option<&key_event>,
        flags: cmdq_state_flags,
    ) -> Self {
        let event = event.copied().unwrap_or(key_event {
            client: null_mut(),
            key: KEYC_NONE,
            m: mouse_event::default(),
            buf: null_mut(),
            len: 0,
        });
        let current = match current {
            Some(current) if current.is_valid() => {
                let mut state = cmd_find_state::EMPTY;
                state.copy_from(current);
                state
            }
            _ => cmd_find_state {
                idx: -1,
                ..cmd_find_state::default()
            },
        };
        Self {
            flags,
            formats: None,
            event: Cell::new(event),
            current: Cell::new(current),
        }
    }

    /// A new state with the flags and the event of this one, and `current` (or the current
    /// state of this one) as the current state.
    pub fn copy(&self, current: Option<&cmd_find_state>) -> Self {
        let own = self.current.get();
        Self::new(
            Some(current.unwrap_or(&own)),
            Some(&self.event.get()),
            self.flags,
        )
    }

    /// Add a format for the commands to expand.
    pub fn add_format(&mut self, key: &str, value: impl std::fmt::Display) {
        self.formats_mut().add(key, value);
    }

    /// Add the formats of a tree that old code holds (adapter for the hooks).
    ///
    /// # Safety
    /// `ft` points to a valid format tree.
    pub unsafe fn add_formats_ptr(&mut self, ft: *mut format_tree) {
        // SAFETY: as the caller says.
        unsafe { self.formats_mut().merge_ptr(ft) };
    }

    fn formats_mut(&mut self) -> &mut FormatTree {
        self.formats
            .get_or_insert_with(|| FormatTree::new(None, None, FORMAT_NONE, format_flags::empty()))
    }
}

/// Make a state and give its first reference as a pointer (adapter for the callers that hold
/// `*mut cmdq_state`). `current` and `event` are null or valid. The pointer is given back with
/// `cmdq_free_state`.
pub unsafe fn cmdq_new_state(
    current: *const cmd_find_state,
    event: *const key_event,
    flags: cmdq_state_flags,
) -> *mut cmdq_state {
    // SAFETY: as the caller says.
    let state = unsafe { cmdq_state::new(current.as_ref(), event.as_ref(), flags) };
    Rc::into_raw(Rc::new(state)).cast_mut()
}

/// A new state from the state of an item (see `cmdq_state::copy`).
///
/// # Safety
/// `state` is a pointer that holds a reference, and `current` is null or valid.
pub unsafe fn cmdq_copy_state(
    state: *mut cmdq_state,
    current: *mut cmd_find_state,
) -> *mut cmdq_state {
    // SAFETY: as the caller says.
    let copy = unsafe { (*state).copy(current.as_ref()) };
    Rc::into_raw(Rc::new(copy)).cast_mut()
}

/// Give a reference of a state back. The last one frees the state and its formats.
///
/// # Safety
/// `state` is a pointer that holds a reference, and the caller does not use it after the call.
pub unsafe fn cmdq_free_state(state: *mut cmdq_state) {
    // SAFETY: as the caller says.
    drop(unsafe { Rc::from_raw(state.cast_const()) });
}

/// The state of a pointer that holds one reference, if nobody else holds a reference of it: the
/// callers that add formats do it before the state goes into a queue.
///
/// # Safety
/// `state` is a pointer that holds a reference.
unsafe fn cmdq_state_unshared<'a>(state: *mut cmdq_state) -> Option<&'a mut cmdq_state> {
    // SAFETY: as the caller says. The `ManuallyDrop` keeps the reference of the caller, and the
    // borrow is not used after the caller drops it.
    unsafe {
        let mut rc = std::mem::ManuallyDrop::new(Rc::from_raw(state.cast_const()));
        let state = Rc::get_mut(&mut rc).map(std::ptr::from_mut);
        state.map(|state| &mut *state)
    }
}

macro_rules! cmdq_add_format {
   ($state:expr, $key:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_queue::cmdq_add_format_($state, $key, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmdq_add_format;

/// Add a format to a state that nobody else holds a reference of (adapter for the callers that
/// hold `*mut cmdq_state`). The state is shared after the callers add their formats, and a
/// shared state does not change.
///
/// # Safety
/// `state` is a pointer that holds a reference, and `key` is a C string.
pub unsafe fn cmdq_add_format_(state: *mut cmdq_state, key: *const u8, args: std::fmt::Arguments) {
    // SAFETY: as the caller says.
    unsafe {
        match cmdq_state_unshared(state) {
            Some(state) => state.add_format(&cstr_to_str(key), args),
            None => debug_assert!(false, "cmdq_add_format: the state is shared"),
        }
    }
}

/// Add the formats of a tree to a state that nobody else holds a reference of (see
/// `cmdq_add_format_`).
///
/// # Safety
/// `state` is a pointer that holds a reference, and `ft` points to a valid format tree.
pub unsafe fn cmdq_add_formats(state: *mut cmdq_state, ft: *mut format_tree) {
    // SAFETY: as the caller says.
    unsafe {
        match cmdq_state_unshared(state) {
            Some(state) => state.add_formats_ptr(ft),
            None => debug_assert!(false, "cmdq_add_formats: the state is shared"),
        }
    }
}

/// Add the name of the command of an item and the formats of its state to a format tree.
///
/// # Safety
/// `item` is a valid item, and `ft` points to a valid format tree.
pub unsafe fn cmdq_merge_formats(item: *mut cmdq_item, ft: *mut format_tree) {
    // SAFETY: as the caller says. The command of the item is valid while the item is.
    unsafe {
        if let Some(cmd) = (*item).cmd().as_ref() {
            format_add!(ft, "command", "{}", cmd.entry.name);
        }

        if let Some(formats) = &(*Rc::as_ptr(&(*item).state)).formats {
            formats.merge_into_ptr(ft);
        }
    }
}

/// Append an item and the items that follow it in its chain to the queue of a client (adapter for
/// the callers that hold item pointers). `c` is null for the global queue. It gives the last item
/// of the queue.
///
/// # Safety
/// `c` is null or a live or closed client, and `item` is an item that is not in a queue.
pub unsafe fn cmdq_append(c: *mut client, item: *mut cmdq_item) -> *mut cmdq_item {
    // SAFETY: as the caller says.
    let (client, first) = unsafe { (client_key(c), cmdq_item_id_of(item)) };
    cmdq_append_id(client, first).map_or(null_mut(), cmdq_item_ptr)
}

/// Append an item and the items that follow it in its chain to the queue of a client (`None` for
/// the global queue). Each item takes a reference to the client. It gives the last item of the
/// queue.
pub fn cmdq_append_id(client: Option<ClientId>, first: CmdqItemId) -> Option<CmdqItemId> {
    let __func__ = "cmdq_append";

    let mut cur = Some(first);
    while let Some(id) = cur {
        // The reference is made outside the scope of the item.
        let held = client.map(|c| Held::new(c, __func__));
        let next = with_state(|st| {
            st.cmdq_items.with_mut(id, |item| {
                item.client = client;
                item.client_ref = held;
                item.queue = client;
                item.next.take()
            })
        });
        // The item is gone: C reads a freed item here.
        let Some(next) = next else { break };
        cur = next;
        with_queue(client, |queue| queue.list.push_back(id));
        log_debug!("{} {}: {}", __func__, QueueName(client), LogItem(id));
    }
    with_queue(client, |queue| queue.list.back().copied())
}

/// Insert an item and the items that follow it in its chain after an item of a queue (adapter for
/// the callers that hold item pointers). It gives the last item that it inserted.
///
/// # Safety
/// `after` is an item that is in a queue, and `item` is an item that is not in a queue.
pub unsafe fn cmdq_insert_after(after: *mut cmdq_item, item: *mut cmdq_item) -> *mut cmdq_item {
    // SAFETY: as the caller says.
    let (after, first) = unsafe { (cmdq_item_id_of(after), cmdq_item_id_of(item)) };
    cmdq_insert_after_id(after, first).map_or(null_mut(), cmdq_item_ptr)
}

/// Insert an item and the items that follow it in its chain after an item of a queue. The items
/// have the client and the queue of `after`, and each takes a reference to the client. It gives
/// the last item that it inserted.
pub fn cmdq_insert_after_id(mut after: CmdqItemId, first: CmdqItemId) -> Option<CmdqItemId> {
    let __func__ = "cmdq_insert_after";

    let (client, queue) =
        with_state(|st| st.cmdq_items.with(after, |item| (item.client, item.queue)))?;
    // The place of the first item. The next items go after it, one by one.
    let mut place = with_queue(queue, |queue| {
        queue.list.iter().position(|&id| id == after).map(|p| p + 1)
    });

    let mut cur = Some(first);
    while let Some(id) = cur {
        // The reference is made outside the scope of the item.
        let held = client.map(|c| Held::new(c, __func__));
        // The chain of the items links the item behind `after`, as C does.
        let after_next =
            with_state(|st| st.cmdq_items.with_mut(after, |a| a.next.replace(id))).flatten();
        let next = with_state(|st| {
            st.cmdq_items.with_mut(id, |item| {
                let next = item.next;
                item.next = after_next;
                item.client = client;
                item.client_ref = held;
                item.queue = queue;
                next
            })
        });
        // The item is gone: C reads a freed item here.
        let Some(next) = next else { break };
        cur = next;
        with_queue(queue, |queue| match place {
            Some(p) if p <= queue.list.len() => queue.list.insert(p, id),
            _ => queue.list.push_back(id),
        });
        place = place.map(|p| p + 1);
        log_debug!(
            "{} {}: {} after {}",
            __func__,
            QueueName(client),
            LogItem(id),
            LogItem(after)
        );

        after = id;
    }
    Some(after)
}

macro_rules! cmdq_insert_hook {
   ($s:expr,$item:expr,$current:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_queue::cmdq_insert_hook_($s, $item, $current, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmdq_insert_hook;

/// Fire a hook for the command of an item (adapter for the commands that hold an item pointer).
///
/// # Safety
/// `item` is an item in the table, and `current` is null or points to a valid state.
pub unsafe fn cmdq_insert_hook_(
    _session: *mut session,
    item: *mut cmdq_item,
    current: *mut cmd_find_state,
    format_args: std::fmt::Arguments,
) {
    // SAFETY: as the caller says.
    let (item, current) = unsafe { (cmdq_item_id_of(item), current.as_ref()) };
    cmdq_insert_hook_id(item, current, format_args);
}

/// Fire the hook `name` for the command of an item. `current` is the target of the hook. The
/// payload has the target, the item, the arguments of the command and its flags. An item that has
/// no command, or a state that has `NOHOOKS`, fires nothing.
pub fn cmdq_insert_hook_id(
    item: CmdqItemId,
    current: Option<&cmd_find_state>,
    name: std::fmt::Arguments,
) {
    // The list keeps the command alive while the hook runs, also if the item goes.
    let Some((list, index, flags)) = with_item(item, |item| {
        (item.cmdlist.clone(), item.index, item.state.flags)
    }) else {
        return;
    };
    let Some(cmd) = list.as_ref().and_then(|list| list.cmds.get(index)) else {
        return;
    };
    if flags.intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS) {
        return;
    }

    let name: String = name.to_string();
    let args = &cmd.args;

    let mut ep = event_payload_create();
    if let Some(current) = current {
        event_payload_set_target(&mut ep, current);
    }
    event_payload_set_pointer(&mut ep, "_cmdq_item", cmdq_item_ptr(item).cast());

    event_payload_set_string(&mut ep, "arguments", &args.print());

    for (i, value) in args.values().iter().enumerate() {
        let key = format!("argument_{i}");
        event_payload_set_string(&mut ep, &key, value.as_string().to_bytes());
    }
    for (flag, values) in args.flag_entries() {
        let key = format!("flag_{}", flag as char);
        let value = values.last().and_then(args_value::as_bytes);
        event_payload_set_string(&mut ep, &key, value.unwrap_or(b"1"));

        for (i, av) in values.iter().enumerate() {
            let key = format!("flag_{}_{}", flag as char, i);
            event_payload_set_string(&mut ep, &key, av.as_bytes().unwrap_or_default());
        }
    }

    events_fire(&name, ep);
}

/// Let a waiting item go on (adapter for the callers that hold an item pointer).
///
/// # Safety
/// `item` is an item that is in a queue.
pub unsafe fn cmdq_continue(item: *mut cmdq_item) {
    // SAFETY: as the caller says.
    cmdq_continue_id(unsafe { cmdq_item_id_of(item) });
}

/// Let a waiting item go on: the queue takes it from the front at its next run. An item that is
/// gone is left alone.
pub fn cmdq_continue_id(id: CmdqItemId) {
    with_state(|st| {
        st.cmdq_items
            .with_mut(id, |item| item.flags &= !CMDQ_WAITING)
    });
}

/// The number for the next item that runs. It wraps, as the C `u_int` counter does.
fn cmdq_next_number() -> u32 {
    with_state(|st| {
        let number = st.cmdq_number.get().wrapping_add(1);
        st.cmdq_number.set(number);
        number
    })
}

/// Remove an item from its queue and free it. The client reference goes first, then the command
/// list and the state, as in C.
pub fn cmdq_remove_id(id: CmdqItemId) {
    let Some(queue) = with_state(|st| st.cmdq_items.with(id, |item| item.queue)) else {
        return;
    };
    with_queue(queue, |queue| {
        if let Some(p) = queue.list.iter().position(|&i| i == id) {
            queue.list.remove(p);
        }
    });
    let Some(mut item) = with_state(|st| st.cmdq_items.remove(id)) else {
        return;
    };

    // The scopes are over: the drop of a client reference can free a client at the loop.
    drop(item.client_ref.take());
    drop(item.cmdlist.take());
    // The item drops its reference of the state here.
}

/// Remove the items after an item that are in its group, in the order of the queue.
pub fn cmdq_remove_group_id(id: CmdqItemId) {
    let Some((group, queue)) = with_state(|st| st.cmdq_items.with(id, |i| (i.group, i.queue)))
    else {
        return;
    };
    if group == 0 {
        return;
    }
    let later: Vec<CmdqItemId> = with_queue(queue, |queue| {
        queue
            .list
            .iter()
            .skip_while(|&&i| i != id)
            .skip(1)
            .copied()
            .collect()
    });
    for this in later {
        if with_state(|st| st.cmdq_items.with(this, |i| i.group)) == Some(group) {
            cmdq_remove_id(this);
        }
    }
}

/// Make the items for the commands of a list, one item for each command, chained in the order of
/// the list (the first item names the second, and so on), and give the first item. Each item
/// holds a reference of the list. The items share `state`, or one new state. An empty list is one
/// item that does nothing.
pub fn cmdq_new_commands(cmdlist: &Rc<cmd_list>, state: Option<&Rc<cmdq_state>>) -> CmdqItemId {
    let mut shared = state.cloned();

    // The items are made from the last to the first, so each one can name the one after it.
    let mut next = None;
    for (index, cmd) in cmdlist.cmds.iter().enumerate().rev() {
        let state = shared
            .get_or_insert_with(|| Rc::new(cmdq_state::new(None, None, cmdq_state_flags::empty())));
        let id = with_state(|st| st.cmdq_items.reserve());
        let mut item = Box::new(cmdq_item::new(
            id,
            cmd.entry.name,
            cmdq_type::CMDQ_COMMAND,
            cmd.group,
            Rc::clone(state),
        ));
        item.cmdlist = Some(Rc::clone(cmdlist));
        item.index = index;
        item.next = next;
        with_state(|st| st.cmdq_items.insert(id, item));
        next = Some(id);
    }
    next.unwrap_or_else(|| {
        cmdq_new_callback("cmdq_empty_command", |_| cmd_retval::CMD_RETURN_NORMAL)
    })
}

/// Make the items for the commands of a list (adapter for the callers that hold a list pointer
/// and a state pointer). They keep their own references. `state` is null or a state pointer.
/// It gives the first item.
///
/// # Safety
/// `cmdlist` points to a shared list that the caller holds a reference of, and `state` is null or
/// a state that the caller holds a reference of.
pub unsafe fn cmdq_get_command(cmdlist: *mut cmd_list, state: *mut cmdq_state) -> *mut cmdq_item {
    // SAFETY: as the caller says. `ManuallyDrop` keeps the references of the caller.
    let (list, state) = unsafe {
        (
            std::mem::ManuallyDrop::new(Rc::from_raw(cmdlist.cast_const())),
            (!state.is_null())
                .then(|| std::mem::ManuallyDrop::new(Rc::from_raw(state.cast_const()))),
        )
    };
    cmdq_item_ptr(cmdq_new_commands(&list, state.as_deref()))
}

/// The source or the target of the command of an item, for the flag of its entry (`fs` is the
/// state that the caller gives to the item). An entry that has no such flag takes the state of
/// the target client. A target that is not found clears the state and gives an error.
fn cmdq_find_flag(
    item: CmdqItemId,
    cmd: &cmd,
    target_client: Option<ClientId>,
    fs: &mut cmd_find_state,
    flag: &cmd_entry_flag,
) -> cmd_retval {
    let flags = cmd_find_flags::empty();
    if flag.flag == 0 {
        *fs = cmd_find_state::from_client_id(target_client, flags)
            .unwrap_or_else(|| cmd_find_state::cleared(flags));
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let value = cmd
        .args
        .flag_values(flag.flag)
        .last()
        .and_then(args_value::as_bytes);
    if fs.find_target(item, value, flag.type_, flag.flags) != 0 {
        *fs = cmd_find_state::cleared(flags);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    cmd_retval::CMD_RETURN_NORMAL
}

/// Add a command to the message log, with the name of its client (and the user of the client if
/// it is not the user of the server) and the key that made it.
fn cmdq_add_message(item: CmdqItemId, cmd: &cmd) {
    let Some((client, key)) = with_item(item, |item| (item.client, item.state.event.get().key))
    else {
        return;
    };
    let tmp = cmd.print();

    // The name, the peer and the session of the client, if it has an entry.
    let client = client.and_then(|c| {
        with_state(|st| {
            st.clients.with_any(c, |c| {
                // SAFETY: the name of a client is null or a C string that lives as long as the
                // client.
                let name = unsafe { cstr_bytes(c.name) }.unwrap_or(b"(null)");
                (name.to_vec(), c.peer, !c.session.is_null())
            })
        })
    });
    let Some((name, peer, has_session)) = client else {
        // SAFETY: the global options are valid.
        unsafe { server_add_message!("command: {}", _b(&tmp)) };
        return;
    };

    // The user of the peer, if it is not the user of the server.
    let mut user = String::new();
    if !peer.is_null() {
        // SAFETY: the peer of a client that is not lost is valid (`server_client_lost` takes it
        // away).
        let uid = unsafe { proc_get_peer_uid(peer) };
        // SAFETY: `getuid` has no precondition.
        if uid != uid_t::MAX && uid != unsafe { getuid() } {
            // SAFETY: `getpwuid` gives null or an entry with a C string for the name.
            let pw = unsafe { getpwuid(uid) };
            user = if pw.is_null() {
                "[unknown]".to_string()
            } else {
                // SAFETY: as above.
                let pw_name = unsafe { cstr_bytes((*pw).pw_name.cast()) }.unwrap_or(b"(null)");
                format!("[{}]", _b(pw_name))
            };
        }
    }

    // SAFETY: the global options are valid.
    unsafe {
        if has_session && key != KEYC_NONE {
            let key = key_string_lookup_key(key, 0);
            server_add_message!("{}{} key {}: {}", _b(&name), user, _b(&key), _b(&tmp));
        } else {
            server_add_message!("{}{} command: {}", _b(&name), user, _b(&tmp));
        }
    }
}

/// The state that a hook of an item takes as its target: the target of the item, else the current
/// state of its state, else the state of the client. None if there is no state.
fn cmdq_hook_state(item: CmdqItemId, client: Option<ClientId>) -> Option<cmd_find_state> {
    let (target, current) = with_item(item, |item| (item.target, item.state.current.get()))?;
    if target.is_valid() {
        return Some(target);
    }
    if current.is_valid() {
        return Some(current);
    }
    cmd_find_state::from_client_id(client, cmd_find_flags::empty())
}

/// Run the command of an item: find its clients and its targets, run its exec, and fire the hooks
/// (the "after" hook of the command, or "command-error"). The control client of the item gets the
/// guard lines. It gives what the exec gives.
fn cmdq_fire_command(id: CmdqItemId) -> cmd_retval {
    let __func__ = "cmdq_fire_command";

    // The list keeps the command alive while it runs, also if the item goes.
    let Some((saved, list, index, group, state_flags)) = with_item(id, |item| {
        (
            item.client,
            item.cmdlist.clone(),
            item.index,
            item.group,
            item.state.flags,
        )
    }) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let Some(cmd) = list.as_ref().and_then(|list| list.cmds.get(index)) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let entry = cmd.entry;
    let name = QueueName(saved);
    let control = state_flags.intersects(cmdq_state_flags::CMDQ_STATE_CONTROL);
    // The client of the item while the command runs (the item has it, the command reads it).
    let mut client = saved;
    let mut quiet = 0;
    let mut retval;

    if client.is_some_and(|c| client_flags_of(c).intersects(client_flag::DEAD)) {
        return cmd_retval::CMD_RETURN_ERROR;
    }

    'out: {
        if CFG_FINISHED.load(atomic::Ordering::Acquire) {
            cmdq_add_message(id, cmd);
        }
        if log_get_level() > 1 {
            log_debug!("{} {}: ({}) {}", __func__, name, group, _b(&cmd.print()));
        }

        cmdq_guard_id(id, c"begin", control);

        if client.is_none() {
            client = cmd_find_client(Some(id), None, 1);
            if client.is_some() {
                with_item_mut(id, |item| item.client = client);
            }
        }

        if entry.flags.intersects(cmd_flag::CMD_CLIENT_CANFAIL) {
            quiet = 1;
        }
        let flag = if entry.flags.intersects(cmd_flag::CMD_CLIENT_CFLAG) {
            Some(b'c')
        } else if entry.flags.intersects(cmd_flag::CMD_CLIENT_TFLAG) {
            Some(b't')
        } else {
            None
        };
        let tc = if let Some(flag) = flag {
            let value = cmd
                .args
                .flag_values(flag)
                .last()
                .and_then(args_value::as_bytes);
            let tc = cmd_find_client(Some(id), value, quiet);
            if tc.is_none() && quiet == 0 {
                retval = cmd_retval::CMD_RETURN_ERROR;
                break 'out;
            }
            tc
        } else {
            cmd_find_client(Some(id), None, 1)
        };

        // The item has the states before the exec runs (a failed source leaves the target as it
        // was made, an empty state).
        let mut source = cmd_find_state::EMPTY;
        let mut target = cmd_find_state::EMPTY;
        retval = cmdq_find_flag(id, cmd, tc, &mut source, &entry.source);
        if retval != cmd_retval::CMD_RETURN_ERROR {
            retval = cmdq_find_flag(id, cmd, tc, &mut target, &entry.target);
        }
        with_item_mut(id, |item| {
            item.target_client = tc;
            item.source = source;
            item.target = target;
        });
        if retval == cmd_retval::CMD_RETURN_ERROR {
            break 'out;
        }

        // log_debug_!("entry_name: {}", PercentS((*entry).name));

        retval = match entry.exec {
            // SAFETY: the pointer of the command is the one of a command that the list holds (the
            // list is held until the end of this function), and the pointer of the item is the one
            // of an item that is in the table.
            CmdExec::Raw(exec) => unsafe {
                exec(std::ptr::from_ref(cmd).cast_mut(), cmdq_item_ptr(id))
            },
            CmdExec::Safe(exec) => exec(cmd, id),
        };
        if retval == cmd_retval::CMD_RETURN_ERROR {
            break 'out;
        }

        if entry.flags.intersects(cmd_flag::CMD_AFTERHOOK) {
            let Some(fs) = cmdq_hook_state(id, client) else {
                break 'out;
            };
            cmdq_insert_hook_id(id, Some(&fs), format_args!("after-{}", entry.name));
        }
    }

    if client != saved {
        with_item_mut(id, |item| item.client = saved);
    }
    if retval == cmd_retval::CMD_RETURN_ERROR {
        let fs = cmdq_hook_state(id, saved);
        cmdq_insert_hook_id(id, fs.as_ref(), format_args!("command-error"));
        cmdq_guard_id(id, c"error", control);
    } else {
        cmdq_guard_id(id, c"end", control);
    }
    retval
}

/// Make an item in the slab that is not in a queue yet. The caller sets its state, command and
/// callback.
fn cmdq_new_item(
    name: &'static str,
    type_: cmdq_type,
    group: u32,
    state: Rc<cmdq_state>,
) -> NonNull<cmdq_item> {
    let id = with_state(|st| st.cmdq_items.reserve());
    let item = Box::new(cmdq_item::new(id, name, type_, group, state));
    with_state(|st| st.cmdq_items.insert(id, item))
}

/// Make a callback item with a state of its own, and give its ID and its pointer. The item is
/// not in a queue yet.
fn cmdq_make_callback(
    name: &'static str,
    callback: CmdqCallback,
) -> (CmdqItemId, NonNull<cmdq_item>) {
    let state = Rc::new(cmdq_state::new(None, None, cmdq_state_flags::empty()));
    let item = cmdq_new_item(name, cmdq_type::CMDQ_CALLBACK, 0, state);
    // SAFETY: the item was just made, and it is in the table until it is removed.
    let id = unsafe { item.as_ref().id };
    with_state(|st| {
        st.cmdq_items
            .with_mut(id, |item| item.callback = Some(callback))
    });
    (id, item)
}

/// Make an item that runs a callback in the order of the commands. The callback runs once, and
/// it owns what it uses: that goes with it after the call, or if the item is removed before.
pub fn cmdq_new_callback(
    name: &'static str,
    callback: impl FnOnce(CmdqItemId) -> cmd_retval + 'static,
) -> CmdqItemId {
    cmdq_make_callback(name, Box::new(callback)).0
}

/// Make an item that runs a C-style callback with a data pointer (adapter for the callers that
/// pass a data pointer that the callback frees). The item does not own the data.
///
/// # Safety
/// `cb` can be called with the pointer of its item and with `data` when the item runs, and
/// `data` stays valid until then (or the item is removed and `data` is not used).
pub unsafe fn cmdq_get_callback_raw(
    name: &'static str,
    cb: unsafe fn(*mut cmdq_item, *mut c_void) -> cmd_retval,
    data: *mut u8,
) -> NonNull<cmdq_item> {
    let data = data.cast::<c_void>();
    let callback = move |id| {
        // SAFETY: as the caller of `cmdq_get_callback_raw` says. The item is in the table while
        // its callback runs.
        unsafe { cb(cmdq_item_ptr(id), data) }
    };
    cmdq_make_callback(name, Box::new(callback)).1
}

/// The callback that shows an error (the bytes are shown as a lossy text, as C shows the string).
fn cmdq_error_callback(error: Vec<u8>) -> CmdqCallback {
    Box::new(move |id| {
        cmdq_error_id!(id, "{}", _b(&error));
        cmd_retval::CMD_RETURN_NORMAL
    })
}

/// An error item for a C string (adapter for the callers that hold a C string).
///
/// # Safety
/// `error` is a C string.
pub unsafe fn cmdq_get_error(error: *const u8) -> NonNull<cmdq_item> {
    // SAFETY: as the caller says.
    let error = unsafe { CStr::from_ptr(error.cast()) }.to_bytes().to_vec();
    cmdq_make_callback("cmdq_error_callback", cmdq_error_callback(error)).1
}

/// Run the callback of an item. An item that has none (or is gone) does nothing.
fn cmdq_fire_callback(id: CmdqItemId) -> cmd_retval {
    let callback = with_state(|st| st.cmdq_items.with_mut(id, |item| item.callback.take()));
    match callback.flatten() {
        Some(callback) => callback(id),
        None => cmd_retval::CMD_RETURN_NORMAL,
    }
}

/// Run the items of the queue of a client (adapter for the callers that hold a client pointer).
/// `c` is null for the global queue. It gives the number of items that ran.
///
/// # Safety
/// `c` is null or a live or closed client.
pub unsafe fn cmdq_next(c: *mut client) -> u32 {
    // SAFETY: as the caller says.
    cmdq_next_in(unsafe { client_key(c) })
}

/// Run the items of a queue (`None` for the global queue) from the front, until one waits or the
/// queue is empty. The front item is read again at each step, as the commands add and remove
/// items. It gives the number of items that ran.
pub fn cmdq_next_in(queue: Option<ClientId>) -> u32 {
    let __func__ = "cmdq_next";
    let mut items = 0;
    let name = QueueName(queue);

    let Some(first) = with_queue(queue, |q| q.list.front().copied()) else {
        return 0;
    };
    // Too noisy to log that the queue is empty or that it waits.
    let waiting = with_state(|st| {
        st.cmdq_items
            .with(first, |item| item.flags & CMDQ_WAITING != 0)
    });
    if waiting == Some(true) {
        return 0;
    }

    log_debug!("{} {}: enter", __func__, name);
    loop {
        let item = with_queue(queue, |q| {
            q.item = q.list.front().copied();
            q.item
        });
        let Some(item) = item else {
            break;
        };
        let Some((type_, flags)) =
            with_state(|st| st.cmdq_items.with(item, |item| (item.type_, item.flags)))
        else {
            break;
        };
        log_debug!(
            "{} {}: {} ({}), flags {}",
            __func__,
            name,
            LogItem(item),
            type_ as i32,
            flags
        );

        if flags & CMDQ_WAITING != 0 {
            log_debug!("{} {}: exit (wait)", __func__, name);
            return items;
        }

        if !flags & CMDQ_FIRED != 0 {
            let time = libc::time(null_mut());
            let number = cmdq_next_number();
            with_state(|st| {
                st.cmdq_items.with_mut(item, |item| {
                    item.time = time;
                    item.number = number;
                })
            });

            let retval = match type_ {
                cmdq_type::CMDQ_COMMAND => {
                    let retval = cmdq_fire_command(item);

                    if retval == cmd_retval::CMD_RETURN_ERROR {
                        cmdq_remove_group_id(item);
                    }
                    retval
                }
                cmdq_type::CMDQ_CALLBACK => cmdq_fire_callback(item),
            };
            let waits = retval == cmd_retval::CMD_RETURN_WAIT;
            with_state(|st| {
                st.cmdq_items.with_mut(item, |item| {
                    item.flags |= CMDQ_FIRED;
                    if waits {
                        item.flags |= CMDQ_WAITING;
                    }
                })
            });

            if waits {
                log_debug!("{} {}: exit (wait)", __func__, name);
                return items;
            }
            items += 1;
        }
        cmdq_remove_id(item);
    }
    with_queue(queue, |q| q.item = None);

    log_debug!("{} {}: exit (empty)", __func__, name);
    items
}

/// The item that runs now in the queue of a client (adapter for the callers that hold a client
/// pointer). It is null if no item runs or the item waits.
///
/// # Safety
/// `c` is null or a live or closed client.
pub unsafe fn cmdq_running(c: *mut client) -> *mut cmdq_item {
    // SAFETY: as the caller says.
    cmdq_running_in(unsafe { client_key(c) }).map_or(null_mut(), cmdq_item_ptr)
}

/// The item that runs now in a queue (`None` for the global queue), or none if no item runs or
/// the item waits.
pub fn cmdq_running_in(queue: Option<ClientId>) -> Option<CmdqItemId> {
    let item = with_queue(queue, |q| q.item)?;
    let waiting = with_state(|st| {
        st.cmdq_items
            .with(item, |item| item.flags & CMDQ_WAITING != 0)
    })?;
    (!waiting).then_some(item)
}

/// Write a guard line for an item (adapter for the callers that hold an item pointer).
///
/// # Safety
/// `item` is an item in the table, and `guard` is a C string.
pub unsafe fn cmdq_guard(item: *mut cmdq_item, guard: *const u8, flags: bool) {
    // SAFETY: as the caller says.
    unsafe { cmdq_guard_id(cmdq_item_id_of(item), CStr::from_ptr(guard.cast()), flags) }
}

/// Write a guard line (`begin`, `end` or `error`) for an item to its client, if the client is a
/// control client. `flags` is the flag of the line (the control state of the item).
pub fn cmdq_guard_id(item: CmdqItemId, guard: &CStr, flags: bool) {
    let Some((Some(c), time, number)) =
        with_item(item, |item| (item.client, item.time, item.number))
    else {
        return;
    };
    if client_flags_of(c).intersects(client_flag::CONTROL) {
        // SAFETY: the client has the control flag, so it has an entry, and the entry lives until
        // the client is freed. `guard` is a C string.
        unsafe {
            control_write_guard(
                client_ptr_any(c),
                guard.as_ptr().cast(),
                time,
                number,
                flags as i32,
            );
        }
    }
}

/// Print an evbuffer to the client of an item (adapter for the callers that hold an item
/// pointer).
///
/// # Safety
/// `item` is an item in the table, and `evb` is a valid evbuffer.
pub unsafe fn cmdq_print_data(item: *mut cmdq_item, evb: *mut evbuffer) {
    // SAFETY: as the caller says.
    unsafe { cmdq_print_data_id(cmdq_item_id_of(item), evb) }
}

/// Print an evbuffer to the client of an item (to its standard output, its control output, or
/// the view mode of its pane).
///
/// # Safety
/// `evb` is a valid evbuffer.
pub unsafe fn cmdq_print_data_id(item: CmdqItemId, evb: *mut evbuffer) {
    let c = cmdq_get_client_id(item).map_or(null_mut(), client_ptr_any);
    // SAFETY: `c` is null or the pointer of a client entry (it lives until the client is freed),
    // and `evb` is valid as the caller says.
    unsafe { server_client_print(c, 1, evb) }
}

macro_rules! cmdq_print {
   ($item:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_queue::cmdq_print_($item, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmdq_print;

/// Print a message (adapter for the callers that hold an item pointer).
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_print_(item: *mut cmdq_item, args: std::fmt::Arguments) {
    // SAFETY: as the caller says.
    unsafe { cmdq_print_bytes(item, args.to_string().as_bytes()) }
}

macro_rules! cmdq_print_id {
   ($item:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_queue::cmdq_print_id_($item, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmdq_print_id;

/// Print a message to the client of an item.
pub fn cmdq_print_id_(item: CmdqItemId, args: std::fmt::Arguments) {
    cmdq_print_bytes_id(item, args.to_string().as_bytes());
}

/// Print a message as it is, without a check that it is valid UTF-8 (adapter for the callers
/// that hold an item pointer).
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_print_bytes(item: *mut cmdq_item, msg: &[u8]) {
    // SAFETY: as the caller says.
    cmdq_print_bytes_id(unsafe { cmdq_item_id_of(item) }, msg);
}

/// Print a message as it is, without a check that it is valid UTF-8.
pub fn cmdq_print_bytes_id(item: CmdqItemId, msg: &[u8]) {
    // SAFETY: `evb` is a new buffer that this function frees, and `msg` is valid for its length.
    unsafe {
        let evb = evbuffer_new();
        if evb.is_null() {
            fatalx("out of memory");
        }

        evbuffer_add(evb, msg.as_ptr().cast(), msg.len());

        cmdq_print_data_id(item, evb);
        evbuffer_free(evb);
    }
}

macro_rules! cmdq_error {
   ($item:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_queue::cmdq_error_($item, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmdq_error;

/// Report an error (adapter for the callers that hold an item pointer).
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_error_(item: *mut cmdq_item, args: std::fmt::Arguments) {
    // SAFETY: as the caller says.
    unsafe { cmdq_error_bytes(item, args.to_string().as_bytes()) }
}

macro_rules! cmdq_error_id {
   ($item:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::cmd_::cmd_queue::cmdq_error_id_($item, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use cmdq_error_id;

/// Report an error of the command of an item.
pub fn cmdq_error_id_(item: CmdqItemId, args: std::fmt::Arguments) {
    cmdq_error_bytes_id(item, args.to_string().as_bytes());
}

/// Report an error (adapter for the callers that hold an item pointer).
///
/// # Safety
/// `item` is an item in the table.
pub unsafe fn cmdq_error_bytes(item: *mut cmdq_item, text: &[u8]) {
    // SAFETY: as the caller says.
    cmdq_error_bytes_id(unsafe { cmdq_item_id_of(item) }, text);
}

/// Report an error of the command of an item.
///
/// - An item with no client gives the text to the cause list of the config file (while it loads)
///   or to the message log, with the file and the line of its command.
/// - A client with no session, or a control client, gets the text on its output, and the log has
///   it too. A client that is not UTF-8 gets `_` for each character that is not ASCII. The
///   bytes go as they are, also when they are not valid UTF-8.
/// - Any other client gets the text in its status line, with the first letter in upper case.
///
/// A callback item has no command, so it has no file and no line (C reads a null command). It
/// cannot reach the first case: each callback that gives an error (`cmdq_get_error`, and the
/// read-only callbacks of the server and of the key bindings) is appended to the queue of a
/// client, so its item has that client.
pub fn cmdq_error_bytes_id(item: CmdqItemId, text: &[u8]) {
    // The file and the line of the command. C reads a null command (an item of a callback) here
    // as if it were a command.
    let Some((client, file, line)) = with_item(item, |item| {
        let cmd = item.cmdlist.as_ref().and_then(|l| l.cmds.get(item.index));
        (
            item.client,
            cmd.and_then(|cmd| cmd.file.clone()),
            cmd.map_or(0, |cmd| cmd.line),
        )
    }) else {
        return;
    };
    let file = file.as_deref();

    log_debug!("cmdq_error: {}", _b(text));

    // The flags, the session and the name of the client, if it has an entry.
    let client = client.and_then(|c| {
        with_state(|st| {
            st.clients.with_any(c, |client| {
                // SAFETY: the name of a client is null or a C string that lives as long as the
                // client.
                let name = unsafe { cstr_bytes(client.name) }.unwrap_or(b"(null)");
                (c, client.flags, client.session.is_null(), name.to_vec())
            })
        })
    });

    let Some((c, flags, no_session, name)) = client else {
        if !CFG_FINISHED.load(atomic::Ordering::Acquire) {
            if let Some(file) = file {
                let line = line.to_string();
                cfg_add_cause_bytes(&[file, b":", line.as_bytes(), b": ", text].concat());
            } else {
                cfg_add_cause_bytes(text);
            }
        } else if let Some(file) = file {
            let line = line.to_string();
            // SAFETY: the global options are valid.
            unsafe {
                server_add_message_bytes(
                    &[b"message: ", file, b":", line.as_bytes(), b": ", text].concat(),
                );
            }
        } else {
            // SAFETY: the global options are valid.
            unsafe { server_add_message_bytes(&[b"message: ", text].concat()) };
        }
        return;
    };

    // The pointer of a client entry lives until the client is freed. Nothing below frees it.
    let cp = client_ptr_any(c);
    if no_session || flags.intersects(client_flag::CONTROL) {
        // SAFETY: the global options are valid.
        unsafe { server_add_message_bytes(&[name.as_slice(), b" message: ", text].concat()) };
        // C writes the text up to its first NUL.
        let mut line = if flags.intersects(client_flag::UTF8) {
            until_nul(text).to_vec()
        } else {
            utf8_sanitize(until_nul(text))
        };
        if flags.intersects(client_flag::CONTROL) {
            // SAFETY: `cp` is the pointer of a client entry.
            unsafe { control_write_bytes(cp, &line) };
        } else {
            line.push(b'\n');
            // SAFETY: `cp` is the pointer of a client entry, and `line` is valid for its length.
            unsafe { file_error_buffer(cp, line.as_mut_ptr().cast(), line.len()) };
        }
        with_state(|st| st.clients.with_mut_any(c, |client| client.retval = 1));
    } else {
        let mut upper = text.to_vec();
        if let Some(first) = upper.first_mut() {
            first.make_ascii_uppercase();
        }
        // SAFETY: `cp` is the pointer of a client entry.
        unsafe { status_message_set_bytes(cp, -1, 1, false, false, &upper) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// The numbers of the callbacks that ran, in order.
        static RAN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    }

    unsafe fn record(_item: *mut cmdq_item, data: *mut c_void) -> cmd_retval {
        RAN.with_borrow_mut(|ran| ran.push(data.addr()));
        cmd_retval::CMD_RETURN_NORMAL
    }

    /// An item that records `n` when it runs.
    fn callback(n: usize) -> CmdqItemId {
        // SAFETY: the callback reads `data` as a number only.
        let item =
            unsafe { cmdq_get_callback_raw("record", record, std::ptr::without_provenance_mut(n)) };
        // SAFETY: the item is made and not removed.
        unsafe { cmdq_item_id_of(item.as_ptr()) }
    }

    fn ran() -> Vec<usize> {
        RAN.with_borrow_mut(std::mem::take)
    }

    fn queue_len(queue: Option<ClientId>) -> usize {
        with_queue(queue, |q| q.list.len())
    }

    /// Items in a chain go in the queue in the order of the chain, an insert puts a chain after
    /// an item, and the items run from the front and are gone after they ran.
    #[test]
    fn items_run_in_queue_order() {
        let (a, b) = (callback(1), callback(2));
        assert_eq!(cmdq_append_id(None, a), Some(a));
        assert_eq!(cmdq_append_id(None, b), Some(b));

        // A chain of two: the first item names the second.
        let (c, d) = (callback(3), callback(4));
        with_state(|st| st.cmdq_items.with_mut(c, |item| item.next = Some(d)));
        assert_eq!(cmdq_insert_after_id(a, c), Some(d));
        assert_eq!(queue_len(None), 4);

        assert_eq!(cmdq_next_in(None), 4);
        assert_eq!(ran(), [1, 3, 4, 2]);
        assert_eq!(queue_len(None), 0);
        for id in [a, b, c, d] {
            assert!(cmdq_item_ptr(id).is_null());
        }
    }

    /// The ID of an item that is gone does not find the item that takes its slot.
    #[test]
    fn id_of_a_removed_item_is_dead() {
        let a = callback(1);
        let ptr = cmdq_item_ptr(a);
        assert!(!ptr.is_null());
        // SAFETY: the item is made and not removed.
        assert_eq!(unsafe { cmdq_item_id_of(ptr) }, a);

        cmdq_append_id(None, a);
        cmdq_remove_id(a);
        assert!(cmdq_item_ptr(a).is_null());
        assert_eq!(queue_len(None), 0);

        let b = callback(2);
        assert_ne!(a, b);
        assert!(cmdq_item_ptr(a).is_null());
        assert!(!cmdq_item_ptr(b).is_null());
        cmdq_append_id(None, b);
        cmdq_remove_id(b);
    }

    /// A callback owns what it uses: it runs once and drops it after the call, and an item that
    /// is removed before it ran drops it too.
    #[test]
    fn callback_owns_its_data() {
        let count = Rc::new(std::cell::Cell::new(0));

        let held = Rc::clone(&count);
        let ran_item = cmdq_new_callback("owned", move |_| {
            held.set(held.get() + 1);
            cmd_retval::CMD_RETURN_NORMAL
        });
        assert_eq!(Rc::strong_count(&count), 2);
        cmdq_append_id(None, ran_item);
        assert_eq!(cmdq_next_in(None), 1);
        assert_eq!(count.get(), 1);
        assert_eq!(Rc::strong_count(&count), 1);

        let held = Rc::clone(&count);
        let removed = cmdq_new_callback("removed", move |_| {
            held.set(held.get() + 1);
            cmd_retval::CMD_RETURN_NORMAL
        });
        assert_eq!(Rc::strong_count(&count), 2);
        cmdq_append_id(None, removed);
        cmdq_remove_id(removed);
        assert_eq!(Rc::strong_count(&count), 1);
        assert_eq!(count.get(), 1);
    }

    /// An item that waits stops the queue until it continues.
    #[test]
    fn waiting_item_stops_the_queue() {
        unsafe fn wait(_item: *mut cmdq_item, _data: *mut c_void) -> cmd_retval {
            cmd_retval::CMD_RETURN_WAIT
        }
        // SAFETY: the callback uses no data.
        let waiter = unsafe { cmdq_get_callback_raw("wait", wait, null_mut()) };
        // SAFETY: the item is made and not removed.
        let waiter = unsafe { cmdq_item_id_of(waiter.as_ptr()) };
        let after = callback(5);
        cmdq_append_id(None, waiter);
        cmdq_append_id(None, after);

        assert_eq!(cmdq_next_in(None), 0);
        assert_eq!(cmdq_running_in(None), None);
        assert_eq!(cmdq_next_in(None), 0);
        assert!(ran().is_empty());

        cmdq_continue_id(waiter);
        assert_eq!(cmdq_next_in(None), 1);
        assert_eq!(ran(), [5]);
    }

    /// The number of an item wraps at 2^32, as the C `u_int` counter does (a debug build stops
    /// on an overflow that is not wrapping).
    #[test]
    fn number_of_an_item_wraps() {
        unsafe fn record_number(item: *mut cmdq_item, _data: *mut c_void) -> cmd_retval {
            // SAFETY: the queue gives a valid item.
            let number = unsafe { (*item).number };
            RAN.with_borrow_mut(|ran| ran.push(number as usize));
            cmd_retval::CMD_RETURN_NORMAL
        }

        with_state(|st| st.cmdq_number.set(u32::MAX - 1));
        for _ in 0..4 {
            // SAFETY: the callback uses no data.
            let item = unsafe { cmdq_get_callback_raw("number", record_number, null_mut()) };
            // SAFETY: the item is made and not removed.
            cmdq_append_id(None, unsafe { cmdq_item_id_of(item.as_ptr()) });
        }
        assert_eq!(cmdq_next_in(None), 4);
        assert_eq!(ran(), [u32::MAX as usize, 0, 1, 2]);
    }

    /// A state with no event has no key and no object. A copy keeps the flags and the event, and
    /// the item of a pointer API holds one reference that the last free gives back.
    #[test]
    fn state_copy_and_references() {
        let flags = cmdq_state_flags::CMDQ_STATE_NOHOOKS;
        let state = cmdq_state::new(None, None, flags);
        assert_eq!(state.event.get().key, KEYC_NONE);
        assert!(state.current.get().is_empty());

        let copy = state.copy(None);
        assert!(copy.flags == flags);
        assert_eq!(copy.event.get().key, KEYC_NONE);

        // The items of a group share the state: a write of one is seen by the other.
        let shared = Rc::new(state);
        let one = cmdq_new_item("one", cmdq_type::CMDQ_CALLBACK, 0, Rc::clone(&shared));
        let two = cmdq_new_item("two", cmdq_type::CMDQ_CALLBACK, 0, Rc::clone(&shared));
        // SAFETY: the items are valid, and nothing else uses the state at the same time.
        unsafe {
            (*cmdq_get_current(one.as_ptr())).idx = 7;
            assert_eq!((*cmdq_get_current(two.as_ptr())).idx, 7);
            cmdq_remove_id(cmdq_item_id_of(one.as_ptr()));
            cmdq_remove_id(cmdq_item_id_of(two.as_ptr()));
        }
        assert_eq!(Rc::strong_count(&shared), 1);

        // SAFETY: the pointers come from the API and each reference is given back once.
        unsafe {
            let raw = cmdq_new_state(null(), null(), flags);
            let item = cmdq_get_callback_raw("state", record, null_mut());
            assert!(cmdq_get_flags(item.as_ptr()).is_empty());
            let second = cmdq_copy_state(raw, null_mut());
            assert!((*second).flags == flags);
            cmdq_free_state(second);
            cmdq_free_state(raw);
            cmdq_remove_id(cmdq_item_id_of(item.as_ptr()));
        }
    }
}
