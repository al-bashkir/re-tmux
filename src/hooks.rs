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

use crate::options_::*;
use crate::*;

/// Hook monitor state owned by an option entry: a hook that is run when the value of a
/// subscription changes (set-hook -B). It is made by `hooks_monitor_add` with `Box::into_raw`
/// and freed by `hooks_monitor_free`. The sink and the monitor set keep its pointer as their data;
/// the payload of an event of the monitor holds the ID of the sink (not the pointer), and the
/// sink takes the events with its ID.
pub struct hooks_monitor {
    oo: *mut options,

    set: *mut monitor_set,
    sink: Option<EventsSinkId>,
    fs: cmd_find_state,

    type_: monitor_type,
    id: i32,
    format: CString,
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
            NonNull::new(fs.s).map(|s| session_id_of(s.as_ptr())),
            NonNull::new(fs.wp).map(|wp| pane_id_of(wp.as_ptr())),
            NonNull::new(fs.wl).map(|wl| winlink_id_of(wl.as_ptr())),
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
        // SAFETY: `s` is the C string that the print made.
        let text = unsafe { _s(s) };
        log_debug!("{}: hook {} is: {}", "hooks_insert_one", hd.name, text);
        // SAFETY: `s` was made by the print, and `text` is not used after this.
        unsafe { free_(s) };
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
        let text = unsafe { cstr_to_str(value) };
        // SAFETY: the parser only reads the text.
        return unsafe { cmd_parse_from_string(&text, None) };
    }

    // SAFETY: the caller gives a valid client, and live objects in the state.
    let ft = unsafe { format_create_defaults(null_mut(), hd.client, fs.s, fs.wl, fs.wp) };
    if !hd.formats.is_null() {
        // SAFETY: the caller gives valid formats, and `ft` was just made.
        unsafe { format_merge(ft, hd.formats) };
    }
    // SAFETY: `ft` is a valid tree and `value` a C string.
    let expanded = unsafe { format_expand(ft, value) };
    // SAFETY: `ft` is not used after this.
    unsafe { format_free(ft) };

    // SAFETY: `expanded` is the C string that the expand made.
    let text = unsafe { cstr_to_str(expanded) };
    // SAFETY: the parser only reads the text.
    let pr = unsafe { cmd_parse_from_string(&text, None) };
    drop(text);
    // SAFETY: `expanded` was made by the expand, and the text of it is dropped.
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
                let cmdlist = (*options_array_item_value(a)).cmdlist();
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
///
/// # Safety
/// `hm` was made by `hooks_monitor_add` and is not freed yet.
pub unsafe fn hooks_monitor_free(hm: *mut hooks_monitor) {
    // SAFETY: the caller gives a valid monitor.
    if let Some(sink) = unsafe { (*hm).sink } {
        events_remove_sink(sink);
    }
    // SAFETY: the set was made by `hooks_monitor_add` and only the monitor owns it. The sink is
    // gone, so no event reaches the monitor from here.
    unsafe { monitor_destroy((*hm).set) };
    // SAFETY: `hm` comes from `Box::into_raw`, and the sink and the set that had its pointer are
    // gone.
    drop(unsafe { Box::from_raw(hm) });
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

    // SAFETY: `o` is an entry of the options. A monitor that it holds is valid until it is freed
    // here.
    unsafe {
        let hm = options_get_monitor_data(o);
        if !hm.is_null() {
            options_set_monitor_data(o, null_mut());
            hooks_monitor_free(hm);
        }
    }
}

/// Handle a hook monitor event. Only the sink of the monitor that fired it runs the hook, with
/// the options of the monitor.
///
/// # Safety
/// `sink_data` points to the monitor that `hooks_monitor_add` made for this sink.
unsafe fn hooks_monitor_hook_cb(name: &str, ep: &event_payload, sink_data: *mut c_void) {
    let hm: *mut hooks_monitor = sink_data.cast();

    // SAFETY: the caller gives the monitor, which lives until `hooks_monitor_free` has removed the
    // sink.
    let (sink, oo) = unsafe { ((*hm).sink, (*hm).oo) };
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
/// `data` points to the monitor that `hooks_monitor_add` made for the monitor set.
unsafe fn hooks_monitor_cb(change_ptr: *mut monitor_change, data: *mut c_void) {
    let hm: *mut hooks_monitor = data.cast();
    // SAFETY: the caller gives a valid change.
    let change = unsafe { &*change_ptr };
    let mut ep = event_payload_create();
    let mut fs = cmd_find_state::default();

    // The sink of the monitor takes the event, and no other sink does.
    // SAFETY: the monitor set that calls this is destroyed before the monitor is freed.
    if let Some(sink) = unsafe { (*hm).sink } {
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

    // SAFETY: `fs` is a local state, and the objects of the change are live. The copy of the state
    // of the monitor is valid: it was made from a valid state.
    unsafe {
        cmd_find_clear_state(&raw mut fs, cmd_find_flags::empty());
        if wl.is_some()
            && let Some(wp_id) = wp
            && hooks_pane_window(wp_id) == wl_parts.and_then(|p| p.1)
        {
            cmd_find_from_winlink_pane(&raw mut fs, change.wl, change.wp, cmd_find_flags::empty());
        } else if wl.is_some() {
            cmd_find_from_winlink(&raw mut fs, change.wl, cmd_find_flags::empty());
        } else if wp.is_some() {
            cmd_find_from_pane(&raw mut fs, change.wp, cmd_find_flags::empty());
        } else if s.is_some() {
            cmd_find_from_session(&raw mut fs, change.s, cmd_find_flags::empty());
        } else {
            cmd_find_copy_state(&raw mut fs, &raw mut (*hm).fs);
        }
        event_payload_set_target(&mut ep, &raw const fs);
    }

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
/// `oo` points to valid options. `fs` points to a valid state, and `s` is null or points to a
/// live session.
pub unsafe fn hooks_monitor_add(
    oo: *mut options,
    name: &str,
    type_: monitor_type,
    id: i32,
    format: &str,
    flags: u32,
    fs: *mut cmd_find_state,
    s: *mut session,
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

    let hm = Box::into_raw(Box::new(hooks_monitor {
        oo,
        set: null_mut(),
        sink: None,
        fs: cmd_find_state::default(),
        type_,
        id,
        format: cformat,
    }));
    // SAFETY: `hm` was just made, the caller gives a valid state and session, and the monitor is
    // freed only by `hooks_monitor_free`, which removes the sink and destroys the set first.
    unsafe {
        cmd_find_copy_state(&raw mut (*hm).fs, fs);
        (*hm).set = monitor_create_session(s, hooks_monitor_cb, hm.cast());
        (*hm).sink = Some(events_add_sink(name, hooks_monitor_hook_cb, hm.cast()));
        options_set_monitor_data(o, hm);
        monitor_add(
            (*hm).set,
            cname.as_ptr().cast(),
            type_,
            id,
            (*hm).format.as_ptr().cast(),
            flags,
        );
    }
}

/// Get the number of times the subscription of a hook has fired.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_get_fire_count(o: *mut options_entry) -> u32 {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) };
    if hm.is_null() {
        return 0;
    }
    // SAFETY: as above.
    let Ok(name) = CString::new(unsafe { options_name(o) }) else {
        return 0;
    };
    // SAFETY: the entry holds the monitor, so it is valid, and so is its set.
    unsafe { monitor_get_fire_count((*hm).set, name.as_ptr().cast()) }
}

/// Get the time the subscription of a hook last fired.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_get_fire_time(o: *mut options_entry) -> time_t {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) };
    if hm.is_null() {
        return 0;
    }
    // SAFETY: as above.
    let Ok(name) = CString::new(unsafe { options_name(o) }) else {
        return 0;
    };
    // SAFETY: the entry holds the monitor, so it is valid, and so is its set.
    unsafe { monitor_get_fire_time((*hm).set, name.as_ptr().cast()) }
}

/// Get the type, id and format of the subscription of a hook, or None if it has none.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_get(o: *mut options_entry) -> Option<(monitor_type, i32, CString)> {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) };
    if hm.is_null() {
        return None;
    }
    // SAFETY: the entry holds the monitor, so it is valid.
    Some(unsafe { ((*hm).type_, (*hm).id, (*hm).format.clone()) })
}

/// Convert the subscription of a hook to the text that sets it, or None if it has none.
///
/// # Safety
/// `o` points to a valid options entry.
pub unsafe fn hooks_monitor_to_string(o: *mut options_entry) -> Option<String> {
    // SAFETY: the caller gives a valid entry.
    let hm = unsafe { options_get_monitor_data(o) };
    if hm.is_null() {
        return None;
    }
    // SAFETY: as above.
    let name = unsafe { options_name(o) };
    // SAFETY: the entry holds the monitor, so it is valid.
    let (type_, id, format) = unsafe { ((*hm).type_, (*hm).id, (*hm).format.to_string_lossy()) };

    Some(match type_ {
        monitor_type::MONITOR_SESSION => format!("{name}::{format}"),
        monitor_type::MONITOR_PANE => format!("{name}:%{id}:{format}"),
        monitor_type::MONITOR_ALL_PANES => format!("{name}:%*:{format}"),
        monitor_type::MONITOR_WINDOW => format!("{name}:@{id}:{format}"),
        monitor_type::MONITOR_ALL_WINDOWS => format!("{name}:@*:{format}"),
    })
}
