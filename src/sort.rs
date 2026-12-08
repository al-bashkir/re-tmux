// Copyright (c) 2026 Dane Jensen <dhcjensen@gmail.com>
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

//! Sorting of buffers, clients, sessions, windows and panes, shared by the formats, the list
//! commands and the modes. Each `sort_get_*` function collects the objects, builds a small key
//! for each one, and sorts the keys; only the key builders read the core structures.
use std::cmp::Ordering;
use std::rc::Rc;

use crate::*;

/// Sort orders.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum sort_order {
    SORT_ACTIVITY,
    SORT_CREATION,
    SORT_INDEX,
    SORT_MODIFIER,
    SORT_NAME,
    SORT_ORDER,
    SORT_SIZE,
    SORT_Z,
    SORT_END,
}

pub use sort_order::*;

/// The names of the sort orders, as used by -O.
const SORT_ORDER_NAMES: [(sort_order, &str); 8] = [
    (SORT_ACTIVITY, "activity"),
    (SORT_CREATION, "creation"),
    (SORT_INDEX, "index"),
    (SORT_MODIFIER, "modifier"),
    (SORT_NAME, "name"),
    (SORT_ORDER, "order"),
    (SORT_SIZE, "size"),
    (SORT_Z, "z"),
];

/// Other names which -O accepts (a pane has a title, not a name, and a key binding a key, not an
/// index).
const SORT_ORDER_ALIASES: [(sort_order, &str); 2] = [(SORT_NAME, "title"), (SORT_INDEX, "key")];

/// Sort criteria.
#[derive(Copy, Clone)]
pub struct sort_criteria {
    pub order: sort_order,
    pub reversed: bool,
    /// The available sort orders (the O key of a mode goes through them).
    pub order_seq: Option<&'static [sort_order]>,
}

/// Compare two times.
fn cmp_time(a: &timeval, b: &timeval) -> Ordering {
    (a.tv_sec, a.tv_usec).cmp(&(b.tv_sec, b.tv_usec))
}

/// Sort a list of keys with their objects (IDs), then return the objects. `SORT_END` keeps the
/// list as it is, `SORT_ORDER` only reverses it if asked, and any other order is sorted by `cmp`
/// (reversed if asked). The sort is stable.
fn sort_qsort<K, I>(
    mut l: Vec<(K, I)>,
    sort_crit: &sort_criteria,
    cmp: impl Fn(sort_order, &K, &K) -> Ordering,
) -> Vec<I> {
    match sort_crit.order {
        SORT_END => (),
        SORT_ORDER => {
            if sort_crit.reversed {
                l.reverse();
            }
        }
        order => {
            l.sort_by(|a, b| cmp(order, &a.0, &b.0).maybe_reverse(sort_crit.reversed));
        }
    }
    l.into_iter().map(|(_, p)| p).collect()
}

struct buffer_key<'a> {
    name: &'a [u8],
    order: u32,
    size: usize,
}

/// Compare two buffers, by name as the tie breaker.
fn sort_buffer_cmp(order: sort_order, a: &buffer_key<'_>, b: &buffer_key<'_>) -> Ordering {
    match order {
        SORT_NAME => a.name.cmp(b.name),
        // The newest first.
        SORT_CREATION => b.order.cmp(&a.order),
        SORT_SIZE => a.size.cmp(&b.size),
        SORT_ACTIVITY | SORT_INDEX | SORT_MODIFIER | SORT_ORDER | SORT_Z | SORT_END => {
            Ordering::Equal
        }
    }
    .then_with(|| a.name.cmp(b.name))
}

struct client_key<'a> {
    /// A client has no name until it is identified, and sorts first.
    name: Option<&'a [u8]>,
    sx: u32,
    sy: u32,
    creation: timeval,
    activity: timeval,
}

/// Compare two clients, by name as the tie breaker.
fn sort_client_cmp(order: sort_order, a: &client_key<'_>, b: &client_key<'_>) -> Ordering {
    match order {
        SORT_NAME => a.name.cmp(&b.name),
        SORT_SIZE => a.sx.cmp(&b.sx).then_with(|| a.sy.cmp(&b.sy)),
        // The oldest first.
        SORT_CREATION => cmp_time(&a.creation, &b.creation),
        // The most recent first.
        SORT_ACTIVITY => cmp_time(&b.activity, &a.activity),
        SORT_INDEX | SORT_MODIFIER | SORT_ORDER | SORT_Z | SORT_END => Ordering::Equal,
    }
    .then_with(|| a.name.cmp(&b.name))
}

struct session_key<'a> {
    id: u32,
    name: &'a [u8],
    creation: timeval,
    activity: timeval,
}

/// Compare two sessions, by name as the tie breaker.
fn sort_session_cmp(order: sort_order, a: &session_key<'_>, b: &session_key<'_>) -> Ordering {
    match order {
        SORT_INDEX => a.id.cmp(&b.id),
        // The oldest first.
        SORT_CREATION => cmp_time(&a.creation, &b.creation),
        // The most recent first.
        SORT_ACTIVITY => cmp_time(&b.activity, &a.activity),
        SORT_NAME => a.name.cmp(b.name),
        SORT_MODIFIER | SORT_ORDER | SORT_SIZE | SORT_Z | SORT_END => Ordering::Equal,
    }
    .then_with(|| a.name.cmp(b.name))
}

struct pane_key<'a> {
    id: u32,
    active_point: u32,
    /// The index in the window.
    index: u32,
    /// The place in the stacking order (`window_pane_zindex`).
    zindex: u32,
    sx: u32,
    sy: u32,
    title: &'a [u8],
}

/// Compare two panes. Panes have no names, so the title is the tie breaker (and what the name
/// order sorts); the sort is stable, so panes with the same title stay in the order of the window.
fn sort_pane_cmp(order: sort_order, a: &pane_key<'_>, b: &pane_key<'_>) -> Ordering {
    match order {
        SORT_ACTIVITY => a.active_point.cmp(&b.active_point),
        SORT_CREATION => a.id.cmp(&b.id),
        SORT_SIZE => cmp_area(a.sx, a.sy, b.sx, b.sy),
        SORT_INDEX => a.index.cmp(&b.index),
        SORT_NAME => a.title.cmp(b.title),
        SORT_Z => a.zindex.cmp(&b.zindex),
        SORT_MODIFIER | SORT_ORDER | SORT_END => Ordering::Equal,
    }
    .then_with(|| a.title.cmp(b.title))
}

/// Compare two sizes by the number of cells.
fn cmp_area(asx: u32, asy: u32, bsx: u32, bsy: u32) -> Ordering {
    (u64::from(asx) * u64::from(asy)).cmp(&(u64::from(bsx) * u64::from(bsy)))
}

struct winlink_key<'a> {
    idx: i32,
    name: &'a [u8],
    creation: timeval,
    activity: timeval,
    sx: u32,
    sy: u32,
}

/// Compare two winlinks, by window name as the tie breaker.
fn sort_winlink_cmp(order: sort_order, a: &winlink_key<'_>, b: &winlink_key<'_>) -> Ordering {
    match order {
        SORT_INDEX => a.idx.cmp(&b.idx),
        // The oldest first.
        SORT_CREATION => cmp_time(&a.creation, &b.creation),
        // The most recent first.
        SORT_ACTIVITY => cmp_time(&b.activity, &a.activity),
        SORT_NAME => a.name.cmp(b.name),
        SORT_SIZE => cmp_area(a.sx, a.sy, b.sx, b.sy),
        SORT_MODIFIER | SORT_ORDER | SORT_Z | SORT_END => Ordering::Equal,
    }
    .then_with(|| a.name.cmp(b.name))
}

struct key_binding_key<'a> {
    key: key_code,
    table: &'a [u8],
}

/// Compare two ASCII strings without regard to case, as strcasecmp.
fn cmp_ignore_case(a: &[u8], b: &[u8]) -> Ordering {
    a.iter()
        .map(u8::to_ascii_lowercase)
        .cmp(b.iter().map(u8::to_ascii_lowercase))
}

/// Compare two key bindings, by table name and then key as the tie breakers (without them the
/// order of bindings which compare equal would depend on the sort).
fn sort_key_binding_cmp(
    order: sort_order,
    a: &key_binding_key<'_>,
    b: &key_binding_key<'_>,
) -> Ordering {
    match order {
        SORT_INDEX => a.key.cmp(&b.key),
        SORT_MODIFIER => (a.key & KEYC_MASK_MODIFIERS).cmp(&(b.key & KEYC_MASK_MODIFIERS)),
        SORT_NAME => cmp_ignore_case(a.table, b.table),
        SORT_ACTIVITY | SORT_CREATION | SORT_ORDER | SORT_SIZE | SORT_Z | SORT_END => {
            Ordering::Equal
        }
    }
    .then_with(|| cmp_ignore_case(a.table, b.table))
    .then_with(|| a.key.cmp(&b.key))
}

// A sort copies the values that its keys read out of the tables (a snapshot of each object), and
// builds the keys from the copies: no table is borrowed while the sort runs, and the objects are
// found again by ID.

/// The values of a winlink that its key reads.
struct winlink_snap {
    idx: i32,
    name: Vec<u8>,
    creation: timeval,
    activity: timeval,
    sx: u32,
    sy: u32,
}

impl winlink_snap {
    /// The values of a winlink, or none if it has no window.
    fn of(wl: WinlinkId) -> Option<Self> {
        let idx = winlink_idx(wl)?;
        let w = winlink_window(wl)?;
        with_state(|st| {
            st.windows.with_any(w, |w| Self {
                idx,
                name: w.name_bytes().to_vec(),
                creation: w.creation_time,
                activity: w.activity_time,
                sx: w.sx,
                sy: w.sy,
            })
        })
    }

    fn key(&self) -> winlink_key<'_> {
        winlink_key {
            idx: self.idx,
            name: &self.name,
            creation: self.creation,
            activity: self.activity,
            sx: self.sx,
            sy: self.sy,
        }
    }
}

/// The values of a pane that its key reads.
struct pane_snap {
    id: u32,
    active_point: u32,
    index: u32,
    zindex: u32,
    sx: u32,
    sy: u32,
    title: Vec<u8>,
}

impl pane_snap {
    /// The values of a pane, or none if the pane is gone. The numbers are those of the window
    /// that has the pane (0 if it is in none).
    fn of(wp: PaneId) -> Option<Self> {
        let (index, _) = window_pane_index_id(wp);
        let (zindex, _) = window_pane_zindex_id(wp);
        with_state(|st| {
            st.panes.with_any(wp, |p| Self {
                id: p.id,
                active_point: p.active_point,
                index,
                zindex,
                sx: p.sx,
                sy: p.sy,
                // SAFETY: the screen of a pane is its own screen or the screen of a mode of it,
                // valid while the pane is.
                title: unsafe { (*p.screen).title() }.to_vec(),
            })
        })
    }

    fn key(&self) -> pane_key<'_> {
        pane_key {
            id: self.id,
            active_point: self.active_point,
            index: self.index,
            zindex: self.zindex,
            sx: self.sx,
            sy: self.sy,
            title: &self.title,
        }
    }
}

/// The values of a session that its key reads.
struct session_snap {
    id: u32,
    name: Vec<u8>,
    creation: timeval,
    activity: timeval,
}

impl session_snap {
    /// The values of a live session, or none.
    fn of(s: SessionId) -> Option<Self> {
        with_state(|st| {
            st.sessions.with(s, |s| Self {
                id: s.id,
                name: s.name.as_bytes().to_vec(),
                creation: s.creation_time,
                activity: s.activity_time,
            })
        })
    }

    fn key(&self) -> session_key<'_> {
        session_key {
            id: self.id,
            name: &self.name,
            creation: self.creation,
            activity: self.activity,
        }
    }
}

/// The values of a client that its key reads.
struct client_snap {
    name: Option<Vec<u8>>,
    sx: u32,
    sy: u32,
    creation: timeval,
    activity: timeval,
}

impl client_snap {
    /// The values of a live client that is attached, or none.
    fn of_attached(c: ClientId) -> Option<Self> {
        with_state(|st| {
            st.clients.with(c, |c| {
                if c.flags.intersects(CLIENT_UNATTACHEDFLAGS)
                    || !c.flags.intersects(client_flag::ATTACHED)
                {
                    return None;
                }
                Some(Self {
                    // SAFETY: the name of a client is null or a C string that lives as long as the
                    // client.
                    name: unsafe { cstr_bytes(c.name) }.map(<[u8]>::to_vec),
                    sx: c.tty.sx,
                    sy: c.tty.sy,
                    creation: c.creation_time,
                    activity: c.activity_time,
                })
            })
        })
        .flatten()
    }

    fn key(&self) -> client_key<'_> {
        client_key {
            name: self.name.as_deref(),
            sx: self.sx,
            sy: self.sy,
            creation: self.creation,
            activity: self.activity,
        }
    }
}

/// The values of a paste buffer that its key reads.
struct buffer_snap {
    name: String,
    order: u32,
    size: usize,
}

impl buffer_snap {
    fn key(&self) -> buffer_key<'_> {
        buffer_key {
            name: self.name.as_bytes(),
            order: self.order,
            size: self.size,
        }
    }
}

/// The values of a key binding that its key reads (the name of the table is shared by the
/// bindings of the table).
struct key_binding_snap {
    key: key_code,
    table: Rc<[u8]>,
}

impl key_binding_snap {
    fn key(&self) -> key_binding_key<'_> {
        key_binding_key {
            key: self.key,
            table: &self.table,
        }
    }
}

/// Go to the next sort order of the list.
pub fn sort_next_order(sort_crit: &mut sort_criteria) {
    let Some(seq) = sort_crit.order_seq else {
        return;
    };
    let next = match seq.iter().position(|&o| o == sort_crit.order) {
        Some(i) if i + 1 < seq.len() => i + 1,
        _ => 0,
    };
    if let Some(&order) = seq.get(next) {
        sort_crit.order = order;
    }
}

/// Use `seq` as the list of orders; `SORT_END`, which is no order at all, becomes the first.
pub fn sort_use_order_seq(sort_crit: &mut sort_criteria, seq: &'static [sort_order]) {
    sort_crit.order_seq = Some(seq);
    if sort_crit.order == SORT_END
        && let Some(&first) = seq.first()
    {
        sort_crit.order = first;
    }
}

/// The sort order for a name (the argument of -O) or `SORT_END`.
pub fn sort_order_from_string(order: Option<&str>) -> sort_order {
    let Some(order) = order else {
        return SORT_END;
    };
    SORT_ORDER_NAMES
        .iter()
        .chain(&SORT_ORDER_ALIASES)
        .find(|(_, name)| name.eq_ignore_ascii_case(order))
        .map_or(SORT_END, |&(o, _)| o)
}

/// The name of a sort order, none for `SORT_END`.
pub fn sort_order_to_string(order: sort_order) -> Option<&'static str> {
    SORT_ORDER_NAMES
        .iter()
        .find(|&&(o, _)| o == order)
        .map(|&(_, name)| name)
}

/// The sort criteria of a command: the order is the argument of -O, reversed is -r. An argument
/// that is not UTF-8 is no order.
pub fn sort_criteria_of_args(args: &args) -> sort_criteria {
    let order = args
        .flag_values(b'O')
        .last()
        .and_then(args_value::as_bytes)
        .and_then(|order| std::str::from_utf8(order).ok());
    sort_criteria {
        order: sort_order_from_string(order),
        reversed: args.has(b'r'),
        order_seq: None,
    }
}

/// The sort criteria of a command, or `None` after an error for an unknown -O.
pub fn sort_criteria_of_args_checked(args: &args, item: CmdqItemId) -> Option<sort_criteria> {
    let sort_crit = sort_criteria_of_args(args);
    if sort_crit.order == SORT_END && args.has(b'O') {
        cmdq_error_id!(item, "invalid sort order");
        return None;
    }
    Some(sort_crit)
}

/// `sort_criteria_of_args` (adapter for the commands and the modes that have pointers).
///
/// # Safety
/// `args` is a valid pointer.
pub unsafe fn sort_criteria_from_args(args: *mut args) -> sort_criteria {
    // SAFETY: the caller gives a valid pointer.
    sort_criteria_of_args(unsafe { &*args })
}

/// `sort_criteria_of_args_checked` (adapter for the commands that have pointers).
///
/// # Safety
/// `args` is a valid pointer, and `item` points to an item that is in a queue.
pub unsafe fn sort_criteria_from_args_checked(
    args: *mut args,
    item: *mut cmdq_item,
) -> Option<sort_criteria> {
    // SAFETY: the caller gives a valid pointer and a valid item.
    unsafe { sort_criteria_of_args_checked(&*args, cmdq_item_id_of(item)) }
}

/// Would swapping two windows of the window tree look different? Swapping indexes does not change
/// the position of a window if the tree is not sorted by index. A winlink that is gone, or that has
/// no window, does not change the tree.
pub fn sort_would_window_tree_swap_ids(
    sort_crit: &sort_criteria,
    wla: WinlinkId,
    wlb: WinlinkId,
) -> bool {
    let (Some(a), Some(b)) = (winlink_snap::of(wla), winlink_snap::of(wlb)) else {
        return false;
    };
    would_swap(sort_crit.order, &a.key(), &b.key())
}

/// `sort_would_window_tree_swap_ids` for two winlink pointers (adapter for the window tree).
///
/// # Safety
/// `wla` and `wlb` are valid winlinks.
pub unsafe fn sort_would_window_tree_swap(
    sort_crit: &sort_criteria,
    wla: *mut winlink,
    wlb: *mut winlink,
) -> bool {
    // SAFETY: the caller gives valid winlinks.
    let (a, b) = unsafe { (winlink_id_of(wla), winlink_id_of(wlb)) };
    sort_would_window_tree_swap_ids(sort_crit, a, b)
}

/// The test of `sort_would_window_tree_swap` for two keys.
fn would_swap(order: sort_order, a: &winlink_key<'_>, b: &winlink_key<'_>) -> bool {
    order != SORT_INDEX && sort_winlink_cmp(order, a, b) != Ordering::Equal
}

/// The names of the buffers, sorted.
pub fn sort_get_buffer_names(sort_crit: &sort_criteria) -> Vec<String> {
    let l = with_paste(|store| {
        let mut l = Vec::new();
        let mut after = None;
        while let Some(pb) = store.walk(after) {
            after = Some(pb.order);
            let snap = buffer_snap {
                name: pb.name.clone(),
                order: pb.order,
                size: pb.data.len(),
            };
            l.push((snap, pb.name.clone()));
        }
        l
    });
    sort_qsort(l, sort_crit, |o, a, b| {
        sort_buffer_cmp(o, &a.key(), &b.key())
    })
}

/// The buffers, sorted (adapter for the commands and the modes that use buffer pointers).
///
/// # Safety
/// The buffers are valid until one is deleted or replaced.
pub unsafe fn sort_get_buffers(sort_crit: &sort_criteria) -> Vec<*mut paste_buffer> {
    sort_get_buffer_names(sort_crit)
        .iter()
        .map(|name| paste_get_name(Some(name)))
        .collect()
}

/// The IDs of the attached clients, sorted.
pub fn sort_get_client_ids(sort_crit: &sort_criteria) -> Vec<ClientId> {
    let l = all_client_ids()
        .filter_map(|c| client_snap::of_attached(c).map(|snap| (snap, c)))
        .collect();
    sort_qsort(l, sort_crit, |o, a, b| {
        sort_client_cmp(o, &a.key(), &b.key())
    })
}

/// The clients, sorted (adapter for the commands and the modes that use client pointers).
///
/// # Safety
/// The clients are valid until one is freed.
pub unsafe fn sort_get_clients(sort_crit: &sort_criteria) -> Vec<*mut client> {
    sort_get_client_ids(sort_crit)
        .into_iter()
        .map(client_ptr_any)
        .collect()
}

/// The IDs of the sessions, sorted.
pub fn sort_get_session_ids(sort_crit: &sort_criteria) -> Vec<SessionId> {
    let l = all_session_ids()
        .filter_map(|s| session_snap::of(s).map(|snap| (snap, s)))
        .collect();
    sort_qsort(l, sort_crit, |o, a, b| {
        sort_session_cmp(o, &a.key(), &b.key())
    })
}

/// The sessions, sorted (adapter for the commands and the modes that use session pointers).
///
/// # Safety
/// The sessions are valid until one is destroyed.
pub unsafe fn sort_get_sessions(sort_crit: &sort_criteria) -> Vec<*mut session> {
    sort_get_session_ids(sort_crit)
        .into_iter()
        .map(session_ptr)
        .collect()
}

/// The IDs of the panes of a window, sorted.
pub fn sort_get_pane_ids_window(w: WindowId, sort_crit: &sort_criteria) -> Vec<PaneId> {
    let l = window_pane_ids_of(w, PaneList::Panes)
        .into_iter()
        .filter_map(|wp| pane_snap::of(wp).map(|snap| (snap, wp)))
        .collect();
    sort_qsort(l, sort_crit, |o, a, b| sort_pane_cmp(o, &a.key(), &b.key()))
}

/// The panes of a window, sorted (adapter for the modes, the formats and list-panes).
///
/// # Safety
/// `w` is a valid window, and its panes are valid until one is destroyed.
pub unsafe fn sort_get_panes_window(
    w: *mut window,
    sort_crit: &sort_criteria,
) -> Vec<*mut window_pane> {
    // SAFETY: the caller gives a valid window.
    let w = unsafe { window_id_of(w) };
    sort_get_pane_ids_window(w, sort_crit)
        .into_iter()
        .map(pane_ptr_any)
        .collect()
}

/// Sort winlinks (IDs) by their windows.
fn sort_winlink_ids(
    winlinks: impl Iterator<Item = WinlinkId>,
    sort_crit: &sort_criteria,
) -> Vec<WinlinkId> {
    let l = winlinks
        .filter_map(|wl| winlink_snap::of(wl).map(|snap| (snap, wl)))
        .collect();
    sort_qsort(l, sort_crit, |o, a, b| {
        sort_winlink_cmp(o, &a.key(), &b.key())
    })
}

/// The IDs of the winlinks of all the sessions, sorted.
pub fn sort_get_winlink_ids(sort_crit: &sort_criteria) -> Vec<WinlinkId> {
    sort_winlink_ids(all_session_ids().flat_map(session_winlink_ids), sort_crit)
}

/// The winlinks of all the sessions, sorted (adapter for the commands and the modes).
///
/// # Safety
/// The winlinks are valid until one is removed.
pub unsafe fn sort_get_winlinks(sort_crit: &sort_criteria) -> Vec<*mut winlink> {
    sort_get_winlink_ids(sort_crit)
        .into_iter()
        .map(winlink_ptr)
        .collect()
}

/// The IDs of the winlinks of a session, sorted.
pub fn sort_get_winlink_ids_session(s: SessionId, sort_crit: &sort_criteria) -> Vec<WinlinkId> {
    sort_winlink_ids(session_winlink_ids(s), sort_crit)
}

/// The winlinks of a session, sorted (adapter for the commands, the modes and the formats).
///
/// # Safety
/// `s` is a valid session, and its winlinks are valid until one is removed.
pub unsafe fn sort_get_winlinks_session(
    s: *mut session,
    sort_crit: &sort_criteria,
) -> Vec<*mut winlink> {
    // SAFETY: the caller gives a valid session.
    let s = unsafe { session_id_of(s) };
    sort_get_winlink_ids_session(s, sort_crit)
        .into_iter()
        .map(winlink_ptr)
        .collect()
}

/// The key bindings of a table (the table and the key of each), with their values for a sort.
fn key_binding_snaps(table: KeyTableId) -> Vec<(key_binding_snap, (KeyTableId, key_code))> {
    with_state(|st| {
        st.key_tables.with(table, |t| {
            let name: Rc<[u8]> = Rc::from(t.name.as_bytes());
            t.key_bindings
                .keys()
                .map(|&key| {
                    let snap = key_binding_snap {
                        key,
                        table: Rc::clone(&name),
                    };
                    (snap, (table, key))
                })
                .collect()
        })
    })
    .unwrap_or_default()
}

/// Sort key bindings, each by the ID of its table and its key.
fn sort_key_binding_ids(
    l: Vec<(key_binding_snap, (KeyTableId, key_code))>,
    sort_crit: &sort_criteria,
) -> Vec<(KeyTableId, key_code)> {
    sort_qsort(l, sort_crit, |o, a, b| {
        sort_key_binding_cmp(o, &a.key(), &b.key())
    })
}

/// The key bindings of all the tables, sorted: the ID of the table and the key of each.
pub fn sort_get_key_binding_ids(sort_crit: &sort_criteria) -> Vec<(KeyTableId, key_code)> {
    let mut l = Vec::new();
    let mut id = key_tables_first();
    while let Some(table) = id {
        l.extend(key_binding_snaps(table));
        id = key_tables_next(table);
    }
    sort_key_binding_ids(l, sort_crit)
}

/// The key bindings of a table, sorted: the ID of the table and the key of each.
pub fn sort_get_key_binding_ids_table(
    table: KeyTableId,
    sort_crit: &sort_criteria,
) -> Vec<(KeyTableId, key_code)> {
    sort_key_binding_ids(key_binding_snaps(table), sort_crit)
}

/// The key bindings of all the tables, sorted (adapter for list-keys). The bindings are valid
/// until one is removed.
pub fn sort_get_key_bindings(sort_crit: &sort_criteria) -> Vec<*mut key_binding> {
    sort_get_key_binding_ids(sort_crit)
        .into_iter()
        .map(|(table, key)| key_bindings_get(table, key))
        .collect()
}

/// The key bindings of a table, sorted (adapter for list-keys). A null table has none.
///
/// # Safety
/// `table` is null or a valid table, and its bindings are valid until one is removed.
pub unsafe fn sort_get_key_bindings_table(
    table: *mut key_table,
    sort_crit: &sort_criteria,
) -> Vec<*mut key_binding> {
    if table.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller gives a valid table.
    let table = unsafe { key_table_id_of(table) };
    sort_get_key_binding_ids_table(table, sort_crit)
        .into_iter()
        .map(|(table, key)| key_bindings_get(table, key))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ptr::without_provenance_mut;

    use super::*;

    fn tv(sec: i64, usec: i64) -> timeval {
        timeval {
            tv_sec: sec,
            tv_usec: usec as libc::suseconds_t,
        }
    }

    fn crit(order: sort_order, reversed: bool) -> sort_criteria {
        sort_criteria {
            order,
            reversed,
            order_seq: None,
        }
    }

    /// Sort keys with `cmp`; the object of the key at position i is i + 1. Returns those numbers.
    fn sorted<K>(
        keys: Vec<K>,
        sort_crit: &sort_criteria,
        cmp: impl Fn(sort_order, &K, &K) -> Ordering,
    ) -> Vec<usize> {
        let l = keys
            .into_iter()
            .enumerate()
            .map(|(i, k)| (k, without_provenance_mut::<u8>(i + 1)))
            .collect();
        sort_qsort(l, sort_crit, cmp)
            .into_iter()
            .map(<*mut u8>::addr)
            .collect()
    }

    fn buffer(name: &str, order: u32, size: usize) -> buffer_key<'_> {
        buffer_key {
            name: name.as_bytes(),
            order,
            size,
        }
    }

    #[test]
    fn sort_end_keeps_the_list_even_if_reversed() {
        let keys = vec![buffer("b", 0, 0), buffer("a", 1, 0), buffer("c", 2, 0)];
        let order = sorted(keys, &crit(SORT_END, true), sort_buffer_cmp);
        assert_eq!(order, [1, 2, 3]);
    }

    #[test]
    fn sort_order_only_reverses() {
        let keys = || vec![buffer("b", 0, 0), buffer("a", 1, 0), buffer("c", 2, 0)];
        assert_eq!(
            sorted(keys(), &crit(SORT_ORDER, false), sort_buffer_cmp),
            [1, 2, 3]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_ORDER, true), sort_buffer_cmp),
            [3, 2, 1]
        );
        assert_eq!(
            sorted(
                vec![buffer("a", 0, 0)],
                &crit(SORT_ORDER, true),
                sort_buffer_cmp
            ),
            [1]
        );
        assert!(
            sorted(
                Vec::<buffer_key<'_>>::new(),
                &crit(SORT_NAME, true),
                sort_buffer_cmp
            )
            .is_empty()
        );
    }

    #[test]
    fn buffers_by_name_creation_and_size() {
        let keys = || {
            vec![
                buffer("b", 1, 10),
                buffer("a", 2, 30),
                buffer("c", 3, 20),
                buffer("d", 4, 10),
            ]
        };
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, false), sort_buffer_cmp),
            [2, 1, 3, 4]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, true), sort_buffer_cmp),
            [4, 3, 1, 2]
        );
        // The newest first.
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, false), sort_buffer_cmp),
            [4, 3, 2, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, true), sort_buffer_cmp),
            [1, 2, 3, 4]
        );
        // The smallest first; the same size by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_buffer_cmp),
            [1, 4, 3, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, true), sort_buffer_cmp),
            [2, 3, 4, 1]
        );
        // An order which buffers do not have is by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, false), sort_buffer_cmp),
            [2, 1, 3, 4]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, false), sort_buffer_cmp),
            [2, 1, 3, 4]
        );
    }

    fn client<'a>(
        name: Option<&'a str>,
        size: (u32, u32),
        creation: i64,
        activity: i64,
    ) -> client_key<'a> {
        client_key {
            name: name.map(str::as_bytes),
            sx: size.0,
            sy: size.1,
            creation: tv(creation, 0),
            activity: tv(activity, 0),
        }
    }

    #[test]
    fn clients_by_every_order() {
        let keys = || {
            vec![
                client(Some("/dev/b"), (80, 24), 3, 10),
                client(Some("/dev/a"), (80, 40), 1, 30),
                client(Some("/dev/c"), (40, 50), 2, 20),
                client(Some("/dev/d"), (80, 24), 2, 20),
                client(None, (1, 1), 9, 5),
            ]
        };
        // No name sorts first.
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, false), sort_client_cmp),
            [5, 2, 1, 3, 4]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, true), sort_client_cmp),
            [4, 3, 1, 2, 5]
        );
        // Width, then height, then name.
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_client_cmp),
            [5, 3, 1, 4, 2]
        );
        // The oldest first, then by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, false), sort_client_cmp),
            [2, 3, 4, 1, 5]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, true), sort_client_cmp),
            [5, 1, 4, 3, 2]
        );
        // The most recent first, then by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, false), sort_client_cmp),
            [2, 3, 4, 1, 5]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, false), sort_client_cmp),
            [5, 2, 1, 3, 4]
        );
    }

    fn session<'a>(
        id: u32,
        name: &'a str,
        creation: (i64, i64),
        activity: (i64, i64),
    ) -> session_key<'a> {
        session_key {
            id,
            name: name.as_bytes(),
            creation: tv(creation.0, creation.1),
            activity: tv(activity.0, activity.1),
        }
    }

    #[test]
    fn sessions_by_every_order() {
        let keys = || {
            vec![
                session(3, "b", (5, 0), (7, 0)),
                session(1, "c", (5, 0), (9, 5)),
                session(2, "a", (4, 9), (9, 5)),
            ]
        };
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, false), sort_session_cmp),
            [2, 3, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, true), sort_session_cmp),
            [1, 3, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, false), sort_session_cmp),
            [3, 1, 2]
        );
        // The microseconds count; the same time is by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, false), sort_session_cmp),
            [3, 1, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, true), sort_session_cmp),
            [2, 1, 3]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, false), sort_session_cmp),
            [3, 2, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, true), sort_session_cmp),
            [1, 2, 3]
        );
        // Sessions have no size: it is by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_session_cmp),
            [3, 1, 2]
        );
    }

    fn pane<'a>(
        id: u32,
        active_point: u32,
        index: u32,
        size: (u32, u32),
        title: &'a str,
    ) -> pane_key<'a> {
        pane_key {
            id,
            active_point,
            index,
            // The place in the stacking order is the reverse of the index.
            zindex: 2 - index,
            sx: size.0,
            sy: size.1,
            title: title.as_bytes(),
        }
    }

    #[test]
    fn panes_by_every_order() {
        let keys = || {
            vec![
                pane(7, 3, 0, (80, 9), "zebra"),
                pane(5, 3, 1, (80, 8), "apple"),
                pane(6, 1, 2, (40, 20), "apple"),
            ]
        };
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, false), sort_pane_cmp),
            [2, 3, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, true), sort_pane_cmp),
            [1, 3, 2]
        );
        // The same active point is by title.
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, false), sort_pane_cmp),
            [3, 2, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, true), sort_pane_cmp),
            [1, 2, 3]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, false), sort_pane_cmp),
            [1, 2, 3]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, true), sort_pane_cmp),
            [3, 2, 1]
        );
        // The same title stays in the order of the window, also if reversed.
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, false), sort_pane_cmp),
            [2, 3, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, true), sort_pane_cmp),
            [1, 2, 3]
        );
        // The number of cells: 720, 640, 800.
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_pane_cmp),
            [2, 1, 3]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, true), sort_pane_cmp),
            [3, 1, 2]
        );
        // The front pane (the smallest place) first.
        assert_eq!(
            sorted(keys(), &crit(SORT_Z, false), sort_pane_cmp),
            [3, 2, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_Z, true), sort_pane_cmp),
            [1, 2, 3]
        );
    }

    #[test]
    fn size_is_the_area_without_overflow() {
        assert_eq!(cmp_area(2, 3, 3, 2), Ordering::Equal);
        assert_eq!(cmp_area(u32::MAX, u32::MAX, 1, 1), Ordering::Greater);
        assert_eq!(cmp_area(0, u32::MAX, 1, 1), Ordering::Less);
    }

    fn winlink<'a>(idx: i32, name: &'a str, activity: i64) -> winlink_key<'a> {
        winlink_key {
            idx,
            name: name.as_bytes(),
            creation: tv(0, 0),
            activity: tv(activity, 0),
            sx: 0,
            sy: 0,
        }
    }

    #[test]
    fn winlinks_by_creation_and_size() {
        let key = |idx, name, creation: (i64, i64), size: (u32, u32)| winlink_key {
            creation: tv(creation.0, creation.1),
            sx: size.0,
            sy: size.1,
            ..winlink(idx, name, 0)
        };
        let keys = || {
            vec![
                key(0, "c", (5, 0), (80, 24)),
                key(1, "a", (4, 9), (30, 10)),
                key(2, "b", (5, 1), (80, 24)),
                key(3, "d", (4, 9), (80, 24)),
            ]
        };
        // The oldest first (the microseconds count), the same time by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, false), sort_winlink_cmp),
            [2, 4, 1, 3]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, true), sort_winlink_cmp),
            [3, 1, 4, 2]
        );
        // The smallest first, the same size by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_winlink_cmp),
            [2, 3, 1, 4]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, true), sort_winlink_cmp),
            [4, 1, 3, 2]
        );
    }

    #[test]
    fn winlinks_by_index_name_and_activity() {
        let keys = || vec![winlink(2, "b", 1), winlink(0, "c", 3), winlink(1, "a", 1)];
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, false), sort_winlink_cmp),
            [2, 3, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, true), sort_winlink_cmp),
            [1, 3, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, false), sort_winlink_cmp),
            [3, 1, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, true), sort_winlink_cmp),
            [2, 1, 3]
        );
        // The most recent first, the same time by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, false), sort_winlink_cmp),
            [2, 3, 1]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, true), sort_winlink_cmp),
            [1, 3, 2]
        );
        // The same creation time and size: by name.
        assert_eq!(
            sorted(keys(), &crit(SORT_CREATION, false), sort_winlink_cmp),
            [3, 1, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_winlink_cmp),
            [3, 1, 2]
        );
    }

    fn binding<'a>(key: key_code, table: &'a str) -> key_binding_key<'a> {
        key_binding_key {
            key,
            table: table.as_bytes(),
        }
    }

    #[test]
    fn key_bindings_by_every_order() {
        let (ctrl, meta) = (KEYC_CTRL, KEYC_META);
        // The key code is first the modifiers, as keys have them in the high bits.
        let keys = || {
            vec![
                binding(98, "tt"),
                binding(97 | meta, "Tu"),
                binding(97, "Tu"),
                binding(97 | ctrl, "tt"),
                binding(97, "tt"),
            ]
        };
        // By the key code, the same key by the table name without case.
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, false), sort_key_binding_cmp),
            [5, 3, 1, 2, 4]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_INDEX, true), sort_key_binding_cmp),
            [4, 2, 1, 3, 5]
        );
        // By the modifiers, then the table, then the key.
        assert_eq!(
            sorted(keys(), &crit(SORT_MODIFIER, false), sort_key_binding_cmp),
            [5, 1, 3, 2, 4]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_MODIFIER, true), sort_key_binding_cmp),
            [4, 2, 3, 1, 5]
        );
        // By the table (tt before Tu), then the key.
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, false), sort_key_binding_cmp),
            [5, 1, 4, 3, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_NAME, true), sort_key_binding_cmp),
            [2, 3, 4, 1, 5]
        );
        // An order which a key binding does not have is by table, then key.
        assert_eq!(
            sorted(keys(), &crit(SORT_SIZE, false), sort_key_binding_cmp),
            [5, 1, 4, 3, 2]
        );
        assert_eq!(
            sorted(keys(), &crit(SORT_ACTIVITY, false), sort_key_binding_cmp),
            [5, 1, 4, 3, 2]
        );
    }

    #[test]
    fn ignore_case_compare() {
        assert_eq!(cmp_ignore_case(b"tt", b"TU"), Ordering::Less);
        assert_eq!(cmp_ignore_case(b"Tu", b"tt"), Ordering::Greater);
        assert_eq!(cmp_ignore_case(b"Prefix", b"prefix"), Ordering::Equal);
        assert_eq!(cmp_ignore_case(b"ab", b"abc"), Ordering::Less);
        assert_eq!(cmp_ignore_case(b"", b""), Ordering::Equal);
    }

    #[test]
    fn window_tree_swaps_only_windows_which_sort_the_same() {
        // Same name and time: the swap of the indexes keeps the order, in every sort order.
        let a = winlink(0, "w", 1);
        let b = winlink(1, "w", 1);
        for order in [SORT_NAME, SORT_ACTIVITY, SORT_CREATION, SORT_INDEX] {
            assert!(!would_swap(order, &a, &b));
        }
        // Another name or time: the order would change, but not if the tree is by index.
        let c = winlink(2, "x", 1);
        assert!(would_swap(SORT_NAME, &a, &c));
        assert!(!would_swap(SORT_INDEX, &a, &c));
        assert!(would_swap(SORT_ACTIVITY, &a, &winlink(2, "w", 2)));
    }

    #[test]
    fn a_null_table_has_no_key_bindings() {
        // SAFETY: a null table is allowed.
        let l = unsafe { sort_get_key_bindings_table(null_mut(), &crit(SORT_NAME, false)) };
        assert!(l.is_empty());
    }

    #[test]
    fn cstr_bytes_of_null_and_a_string() {
        // SAFETY: a null pointer and a NUL-terminated string.
        unsafe {
            assert_eq!(cstr_bytes(std::ptr::null()), None);
            assert_eq!(cstr_bytes(c"ab".as_ptr().cast()), Some(&b"ab"[..]));
            assert_eq!(cstr_bytes(c"".as_ptr().cast()), Some(&b""[..]));
        }
    }

    #[test]
    fn next_order_goes_round_the_list() {
        static SEQ: [sort_order; 3] = [SORT_CREATION, SORT_NAME, SORT_SIZE];
        let mut c = sort_criteria {
            order: SORT_CREATION,
            reversed: true,
            order_seq: Some(&SEQ),
        };
        sort_next_order(&mut c);
        assert_eq!(c.order, SORT_NAME);
        sort_next_order(&mut c);
        assert_eq!(c.order, SORT_SIZE);
        sort_next_order(&mut c);
        assert_eq!(c.order, SORT_CREATION);
        assert!(c.reversed);
        // An order which is not in the list goes to the first.
        c.order = SORT_INDEX;
        sort_next_order(&mut c);
        assert_eq!(c.order, SORT_CREATION);
        // Without a list, or with an empty one, nothing changes.
        c.order_seq = None;
        c.order = SORT_NAME;
        sort_next_order(&mut c);
        assert_eq!(c.order, SORT_NAME);
        c.order_seq = Some(&[]);
        sort_next_order(&mut c);
        assert_eq!(c.order, SORT_NAME);
    }

    #[test]
    fn use_order_seq_sets_the_first_order_if_none() {
        static SEQ: [sort_order; 2] = [SORT_INDEX, SORT_NAME];
        let mut c = crit(SORT_END, false);
        sort_use_order_seq(&mut c, &SEQ);
        assert_eq!(c.order, SORT_INDEX);
        assert_eq!(c.order_seq, Some(&SEQ[..]));
        // An order which is set stays, even if it is not in the list.
        let mut c = crit(SORT_ACTIVITY, true);
        sort_use_order_seq(&mut c, &SEQ);
        assert_eq!(c.order, SORT_ACTIVITY);
        let mut c = crit(SORT_END, false);
        sort_use_order_seq(&mut c, &[]);
        assert_eq!(c.order, SORT_END);
    }

    #[test]
    fn order_names_round_trip() {
        for (order, name) in SORT_ORDER_NAMES {
            assert_eq!(sort_order_from_string(Some(name)), order);
            assert_eq!(sort_order_from_string(Some(&name.to_uppercase())), order);
            assert_eq!(sort_order_to_string(order), Some(name));
        }
        // An alias gives the order, but the order has its own name.
        for (order, alias) in SORT_ORDER_ALIASES {
            assert_eq!(sort_order_from_string(Some(alias)), order);
            assert_eq!(sort_order_from_string(Some(&alias.to_uppercase())), order);
            assert_ne!(sort_order_to_string(order), Some(alias));
        }
        assert_eq!(sort_order_from_string(Some("Key")), SORT_INDEX);
        assert_eq!(sort_order_from_string(Some("time")), SORT_END);
        assert_eq!(sort_order_from_string(Some("")), SORT_END);
        assert_eq!(sort_order_from_string(None), SORT_END);
        assert_eq!(sort_order_to_string(SORT_END), None);
    }
}
