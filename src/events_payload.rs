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
use std::collections::BTreeMap;

use crate::*;

/// The value of an item of an event payload. A value that is a client, session, window or pane
/// holds a reference to it, which is released when the value is dropped.
pub enum event_payload_value {
    String(CString),
    Time(time_t),
    Int(i32),
    Uint(u32),
    Client(NonNull<client>),
    Session(NonNull<session>),
    Window(NonNull<window>),
    Pane(NonNull<window_pane>),
    Pointer(*mut c_void),
}

impl Drop for event_payload_value {
    fn drop(&mut self) {
        let from = c!("event_payload_free_value");
        // SAFETY: the setters took one reference for each of these values.
        unsafe {
            match self {
                event_payload_value::Client(c) => server_client_unref(c.as_ptr()),
                event_payload_value::Session(s) => session_remove_ref(s.as_ptr(), from),
                event_payload_value::Window(w) => window_remove_ref(w.as_ptr(), from),
                event_payload_value::Pane(wp) => window_pane_remove_ref(wp.as_ptr(), from),
                event_payload_value::String(_)
                | event_payload_value::Time(_)
                | event_payload_value::Int(_)
                | event_payload_value::Uint(_)
                | event_payload_value::Pointer(_) => (),
            }
        }
    }
}

/// An event payload: the items are in the order of strcmp on their names.
pub struct event_payload {
    items: BTreeMap<String, event_payload_value>,
    target: cmd_find_state,
}

/// Release the references of the target of a payload and clear it.
unsafe fn event_payload_free_target(ep: &mut event_payload) {
    let from = c!("event_payload_free_target");
    // SAFETY: the target holds one reference to each of its session, window and pane.
    unsafe {
        let target = &raw mut ep.target;

        if !(*target).s.is_null() {
            session_remove_ref((*target).s, from);
        }
        if !(*target).w.is_null() {
            window_remove_ref((*target).w, from);
        }
        if !(*target).wp.is_null() {
            window_pane_remove_ref((*target).wp, from);
        }

        cmd_find_clear_state(target, cmd_find_flags::empty());
    }
}

impl Drop for event_payload {
    fn drop(&mut self) {
        // The items go first and the target last, as in C.
        drop(std::mem::take(&mut self.items));
        // SAFETY: the target is owned by the payload.
        unsafe { event_payload_free_target(self) };
    }
}

/// Set an item. The value that was there before is dropped.
fn event_payload_set_item(ep: &mut event_payload, name: &str, value: event_payload_value) {
    drop(ep.items.insert(name.to_string(), value));
}

/// Create an event payload.
pub fn event_payload_create() -> event_payload {
    // SAFETY: cmd_find_state is plain data and is cleared before it is used.
    unsafe {
        let mut ep = event_payload {
            items: BTreeMap::new(),
            target: zeroed(),
        };
        cmd_find_clear_state(&raw mut ep.target, cmd_find_flags::empty());
        ep
    }
}

/// Set the target: the payload takes a reference to the session, window and pane of the state.
pub unsafe fn event_payload_set_target(ep: &mut event_payload, fs: *const cmd_find_state) {
    let from = c!("event_payload_set_target");
    // SAFETY: the caller gives a state with valid pointers.
    unsafe {
        event_payload_free_target(ep);
        let target = &raw mut ep.target;

        if !(*fs).s.is_null() {
            session_add_ref((*fs).s, from);
            (*target).s = (*fs).s;
        }
        if !(*fs).wl.is_null() {
            (*target).idx = (*(*fs).wl).idx;
            if (*target).s.is_null() {
                session_add_ref((*(*fs).wl).session, from);
                (*target).s = (*(*fs).wl).session;
            }
        } else {
            (*target).idx = -1;
        }
        if !(*fs).w.is_null() {
            window_add_ref((*fs).w, from);
            (*target).w = (*fs).w;
        } else if !(*fs).wl.is_null() {
            window_add_ref((*(*fs).wl).window, from);
            (*target).w = (*(*fs).wl).window;
        }
        if !(*fs).wp.is_null() {
            window_pane_add_ref((*fs).wp, from);
            (*target).wp = (*fs).wp;
        }
    }
}

/// Get the target into a state that the caller cleared (its flags are kept). Returns false if
/// there is no valid target.
pub unsafe fn event_payload_get_target(ep: &event_payload, fs: *mut cmd_find_state) -> bool {
    // SAFETY: the target pointers are kept alive by the references of the payload.
    unsafe {
        let t = &raw const ep.target;
        let mut wl = null_mut();
        let flags = (*fs).flags;

        if (*t).idx != -1
            && !(*t).s.is_null()
            && !(*t).w.is_null()
            && session_alive((*t).s)
        {
            wl = winlink_find_by_index(&raw mut (*(*t).s).windows, (*t).idx);
            if !wl.is_null() && (*wl).window != (*t).w {
                wl = null_mut();
            }
        }

        cmd_find_clear_state(fs, flags);
        (*fs).s = (*t).s;
        (*fs).w = (*t).w;
        (*fs).wp = (*t).wp;
        (*fs).wl = wl;
        (*fs).idx = if wl.is_null() { -1 } else { (*wl).idx };
        if cmd_find_valid_state(fs) {
            return true;
        }

        if !wl.is_null() && !(*t).wp.is_null() && window_has_pane((*wl).window, (*t).wp) {
            cmd_find_from_winlink_pane(fs, wl, (*t).wp, flags);
            if cmd_find_valid_state(fs) {
                return true;
            }
        }

        if !(*t).wp.is_null()
            && cmd_find_from_pane(fs, (*t).wp, flags) == 0
            && cmd_find_valid_state(fs)
        {
            return true;
        }

        if !wl.is_null() {
            cmd_find_from_winlink(fs, wl, flags);
            if cmd_find_valid_state(fs) {
                return true;
            }
        }

        if !(*t).s.is_null()
            && !(*t).w.is_null()
            && session_alive((*t).s)
            && cmd_find_from_session_window(fs, (*t).s, (*t).w, flags) == 0
            && cmd_find_valid_state(fs)
        {
            return true;
        }

        if !(*t).s.is_null() && session_alive((*t).s) {
            cmd_find_from_session(fs, (*t).s, flags);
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
pub unsafe fn event_payload_set_client(ep: &mut event_payload, name: &str, c: *mut client) {
    // SAFETY: the caller gives a valid client.
    unsafe {
        let Some(c) = NonNull::new(c) else { return };
        (*c.as_ptr()).references += 1;
        event_payload_set_item(ep, name, event_payload_value::Client(c));
    }
}

/// Set a session item: the payload takes a reference to the session.
pub unsafe fn event_payload_set_session(ep: &mut event_payload, name: &str, s: *mut session) {
    // SAFETY: the caller gives a valid session.
    unsafe {
        let Some(s) = NonNull::new(s) else { return };
        session_add_ref(s.as_ptr(), c!("event_payload_set_session"));
        event_payload_set_item(ep, name, event_payload_value::Session(s));
    }
}

/// Set a window item: the payload takes a reference to the window.
pub unsafe fn event_payload_set_window(ep: &mut event_payload, name: &str, w: *mut window) {
    // SAFETY: the caller gives a valid window.
    unsafe {
        let Some(w) = NonNull::new(w) else { return };
        window_add_ref(w.as_ptr(), c!("event_payload_set_window"));
        event_payload_set_item(ep, name, event_payload_value::Window(w));
    }
}

/// Set a pane item: the payload takes a reference to the pane.
pub unsafe fn event_payload_set_pane(ep: &mut event_payload, name: &str, wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    unsafe {
        let Some(wp) = NonNull::new(wp) else { return };
        window_pane_add_ref(wp.as_ptr(), c!("event_payload_set_pane"));
        event_payload_set_item(ep, name, event_payload_value::Pane(wp));
    }
}

/// Set a pointer item: the payload does not own what it points to.
pub fn event_payload_set_pointer(ep: &mut event_payload, name: &str, ptr: *mut c_void) {
    event_payload_set_item(ep, name, event_payload_value::Pointer(ptr));
}

/// Get a string item.
pub fn event_payload_get_string<'a>(ep: &'a event_payload, name: &str) -> Option<&'a CStr> {
    match ep.items.get(name) {
        Some(event_payload_value::String(s)) => Some(s.as_c_str()),
        _ => None,
    }
}

/// A function that gets an item of an object type: None if there is no such item or it is
/// another type.
macro_rules! event_payload_getter {
    ($fn:ident, $variant:ident, $type:ty) => {
        pub fn $fn(ep: &event_payload, name: &str) -> Option<NonNull<$type>> {
            match ep.items.get(name) {
                Some(event_payload_value::$variant(object)) => Some(*object),
                _ => None,
            }
        }
    };
}
event_payload_getter!(event_payload_get_client, Client, client);
event_payload_getter!(event_payload_get_session, Session, session);
event_payload_getter!(event_payload_get_window, Window, window);
event_payload_getter!(event_payload_get_pane, Pane, window_pane);

/// Get a pointer item: NULL if there is none.
pub fn event_payload_get_pointer(ep: &event_payload, name: &str) -> *mut c_void {
    match ep.items.get(name) {
        Some(event_payload_value::Pointer(ptr)) => *ptr,
        _ => null_mut(),
    }
}

/// The text of a value.
unsafe fn event_payload_item_print(value: &event_payload_value) -> Vec<u8> {
    // SAFETY: the values that are references are kept alive by the payload.
    unsafe {
        match value {
            event_payload_value::String(s) => s.as_bytes().to_vec(),
            event_payload_value::Time(t) => format!("{}", i64::from(*t)).into_bytes(),
            event_payload_value::Int(n) => format!("{n}").into_bytes(),
            event_payload_value::Uint(n) => format!("{n}").into_bytes(),
            event_payload_value::Client(c) => {
                let name = (*c.as_ptr()).name;
                if name.is_null() {
                    b"(null)".to_vec()
                } else {
                    CStr::from_ptr(name.cast()).to_bytes().to_vec()
                }
            }
            event_payload_value::Session(s) => format!("${}", (*s.as_ptr()).id).into_bytes(),
            event_payload_value::Window(w) => format!("@{}", (*w.as_ptr()).id).into_bytes(),
            event_payload_value::Pane(wp) => format!("%{}", (*wp.as_ptr()).id).into_bytes(),
            event_payload_value::Pointer(ptr) => format!("{:p}", *ptr).into_bytes(),
        }
    }
}

/// The names and texts of the items of a payload in order. The items whose names start with an
/// underscore are private to the code and are left out.
pub unsafe fn event_payload_texts(ep: &event_payload) -> Vec<(&str, Vec<u8>)> {
    // SAFETY: see event_payload_item_print.
    unsafe {
        ep.items
            .iter()
            .filter(|(key, _)| !key.starts_with('_'))
            .map(|(key, value)| (key.as_str(), event_payload_item_print(value)))
            .collect()
    }
}

/// Add the items of a payload as formats. The items whose names start with an underscore are
/// private to the code and are left out; a session or window also adds its name.
pub unsafe fn event_payload_add_formats(
    ep: &event_payload,
    ft: *mut format_tree,
    prefix: Option<&str>,
) {
    let prefix = prefix.unwrap_or("");
    // SAFETY: see event_payload_item_print.
    unsafe {
        for (key, value) in &ep.items {
            if key.starts_with('_') {
                continue;
            }

            let text = CString::new(event_payload_item_print(value)).unwrap_or_default();
            format_add_cstr(ft, &format!("{prefix}{key}"), text.as_ptr().cast());

            match value {
                event_payload_value::Session(s) => {
                    format_add!(ft, &format!("{prefix}{key}_name"), "{}", (*s.as_ptr()).name);
                }
                event_payload_value::Window(w) => {
                    format_add_cstr(ft, &format!("{prefix}{key}_name"), (*w.as_ptr()).name);
                }
                _ => (),
            }
        }
    }
}

/// Log a payload.
pub unsafe fn event_payload_log(ep: &event_payload, prefix: &str) {
    // SAFETY: see event_payload_item_print.
    unsafe {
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
        // SAFETY: the item has no reference.
        String::from_utf8(unsafe { event_payload_item_print(&ep.items[name]) }).unwrap()
    }

    #[test]
    fn string_ends_at_nul() {
        let mut ep = event_payload_create();
        event_payload_set_string(&mut ep, "a", b"ab\0cd");
        event_payload_set_string(&mut ep, "b", b"caf\xc3\xa9\xff");
        assert_eq!(event_payload_get_string(&ep, "a"), Some(c"ab"));
        assert_eq!(event_payload_get_string(&ep, "b").map(CStr::to_bytes), Some(&b"caf\xc3\xa9\xff"[..]));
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
    fn items_in_key_order() {
        let mut ep = event_payload_create();
        for key in ["b", "_x", "a", "B", "a_name"] {
            event_payload_set_int(&mut ep, key, 1);
        }
        let keys: Vec<&str> = ep.items.keys().map(String::as_str).collect();
        assert_eq!(keys, ["B", "_x", "a", "a_name", "b"]);
    }
}
