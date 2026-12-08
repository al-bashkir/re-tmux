// Copyright (c) 2012 George Nachman <tmux@georgester.com>
// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::options_::*;
use crate::*;

/// The ID of a hook monitor in the registry of the server (`HookMonitors`). The ID is a counter
/// that never repeats, so an ID of a monitor that is freed names no other monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HooksMonitorId(pub u64);

impl IdBits for HooksMonitorId {
    fn to_bits(self) -> u64 {
        self.0
    }

    fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

/// Hook monitor state: a hook that is run when the value of a subscription changes (set-hook
/// -B). It is in the registry of the server from `hooks_monitor_add` until `hooks_monitor_free`.
/// The option entry that has the hook holds its ID, and so do the sink and the monitor set: they
/// look the monitor up when they run. The payload of an event of the monitor holds the ID of the
/// sink, and the sink takes the events with its ID.
struct hooks_monitor {
    oo: *mut options,

    set: *mut monitor_set,
    sink: Option<EventsSinkId>,
    fs: cmd_find_state,

    type_: monitor_type,
    id: i32,
    format: CString,
}

/// The hook monitors of the server (a field of `ServerState`). The map is never borrowed while
/// a monitor set, a sink or any other server code runs.
pub struct HookMonitors {
    monitors: RefCell<BTreeMap<HooksMonitorId, hooks_monitor>>,
    /// The last ID that was given.
    last_id: Cell<u64>,
}

impl HookMonitors {
    pub const fn new() -> Self {
        Self {
            monitors: RefCell::new(BTreeMap::new()),
            last_id: Cell::new(0),
        }
    }
}

/// Read a hook monitor. None if the monitor is gone. `f` calls no other server code.
fn hooks_monitor_with<R>(id: HooksMonitorId, f: impl FnOnce(&hooks_monitor) -> R) -> Option<R> {
    with_state(|st| st.hook_monitors.monitors.borrow().get(&id).map(f))
}

/// The data of an option entry for the hook monitor that it holds, if it holds one (adapter for
/// `window_customize`, which tests that an entry has a monitor).
#[derive(Clone, Copy)]
pub struct MonitorData(pub Option<HooksMonitorId>);

impl MonitorData {
    /// True if the entry holds no monitor.
    pub fn is_null(self) -> bool {
        self.0.is_none()
    }
}

/// Hook command data built from an event payload.
struct hooks_data<'a> {
    name: &'a str,
    fs: cmd_find_state,
    formats: *mut format_tree,
    oo: *mut options,
    client: *mut client,
    expand: bool,
}

/// The options of a session, or null if the session or its options are gone.
fn session_options(s: SessionId) -> *mut options {
    with_state(|st| st.sessions.with_any(s, session::options_ptr)).unwrap_or(null_mut())
}

/// The options of a pane, or null if the pane or its options are gone.
fn pane_options(wp: PaneId) -> *mut options {
    with_state(|st| st.panes.with_any(wp, window_pane::options_ptr)).unwrap_or(null_mut())
}

/// The options of the window of a winlink, or null if the winlink, its window or the options are
/// gone.
fn winlink_window_options(wl: WinlinkId) -> *mut options {
    winlink_window(wl)
        .and_then(|w| with_state(|st| st.windows.with_any(w, window::options_ptr)))
        .unwrap_or(null_mut())
}

/// Find a hook in an options tree: the entry, or null.
///
/// # Safety
/// `oo` is null or points to the options of a session, pane or window, or the global session
/// options.
unsafe fn hooks_get(oo: *mut options, name: &str) -> *mut options_entry {
    if oo.is_null() {
        return null_mut();
    }
    // SAFETY: the caller gives valid options. The reference lives for this call only, and nothing
    // else uses the options while it runs.
    options_get(unsafe { &mut *oo }, name)
}

/// The options tree of a hook and its entry (adapter for the options code, which takes
/// pointers). The tree is the one that the data names, or else the first one that has the hook:
/// the options of the session of the state, then those of its pane and then those of the window
/// of its winlink. The entry is null if there is none.
///
/// # Safety
/// `hd.oo` is null or points to valid options. The pointers of `fs` are null or point to live
/// objects.
unsafe fn hooks_find(hd: &hooks_data, fs: &cmd_find_state) -> (*mut options, *mut options_entry) {
    if !hd.oo.is_null() {
        // SAFETY: the caller gives valid options.
        return (hd.oo, unsafe { options_get_only(hd.oo, hd.name) });
    }

    // SAFETY: the caller gives live objects in the state.
    let (s, wp, wl) = unsafe {
        (
            NonNull::new(fs.s_ptr()).map(|s| session_id_of(s.as_ptr())),
            NonNull::new(fs.wp_ptr()).map(|wp| pane_id_of(wp.as_ptr())),
            NonNull::new(fs.wl_ptr()).map(|wl| winlink_id_of(wl.as_ptr())),
        )
    };
    let mut oo = match s {
        // SAFETY: the global session options are made at the start of the server and live until
        // it ends, and nothing writes the pointer after that.
        None => unsafe { GLOBAL_S_OPTIONS },
        Some(s) => session_options(s),
    };
    // SAFETY: `oo` is null or the options of a live session, or the global options.
    let mut o = unsafe { hooks_get(oo, hd.name) };
    if o.is_null()
        && let Some(wp) = wp
    {
        oo = pane_options(wp);
        // SAFETY: `oo` is null or the options of a live pane.
        o = unsafe { hooks_get(oo, hd.name) };
    }
    if o.is_null()
        && let Some(wl) = wl
    {
        oo = winlink_window_options(wl);
        // SAFETY: `oo` is null or the options of a live window.
        o = unsafe { hooks_get(oo, hd.name) };
    }
    (oo, o)
}

/// Insert one hook command list.
///
/// # Safety
/// `item` is null or a valid command queue item, `cmdlist` is null or a valid command list, and
/// `state` is a valid command queue state.
unsafe fn hooks_insert_one(
    item: *mut cmdq_item,
    hd: &hooks_data,
    cmdlist: *mut cmd_list,
    state: *mut cmdq_state,
) -> *mut cmdq_item {
    if cmdlist.is_null() {
        return item;
    }
    if log_get_level() != 0 {
        // SAFETY: the caller gives a valid command list.
        let s = cmd_list_print(unsafe { &*cmdlist }, 0);
        log_debug!("{}: hook {} is: {}", "hooks_insert_one", hd.name, _b(&s));
    }
    // SAFETY: the caller gives a valid list and state.
    let new_item = unsafe { cmdq_get_command(cmdlist, state) };
    if !item.is_null() {
        // SAFETY: `item` is not null, so the caller gives a valid item.
        return unsafe { cmdq_insert_after(item, new_item) };
    }
    // SAFETY: `new_item` is the item that was just made.
    unsafe { cmdq_append(null_mut(), new_item) }
}

/// Parse a hook command (adapter for the command parser). If the data has to be expanded, the
/// value is expanded first with the state of the hook and the formats of the data.
///
/// # Safety
/// `value` points to a C string, `hd.formats` is null or a valid format tree, `hd.client` is null
/// or a valid client, and the pointers of `fs` are null or point to live objects.
unsafe fn hooks_parse(
    hd: &hooks_data,
    fs: &cmd_find_state,
    value: *const u8,
) -> Result<*mut cmd_list, *mut u8> {
    if !hd.expand {
        // SAFETY: the caller gives a C string.
        let text = unsafe { CStr::from_ptr(value.cast()) };
        return cmd_parse_from_bytes(text.to_bytes(), None);
    }

    // SAFETY: the caller gives a valid client, and live objects in the state.
    let ft = unsafe {
        format_create_defaults(null_mut(), hd.client, fs.s_ptr(), fs.wl_ptr(), fs.wp_ptr())
    };
    if !hd.formats.is_null() {
        // SAFETY: the caller gives valid formats, and `ft` was just made.
        unsafe { format_merge(ft, hd.formats) };
    }
    // SAFETY: `ft` is a valid tree and `value` a C string.
    let expanded = unsafe { format_expand(ft, value) };
    // SAFETY: `ft` is not used after this.
    unsafe { format_free(ft) };

    // SAFETY: `expanded` is the C string that the expand made.
    let text = unsafe { CStr::from_ptr(expanded.cast()) };
    let pr = cmd_parse_from_bytes(text.to_bytes(), None);
    // SAFETY: `expanded` was made by the expand, and the parse made its own copy of the text.
    unsafe { free_(expanded) };
    pr
}

/// Insert commands for a hook (adapter for the command queue and the command parser).
///
/// # Safety
/// `item` is null or a valid command queue item. `hd.oo` is null or valid options, `hd.formats` is
/// null or a valid format tree, `hd.client` is null or a valid client, and the pointers of
/// `hd.fs` are null or point to live objects.
unsafe fn hooks_insert(mut item: *mut cmdq_item, hd: &hooks_data) {
    let __func__ = "hooks_insert";
    log_debug!("{}: inserting hook {}", __func__, hd.name);

    let mut fs = cmd_find_state::default();
    // SAFETY: `fs` is a local state, and the caller gives a state with live objects.
    unsafe {
        cmd_find_clear_state(&raw mut fs, cmd_find_flags::empty());
        if cmd_find_empty_state(&hd.fs) != 0 || !cmd_find_valid_state(&hd.fs) {
            cmd_find_from_nothing(&raw mut fs, cmd_find_flags::empty());
        } else {
            cmd_find_copy_state(&raw mut fs, &hd.fs);
        }
    }

    // SAFETY: the caller gives valid options, and the state has live objects.
    let (oo, o) = unsafe { hooks_find(hd, &fs) };
    if o.is_null() {
        log_debug!("{}: hook {} not found", __func__, hd.name);
        return;
    }
    // SAFETY: `o` is an entry of the options that were just searched.
    unsafe { options_hook_fired(o) };

    // SAFETY: `fs` is a local state; the item, if there is one, is valid.
    let state = unsafe {
        if item.is_null() {
            cmdq_new_state(&raw const fs, null(), cmdq_state_flags::CMDQ_STATE_NOHOOKS)
        } else {
            cmdq_new_state(
                &raw const fs,
                cmdq_get_event(item),
                cmdq_state_flags::CMDQ_STATE_NOHOOKS,
            )
        }
    };
    // SAFETY: `state` was just made, and the caller gives valid formats.
    unsafe { cmdq_add_formats(state, hd.formats) };

    if hd.name.starts_with('@') {
        // SAFETY: `oo` is the options that have the entry `o`.
        let value = unsafe { options_get_string(oo, hd.name) };
        // SAFETY: `value` is the string of the entry; the caller gives the data of the hook.
        match unsafe { hooks_parse(hd, &fs, value) } {
            Err(error) => {
                // SAFETY: `error` is the C string that the parser made.
                let text = unsafe { _s(error) };
                log_debug!("{}: can't parse hook {}: {}", __func__, hd.name, text);
                // SAFETY: `error` was made by the parser, and `text` is not used after this.
                unsafe { free_(error) };
            }
            Ok(cmdlist) => {
                // SAFETY: `cmdlist` and `state` were just made, and the item is null or valid.
                unsafe { hooks_insert_one(item, hd, cmdlist, state) };
            }
        }
    } else {
        // SAFETY: `o` is an entry that has an array of hooks.
        let mut a = unsafe { options_array_first(o) };
        while !a.is_null() {
            // SAFETY: `a` is an item of the array of `o`. The command list of it stays valid
            // while the item is in the array: the hook commands only go into the queue.
            item = unsafe {
                let cmdlist = (*options_array_item_value(a))
                    .cmdlist()
                    .map_or(null_mut(), |cmdlist| Rc::as_ptr(cmdlist).cast_mut());
                hooks_insert_one(item, hd, cmdlist, state)
            };
            // SAFETY: `a` is still an item of the array.
            a = unsafe { options_array_next(a) };
        }
    }

    // SAFETY: `state` was made here, and the queue keeps its own reference.
    unsafe { cmdq_free_state(state) };
}

/// Insert commands for a hook event.
///
/// # Safety
/// `item` is null or a valid command queue item, and `oo` is null or valid options.
unsafe fn hooks_insert_event(
    item: *mut cmdq_item,
    name: &str,
    ep: &event_payload,
    oo: *mut options,
    expand: bool,
) {
    if !item.is_null() {
        // SAFETY: the item is not null, so the caller gives a valid item.
        let flags = unsafe { cmdq_get_flags(item) };
        if flags.intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS) {
            return;
        }
    }

    // The payload holds a reference to the client, so the entry is in the table.
    let c = event_payload_get_client(ep, "client").map_or(null_mut(), client_ptr_any);
    // SAFETY: `c` is null or the pointer of a client of the table, and `item` is null or valid.
    let ft = unsafe { format_create(c, item, FORMAT_NONE, format_flags::FORMAT_NOJOBS) };
    // SAFETY: `ft` was just made.
    unsafe {
        event_payload_add_formats(ep, ft, Some("hook_"));
        format_add!(ft, "hook", "{}", name);
        format_log_debug(ft, c!("hooks_insert_event"));
    }

    let mut hd = hooks_data {
        name,
        fs: cmd_find_state::default(),
        formats: ft,
        oo,
        client: c,
        expand,
    };
    // SAFETY: `hd.fs` is a local state. The target of the payload holds a reference to each of
    // its objects, so the pointers that it gives are of objects in the tables.
    unsafe {
        cmd_find_clear_state(&raw mut hd.fs, cmd_find_flags::empty());
        event_payload_get_target(ep, &raw mut hd.fs);
    }

    // SAFETY: the caller gives the item and the options, `ft` and `c` are valid, and the state has
    // live objects.
    unsafe { hooks_insert(item, &hd) };
    // SAFETY: `ft` is not used after this.
    unsafe { format_free(ft) };
}

/// Handle an event for hooks.
///
/// # Safety
/// The item `_cmdq_item` of the payload is null or points to a valid command queue item.
unsafe fn hooks_event_cb(name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    if event_payload_get_sink(ep, "_hooks_monitor").is_some() {
        return;
    }

    let item: *mut cmdq_item = event_payload_get_pointer(ep, "_cmdq_item").cast();
    if !item.is_null() {
        // SAFETY: the caller gives a valid item.
        unsafe { hooks_insert_event(item, name, ep, null_mut(), false) };
        return;
    }

    // SAFETY: the running item is null or valid.
    let item = unsafe { cmdq_running(null_mut()) };
    let nohooks = !item.is_null() && {
        // SAFETY: the item is not null, so it is a valid running item.
        let flags = unsafe { cmdq_get_flags(item) };
        flags.intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS)
    };
    if !nohooks {
        // SAFETY: there is no item.
        unsafe { hooks_insert_event(null_mut(), name, ep, null_mut(), false) };
    }
}

/// Add a hook event sink.
pub fn hooks_add_event(name: &str) {
    if hooks_is_event(name) {
        return;
    }

    // SAFETY: the callback does not read its data, which is null.
    unsafe { events_add_sink(name, hooks_event_cb, null_mut()) };
    with_state(|st| st.hook_events.borrow_mut().push(name.to_string()));
}

/// Return if a hook event sink exists.
pub fn hooks_is_event(name: &str) -> bool {
    with_state(|st| st.hook_events.borrow().iter().any(|n| n == name))
}

/// Return if an event name can be fired through the hooks path.
pub fn hooks_valid_event_name(name: &str) -> bool {
    name.starts_with('@')
        || options_search(name).is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0)
}

/// Add hook event sinks for all built-in hooks.
pub fn hooks_build_events() {
    for oe in &OPTIONS_TABLE {
        if oe.flags & OPTIONS_TABLE_IS_HOOK != 0 {
            hooks_add_event(oe.name);
        }
    }
}

/// Run a hook immediately.
///
/// # Safety
/// `item` is a valid command queue item.
pub unsafe fn hooks_run(item: *mut cmdq_item, name: &str) {
    // SAFETY: the caller gives a valid item.
    let target = unsafe { cmdq_get_target(item) };

    let mut hd = hooks_data {
        name,
        fs: cmd_find_state::default(),
        // SAFETY: a new tree, with no client and no item.
        formats: unsafe { format_create(null_mut(), null_mut(), 0, format_flags::FORMAT_NOJOBS) },
        oo: null_mut(),
        // SAFETY: the caller gives a valid item.
        client: unsafe { cmdq_get_client(item) },
        expand: false,
    };
    // SAFETY: `hd.fs` is a local state, and the target of an item is a valid state.
    unsafe { cmd_find_copy_state(&raw mut hd.fs, target) };

    // SAFETY: `hd.formats` was just made.
    unsafe {
        format_add!(hd.formats, "hook", "{}", name);
        format_log_debug(hd.formats, c!("hooks_run"));
    }

    // SAFETY: the caller gives the item, the formats and the client are valid, and the state of the
    // item has live objects.
    unsafe { hooks_insert(item, &hd) };
    // SAFETY: `hd.formats` is not used after this.
    unsafe { format_free(hd.formats) };
}

/// Free a hook monitor.
/// A monitor that is already freed (or never was) does nothing.
pub fn hooks_monitor_free(id: HooksMonitorId) {
    let removed = with_state(|st| st.hook_monitors.monitors.borrow_mut().remove(&id));
    let Some(hm) = removed else {
        return;
    };
    if let Some(sink) = hm.sink {
        events_remove_sink(sink);
    }
    // SAFETY: the set was made by `hooks_monitor_add` and only the monitor owns it. The monitor
    // left the registry, so it is destroyed once. The sink is gone, so no event reaches the
    // monitor from here.
    unsafe { monitor_destroy(hm.set) };
}

/// Remove the subscription of a hook, if it has one.
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn hooks_monitor_remove(oo: *mut options, name: &str) {
    // SAFETY: the caller gives valid options.
    let o = unsafe { options_get_only(oo, name) };
    if o.is_null() {
        return;
    }

    // SAFETY: `o` is an entry of the options.
    unsafe {
        if let Some(hm) = options_get_monitor_data(o).0 {
            options_set_monitor_data(o, MonitorData(None));
            hooks_monitor_free(hm);
        }
    }
}

/// Handle a hook monitor event. Only the sink of the monitor that fired it runs the hook, with
/// the options of the monitor. The data of the sink is the ID of the monitor in its bits.
fn hooks_monitor_hook_cb(name: &str, ep: &event_payload, sink_data: *mut c_void) {
    let hm: HooksMonitorId = id_from_bits(sink_data);

    let Some((sink, oo)) = hooks_monitor_with(hm, |hm| (hm.sink, hm.oo)) else {
        return;
    };
    if let (Some(sink), Some(from)) = (sink, event_payload_get_sink(ep, "_hooks_monitor"))
        && sink == from
    {
        // SAFETY: the running item is null or valid, and `oo` is the options of the monitor.
        unsafe { hooks_insert_event(cmdq_running(null_mut()), name, ep, oo, true) };
    }
}

/// The text of a C string that may be null.
///
/// # Safety
/// `s` is null or points to a C string that stays valid and unchanged for `'a`.
unsafe fn hooks_bytes<'a>(s: *const u8) -> &'a [u8] {
    if s.is_null() {
        b""
    } else {
        // SAFETY: the caller gives a C string.
        unsafe { CStr::from_ptr(s.cast()) }.to_bytes()
    }
}

/// The session, the window and the index of a winlink, or none if the winlink is gone.
fn hooks_winlink_parts(wl: WinlinkId) -> Option<(Option<SessionId>, Option<WindowId>, i32)> {
    with_state(|st| {
        st.winlinks.with(wl, |x| {
            (x.session_id, x.window_ref.as_ref().map(Held::id), x.idx)
        })
    })
}

/// The window of a pane, or none if there is none.
fn hooks_pane_window(wp: PaneId) -> Option<WindowId> {
    with_state(|st| st.panes.with_any(wp, |wp| wp.window_id)).flatten()
}

/// Fire a hook monitor event: the value of a subscription changed. The formats of the
/// subscription do not start jobs, and neither do the formats that expand the hook.
///
/// # Safety
/// `change_ptr` points to a monitor change that is valid for this call, and its objects are live.
/// `data` is the ID of the monitor that `hooks_monitor_add` made for the monitor set, in its bits.
unsafe fn hooks_monitor_cb(change_ptr: *mut monitor_change, data: *mut c_void) {
    let hm: HooksMonitorId = id_from_bits(data);
    // The monitor set is destroyed when the monitor is freed, so the monitor is there.
    let Some((sink, monitor_fs)) = hooks_monitor_with(hm, |hm| (hm.sink, hm.fs)) else {
        return;
    };
    // SAFETY: the caller gives a valid change.
    let change = unsafe { &*change_ptr };
    let mut ep = event_payload_create();

    // The sink of the monitor takes the event, and no other sink does.
    if let Some(sink) = sink {
        event_payload_set_sink(&mut ep, "_hooks_monitor", sink);
    }

    // SAFETY: the caller gives live objects: each pointer is null or valid for this call.
    let (c, s, wl, wp) = unsafe {
        (
            NonNull::new(change.c).map(|c| client_id_of(c.as_ptr())),
            NonNull::new(change.s).map(|s| session_id_of(s.as_ptr())),
            NonNull::new(change.wl).map(|wl| winlink_id_of(wl.as_ptr())),
            NonNull::new(change.wp).map(|wp| pane_id_of(wp.as_ptr())),
        )
    };
    let wl_parts = wl.map(|wl| hooks_winlink_parts(wl).unwrap_or((None, None, 0)));

    let flags = cmd_find_flags::empty();
    let mut fs = cmd_find_state::cleared(flags);
    if let Some(wl) = wl
        && let Some(wp_id) = wp
        && hooks_pane_window(wp_id) == wl_parts.and_then(|p| p.1)
    {
        fs = cmd_find_state::from_winlink_pane(wl, wp_id, flags);
    } else if let Some(wl) = wl {
        fs = cmd_find_state::from_winlink(wl, flags);
    } else if let Some(wp) = wp {
        // A pane in no session makes no state: the state is empty.
        fs = cmd_find_state::from_pane(wp, flags).unwrap_or(fs);
    } else if let Some(s) = s {
        fs = cmd_find_state::from_session(s, flags);
    } else {
        fs.copy_from(&monitor_fs);
    }
    event_payload_set_target(&mut ep, &fs);

    // SAFETY: the monitor gives C strings or null.
    unsafe {
        event_payload_set_string(&mut ep, "value", hooks_bytes(change.value));
        event_payload_set_string(&mut ep, "last", hooks_bytes(change.last));
    }

    if let Some(c) = c {
        event_payload_set_client_id(&mut ep, "client", c);
    }
    if let Some(s) = s {
        event_payload_set_session_id(&mut ep, "session", s);
    }
    if let Some((wl_session, wl_window, idx)) = wl_parts {
        if s.is_none()
            && let Some(ws) = wl_session
        {
            event_payload_set_session_id(&mut ep, "session", ws);
        }
        if let Some(w) = wl_window {
            event_payload_set_window_id(&mut ep, "window", w);
        }
        event_payload_set_int(&mut ep, "window_index", idx);
    }
    if let Some(wp) = wp {
        event_payload_set_pane_id(&mut ep, "pane", wp);
        if wl.is_none()
            && let Some(w) = hooks_pane_window(wp)
        {
            event_payload_set_window_id(&mut ep, "window", w);
        }
    }

    // SAFETY: the name of a change is a C string.
    let name = unsafe { cstr_to_str(change.name) };
    events_fire(&name, ep);
}

/// Add a subscription to a hook: when the value of the format changes, the hook runs.
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn hooks_monitor_add(
    oo: *mut options,
    name: &str,
    type_: monitor_type,
    id: i32,
    format: &str,
    flags: u32,
    fs: &cmd_find_state,
    s: Option<SessionId>,
) {
    let (Ok(cname), Ok(cformat)) = (CString::new(name), CString::new(format)) else {
        return;
    };

    // SAFETY: the caller gives valid options.
    unsafe { hooks_monitor_remove(oo, name) };
    // SAFETY: as above.
    let mut o = unsafe { options_get_only(oo, name) };
    if o.is_null() {
        // SAFETY: as above.
        o = unsafe { options_set_string!(oo, name, false, "") };
    }

    let mut monitor_fs = cmd_find_state::default();
    monitor_fs.copy_from(fs);
    let hm = with_state(|st| {
        let hm = HooksMonitorId(st.hook_monitors.last_id.get().wrapping_add(1));
        st.hook_monitors.last_id.set(hm.0);
        st.hook_monitors.monitors.borrow_mut().insert(
            hm,
            hooks_monitor {
                oo,
                set: null_mut(),
                sink: None,
                fs: monitor_fs,
                type_,
                id,
                format: cformat.clone(),
            },
        );
        hm
    });
    // SAFETY: `s` is null or the pointer of a session that is in its table. The monitor is
    // freed only by `hooks_monitor_free`, which removes the sink and destroys the set first.
    let set = unsafe {
        monitor_create_session(
            s.map_or(null_mut(), session_ptr_any),
            hooks_monitor_cb,
            id_bits(hm),
        )
    };
    // SAFETY: the data of the sink is the ID of the monitor in its bits: the callback reads it as an
    // ID, not as a pointer, so nothing has to stay valid for it.
    let sink = unsafe { events_add_sink(name, hooks_monitor_hook_cb, id_bits(hm)) };
    with_state(|st| {
        if let Some(entry) = st.hook_monitors.monitors.borrow_mut().get_mut(&hm) {
            entry.set = set;
            entry.sink = Some(sink);
        }
    });
    // SAFETY: `o` is an entry of the options that the caller gave, and `set` was just made. The
    // monitor set copies the name and the format.
    unsafe {
        options_set_monitor_data(o, MonitorData(Some(hm)));
        monitor_add(
            set,
            cname.as_ptr().cast(),
            type_,
            id,
            cformat.as_ptr().cast(),
            flags,
        );
    }
}

/// The set of the hook monitor that an option entry holds, if it holds one.
///
/// # Safety
/// `o` points to a valid options entry.
unsafe fn hooks_monitor_set_of(o: *mut options_entry) -> Option<*mut monitor_set> {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) }.0?;
    hooks_monitor_with(hm, |hm| hm.set)
}

/// Get the number of times the subscription of a hook has fired.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_get_fire_count(o: *mut options_entry) -> u32 {
    // SAFETY: the caller gives a valid entry.
    let Some(set) = (unsafe { hooks_monitor_set_of(o) }) else {
        return 0;
    };
    // SAFETY: as above.
    let Ok(name) = CString::new(unsafe { options_name(o) }) else {
        return 0;
    };
    // SAFETY: the entry holds the monitor, so its set is valid.
    unsafe { monitor_get_fire_count(set, name.as_ptr().cast()) }
}

/// Get the time the subscription of a hook last fired.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_get_fire_time(o: *mut options_entry) -> time_t {
    // SAFETY: the caller gives a valid entry.
    let Some(set) = (unsafe { hooks_monitor_set_of(o) }) else {
        return 0;
    };
    // SAFETY: as above.
    let Ok(name) = CString::new(unsafe { options_name(o) }) else {
        return 0;
    };
    // SAFETY: the entry holds the monitor, so its set is valid.
    unsafe { monitor_get_fire_time(set, name.as_ptr().cast()) }
}

/// Get the type, id and format of the subscription of a hook, or None if it has none.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_get(o: *mut options_entry) -> Option<(monitor_type, i32, CString)> {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) }.0?;
    hooks_monitor_with(hm, |hm| (hm.type_, hm.id, hm.format.clone()))
}

/// Convert the subscription of a hook to the text that sets it, or None if it has none.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_to_string(o: *mut options_entry) -> Option<String> {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) }.0?;
    // SAFETY: as above.
    let name = unsafe { options_name(o) };
    let (type_, id, format) = hooks_monitor_with(hm, |hm| {
        (hm.type_, hm.id, hm.format.to_string_lossy().into_owned())
    })?;

    Some(match type_ {
        monitor_type::MONITOR_SESSION => format!("{name}::{format}"),
        monitor_type::MONITOR_PANE => format!("{name}:%{id}:{format}"),
        monitor_type::MONITOR_ALL_PANES => format!("{name}:%*:{format}"),
        monitor_type::MONITOR_WINDOW => format!("{name}:@{id}:{format}"),
        monitor_type::MONITOR_ALL_WINDOWS => format!("{name}:@*:{format}"),
    })
}
