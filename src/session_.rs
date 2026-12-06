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
use crate::options_::*;
use crate::*;

pub static NEXT_SESSION_ID: AtomicU32 = AtomicU32::new(0);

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

/// The winlinks of a session in index order (adapter for the old loops over `s.windows`). The
/// walk has the next winlink before the body of a loop runs, so the body can remove the current
/// winlink (see `IdWalk`).
///
/// # Safety
/// `s` points to a live or closed session, and it stays valid while the walk runs.
pub unsafe fn session_winlinks(s: *const session) -> impl Iterator<Item = NonNull<winlink>> {
    IdWalk::new(SessionWinlinks(s)).filter_map(|id| with_state(|st| st.winlinks.find(id)))
}

/// The index of the winlinks of a session as a list of IDs for `IdWalk`. Only `session_winlinks`
/// makes one.
struct SessionWinlinks(*const session);

impl SessionWinlinks {
    fn with_index<R>(&self, f: impl FnOnce(&winlinks) -> R) -> R {
        // SAFETY: the caller of `session_winlinks` promised that the session is valid while the
        // walk runs. The reference lives for this call only: the body of the loop runs between
        // two calls, so it can change the index.
        f(unsafe { &(*self.0).windows })
    }

    /// The window index of a winlink, or none if it is not in the table.
    fn idx_of(id: WinlinkId) -> Option<i32> {
        with_state(|st| st.winlinks.with(id, |wl| wl.idx))
    }
}

impl IdList for SessionWinlinks {
    type Id = WinlinkId;

    fn first(&self) -> Option<WinlinkId> {
        self.with_index(|index| index.first().map(|(_, id)| id))
    }

    fn after(&self, id: WinlinkId) -> Option<WinlinkId> {
        let idx = Self::idx_of(id)?;
        self.with_index(|index| index.next(&idx).map(|(_, id)| id))
    }

    fn contains(&self, id: WinlinkId) -> bool {
        Self::idx_of(id).is_some_and(|idx| self.with_index(|index| index.get(&idx)) == Some(id))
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

/// True if a session has no winlink (adapter for the old code that reads `s.windows`).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_winlinks_empty(s: *const session) -> bool {
    // SAFETY: the caller gives a valid session.
    unsafe { (*s).windows.is_empty() }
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
pub unsafe fn session_set_curw(s: *mut session, wl: *mut winlink) {
    // SAFETY: the caller gives a valid session, and a valid winlink if `wl` is not null.
    session_set_curw_id(SessionId(unsafe { (*s).id }), unsafe {
        (!wl.is_null()).then(|| (*wl).id)
    });
}

impl session {
    unsafe fn create(
        prefix: *const u8,
        name: Option<&str>,
        cwd: *const u8,
        env: *mut Environ,
        oo: *mut options,
        tio: *mut termios,
    ) -> Box<Self> {
        unsafe {
            let (id, name): (u32, Cow<'static, str>) = if let Some(name) = name {
                (
                    NEXT_SESSION_ID.fetch_add(1, atomic::Ordering::Relaxed),
                    name.to_string().into(),
                )
            } else {
                loop {
                    let id = NEXT_SESSION_ID.fetch_add(1, atomic::Ordering::Relaxed);
                    let name: Cow<'static, str> = if !prefix.is_null() {
                        format!("{}-{}", _s(prefix), id).into()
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
                cwd: xstrdup(cwd).as_ptr(),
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
                options: OwnedOptions::from_raw(oo),
                flags: 0,
                attached: 0,
                tio: (!tio.is_null()).then(|| Box::new(*tio)),
                environ: env,
                gentry: tailq_entry::default(),
            });
            status_update_cache(s.as_mut());

            log_debug!("new session {} ${}", s.name, s.id);

            let Some(creation_time) = now() else {
                fatal("gettimeofday failed");
            };
            s.creation_time = creation_time;
            session_update_activity(s.as_mut(), &raw mut s.creation_time);

            s
        }
    }
}

/// Create a new session.
pub unsafe fn session_create(
    prefix: *const u8,
    name: Option<&str>,
    cwd: *const u8,
    env: *mut Environ,
    oo: *mut options,
    tio: *mut termios,
) -> *mut session {
    // The table owns the session until session_free takes it back.
    unsafe { insert_session(session::create(prefix, name, cwd, env, oo, tio)).as_ptr() }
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
    let Some(s) = with_state(|st| st.sessions.get(id)) else {
        return;
    };
    let s = s.as_ptr();
    // SAFETY: the table holds `s` until the remove below, so it is valid here.
    unsafe {
        let references = session_references(id);
        log_debug!("session {} freed ({} references)", (*s).name, references);

        if references == 0 {
            environ_free((*s).environ);
            // The drop frees the options here, as `options_free` did.
            drop((*s).options.take());
            let removed = remove_session(id);
            debug_assert!(removed.as_deref().is_some_and(|b| std::ptr::eq(b, s)));
            // The drop frees the name and the session.
            drop(removed);
        }
    }
}

/// Destroy a session.
pub unsafe fn session_destroy(s: *mut session, notify: i32, from: *const u8) {
    let __func__ = c!("session_destroy");
    unsafe {
        log_debug!("session {} destroyed ({})", (*s).name, _s(from));

        if (*s).curw.is_null() {
            return;
        }
        session_set_curw(s, null_mut());

        close_session(SessionId((*s).id), &(*s).name);
        if notify != 0 {
            events_fire_session("session-closed", session_id_of(s));
        }

        drop((*s).tio.take());

        (*s).lock_timer.del();

        session_group_remove(s);

        while !(*s).lastw.is_empty() {
            winlink_stack_remove(s, session_lastw_first(s));
        }
        // The root of the index each time, not the first index: the order of the hooks.
        while let Some((_, id)) = (*s).windows.root() {
            let wl = winlink_ptr(id);
            events_fire_winlink("window-unlinked", wl);
            winlink_remove(&raw mut (*s).windows, wl);
        }

        free_((*s).cwd);

        session_remove_ref(s, __func__);
    }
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

        server_lock_session(s);
        recalculate_sizes();
    }
}

/// Update activity time.
pub unsafe fn session_update_activity(s: *mut session, from: *mut timeval) {
    unsafe {
        if from.is_null() {
            if let Some(tv) = now() {
                (*s).activity_time = tv;
            }
        } else {
            memcpy__(&raw mut (*s).activity_time, from);
        }

        log_debug!(
            "session ${} {} activity {}.{:06}",
            (*s).id,
            (*s).name,
            (*s).activity_time.tv_sec,
            (*s).activity_time.tv_usec,
        );

        if (*s).lock_timer.initialized() {
            (*s).lock_timer.del();
        } else {
            (*s).lock_timer
                .set(session_lock_timer, id_bits(SessionId((*s).id)));
        }

        if (*s).attached != 0 {
            let tv = timeval {
                tv_sec: options_get_number_((*s).options_ptr(), "lock-after-time"),
                tv_usec: 0,
            };

            if tv.tv_sec != 0 {
                (*s).lock_timer.add(Some(&tv));
            }
        }
    }
}

/// Find the next usable session in the sort order.
pub unsafe fn session_next_session(s: *mut session, sort_crit: &sort_criteria) -> *mut session {
    unsafe {
        if all_sessions().next().is_none() || !session_alive(s) {
            return null_mut();
        }

        let l = sort_get_sessions(sort_crit);
        let Some(i) = l.iter().position(|&s2| s2 == s) else {
            fatalx_!("session {} not found in sorted list", (*s).name);
        };
        // The one after the last is the first.
        l[(i + 1) % l.len()]
    }
}

/// Find the previous usable session in the sort order.
pub unsafe fn session_previous_session(s: *mut session, sort_crit: &sort_criteria) -> *mut session {
    unsafe {
        if all_sessions().next().is_none() || !session_alive(s) {
            return null_mut();
        }

        let l = sort_get_sessions(sort_crit);
        let Some(i) = l.iter().position(|&s2| s2 == s) else {
            fatalx_!("session {} not found in sorted list", (*s).name);
        };
        // The one before the first is the last.
        l[(i + l.len() - 1) % l.len()]
    }
}

/// Synchronize the session group of a session to it (adapter for the group functions, which have
/// pointers).
fn group_synchronize_from(s: SessionId) {
    let s = session_ptr_any(s);
    if !s.is_null() {
        // SAFETY: `s` is the pointer of a session in its table.
        unsafe { session_group_synchronize_from(s) };
    }
}

/// Attach a window to a session at a window index (a negative index asks for the first free index
/// from `!idx` on). The error is the text for the user.
pub fn session_attach(s: SessionId, w: WindowId, idx: i32) -> Result<WinlinkId, Vec<u8>> {
    let Some(wl) = session_winlink_add(s, idx) else {
        return Err(format!("index in use: {idx}").into_bytes());
    };
    winlink_set_window_id(wl, w);
    events_fire_winlink_id("window-linked", wl);

    group_synchronize_from(s);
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

    group_synchronize_from(s);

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
    let group_size = {
        let s = session_ptr_any(s);
        // SAFETY: `s` is null or the pointer of a session in its table, and the group that the
        // function gives is in its table.
        unsafe {
            let sg = session_group_contains(s);
            (!sg.is_null()).then(|| session_group_count(sg))
        }
    };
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
    if let Some(w) = window.and_then(|w| NonNull::new(window_ptr_any(w))) {
        // SAFETY: `w` is the pointer of a window in its table.
        unsafe { window_update_activity(w) };
        // SAFETY: as above; the function only compares the pointer with the windows of the
        // clients.
        unsafe { tty_update_window_offset(w.as_ptr()) };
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

/// Find the session group containing a session.
pub unsafe fn session_group_contains(target: *mut session) -> *mut session_group {
    unsafe {
        for sg in all_session_groups() {
            for s in tailq_foreach(&raw mut (*sg.as_ptr()).sessions) {
                if s.as_ptr() == target {
                    return sg.as_ptr();
                }
            }
        }

        null_mut()
    }
}

/// Find session group by name.
pub fn session_group_find(name: &str) -> *mut session_group {
    find_session_group(name).map_or(null_mut(), NonNull::as_ptr)
}

/// Create a new session group.
pub unsafe fn session_group_new(name: &str) -> *mut session_group {
    unsafe {
        let mut sg = session_group_find(name);
        if !sg.is_null() {
            return sg;
        }

        // The list head points to itself, so it is set after the group has its place.
        sg = insert_session_group(Box::new(session_group {
            name: name.to_string().into(),
            sessions: tailq_head {
                tqh_first: null_mut(),
                tqh_last: null_mut(),
            },
        }))
        .as_ptr();
        tailq_init(&raw mut (*sg).sessions);
        sg
    }
}

/// Add a session to a session group.
pub unsafe fn session_group_add(sg: *mut session_group, s: *mut session) {
    unsafe {
        if session_group_contains(s).is_null() {
            tailq_insert_tail(&raw mut (*sg).sessions, s);
            session_group_fire("session-added-to-group", sg, s);
        }
    }
}

/// Fire the event for a session that joined or left a session group, with the name and the size
/// of the group.
unsafe fn session_group_fire(name: &str, sg: *mut session_group, s: *mut session) {
    unsafe {
        let mut ep = event_payload_create();
        let id = session_id_of(s);

        events_set_target_session(&mut ep, id);
        event_payload_set_session_id(&mut ep, "session", id);
        event_payload_set_string(&mut ep, "group", (*sg).name.as_bytes());
        event_payload_set_uint(&mut ep, "group_size", session_group_count(sg));
        events_fire(name, ep);
    }
}

/// Remove a session from its group and destroy the group if empty.
pub unsafe fn session_group_remove(s: *mut session) {
    unsafe {
        let sg = session_group_contains(s);

        if sg.is_null() {
            return;
        }
        session_group_fire("session-removed-from-group", sg, s);
        tailq_remove(&raw mut (*sg).sessions, s);
        if tailq_empty(&raw mut (*sg).sessions) {
            let removed = remove_session_group(&(*sg).name);
            debug_assert!(removed.as_deref().is_some_and(|b| std::ptr::eq(b, sg)));
            // The drop frees the name and the group.
            drop(removed);
        }
    }
}

/// Count number of sessions in session group.
pub unsafe fn session_group_count(sg: *mut session_group) -> u32 {
    unsafe { tailq_foreach(&raw mut (*sg).sessions).count() as u32 }
}

/// Count number of clients attached to sessions in session group.
pub unsafe fn session_group_attached_count(sg: *mut session_group) -> u32 {
    unsafe {
        tailq_foreach(&raw mut (*sg).sessions)
            .map(|s| (*s.as_ptr()).attached)
            .sum()
    }
}

/// Synchronize a session to its session group.
pub unsafe fn session_group_synchronize_to(s: *mut session) {
    unsafe {
        let sg = session_group_contains(s);
        if sg.is_null() {
            return;
        }

        if let Some(target) = tailq_foreach(&raw mut (*sg).sessions)
            .map(std::ptr::NonNull::as_ptr)
            .find(|&target| target != s)
        {
            session_group_synchronize1(target, s);
        }
    }
}

/// Synchronize a session group to a session.
pub unsafe fn session_group_synchronize_from(target: *mut session) {
    unsafe {
        let sg = session_group_contains(target);
        if sg.is_null() {
            return;
        }

        for s in tailq_foreach(&raw mut (*sg).sessions).map(std::ptr::NonNull::as_ptr) {
            if s != target {
                session_group_synchronize1(target, s);
            }
        }
    }
}

// Synchronize a session with a target session. This means destroying all
// winlinks then recreating them, then updating the current window, last window
// stack and alerts.
pub unsafe fn session_group_synchronize1(target: *mut session, s: *mut session) {
    unsafe {
        // Don't do anything if the session is empty (it'll be destroyed).
        let ww: *mut winlinks = &raw mut (*target).windows;
        if session_winlinks_empty(target) {
            return;
        }

        // If the current window has vanished, move to the next now.
        if !(*s).curw.is_null()
            && winlink_find_by_index(ww, (*(*s).curw).idx).is_null()
            && session_last(s) != 0
            && session_previous(s, false) != 0
        {
            session_next(s, false);
        }

        // Save the old index and reset it.
        let mut old_windows = (*s).windows.take();

        // Link all the windows from the target.
        for wl in session_winlinks(target).map(NonNull::as_ptr) {
            let wl2 = winlink_add(&raw mut (*s).windows, (*wl).idx);
            winlink_set_session(wl2, s);
            winlink_set_window(wl2, (*wl).window);
            events_fire_winlink("window-linked", wl2);
            (*wl2).flags |= (*wl).flags & WINLINK_ALERTFLAGS;
        }

        // Fix up the current window.
        if !(*s).curw.is_null() {
            let wl = winlink_find_by_index(&raw mut (*s).windows, (*(*s).curw).idx);
            session_set_curw(s, wl);
        } else if !(*target).curw.is_null() {
            let wl = winlink_find_by_index(&raw mut (*s).windows, (*(*target).curw).idx);
            session_set_curw(s, wl);
        }
        if (*s).curw.is_null() {
            session_set_curw(s, session_winlink_first(s));
        }

        // Fix up the last window stack.
        // The old winlinks are in `old_windows` until the end, so their IDs are in the table.
        let old_lastw = std::mem::take(&mut (*s).lastw);
        for wl in old_lastw.iter().map(|&id| winlink_ptr(id)) {
            if let Some(wl2) = NonNull::new(winlink_find_by_index(&raw mut (*s).windows, (*wl).idx))
            {
                (*s).lastw.push((*wl2.as_ptr()).id);
                (*wl2.as_ptr()).flags |= winlink_flags::WINLINK_VISITED;
            }
        }

        // Then free the old winlinks list.
        // The root of the old index each time, not the first index: the order of the hooks.
        while let Some((_, id)) = old_windows.root() {
            let wl = winlink_ptr(id);
            let wl2 = winlink_find_by_window_id(&raw mut (*s).windows, (*(*wl).window).id);
            if wl2.is_null() {
                events_fire_winlink("window-unlinked", wl);
            }
            winlink_remove(&raw mut old_windows, wl);
        }
    }
}

/// Renumber the windows across winlinks attached to a specific session.
pub unsafe fn session_renumber_windows(s: *mut session) {
    unsafe {
        let mut marked_idx = -1;

        // Start renumbering from the base-index if it's set.
        let mut new_idx = options_get_number_((*s).options_ptr(), "base-index") as i32;

        // Leave the indexes alone if they do not all fit from there.
        if winlink_count(&raw mut (*s).windows) > i32::MAX as u32 - new_idx as u32 + 1 {
            return;
        }

        // Save and replace old window list.
        let mut old_wins = (*s).windows.take();

        let mut new_curw_idx = 0;

        // Go through the winlinks and assign new indexes. Nothing in the body changes the old
        // index.
        for wl in old_wins.iter().map(|(_, id)| winlink_ptr(id)) {
            let wl_new = winlink_add(&raw mut (*s).windows, new_idx);
            winlink_set_session(wl_new, s);
            winlink_set_window(wl_new, (*wl).window);
            (*wl_new).flags |= (*wl).flags & WINLINK_ALERTFLAGS;

            if wl == MARKED_PANE.wl {
                marked_idx = (*wl_new).idx;
            }
            if wl == (*s).curw {
                new_curw_idx = (*wl_new).idx;
            }

            // The next winlink of the old index (`wl` is not in the index of the session now).
            if old_wins.next(&(*wl).idx).is_some() {
                new_idx += 1;
            }
        }

        // Fix the stack of last windows now.
        // The old winlinks are in `old_wins` until the end, so their IDs are in the table.
        let old_lastw = std::mem::take(&mut (*s).lastw);
        for wl in old_lastw.iter().map(|&id| winlink_ptr(id)) {
            (*wl).flags &= !winlink_flags::WINLINK_VISITED;

            if let Some(wl_new) = winlink_find_by_window(&raw mut (*s).windows, (*wl).window) {
                (*s).lastw.push((*wl_new.as_ptr()).id);
                (*wl_new.as_ptr()).flags |= winlink_flags::WINLINK_VISITED;
            }
        }

        // Set the current window.
        if marked_idx != -1 {
            MARKED_PANE.wl = winlink_find_by_index(&raw mut (*s).windows, marked_idx);
            if MARKED_PANE.wl.is_null() {
                server_clear_marked();
            }
        }
        let curw = winlink_find_by_index(&raw mut (*s).windows, new_curw_idx);
        session_set_curw(s, curw);

        // Free the old winlinks (reducing window references too).
        while let Some((_, id)) = old_wins.first() {
            winlink_remove(&raw mut old_wins, winlink_ptr(id));
        }
    }
}

/// Update history for all panes.
pub unsafe fn session_update_history(s: *mut session) {
    unsafe {
        let limit = options_get_number_((*s).options_ptr(), "history-limit") as u32;

        for wl in session_winlinks(s).map(std::ptr::NonNull::as_ptr) {
            for wp in tailq_foreach::<_, discr_entry>(&raw mut (*(*wl).window).panes)
                .map(std::ptr::NonNull::as_ptr)
            {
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
}

/// Set the `PANE_THEMECHANGED` flag for every pane in this session.
pub unsafe fn session_theme_changed(s: *mut session) {
    unsafe {
        // A client that has not attached yet has no session.
        if s.is_null() {
            return;
        }

        for wl in session_winlinks(s).map(std::ptr::NonNull::as_ptr) {
            for wp in tailq_foreach::<_, discr_entry>(&raw mut (*(*wl).window).panes)
                .map(std::ptr::NonNull::as_ptr)
            {
                (*wp).flags |= window_pane_flags::PANE_THEMECHANGED;
            }
        }
    }
}
