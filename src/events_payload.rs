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
// WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::collections::BTreeMap;

use crate::*;

/// The value of an item of an event payload. A value that is a client, session, window or pane
/// holds a reference to it, which is released when the value is dropped.
pub enum event_payload_value {
    String(CString),
    Time(time_t),
    Int(i32),
    Uint(u32),
    Client(Held<ClientId>),
    Session(Held<SessionId>),
    Window(Held<WindowId>),
    Pane(Held<PaneId>),
    Pointer(*mut c_void),
    /// An event sink: the payload does not own it.
    Sink(EventsSinkId),
}

/// The names that the log line of the remove of a reference has, for a value and for the target.
const FREE_VALUE: &str = "event_payload_free_value";
const FREE_TARGET: &str = "event_payload_free_target";

/// The target of an event payload: the window index and one reference to each of the session,
/// window and pane. The fields drop in the order they are declared, so the session goes first
/// and the pane last, as in C.
struct event_target {
    idx: i32,
    s: Option<Held<SessionId>>,
    w: Option<Held<WindowId>>,
    wp: Option<Held<PaneId>>,
}

impl Default for event_target {
    /// No target: index -1 and no references.
    fn default() -> Self {
        Self {
            idx: -1,
            s: None,
            w: None,
            wp: None,
        }
    }
}

/// An event payload: the items are in the order of strcmp on their names. The fields drop in the
/// order they are declared: the items go first and the target last, as in C. A drop can remove
/// the last reference of a window and fire "window-closed", so the order is behaviour.
pub struct event_payload {
    items: BTreeMap<String, event_payload_value>,
    target: event_target,
}

/// Set an item. The value that was there before is dropped.
fn event_payload_set_item(ep: &mut event_payload, name: &str, value: event_payload_value) {
    drop(ep.items.insert(name.to_string(), value));
}

/// Create an event payload.
pub fn event_payload_create() -> event_payload {
    event_payload {
        items: BTreeMap::new(),
        target: event_target::default(),
    }
}

/// Set the target from IDs: the payload releases its old target, then takes a reference to the
/// session, the window and the pane in this order.
pub fn event_payload_set_target_id(
    ep: &mut event_payload,
    idx: i32,
    s: Option<SessionId>,
    w: Option<WindowId>,
    wp: Option<PaneId>,
) {
    drop(std::mem::take(&mut ep.target));
    // The fields are made in the order they are written.
    ep.target = event_target {
        idx,
        s: s.map(|id| Held::with_drop_from(id, "event_payload_set_target", FREE_TARGET)),
        w: w.map(|id| Held::with_drop_from(id, "event_payload_set_target", FREE_TARGET)),
        wp: wp.map(|id| Held::with_drop_from(id, "event_payload_set_target", FREE_TARGET)),
    };
}

/// Set the target: the payload takes a reference to the session, window and pane of the state
/// (adapter for the callers that have a `cmd_find_state`).
pub unsafe fn event_payload_set_target(ep: &mut event_payload, fs: *const cmd_find_state) {
    // SAFETY: the caller gives a state with valid pointers.
    unsafe {
        let state = &*fs;
        let wl = NonNull::new(state.wl_ptr());
        // The session and window of the winlink are the target only if the state has none.
        let s = NonNull::new(state.s_ptr())
            .or_else(|| wl.and_then(|wl| NonNull::new((*wl.as_ptr()).session)));
        let idx = wl.map_or(-1, |wl| (*wl.as_ptr()).idx);
        let w = NonNull::new(state.w_ptr())
            .or_else(|| wl.and_then(|wl| NonNull::new((*wl.as_ptr()).window)));
        let wp = NonNull::new(state.wp_ptr());
        event_payload_set_target_id(
            ep,
            idx,
            s.map(|s| session_id_of(s.as_ptr())),
            w.map(|w| window_id_of(w.as_ptr())),
            wp.map(|wp| pane_id_of(wp.as_ptr())),
        );
    }
}

/// Get the target into a state that the caller cleared (its flags are kept). Returns false if
/// there is no valid target (adapter for the code that finds with a `cmd_find_state`).
pub unsafe fn event_payload_get_target(ep: &event_payload, fs: *mut cmd_find_state) -> bool {
    // The target holds a reference to each of its objects, so they are in their tables.
    let t = &ep.target;
    let (idx, ts, tw, twp) = (
        t.idx,
        t.s.as_ref().map_or(null_mut(), |h| session_ptr_any(h.id())),
        t.w.as_ref().map_or(null_mut(), |h| window_ptr_any(h.id())),
        t.wp.as_ref().map_or(null_mut(), |h| pane_ptr_any(h.id())),
    );
    // SAFETY: the target pointers are kept alive by the references of the payload.
    unsafe {
        let mut wl = null_mut();
        let flags = (*fs).flags;

        if idx != -1 && !ts.is_null() && !tw.is_null() && session_alive(ts) {
            wl = winlink_find_by_index(&raw mut (*ts).windows, idx);
            if !wl.is_null() && (*wl).window != tw {
                wl = null_mut();
            }
        }

        cmd_find_clear_state(fs, flags);
        (*fs).set_s_ptr(ts);
        (*fs).set_w_ptr(tw);
        (*fs).set_wp_ptr(twp);
        (*fs).set_wl_ptr(wl);
        (*fs).idx = if wl.is_null() { -1 } else { (*wl).idx };
        if cmd_find_valid_state(fs) {
            return true;
        }

        if !wl.is_null() && !twp.is_null() && window_has_pane((*wl).window, twp) {
            cmd_find_from_winlink_pane(fs, wl, twp, flags);
            if cmd_find_valid_state(fs) {
                return true;
            }
        }

        if !twp.is_null() && cmd_find_from_pane(fs, twp, flags) == 0 && cmd_find_valid_state(fs) {
            return true;
        }

        if !wl.is_null() {
            cmd_find_from_winlink(fs, wl, flags);
            if cmd_find_valid_state(fs) {
                return true;
            }
        }

        if !ts.is_null()
            && !tw.is_null()
            && session_alive(ts)
            && cmd_find_from_session_window(fs, ts, tw, flags) == 0
            && cmd_find_valid_state(fs)
        {
            return true;
        }

        if !ts.is_null() && session_alive(ts) {
            cmd_find_from_session(fs, ts, flags);
            if cmd_find_valid_state(fs) {
                return true;
            }
        }

        if cmd_find_from_nothing(fs, flags) == 0 {
            return true;
        }

        cmd_find_clear_state(fs, flags);
        false
    }
}

/// Set a string item. Like a C string, the value ends at the first NUL.
pub fn event_payload_set_string(ep: &mut event_payload, name: &str, value: &[u8]) {
    let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
    let value = CString::new(&value[..end]).unwrap_or_default();
    event_payload_set_item(ep, name, event_payload_value::String(value));
}

/// Set a number item.
pub fn event_payload_set_int(ep: &mut event_payload, name: &str, value: i32) {
    event_payload_set_item(ep, name, event_payload_value::Int(value));
}

/// Set a time item.
pub fn event_payload_set_time(ep: &mut event_payload, name: &str, value: time_t) {
    event_payload_set_item(ep, name, event_payload_value::Time(value));
}

/// Set an unsigned number item.
pub fn event_payload_set_uint(ep: &mut event_payload, name: &str, value: u32) {
    event_payload_set_item(ep, name, event_payload_value::Uint(value));
}

/// Set a client item: the payload takes a reference to the client.
pub fn event_payload_set_client_id(ep: &mut event_payload, name: &str, c: ClientId) {
    let held = Held::with_drop_from(c, "event_payload_set_client", FREE_VALUE);
    event_payload_set_item(ep, name, event_payload_value::Client(held));
}

/// Set a session item: the payload takes a reference to the session.
pub fn event_payload_set_session_id(ep: &mut event_payload, name: &str, s: SessionId) {
    let held = Held::with_drop_from(s, "event_payload_set_session", FREE_VALUE);
    event_payload_set_item(ep, name, event_payload_value::Session(held));
}

/// Set a window item: the payload takes a reference to the window.
pub fn event_payload_set_window_id(ep: &mut event_payload, name: &str, w: WindowId) {
    let held = Held::with_drop_from(w, "event_payload_set_window", FREE_VALUE);
    event_payload_set_item(ep, name, event_payload_value::Window(held));
}

/// Set a pane item: the payload takes a reference to the pane.
pub fn event_payload_set_pane_id(ep: &mut event_payload, name: &str, wp: PaneId) {
    let held = Held::with_drop_from(wp, "event_payload_set_pane", FREE_VALUE);
    event_payload_set_item(ep, name, event_payload_value::Pane(held));
}

/// Set a client item (adapter for the callers that have a client pointer). A null pointer sets
/// nothing.
pub unsafe fn event_payload_set_client(ep: &mut event_payload, name: &str, c: *mut client) {
    if let Some(c) = NonNull::new(c) {
        // SAFETY: the caller gives null or a valid client.
        let id = unsafe { client_id_of(c.as_ptr()) };
        event_payload_set_client_id(ep, name, id);
    }
}

/// Set a session item (adapter for the callers that have a session pointer). A null pointer sets
/// nothing.
pub unsafe fn event_payload_set_session(ep: &mut event_payload, name: &str, s: *mut session) {
    if let Some(s) = NonNull::new(s) {
        // SAFETY: the caller gives null or a valid session.
        let id = unsafe { session_id_of(s.as_ptr()) };
        event_payload_set_session_id(ep, name, id);
    }
}

/// Set a window item (adapter for the callers that have a window pointer). A null pointer sets
/// nothing.
pub unsafe fn event_payload_set_window(ep: &mut event_payload, name: &str, w: *mut window) {
    if let Some(w) = NonNull::new(w) {
        // SAFETY: the caller gives null or a valid window.
        let id = unsafe { window_id_of(w.as_ptr()) };
        event_payload_set_window_id(ep, name, id);
    }
}

/// Set a pane item (adapter for the callers that have a pane pointer). A null pointer sets
/// nothing.
pub unsafe fn event_payload_set_pane(ep: &mut event_payload, name: &str, wp: *mut window_pane) {
    if let Some(wp) = NonNull::new(wp) {
        // SAFETY: the caller gives null or a valid pane.
        let id = unsafe { pane_id_of(wp.as_ptr()) };
        event_payload_set_pane_id(ep, name, id);
    }
}

/// Set a pointer item: the payload does not own what it points to.
pub fn event_payload_set_pointer(ep: &mut event_payload, name: &str, ptr: *mut c_void) {
    event_payload_set_item(ep, name, event_payload_value::Pointer(ptr));
}

/// Set a sink item: the ID of an event sink, which the payload does not own.
pub fn event_payload_set_sink(ep: &mut event_payload, name: &str, sink: EventsSinkId) {
    event_payload_set_item(ep, name, event_payload_value::Sink(sink));
}

/// Get a sink item.
pub fn event_payload_get_sink(ep: &event_payload, name: &str) -> Option<EventsSinkId> {
    match ep.items.get(name) {
        Some(event_payload_value::Sink(sink)) => Some(*sink),
        _ => None,
    }
}

/// Get a string item.
pub fn event_payload_get_string<'a>(ep: &'a event_payload, name: &str) -> Option<&'a CStr> {
    match ep.items.get(name) {
        Some(event_payload_value::String(s)) => Some(s.as_c_str()),
        _ => None,
    }
}

/// A function that gets an item of an object type. It gives None if there is no such item or it
/// is another type.
macro_rules! event_payload_getter {
    ($fn:ident, $variant:ident, $id:ty) => {
        pub fn $fn(ep: &event_payload, name: &str) -> Option<$id> {
            match ep.items.get(name) {
                Some(event_payload_value::$variant(held)) => Some(held.id()),
                _ => None,
            }
        }
    };
}
event_payload_getter!(event_payload_get_client, Client, ClientId);
event_payload_getter!(event_payload_get_session, Session, SessionId);
event_payload_getter!(event_payload_get_window, Window, WindowId);
event_payload_getter!(event_payload_get_pane, Pane, PaneId);

/// Get a pointer item: NULL if there is none.
pub fn event_payload_get_pointer(ep: &event_payload, name: &str) -> *mut c_void {
    match ep.items.get(name) {
        Some(event_payload_value::Pointer(ptr)) => *ptr,
        _ => null_mut(),
    }
}

/// The text of a value.
fn event_payload_item_print(value: &event_payload_value) -> Vec<u8> {
    match value {
        event_payload_value::String(s) => s.as_bytes().to_vec(),
        event_payload_value::Time(t) => format!("{t}").into_bytes(),
        event_payload_value::Int(n) => format!("{n}").into_bytes(),
        event_payload_value::Uint(n) => format!("{n}").into_bytes(),
        event_payload_value::Client(c) => {
            let c = client_ptr_any(c.id());
            // SAFETY: the value holds a reference, so the client is not freed.
            let name = NonNull::new(c).map_or(null(), |c| unsafe { (*c.as_ptr()).name });
            if name.is_null() {
                b"(null)".to_vec()
            } else {
                // SAFETY: the name of a client is a C string.
                unsafe { CStr::from_ptr(name.cast()) }.to_bytes().to_vec()
            }
        }
        event_payload_value::Session(s) => format!("${}", s.id().0).into_bytes(),
        event_payload_value::Window(w) => format!("@{}", w.id().0).into_bytes(),
        event_payload_value::Pane(wp) => format!("%{}", wp.id().0).into_bytes(),
        event_payload_value::Pointer(ptr) => format!("{:p}", *ptr).into_bytes(),
        event_payload_value::Sink(sink) => format!("{}", sink.0).into_bytes(),
    }
}

/// The names and texts of the items of a payload in order. The items whose names start with an
/// underscore are private to the code and are left out.
pub fn event_payload_texts(ep: &event_payload) -> Vec<(&str, Vec<u8>)> {
    ep.items
        .iter()
        .filter(|(key, _)| !key.starts_with('_'))
        .map(|(key, value)| (key.as_str(), event_payload_item_print(value)))
        .collect()
}

/// Add the items of a payload as formats. The items whose names start with an underscore are
/// private to the code and are left out; a session or window also adds its name.
///
/// # Safety
/// `ft` is a valid format tree.
pub unsafe fn event_payload_add_formats(
    ep: &event_payload,
    ft: *mut format_tree,
    prefix: Option<&str>,
) {
    let prefix = prefix.unwrap_or("");
    for (key, value) in &ep.items {
        if key.starts_with('_') {
            continue;
        }

        let text = CString::new(event_payload_item_print(value)).unwrap_or_default();
        // SAFETY: the caller gives a valid format tree.
        unsafe { format_add_cstr(ft, &format!("{prefix}{key}"), text.as_ptr().cast()) };

        match value {
            event_payload_value::Session(s) => {
                let s = session_ptr_any(s.id());
                if !s.is_null() {
                    // SAFETY: the value holds a reference, so the session is not freed. The
                    // caller gives a valid format tree.
                    unsafe {
                        format_add!(ft, &format!("{prefix}{key}_name"), "{}", (*s).name);
                    }
                }
            }
            event_payload_value::Window(w) => {
                let w = window_ptr_any(w.id());
                if !w.is_null() {
                    // SAFETY: the value holds a reference, so the window is not freed. The
                    // caller gives a valid format tree.
                    unsafe { format_add_cstr(ft, &format!("{prefix}{key}_name"), (*w).name_ptr()) };
                }
            }
            _ => (),
        }
    }
}

/// Log a payload.
pub fn event_payload_log(ep: &event_payload, prefix: &str) {
    let mut text = String::new();
    for (key, value) in &ep.items {
        if !text.is_empty() {
            text.push_str(", ");
        }
        text.push_str(key);
        text.push('=');
        text.push_str(&String::from_utf8_lossy(&event_payload_item_print(value)));
    }
    log_debug!("{prefix}{text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_twice_replaces() {
        let mut ep = event_payload_create();
        event_payload_set_string(&mut ep, "a", b"one");
        event_payload_set_string(&mut ep, "a", b"two");
        event_payload_set_int(&mut ep, "n", -3);
        event_payload_set_uint(&mut ep, "u", u32::MAX);
        event_payload_set_time(&mut ep, "t", 1_700_000_000);
        assert_eq!(event_payload_get_string(&ep, "a"), Some(c"two"));
        assert_eq!(event_payload_get_string(&ep, "n"), None);
        assert_eq!(event_payload_get_string(&ep, "none"), None);
        assert_eq!(text(&ep, "a"), "two");
        assert_eq!(text(&ep, "n"), "-3");
        assert_eq!(text(&ep, "u"), "4294967295");
        assert_eq!(text(&ep, "t"), "1700000000");
        assert_eq!(ep.items.len(), 4);
    }

    /// The text of an item that has no references.
    fn text(ep: &event_payload, name: &str) -> String {
        String::from_utf8(event_payload_item_print(&ep.items[name])).unwrap()
    }

    #[test]
    fn string_ends_at_nul() {
        let mut ep = event_payload_create();
        event_payload_set_string(&mut ep, "a", b"ab\0cd");
        event_payload_set_string(&mut ep, "b", b"caf\xc3\xa9\xff");
        assert_eq!(event_payload_get_string(&ep, "a"), Some(c"ab"));
        assert_eq!(
            event_payload_get_string(&ep, "b").map(CStr::to_bytes),
            Some(&b"caf\xc3\xa9\xff"[..])
        );
    }

    #[test]
    fn pointer_item() {
        let mut ep = event_payload_create();
        let mut x = 0u8;
        let ptr: *mut c_void = (&raw mut x).cast();
        assert!(event_payload_get_pointer(&ep, "_p").is_null());
        event_payload_set_pointer(&mut ep, "_p", ptr);
        assert_eq!(event_payload_get_pointer(&ep, "_p"), ptr);
        assert_eq!(text(&ep, "_p"), format!("{ptr:p}"));
    }

    #[test]
    fn sink_item() {
        let mut ep = event_payload_create();
        assert_eq!(event_payload_get_sink(&ep, "_s"), None);
        event_payload_set_sink(&mut ep, "_s", EventsSinkId(7));
        assert_eq!(event_payload_get_sink(&ep, "_s"), Some(EventsSinkId(7)));
        assert_eq!(event_payload_get_sink(&ep, "_none"), None);
        assert_eq!(text(&ep, "_s"), "7");
        // Another type of item is not a sink.
        event_payload_set_int(&mut ep, "_n", 7);
        assert_eq!(event_payload_get_sink(&ep, "_n"), None);
    }

    #[test]
    fn items_in_key_order() {
        let mut ep = event_payload_create();
        for key in ["b", "_x", "a", "B", "a_name"] {
            event_payload_set_int(&mut ep, key, 1);
        }
        let keys: Vec<&str> = ep.items.keys().map(String::as_str).collect();
        assert_eq!(keys, ["B", "_x", "a", "a_name", "b"]);
    }
}
