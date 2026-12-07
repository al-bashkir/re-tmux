// Copyright (c) 2015 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::libc::strcmp;
use crate::*;

static CMD_FIND_SESSION_TABLE: [[&str; 2]; 0] = [];

static CMD_FIND_WINDOW_TABLE: [[&str; 2]; 5] = [
    ["{start}", "^"],
    ["{last}", "!"],
    ["{end}", "$"],
    ["{next}", "+"],
    ["{previous}", "-"],
];

static CMD_FIND_PANE_TABLE: [[&str; 2]; 15] = [
    ["{last}", "!"],
    ["{next}", "+"],
    ["{previous}", "-"],
    ["{top}", "top"],
    ["{bottom}", "bottom"],
    ["{left}", "left"],
    ["{right}", "right"],
    ["{top-left}", "top-left"],
    ["{top-right}", "top-right"],
    ["{bottom-left}", "bottom-left"],
    ["{bottom-right}", "bottom-right"],
    ["{up-of}", "{up-of}"],
    ["{down-of}", "{down-of}"],
    ["{left-of}", "{left-of}"],
    ["{right-of}", "{right-of}"],
];

/// The pane that a client runs in: the pane with the tty of the client, or the pane of the
/// `TMUX_PANE` variable of the client.
///
/// # Safety
/// `c` is null or points to a valid client.
pub unsafe fn cmd_find_inside_pane(c: *mut client) -> Option<PaneId> {
    let __func__ = "cmd_find_inside_pane";
    if c.is_null() {
        return None;
    }

    // SAFETY: the client is valid.
    let ttyname = unsafe { (*c).ttyname };
    let mut found = all_pane_ids().find(|&wp| {
        with_state(|st| {
            st.panes.with(wp, |wp| {
                // SAFETY: the tty of a pane is a C string, and so is the tty name of a client.
                wp.fd != -1 && unsafe { strcmp(wp.tty.as_ptr(), ttyname) } == 0
            })
        }) == Some(true)
    });

    if found.is_none() {
        // SAFETY: the client is valid, and the value of a variable is a C string.
        let value = unsafe {
            let envent = environ_find((*c).environ, c!("TMUX_PANE"));
            (!envent.is_null()).then(|| cstr_to_str((*envent).value_ptr()))
        };
        // SAFETY: the pointer is null or a live pane.
        found = value
            .map(|v| window_pane_find_by_id_str(&v))
            .filter(|wp| !wp.is_null())
            .map(|wp| unsafe { pane_id_of(wp) });
    }
    if let Some(wp) = found {
        // SAFETY: the pane is live.
        let wp = unsafe { &*pane_ptr_any(wp) };
        log_debug!(
            "{}: got pane %{} ({})",
            __func__,
            wp.id,
            // SAFETY: the tty of a pane is a C string.
            unsafe { _s(wp.tty.as_ptr()) }
        );
    }
    found
}

/// The activity time of a client and its session.
fn client_rank(c: ClientId) -> Option<(Option<SessionId>, (time_t, libc::suseconds_t))> {
    with_state(|st| {
        st.clients.with(c, |c| {
            (
                client_session_id(c),
                (c.activity_time.tv_sec, c.activity_time.tv_usec),
            )
        })
    })
}

/// The best client of a session (or of all sessions if the session has no client attached): the
/// one with the newest activity time. A client takes the place of the best so far only if it is
/// later (as `cmd_find_client_better` of tmux 3.8).
pub fn cmd_find_best_client_id(s: Option<SessionId>) -> Option<ClientId> {
    let s =
        s.filter(|&s| with_state(|st| st.sessions.with_any(s, |s| s.attached)).unwrap_or(0) != 0);

    let mut best: Option<(ClientId, (time_t, libc::suseconds_t))> = None;
    for c in all_client_ids() {
        let Some((session, time)) = client_rank(c) else {
            continue;
        };
        if session.is_none() || (s.is_some() && session != s) {
            continue;
        }
        if best.is_none_or(|(_, than)| time > than) {
            best = Some((c, time));
        }
    }
    best.map(|(c, _)| c)
}

/// The best client of a session (adapter for old code that has pointers).
///
/// # Safety
/// `s` is null or points to a valid session.
pub unsafe fn cmd_find_best_client(s: *const session) -> *mut client {
    // SAFETY: the caller gives a valid session if it is not null.
    let s = (!s.is_null()).then(|| unsafe { session_id_of(s) });
    cmd_find_best_client_id(s).map_or(null_mut(), client_ptr_any)
}

/// The attach count and activity time of a session.
fn session_rank(s: SessionId) -> Option<(u32, (time_t, libc::suseconds_t))> {
    with_state(|st| {
        st.sessions.with_any(s, |s| {
            (
                s.attached,
                (s.activity_time.tv_sec, s.activity_time.tv_usec),
            )
        })
    })
}

/// True if session `s` is better than `than` (none is always worse).
fn cmd_find_session_better(s: SessionId, than: Option<SessionId>, flags: cmd_find_flags) -> bool {
    let Some(than) = than else {
        return true;
    };
    let (Some((s_attached, s_time)), Some((than_attached, than_time))) =
        (session_rank(s), session_rank(than))
    else {
        return false;
    };

    if flags.intersects(cmd_find_flags::CMD_FIND_PREFER_UNATTACHED) {
        let attached = than_attached != 0;
        if attached && s_attached == 0 {
            return true;
        } else if !attached && s_attached != 0 {
            return false;
        }
    }
    s_time > than_time
}

/// Can this session be usefully targeted?
fn cmd_find_session_valid(s: SessionId) -> bool {
    with_state(|st| st.sessions.find(s).is_some())
        && session_curw(s)
            .and_then(winlink_window)
            .and_then(window_active_pane)
            .is_some()
}

/// The best of the sessions in `slist` (all sessions, in name order, if there is no list).
pub fn cmd_find_best_session(
    slist: Option<&[SessionId]>,
    flags: cmd_find_flags,
) -> Option<SessionId> {
    log_debug!(
        "{}: {} sessions to try",
        "cmd_find_best_session",
        slist.map_or(0, <[SessionId]>::len)
    );

    let mut best = None;
    let mut consider = |s: SessionId| {
        if cmd_find_session_valid(s) && cmd_find_session_better(s, best, flags) {
            best = Some(s);
        }
    };
    match slist {
        Some(slist) => slist.iter().copied().for_each(&mut consider),
        None => all_session_ids().for_each(&mut consider),
    }
    best
}

impl cmd_find_state {
    /// Find the best session that has the window of the state, and its winlink. Returns false if
    /// no session has the window.
    pub fn best_session_with_window(&mut self) -> bool {
        let __func__ = "cmd_find_best_session_with_window";
        let Some(w) = self.w else {
            return false;
        };
        log_debug!("{}: window is @{}", __func__, w.0);

        let slist: Vec<SessionId> = all_session_ids()
            .filter(|&s| session_has_window(s, w))
            .collect();
        if slist.is_empty() {
            return false;
        }
        self.s = cmd_find_best_session(Some(&slist), self.flags);
        self.s.is_some() && self.best_winlink_with_window()
    }

    /// Find the winlink of the session of the state that shows the window of the state: the
    /// current winlink if it does, else the first. Returns false if there is none.
    pub fn best_winlink_with_window(&mut self) -> bool {
        let __func__ = "cmd_find_best_winlink_with_window";
        let (Some(s), Some(w)) = (self.s, self.w) else {
            return false;
        };
        log_debug!("{}: window is @{}", __func__, w.0);

        let curw = session_curw(s).filter(|&wl| winlink_window(wl) == Some(w));
        let Some(wl) = curw.or_else(|| session_winlink_for_window(s, w)) else {
            return false;
        };
        self.wl = Some(wl);
        self.idx = winlink_idx(wl).unwrap_or(-1);
        true
    }
}

/// The number in a name with a prefix (`$12`, `@3`, `%7`), or none if the name has no prefix or
/// the number is not valid.
fn cmd_find_parse_id(name: &[u8], prefix: u8) -> Option<u32> {
    cmd_find_parse_num(name.strip_prefix(&[prefix])?, 0, u32::MAX)
}

/// The number in the text, or none if it is not a number in the range. The text is a number only
/// if it is valid UTF-8.
fn cmd_find_parse_num<T>(text: &[u8], min: T, max: T) -> Option<T>
where
    T: Into<i64>,
    i64: TryInto<T>,
{
    strtonum_(std::str::from_utf8(text).ok()?, min, max).ok()
}

/// The result of a search for one winlink by the name of its window.
enum NameMatch {
    None,
    One,
    Many,
}

/// True if the name of the window of a winlink passes the test.
fn winlink_window_name_is(wl: WinlinkId, test: impl FnOnce(&CStr) -> bool) -> bool {
    let Some(w) = winlink_window(wl) else {
        return false;
    };
    with_state(|st| st.windows.with_any(w, |w| test(&w.name))) == Some(true)
}

/// True if the name of a session passes the test.
fn session_name_is(s: SessionId, test: impl FnOnce(&str) -> bool) -> bool {
    with_state(|st| st.sessions.with_any(s, |s| test(&s.name))) == Some(true)
}

/// The winlink at the head of the stack of last windows of a session.
fn session_lastw_first_id(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| st.sessions.with_any(s, |s| s.lastw.first().copied())).flatten()
}

/// The first winlink of a session, in index order.
fn session_winlink_first_id(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.windows.first().map(|(_, id)| id))
    })
    .flatten()
}

/// The last winlink of a session, in index order.
fn session_winlink_last_id(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.windows.last().map(|(_, id)| id))
    })
    .flatten()
}

pub fn cmd_find_map_table<'a>(table: &[[&'static str; 2]], s: &'a [u8]) -> &'a [u8] {
    for entry in table {
        if s == entry[0].as_bytes() {
            return entry[1].as_bytes();
        }
    }
    s
}

impl cmd_find_state {
    /// Take a winlink as the target winlink (the state has none if `wl` is none): its index and
    /// window too. Returns false if there is no winlink.
    fn take_winlink(&mut self, wl: Option<WinlinkId>) -> bool {
        self.wl = wl;
        let Some(wl) = wl else {
            return false;
        };
        self.idx = winlink_idx(wl).unwrap_or(-1);
        self.w = winlink_window(wl);
        true
    }

    /// The winlink of the session whose window name passes the test. A second match is a failure,
    /// and the state keeps the first.
    fn match_window_name(&mut self, s: SessionId, test: impl Fn(&CStr) -> bool) -> NameMatch {
        self.wl = None;
        for wl in session_winlink_ids(s) {
            if winlink_window_name_is(wl, &test) {
                if self.wl.is_some() {
                    return NameMatch::Many;
                }
                self.wl = Some(wl);
            }
        }
        if self.wl.is_some() {
            NameMatch::One
        } else {
            NameMatch::None
        }
    }

    /// Find a session by ID, name, the session of a client, or the start of a name or a pattern
    /// (as the C code does). Returns false if there is none or more than one.
    pub fn get_session(&mut self, session: &[u8]) -> bool {
        let __func__ = "cmd_find_get_session";
        log_debug!("{}: {}", __func__, String::from_utf8_lossy(session));

        if session.starts_with(b"$") {
            self.s = cmd_find_parse_id(session, b'$')
                .map(SessionId)
                .filter(|&s| with_state(|st| st.sessions.find(s).is_some()));
            return self.s.is_some();
        }

        self.s = session_find_id(session);
        if self.s.is_some() {
            return true;
        }

        let c = cmd_find_client(None, Some(session), 1);
        if let Some(s) = c
            .and_then(|c| with_state(|st| st.clients.with_any(c, client_session_id)))
            .flatten()
        {
            self.s = Some(s);
            return true;
        }

        if self
            .flags
            .intersects(cmd_find_flags::CMD_FIND_EXACT_SESSION)
        {
            return false;
        }

        // The start of a name, then a pattern: only one session may match.
        let session_c = CString::new(session).unwrap();
        let one = |test: &dyn Fn(SessionId) -> bool| {
            let mut found = None;
            for s in all_session_ids() {
                if test(s) {
                    if found.is_some() {
                        return Err(());
                    }
                    found = Some(s);
                }
            }
            Ok(found)
        };
        let Ok(found) = one(&|s| session_name_is(s, |n| n.as_bytes().starts_with(session))) else {
            return false;
        };
        if found.is_some() {
            self.s = found;
            return true;
        }
        let Ok(found) = one(&|s| {
            session_name_is(s, |n| {
                CString::new(n).is_ok_and(|n| libc::fnmatch_c(&session_c, &n, 0))
            })
        }) else {
            return false;
        };
        if found.is_some() {
            self.s = found;
            return true;
        }
        false
    }

    /// Find a window by ID, or in the session of `current`, or as a session (its current window).
    /// Returns false if there is none.
    pub fn get_window(&mut self, current: &Self, window: &[u8], only: bool) -> bool {
        let __func__ = "cmd_find_get_window";
        log_debug!("{}: {}", __func__, String::from_utf8_lossy(window));

        if window.starts_with(b"@") {
            self.w = cmd_find_parse_id(window, b'@')
                .map(WindowId)
                .filter(|&w| with_state(|st| st.windows.find(w).is_some()));
            if self.w.is_none() {
                return false;
            }
            return self.best_session_with_window();
        }

        self.s = current.s;

        if self.get_window_with_session(window) {
            return true;
        }

        if !only && self.get_session(window) {
            let wl = self.s.and_then(session_curw);
            self.wl = wl;
            self.w = wl.and_then(winlink_window);
            if !self.flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
                self.idx = wl.and_then(winlink_idx).unwrap_or(-1);
            }
            return true;
        }
        false
    }

    /// Find a window in the session of the state, by ID, offset (`+`, `-`), `!`, `^`, `$`,
    /// index, name, the start of a name or a pattern. Returns false if there is none or more
    /// than one.
    pub fn get_window_with_session(&mut self, window: &[u8]) -> bool {
        let __func__ = "cmd_find_get_window_with_session";
        log_debug!("{}: {}", __func__, String::from_utf8_lossy(window));

        let exact = self.flags.intersects(cmd_find_flags::CMD_FIND_EXACT_WINDOW);

        let Some(s) = self.s else {
            return false;
        };
        let curw = session_curw(s);
        self.wl = curw;
        self.w = curw.and_then(winlink_window);

        if window.starts_with(b"@") {
            self.w = cmd_find_parse_id(window, b'@')
                .map(WindowId)
                .filter(|&w| with_state(|st| st.windows.find(w).is_some()));
            let Some(w) = self.w else {
                return false;
            };
            if !session_has_window(s, w) {
                return false;
            }
            return self.best_winlink_with_window();
        }

        if !exact && (window.starts_with(b"+") || window.starts_with(b"-")) {
            let n = if window.len() > 1 {
                let Some(n) = cmd_find_parse_num(&window[1..], 1, i32::MAX) else {
                    return false;
                };
                n
            } else {
                1
            };
            if self.flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
                let curw_idx = curw.and_then(winlink_idx).unwrap_or(-1);
                if window.starts_with(b"+") {
                    if i32::MAX - curw_idx < n {
                        return false;
                    }
                    self.idx = curw_idx + n;
                } else {
                    if n > curw_idx {
                        return false;
                    }
                    self.idx = curw_idx - n;
                }
                return true;
            }
            let wl = curw.and_then(|curw| {
                if window.starts_with(b"+") {
                    winlink_next_by_number_id(curw, s, n)
                } else {
                    winlink_previous_by_number_id(curw, s, n)
                }
            });
            if self.take_winlink(wl) {
                return true;
            }
        }

        if !exact {
            let wl = match window {
                b"!" => Some(session_lastw_first_id(s)),
                b"^" => Some(session_winlink_first_id(s)),
                b"$" => Some(session_winlink_last_id(s)),
                _ => None,
            };
            if let Some(wl) = wl {
                return self.take_winlink(wl);
            }
        }

        if !window.starts_with(b"+")
            && !window.starts_with(b"-")
            && let Some(idx) = cmd_find_parse_num(window, 0, i32::MAX)
        {
            if self.take_winlink(session_winlink_at(s, idx)) {
                return true;
            }
            if self.flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
                self.idx = idx;
                return true;
            }
        }

        match self.match_window_name(s, |name| name.to_bytes() == window) {
            NameMatch::Many => return false,
            NameMatch::One => return self.take_winlink(self.wl),
            NameMatch::None => (),
        }

        if exact {
            return false;
        }
        let window_c = CString::new(window).unwrap();

        match self.match_window_name(s, |name| name.to_bytes().starts_with(window)) {
            NameMatch::Many => return false,
            NameMatch::One => return self.take_winlink(self.wl),
            NameMatch::None => (),
        }

        match self.match_window_name(s, |name| libc::fnmatch_c(&window_c, name, 0)) {
            NameMatch::Many => false,
            NameMatch::One => self.take_winlink(self.wl),
            NameMatch::None => false,
        }
    }

    /// Find a pane by ID, or in the window of `current`, or as a window (its active pane).
    /// Returns false if there is none.
    pub fn get_pane(&mut self, current: &Self, pane: &[u8], only: bool) -> bool {
        let __func__ = "cmd_find_get_pane";
        log_debug!("{}: {}", __func__, String::from_utf8_lossy(pane));

        if pane.starts_with(b"%") {
            self.wp = cmd_find_parse_id(pane, b'%')
                .map(PaneId)
                .filter(|&wp| with_state(|st| st.panes.find(wp).is_some()));
            let Some(wp) = self.wp else {
                return false;
            };
            self.w = pane_window_id(wp);
            return self.best_session_with_window();
        }

        self.s = current.s;
        self.wl = current.wl;
        self.idx = current.idx;
        self.w = current.w;

        if self.get_pane_with_window(pane) {
            return true;
        }

        if !only && self.get_window(current, pane, false) {
            self.wp = self.w.and_then(window_active_pane);
            return true;
        }
        false
    }

    /// Find a pane in the session of the state, by ID or as a pane of its current window.
    pub fn get_pane_with_session(&mut self, pane: &[u8]) -> bool {
        let __func__ = "cmd_find_get_pane_with_session";
        log_debug!("{}: {}", __func__, String::from_utf8_lossy(pane));

        if pane.starts_with(b"%") {
            self.wp = cmd_find_parse_id(pane, b'%')
                .map(PaneId)
                .filter(|&wp| with_state(|st| st.panes.find(wp).is_some()));
            let Some(wp) = self.wp else {
                return false;
            };
            self.w = pane_window_id(wp);
            return self.best_winlink_with_window();
        }

        let wl = self.s.and_then(session_curw);
        self.wl = wl;
        self.idx = wl.and_then(winlink_idx).unwrap_or(-1);
        self.w = wl.and_then(winlink_window);

        self.get_pane_with_window(pane)
    }

    /// Find a pane in the window of the state, by ID, `!`, a direction, offset (`+`, `-`), index
    /// or content. Returns false if there is none.
    pub fn get_pane_with_window(&mut self, pane: &[u8]) -> bool {
        let __func__ = "cmd_find_get_pane_with_window";
        log_debug!("{}: {}", __func__, String::from_utf8_lossy(pane));

        let Some(w) = self.w else {
            return false;
        };

        if pane.starts_with(b"%") {
            self.wp = cmd_find_parse_id(pane, b'%')
                .map(PaneId)
                .filter(|&wp| with_state(|st| st.panes.find(wp).is_some()));
            return self.wp.is_some_and(|wp| pane_window_id(wp) == Some(w));
        }

        let active = window_active_pane(w);
        let direction = match pane {
            b"!" => {
                self.wp = pane_list_first(w, PaneList::LastPanes).map(|i| i.id);
                return self.wp.is_some();
            }
            b"{up-of}" => Some(window_pane_find_up_id as fn(PaneId) -> Option<PaneId>),
            b"{down-of}" => Some(window_pane_find_down_id as fn(PaneId) -> Option<PaneId>),
            b"{left-of}" => Some(window_pane_find_left_id as fn(PaneId) -> Option<PaneId>),
            b"{right-of}" => Some(window_pane_find_right_id as fn(PaneId) -> Option<PaneId>),
            _ => None,
        };
        if let Some(find) = direction {
            self.wp = active.and_then(find);
            return self.wp.is_some();
        }

        if pane.starts_with(b"+") || pane.starts_with(b"-") {
            let n = if pane.len() > 1 {
                let Some(n) = cmd_find_parse_num(&pane[1..], 1, i32::MAX) else {
                    return false;
                };
                n as u32
            } else {
                1
            };
            self.wp = if pane.starts_with(b"+") {
                window_pane_next_by_number_id(w, active, n)
            } else {
                window_pane_previous_by_number_id(w, active, n)
            };
            if self.wp.is_some() {
                return true;
            }
        }

        if let Some(idx) = cmd_find_parse_num(pane, 0, i32::MAX) {
            self.wp = window_pane_at_index_id(w, idx as u32);
            if self.wp.is_some() {
                return true;
            }
        }

        self.wp = std::str::from_utf8(pane)
            .ok()
            .and_then(|pane| window_find_string_id(w, pane));
        self.wp.is_some()
    }
}

/// The live session with a name.
fn session_find_id(name: &[u8]) -> Option<SessionId> {
    // A name that is not valid UTF-8 is the name of no session.
    let name = std::str::from_utf8(name).ok()?;
    // SAFETY: the pointer is of a live session.
    find_session_by_name(name).map(|s| unsafe { session_id_of(s.as_ptr()) })
}

pub unsafe fn cmd_find_clear_state(fs: *mut cmd_find_state, flags: cmd_find_flags) {
    // SAFETY: the caller gives a valid state.
    unsafe { *fs = cmd_find_state::cleared(flags) };
}

pub unsafe fn cmd_find_empty_state(fs: *const cmd_find_state) -> i32 {
    // SAFETY: the caller gives a valid state.
    unsafe { (*fs).is_empty() as i32 }
}

/// The session, window and index of a winlink.
fn winlink_parts(wl: WinlinkId) -> Option<(Option<SessionId>, Option<WindowId>, i32)> {
    with_state(|st| {
        st.winlinks.with(wl, |x| {
            (x.session_id, x.window_ref.as_ref().map(Held::id), x.idx)
        })
    })
}

/// The active pane of a window.
fn window_active_pane(w: WindowId) -> Option<PaneId> {
    with_state(|st| st.windows.with_any(w, |w| w.active_id)).flatten()
}

/// The name of a session, written when a log line is formatted.
struct SessionName(SessionId);

impl std::fmt::Display for SessionName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        with_state(|st| st.sessions.with_any(self.0, |s| f.write_str(&s.name))).unwrap_or(Ok(()))
    }
}

impl cmd_find_state {
    /// The state of no target with these flags (no index).
    pub fn cleared(flags: cmd_find_flags) -> Self {
        Self {
            flags,
            idx: -1,
            ..Self::default()
        }
    }

    /// True if the state has no object.
    pub fn is_empty(&self) -> bool {
        self.s.is_none() && self.wl.is_none() && self.w.is_none() && self.wp.is_none()
    }

    /// True if the state names a live session, a winlink in it, the window of the winlink and a
    /// pane in the window. The check reads the tables by ID and dereferences nothing.
    pub fn is_valid(&self) -> bool {
        let (Some(s), Some(wl), Some(w), Some(wp)) = (self.s, self.wl, self.w, self.wp) else {
            return false;
        };
        let linked = with_state(|st| {
            st.sessions.find(s).is_some()
                && st
                    .winlinks
                    .with(wl, |x| {
                        x.session_id == Some(s) && x.window_ref.as_ref().map(Held::id) == Some(w)
                    })
                    .unwrap_or(false)
        });
        linked && window_has_pane_id(w, wp)
    }

    /// Copy the objects and the index of `src` (the flags stay).
    pub fn copy_from(&mut self, src: &Self) {
        self.s = src.s;
        self.wl = src.wl;
        self.idx = src.idx;
        self.w = src.w;
        self.wp = src.wp;
    }

    /// Write the state to the log.
    pub fn log(&self, prefix: &str) {
        if !crate::log::log_is_open() {
            return;
        }
        match self.s {
            Some(s) => log_debug!("{}: s=${} {}", prefix, s.0, SessionName(s)),
            None => log_debug!("{}: s=none", prefix),
        }
        match self.wl.and_then(winlink_parts) {
            Some((_, _, idx)) => log_debug!("{}: wl=%u {}", prefix, idx),
            None => log_debug!("{}: wl=none", prefix),
        }
        match self.wp {
            Some(wp) => log_debug!("{}: wp=%%{}", prefix, wp.0),
            None => log_debug!("{}: wp=none", prefix),
        }
        if self.idx != -1 {
            log_debug!("{}: idx={}", prefix, self.idx);
        } else {
            log_debug!("{}: idx=none", prefix);
        }
    }

    /// The state of the current winlink and active pane of a session.
    pub fn from_session(s: SessionId, flags: cmd_find_flags) -> Self {
        let mut fs = Self::cleared(flags);
        fs.s = Some(s);
        fs.wl = session_curw(s);
        fs.w = fs.wl.and_then(winlink_window);
        fs.wp = fs.w.and_then(window_active_pane);
        fs.log("cmd_find_from_session");
        fs
    }

    /// The state of a winlink and the active pane of its window.
    pub fn from_winlink(wl: WinlinkId, flags: cmd_find_flags) -> Self {
        let mut fs = Self::cleared(flags);
        let (s, w, _) = winlink_parts(wl).unwrap_or((None, None, -1));
        fs.s = s;
        fs.wl = Some(wl);
        fs.w = w;
        fs.wp = w.and_then(window_active_pane);
        fs.log("cmd_find_from_winlink");
        fs
    }

    /// The state of a window in a session, or none if the session has no winlink for it.
    pub fn from_session_window(s: SessionId, w: WindowId, flags: cmd_find_flags) -> Option<Self> {
        let mut fs = Self::cleared(flags);
        fs.s = Some(s);
        fs.w = Some(w);
        if !fs.best_winlink_with_window() {
            return None;
        }
        fs.wp = window_active_pane(w);
        fs.log("cmd_find_from_session_window");
        Some(fs)
    }

    /// The state of a window, in the best session that has it, or none if no session has it.
    pub fn from_window(w: WindowId, flags: cmd_find_flags) -> Option<Self> {
        let mut fs = Self::cleared(flags);
        fs.w = Some(w);
        if !fs.best_session_with_window() || !fs.best_winlink_with_window() {
            return None;
        }
        fs.wp = window_active_pane(w);
        fs.log("cmd_find_from_window");
        Some(fs)
    }

    /// The state of a pane in a winlink.
    pub fn from_winlink_pane(wl: WinlinkId, wp: PaneId, flags: cmd_find_flags) -> Self {
        let mut fs = Self::cleared(flags);
        let (s, w, idx) = winlink_parts(wl).unwrap_or((None, None, -1));
        fs.s = s;
        fs.wl = Some(wl);
        fs.idx = idx;
        fs.w = w;
        fs.wp = Some(wp);
        fs.log("cmd_find_from_winlink_pane");
        fs
    }

    /// The state of a pane, or none if its window is in no session.
    pub fn from_pane(wp: PaneId, flags: cmd_find_flags) -> Option<Self> {
        let w = pane_window_id(wp)?;
        let mut fs = Self::from_window(w, flags)?;
        fs.wp = Some(wp);
        fs.log("cmd_find_from_pane");
        Some(fs)
    }

    /// The state of the best session, or none if there is none.
    pub fn from_nothing(flags: cmd_find_flags) -> Option<Self> {
        let s = cmd_find_best_session(None, flags)?;
        let mut fs = Self::cleared(flags);
        fs.s = Some(s);
        fs.wl = fs.s.and_then(session_curw);
        fs.idx = fs.wl.and_then(winlink_parts).map_or(-1, |(_, _, idx)| idx);
        fs.w = fs.wl.and_then(winlink_window);
        fs.wp = fs.w.and_then(window_active_pane);
        fs.log("cmd_find_from_nothing");
        Some(fs)
    }

    /// The state of the pane that a mouse event is on, or none.
    ///
    /// # Safety
    /// `m` points to a valid mouse event.
    pub unsafe fn from_mouse(m: *mut mouse_event, flags: cmd_find_flags) -> Option<Self> {
        // SAFETY: the caller gives a valid event.
        if !unsafe { (*m).valid } {
            return None;
        }

        let mut s = null_mut();
        let mut wl = null_mut();
        // SAFETY: the event is valid. The out-parameters are null or live objects.
        let wp: *mut window_pane =
            unsafe { transmute_ptr(cmd_mouse_pane(m, &raw mut s, &raw mut wl)) };
        if wp.is_null() {
            return None;
        }
        let mut fs = Self::cleared(flags);
        // SAFETY: the pointers are null or live objects of the mouse event.
        unsafe {
            fs.set_s_ptr(s);
            fs.set_wl_ptr(wl);
            fs.set_wp_ptr(wp);
        }
        fs.w = fs.wl.and_then(winlink_window);
        fs.log("cmd_find_from_mouse");
        Some(fs)
    }

    /// The state of a client: the pane that it is in (if it has no session), or the best session.
    ///
    /// # Safety
    /// `c` is null or points to a valid client.
    pub unsafe fn from_client(c: *mut client, flags: cmd_find_flags) -> Option<Self> {
        const FUNC: &str = "cmd_find_from_client";
        if c.is_null() {
            return Self::from_nothing(flags);
        }

        // SAFETY: the client is valid.
        if let Some(s) = unsafe { client_session_id(&*c) } {
            let mut fs = Self::cleared(flags);
            let wl = session_curw(s);
            let w = wl.and_then(winlink_window);
            fs.wp = w.and_then(window_active_pane);
            if fs.wp.is_none() {
                return Some(Self::from_session(s, flags));
            }
            fs.s = Some(s);
            fs.wl = wl;
            fs.w = w;
            fs.log(FUNC);
            return Some(fs);
        }

        // SAFETY: the client is valid.
        if let Some(wp) = unsafe { cmd_find_inside_pane(c) } {
            let mut fs = Self::cleared(flags);
            fs.w = pane_window_id(wp);
            if fs.best_session_with_window() {
                // The best session has the window: it has a winlink.
                fs.wl = fs.s.and_then(session_curw);
                fs.w = fs.wl.and_then(winlink_window);
                fs.wp = fs.w.and_then(window_active_pane);
                fs.log(FUNC);
                return Some(fs);
            }
        }
        Self::from_nothing(flags)
    }

    /// The state of a client by ID (no client, or a client that is gone, is the state of
    /// nothing).
    pub fn from_client_id(c: Option<ClientId>, flags: cmd_find_flags) -> Option<Self> {
        let c = c.map_or(null_mut(), client_ptr_any);
        // SAFETY: `c` is null or the pointer of a client entry. The entry lives until the client
        // is freed, and nothing in `from_client` frees a client.
        unsafe { Self::from_client(c, flags) }
    }
}

/// Store the result of a `cmd_find_state::from_*` function in the state of the caller. A state
/// that is not found is cleared with the flags (adapter for old code that has a pointer).
unsafe fn cmd_find_store(
    fs: *mut cmd_find_state,
    found: Option<cmd_find_state>,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: the caller gives a valid state.
    unsafe {
        match found {
            Some(found) => {
                *fs = found;
                0
            }
            None => {
                cmd_find_clear_state(fs, flags);
                -1
            }
        }
    }
}

/// True if the state is valid (adapter for old code that has a pointer).
pub unsafe fn cmd_find_valid_state(fs: *const cmd_find_state) -> bool {
    // SAFETY: the caller gives a valid state.
    unsafe { (*fs).is_valid() }
}

/// Copy the objects and the index of a state (adapter for old code that has pointers).
pub unsafe fn cmd_find_copy_state(dst: *mut cmd_find_state, src: *const cmd_find_state) {
    // SAFETY: the caller gives valid states. The copy of `src` is made first, as the two can be
    // the same state.
    unsafe {
        let copy = *src;
        (*dst).copy_from(&copy);
    }
}

pub unsafe fn cmd_find_from_session(
    fs: *mut cmd_find_state,
    s: *mut session,
    flags: cmd_find_flags,
) {
    // SAFETY: the caller gives a valid state and session.
    unsafe { *fs = cmd_find_state::from_session(session_id_of(s), flags) };
}

pub unsafe fn cmd_find_from_winlink(
    fs: *mut cmd_find_state,
    wl: *mut winlink,
    flags: cmd_find_flags,
) {
    // SAFETY: the caller gives a valid state and winlink.
    unsafe { *fs = cmd_find_state::from_winlink(winlink_id_of(wl), flags) };
}

pub unsafe fn cmd_find_from_session_window(
    fs: *mut cmd_find_state,
    s: *mut session,
    w: *mut window,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: the caller gives a valid state, session and window.
    unsafe {
        let found = cmd_find_state::from_session_window(session_id_of(s), window_id_of(w), flags);
        cmd_find_store(fs, found, flags)
    }
}

pub unsafe fn cmd_find_from_window(
    fs: *mut cmd_find_state,
    w: *mut window,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: the caller gives a valid state and window.
    unsafe {
        cmd_find_store(
            fs,
            cmd_find_state::from_window(window_id_of(w), flags),
            flags,
        )
    }
}

pub unsafe fn cmd_find_from_winlink_pane(
    fs: *mut cmd_find_state,
    wl: *mut winlink,
    wp: *mut window_pane,
    flags: cmd_find_flags,
) {
    // SAFETY: the caller gives a valid state, winlink and pane.
    unsafe {
        *fs = cmd_find_state::from_winlink_pane(winlink_id_of(wl), pane_id_of(wp), flags);
    }
}

pub unsafe fn cmd_find_from_pane(
    fs: *mut cmd_find_state,
    wp: *mut window_pane,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: the caller gives a valid state and pane.
    unsafe { cmd_find_store(fs, cmd_find_state::from_pane(pane_id_of(wp), flags), flags) }
}

pub unsafe fn cmd_find_from_nothing(fs: *mut cmd_find_state, flags: cmd_find_flags) -> i32 {
    // SAFETY: the caller gives a valid state.
    unsafe { cmd_find_store(fs, cmd_find_state::from_nothing(flags), flags) }
}

pub unsafe fn cmd_find_from_mouse(
    fs: *mut cmd_find_state,
    m: *mut mouse_event,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: the caller gives a valid state and event.
    unsafe { cmd_find_store(fs, cmd_find_state::from_mouse(m, flags), flags) }
}

pub unsafe fn cmd_find_from_client(
    fs: *mut cmd_find_state,
    c: *mut client,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: the caller gives a valid state and a client or null.
    unsafe { cmd_find_store(fs, cmd_find_state::from_client(c, flags), flags) }
}

/// The names of the flags, for the log.
fn cmd_find_flags_names(flags: cmd_find_flags) -> String {
    const NAMES: [(cmd_find_flags, &str); 7] = [
        (
            cmd_find_flags::CMD_FIND_PREFER_UNATTACHED,
            "PREFER_UNATTACHED",
        ),
        (cmd_find_flags::CMD_FIND_QUIET, "QUIET"),
        (cmd_find_flags::CMD_FIND_WINDOW_INDEX, "WINDOW_INDEX"),
        (cmd_find_flags::CMD_FIND_DEFAULT_MARKED, "DEFAULT_MARKED"),
        (cmd_find_flags::CMD_FIND_EXACT_SESSION, "EXACT_SESSION"),
        (cmd_find_flags::CMD_FIND_EXACT_WINDOW, "EXACT_WINDOW"),
        (cmd_find_flags::CMD_FIND_CANFAIL, "CANFAIL"),
    ];
    let names: Vec<&str> = NAMES
        .iter()
        .filter(|(flag, _)| flags.intersects(*flag))
        .map(|&(_, name)| name)
        .collect();
    if names.is_empty() {
        "NONE".to_string()
    } else {
        names.join(",")
    }
}

impl cmd_find_state {
    /// Take the current winlink of a session and the active pane of its window (as the C code
    /// does after it finds a window with the mouse). Leaves the winlink as it is if the session
    /// has none.
    fn take_session_current(&mut self, s: Option<SessionId>, wl: Option<WinlinkId>) {
        let wl = wl.or_else(|| s.and_then(session_curw));
        self.wl = wl;
        if let Some(w) = wl.and_then(winlink_window) {
            self.w = Some(w);
            self.wp = window_active_pane(w);
        }
    }

    /// Find the window that a mouse event is on (the current window of the session if the event
    /// is not on a window).
    ///
    /// # Safety
    /// `m` points to a valid mouse event.
    unsafe fn take_mouse_window(&mut self, m: *mut mouse_event) {
        let mut s = self.s_ptr();
        // SAFETY: the event is valid. The session is null or live.
        let wl: *mut winlink = unsafe { transmute_ptr(cmd_mouse_window(m, &raw mut s)) };
        // SAFETY: the pointers are null or live objects of the mouse event.
        let (s, wl) = unsafe {
            self.set_s_ptr(s);
            (self.s, (!wl.is_null()).then(|| winlink_id_of(wl)))
        };
        self.take_session_current(s, wl);
    }

    /// Find the target of a command (`cmd_find_target`): the state takes the session, winlink,
    /// window and pane. Returns 0 if it found them (or if the target can fail), else -1. An item
    /// that is gone finds nothing (C reads the freed item).
    pub fn find_target(
        &mut self,
        item: CmdqItemId,
        target: Option<&[u8]>,
        type_: cmd_find_type,
        mut flags: cmd_find_flags,
    ) -> i32 {
        let __func__ = "cmd_find_target";

        let item = cmdq_item_ptr(item);
        if item.is_null() {
            *self = Self::cleared(flags);
            return if flags.intersects(cmd_find_flags::CMD_FIND_CANFAIL) {
                0
            } else {
                -1
            };
        }

        macro_rules! current {
            ($fs:expr, $current:expr, $flags:expr) => {
                $fs.copy_from(&$current);
                if $flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
                    $fs.idx = -1;
                }
                found!($fs)
            };
        }

        // SAFETY: the item is in the table (checked above), so its pointer and the pointers that
        // it gives are valid.
        unsafe {
            let mut window_only = false;
            let mut pane_only = false;

            if flags.intersects(cmd_find_flags::CMD_FIND_CANFAIL) {
                flags |= cmd_find_flags::CMD_FIND_QUIET;
            }

            if crate::log::log_is_open() {
                let s = match type_ {
                    cmd_find_type::CMD_FIND_PANE => "pane",
                    cmd_find_type::CMD_FIND_WINDOW => "window",
                    cmd_find_type::CMD_FIND_SESSION => "session",
                };
                log_debug!(
                    "{}: target {}, type {}, item {:p}, flags {}",
                    __func__,
                    String::from_utf8_lossy(target.unwrap_or(b"none")),
                    s,
                    item,
                    cmd_find_flags_names(flags),
                );
            }

            *self = Self::cleared(flags);

            let current: Self;
            if server_check_marked() && flags.intersects(cmd_find_flags::CMD_FIND_DEFAULT_MARKED) {
                current = marked_state();
                log_debug!("{}: current is marked pane", __func__);
            } else if (*cmdq_get_current(item)).is_valid() {
                current = *cmdq_get_current(item);
                log_debug!("{}: current is from queue", __func__);
            } else if let Some(from_client) = Self::from_client(cmdq_get_client(item), flags) {
                current = from_client;
                log_debug!("{}: current is from client", __func__);
            } else {
                if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!(item, "no current target");
                }
                return_error!(self, flags);
            }
            if !current.is_valid() {
                fatalx("invalid current find state");
            }

            // An empty or NULL target is the current.
            let Some(target) = target else {
                current!(self, current, flags);
            };
            if target.is_empty() {
                current!(self, current, flags);
            }

            // The current window or active pane of the client.
            const CURRENT_TARGETS: [&[u8]; 3] = [b"@", b"{active}", b"{current}"];
            if CURRENT_TARGETS.contains(&target) {
                let c = cmdq_get_client(item);
                let Some(s) = (!c.is_null()).then(|| client_session_id(&*c)).flatten() else {
                    cmdq_error!(item, "no current client");
                    return_error!(self, flags);
                };
                self.s = Some(s);
                let wl = session_curw(s);
                self.wl = wl;
                self.w = wl.and_then(winlink_window);
                self.wp = self.w.and_then(window_active_pane);
                found!(self);
            }

            // Mouse target is a plain = or {mouse}.
            if target == b"=" || target == b"{mouse}" {
                let m = &raw mut (*cmdq_get_event(item)).m;
                match type_ {
                    cmd_find_type::CMD_FIND_PANE => {
                        let mut s = self.s_ptr();
                        let mut wl = self.wl_ptr();
                        let wp = transmute_ptr(cmd_mouse_pane(m, &raw mut s, &raw mut wl));
                        self.set_s_ptr(s);
                        self.set_wl_ptr(wl);
                        self.set_wp_ptr(wp);
                        if !wp.is_null() {
                            self.w = self.wl.and_then(winlink_window);
                        } else {
                            // FALLTHROUGH; copied from below
                            self.take_mouse_window(m);
                        }
                    }
                    cmd_find_type::CMD_FIND_WINDOW | cmd_find_type::CMD_FIND_SESSION => {
                        self.take_mouse_window(m);
                    }
                }
                if self.wp.is_none() {
                    if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                        cmdq_error!(item, "no mouse target");
                    }
                    return_error!(self, flags);
                }
                found!(self);
            }

            if target == b"~" || target == b"{marked}" {
                if !server_check_marked() {
                    if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                        cmdq_error!(item, "no marked target");
                    }
                    return_error!(self, flags);
                }
                self.copy_from(&marked_state());
                found!(self);
            }

            let copy = target; // No need to make copy due to rust slice
            let colon = copy.iter().position(|&b| b == b':');
            let period = if let Some(colon) = colon {
                copy[colon + 1..]
                    .iter()
                    .position(|&b| b == b'.')
                    .map(|i| colon + 1 + i)
            } else {
                copy.iter().position(|&b| b == b'.')
            };

            let mut session: Option<&[u8]> = None;
            let mut window: Option<&[u8]> = None;
            let mut pane: Option<&[u8]> = None;
            match (colon, period) {
                (Some(colon), Some(period)) => {
                    session = Some(&copy[..colon]);
                    window = Some(&copy[colon + 1..period]);
                    window_only = true;
                    pane = Some(&copy[period + 1..]);
                    pane_only = true;
                }
                (Some(colon), None) => {
                    session = Some(&copy[..colon]);
                    window = Some(&copy[colon + 1..]);
                    window_only = true;
                }
                (None, Some(period)) => {
                    window = Some(&copy[..period]);
                    pane = Some(&copy[period + 1..]);
                    pane_only = true;
                }
                (None, None) => match copy.first() {
                    Some(b'$') => session = Some(copy),
                    Some(b'@') => window = Some(copy),
                    Some(b'%') => pane = Some(copy),
                    _ => match type_ {
                        cmd_find_type::CMD_FIND_SESSION => session = Some(copy),
                        cmd_find_type::CMD_FIND_WINDOW => window = Some(copy),
                        cmd_find_type::CMD_FIND_PANE => pane = Some(copy),
                    },
                },
            }

            if session.is_some_and(|s| s.first() == Some(&b'=')) {
                session = session.map(|s| &s[1..]);
                self.flags |= cmd_find_flags::CMD_FIND_EXACT_SESSION;
            }
            if window.is_some_and(|w| w.first() == Some(&b'=')) {
                window = window.map(|w| &w[1..]);
                self.flags |= cmd_find_flags::CMD_FIND_EXACT_WINDOW;
            }

            if session.is_some_and(<[u8]>::is_empty) {
                session = None;
            }
            if window.is_some_and(<[u8]>::is_empty) {
                window = None;
            }
            if pane.is_some_and(<[u8]>::is_empty) {
                pane = None;
            }

            let session = session.map(|s| cmd_find_map_table(&CMD_FIND_SESSION_TABLE, s));
            let window = window.map(|w| cmd_find_map_table(&CMD_FIND_WINDOW_TABLE, w));
            let pane = pane.map(|p| cmd_find_map_table(&CMD_FIND_PANE_TABLE, p));

            if session.is_some() || window.is_some() || pane.is_some() {
                log_debug!(
                    "{}: target {} is {}{}{}{}{}{}",
                    __func__,
                    String::from_utf8_lossy(target),
                    if session.is_none() { "" } else { "session " },
                    String::from_utf8_lossy(session.unwrap_or_default()),
                    if window.is_none() { "" } else { "window " },
                    String::from_utf8_lossy(window.unwrap_or_default()),
                    if pane.is_none() { "" } else { "pane " },
                    String::from_utf8_lossy(pane.unwrap_or_default()),
                );
            }

            if pane.is_some() && flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
                if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!(item, "can't specify pane here");
                }
                return_error!(self, flags);
            }

            if let Some(session) = session {
                if !self.get_session(session) {
                    no_session!(item, session, self, flags);
                }

                match (window, pane) {
                    (None, None) => {
                        let wl = self.s.and_then(session_curw);
                        self.wl = wl;
                        self.idx = -1;
                        self.w = wl.and_then(winlink_window);
                        self.wp = self.w.and_then(window_active_pane);
                        found!(self);
                    }
                    (Some(window), None) => {
                        if !self.get_window_with_session(window) {
                            no_window!(item, window, self, flags);
                        }
                        if let Some(wl) = self.wl {
                            self.wp = winlink_window(wl).and_then(window_active_pane);
                        }
                        found!(self);
                    }
                    (None, Some(pane)) => {
                        if !self.get_pane_with_session(pane) {
                            no_pane!(item, pane, self, flags);
                        }
                        found!(self);
                    }
                    (Some(window), Some(pane)) => {
                        if !self.get_window_with_session(window) {
                            no_window!(item, window, self, flags);
                        }
                        if !self.get_pane_with_window(pane) {
                            no_pane!(item, pane, self, flags);
                        }
                        found!(self);
                    }
                }
            }

            match (window, pane) {
                (Some(window), Some(pane)) => {
                    if !self.get_window(&current, window, window_only) {
                        no_window!(item, window, self, flags);
                    }
                    if !self.get_pane_with_window(pane) {
                        no_pane!(item, pane, self, flags);
                    }
                    found!(self);
                }
                (Some(window), None) => {
                    if !self.get_window(&current, window, window_only) {
                        no_window!(item, window, self, flags);
                    }
                    if let Some(wl) = self.wl {
                        self.wp = winlink_window(wl).and_then(window_active_pane);
                    }
                    found!(self);
                }
                (None, Some(pane)) => {
                    if !self.get_pane(&current, pane, pane_only) {
                        no_pane!(item, pane, self, flags);
                    }
                    found!(self);
                }
                (None, None) => {
                    current!(self, current, flags);
                }
            }

            macro_rules! found {
                ($fs:expr) => {
                    $fs.log("cmd_find_target");
                    return 0;
                };
            }
            use found;

            macro_rules! no_pane {
                ($item:expr, $pane:expr, $fs:expr, $flags:expr) => {
                    if !$flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                        cmd_find_cant_find($item, "pane", $pane);
                    }
                    return_error!($fs, $flags);
                };
            }
            use no_pane;

            macro_rules! no_session {
                ($item:expr, $session:expr, $fs:expr, $flags:expr) => {
                    if !$flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                        cmd_find_cant_find($item, "session", $session);
                    }
                    return_error!($fs, $flags);
                };
            }
            use no_session;

            macro_rules! no_window {
                ($item:expr, $window:expr, $fs:expr, $flags:expr) => {
                    if !$flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                        cmd_find_cant_find($item, "window", $window);
                    }
                    return_error!($fs, $flags);
                };
            }
            use no_window;

            macro_rules! return_error {
                ($fs:expr, $flags:expr) => {
                    log_debug!("cmd_find_target: error");

                    if $flags.intersects(cmd_find_flags::CMD_FIND_CANFAIL) {
                        return 0;
                    } else {
                        return -1;
                    }
                };
            }
            use return_error;
        }
    }
}

/// Find the target of a command (adapter for old code that has a pointer to the state).
///
/// # Safety
/// `fs` points to a valid state that is not the current state of `item`, and `item` to a valid
/// queue item.
pub unsafe fn cmd_find_target(
    fs: *mut cmd_find_state,
    item: *mut cmdq_item,
    target: Option<&[u8]>,
    type_: cmd_find_type,
    flags: cmd_find_flags,
) -> i32 {
    // SAFETY: as the caller says.
    unsafe { (*fs).find_target(cmdq_item_id_of(item), target, type_, flags) }
}

/// The client of a command that has no target: the client of the item if it has a session, else
/// the best client. No item (or an item that is gone) is the same as an item with no client.
pub fn cmd_find_current_client(item: Option<CmdqItemId>, quiet: i32) -> Option<ClientId> {
    let __func__ = "cmd_find_current_client";
    let item = item.map_or(null_mut(), cmdq_item_ptr);
    // SAFETY: an item that is not null is in the table, so its pointer and the pointers that it
    // gives are valid.
    unsafe {
        let mut c: *mut client = null_mut();

        if !item.is_null() {
            c = cmdq_get_client(item);
        }
        if !c.is_null() && client_session_id(&*c).is_some() {
            return Some(client_id_of(c));
        }

        let inside = if c.is_null() {
            None
        } else {
            cmd_find_inside_pane(c)
        };
        let found = if let Some(wp) = inside {
            let mut fs = cmd_find_state::cleared(cmd_find_flags::CMD_FIND_QUIET);
            fs.w = pane_window_id(wp);
            if fs.best_session_with_window() {
                cmd_find_best_client_id(fs.s)
            } else {
                None
            }
        } else {
            cmd_find_best_session(None, cmd_find_flags::CMD_FIND_QUIET)
                .and_then(|s| cmd_find_best_client_id(Some(s)))
        };
        if found.is_none() && !item.is_null() && quiet == 0 {
            cmdq_error!(item, "no current client");
        }
        log_debug!(
            "{}: no target, return {:p}",
            __func__,
            found.map_or(null_mut(), client_ptr_any)
        );
        found
    }
}

/// Report that a session, window, pane or client is not found, with the bytes of its target (as
/// they are, also when they are not valid UTF-8).
unsafe fn cmd_find_cant_find(item: *mut cmdq_item, what: &str, target: &[u8]) {
    let mut text = format!("can't find {what}: ").into_bytes();
    text.extend_from_slice(target);
    // SAFETY: the caller gives a valid item.
    unsafe { cmdq_error_bytes(item, &text) };
}

/// True if the client has a session, and the target is its name, its tty or its tty without
/// "/dev/".
fn cmd_find_client_matches(c: &client, target: &[u8]) -> bool {
    if client_session_id(c).is_none() {
        return false;
    }
    // SAFETY: the name and the tty name of a client are C strings.
    unsafe {
        if cstr_bytes(c.name) == Some(target) {
            return true;
        }

        if *c.ttyname == b'\0' {
            return false;
        }
        if cstr_bytes(c.ttyname) == Some(target) {
            return true;
        }
        if libc::strncmp(c.ttyname, _PATH_DEV, SIZEOF_PATH_DEV - 1) != 0 {
            return false;
        }
        cstr_bytes(c.ttyname.add(SIZEOF_PATH_DEV - 1)) == Some(target)
    }
}

/// Find the client that a command names (`None` is the current client). No item, or an item
/// that is gone, gets no error text.
pub fn cmd_find_client(
    item: Option<CmdqItemId>,
    target: Option<&[u8]>,
    quiet: i32,
) -> Option<ClientId> {
    let __func__ = "cmd_find_client";
    // SAFETY: an item that is not null is in the table, so its pointer is valid; the pointers
    // that the client table gives are valid.
    unsafe {
        // struct client *c;
        // char *copy;
        // size_t size;

        // A NULL argument means the current client.
        let Some(target) = target else {
            return cmd_find_current_client(item, quiet);
        };

        // Trim a single trailing colon if any.
        let copy = target.strip_suffix(b":").unwrap_or(target);

        // Check name and path of each client.
        let c = all_client_ids().find(|&c| {
            with_state(|st| st.clients.with(c, |c| cmd_find_client_matches(c, copy))) == Some(true)
        });

        let item = item.map_or(null_mut(), cmdq_item_ptr);
        if c.is_none() && quiet == 0 && !item.is_null() {
            cmd_find_cant_find(item, "client", copy);
        }

        log_debug!(
            "{}: target {}, return {:p}",
            __func__,
            String::from_utf8_lossy(target),
            c.map_or(null_mut(), client_ptr_any)
        );
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some structs that hold a state are made from zero bytes (`xcalloc`): such a state has to
    /// be the empty state.
    #[test]
    fn zeroed_state_is_empty() {
        // SAFETY: the fields are integers and `Option` of integer IDs. The test checks that the
        // zero bytes are a valid value.
        let fs: cmd_find_state = unsafe { zeroed() };
        // SAFETY: `fs` is a valid state.
        assert_eq!(unsafe { cmd_find_empty_state(&raw const fs) }, 1);
        assert_eq!(fs.idx, 0);
        assert!(fs.flags.is_empty());
    }

    /// A state with no object is not valid, and clearing keeps the flags and sets no index.
    #[test]
    fn cleared_state() {
        let mut fs = cmd_find_state::default();
        // SAFETY: `fs` is a valid state.
        unsafe { cmd_find_clear_state(&raw mut fs, cmd_find_flags::CMD_FIND_QUIET) };
        assert!(fs.flags == cmd_find_flags::CMD_FIND_QUIET);
        assert_eq!(fs.idx, -1);
        assert!(!fs.is_valid());
        assert!(fs.is_empty());
    }

    /// A copy takes the objects and the index, and keeps the flags of the target.
    #[test]
    fn copy_keeps_flags() {
        let mut dst = cmd_find_state::cleared(cmd_find_flags::CMD_FIND_QUIET);
        let src = cmd_find_state {
            s: Some(SessionId(3)),
            idx: 7,
            ..cmd_find_state::default()
        };
        dst.copy_from(&src);
        assert_eq!(dst.s, Some(SessionId(3)));
        assert_eq!(dst.idx, 7);
        assert!(dst.flags == cmd_find_flags::CMD_FIND_QUIET);
        assert!(!dst.is_empty());
    }
}
