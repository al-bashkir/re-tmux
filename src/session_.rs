// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use std::rc::Rc;

use crate::options_::*;
use crate::*;

/// True if `s` is a live session. It compares pointers and never reads `*s`: the memory can be
/// freed already.
pub fn session_alive(s: *mut session) -> bool {
    session_is_live(s)
}

/// Find session by name.
pub fn session_find(name: &str) -> *mut session {
    find_session_by_name(name).map_or(null_mut(), NonNull::as_ptr)
}

/// Find session by id parsed from a string.
pub fn session_find_by_id_str(s: &str) -> *mut session {
    if !s.starts_with('$') {
        return null_mut();
    }

    let Ok(id) = strtonum_(&s[1..], 0, u32::MAX) else {
        return null_mut();
    };
    session_find_by_id(id).map_or(null_mut(), NonNull::as_ptr)
}

/// Find session by id.
pub fn session_find_by_id(id: u32) -> Option<NonNull<session>> {
    with_state(|st| st.sessions.find(SessionId(id)))
}

/// The IDs of the winlinks of a session in index order. The walk has the next winlink before the
/// body of a loop runs, so the body can remove the current winlink (see `IdWalk`).
pub fn session_winlink_ids(s: SessionId) -> impl Iterator<Item = WinlinkId> {
    IdWalk::new(SessionWinlinks(s))
}

/// The winlinks of a session in index order (adapter for the old loops over `s.windows`). The
/// same walk as `session_winlink_ids`.
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_winlinks(s: *const session) -> impl Iterator<Item = NonNull<winlink>> {
    // SAFETY: the caller gives a valid session. The walk asks the table for the session and the
    // winlinks, so it does not keep the pointer.
    session_winlink_ids(SessionId(unsafe { (*s).id }))
        .filter_map(|id| with_state(|st| st.winlinks.find(id)))
}

/// The index of the winlinks of a session (live or closed) as a list of IDs for `IdWalk`. Each
/// step asks the session again, so the body of a loop can change the index.
struct SessionWinlinks(SessionId);

impl SessionWinlinks {
    fn with_index<R>(&self, f: impl FnOnce(&winlinks) -> R) -> Option<R> {
        with_state(|st| st.sessions.with_any(self.0, |s| f(&s.windows)))
    }

    /// The window index of a winlink, or none if it is not in the table.
    fn idx_of(id: WinlinkId) -> Option<i32> {
        winlink_idx(id)
    }
}

impl IdList for SessionWinlinks {
    type Id = WinlinkId;

    fn first(&self) -> Option<WinlinkId> {
        self.with_index(|index| index.first().map(|(_, id)| id))
            .flatten()
    }

    fn after(&self, id: WinlinkId) -> Option<WinlinkId> {
        let idx = Self::idx_of(id)?;
        self.with_index(|index| index.next(&idx).map(|(_, id)| id))
            .flatten()
    }

    fn contains(&self, id: WinlinkId) -> bool {
        Self::idx_of(id)
            .is_some_and(|idx| self.with_index(|index| index.get(&idx)) == Some(Some(id)))
    }
}

/// The first winlink of a session in index order, or null if it has none (adapter for the old
/// code that reads `s.windows`).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_winlink_first(s: *const session) -> *mut winlink {
    // SAFETY: the caller gives a valid session.
    unsafe { (*s).windows.first() }.map_or(null_mut(), |(_, id)| winlink_ptr(id))
}

/// The last winlink of a session in index order, or null if it has none (adapter for the old
/// code that reads `s.windows`).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_winlink_last(s: *const session) -> *mut winlink {
    // SAFETY: the caller gives a valid session.
    unsafe { (*s).windows.last() }.map_or(null_mut(), |(_, id)| winlink_ptr(id))
}

/// The current winlink of a session.
pub fn session_curw(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| st.sessions.with_any(s, |s| s.curw_id)).flatten()
}

/// Set the current winlink of a session and the mirror pointer of it (the only writer of both).
pub fn session_set_curw_id(s: SessionId, wl: Option<WinlinkId>) {
    let curw = wl.map_or(null_mut(), winlink_ptr);
    with_state(|st| {
        st.sessions.with_mut_any(s, |s| {
            s.curw_id = wl;
            s.curw = curw;
        })
    });
}

/// Set the current winlink of a session and the mirror pointer of it (adapter for the old callers
/// that have pointers).
///
/// # Safety
/// `s` points to a live or closed session, and `wl` is null or points to a live winlink.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn session_set_curw(s: *mut session, wl: *mut winlink) {
    // SAFETY: the caller gives a valid session, and a valid winlink if `wl` is not null.
    session_set_curw_id(SessionId(unsafe { (*s).id }), unsafe {
        (!wl.is_null()).then(|| (*wl).id)
    });
}

/// Create a new session. The table owns it until `session_free` takes it back. `env` is the
/// environment that the session owns from now on (`session_free` frees it).
pub fn session_create_id(
    prefix: Option<&str>,
    name: Option<&str>,
    cwd: &CStr,
    env: *mut Environ,
    options: Option<OwnedOptions>,
    tio: Option<termios>,
) -> SessionId {
    let (id, name): (u32, Cow<'static, str>) = if let Some(name) = name {
        (take_next_session_id(), name.to_string().into())
    } else {
        loop {
            let id = take_next_session_id();
            let name: Cow<'static, str> = if let Some(prefix) = prefix {
                format!("{prefix}-{id}").into()
            } else {
                format!("{id}").into()
            };

            if find_session_by_name(&name).is_none() {
                break (id, name);
            }
        }
    };

    let zero_time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut s = Box::new(session {
        id,
        name,
        cwd: Some(cwd.to_owned()),
        creation_time: zero_time,
        last_attached_time: zero_time,
        activity_time: zero_time,
        last_activity_time: zero_time,
        lock_timer: Timer::new(),
        curw_id: None,
        curw: null_mut(),
        lastw: Vec::new(),
        windows: RbIndex::new(),
        statusat: 0,
        statuslines: 0,
        options,
        flags: 0,
        attached: 0,
        tio: tio.map(Box::new),
        environ: env,
    });
    // SAFETY: `s` is a valid session that this function owns.
    unsafe { status_update_cache(s.as_mut()) };

    log_debug!("new session {} ${}", s.name, s.id);

    let Some(creation_time) = now() else {
        fatal("gettimeofday failed");
    };
    s.creation_time = creation_time;
    insert_session(s);

    let id = SessionId(id);
    session_update_activity_id(id, Some(creation_time));
    id
}

/// Create a new session (adapter for the old callers that have pointers).
///
/// # Safety
/// `prefix` is null or a C string. `cwd` is a C string. `env` is the environment that the session
/// owns from now on. `oo` is null or made by `options_create`, and the session owns it from now
/// on. `tio` is null or points to a `termios`.
pub unsafe fn session_create(
    prefix: *const u8,
    name: Option<&str>,
    cwd: *const u8,
    env: *mut Environ,
    oo: *mut options,
    tio: *mut termios,
) -> *mut session {
    // SAFETY: the caller gives the C strings, the options and the termios as described.
    let (prefix, cwd, oo, tio) = unsafe {
        (
            (!prefix.is_null())
                .then(|| String::from_utf8_lossy(CStr::from_ptr(prefix.cast()).to_bytes())),
            CStr::from_ptr(cwd.cast()),
            OwnedOptions::from_raw(oo),
            (!tio.is_null()).then(|| *tio),
        )
    };
    session_ptr(session_create_id(
        prefix.as_deref(),
        name,
        cwd,
        env,
        oo,
        tio,
    ))
}

/// The references to a session, live or closed (0 if the session is gone).
pub fn session_references(id: SessionId) -> u32 {
    with_state(|st| st.sessions.references(id)).unwrap_or(0)
}

/// Add a reference to a session by ID. `from` is the name of the caller for the log.
pub fn session_add_ref_id(id: SessionId, from: impl std::fmt::Display) {
    let Some((refs, s)) = with_state(|st| Some((st.sessions.add_ref(id)?, st.sessions.get(id)?)))
    else {
        return;
    };
    // SAFETY: the entry exists, so the session is valid (live or closed).
    let name = unsafe { &(*s.as_ptr()).name };
    log_debug!("{}: {} {}, now {}", "session_add_ref", name, from, refs);
}

/// Remove a reference from a session by ID. At 0 the free is scheduled for the next loop pass.
pub fn session_remove_ref_id(id: SessionId, from: impl std::fmt::Display) {
    let Some((refs, s)) =
        with_state(|st| Some((st.sessions.remove_ref(id)?, st.sessions.get(id)?)))
    else {
        return;
    };
    // SAFETY: the entry exists, so the session is valid (live or closed).
    let name = unsafe { &(*s.as_ptr()).name };
    log_debug!("{}: {} {}, now {}", "session_remove_ref", name, from, refs);

    if refs == 0 {
        // session_free looks the session up and does nothing if it is gone.
        event_once_id(session_free, id);
    }
}

impl Counted for SessionId {
    fn add_ref(self, from: &'static str) {
        session_add_ref_id(self, from);
    }

    fn remove_ref(self, from: &'static str) {
        session_remove_ref_id(self, from);
    }
}

/// Add a reference to a session (adapter for the callers that have a session pointer).
pub unsafe fn session_add_ref(s: *mut session, from: *const u8) {
    // SAFETY: the caller gives a live or closed session and a C string.
    unsafe { session_add_ref_id(SessionId((*s).id), _s(from)) };
}

/// Remove a reference from a session (adapter for the callers that have a session pointer).
pub unsafe fn session_remove_ref(s: *mut session, from: *const u8) {
    // SAFETY: the caller gives a live or closed session and a C string.
    unsafe { session_remove_ref_id(SessionId((*s).id), _s(from)) };
}

/// Free a session that has no references (`arg` has its ID in the bits, see `id_bits`). A session
/// with a reference again is freed when that reference goes. When the references go 0, 1, 0, the
/// free is scheduled twice: the second call finds no session and does nothing (C reads freed
/// memory).
pub extern "C-unwind" fn session_free(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: SessionId = id_from_bits(arg);
    let Some(name) = with_state(|st| st.sessions.with_any(id, |s| s.name.clone())) else {
        return;
    };
    let references = session_references(id);
    log_debug!("session {} freed ({} references)", name, references);

    if references == 0 {
        let taken = with_state(|st| {
            st.sessions
                .with_mut_any(id, |s| (s.environ, s.options.take()))
        });
        if let Some((env, options)) = taken {
            // SAFETY: the session owned the environment, and nothing else has it now: the field
            // keeps the pointer, but the session goes in the next step.
            unsafe { environ_free(env) };
            // The drop frees the options here, as `options_free` did.
            drop(options);
        }
        // The drop frees the name and the session.
        drop(remove_session(id));
    }
}

/// Set the working directory of a session.
pub fn session_set_cwd(s: SessionId, cwd: &CStr) {
    // The old value drops outside the scope.
    let old = with_state(|st| {
        st.sessions
            .with_mut_any(s, |s| s.cwd.replace(cwd.to_owned()))
    });
    drop(old);
}

/// Destroy a session. `from` is the name of the caller for the log.
pub fn session_destroy_id(s: SessionId, notify: bool, from: impl std::fmt::Display) {
    let Some(name) = with_state(|st| st.sessions.with_any(s, |s| s.name.clone())) else {
        return;
    };
    log_debug!("session {} destroyed ({})", name, from);
    if session_curw(s).is_none() {
        return;
    }
    session_set_curw_id(s, None);

    close_session(s, &name);
    if notify {
        events_fire_session("session-closed", s);
    }

    // The drops are outside the scope of the table.
    let tio = with_state(|st| {
        st.sessions.with_mut_any(s, |s| {
            s.lock_timer.del();
            s.tio.take()
        })
    });
    drop(tio);

    session_group_remove(s);

    while let Some(wl) =
        with_state(|st| st.sessions.with_any(s, |s| s.lastw.first().copied())).flatten()
    {
        winlink_stack_remove_id(s, wl);
    }
    // The root of the index each time, not the first index: the order of the hooks.
    while let Some((_, wl)) =
        with_state(|st| st.sessions.with_any(s, |s| s.windows.root())).flatten()
    {
        events_fire_winlink_id("window-unlinked", wl);
        session_winlink_remove(s, wl);
    }

    let cwd = with_state(|st| st.sessions.with_mut_any(s, |s| s.cwd.take()));
    drop(cwd);

    session_remove_ref_id(s, "session_destroy");
}

/// Destroy a session (adapter for the old callers that have pointers).
///
/// # Safety
/// `s` points to a live or closed session, and `from` to a C string.
pub unsafe fn session_destroy(s: *mut session, notify: i32, from: *const u8) {
    // SAFETY: the caller gives a valid session and a C string.
    session_destroy_id(SessionId(unsafe { (*s).id }), notify != 0, unsafe {
        _s(from)
    });
}

/// Lock session if it has timed out (`arg` has the ID of the session in the bits, see `id_bits`).
/// A session that is gone is not locked.
extern "C-unwind" fn session_lock_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: SessionId = id_from_bits(arg);
    let Some(s) = with_state(|st| st.sessions.find(id)) else {
        return;
    };
    let s = s.as_ptr();
    // SAFETY: the entry is live, so the session is valid.
    unsafe {
        if (*s).attached == 0 {
            return;
        }

        log_debug!(
            "session {} locked, activity time {}",
            (*s).name,
            (*s).activity_time.tv_sec,
        );

        server_lock_session_id(id);
        recalculate_sizes();
    }
}

/// Update activity time: to `from`, or to the time now.
pub fn session_update_activity_id(s: SessionId, from: Option<timeval>) {
    with_state(|st| {
        st.sessions.with_mut_any(s, |s| {
            if let Some(tv) = from.or_else(now) {
                s.activity_time = tv;
            }

            log_debug!(
                "session ${} {} activity {}.{:06}",
                s.id,
                s.name,
                s.activity_time.tv_sec,
                s.activity_time.tv_usec,
            );

            if s.lock_timer.initialized() {
                s.lock_timer.del();
            } else {
                s.lock_timer
                    .set(session_lock_timer, id_bits(SessionId(s.id)));
            }

            if s.attached != 0 {
                let tv = timeval {
                    tv_sec: s
                        .options
                        .as_ref()
                        .map_or(0, |o| o.get().number("lock-after-time")),
                    tv_usec: 0,
                };

                if tv.tv_sec != 0 {
                    s.lock_timer.add(Some(&tv));
                }
            }
        })
    });
}

/// Update activity time (adapter for the old callers that have pointers).
///
/// # Safety
/// `s` points to a live or closed session. `from` is null or points to a `timeval`.
pub unsafe fn session_update_activity(s: *mut session, from: *mut timeval) {
    // SAFETY: the caller gives a valid session, and a valid time if `from` is not null.
    session_update_activity_id(
        SessionId(unsafe { (*s).id }),
        (!from.is_null()).then(|| unsafe { *from }),
    );
}

/// The session after `s` in the sort order (or before it, if `forward` is false), or none if the
/// session is not live or no session is. The one after the last is the first, and the one before
/// the first is the last.
fn session_in_order(s: SessionId, sort_crit: &sort_criteria, forward: bool) -> Option<SessionId> {
    if all_sessions().next().is_none() || session_ptr(s).is_null() {
        return None;
    }

    // SAFETY: the live sessions are valid, and the function only reads them.
    let l = unsafe { sort_get_sessions(sort_crit) };
    let ids: Vec<SessionId> = l
        .iter()
        // SAFETY: the sessions of the list are live.
        .map(|&s| unsafe { session_id_of(s) })
        .collect();
    let Some(i) = ids.iter().position(|&s2| s2 == s) else {
        let name = with_state(|st| st.sessions.with_any(s, |s| s.name.clone())).unwrap_or_default();
        fatalx_!("session {} not found in sorted list", name);
    };
    let n = ids.len();
    Some(
        ids[if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        }],
    )
}

/// Find the next usable session in the sort order.
pub fn session_next_session_id(s: SessionId, sort_crit: &sort_criteria) -> Option<SessionId> {
    session_in_order(s, sort_crit, true)
}

/// Find the previous usable session in the sort order.
pub fn session_previous_session_id(s: SessionId, sort_crit: &sort_criteria) -> Option<SessionId> {
    session_in_order(s, sort_crit, false)
}

/// Find the next usable session in the sort order (adapter for the old callers that have
/// pointers). A null or stale pointer has no next session.
pub fn session_next_session(s: *mut session, sort_crit: &sort_criteria) -> *mut session {
    // SAFETY: the pointer is live (`session_alive` only compares it), so it is valid.
    let id = session_alive(s).then(|| unsafe { session_id_of(s) });
    id.and_then(|id| session_next_session_id(id, sort_crit))
        .map_or(null_mut(), session_ptr)
}

/// Find the previous usable session in the sort order (adapter for the old callers that have
/// pointers). A null or stale pointer has no previous session.
pub fn session_previous_session(s: *mut session, sort_crit: &sort_criteria) -> *mut session {
    // SAFETY: the pointer is live (`session_alive` only compares it), so it is valid.
    let id = session_alive(s).then(|| unsafe { session_id_of(s) });
    id.and_then(|id| session_previous_session_id(id, sort_crit))
        .map_or(null_mut(), session_ptr)
}

/// Attach a window to a session at a window index (a negative index asks for the first free index
/// from `!idx` on). The error is the text for the user.
pub fn session_attach(s: SessionId, w: WindowId, idx: i32) -> Result<WinlinkId, Vec<u8>> {
    let Some(wl) = session_winlink_add(s, idx) else {
        return Err(format!("index in use: {idx}").into_bytes());
    };
    winlink_set_window_id(wl, w);
    events_fire_winlink_id("window-linked", wl);

    session_group_synchronize_from(s);
    Ok(wl)
}

/// Detach a window from a session. False if the window has not been detached (it is the only
/// window): the caller must destroy the session.
pub fn session_detach(s: SessionId, wl: WinlinkId) -> bool {
    if session_first_winlink(s) == Some(wl) && session_last_winlink(s) == Some(wl) {
        return false;
    }

    if session_curw(s) == Some(wl)
        && session_last_id(s) != WindowMove::Moved
        && session_previous_id(s, false) != WindowMove::Moved
    {
        session_next_id(s, false);
    }

    with_state(|st| st.winlinks.with_mut(wl, |x| x.flags &= !WINLINK_ALERTFLAGS));
    events_fire_winlink_id("window-unlinked", wl);
    winlink_stack_remove_id(s, wl);
    session_winlink_remove(s, wl);

    session_group_synchronize_from(s);

    true
}

/// True if a window is shown in a winlink of a session.
pub fn session_has_window(s: SessionId, w: WindowId) -> bool {
    with_state(|st| {
        st.windows.with_any(w, |w| {
            w.winlinks
                .iter()
                .any(|&wl| st.winlinks.with(wl, |x| x.session_id == Some(s)) == Some(true))
        })
    }) == Some(true)
}

/// Return if session has window (adapter for the old callers that have pointers). A null session
/// has no window.
///
/// # Safety
/// `s` is null or points to a live or closed session, and `w` to a live or closed window.
pub unsafe fn session_has(s: *mut session, w: *mut window) -> bool {
    if s.is_null() {
        return false;
    }

    // SAFETY: the caller gives a valid session and window.
    session_has_window(SessionId(unsafe { (*s).id }), WindowId(unsafe { (*w).id }))
}

/// Return 1 if a window is linked outside this session (not including session groups). The window
/// must be in this session!
pub fn session_is_linked(s: SessionId, w: WindowId) -> bool {
    // A session is not in a group, or in a group of this size.
    let group_size = session_group_of(s).and_then(|g| with_session_group(&g, session_group::count));
    // The C quirk stays: the references to the window are compared with the group size, and the
    // count has the references of the payloads and of a queued alert, too.
    window_references(w) != group_size.unwrap_or(1)
}

/// The first winlink from `wl` on, in index order, that has an alert.
pub fn session_next_alert(mut wl: Option<WinlinkId>) -> Option<WinlinkId> {
    while let Some(id) = wl {
        if winlink_has_alert(id) {
            break;
        }
        wl = winlink_next_id(id);
    }
    wl
}

/// The first winlink from `wl` back, in index order, that has an alert.
pub fn session_previous_alert(mut wl: Option<WinlinkId>) -> Option<WinlinkId> {
    while let Some(id) = wl {
        if winlink_has_alert(id) {
            break;
        }
        wl = winlink_previous_id(id);
    }
    wl
}

/// The result of a move to another window of a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMove {
    /// There is no such window, or no current window.
    Failed,
    /// The window is the current window now.
    Moved,
    /// The window was the current window already.
    Unchanged,
}

impl WindowMove {
    /// The result as the old callers have it: -1, 0 or 1.
    pub fn code(self) -> i32 {
        match self {
            Self::Failed => -1,
            Self::Moved => 0,
            Self::Unchanged => 1,
        }
    }
}

/// Move session to next window.
pub fn session_next_id(s: SessionId, alert: bool) -> WindowMove {
    let Some(curw) = session_curw(s) else {
        return WindowMove::Failed;
    };

    let mut wl = winlink_next_id(curw);
    if alert {
        wl = session_next_alert(wl);
    }
    if wl.is_none() {
        wl = session_first_winlink(s);
        if alert {
            wl = session_next_alert(wl);
            if wl.is_none() {
                return WindowMove::Failed;
            }
        }
    }
    session_set_current_id(s, wl)
}

/// Move session to previous window.
pub fn session_previous_id(s: SessionId, alert: bool) -> WindowMove {
    let Some(curw) = session_curw(s) else {
        return WindowMove::Failed;
    };

    let mut wl = winlink_previous_id(curw);
    if alert {
        wl = session_previous_alert(wl);
    }
    if wl.is_none() {
        wl = session_last_winlink(s);
        if alert {
            wl = session_previous_alert(wl);
            if wl.is_none() {
                return WindowMove::Failed;
            }
        }
    }
    session_set_current_id(s, wl)
}

/// Move session to specific window.
pub fn session_select_id(s: SessionId, idx: i32) -> WindowMove {
    session_set_current_id(s, session_winlink_at(s, idx))
}

/// Move session to last used window.
pub fn session_last_id(s: SessionId) -> WindowMove {
    let Some(wl) = session_lastw_ids(s).next() else {
        return WindowMove::Failed;
    };
    if Some(wl) == session_curw(s) {
        return WindowMove::Unchanged;
    }

    session_set_current_id(s, Some(wl))
}

/// Update the focus of the panes of a window (adapter for the pane code, which has pointers).
fn window_update_focus_id(w: WindowId) {
    let w = window_ptr_any(w);
    // SAFETY: `w` is null (the function does nothing) or the pointer of a window in its table.
    unsafe { window_update_focus(w) };
}

/// Set current winlink to wl.
pub fn session_set_current_id(s: SessionId, wl: Option<WinlinkId>) -> WindowMove {
    let old = session_curw(s);

    let Some(wl) = wl else {
        return WindowMove::Failed;
    };
    if Some(wl) == old {
        return WindowMove::Unchanged;
    }

    winlink_stack_remove_id(s, wl);
    if let Some(old) = old {
        winlink_stack_push_id(s, old);
    }
    session_set_curw_id(s, Some(wl));
    let window = winlink_window(wl);
    if options_global_number("focus-events") != 0 {
        if let Some(old_window) = old.and_then(winlink_window) {
            window_update_focus_id(old_window);
        }
        if let Some(window) = window {
            window_update_focus_id(window);
        }
    }
    winlink_clear_flags_id(wl);
    if let Some(w) = window {
        window_update_activity(w);
        if let Some(w) = NonNull::new(window_ptr_any(w)) {
            // SAFETY: `w` is the pointer of a window in its table; the function only compares
            // the pointer with the windows of the clients.
            unsafe { tty_update_window_offset(w.as_ptr()) };
        }
    }
    session_fire_window_changed(s, wl, old);
    WindowMove::Moved
}

/// Fire the event for a new current window of a session, with the window that was current before.
fn session_fire_window_changed(s: SessionId, wl: WinlinkId, old: Option<WinlinkId>) {
    let mut ep = event_payload_create();
    let window = winlink_window(wl);
    let idx = winlink_idx(wl);

    events_set_target_winlink_id(&mut ep, wl);
    event_payload_set_session_id(&mut ep, "session", s);
    if let Some(window) = window {
        event_payload_set_window_id(&mut ep, "window", window);
        event_payload_set_window_id(&mut ep, "new_window", window);
    }
    if let Some(idx) = idx {
        event_payload_set_int(&mut ep, "window_index", idx);
        event_payload_set_int(&mut ep, "new_window_index", idx);
    }
    if let Some(old) = old {
        if let Some(window) = winlink_window(old) {
            event_payload_set_window_id(&mut ep, "old_window", window);
        }
        if let Some(idx) = winlink_idx(old) {
            event_payload_set_int(&mut ep, "old_window_index", idx);
        }
    }
    events_fire("session-window-changed", ep);
}

/// Move session to next window (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_next(s: *mut session, alert: bool) -> i32 {
    // SAFETY: the caller gives a valid session.
    session_next_id(SessionId(unsafe { (*s).id }), alert).code()
}

/// Move session to previous window (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_previous(s: *mut session, alert: bool) -> i32 {
    // SAFETY: the caller gives a valid session.
    session_previous_id(SessionId(unsafe { (*s).id }), alert).code()
}

/// Move session to specific window (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_select(s: *mut session, idx: i32) -> i32 {
    // SAFETY: the caller gives a valid session.
    session_select_id(SessionId(unsafe { (*s).id }), idx).code()
}

/// Move session to last used window (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_last(s: *mut session) -> i32 {
    // SAFETY: the caller gives a valid session.
    session_last_id(SessionId(unsafe { (*s).id })).code()
}

/// Set current winlink to wl (adapter for the old callers that have pointers).
///
/// # Safety
/// `s` points to a live or closed session, and `wl` is null or points to a live winlink.
pub unsafe fn session_set_current(s: *mut session, wl: *mut winlink) -> i32 {
    // SAFETY: the caller gives a valid session, and a valid winlink if `wl` is not null.
    let (s, wl) = unsafe { (SessionId((*s).id), (!wl.is_null()).then(|| (*wl).id)) };
    session_set_current_id(s, wl).code()
}

/// The sessions of a session group, as a list for `IdWalk`. Each step asks the group again, so the
/// body of a loop can remove a session; the list is empty when the group is gone.
struct GroupSessions(Rc<str>);

impl GroupSessions {
    fn with_ids<R>(&self, f: impl FnOnce(&[SessionId]) -> R) -> Option<R> {
        with_session_group(&self.0, |g| f(&g.sessions))
    }
}

impl IdList for GroupSessions {
    type Id = SessionId;

    fn first(&self) -> Option<SessionId> {
        self.with_ids(|ids| ids.first().copied()).flatten()
    }

    fn after(&self, id: SessionId) -> Option<SessionId> {
        self.with_ids(|ids| {
            let pos = ids.iter().position(|&i| i == id)?;
            ids.get(pos + 1).copied()
        })
        .flatten()
    }

    fn contains(&self, id: SessionId) -> bool {
        self.with_ids(|ids| ids.contains(&id)) == Some(true)
    }
}

/// The IDs of the sessions of a session group, in the order that they joined. The walk has the
/// next session before the body of a loop runs, so the body can destroy the current session (see
/// `IdWalk`).
pub fn session_group_session_ids(name: &str) -> impl Iterator<Item = SessionId> {
    IdWalk::new(GroupSessions(name.into()))
}

/// The sessions of a session group (adapter for the old loops over `sg.sessions`). The same walk
/// as `session_group_session_ids`.
///
/// # Safety
/// `sg` points to a session group.
pub unsafe fn session_group_sessions(
    sg: *const session_group,
) -> impl Iterator<Item = NonNull<session>> {
    // SAFETY: the caller gives a valid group. The walk asks the table for the group and the
    // sessions, so it does not keep the pointer.
    let name = unsafe { &(*sg).name };
    session_group_session_ids(name).filter_map(|id| NonNull::new(session_ptr_any(id)))
}

/// The first session of a session group, or null (adapter for the old code that reads
/// `sg.sessions`).
///
/// # Safety
/// `sg` points to a session group.
pub unsafe fn session_group_first(sg: *const session_group) -> *mut session {
    // SAFETY: the caller gives a valid group.
    unsafe { (*sg).sessions.first() }.map_or(null_mut(), |&id| session_ptr_any(id))
}

/// Find the session group that contains a session.
pub fn session_group_of(s: SessionId) -> Option<Rc<str>> {
    session_group_name_of(s)
}

/// Find the session group containing a session (adapter for the old callers that have pointers).
/// A null session is in no group.
///
/// # Safety
/// `target` is null or points to a live or closed session.
pub unsafe fn session_group_contains(target: *mut session) -> *mut session_group {
    if target.is_null() {
        return null_mut();
    }

    // SAFETY: the caller gives a valid session.
    let id = SessionId(unsafe { (*target).id });
    session_group_of(id).map_or(null_mut(), |name| session_group_find(&name))
}

/// Find session group by name.
pub fn session_group_find(name: &str) -> *mut session_group {
    find_session_group(name).map_or(null_mut(), NonNull::as_ptr)
}

/// Create a new session group.
pub fn session_group_new(name: &str) -> *mut session_group {
    let sg = session_group_find(name);
    if !sg.is_null() {
        return sg;
    }

    insert_session_group(Box::new(session_group {
        name: name.to_string().into(),
        sessions: Vec::new(),
    }))
    .as_ptr()
}

/// Add a session to a session group, at the end of its list. A session that is in a group already
/// is not added.
pub fn session_group_add_id(group: &str, s: SessionId) {
    if session_group_of(s).is_none()
        && with_session_group_mut(group, |g| g.sessions.push(s)).is_some()
    {
        session_group_fire("session-added-to-group", group, s);
    }
}

/// Add a session to a session group (adapter for the old callers that have pointers).
///
/// # Safety
/// `sg` points to a session group, and `s` to a live or closed session.
pub unsafe fn session_group_add(sg: *mut session_group, s: *mut session) {
    // SAFETY: the caller gives a valid group and session.
    session_group_add_id(unsafe { &(*sg).name }, SessionId(unsafe { (*s).id }));
}

/// Fire the event for a session that joined or left a session group, with the name and the size
/// of the group.
fn session_group_fire(name: &str, group: &str, s: SessionId) {
    let mut ep = event_payload_create();
    let size = with_session_group(group, session_group::count).unwrap_or(0);

    events_set_target_session(&mut ep, s);
    event_payload_set_session_id(&mut ep, "session", s);
    event_payload_set_string(&mut ep, "group", group.as_bytes());
    event_payload_set_uint(&mut ep, "group_size", size);
    events_fire(name, ep);
}

/// Remove a session from its group and destroy the group if empty.
pub fn session_group_remove(s: SessionId) {
    let Some(group) = session_group_of(s) else {
        return;
    };

    session_group_fire("session-removed-from-group", &group, s);
    let emptied = with_session_group_mut(&group, |g| {
        if let Some(pos) = g.sessions.iter().position(|&i| i == s) {
            g.sessions.remove(pos);
        }
        g.sessions.is_empty()
    });
    if emptied == Some(true) {
        // The drop frees the name and the group.
        drop(remove_session_group(&group));
    }
}

/// Count number of sessions in session group (adapter for the old callers that have a pointer).
///
/// # Safety
/// `sg` points to a session group.
pub unsafe fn session_group_count(sg: *mut session_group) -> u32 {
    // SAFETY: the caller gives a valid group.
    unsafe { (*sg).count() }
}

/// Count number of clients attached to sessions in session group (adapter for the old callers
/// that have a pointer).
///
/// # Safety
/// `sg` points to a session group.
pub unsafe fn session_group_attached_count(sg: *mut session_group) -> u32 {
    // SAFETY: the caller gives a valid group.
    unsafe { (*sg).attached_count() }
}

/// Synchronize a session to its session group.
pub fn session_group_synchronize_to(s: SessionId) {
    let Some(group) = session_group_of(s) else {
        return;
    };

    if let Some(target) = session_group_session_ids(&group).find(|&target| target != s) {
        session_group_synchronize1(target, s);
    }
}

/// Synchronize a session group to a session.
pub fn session_group_synchronize_from(target: SessionId) {
    let Some(group) = session_group_of(target) else {
        return;
    };

    for s in session_group_session_ids(&group) {
        if s != target {
            session_group_synchronize1(target, s);
        }
    }
}

// Synchronize a session with a target session. This means destroying all
// winlinks then recreating them, then updating the current window, last window
// stack and alerts.
pub fn session_group_synchronize1(target: SessionId, s: SessionId) {
    // Don't do anything if the session is empty (it'll be destroyed).
    if session_first_winlink(target).is_none() {
        return;
    }

    // If the current window has vanished, move to the next now.
    if let Some(curw) = session_curw(s)
        && let Some(idx) = winlink_idx(curw)
        && session_winlink_at(target, idx).is_none()
        && session_last_id(s) != WindowMove::Moved
        && session_previous_id(s, false) != WindowMove::Moved
    {
        session_next_id(s, false);
    }

    // Save the old index and reset it.
    let Some(mut old_windows) = with_state(|st| st.sessions.with_mut_any(s, |s| s.windows.take()))
    else {
        return;
    };

    // Link all the windows from the target.
    for wl in session_winlink_ids(target) {
        let (Some(idx), Some(window)) = (winlink_idx(wl), winlink_window(wl)) else {
            continue;
        };
        let Some(wl2) = session_winlink_add(s, idx) else {
            continue;
        };
        winlink_set_window_id(wl2, window);
        events_fire_winlink_id("window-linked", wl2);
        let alerts = winlink_flags_of(wl) & WINLINK_ALERTFLAGS;
        winlink_update_flags(wl2, |f| *f |= alerts);
    }

    // Fix up the current window.
    if let Some(curw) = session_curw(s) {
        let wl = winlink_idx(curw).and_then(|idx| session_winlink_at(s, idx));
        session_set_curw_id(s, wl);
    } else if let Some(curw) = session_curw(target) {
        let wl = winlink_idx(curw).and_then(|idx| session_winlink_at(s, idx));
        session_set_curw_id(s, wl);
    }
    if session_curw(s).is_none() {
        session_set_curw_id(s, session_first_winlink(s));
    }

    // Fix up the last window stack.
    // The old winlinks are in `old_windows` until the end, so their IDs are in the table.
    let old_lastw = with_state(|st| {
        st.sessions
            .with_mut_any(s, |s| std::mem::take(&mut s.lastw))
    })
    .unwrap_or_default();
    for wl in old_lastw {
        if let Some(wl2) = winlink_idx(wl).and_then(|idx| session_winlink_at(s, idx)) {
            winlink_stack_append_id(s, wl2);
        }
    }

    // Then free the old winlinks list.
    // The root of the old index each time, not the first index: the order of the hooks.
    while let Some((idx, wl)) = old_windows.root() {
        let wl2 = winlink_window(wl).and_then(|w| session_winlink_for_window(s, w));
        if wl2.is_none() {
            events_fire_winlink_id("window-unlinked", wl);
        }
        winlink_remove_from(&mut old_windows, wl);
        // The entry goes, also if the winlink is not in the table.
        old_windows.remove(&idx);
    }
}

/// Renumber the windows across winlinks attached to a specific session.
pub fn session_renumber_windows(s: SessionId) {
    let mut marked_idx = -1;

    // Start renumbering from the base-index if it's set.
    let Some(base_index) = with_state(|st| {
        st.sessions.with_any(s, |s| {
            s.options.as_ref().map(|o| o.get().number("base-index"))
        })
    })
    .flatten() else {
        return;
    };
    let mut new_idx = base_index as i32;

    // Leave the indexes alone if they do not all fit from there.
    if session_winlink_count(s) > i32::MAX as u32 - new_idx as u32 + 1 {
        return;
    }

    // Save and replace old window list.
    let Some(mut old_wins) = with_state(|st| st.sessions.with_mut_any(s, |s| s.windows.take()))
    else {
        return;
    };

    let mut new_curw_idx = 0;
    let curw = session_curw(s);

    // Go through the winlinks and assign new indexes. Nothing in the body changes the old index.
    for (old_idx, wl) in old_wins.iter() {
        let Some(window) = winlink_window(wl) else {
            continue;
        };
        let Some(wl_new) = session_winlink_add(s, new_idx) else {
            continue;
        };
        winlink_set_window_id(wl_new, window);
        let alerts = winlink_flags_of(wl) & WINLINK_ALERTFLAGS;
        winlink_update_flags(wl_new, |f| *f |= alerts);

        let idx_new = winlink_idx(wl_new).unwrap_or(new_idx);
        if marked_wl() == winlink_ptr(wl) {
            marked_idx = idx_new;
        }
        if Some(wl) == curw {
            new_curw_idx = idx_new;
        }

        // The next winlink of the old index (`wl` is not in the index of the session now).
        if old_wins.next(&old_idx).is_some() {
            new_idx += 1;
        }
    }

    // Fix the stack of last windows now.
    // The old winlinks are in `old_wins` until the end, so their IDs are in the table.
    let old_lastw = with_state(|st| {
        st.sessions
            .with_mut_any(s, |s| std::mem::take(&mut s.lastw))
    })
    .unwrap_or_default();
    for wl in old_lastw {
        winlink_update_flags(wl, |f| *f &= !winlink_flags::WINLINK_VISITED);

        if let Some(wl_new) = winlink_window(wl).and_then(|w| session_winlink_for_window(s, w)) {
            winlink_stack_append_id(s, wl_new);
        }
    }

    // Set the current window.
    if marked_idx != -1 {
        let marked = session_winlink_at(s, marked_idx).map_or(null_mut(), winlink_ptr);
        set_marked_wl(marked);
        if marked.is_null() {
            // SAFETY: the function only clears the state of the marked pane.
            unsafe { server_clear_marked() };
        }
    }
    session_set_curw_id(s, session_winlink_at(s, new_curw_idx));

    // Free the old winlinks (reducing window references too).
    while let Some((idx, wl)) = old_wins.first() {
        winlink_remove_from(&mut old_wins, wl);
        // The entry goes, also if the winlink is not in the table.
        old_wins.remove(&idx);
    }
}

/// The panes of the windows of a session, window by window in the order of the winlinks. The list
/// is made at once: the callers change flags and history, and no list.
fn session_panes(s: SessionId) -> Vec<NonNull<window_pane>> {
    let mut panes = Vec::new();
    for w in session_winlink_ids(s).filter_map(winlink_window) {
        let w = window_ptr_any(w);
        if w.is_null() {
            continue;
        }
        // SAFETY: the winlink holds a reference to the window, so the window is in its table and
        // valid. The walk only reads the list of its panes.
        panes.extend(unsafe { window_panes(w) });
    }
    panes
}

/// Update history for all panes.
pub fn session_update_history(s: SessionId) {
    let Some(limit) = with_state(|st| {
        st.sessions.with_any(s, |s| {
            s.options
                .as_ref()
                .map(|o| o.get().number("history-limit") as u32)
        })
    })
    .flatten() else {
        return;
    };

    for wp in session_panes(s).into_iter().map(NonNull::as_ptr) {
        // SAFETY: the pane is in the list of a window of the session, so it is valid. Nothing
        // here frees a pane or changes a list.
        unsafe {
            let gd = screen_grid(&raw mut (*wp).base);

            let osize = (*gd).hsize;
            (*gd).hlimit = limit;
            grid_collect_history(&mut *gd, true);

            if (*gd).hsize != osize {
                log_debug!(
                    "session_update_history: %{} {} -> {}",
                    (*wp).id,
                    osize,
                    (*gd).hsize
                );
            }
        }
    }
}

/// Set the `PANE_THEMECHANGED` flag for every pane in this session.
pub fn session_theme_changed(s: SessionId) {
    for wp in session_panes(s).into_iter().map(NonNull::as_ptr) {
        // SAFETY: the pane is in the list of a window of the session, so it is valid.
        unsafe { (*wp).flags |= window_pane_flags::PANE_THEMECHANGED };
    }
}

/// Set the `PANE_THEMECHANGED` flag for every pane in the session of a client (adapter for the old
/// callers that have pointers). A client that has not attached yet has no session.
pub fn session_theme_changed_ptr(s: *mut session) {
    if !s.is_null() {
        // SAFETY: a session pointer that a client has is live, so it is valid.
        session_theme_changed(unsafe { session_id_of(s) });
    }
}
