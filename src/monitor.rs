// Copyright (c) 2026 Nicholas Marriott <nicm@users.sourceforge.net>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//! The subscriptions of a client (control mode) and of a hook (`-B`). A set checks its
//! subscriptions once a second and reports a value that changed. The sets are in a table by ID:
//! the timer gets the ID and looks the set up when it runs. The pointer functions at the end are
//! the adapters for the code that holds a `*mut monitor_set` (`hooks.rs`, `control.rs`); they are
//! the only unsafe code of the file.
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::CString;

use crate::*;

/// Internal ID of a monitor set, from a counter that never repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MonitorId(u64);

impl IdBits for MonitorId {
    fn to_bits(self) -> u64 {
        self.0
    }

    fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

/// The last value of a subscription for one pane or window (of one winlink), and the scan of
/// the all-panes and all-windows types that saw it last.
#[derive(Default)]
struct MonitorLast {
    last: Option<Vec<u8>>,
    generation: u32,
}

/// Subscription.
struct MonitorItem {
    format: Vec<u8>,

    type_: monitor_type,
    id: u32,
    flags: u32,

    last: Option<Vec<u8>>,
    /// By pane ID and window index.
    panes: BTreeMap<(u32, u32), MonitorLast>,
    /// By window ID and window index.
    windows: BTreeMap<(u32, u32), MonitorLast>,

    fire_count: u32,
    fire_time: time_t,
}

impl MonitorItem {
    fn new(type_: monitor_type, id: i32, format: &[u8], flags: u32) -> Self {
        Self {
            format: format.to_vec(),
            type_,
            id: id as u32,
            flags,
            last: None,
            panes: BTreeMap::new(),
            windows: BTreeMap::new(),
            fire_count: 0,
            fire_time: 0,
        }
    }
}

/// Monitored subscription set.
struct MonitorSet {
    client: Option<ClientId>,
    /// The session of a set that has no client. The set holds a reference to it.
    session: Option<SessionId>,
    cb: monitor_cb,
    data: *mut c_void,

    /// The subscriptions by name (the order of the bytes, as `strcmp` gives it).
    items: BTreeMap<Vec<u8>, MonitorItem>,
    timer: Timer,
    generation: u32,
}

thread_local! {
    /// The sets of the server, by ID.
    static SETS: RefCell<BTreeMap<MonitorId, MonitorSet>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT_SET: Cell<u64> = const { Cell::new(1) };
}

/// Run `f` on the set with this ID. It gives none if the set is gone. `f` calls nothing outside
/// this file: a callback of a set runs after `f`.
fn with_set<R>(id: MonitorId, f: impl FnOnce(&mut MonitorSet) -> R) -> Option<R> {
    SETS.with(|sets| sets.borrow_mut().get_mut(&id).map(f))
}

/// The client and the session that a set checks for. The session is none for a client with no
/// session, and for a set that has no client and a session that is gone.
fn monitor_get_session(id: MonitorId) -> Option<(Option<ClientId>, Option<SessionId>)> {
    let (client, session) = with_set(id, |ms| (ms.client, ms.session))?;
    let s = if let Some(c) = client {
        client_flags_and_session(c).and_then(|(_, s)| s)
    } else if let Some(s) = session {
        // The set holds a reference, so the session can be dead but not freed.
        (!session_ptr(s).is_null()).then_some(s)
    } else {
        all_session_ids().next()
    };
    Some((client, s))
}

/// Create a format tree for a subscription. A subscription is checked by the server, not for a
/// command, so it must not start jobs.
fn monitor_create_formats(
    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    wp: Option<PaneId>,
) -> FormatTree {
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
    ft.defaults(c, s, wl, wp);
    ft
}

/// Expand the format of a subscription. It gives none if the subscription is gone.
fn monitor_expand(ft: &FormatTree, id: MonitorId, name: &[u8]) -> Option<Vec<u8>> {
    let format = with_set(id, |ms| ms.items.get(name).map(|me| me.format.clone()))??;
    // The text of C: it ends at a NUL.
    Some(until_nul(&ft.expand(&format)).to_vec())
}

/// The names of the subscriptions of a set that have one of the types, in order.
fn monitor_names(id: MonitorId, wanted: impl Fn(monitor_type) -> bool) -> Vec<Vec<u8>> {
    with_set(id, |ms| {
        ms.items
            .iter()
            .filter(|(_, me)| wanted(me.type_))
            .map(|(name, _)| name.clone())
            .collect()
    })
    .unwrap_or_default()
}

/// Where the last value of a check is kept.
#[derive(Clone, Copy)]
enum MonitorSlot {
    Item,
    Pane(u32, u32),
    Window(u32, u32),
}

/// Put a new value in `last`. It gives what to report, the new value and the old one (none for
/// the first value), or none if nothing is to be reported: the first value is reported only for
/// an initial notification, and a value that did not change never.
fn monitor_note_value(
    flags: u32,
    last: &mut Option<Vec<u8>>,
    value: Vec<u8>,
) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    match last {
        None => {
            let report = flags & MONITOR_NOTIFY_INITIAL != 0
                && (flags & MONITOR_NOTIFY_TRUE == 0 || format_true_bytes(&value));
            *last = Some(value.clone());
            report.then_some((value, None))
        }
        Some(old) if *old == value => None,
        Some(old) => {
            let report = flags & MONITOR_NOTIFY_TRUE == 0 || format_true_bytes(&value);
            let old = std::mem::replace(old, value.clone());
            report.then_some((value, Some(old)))
        }
    }
}

/// Remove the entries that a scan did not see (the generation is not the one of the scan).
fn monitor_forget_unseen(entries: &mut BTreeMap<(u32, u32), MonitorLast>, generation: u32) {
    entries.retain(|_, entry| entry.generation == generation);
}

/// Report a changed value.
#[expect(unsafe_code)]
fn monitor_report(
    id: MonitorId,
    name: &[u8],
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    wp: Option<PaneId>,
    value: &[u8],
    last: Option<&[u8]>,
) {
    let Some((client, cb, data)) = with_set(id, |ms| {
        let me = ms.items.get_mut(name)?;
        me.fire_count = me.fire_count.wrapping_add(1);
        me.fire_time = current_time();
        Some((ms.client, ms.cb, ms.data))
    })
    .flatten() else {
        return;
    };
    log_debug!(
        "{}: {} changed to {}",
        "monitor_report",
        _b(name),
        _b(value)
    );

    // Text of C: it has no NUL, so the conversions cannot fail.
    let name = CString::new(until_nul(name)).unwrap_or_default();
    let value = CString::new(until_nul(value)).unwrap_or_default();
    let last = last.map(|last| CString::new(until_nul(last)).unwrap_or_default());
    let mut change = monitor_change {
        name: name.as_ptr().cast(),
        value: value.as_ptr().cast(),
        last: last
            .as_ref()
            .map_or(std::ptr::null(), |last| last.as_ptr().cast()),
        c: client.map_or(std::ptr::null_mut(), client_ptr_any),
        s: s.map_or(std::ptr::null_mut(), session_ptr_any),
        wl: wl.map_or(std::ptr::null_mut(), winlink_ptr),
        wp: wp.map_or(std::ptr::null_mut(), pane_ptr_any),
    };
    // SAFETY: `cb` and `data` are the callback and the data that the caller of the creation gave
    // together. The strings of the change are C strings that live until the end of the call, and
    // the pointers are null or of objects that are in their tables. No borrow of the sets is open.
    unsafe { cb(&raw mut change, data) };
}

/// Check a value against its last value and report if changed.
fn monitor_check_value(
    id: MonitorId,
    name: &[u8],
    slot: MonitorSlot,
    generation: Option<u32>,
    places: (Option<SessionId>, Option<WinlinkId>, Option<PaneId>),
    value: Vec<u8>,
) {
    let found = with_set(id, |ms| {
        let me = ms.items.get_mut(name)?;
        let flags = me.flags;
        let last = match slot {
            MonitorSlot::Item => &mut me.last,
            MonitorSlot::Pane(pane, idx) => {
                let entry = me.panes.entry((pane, idx)).or_default();
                if let Some(generation) = generation {
                    entry.generation = generation;
                }
                &mut entry.last
            }
            MonitorSlot::Window(window, idx) => {
                let entry = me.windows.entry((window, idx)).or_default();
                if let Some(generation) = generation {
                    entry.generation = generation;
                }
                &mut entry.last
            }
        };
        monitor_note_value(flags, last, value)
    })
    .flatten();
    if let Some((value, last)) = found {
        let (s, wl, wp) = places;
        monitor_report(id, name, s, wl, wp, &value, last.as_deref());
    }
}

/// Check session subscriptions.
fn monitor_check_sessions(id: MonitorId) {
    let Some((c, s)) = monitor_get_session(id) else {
        return;
    };

    let ft = monitor_create_formats(c, s, None, None);
    for name in monitor_names(id, |type_| type_ == monitor_type::MONITOR_SESSION) {
        let Some(value) = monitor_expand(&ft, id, &name) else {
            continue;
        };
        monitor_check_value(id, &name, MonitorSlot::Item, None, (s, None, None), value);
    }
}

/// The number of a subscription (the ID of its pane or window).
fn monitor_item_id(id: MonitorId, name: &[u8]) -> Option<u32> {
    with_set(id, |ms| ms.items.get(name).map(|me| me.id))?
}

/// Check pane subscription.
fn monitor_check_pane(id: MonitorId, name: &[u8]) {
    let Some((c, Some(s))) = monitor_get_session(id) else {
        return;
    };
    let Some(wp) = monitor_item_id(id, name).map(PaneId) else {
        return;
    };
    // The pane is live and has a process.
    if with_state(|st| st.panes.with(wp, |wp| wp.fd == -1)) != Some(false) {
        return;
    }
    let Some(w) = pane_window_id(wp) else {
        return;
    };

    for wl in window_winlink_ids(w) {
        if winlink_session(wl) != Some(s) {
            continue;
        }
        let Some(idx) = winlink_idx(wl) else {
            continue;
        };

        let ft = monitor_create_formats(c, Some(s), Some(wl), Some(wp));
        let Some(value) = monitor_expand(&ft, id, name) else {
            return;
        };
        monitor_check_value(
            id,
            name,
            MonitorSlot::Pane(wp.0, idx as u32),
            None,
            (Some(s), Some(wl), Some(wp)),
            value,
        );
    }
}

/// Check window subscription.
fn monitor_check_window(id: MonitorId, name: &[u8]) {
    let Some((c, Some(s))) = monitor_get_session(id) else {
        return;
    };
    let Some(w) = monitor_item_id(id, name).map(WindowId) else {
        return;
    };
    if window_ptr(w).is_null() {
        return;
    }

    for wl in window_winlink_ids(w) {
        if winlink_session(wl) != Some(s) {
            continue;
        }
        let Some(idx) = winlink_idx(wl) else {
            continue;
        };

        let ft = monitor_create_formats(c, Some(s), Some(wl), None);
        let Some(value) = monitor_expand(&ft, id, name) else {
            return;
        };
        monitor_check_value(
            id,
            name,
            MonitorSlot::Window(w.0, idx as u32),
            None,
            (Some(s), Some(wl), None),
            value,
        );
    }
}

/// Check pane and window subscriptions.
fn monitor_check_panes_windows(id: MonitorId) {
    let wanted = |type_| {
        matches!(
            type_,
            monitor_type::MONITOR_PANE | monitor_type::MONITOR_WINDOW
        )
    };
    for name in monitor_names(id, wanted) {
        match with_set(id, |ms| ms.items.get(&name).map(|me| me.type_)).flatten() {
            Some(monitor_type::MONITOR_PANE) => monitor_check_pane(id, &name),
            Some(monitor_type::MONITOR_WINDOW) => monitor_check_window(id, &name),
            _ => (),
        }
    }
}

/// Start a scan of the all-panes or all-windows subscriptions: the number that the entries that
/// the scan sees get. It is never 0.
fn monitor_next_generation(id: MonitorId) -> Option<u32> {
    with_set(id, |ms| {
        ms.generation = ms.generation.wrapping_add(1);
        if ms.generation == 0 {
            ms.generation = 1;
        }
        ms.generation
    })
}

/// Check all-panes subscriptions.
fn monitor_check_all_panes(id: MonitorId) {
    let Some((c, Some(s))) = monitor_get_session(id) else {
        return;
    };
    let Some(generation) = monitor_next_generation(id) else {
        return;
    };
    let wanted = |type_| type_ == monitor_type::MONITOR_ALL_PANES;

    for wl in session_winlink_ids(s) {
        let (Some(w), Some(idx)) = (winlink_window(wl), winlink_idx(wl)) else {
            continue;
        };
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            let ft = monitor_create_formats(c, Some(s), Some(wl), Some(wp));
            for name in monitor_names(id, wanted) {
                let Some(value) = monitor_expand(&ft, id, &name) else {
                    continue;
                };
                monitor_check_value(
                    id,
                    &name,
                    MonitorSlot::Pane(wp.0, idx as u32),
                    Some(generation),
                    (Some(s), Some(wl), Some(wp)),
                    value,
                );
            }
        }
    }
    with_set(id, |ms| {
        for me in ms.items.values_mut().filter(|me| wanted(me.type_)) {
            monitor_forget_unseen(&mut me.panes, generation);
        }
    });
}

/// Check all-windows subscriptions.
fn monitor_check_all_windows(id: MonitorId) {
    let Some((c, Some(s))) = monitor_get_session(id) else {
        return;
    };
    let Some(generation) = monitor_next_generation(id) else {
        return;
    };
    let wanted = |type_| type_ == monitor_type::MONITOR_ALL_WINDOWS;

    for wl in session_winlink_ids(s) {
        let (Some(w), Some(idx)) = (winlink_window(wl), winlink_idx(wl)) else {
            continue;
        };
        let ft = monitor_create_formats(c, Some(s), Some(wl), None);
        for name in monitor_names(id, wanted) {
            let Some(value) = monitor_expand(&ft, id, &name) else {
                continue;
            };
            monitor_check_value(
                id,
                &name,
                MonitorSlot::Window(w.0, idx as u32),
                Some(generation),
                (Some(s), Some(wl), None),
                value,
            );
        }
    }
    with_set(id, |ms| {
        for me in ms.items.values_mut().filter(|me| wanted(me.type_)) {
            monitor_forget_unseen(&mut me.windows, generation);
        }
    });
}

/// The time between two checks.
const MONITOR_INTERVAL: timeval = timeval {
    tv_sec: 1,
    tv_usec: 0,
};

/// Check subscriptions.
extern "C-unwind" fn monitor_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: MonitorId = id_from_bits(arg);

    log_debug!("{}: timer fired", "monitor_timer");
    let Some(types) = with_set(id, |ms| {
        // Add the timer again first, as C does.
        ms.timer.add(Some(&MONITOR_INTERVAL));
        ms.items.values().map(|me| me.type_).collect::<Vec<_>>()
    }) else {
        return;
    };

    if monitor_get_session(id).is_none_or(|(_, s)| s.is_none()) {
        return;
    }

    let has = |wanted: monitor_type| types.contains(&wanted);
    if has(monitor_type::MONITOR_SESSION) {
        monitor_check_sessions(id);
    }
    monitor_check_panes_windows(id);
    if has(monitor_type::MONITOR_ALL_PANES) {
        monitor_check_all_panes(id);
    }
    if has(monitor_type::MONITOR_ALL_WINDOWS) {
        monitor_check_all_windows(id);
    }
}

/// Create a monitor set. A set for a session holds a reference to it.
fn monitor_create_id(
    client: Option<ClientId>,
    session: Option<SessionId>,
    cb: monitor_cb,
    data: *mut c_void,
) -> MonitorId {
    let id = MonitorId(NEXT_SET.replace(NEXT_SET.get() + 1));
    if let Some(s) = session {
        session_add_ref_id(s, "monitor_create_session");
    }
    SETS.with(|sets| {
        sets.borrow_mut().insert(
            id,
            MonitorSet {
                client,
                session,
                cb,
                data,
                items: BTreeMap::new(),
                timer: Timer::new(),
                generation: 0,
            },
        );
    });
    id
}

/// Destroy a monitor set.
fn monitor_destroy_id(id: MonitorId) {
    // The set drops its timer and its subscriptions here, with no borrow of the table open.
    let set = SETS.with(|sets| sets.borrow_mut().remove(&id));
    if let Some(set) = set {
        let session = set.session;
        drop(set);
        if let Some(s) = session {
            session_remove_ref_id(s, "monitor_destroy");
        }
    }
}

/// Parse a subscription of the form name:what:format. What is %*, %N, @* or @N; anything else
/// is a session subscription.
#[cfg(test)]
pub fn monitor_parse(value: &str) -> Option<(String, monitor_type, i32, String)> {
    let (name, type_, id, format) = monitor_parse_bytes(value.as_bytes())?;
    // The name and the format are parts of a text that is valid UTF-8, cut at colons.
    Some((
        String::from_utf8_lossy(&name).into_owned(),
        type_,
        id,
        String::from_utf8_lossy(&format).into_owned(),
    ))
}

/// Parse a subscription as `monitor_parse` does, with the bytes of the name and the format as
/// they are.
pub fn monitor_parse_bytes(value: &[u8]) -> Option<(Vec<u8>, monitor_type, i32, Vec<u8>)> {
    // The text before the first colon and the text after it.
    fn split_colon(text: &[u8]) -> Option<(&[u8], &[u8])> {
        let colon = text.iter().position(|&b| b == b':')?;
        Some((&text[..colon], &text[colon + 1..]))
    }
    let (name, rest) = split_colon(value)?;
    let (what, format) = split_colon(rest)?;

    // Like sscanf "%d" and a test for an id of 0 or more: the digits may follow white space and
    // a sign (so "-0" is 0), and text after them is ignored.
    let number = |text: &[u8]| {
        let start = text.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let text = &text[start..];
        let (negative, text) = match text.strip_prefix(b"-") {
            Some(text) => (true, text),
            None => (false, text.strip_prefix(b"+").unwrap_or(text)),
        };
        let end = text.iter().take_while(|b| b.is_ascii_digit()).count();
        let id = std::str::from_utf8(&text[..end])
            .ok()?
            .parse::<i32>()
            .ok()?;
        (!negative || id == 0).then_some(id)
    };

    let (type_, id) = if what == b"%*" {
        (monitor_type::MONITOR_ALL_PANES, -1)
    } else if let Some(id) = what.strip_prefix(b"%").and_then(number) {
        (monitor_type::MONITOR_PANE, id)
    } else if what == b"@*" {
        (monitor_type::MONITOR_ALL_WINDOWS, -1)
    } else if let Some(id) = what.strip_prefix(b"@").and_then(number) {
        (monitor_type::MONITOR_WINDOW, id)
    } else if what.is_empty() {
        (monitor_type::MONITOR_SESSION, -1)
    } else {
        return None;
    };
    Some((name.to_vec(), type_, id, format.to_vec()))
}

/// Add a subscription. It replaces one of the same name.
fn monitor_add_id(
    id: MonitorId,
    name: &[u8],
    type_: monitor_type,
    item_id: i32,
    format: &[u8],
    flags: u32,
) {
    with_set(id, |ms| {
        ms.items.insert(
            name.to_vec(),
            MonitorItem::new(type_, item_id, format, flags),
        );

        if !ms.timer.initialized() {
            ms.timer.set(monitor_timer, id_bits(id));
        }
        if !ms.timer.pending() {
            ms.timer.add(Some(&MONITOR_INTERVAL));
        }
    });
}

/// Remove a subscription.
fn monitor_remove_id(id: MonitorId, name: &[u8]) {
    with_set(id, |ms| {
        ms.items.remove(name);
        if ms.items.is_empty() {
            ms.timer.del();
        }
    });
}

/// Get the number of times a subscription has fired.
fn monitor_get_fire_count_id(id: MonitorId, name: &[u8]) -> u32 {
    with_set(id, |ms| ms.items.get(name).map_or(0, |me| me.fire_count)).unwrap_or(0)
}

/// Get the time a subscription last fired.
fn monitor_get_fire_time_id(id: MonitorId, name: &[u8]) -> time_t {
    with_set(id, |ms| ms.items.get(name).map_or(0, |me| me.fire_time)).unwrap_or(0)
}

/// The handle that old code holds for a set: a pointer to a box that has the ID. The set itself is
/// in the table, so the callbacks of the timer need no pointer.
pub struct monitor_set {
    id: MonitorId,
}

/// The handle of a new set.
fn monitor_handle(id: MonitorId) -> *mut monitor_set {
    Box::into_raw(Box::new(monitor_set { id }))
}

/// The ID of a set, from its handle.
///
/// # Safety
/// `ms` is a handle that `monitor_create_client` or `monitor_create_session` gave, and
/// `monitor_destroy` has not freed.
#[expect(unsafe_code)]
unsafe fn monitor_id_of(ms: *const monitor_set) -> MonitorId {
    // SAFETY: the caller gives a handle that is valid.
    unsafe { (*ms).id }
}

/// The bytes of a C string.
///
/// # Safety
/// `s` points to a C string.
#[expect(unsafe_code)]
unsafe fn monitor_c_bytes<'a>(s: *const u8) -> &'a [u8] {
    // SAFETY: the caller gives a C string.
    unsafe { CStr::from_ptr(s.cast()) }.to_bytes()
}

/// Create a client monitor set.
///
/// # Safety
/// `c` points to a valid client.
#[expect(unsafe_code)]
pub unsafe fn monitor_create_client(
    c: *mut client,
    cb: monitor_cb,
    data: *mut c_void,
) -> *mut monitor_set {
    // SAFETY: the caller gives a valid client.
    monitor_handle(monitor_create_id(
        Some(unsafe { client_id_of(c) }),
        None,
        cb,
        data,
    ))
}

/// Create a monitor set for a session.
///
/// # Safety
/// `s` is null or points to a valid session.
#[expect(unsafe_code)]
pub unsafe fn monitor_create_session(
    s: *mut session,
    cb: monitor_cb,
    data: *mut c_void,
) -> *mut monitor_set {
    // SAFETY: the caller gives null or a valid session.
    let session = (!s.is_null()).then(|| unsafe { session_id_of(s) });
    monitor_handle(monitor_create_id(None, session, cb, data))
}

/// Destroy a monitor set.
///
/// # Safety
/// `ms` is null or a handle that `monitor_destroy` has not freed. Nothing uses it after the call.
#[expect(unsafe_code)]
pub unsafe fn monitor_destroy(ms: *mut monitor_set) {
    if ms.is_null() {
        return;
    }
    // SAFETY: the caller gives a handle that is valid, and it is made by `Box::into_raw`.
    let handle = unsafe { Box::from_raw(ms) };
    monitor_destroy_id(handle.id);
}

/// Add a subscription.
///
/// # Safety
/// `ms` is a valid handle, and `name` and `format` are C strings.
#[expect(unsafe_code)]
pub unsafe fn monitor_add(
    ms: *mut monitor_set,
    name: *const u8,
    type_: monitor_type,
    id: i32,
    format: *const u8,
    flags: u32,
) {
    // SAFETY: the caller gives a valid handle and C strings.
    unsafe {
        monitor_add_id(
            monitor_id_of(ms),
            monitor_c_bytes(name),
            type_,
            id,
            monitor_c_bytes(format),
            flags,
        );
    }
}

/// Remove a subscription.
///
/// # Safety
/// `ms` is a valid handle, and `name` is a C string.
#[expect(unsafe_code)]
pub unsafe fn monitor_remove(ms: *mut monitor_set, name: *const u8) {
    // SAFETY: the caller gives a valid handle and a C string.
    unsafe { monitor_remove_id(monitor_id_of(ms), monitor_c_bytes(name)) };
}

/// Get the number of times a subscription has fired.
///
/// # Safety
/// `ms` is a valid handle, and `name` is a C string.
#[expect(unsafe_code)]
pub unsafe fn monitor_get_fire_count(ms: *mut monitor_set, name: *const u8) -> u32 {
    // SAFETY: the caller gives a valid handle and a C string.
    unsafe { monitor_get_fire_count_id(monitor_id_of(ms), monitor_c_bytes(name)) }
}

/// Get the time a subscription last fired.
///
/// # Safety
/// `ms` is a valid handle, and `name` is a C string.
#[expect(unsafe_code)]
pub unsafe fn monitor_get_fire_time(ms: *mut monitor_set, name: *const u8) -> time_t {
    // SAFETY: the caller gives a valid handle and a C string.
    unsafe { monitor_get_fire_time_id(monitor_id_of(ms), monitor_c_bytes(name)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_two_colons() {
        assert!(monitor_parse("name").is_none());
        assert!(monitor_parse("name:%*").is_none());
        assert!(monitor_parse("").is_none());
    }

    #[test]
    fn what_gives_the_type() {
        let cases = [
            ("n:%*:f", monitor_type::MONITOR_ALL_PANES, -1),
            ("n:%12:f", monitor_type::MONITOR_PANE, 12),
            ("n:@*:f", monitor_type::MONITOR_ALL_WINDOWS, -1),
            ("n:@3:f", monitor_type::MONITOR_WINDOW, 3),
            ("n::f", monitor_type::MONITOR_SESSION, -1),
        ];
        for (value, type_, id) in cases {
            let (name, got_type, got_id, format) = monitor_parse(value).unwrap();
            assert_eq!((name.as_str(), format.as_str()), ("n", "f"), "{value}");
            assert!(got_type == type_, "{value}");
            assert_eq!(got_id, id, "{value}");
        }
    }

    #[test]
    fn unknown_what_is_refused() {
        for value in ["n:x:f", "n:%-1:f", "n:@:f", "n:%x:f", "n:@x:f"] {
            assert!(monitor_parse(value).is_none(), "{value}");
        }
    }

    #[test]
    fn format_keeps_colons_and_name_may_be_empty() {
        let (name, _, _, format) = monitor_parse(":%*:a:b").unwrap();
        assert_eq!((name.as_str(), format.as_str()), ("", "a:b"));
    }

    #[test]
    fn name_and_format_keep_bytes_that_are_not_utf8() {
        let (name, _, _, format) = monitor_parse_bytes(b"x\x80y:%*:a\xe9b").unwrap();
        assert_eq!((&name[..], &format[..]), (&b"x\x80y"[..], &b"a\xe9b"[..]));
    }

    #[test]
    fn id_is_read_like_scanf() {
        // White space and a plus sign are skipped, and text after the digits is ignored.
        let (_, type_, id, _) = monitor_parse("n:% +7x:f").unwrap();
        assert!(type_ == monitor_type::MONITOR_PANE);
        assert_eq!(id, 7);
        // A minus sign gives an id only for 0.
        let (_, type_, id, _) = monitor_parse("n:@-0:f").unwrap();
        assert!(type_ == monitor_type::MONITOR_WINDOW);
        assert_eq!(id, 0);
        // A number that does not fit an int is not an id.
        assert!(monitor_parse("n:%99999999999:f").is_none());
    }

    /// The first value is reported only with the initial flag (and a true value with the true
    /// flag); a value that did not change is never reported; a change is reported with the old
    /// value, and with the true flag only if the new value is true.
    #[test]
    fn a_value_is_reported_by_the_rules_of_the_flags() {
        let note = |flags, last: &mut Option<Vec<u8>>, value: &[u8]| {
            monitor_note_value(flags, last, value.to_vec())
        };

        // No flag: the first value is only kept.
        let mut last = None;
        assert_eq!(note(0, &mut last, b"a"), None);
        assert_eq!(last.as_deref(), Some(&b"a"[..]));
        assert_eq!(note(0, &mut last, b"a"), None);
        assert_eq!(
            note(0, &mut last, b"b"),
            Some((b"b".to_vec(), Some(b"a".to_vec())))
        );
        assert_eq!(last.as_deref(), Some(&b"b"[..]));

        // Initial: the first value is reported, with no old value.
        let mut last = None;
        assert_eq!(
            note(MONITOR_NOTIFY_INITIAL, &mut last, b"a"),
            Some((b"a".to_vec(), None))
        );

        // True: a false value is kept but not reported, at the start and later.
        let flags = MONITOR_NOTIFY_INITIAL | MONITOR_NOTIFY_TRUE;
        let mut last = None;
        assert_eq!(note(flags, &mut last, b"0"), None);
        assert_eq!(last.as_deref(), Some(&b"0"[..]));
        assert_eq!(
            note(flags, &mut last, b"1"),
            Some((b"1".to_vec(), Some(b"0".to_vec())))
        );
        assert_eq!(note(flags, &mut last, b""), None);
        assert_eq!(last.as_deref(), Some(&b""[..]));
        let mut last = None;
        assert_eq!(note(flags, &mut last, b"x"), Some((b"x".to_vec(), None)));
    }

    #[test]
    fn a_scan_forgets_the_entries_it_did_not_see() {
        let mut entries: BTreeMap<(u32, u32), MonitorLast> = BTreeMap::new();
        for (key, generation) in [((1, 0), 3), ((1, 1), 2), ((4, 0), 3), ((9, 2), 1)] {
            entries.insert(
                key,
                MonitorLast {
                    last: Some(b"v".to_vec()),
                    generation,
                },
            );
        }
        monitor_forget_unseen(&mut entries, 3);
        assert_eq!(
            entries.keys().copied().collect::<Vec<_>>(),
            [(1, 0), (4, 0)]
        );
    }

    /// The names of the subscriptions are in the order of `strcmp` (the order of the bytes).
    #[test]
    fn a_set_has_its_subscriptions_in_the_order_of_the_bytes_of_the_names() {
        let mut items: BTreeMap<Vec<u8>, u32> = BTreeMap::new();
        for (n, name) in [&b"b"[..], b"a\xff", b"a", b"B", b"a\x01"]
            .into_iter()
            .enumerate()
        {
            items.insert(name.to_vec(), n as u32);
        }
        let names: Vec<&[u8]> = items.keys().map(Vec::as_slice).collect();
        assert_eq!(names, [&b"B"[..], b"a", b"a\x01", b"a\xff", b"b"]);
    }
}
