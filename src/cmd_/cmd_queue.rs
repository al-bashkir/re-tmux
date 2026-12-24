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
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use crate::cfg_::cfg_add_cause_bytes;
use crate::*;

/// The number of the next sequence.
static CMDQ_NEXT_SEQ: atomic::AtomicU64 = atomic::AtomicU64::new(1);

// Command queue flags.
pub const CMDQ_FIRED: i32 = 0x1;
pub const CMDQ_WAITING: i32 = 0x2;
/// The item waits for a prompt, which can take the keys that are queued behind it.
pub const CMDQ_PROMPT: i32 = 0x8;

/// What happened to a queued key: C `enum key_event_delivery`.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum KeyDelivery {
    NotOffered,
    NotConsumed,
    Consumed,
}

/// The guard lines of a command for a control client. A command with `CMD_DEFERGUARD` writes
/// `%begin` only when it first prints or when it ends, so that pane output and notifications reach
/// the client while it waits.
#[derive(Copy, Clone, PartialEq, Eq)]
enum CmdqGuard {
    None,
    Pending,
    Open,
    /// Open, and an error was reported: a command that waited ends with `%error`.
    Error,
}

// Command queue item type.
#[repr(i32)]
#[derive(Copy, Clone)]
pub enum cmdq_type {
    CMDQ_COMMAND,
    CMDQ_CALLBACK,
}

/// An item of a command queue: a command, or a callback that runs in the order of the commands.
/// The items are in `ServerState::cmdq_items` by ID. An item is in the queue of a client or in
/// the global queue (`queue`) from `cmdq_append` or `cmdq_insert_after_id` to `cmdq_remove`.
pub struct cmdq_item {
    /// The reference that the item holds on its client from the append to the remove. It is the
    /// first field, so it goes first when the item is dropped (as C gives the client back first).
    client_ref: Option<Held<ClientId>>,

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
    /// The sequence of the item, set when it goes into a queue: an error of a command removes the
    /// later items of its sequence.
    seq: u64,
    /// The first sequence of the run that was appended, which the items inserted later share. A
    /// deferred wait holds the items of one root.
    root: u64,

    number: u32,
    time: time_t,
    guard: CmdqGuard,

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

    /// The event of a key item. It is out of the item while it is offered or handled.
    key: Option<(Box<key_event>, KeyDelivery)>,
}

/// The callback of a queue item. It gets the ID of its item.
type CmdqCallback = Box<dyn FnOnce(CmdqItemId) -> cmd_retval>;

impl cmdq_item {
    /// The item before it is in a queue.
    fn new(name: &'static str, type_: cmdq_type, state: Rc<cmdq_state>) -> Self {
        Self {
            client_ref: None,
            name,
            queue: None,
            next: None,
            client: None,
            target_client: None,
            type_,
            seq: 0,
            root: 0,
            number: 0,
            time: 0,
            guard: CmdqGuard::None,
            flags: 0,
            state,
            source: cmd_find_state::EMPTY,
            target: cmd_find_state::EMPTY,
            cmdlist: None,
            index: 0,
            callback: None,
            key: None,
        }
    }

    /// The command of the item, or none for a callback.
    fn cmd(&self) -> Option<&cmd> {
        self.cmdlist
            .as_ref()
            .and_then(|list| list.cmds.get(self.index))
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

/// True if the item is in the table (it is not removed yet).
pub fn cmdq_item_exists(id: CmdqItemId) -> bool {
    with_item(id, |_| ()).is_some()
}

/// The items of a queue in the order they run, and the item that runs now.
pub struct cmdq_list {
    pub item: Option<CmdqItemId>,
    pub list: VecDeque<CmdqItemId>,
    /// The item that the whole queue waits for.
    waiting: Option<CmdqItemId>,
    /// The roots that wait, each with the item that it waits for. There are few of them.
    deferred: Vec<(u64, CmdqItemId)>,
}

impl cmdq_list {
    pub const fn new() -> Self {
        Self {
            item: None,
            list: VecDeque::new(),
            waiting: None,
            deferred: Vec::new(),
        }
    }

    /// An item does not wait any more (it goes on, or it goes).
    fn forget_wait(&mut self, id: CmdqItemId) {
        if self.waiting == Some(id) {
            self.waiting = None;
        }
        self.deferred.retain(|&(_, item)| item != id);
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
        match client_name_opt(id) {
            None => write!(f, "<{:p}>", id_bits(id)),
            Some(name) => write!(f, "<{}>", _b(&name)),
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

// The readers by ID. They give copies, so the caller holds no borrow of the item. An item that is
// gone has no client, no target, no event and no flags (C reads the freed item).

/// Run `f` on the command of an item. It gives `None`, and `f` does not run, for a callback item
/// and for an item that is gone. The item can go while `f` runs: `f` has a reference of the list
/// of the command, and no table scope is open.
pub fn cmdq_with_cmd<R>(item: CmdqItemId, f: impl FnOnce(&cmd) -> R) -> Option<R> {
    let (list, index) = with_item(item, |item| (item.cmdlist.clone(), item.index))?;
    let list = list?;
    list.cmds.get(index).map(f)
}

/// The client of an item. The client can have no entry any more: use it by ID.
pub fn cmdq_get_client_id(item: CmdqItemId) -> Option<ClientId> {
    with_item(item, |item| item.client).flatten()
}

/// The target client of an item (the client that the command named with `-c` or `-t`).
pub fn cmdq_get_target_client_id(item: CmdqItemId) -> Option<ClientId> {
    with_item(item, |item| item.target_client).flatten()
}

/// The state of an item, with one more reference (the items of a group share it).
pub fn cmdq_get_state_id(item: CmdqItemId) -> Option<Rc<cmdq_state>> {
    with_item(item, |item| Rc::clone(&item.state))
}

/// The target of the command of an item.
pub fn cmdq_get_target_id(item: CmdqItemId) -> cmd_find_state {
    with_item(item, |item| item.target).unwrap_or(cmd_find_state::EMPTY)
}

/// The source of the command of an item.
pub fn cmdq_get_source_id(item: CmdqItemId) -> cmd_find_state {
    with_item(item, |item| item.source).unwrap_or(cmd_find_state::EMPTY)
}

/// The current state of the state of an item. The commands of a group share it: a command that
/// sets it changes it for the later commands.
pub fn cmdq_get_current_id(item: CmdqItemId) -> cmd_find_state {
    with_item(item, |item| item.state.current.get()).unwrap_or(cmd_find_state::EMPTY)
}

/// Set the current state of the state of an item (C writes the state in place). An item that is
/// gone changes nothing.
pub fn cmdq_set_current_id(item: CmdqItemId, current: cmd_find_state) {
    with_item(item, |item| item.state.current.set(current));
}

/// The key event of the state of an item.
pub fn cmdq_get_event_id(item: CmdqItemId) -> Option<key_event> {
    with_item(item, |item| item.state.event.borrow().clone())
}

/// The flags of the state of an item.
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

    /// A copy of the key event: it does not own the client reference, and it shares the bytes.
    pub event: RefCell<key_event>,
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
        let event = event.cloned().unwrap_or(key_event {
            client: None,
            key: KEYC_NONE,
            m: mouse_event::default(),
            buf: None,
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
            event: RefCell::new(event),
            current: Cell::new(current),
        }
    }

    /// A new state with the flags and the event of this one, and `current` (or the current
    /// state of this one) as the current state.
    pub fn copy(&self, current: Option<&cmd_find_state>) -> Self {
        let own = self.current.get();
        Self::new(
            Some(current.unwrap_or(&own)),
            Some(&self.event.borrow()),
            self.flags,
        )
    }

    /// Add a format with a value of bytes (they stay as they are).
    pub fn add_format_bytes(&mut self, key: &'static str, value: &[u8]) {
        self.formats_mut().add_bytes(key, value);
    }

    /// Add the formats of a tree.
    pub fn add_formats(&mut self, ft: &FormatTree) {
        self.formats_mut().merge(ft);
    }

    fn formats_mut(&mut self) -> &mut FormatTree {
        self.formats
            .get_or_insert_with(|| FormatTree::new(None, None, FORMAT_NONE, format_flags::empty()))
    }
}

/// Add the name of the command of an item and the formats of its state to a format tree.
///
/// An item that is gone adds nothing.
pub fn cmdq_merge_formats(item: CmdqItemId, ft: &mut format_tree) {
    with_item(item, |item| {
        if let Some(cmd) = item.cmd() {
            ft.add_value("command", cmd.entry.name.to_string().into_bytes());
        }

        if let Some(formats) = &item.state.formats {
            ft.merge(formats.tree());
        }
    });
}

/// Queue the commands of a parsed list at the end of the queue of a client (`None` for the global
/// queue). The items share `state`, and they hold the list, so the caller keeps no reference of its
/// own. It gives the last item of the queue.
pub fn cmdq_append_list(
    client: Option<ClientId>,
    cmdlist: &Rc<cmd_list>,
    state: &Rc<cmdq_state>,
) -> Option<CmdqItemId> {
    let first = cmdq_new_commands(cmdlist, Some(state));
    cmdq_append_id(client, first)
}

/// Append an item and the items that follow it in its chain to the queue of a client (`None` for
/// the global queue). Each item takes a reference to the client. It gives the last item that it
/// appended.
pub fn cmdq_append_id(client: Option<ClientId>, first: CmdqItemId) -> Option<CmdqItemId> {
    cmdq_insert(client, client, None, first)
}

/// Insert an item and the items that follow it in its chain after an item of a queue. The items
/// have the client and the queue of `after`, and each takes a reference to the client. It gives
/// the last item that it inserted.
pub fn cmdq_insert_after_id(after: CmdqItemId, first: CmdqItemId) -> Option<CmdqItemId> {
    let (client, queue) = with_item(after, |item| (item.client, item.queue))?;
    cmdq_insert(client, queue, Some(after), first)
}

/// Put a chain of items in a queue, at the end or behind `after`, and give each one its sequence:
/// the first item and each command that starts a sequence of its list begin a new one. The chain
/// is taken apart. It gives the last item that it put there.
fn cmdq_insert(
    client: Option<ClientId>,
    queue: Option<ClientId>,
    mut after: Option<CmdqItemId>,
    first: CmdqItemId,
) -> Option<CmdqItemId> {
    let __func__ = "cmdq_insert";

    // The place of the first item behind `after`. The next items go after it, one by one.
    let mut place = after.and_then(|after| {
        with_queue(queue, |queue| {
            queue.list.iter().position(|&id| id == after).map(|p| p + 1)
        })
    });

    // The items behind `after` share its root; an appended run has its first sequence as root.
    let mut root = after.and_then(|after| with_item(after, |item| item.root));
    let mut seq = None;
    let mut cur = Some(first);
    while let Some(id) = cur {
        // The item is gone: C reads a freed item here.
        let Some(starts) = with_item(id, |item| item.cmd().is_some_and(|c| c.starts_sequence))
        else {
            break;
        };
        let number = match seq {
            Some(number) if !starts => number,
            _ => CMDQ_NEXT_SEQ.fetch_add(1, atomic::Ordering::Relaxed),
        };
        seq = Some(number);
        let root = *root.get_or_insert(number);
        // The reference is made outside the scope of the item.
        let held = client.map(|c| Held::new(c, __func__));
        cur = with_item_mut(id, |item| {
            item.client = client;
            item.client_ref = held;
            item.queue = queue;
            item.seq = number;
            item.root = root;
            item.next.take()
        })
        .flatten();
        with_queue(queue, |queue| match place {
            Some(p) if p <= queue.list.len() => queue.list.insert(p, id),
            _ => queue.list.push_back(id),
        });
        place = place.map(|p| p + 1);
        log_debug!(
            "{} {}: {} sequence {}",
            __func__,
            QueueName(client),
            LogItem(id),
            number
        );

        after = Some(id);
    }
    after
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
    // A session or window that is gone gives the hook no target.
    if let Some(current) = current.filter(|c| c.is_valid()) {
        event_payload_set_target(&mut ep, current);
    }
    event_payload_set_cmdq_item_id(&mut ep, "_cmdq_item", item);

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

/// Let a waiting item go on: the queue takes it at its next run. An item that is gone is left
/// alone.
pub fn cmdq_continue_id(id: CmdqItemId) {
    match with_item(id, |item| item.guard) {
        None | Some(CmdqGuard::None) => (),
        Some(CmdqGuard::Error) => cmdq_close_guard(id, c"error"),
        Some(CmdqGuard::Pending | CmdqGuard::Open) => cmdq_close_guard(id, c"end"),
    }
    let Some(queue) = with_item(id, |item| item.queue) else {
        return;
    };
    with_queue(queue, |queue| queue.forget_wait(id));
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
        queue.forget_wait(id);
    });
    let Some(mut item) = with_state(|st| st.cmdq_items.remove(id)) else {
        return;
    };

    // The scopes are over: the drop of a client reference can free a client at the loop.
    drop(item.get_mut().client_ref.take());
    drop(item.get_mut().cmdlist.take());
    // The item drops its reference of the state here.
}

/// Remove the rest of a failed sequence: the later items of the queue that are in the sequence of
/// an item.
pub fn cmdq_remove_sequence_id(id: CmdqItemId) {
    let Some((seq, queue)) = with_item(id, |i| (i.seq, i.queue)) else {
        return;
    };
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
        if with_item(this, |i| i.seq) == Some(seq) {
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
            cmd.entry.name,
            cmdq_type::CMDQ_COMMAND,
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
    let Some((client, key)) = with_item(item, |item| (item.client, item.state.event.borrow().key))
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
                let name = client_name_of(&c.name);
                (name.to_vec(), c.peer, c.session.is_some())
            })
        })
    });
    let Some((name, peer, has_session)) = client else {
        server_add_message!("command: {}", _b(&tmp));
        return;
    };

    // The user of the peer, if it is not the user of the server.
    let mut user = String::new();
    if let Some(uid) = peer.and_then(proc_peer_uid)
        && uid != uid_t::MAX
        && uid != crate::sys::getuid()
    {
        user = match crate::libc::user_name(uid) {
            Some(name) => format!("[{}]", _b(&name)),
            None => "[unknown]".to_string(),
        };
    }

    if has_session && key != KEYC_NONE {
        let key = key_string_lookup_key(key, 0);
        server_add_message!("{}{} key {}: {}", _b(&name), user, _b(&key), _b(&tmp));
    } else {
        server_add_message!("{}{} command: {}", _b(&name), user, _b(&tmp));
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
    let Some((saved, list, index, seq, state_flags)) = with_item(id, |item| {
        (
            item.client,
            item.cmdlist.clone(),
            item.index,
            item.seq,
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
            log_debug!("{} {}: ({}) {}", __func__, name, seq, _b(&cmd.print()));
        }

        if entry.flags.intersects(cmd_flag::CMD_DEFERGUARD)
            && saved.is_some_and(|c| client_flags_of(c).intersects(client_flag::CONTROL))
        {
            with_item_mut(id, |item| item.guard = CmdqGuard::Pending);
        } else {
            cmdq_guard_id(id, c"begin", control);
        }

        // Also the commands that a control client of a read-only client runs through others.
        if control
            && saved.is_some_and(|c| client_flags_of(c).intersects(client_flag::READONLY))
            && !entry.flags.intersects(cmd_flag::CMD_READONLY)
        {
            cmdq_error_id!(id, "client is read-only");
            retval = cmd_retval::CMD_RETURN_ERROR;
            break 'out;
        }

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

        let CmdExec::Safe(exec) = entry.exec;
        retval = exec(cmd, id);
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
    // A command that waits and has written nothing has its reply at `cmdq_continue_id`.
    if retval.is_wait() && with_item(id, |item| item.guard == CmdqGuard::Pending) == Some(true) {
        return retval;
    }

    if retval == cmd_retval::CMD_RETURN_ERROR {
        let fs = cmdq_hook_state(id, saved);
        cmdq_insert_hook_id(id, fs.as_ref(), format_args!("command-error"));
        cmdq_close_guard(id, c"error");
    } else {
        cmdq_close_guard(id, c"end");
    }
    retval
}

/// Write the `%begin` of a deferred reply, if it is not written yet.
fn cmdq_open_guard(id: CmdqItemId) {
    let Some((CmdqGuard::Pending, state_flags)) =
        with_item(id, |item| (item.guard, item.state.flags))
    else {
        return;
    };
    with_item_mut(id, |item| item.guard = CmdqGuard::Open);
    let control = state_flags.intersects(cmdq_state_flags::CMDQ_STATE_CONTROL);
    cmdq_guard_id(id, c"begin", control);
}

/// End the reply of a command, with a `%begin` first if it was deferred and the reply is empty.
fn cmdq_close_guard(id: CmdqItemId, guard: &CStr) {
    cmdq_open_guard(id);
    let Some(state_flags) = with_item(id, |item| item.state.flags) else {
        return;
    };
    let control = state_flags.intersects(cmdq_state_flags::CMDQ_STATE_CONTROL);
    cmdq_guard_id(id, guard, control);
    with_item_mut(id, |item| item.guard = CmdqGuard::None);
}

/// Make an item in the slab that is not in a queue yet. The caller sets its state, command and
/// callback.
fn cmdq_new_item(name: &'static str, type_: cmdq_type, state: Rc<cmdq_state>) -> CmdqItemId {
    let id = with_state(|st| st.cmdq_items.reserve());
    let item = Box::new(cmdq_item::new(name, type_, state));
    with_state(|st| st.cmdq_items.insert(id, item));
    id
}

/// Make an item that runs a callback in the order of the commands. The callback runs once, and
/// it owns what it uses: that goes with it after the call, or if the item is removed before. The
/// item has a state of its own and is not in a queue yet.
pub fn cmdq_new_callback(
    name: &'static str,
    callback: impl FnOnce(CmdqItemId) -> cmd_retval + 'static,
) -> CmdqItemId {
    let state = Rc::new(cmdq_state::new(None, None, cmdq_state_flags::empty()));
    let id = cmdq_new_item(name, cmdq_type::CMDQ_CALLBACK, state);
    with_state(|st| {
        st.cmdq_items
            .with_mut(id, |item| item.callback = Some(Box::new(callback)))
    });
    id
}

/// Make the item of a key. The item owns the event: it goes with the item if the item is
/// removed before it ran.
pub fn cmdq_new_key(event: Box<key_event>) -> CmdqItemId {
    let id = cmdq_new_callback("server_client_key_callback", |item| {
        match cmdq_take_key(item) {
            Some((mut event, delivered)) => server_client_key_callback(item, &mut event, delivered),
            None => cmd_retval::CMD_RETURN_NORMAL,
        }
    });
    cmdq_put_key(id, event, KeyDelivery::NotOffered);
    id
}

fn cmdq_take_key(id: CmdqItemId) -> Option<(Box<key_event>, KeyDelivery)> {
    with_state(|st| st.cmdq_items.with_mut(id, |item| item.key.take())).flatten()
}

fn cmdq_put_key(id: CmdqItemId, event: Box<key_event>, delivered: KeyDelivery) {
    with_state(|st| {
        st.cmdq_items
            .with_mut(id, |item| item.key = Some((event, delivered)))
    });
}

/// Mark an item that waits for a prompt.
pub fn cmdq_set_prompt_id(id: CmdqItemId) {
    with_state(|st| st.cmdq_items.with_mut(id, |item| item.flags |= CMDQ_PROMPT));
}

/// True if the root of an item waits.
fn cmdq_is_deferred(queue: Option<ClientId>, id: CmdqItemId) -> bool {
    let Some(root) = with_item(id, |item| item.root) else {
        return false;
    };
    with_queue(queue, |q| q.deferred.iter().any(|&(r, _)| r == root))
}

/// The item that the queue waits for, or the first item whose root does not wait.
fn cmdq_next_item(queue: Option<ClientId>) -> Option<CmdqItemId> {
    let (first, deferred) = with_queue(queue, |q| {
        (
            q.waiting.or_else(|| q.list.front().copied()),
            q.waiting.is_none() && !q.deferred.is_empty(),
        )
    });
    if !deferred {
        return first;
    }
    let items: Vec<CmdqItemId> = with_queue(queue, |q| q.list.iter().copied().collect());
    items.into_iter().find(|&id| !cmdq_is_deferred(queue, id))
}

/// True if a queue can let one root wait: it is the queue of an attached client that is not a
/// control client. The global queue and the other clients wait as a whole.
fn cmdq_can_defer(queue: Option<ClientId>) -> bool {
    queue.is_some_and(|c| {
        with_state(|st| {
            st.clients.with_any(c, |c| {
                client_session_id(c).is_some() && !c.flags.intersects(client_flag::CONTROL)
            })
        }) == Some(true)
    })
}

/// The next key behind a prompt that has not been offered to it, not a key of a root that waits.
/// None if `prompt` does not wait for a prompt, or if another waiting item comes first.
fn cmdq_prompt_key(queue: Option<ClientId>, prompt: CmdqItemId) -> Option<CmdqItemId> {
    if with_item(prompt, |item| item.flags & CMDQ_PROMPT == 0) != Some(false) {
        return None;
    }
    let behind: Vec<CmdqItemId> = with_queue(queue, |q| {
        q.list
            .iter()
            .skip_while(|&&id| id != prompt)
            .skip(1)
            .copied()
            .collect()
    });
    for id in behind {
        if cmdq_is_deferred(queue, id) {
            continue;
        }
        let (waiting, offer) = with_item(id, |item| {
            (
                item.flags & CMDQ_WAITING != 0,
                matches!(item.key, Some((_, KeyDelivery::NotOffered))),
            )
        })?;
        if waiting {
            return None;
        }
        if offer {
            return Some(id);
        }
    }
    None
}

/// Offer a queued key to what its client has open. True if it was used.
fn cmdq_offer_key(queue: Option<ClientId>, id: CmdqItemId) -> bool {
    let Some((event, _)) = cmdq_take_key(id) else {
        return false;
    };
    let delivered = match event.client.or(queue) {
        Some(c) if server_client_offer_key(c, &event, KeyDelivery::NotOffered) => {
            KeyDelivery::Consumed
        }
        _ => KeyDelivery::NotConsumed,
    };
    cmdq_put_key(id, event, delivered);
    delivered == KeyDelivery::Consumed
}

/// Run the callback of an item. An item that has none (or is gone) does nothing.
fn cmdq_fire_callback(id: CmdqItemId) -> cmd_retval {
    let callback = with_state(|st| st.cmdq_items.with_mut(id, |item| item.callback.take()));
    match callback.flatten() {
        Some(callback) => callback(id),
        None => cmd_retval::CMD_RETURN_NORMAL,
    }
}

/// Run the items of a queue (`None` for the global queue) in order, until the queue waits, or no
/// item is left that can run. The next item is found again at each step, as the commands add and
/// remove items and the waits change. A prompt that the queue waits for can take the keys behind
/// it; a key that it does not use keeps its place. It gives the number of items that ran.
pub fn cmdq_next_in(queue: Option<ClientId>) -> u32 {
    let __func__ = "cmdq_next";
    let mut items = 0;
    let name = QueueName(queue);

    let (empty, waiting) = with_queue(queue, |q| (q.list.is_empty(), q.waiting));
    // Too noisy to log that the queue is empty or that it waits.
    let quiet = waiting.and_then(|item| {
        with_item(item, |item| {
            item.flags & (CMDQ_WAITING | CMDQ_PROMPT) == CMDQ_WAITING
        })
    });
    if empty || quiet == Some(true) {
        return 0;
    }

    log_debug!("{} {}: enter", __func__, name);
    loop {
        let item = cmdq_next_item(queue);
        with_queue(queue, |q| q.item = item);
        let Some(mut item) = item else {
            break;
        };
        let Some((mut type_, mut flags)) = with_item(item, |item| (item.type_, item.flags)) else {
            break;
        };
        if flags & CMDQ_WAITING != 0 {
            let Some(key) = cmdq_prompt_key(queue, item) else {
                log_debug!("{} {}: exit (wait)", __func__, name);
                return items;
            };
            if !cmdq_offer_key(queue, key) {
                continue;
            }
            item = key;
            with_queue(queue, |q| q.item = Some(key));
            let Some(found) = with_item(item, |item| (item.type_, item.flags)) else {
                continue;
            };
            (type_, flags) = found;
        }
        log_debug!(
            "{} {}: {} ({}), flags {}",
            __func__,
            name,
            LogItem(item),
            type_ as i32,
            flags
        );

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
                        cmdq_remove_sequence_id(item);
                    }
                    retval
                }
                cmdq_type::CMDQ_CALLBACK => cmdq_fire_callback(item),
            };
            let waits = retval.is_wait();
            with_state(|st| {
                st.cmdq_items.with_mut(item, |item| {
                    item.flags |= CMDQ_FIRED;
                    if waits {
                        item.flags |= CMDQ_WAITING;
                    }
                })
            });

            if waits {
                // The client is looked at after the command ran: it can have attached. An item
                // that is gone holds nothing.
                let Some(root) = with_item(item, |item| item.root) else {
                    continue;
                };
                if retval == cmd_retval::CMD_RETURN_WAIT || !cmdq_can_defer(queue) {
                    with_queue(queue, |q| q.waiting = Some(item));
                    log_debug!("{} {}: exit (wait)", __func__, name);
                    return items;
                }
                with_queue(queue, |q| q.deferred.push((root, item)));
                items += 1;
                continue;
            }
            items += 1;
        }
        cmdq_remove_id(item);
    }
    with_queue(queue, |q| q.item = None);

    log_debug!("{} {}: exit", __func__, name);
    items
}

/// The lost clients whose queue still has items (C `dead_clients`): the server runs these queues
/// too, so that an item that waited when its client went does not keep the client.
pub fn cmdq_dead_clients() -> Vec<ClientId> {
    with_state(|st| {
        st.cmdq_clients
            .borrow()
            .iter()
            .filter(|(id, queue)| {
                let dead = |c: &client| c.flags.intersects(client_flag::DEAD);
                !queue.list.is_empty() && st.clients.with_any(**id, dead) == Some(true)
            })
            .map(|(&id, _)| id)
            .collect()
    })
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

/// Write a guard line (`begin`, `end` or `error`) for an item to its client, if the client is a
/// control client. `flags` is the flag of the line (the control state of the item).
pub fn cmdq_guard_id(item: CmdqItemId, guard: &CStr, flags: bool) {
    let Some((Some(c), time, number)) =
        with_item(item, |item| (item.client, item.time, item.number))
    else {
        return;
    };
    if client_flags_of(c).intersects(client_flag::CONTROL) {
        control_write_guard(c, guard.to_bytes(), time, number, flags as i32);
    }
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

/// Print a message as it is, without a check that it is valid UTF-8: to the standard output of
/// the client of the item, to its control output, or to the view mode of its pane.
pub fn cmdq_print_bytes_id(item: CmdqItemId, msg: &[u8]) {
    cmdq_open_guard(item);
    server_client_print(cmdq_get_client_id(item), true, msg);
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
    cmdq_open_guard(item);
    with_item_mut(item, |item| {
        if item.guard == CmdqGuard::Open {
            item.guard = CmdqGuard::Error;
        }
    });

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
                let name = client_name_of(&client.name);
                (c, client.flags, client.session.is_none(), name.to_vec())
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
            server_add_message_bytes(
                &[b"message: ", file, b":", line.as_bytes(), b": ", text].concat(),
            );
        } else {
            server_add_message_bytes(&[b"message: ", text].concat());
        }
        return;
    };

    if no_session || flags.intersects(client_flag::CONTROL) {
        server_add_message_bytes(&[name.as_slice(), b" message: ", text].concat());
        // C writes the text up to its first NUL.
        let mut line = if flags.intersects(client_flag::UTF8) {
            until_nul(text).to_vec()
        } else {
            utf8_sanitize(until_nul(text))
        };
        if flags.intersects(client_flag::CONTROL) {
            control_write_bytes(c, &line);
        } else {
            line.push(b'\n');
            file_error_bytes(c, &line);
        }
        with_state(|st| st.clients.with_mut_any(c, |client| client.retval = 1));
    } else {
        let mut upper = text.to_vec();
        if let Some(first) = upper.first_mut() {
            first.make_ascii_uppercase();
        }
        status_message_set_id(Some(c), -1, 1, false, false, &upper);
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

    /// An item that records `n` when it runs.
    fn callback(n: usize) -> CmdqItemId {
        cmdq_new_callback("record", move |_| {
            RAN.with_borrow_mut(|ran| ran.push(n));
            cmd_retval::CMD_RETURN_NORMAL
        })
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
            assert!(!cmdq_item_exists(id));
        }
    }

    /// The same list twice in a queue is two sequences: a failure of the first run leaves the
    /// second one.
    #[test]
    fn a_failed_sequence_leaves_the_other_runs_of_its_list() {
        let list = cmd_parse_bytes(b"start-server ; start-server ; start-server", None).unwrap();
        let first = cmdq_new_commands(&list, None);
        cmdq_append_id(None, first);
        cmdq_append_id(None, cmdq_new_commands(&list, None));

        cmdq_remove_sequence_id(first);
        assert_eq!(queue_len(None), 4);
        clear_queue(None);
    }

    fn clear_queue(queue: Option<ClientId>) {
        let ids: Vec<CmdqItemId> = with_queue(queue, |q| q.list.iter().copied().collect());
        for id in ids {
            cmdq_remove_id(id);
        }
    }

    /// A client with a session (`attached`) or without one, with its queue.
    fn client_with_queue(n: u64, attached: bool, flags: client_flag) -> ClientId {
        let id = ClientId(n);
        with_state(|st| {
            st.clients.insert(id, client::new(n), 0);
            st.clients.with_mut_any(id, |c| {
                c.references = 1;
                c.flags = flags;
                c.session = attached.then_some(SessionId(1));
            });
        });
        cmdq_new(id);
        id
    }

    fn waiter(retval: cmd_retval) -> CmdqItemId {
        cmdq_new_callback("wait", move |_| retval)
    }

    fn defer() -> CmdqItemId {
        waiter(cmd_retval::CMD_RETURN_WAIT_DEFER)
    }

    /// Chain two items: they go into a queue as one run.
    fn chain(first: CmdqItemId, second: CmdqItemId) -> CmdqItemId {
        with_item_mut(first, |item| item.next = Some(second));
        first
    }

    /// A deferred wait holds its own root: the items appended with it and the items inserted
    /// behind it wait, the other roots run.
    #[test]
    fn a_deferred_wait_holds_only_its_root() {
        let c = client_with_queue(1, true, client_flag::empty());
        let a = defer();
        cmdq_append_id(Some(c), chain(a, callback(1)));
        cmdq_append_id(Some(c), callback(2));
        assert_eq!(cmdq_next_in(Some(c)), 2);
        assert_eq!(ran(), [2]);
        assert_eq!(cmdq_running_in(Some(c)), None);

        cmdq_insert_after_id(a, callback(3));
        cmdq_append_id(Some(c), callback(4));
        assert_eq!(cmdq_next_in(Some(c)), 1);
        assert_eq!(ran(), [4]);
        assert_eq!(cmdq_next_in(Some(c)), 0);

        cmdq_continue_id(a);
        assert_eq!(cmdq_next_in(Some(c)), 2);
        assert_eq!(ran(), [3, 1]);
        assert_eq!(queue_len(Some(c)), 0);
    }

    /// Each root continues alone, also one that is not at the front.
    #[test]
    fn a_root_behind_another_one_continues() {
        let c = client_with_queue(1, true, client_flag::empty());
        let (a, b) = (defer(), defer());
        cmdq_append_id(Some(c), chain(a, callback(1)));
        cmdq_append_id(Some(c), chain(b, callback(2)));
        assert_eq!(cmdq_next_in(Some(c)), 2);
        assert!(ran().is_empty());

        cmdq_continue_id(b);
        cmdq_next_in(Some(c));
        assert_eq!(ran(), [2]);
        cmdq_continue_id(a);
        cmdq_next_in(Some(c));
        assert_eq!(ran(), [1]);
        assert_eq!(queue_len(Some(c)), 0);
    }

    /// An item that goes while it waits takes its wait with it.
    #[test]
    fn a_removed_waiting_item_holds_nothing() {
        let c = client_with_queue(1, true, client_flag::empty());
        for retval in [
            cmd_retval::CMD_RETURN_WAIT_DEFER,
            cmd_retval::CMD_RETURN_WAIT,
        ] {
            let a = waiter(retval);
            cmdq_append_id(Some(c), chain(a, callback(1)));
            cmdq_next_in(Some(c));
            assert!(ran().is_empty());
            cmdq_remove_id(a);
            assert_eq!(cmdq_next_in(Some(c)), 1);
            assert_eq!(ran(), [1]);
        }
    }

    /// The global queue, a client with no session and a control client wait as a whole.
    #[test]
    fn a_queue_with_no_attached_client_waits_as_a_whole() {
        let detached = client_with_queue(1, false, client_flag::empty());
        let control = client_with_queue(2, true, client_flag::CONTROL);
        for queue in [None, Some(detached), Some(control)] {
            let a = defer();
            cmdq_append_id(queue, a);
            cmdq_append_id(queue, callback(1));
            assert_eq!(cmdq_next_in(queue), 0);
            assert!(ran().is_empty());
            cmdq_continue_id(a);
            assert_eq!(cmdq_next_in(queue), 1);
            assert_eq!(ran(), [1]);
        }
    }

    /// A prompt that waits takes a key behind it, not a key of a root that waits.
    #[test]
    fn a_prompt_takes_no_key_of_a_waiting_root() {
        let key = || {
            cmdq_new_key(Box::new(key_event {
                client: None,
                key: 'a' as key_code,
                m: mouse_event::default(),
                buf: None,
            }))
        };
        let c = client_with_queue(1, true, client_flag::empty());
        let a = defer();
        cmdq_append_id(Some(c), a);
        let prompt = waiter(cmd_retval::CMD_RETURN_WAIT);
        cmdq_set_prompt_id(prompt);
        cmdq_append_id(Some(c), prompt);
        cmdq_next_in(Some(c));

        let (held, free) = (key(), key());
        cmdq_insert_after_id(prompt, free);
        cmdq_insert_after_id(a, held);
        assert_eq!(cmdq_prompt_key(Some(c), prompt), Some(free));
        for id in [a, prompt, held, free] {
            cmdq_remove_id(id);
        }
    }

    /// The queue of a lost client is run while it has items.
    #[test]
    fn a_lost_client_with_items_has_its_queue_run() {
        let live = client_with_queue(1, true, client_flag::empty());
        let lost = client_with_queue(2, true, client_flag::DEAD);
        for c in [live, lost] {
            cmdq_append_id(Some(c), callback(1));
        }
        assert_eq!(cmdq_dead_clients(), [lost]);
        cmdq_next_in(Some(lost));
        assert!(cmdq_dead_clients().is_empty());
        clear_queue(Some(live));
    }

    /// The ID of an item that is gone does not find the item that takes its slot.
    #[test]
    fn id_of_a_removed_item_is_dead() {
        let a = callback(1);
        assert!(cmdq_item_exists(a));

        cmdq_append_id(None, a);
        cmdq_remove_id(a);
        assert!(!cmdq_item_exists(a));
        assert_eq!(queue_len(None), 0);

        let b = callback(2);
        assert_ne!(a, b);
        assert!(!cmdq_item_exists(a));
        assert!(cmdq_item_exists(b));
        cmdq_append_id(None, b);
        cmdq_remove_id(b);
    }

    /// A second `with_mut` on the slab while one runs would give two references to an item.
    #[test]
    #[should_panic(expected = "with_mut: table already borrowed")]
    fn nested_with_mut_on_the_slab_panics() {
        let a = callback(1);
        with_state(|st| {
            st.cmdq_items
                .with_mut(a, |_| st.cmdq_items.with_mut(a, |_| ()))
        });
    }

    /// The slots of the slab are borrowed while a scope runs, so a new item inside it panics.
    #[test]
    #[should_panic(expected = "already borrowed")]
    fn new_item_inside_a_scope_of_the_slab_panics() {
        let a = callback(1);
        with_state(|st| {
            st.cmdq_items.with(a, |_| {
                callback(2);
            })
        });
    }

    /// The remove of an item inside a scope would free an item that the scope holds.
    #[test]
    #[should_panic(expected = "remove: a with or with_mut is active")]
    fn remove_inside_a_scope_of_the_slab_panics() {
        let a = callback(1);
        with_state(|st| st.cmdq_items.with(a, |_| cmdq_remove_id(a)));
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
        let waiter = cmdq_new_callback("wait", |_| cmd_retval::CMD_RETURN_WAIT);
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
        fn record_number(item: CmdqItemId) -> cmd_retval {
            let number = with_item(item, |item| item.number).unwrap_or_default();
            RAN.with_borrow_mut(|ran| ran.push(number as usize));
            cmd_retval::CMD_RETURN_NORMAL
        }

        with_state(|st| st.cmdq_number.set(u32::MAX - 1));
        for _ in 0..4 {
            cmdq_append_id(None, cmdq_new_callback("number", record_number));
        }
        assert_eq!(cmdq_next_in(None), 4);
        assert_eq!(ran(), [u32::MAX as usize, 0, 1, 2]);
    }

    /// A state with no event has no key and no object. A copy keeps the flags and the event, and
    /// the items of a group share one state.
    #[test]
    fn state_copy_and_references() {
        let flags = cmdq_state_flags::CMDQ_STATE_NOHOOKS;
        let state = cmdq_state::new(None, None, flags);
        assert_eq!(state.event.borrow().key, KEYC_NONE);
        assert!(state.current.get().is_empty());

        let copy = state.copy(None);
        assert!(copy.flags == flags);
        assert_eq!(copy.event.borrow().key, KEYC_NONE);

        // The items of a group share the state: a write of one is seen by the other.
        let shared = Rc::new(state);
        let one_id = cmdq_new_item("one", cmdq_type::CMDQ_CALLBACK, Rc::clone(&shared));
        let two_id = cmdq_new_item("two", cmdq_type::CMDQ_CALLBACK, Rc::clone(&shared));
        let mut current = cmd_find_state::EMPTY;
        current.idx = 7;
        cmdq_set_current_id(one_id, current);
        assert_eq!(cmdq_get_current_id(two_id).idx, 7);
        cmdq_remove_id(one_id);
        cmdq_remove_id(two_id);
        assert_eq!(Rc::strong_count(&shared), 1);

        let shared = Rc::new(cmdq_state::new(None, None, flags));
        let item = callback(0);
        assert!(cmdq_get_flags_id(item).is_empty());
        let second = shared.copy(None);
        assert!(second.flags == flags);
        drop(shared);
        cmdq_remove_id(item);
    }
}
