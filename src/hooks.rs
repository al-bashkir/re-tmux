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
//! The hooks: commands that run when an event fires, and the hooks that run when the value of a
//! subscription changes (`set-hook -B`). The callback of a monitor set gets a pointer from the
//! monitor code; it is the only unsafe code of the file.
#![deny(unsafe_code)]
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
    /// The owner of the options that have the hook.
    owner: OptionsOwner,

    /// The set of the subscription. It ends with the monitor (`hooks_monitor_free`).
    set: Option<Box<monitor_set>>,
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

/// Hook command data built from an event payload.
struct hooks_data<'a> {
    /// The name of the hook, as bytes.
    name: &'a [u8],
    fs: cmd_find_state,
    formats: FormatTree,
    /// The owner of the options that have the hook, or none to search the state for it.
    owner: Option<OptionsOwner>,
    client: Option<ClientId>,
    expand: bool,
}

/// The owner that a hook is found for and the owner of the set that holds its entry. The first
/// is the one that the data names, or else the first one that has the hook: the options of the
/// session of the state, then those of its pane and then those of the window of its winlink. None
/// if there is none.
fn hooks_find(hd: &hooks_data, fs: &cmd_find_state) -> Option<(OptionsOwner, OptionsOwner)> {
    if let Some(owner) = hd.owner {
        let has = options_read(&[owner], |sets| sets[0].find_only(hd.name).is_some())?;
        return has.then_some((owner, owner));
    }

    // An object of the state that is gone from its table is left out.
    let (s, wp, wl) = with_state(|st| {
        (
            fs.s.filter(|&s| st.sessions.get(s).is_some()),
            fs.wp.filter(|&wp| st.panes.get(wp).is_some()),
            fs.wl.filter(|&wl| st.winlinks.find(wl).is_some()),
        )
    });
    let find = |owner| options_holder(owner, hd.name).map(|holder| (owner, holder));
    find(s.map_or(OptionsOwner::GlobalSession, OptionsOwner::Session))
        .or_else(|| find(OptionsOwner::Pane(wp?)))
        .or_else(|| find(OptionsOwner::Window(winlink_window(wl?)?)))
}

/// The text of a hook: the command of a user option, or the lists of the items of an array.
enum HookText {
    User(Vec<u8>),
    Lists(Vec<Option<Rc<cmd_list>>>),
}

/// Insert one hook command list (none: nothing). The items go after `item`, or at the end of the
/// global queue if there is no item. It gives the item that the next list goes after.
fn hooks_insert_one(
    item: Option<CmdqItemId>,
    hd: &hooks_data,
    cmdlist: Option<&Rc<cmd_list>>,
    state: &Rc<cmdq_state>,
) -> Option<CmdqItemId> {
    let Some(cmdlist) = cmdlist else {
        return item;
    };
    if log_get_level() != 0 {
        let s = cmd_list_print(cmdlist, 0);
        log_debug!(
            "{}: hook {} is: {}",
            "hooks_insert_one",
            _b(hd.name),
            _b(&s)
        );
    }
    let new_item = cmdq_new_commands(cmdlist, Some(state));
    match item {
        Some(item) => cmdq_insert_after_id(item, new_item),
        None => cmdq_append_id(None, new_item),
    }
}

/// Parse a hook command. If the data has to be expanded, the value is expanded first with the
/// state of the hook and the formats of the data.
fn hooks_parse(
    hd: &hooks_data,
    fs: &cmd_find_state,
    value: &[u8],
) -> Result<Rc<cmd_list>, Vec<u8>> {
    if !hd.expand {
        return cmd_parse_bytes(value, None);
    }

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(hd.client, fs.s, fs.wl, fs.wp);
    ft.merge(&hd.formats);
    cmd_parse_bytes(&ft.expand(value), None)
}

/// Insert commands for a hook (the item is the item that the hook goes after, or none).
fn hooks_insert(mut item: Option<CmdqItemId>, hd: &hooks_data) {
    let __func__ = "hooks_insert";
    log_debug!("{}: inserting hook {}", __func__, _b(hd.name));

    let flags = cmd_find_flags::empty();
    let fs = if hd.fs.is_empty() || !hd.fs.is_valid() {
        cmd_find_state::from_nothing(flags).unwrap_or_else(|| cmd_find_state::cleared(flags))
    } else {
        let mut fs = cmd_find_state::cleared(flags);
        fs.copy_from(&hd.fs);
        fs
    };

    let Some((searched, holder)) = hooks_find(hd, &fs) else {
        log_debug!("{}: hook {} not found", __func__, _b(hd.name));
        return;
    };
    options_write(holder, |set| {
        if let Some(o) = set.find_only_mut(hd.name) {
            o.hook_fired();
        }
    });

    let event = item.and_then(cmdq_get_event_id);
    let mut state = cmdq_state::new(
        Some(&fs),
        event.as_ref(),
        cmdq_state_flags::CMDQ_STATE_NOHOOKS,
    );
    state.add_formats(&hd.formats);
    let state = Rc::new(state);

    // The text is copied out, so the options are not held while the commands are made.
    let Some(text) = options_read(&[searched], |sets| {
        if is_user_option_name(hd.name) {
            HookText::User(sets[0].string(hd.name).to_vec())
        } else {
            HookText::Lists(
                sets[0]
                    .find(hd.name)
                    .map_or_else(Vec::new, options_entry::array_commands),
            )
        }
    }) else {
        return;
    };
    match text {
        HookText::User(value) => match hooks_parse(hd, &fs, &value) {
            Err(error) => {
                log_debug!(
                    "{}: can't parse hook {}: {}",
                    __func__,
                    _b(hd.name),
                    _b(&error)
                );
            }
            Ok(cmdlist) => {
                hooks_insert_one(item, hd, Some(&cmdlist), &state);
            }
        },
        HookText::Lists(cmdlists) => {
            for cmdlist in &cmdlists {
                item = hooks_insert_one(item, hd, cmdlist.as_ref(), &state);
            }
        }
    }
}

/// Insert commands for a hook event. The owner is the one of the options that have the hook, or
/// none to search the state of the payload for it.
fn hooks_insert_event(
    item: Option<CmdqItemId>,
    name: &[u8],
    ep: &event_payload,
    owner: Option<OptionsOwner>,
    expand: bool,
) {
    if let Some(item) = item
        && cmdq_get_flags_id(item).intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS)
    {
        return;
    }

    // The payload holds a reference to the client, so the entry is in the table.
    let c = event_payload_get_client(ep, "client");
    let mut ft = FormatTree::new(c, item, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
    event_payload_add_formats(ep, &mut ft, Some("hook_"));
    ft.add_bytes("hook", name);
    ft.log_debug("hooks_insert_event");

    // The target of the payload holds a reference to each of its objects.
    let flags = cmd_find_flags::empty();
    let hd = hooks_data {
        name,
        fs: event_payload_get_target(ep, flags).unwrap_or_else(|| cmd_find_state::cleared(flags)),
        formats: ft,
        owner,
        client: c,
        expand,
    };

    hooks_insert(item, &hd);
}

/// The name of an event as bytes: the payload has the bytes of the name that was fired, and the
/// text that a callback gets has U+FFFD in place of the bytes that are not valid UTF-8.
fn hooks_event_name<'a>(name: &'a str, ep: &'a event_payload) -> &'a [u8] {
    event_payload_get_string(ep, "event").map_or(name.as_bytes(), CStr::to_bytes)
}

/// Handle an event for hooks.
fn hooks_event_cb(name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    if event_payload_get_sink(ep, "_hooks_monitor").is_some() {
        return;
    }
    let name = hooks_event_name(name, ep);

    if let Some(item) = event_payload_get_cmdq_item_id(ep, "_cmdq_item") {
        hooks_insert_event(Some(item), name, ep, None, false);
        return;
    }

    let nohooks = cmdq_running_in(None).is_some_and(|item| {
        cmdq_get_flags_id(item).intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS)
    });
    if !nohooks {
        hooks_insert_event(None, name, ep, None, false);
    }
}

/// Add a hook event sink. The name is bytes (a `&str` is bytes too).
pub fn hooks_add_event(name: impl ByteName) {
    let name = name.byte_name();
    if hooks_is_event(name) {
        return;
    }

    events_add_sink(name, hooks_event_cb, null_mut());
    with_state(|st| st.hook_events.borrow_mut().push(name.to_vec()));
}

/// Return if a hook event sink exists.
pub fn hooks_is_event(name: impl ByteName) -> bool {
    let name = name.byte_name();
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
/// The commands go after `item`.
pub fn hooks_run(item: CmdqItemId, name: impl ByteName) {
    let name = name.byte_name();
    let mut formats = FormatTree::new(None, None, 0, format_flags::FORMAT_NOJOBS);
    formats.add_bytes("hook", name);
    formats.log_debug("hooks_run");

    let hd = hooks_data {
        name,
        fs: cmdq_get_target_id(item),
        formats,
        owner: None,
        client: cmdq_get_client_id(item),
        expand: false,
    };

    hooks_insert(Some(item), &hd);
}

/// Free a hook monitor. A monitor that is already freed (or never was) does nothing.
pub fn hooks_monitor_free(id: HooksMonitorId) {
    let removed = with_state(|st| st.hook_monitors.monitors.borrow_mut().remove(&id));
    let Some(hm) = removed else {
        return;
    };
    if let Some(sink) = hm.sink {
        events_remove_sink(sink);
    }
    // The set is made by `hooks_monitor_add`, and only the monitor owns it. The monitor left the
    // registry, so the set ends once. The sink is gone, so no event reaches the monitor from here.
    if let Some(set) = hm.set {
        set.end();
    }
}

/// Remove the subscription of a hook of the options of an owner, if it has one. The monitor ends
/// after the options are released.
pub fn hooks_monitor_remove(owner: OptionsOwner, name: impl ByteName) {
    let name = name.byte_name();
    let old = options_write(owner, |set| {
        set.find_only_mut(name).and_then(|o| o.set_monitor(None))
    })
    .flatten();
    if let Some(hm) = old {
        hooks_monitor_free(hm);
    }
}

/// Handle a hook monitor event. Only the sink of the monitor that fired it runs the hook, with
/// the options of the monitor. The data of the sink is the ID of the monitor in its bits.
fn hooks_monitor_hook_cb(name: &str, ep: &event_payload, sink_data: *mut c_void) {
    let hm: HooksMonitorId = id_from_bits(sink_data);
    let name = hooks_event_name(name, ep);

    let Some((sink, owner)) = hooks_monitor_with(hm, |hm| (hm.sink, hm.owner)) else {
        return;
    };
    if let (Some(sink), Some(from)) = (sink, event_payload_get_sink(ep, "_hooks_monitor"))
        && sink == from
    {
        hooks_insert_event(cmdq_running_in(None), name, ep, Some(owner), true);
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
#[expect(unsafe_code)]
unsafe fn hooks_monitor_cb(change_ptr: *mut monitor_change<'_>, data: *mut c_void) {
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

    event_payload_set_string(&mut ep, "value", change.value);
    event_payload_set_string(&mut ep, "last", change.last.unwrap_or_default());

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

    events_fire(change.name, ep);
}

/// Add a subscription to a hook of the options of an owner: when the value of the format changes,
/// the hook runs. The options hold the hook with an empty value if they had none.
pub fn hooks_monitor_add(
    owner: OptionsOwner,
    name: impl ByteName,
    type_: monitor_type,
    id: i32,
    format: &[u8],
    flags: u32,
    fs: &cmd_find_state,
    s: Option<SessionId>,
) {
    let name = name.byte_name();
    let (Ok(_), Ok(cformat)) = (CString::new(name), CString::new(format)) else {
        return;
    };

    hooks_monitor_remove(owner, name);
    let held = options_write(owner, |set| {
        if set.find_only(name).is_none() {
            set.set_string(name, false, b"");
        }
        set.find_only(name).is_some()
    });
    if held != Some(true) {
        return;
    }

    let mut monitor_fs = cmd_find_state::default();
    monitor_fs.copy_from(fs);
    let hm = with_state(|st| {
        let hm = HooksMonitorId(st.hook_monitors.last_id.get().wrapping_add(1));
        st.hook_monitors.last_id.set(hm.0);
        st.hook_monitors.monitors.borrow_mut().insert(
            hm,
            hooks_monitor {
                owner,
                set: None,
                sink: None,
                fs: monitor_fs,
                type_,
                id,
                format: cformat.clone(),
            },
        );
        hm
    });
    // A session that is gone from its table is left out. The monitor is freed only by
    // `hooks_monitor_free`, which removes the sink and ends the set first.
    let set = monitor_set::new_session(
        s.filter(|&s| !session_ptr_any(s).is_null()),
        hooks_monitor_cb,
        id_bits(hm),
    );
    let sink = events_add_sink(name, hooks_monitor_hook_cb, id_bits(hm));
    // The monitor set copies the name and the format.
    set.add(name, type_, id, cformat.to_bytes(), flags);
    with_state(|st| {
        if let Some(entry) = st.hook_monitors.monitors.borrow_mut().get_mut(&hm) {
            entry.set = Some(set);
            entry.sink = Some(sink);
        }
    });
    options_write(owner, |set| {
        if let Some(o) = set.find_only_mut(name) {
            o.set_monitor(Some(hm));
        }
    });
}

/// Get the number of times the subscription of a hook has fired.
pub fn hooks_monitor_get_fire_count(o: &options_entry) -> u32 {
    let Some(hm) = o.monitor() else {
        return 0;
    };
    hooks_monitor_with(hm, |hm| {
        hm.set.as_ref().map_or(0, |set| set.fire_count(o.name()))
    })
    .unwrap_or(0)
}

/// Get the time the subscription of a hook last fired.
pub fn hooks_monitor_get_fire_time(o: &options_entry) -> time_t {
    let Some(hm) = o.monitor() else {
        return 0;
    };
    hooks_monitor_with(hm, |hm| {
        hm.set.as_ref().map_or(0, |set| set.fire_time(o.name()))
    })
    .unwrap_or(0)
}

/// Get the type, id and format of the subscription of a hook, or None if it has none.
pub fn hooks_monitor_get(o: &options_entry) -> Option<(monitor_type, i32, CString)> {
    let hm = o.monitor()?;
    hooks_monitor_with(hm, |hm| (hm.type_, hm.id, hm.format.clone()))
}

/// Convert the subscription of a hook to the bytes of the text that sets it, or None if it has
/// none.
pub fn hooks_monitor_to_bytes(o: &options_entry) -> Option<Vec<u8>> {
    let hm = o.monitor()?;
    let name = o.name();
    let (type_, id, format) = hooks_monitor_with(hm, |hm| (hm.type_, hm.id, hm.format.clone()))?;

    let what = match type_ {
        monitor_type::MONITOR_SESSION => String::new(),
        monitor_type::MONITOR_PANE => format!("%{id}"),
        monitor_type::MONITOR_ALL_PANES => "%*".to_string(),
        monitor_type::MONITOR_WINDOW => format!("@{id}"),
        monitor_type::MONITOR_ALL_WINDOWS => "@*".to_string(),
    };
    Some([name, b":", what.as_bytes(), b":", format.to_bytes()].concat())
}
