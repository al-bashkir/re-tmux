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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::{Cell, RefCell};

use crate::*;

/// The callback of an event sink: the name of the event, its payload and the data of the sink.
pub type events_cb = unsafe fn(&str, &event_payload, *mut c_void);

/// Event sink.
struct events_sink {
    id: EventsSinkId,
    name: String,
    cb: events_cb,
    data: *mut c_void,
    dead: bool,
    generation: u32,
}

/// What the dispatch of an event does with the sink at an index.
enum SinkStep {
    /// There is no sink at the index: the walk is over.
    End,
    /// The sink is dead, is newer than the event or has another name.
    Skip,
    /// The sink gets the event: its callback and its data.
    Run(events_cb, *mut c_void),
}

/// The event sinks of the server, in the order they were added (a field of `ServerState`). The
/// list is never borrowed while a callback runs or a payload is dropped: both can add or remove
/// sinks.
pub struct EventSinks {
    sinks: RefCell<Vec<events_sink>>,
    /// The number of events that are dispatched now (events can nest).
    dispatching: Cell<u32>,
    /// The generation of the newest sink: an event does not go to a sink that is newer than it.
    generation: Cell<u32>,
    /// The last ID that was given.
    last_id: Cell<u64>,
    /// True if a sink is dead and waits for the end of the dispatch to be freed.
    has_dead: Cell<bool>,
}

impl EventSinks {
    pub const fn new() -> Self {
        Self {
            sinks: RefCell::new(Vec::new()),
            dispatching: Cell::new(0),
            generation: Cell::new(0),
            last_id: Cell::new(0),
            has_dead: Cell::new(false),
        }
    }

    /// What event `name` of `generation` does with the sink at `index`.
    fn step(&self, index: usize, name: &str, generation: u32) -> SinkStep {
        match self.sinks.borrow().get(index) {
            None => SinkStep::End,
            Some(es) if es.dead || es.generation > generation || es.name != name => SinkStep::Skip,
            Some(es) => SinkStep::Run(es.cb, es.data),
        }
    }

    /// Free the dead sinks. Dropping a sink runs no other code, so the list can stay borrowed.
    fn free_dead(&self) {
        if self.has_dead.replace(false) {
            self.sinks.borrow_mut().retain(|es| !es.dead);
        }
    }
}

/// Add an event sink. The sink sees the events that start after it was added.
///
/// # Safety
/// `data` stays valid for `cb` until `events_remove_sink` for the sink returns: `cb` is called
/// with it when an event of the name is fired.
pub unsafe fn events_add_sink(name: &str, cb: events_cb, data: *mut c_void) -> EventsSinkId {
    with_state(|st| {
        let ev = &st.events;
        let generation = ev.generation.get().wrapping_add(1);
        ev.generation.set(generation);
        let id = EventsSinkId(ev.last_id.get().wrapping_add(1));
        ev.last_id.set(id.0);

        ev.sinks.borrow_mut().push(events_sink {
            id,
            name: name.to_string(),
            cb,
            data,
            dead: false,
            generation,
        });
        id
    })
}

/// Remove an event sink: while events are dispatched it is only marked, and freed at the end. An
/// ID that is not a sink (removed before) does nothing.
pub fn events_remove_sink(id: EventsSinkId) {
    let removed = with_state(|st| {
        let ev = &st.events;
        let mut sinks = ev.sinks.borrow_mut();
        let i = sinks.iter().position(|es| es.id == id)?;
        if sinks[i].dead {
            return None;
        }
        if ev.dispatching.get() != 0 {
            sinks[i].dead = true;
            ev.has_dead.set(true);
            return None;
        }
        Some(sinks.remove(i))
    });
    drop(removed);
}

/// Fire an event. The sinks that were added before the event started and are not removed see it
/// in the order they were added. The payload is freed at the end.
pub fn events_fire(name: &str, mut ep: event_payload) {
    // A sink can run a hook or take any object: not inside a with or with_mut scope.
    assert_no_scope("events_fire");
    let generation = with_state(|st| st.events.generation.get());

    event_payload_set_string(&mut ep, "event", name.as_bytes());

    if log_get_level() != 0 {
        event_payload_log(&ep, &format!("events_fire: {name}: "));
    }

    // One access of the state for the whole walk: a callback can use the state, too (the list is
    // borrowed only inside `step`).
    with_state(|st| {
        let ev = &st.events;
        ev.dispatching.set(ev.dispatching.get() + 1);
        let mut i = 0;
        loop {
            let step = ev.step(i, name, generation);
            i += 1;
            match step {
                SinkStep::End => break,
                SinkStep::Skip => (),
                // SAFETY: a sink is freed only when no event is dispatched, and the caller of
                // events_add_sink promised that the data is valid until the sink is removed.
                SinkStep::Run(cb, data) => unsafe { cb(name, &ep, data) },
            }
        }
        ev.dispatching.set(ev.dispatching.get() - 1);
        if ev.dispatching.get() == 0 {
            ev.free_dead();
        }
    });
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

/// Set the target of a payload to a winlink (adapter for `cmd_find`, for the callers that have a
/// winlink pointer).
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
pub fn events_fire_client(name: &str, c: ClientId) {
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
    }
    events_fire(name, ep);
}

/// Fire a session event.
pub fn events_fire_session(name: &str, s: SessionId) {
    let mut ep = event_payload_create();

    events_set_target_session(&mut ep, s);
    event_payload_set_session_id(&mut ep, "session", s);
    events_fire(name, ep);
}

/// Fire a window event.
pub fn events_fire_window(name: &str, w: WindowId) {
    let mut ep = event_payload_create();

    events_set_target_window(&mut ep, w);
    event_payload_set_window_id(&mut ep, "window", w);
    events_fire(name, ep);
}

/// Fire a pane event.
pub fn events_fire_pane(name: &str, wp: PaneId) {
    events_fire(name, events_pane_payload(wp));
}

/// Set the target of a payload to a winlink (adapter for `cmd_find`). A winlink that is gone has
/// no target.
pub fn events_set_target_winlink_id(ep: &mut event_payload, wl: WinlinkId) {
    let wl = winlink_ptr(wl);
    if wl.is_null() {
        return;
    }
    // SAFETY: `wl` is in the table of winlinks, so it is valid.
    unsafe { events_set_target_winlink(ep, wl) };
}

/// Fire a winlink event. The payload has the session, the window and the window index of the
/// winlink, if it has them.
pub fn events_fire_winlink_id(name: &str, wl: WinlinkId) {
    let mut ep = event_payload_create();

    events_set_target_winlink_id(&mut ep, wl);
    let items = with_state(|st| {
        st.winlinks.with(wl, |x| {
            (x.session_id, x.window_ref.as_ref().map(Held::id), x.idx)
        })
    });
    if let Some((session, window, idx)) = items {
        if let Some(session) = session {
            event_payload_set_session_id(&mut ep, "session", session);
        }
        if let Some(window) = window {
            event_payload_set_window_id(&mut ep, "window", window);
        }
        event_payload_set_int(&mut ep, "window_index", idx);
    }
    events_fire(name, ep);
}

/// Fire a winlink event (adapter for the callers that have a winlink pointer).
///
/// # Safety
/// `wl` points to a valid winlink.
pub unsafe fn events_fire_winlink(name: &str, wl: *mut winlink) {
    // SAFETY: the caller gives a valid winlink.
    events_fire_winlink_id(name, unsafe { (*wl).id });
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
        events_fire(name, ep);
    }

    /// Add a sink. The data of every sink in these tests is a number or a place that lives until
    /// the end of the test, and the callbacks that read a place are the ones that get one.
    fn add(name: &str, cb: events_cb, data: *mut c_void) -> EventsSinkId {
        // SAFETY: see above.
        unsafe { events_add_sink(name, cb, data) }
    }

    /// The number of sinks in the list, dead ones too.
    fn sink_count() -> usize {
        with_state(|st| st.events.sinks.borrow().len())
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
        let a = add("x", cb_say, std::ptr::dangling_mut::<c_void>());
        let b = add("x", cb_say, 2 as *mut c_void);
        let c = add("y", cb_say, 3 as *mut c_void);
        fire("x");
        fire("y");
        fire("z");
        assert_eq!(log(), ["x/x/1", "x/x/2", "y/y/3"]);
        events_remove_sink(b);
        fire("x");
        assert_eq!(log(), ["x/x/1"]);
        events_remove_sink(a);
        events_remove_sink(c);
        // A sink that is removed already does nothing.
        events_remove_sink(a);
        assert_eq!(sink_count(), 0);
    }

    /// Adds a sink while the event is dispatched.
    unsafe fn cb_add(_name: &str, _ep: &event_payload, data: *mut c_void) {
        say("add".to_string());
        let es = add("x", cb_say, 9 as *mut c_void);
        // SAFETY: data is a place for the ID.
        unsafe { *data.cast::<Option<EventsSinkId>>() = Some(es) };
    }

    #[test]
    fn sink_added_while_dispatching_waits_for_the_next_event() {
        let mut added: Option<EventsSinkId> = None;
        let a = add("x", cb_add, (&raw mut added).cast());
        fire("x");
        assert_eq!(log(), ["add"]);
        events_remove_sink(a);
        fire("x");
        assert_eq!(log(), ["x/x/9"]);
        events_remove_sink(added.unwrap());
        assert_eq!(sink_count(), 0);
    }

    /// Removes the sink that the place in data has, while the event is dispatched.
    unsafe fn cb_remove(_name: &str, _ep: &event_payload, data: *mut c_void) {
        say("remove".to_string());
        // SAFETY: data is a place with a sink.
        if let Some(id) = unsafe { *data.cast::<Option<EventsSinkId>>() } {
            events_remove_sink(id);
        }
    }

    #[test]
    fn sink_removed_while_dispatching_is_freed_at_the_end() {
        let victim = Cell::new(Some(add("x", cb_say, 5 as *mut c_void)));
        let remover = add("x", cb_remove, victim.as_ptr().cast());
        fire("x");
        // The victim ran before the remover removed it.
        assert_eq!(log(), ["x/x/5", "remove"]);
        assert_eq!(sink_count(), 1);
        events_remove_sink(remover);
        assert_eq!(sink_count(), 0);
    }

    #[test]
    fn dead_sink_does_not_run() {
        let victim = Cell::new(None);
        let remover = add("x", cb_remove, victim.as_ptr().cast());
        victim.set(Some(add("x", cb_say, 7 as *mut c_void)));
        fire("x");
        assert_eq!(log(), ["remove"]);
        assert_eq!(sink_count(), 1);
        events_remove_sink(remover);
        assert_eq!(sink_count(), 0);
    }

    #[test]
    fn the_id_of_a_removed_sink_is_not_given_again() {
        let a = add("x", cb_say, 5 as *mut c_void);
        events_remove_sink(a);
        let b = add("x", cb_say, 2 as *mut c_void);
        assert_ne!(a, b);
        // The old ID does not remove the new sink.
        events_remove_sink(a);
        fire("x");
        assert_eq!(log(), ["x/x/2"]);
        events_remove_sink(b);
    }

    /// Fires an event inside the event.
    unsafe fn cb_nested(_name: &str, _ep: &event_payload, _data: *mut c_void) {
        say("nested".to_string());
        fire("y");
    }

    #[test]
    fn nested_fire() {
        let a = add("x", cb_nested, null_mut());
        let b = add("y", cb_say, 4 as *mut c_void);
        fire("x");
        assert_eq!(log(), ["nested", "y/y/4"]);
        events_remove_sink(a);
        events_remove_sink(b);
        assert_eq!(sink_count(), 0);
    }
}
