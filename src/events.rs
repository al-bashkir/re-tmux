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
// WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
// ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
// OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
use std::cell::{Cell, RefCell};

use crate::*;

/// The callback of an event sink: the name of the event, its payload and the data of the sink.
pub type events_cb = unsafe fn(&str, &event_payload, *mut c_void);

/// Event sink.
pub struct events_sink {
    name: String,
    cb: events_cb,
    data: *mut c_void,
    dead: bool,
    generation: u32,
}

// The sinks are boxes so that a pointer to one stays valid when the list grows. The list is never
// borrowed while a callback runs or a payload is dropped: both can add or remove sinks.
thread_local! {
    static EVENTS_SINKS: RefCell<Vec<NonNull<events_sink>>> = const { RefCell::new(Vec::new()) };
    static EVENTS_DISPATCHING: Cell<u32> = const { Cell::new(0) };
    static EVENTS_GENERATION: Cell<u32> = const { Cell::new(0) };
}

/// Free an event sink.
unsafe fn events_free_sink(es: *mut events_sink) {
    EVENTS_SINKS.with_borrow_mut(|sinks| sinks.retain(|&e| e.as_ptr() != es));
    // SAFETY: the sink was made by Box::into_raw and it is out of the list now.
    drop(unsafe { Box::from_raw(es) });
}

/// Free dead event sinks.
unsafe fn events_free_dead() {
    let dead: Vec<_> = EVENTS_SINKS.with_borrow_mut(|sinks| {
        // SAFETY: the sinks in the list are valid.
        let (dead, live) = sinks
            .drain(..)
            .partition(|es| unsafe { (*es.as_ptr()).dead });
        *sinks = live;
        dead
    });
    for es in dead {
        // SAFETY: the sink was made by Box::into_raw and it is out of the list now.
        drop(unsafe { Box::from_raw(es.as_ptr()) });
    }
}

/// Add an event sink.
pub fn events_add_sink(name: &str, cb: events_cb, data: *mut c_void) -> *mut events_sink {
    let generation = EVENTS_GENERATION.get().wrapping_add(1);
    EVENTS_GENERATION.set(generation);

    let es = Box::into_raw(Box::new(events_sink {
        name: name.to_string(),
        cb,
        data,
        dead: false,
        generation,
    }));
    // SAFETY: Box::into_raw does not give a null pointer.
    EVENTS_SINKS.with_borrow_mut(|sinks| sinks.push(unsafe { NonNull::new_unchecked(es) }));
    es
}

/// Remove an event sink: while events are dispatched it is only marked, and freed at the end.
pub unsafe fn events_remove_sink(es: *mut events_sink) {
    // SAFETY: the caller gives a sink from events_add_sink that is not freed yet.
    unsafe {
        if es.is_null() || (*es).dead {
            return;
        }
        if EVENTS_DISPATCHING.get() != 0 {
            (*es).dead = true;
        } else {
            events_free_sink(es);
        }
    }
}

/// Fire an event. The sinks that were added before the event started and are not removed see it
/// in the order they were added. The payload is freed at the end.
pub unsafe fn events_fire(name: &str, mut ep: event_payload) {
    // A sink can run a hook or take any object: not inside a with or with_mut scope.
    assert_no_scope("events_fire");
    let generation = EVENTS_GENERATION.get();

    event_payload_set_string(&mut ep, "event", name.as_bytes());

    if log_get_level() != 0 {
        event_payload_log(&ep, &format!("events_fire: {name}: "));
    }

    EVENTS_DISPATCHING.set(EVENTS_DISPATCHING.get() + 1);
    let mut i = 0;
    while let Some(es) = EVENTS_SINKS.with_borrow(|sinks| sinks.get(i).copied()) {
        i += 1;
        // SAFETY: a sink is freed only when no event is dispatched.
        unsafe {
            let es = es.as_ptr();
            if (*es).dead || (*es).generation > generation {
                continue;
            }
            if (*es).name == name {
                ((*es).cb)(name, &ep, (*es).data);
            }
        }
    }
    EVENTS_DISPATCHING.set(EVENTS_DISPATCHING.get() - 1);
    if EVENTS_DISPATCHING.get() == 0 {
        // SAFETY: no callback runs.
        unsafe { events_free_dead() };
    }
    drop(ep);
}

/// Set the target of a payload from the state that a `cmd_find_from_*` call made (adapter for
/// the code that finds with a `cmd_find_state`: the state has raw pointers).
fn events_set_target_state(ep: &mut event_payload, fs: &cmd_find_state) {
    // SAFETY: a `cmd_find_from_*` call made the state, so its pointers are valid.
    unsafe { event_payload_set_target(ep, fs) };
}

/// Set the target of a payload to a session (adapter for `cmd_find`). A session that is not live
/// has no target.
pub fn events_set_target_session(ep: &mut event_payload, s: SessionId) {
    let s = session_ptr(s);
    if s.is_null() {
        return;
    }
    let mut fs = cmd_find_state::default();
    // SAFETY: `s` is a live session.
    unsafe { cmd_find_from_session(&raw mut fs, s, cmd_find_flags::empty()) };
    events_set_target_state(ep, &fs);
}

/// Set the target of a payload to a window (adapter for `cmd_find`). A window that is gone has
/// no target.
pub fn events_set_target_window(ep: &mut event_payload, w: WindowId) {
    let w = window_ptr_any(w);
    if w.is_null() {
        return;
    }
    let mut fs = cmd_find_state::default();
    // SAFETY: `w` is in its table, so it is valid.
    unsafe { cmd_find_from_window(&raw mut fs, w, cmd_find_flags::empty()) };
    events_set_target_state(ep, &fs);
}

/// Set the target of a payload to a pane (adapter for `cmd_find`). A pane that is gone has no
/// target.
pub fn events_set_target_pane(ep: &mut event_payload, wp: PaneId) {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    let mut fs = cmd_find_state::default();
    // SAFETY: `wp` is in its table, so it is valid.
    unsafe { cmd_find_from_pane(&raw mut fs, wp, cmd_find_flags::empty()) };
    events_set_target_state(ep, &fs);
}

/// Set the target of a payload to a winlink (adapter for `cmd_find`: a winlink has no ID yet).
///
/// # Safety
/// `wl` points to a valid winlink in a session.
pub unsafe fn events_set_target_winlink(ep: &mut event_payload, wl: *mut winlink) {
    let mut fs = cmd_find_state::default();
    // SAFETY: the caller gives a valid winlink.
    unsafe { cmd_find_from_winlink(&raw mut fs, wl, cmd_find_flags::empty()) };
    events_set_target_state(ep, &fs);
}

/// Set the target of a payload to a winlink and a pane in its window (adapter for `cmd_find`).
///
/// # Safety
/// `wl` points to a valid winlink in a session.
pub unsafe fn events_set_target_winlink_pane(ep: &mut event_payload, wl: *mut winlink, wp: PaneId) {
    let wp = pane_ptr_any(wp);
    let mut fs = cmd_find_state::default();
    // SAFETY: the caller gives a valid winlink, and `wp` is null or in its table.
    unsafe { cmd_find_from_winlink_pane(&raw mut fs, wl, wp, cmd_find_flags::empty()) };
    events_set_target_state(ep, &fs);
}

/// Set an item to the window of a pane. A pane that is gone, or has no window, sets nothing.
pub fn events_set_window_of_pane(ep: &mut event_payload, name: &str, wp: PaneId) {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: `wp` is in its table, so it is valid.
    let w = unsafe { (*wp).window };
    if !w.is_null() {
        // SAFETY: the window of a pane is valid.
        let w = unsafe { window_id_of(w) };
        event_payload_set_window_id(ep, name, w);
    }
}

/// A payload for an event of a pane: the pane is the target, and the items "pane" and "window"
/// are the pane and its window.
pub fn events_pane_payload(wp: PaneId) -> event_payload {
    let mut ep = event_payload_create();
    events_set_target_pane(&mut ep, wp);
    event_payload_set_pane_id(&mut ep, "pane", wp);
    events_set_window_of_pane(&mut ep, "window", wp);
    ep
}

/// Fire a client event.
pub unsafe fn events_fire_client(name: &str, c: ClientId) {
    let cp = client_ptr_any(c);
    if cp.is_null() {
        return;
    }
    let mut ep = event_payload_create();
    let mut fs = cmd_find_state::default();

    // SAFETY: `cp` is in its table, so it is valid.
    unsafe { cmd_find_from_client(&raw mut fs, cp, cmd_find_flags::empty()) };
    events_set_target_state(&mut ep, &fs);
    event_payload_set_client_id(&mut ep, "client", c);
    // SAFETY: the pointers of the state come from cmd_find, so they are valid or null.
    unsafe {
        if !fs.s.is_null() {
            event_payload_set_session_id(&mut ep, "session", session_id_of(fs.s));
        }
        if !fs.w.is_null() {
            event_payload_set_window_id(&mut ep, "window", window_id_of(fs.w));
        }
        if !fs.wl.is_null() {
            event_payload_set_int(&mut ep, "window_index", (*fs.wl).idx);
        } else if fs.idx != -1 {
            event_payload_set_int(&mut ep, "window_index", fs.idx);
        }
        if !fs.wp.is_null() {
            event_payload_set_pane_id(&mut ep, "pane", pane_id_of(fs.wp));
        }
        events_fire(name, ep);
    }
}

/// Fire a session event.
pub unsafe fn events_fire_session(name: &str, s: SessionId) {
    let mut ep = event_payload_create();

    events_set_target_session(&mut ep, s);
    event_payload_set_session_id(&mut ep, "session", s);
    // SAFETY: the caller keeps the contract of events_fire.
    unsafe { events_fire(name, ep) };
}

/// Fire a window event.
pub unsafe fn events_fire_window(name: &str, w: WindowId) {
    let mut ep = event_payload_create();

    events_set_target_window(&mut ep, w);
    event_payload_set_window_id(&mut ep, "window", w);
    // SAFETY: the caller keeps the contract of events_fire.
    unsafe { events_fire(name, ep) };
}

/// Fire a pane event.
pub unsafe fn events_fire_pane(name: &str, wp: PaneId) {
    // SAFETY: the caller keeps the contract of events_fire.
    unsafe { events_fire(name, events_pane_payload(wp)) };
}

/// Fire a winlink event (adapter for the callers that have a winlink: it has no ID yet).
pub unsafe fn events_fire_winlink(name: &str, wl: *mut winlink) {
    let mut ep = event_payload_create();

    // SAFETY: the caller gives a valid winlink.
    unsafe {
        events_set_target_winlink(&mut ep, wl);
        event_payload_set_session_id(&mut ep, "session", session_id_of((*wl).session));
        event_payload_set_window_id(&mut ep, "window", window_id_of((*wl).window));
        event_payload_set_int(&mut ep, "window_index", (*wl).idx);
        events_fire(name, ep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn say(text: String) {
        LOG.with_borrow_mut(|log| log.push(text));
    }

    fn log() -> Vec<String> {
        LOG.with_borrow_mut(std::mem::take)
    }

    fn fire(name: &str) {
        let mut ep = event_payload_create();
        event_payload_set_int(&mut ep, "n", 1);
        // SAFETY: the payload has no references.
        unsafe { events_fire(name, ep) };
    }

    /// The data of the sink is the number that it says.
    unsafe fn cb_say(name: &str, ep: &event_payload, data: *mut c_void) {
        let event = event_payload_get_string(ep, "event")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        say(format!("{name}/{event}/{}", data as usize));
    }

    #[test]
    fn sinks_run_in_order_and_by_name() {
        let a = events_add_sink("x", cb_say, std::ptr::dangling_mut::<c_void>());
        let b = events_add_sink("x", cb_say, 2 as *mut c_void);
        let c = events_add_sink("y", cb_say, 3 as *mut c_void);
        fire("x");
        fire("y");
        fire("z");
        assert_eq!(log(), ["x/x/1", "x/x/2", "y/y/3"]);
        // SAFETY: the sinks are valid and no event is dispatched.
        unsafe {
            events_remove_sink(b);
            fire("x");
            assert_eq!(log(), ["x/x/1"]);
            events_remove_sink(a);
            events_remove_sink(c);
            events_remove_sink(null_mut());
        }
        assert!(EVENTS_SINKS.with_borrow(std::vec::Vec::is_empty));
    }

    /// Adds a sink while the event is dispatched.
    unsafe fn cb_add(_name: &str, _ep: &event_payload, data: *mut c_void) {
        say("add".to_string());
        let es = events_add_sink("x", cb_say, 9 as *mut c_void);
        // SAFETY: data is a place for the pointer.
        unsafe { *data.cast::<*mut events_sink>() = es };
    }

    #[test]
    fn sink_added_while_dispatching_waits_for_the_next_event() {
        let mut added: *mut events_sink = null_mut();
        let a = events_add_sink("x", cb_add, (&raw mut added).cast());
        fire("x");
        assert_eq!(log(), ["add"]);
        // SAFETY: the sinks are valid and no event is dispatched.
        unsafe {
            events_remove_sink(a);
            fire("x");
            assert_eq!(log(), ["x/x/9"]);
            events_remove_sink(added);
        }
        assert!(EVENTS_SINKS.with_borrow(std::vec::Vec::is_empty));
    }

    /// Removes the sink that the place in data has, while the event is dispatched.
    unsafe fn cb_remove(_name: &str, _ep: &event_payload, data: *mut c_void) {
        say("remove".to_string());
        // SAFETY: data is a place with a sink.
        unsafe { events_remove_sink(*data.cast::<*mut events_sink>()) };
    }

    #[test]
    fn sink_removed_while_dispatching_is_freed_at_the_end() {
        let victim = Cell::new(events_add_sink("x", cb_say, 5 as *mut c_void));
        let remover = events_add_sink("x", cb_remove, victim.as_ptr().cast());
        fire("x");
        // The victim ran before the remover removed it.
        assert_eq!(log(), ["x/x/5", "remove"]);
        assert_eq!(EVENTS_SINKS.with_borrow(std::vec::Vec::len), 1);
        // SAFETY: the sink is valid and no event is dispatched.
        unsafe { events_remove_sink(remover) };
        assert_eq!(EVENTS_SINKS.with_borrow(std::vec::Vec::len), 0);
    }

    #[test]
    fn dead_sink_does_not_run() {
        let victim = Cell::new(null_mut::<events_sink>());
        let remover = events_add_sink("x", cb_remove, victim.as_ptr().cast());
        victim.set(events_add_sink("x", cb_say, 7 as *mut c_void));
        fire("x");
        assert_eq!(log(), ["remove"]);
        assert_eq!(EVENTS_SINKS.with_borrow(std::vec::Vec::len), 1);
        // SAFETY: the sink is valid and no event is dispatched.
        unsafe { events_remove_sink(remover) };
        assert_eq!(EVENTS_SINKS.with_borrow(std::vec::Vec::len), 0);
    }

    /// Fires an event inside the event.
    unsafe fn cb_nested(_name: &str, _ep: &event_payload, _data: *mut c_void) {
        say("nested".to_string());
        fire("y");
    }

    #[test]
    fn nested_fire() {
        let a = events_add_sink("x", cb_nested, null_mut());
        let b = events_add_sink("y", cb_say, 4 as *mut c_void);
        fire("x");
        assert_eq!(log(), ["nested", "y/y/4"]);
        // SAFETY: the sinks are valid and no event is dispatched.
        unsafe {
            events_remove_sink(a);
            events_remove_sink(b);
        }
        assert_eq!(EVENTS_SINKS.with_borrow(std::vec::Vec::len), 0);
    }
}
