// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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
//! The clients of the server: the messages that they send, their keys and mouse events, the
//! loop that redraws them and resizes the windows, and the loss of a client. What is still unsafe
//! is marked with `expect(unsafe_code)`: the functions that take or give raw pointers of clients,
//! sessions, windows and panes (the tty code, the key tables and bindings, the screen redraw and
//! the old callers of the adapters), and the C globals.
#![deny(unsafe_code)]

use std::cell::RefCell;

use crate::compat::imsg::Imsg;
use crate::options_::*;
use crate::*;

/// What an overlay does for a client. Each function gets the ID of the data of the overlay (a
/// popup): the overlay finds it in the table when it runs.
pub struct overlay_ops {
    /// The parts of the cells `px` to `px + nx` of the line `py` that the overlay does not hide.
    pub check: fn(PopupId, u32, u32, u32, &mut visible_ranges),
    /// The screen that sets the mode of the terminal, and the place of the cursor.
    pub mode: fn(PopupId) -> Option<(*mut screen, u32, u32)>,
    /// Draw the overlay on the client.
    pub draw: fn(ClientId, PopupId),
    /// Handle a key or a mouse event. It gives true when the overlay is to be cleared.
    pub key: fn(ClientId, PopupId, &key_event) -> bool,
    /// Free the data of the overlay.
    pub free: fn(ClientId, PopupId),
    /// The client has a new size.
    pub resize: fn(PopupId),
}

/// What the mouse does on each move while a client drags (set by the command or the mode that
/// begins the drag). `Off` is zero, so a client made from zero bytes has no drag.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum MouseDragUpdate {
    #[default]
    Off = 0,
    /// move-pane -M: move the floating pane.
    MovePane,
    /// resize-pane -M of a floating pane: resize or move it.
    ResizeFloating,
    /// resize-pane -M of a tiled pane: resize the cells at the border.
    ResizeTiled,
    /// new-pane -M: size the new floating pane.
    NewPane,
    /// Copy mode: move the end of the selection.
    CopyMode,
}

impl MouseDragUpdate {
    /// Run the update for a move of the mouse. `Off` does nothing.
    pub fn run(self, c: ClientId, m: &mouse_event) {
        match self {
            Self::Off => {}
            Self::MovePane => cmd_join_pane::cmd_join_pane_mouse_move(c, m),
            Self::ResizeFloating => cmd_resize_pane::cmd_resize_pane_mouse_move_floating(c, m),
            Self::ResizeTiled => cmd_resize_pane::cmd_resize_pane_mouse_tiled(c, m),
            Self::NewPane => cmd_split_window::cmd_split_window_mouse_move(c, m),
            Self::CopyMode => window_copy_drag_update(Some(c), m),
        }
    }
}

/// What the mouse does when a client ends a drag. `Off` is zero (see `MouseDragUpdate`).
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum MouseDragRelease {
    #[default]
    Off = 0,
    /// Copy mode: end the selection.
    CopyMode,
}

impl MouseDragRelease {
    /// Run the release for the end of the drag. `Off` does nothing.
    pub fn run(self, c: ClientId, m: &mouse_event) {
        match self {
            Self::Off => {}
            Self::CopyMode => window_copy_drag_release(Some(c), m),
        }
    }
}

/// Set an overlay on client.
pub fn server_client_set_overlay(c: ClientId, ops: &'static overlay_ops, id: PopupId) {
    if with_client(c, |cl| cl.tty.overlay.is_some()).unwrap_or(false) {
        server_client_clear_overlay(c);
    }

    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            cl.tty.overlay = Some((ops, id));
            cl.tty.overlay_clip = true;
        })
    });

    if let Some(w) = client_window(c) {
        window_update_focus_id(w);
    }
    server_redraw_client_id(c);
}

/// Clear overlay mode on client.
pub fn server_client_clear_overlay(c: ClientId) {
    let Some((ops, id)) = with_client(c, |cl| cl.tty.overlay).flatten() else {
        return;
    };

    (ops.free)(c, id);

    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            cl.tty.overlay = None;
            cl.tty.overlay_clip = false;
            cl.tty.flags &= !(tty_flags::TTY_FREEZE | tty_flags::TTY_NOCURSOR);
        })
    });
    if let Some(w) = client_window(c) {
        window_update_focus_id(w);
    }
    server_redraw_client_id(c);
}

/// Are these ranges empty? That is, nothing is visible.
pub fn server_client_ranges_is_empty(r: &visible_ranges) -> bool {
    r.ranges.iter().all(|rr| rr.nx == 0)
}

/// Given overlay position and dimensions, return parts of the input range which are visible. The
/// result is one range, or two (left and right of the overlay) of which one or both may be empty.
pub fn server_client_overlay_range(
    x: u32,
    y: u32,
    sx: u32,
    sy: u32,
    px: u32,
    py: u32,
    nx: u32,
    r: &mut visible_ranges,
) {
    r.ranges.clear();

    // Trivial case of no overlap in the y direction.
    if py < y || py >= y.saturating_add(sy) {
        r.ranges.push(visible_range { px, nx });
        return;
    }

    // Visible bit to the left of the popup.
    r.ranges.push(if px < x {
        visible_range {
            px,
            nx: cmp::min(x - px, nx),
        }
    } else {
        visible_range { px: 0, nx: 0 }
    });

    // Visible bit to the right of the popup.
    let ox = cmp::max(x.saturating_add(sx), px);
    let onx = px.saturating_add(nx);
    r.ranges.push(if onx > ox {
        visible_range {
            px: ox,
            nx: onx - ox,
        }
    } else {
        visible_range { px: 0, nx: 0 }
    });
}

/// Set client key table: the table with this name, or the default key table of the client if
/// there is no name. The client gives up its old table, takes a reference to the new one and notes
/// the time of the change in it.
pub fn server_client_set_key_table(c: ClientId, name: Option<&[u8]>) {
    let name = name.map_or_else(|| server_client_get_key_table(c), <[u8]>::to_vec);

    if let Some(old) = with_client(c, |c| c.keytable).flatten() {
        key_tables_unref(old);
    }
    let table = key_tables_get(&name, true);
    client_update(c, |c| c.keytable = table);
    if let Some(table) = table {
        key_tables_ref(table);
        let Some(now) = crate::event_::now() else {
            fatal("gettimeofday failed");
        };
        key_table_touch(table, now);
    }
}

/// The time in milliseconds from the last activity of the key table of a client (the activity
/// time of the table is the time of its last set) to the last activity of the client.
pub fn server_client_key_table_activity_diff(c: ClientId) -> u64 {
    let Some((activity, table)) = with_client(c, |c| (c.activity_time, c.keytable)) else {
        return 0;
    };
    let Some(table_time) = table.and_then(key_table_activity_time) else {
        return 0;
    };
    let mut sec = activity.tv_sec - table_time.tv_sec;
    let mut usec = activity.tv_usec - table_time.tv_usec;
    if usec < 0 {
        sec -= 1;
        usec += 1000000;
    }
    (sec as u64 * 1000u64) + (usec as u64 / 1000u64)
}

/// Get default key table: the option `key-table` of the session of the client, or `root` if there
/// is no session or the option is empty.
pub fn server_client_get_key_table(c: ClientId) -> Vec<u8> {
    with_client(c, client_session_id)
        .flatten()
        .and_then(|s| session_string_option(s, "key-table"))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| b"root".to_vec())
}

/// The name of the key table that a client uses when it has no prefix: none if the client is gone
/// (adapter for the formats, which have the ID of the client).
pub fn client_default_key_table(c: ClientId) -> Option<Vec<u8>> {
    with_client(c, |_| ())?;
    Some(server_client_get_key_table(c))
}

/// Does the terminal of a client have the capability `name` (`tty_term_has_name`)? False if the
/// client is gone or has no terminal.
pub fn client_term_has_cap(c: ClientId, name: &str) -> bool {
    with_client(c, |c| {
        c.tty
            .term
            .as_deref()
            .is_some_and(|term| term.has_name(name))
    })
    .unwrap_or(false)
}

/// Does the terminal of a client have the feature `name` (`tty_feature_present`)? False if the
/// client is gone or has no terminal.
pub fn client_term_has_feature(c: ClientId, name: &str) -> bool {
    with_client(c, |c| {
        c.tty.term.as_deref().is_some_and(|term| {
            tty_feature_present(term, name, c.flags.intersects(client_flag::UTF8))
        })
    })
    .unwrap_or(false)
}

/// The key table of a client: a client has one from the moment it is made.
fn client_key_table(c: ClientId) -> KeyTableId {
    with_client(c, |c| c.keytable)
        .flatten()
        .expect("a client has a key table")
}

/// The name of a key table for the log: looked up when the line is written.
struct TableName(KeyTableId);

impl std::fmt::Display for TableName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match key_table_name_any(self.0) {
            Some(name) => write!(f, "{}", _b(&name)),
            None => Ok(()),
        }
    }
}

fn table_name(table: KeyTableId) -> TableName {
    TableName(table)
}

/// Is this table the default key table?
pub fn server_client_is_default_key_table(c: ClientId, table: KeyTableId) -> bool {
    key_table_is(table, &server_client_get_key_table(c))
}

impl client {
    /// Make a client that is not in the table yet: the plain fields of a client that has just
    /// connected. The table owns the box from `server_client_create` until `server_client_free`,
    /// and the box does not move, so old code can keep the pointer.
    ///
    /// Each field that is not set below has the value that all zero bytes had: 0, off, or none (an
    /// empty timer, no string, no peer, no session, a hidden progress bar, no overlay).
    pub(crate) fn new(id: u64) -> Box<client> {
        let Some(creation_time) = now() else {
            fatal("gettimeofday failed");
        };
        let mut tty = tty::new();
        tty.sx = 80;
        tty.sy = 24;
        tty.theme_colours = [8; COLOUR_THEME_COUNT];

        Box::new(client {
            name: None,
            peer: None,
            user: None,
            control_state: None,
            pause_age: 0,
            pid: 0,
            fd: None,
            out_fd: None,
            retval: 0,
            creation_time,
            activity_time: creation_time,
            last_activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            environ: Some(Box::default()),
            title: None,
            path: None,
            cwd: None,
            progress_bar: progress_bar {
                state: progress_bar_state::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
            term_name: None,
            term_features: 0,
            term_nofeatures: 0,
            term_type: None,
            term_caps: None,
            ttyname: None,
            tty,
            redraw: 0,
            redraw_scene: None,
            repeat_timer: Timer::new(),
            click_timer: Timer::new(),
            click_loc: 0,
            click_wp: -1,
            exit_timer: Timer::new(),
            click_button: 0,
            click_event: mouse_event::default(),
            status: status_line {
                timer: Timer::new(),
                screen: screen::default(),
                pushed: None,
                references: 0,
                prompt_cx: 0,
                style: grid_cell::ZERO,
                entries: std::array::from_fn(|_| style_line_entry {
                    expanded: None,
                    ranges: None,
                }),
            },
            cycle_timer: Timer::new(),
            flags: client_flag::FOCUSED,
            exit_type: exit_type::CLIENT_EXIT_RETURN,
            exit_msgtype: msgtype::MSG_ZERO,
            exit_session: None,
            exit_message: None,
            keytable: None,
            last_key: 0,
            paste_time: 0,
            message_ignore_keys: 0,
            message_ignore_styles: 0,
            message_string: None,
            message_timer: Timer::new(),
            prompt_id: None,
            session: None,
            last_session: None,
            references: 1,
            pan_window: None,
            pan_ox: 0,
            pan_oy: 0,
            files: client_files::new(),
            source_file_depth: 0,
            id,
            agent_sidebar: AgentSidebar::default(),
        })
    }
}

/// Queue a message for the peer of a client, with no fd: 0, or -1 when it is not queued. A client
/// with no peer (it is lost) gets nothing: C passes a null peer to `proc_send` and crashes.
pub(crate) fn client_peer_send(c: &client, type_: msgtype, data: &[u8]) -> i32 {
    let Some(peer) = c.peer else {
        return -1;
    };
    proc_send_id(peer, type_, None, data).map_or(-1, |()| 0)
}

/// The user of the peer of a client, or `uid_t::MAX` (the unknown user, as for a peer that is
/// gone) if it has none. C passes a null peer to `proc_get_peer_uid` and crashes.
pub(crate) fn client_peer_uid_or_unknown(c: &client) -> uid_t {
    c.peer.and_then(proc_peer_uid).unwrap_or(uid_t::MAX)
}

/// Create a new client for a socket that the server accepted. The peer of the client owns the
/// descriptor and closes it when the client is lost. The result is the ID of the client.
pub fn server_client_create(fd: std::os::fd::OwnedFd) -> ClientId {
    static NEXT_CLIENT_ID: AtomicU64 = AtomicU64::new(0);

    // C ignores the result.
    let _ = sys::setblocking(std::os::fd::AsFd::as_fd(&fd), false);

    let mut cn = client::new(NEXT_CLIENT_ID.fetch_add(1, atomic::Ordering::Relaxed));
    let id = ClientId(cn.id);
    cn.peer = Some(proc_add_peer(fd, PeerDispatch::ServerClient(id)));

    status_init(&mut cn);

    cn.keytable = key_tables_get(b"root", true);
    if let Some(table) = cn.keytable {
        key_tables_ref(table);
    }

    cn.repeat_timer.set(server_client_repeat_timer, id_bits(id));
    cn.click_timer.set(server_client_click_timer, id_bits(id));
    cn.exit_timer.set(server_client_exit_timer, id_bits(id));

    let c = with_state(|s| s.clients.insert(id, cn, 0));

    cmdq_new(id);
    log_debug!("new client {:p}", c);
    id
}

/// Open the terminal of a client if it needs one. The error is the text of the cause. A client that
/// is gone opens nothing.
#[expect(unsafe_code)]
pub fn server_client_open(id: ClientId) -> Result<(), Vec<u8>> {
    let Some((control, terminal, ttyname)) = with_client(id, |c| {
        (
            c.flags.intersects(client_flag::CONTROL),
            c.flags.intersects(client_flag::TERMINAL),
            c.ttyname.as_deref().unwrap_or_default().to_vec(),
        )
    }) else {
        return Ok(());
    };
    if control {
        return Ok(());
    }

    // SAFETY: `isatty` and `ttyname` take a standard descriptor number, and the name that
    // `ttyname` gives is a C string (or null) that `same` reads before the next call.
    let used = unsafe {
        let mut ttynam = _PATH_TTY;
        let same = |p: *const u8| cstr_bytes(p) == Some(&ttyname[..]);
        same(ttynam)
            || ((libc::isatty(libc::STDIN_FILENO) != 0
                && ({
                    ttynam = libc::ttyname(libc::STDIN_FILENO);
                    !ttynam.is_null()
                })
                && same(ttynam))
                || (libc::isatty(libc::STDOUT_FILENO) != 0
                    && ({
                        ttynam = libc::ttyname(libc::STDOUT_FILENO);
                        !ttynam.is_null()
                    })
                    && same(ttynam))
                || (libc::isatty(libc::STDERR_FILENO) != 0
                    && ({
                        ttynam = libc::ttyname(libc::STDERR_FILENO);
                        !ttynam.is_null()
                    })
                    && same(ttynam)))
    };
    if used {
        return Err(format!("can't use {}", _b(&ttyname)).into_bytes());
    }

    if !terminal {
        return Err(b"not a terminal".to_vec());
    }

    // The tty opens in a scope of the client: it calls no server code, and no client is looked up
    // by its ID (the events carry the ID, and the callbacks look the client up when they run).
    client_update(id, tty_open).unwrap_or(Ok(()))?;

    server_client_update_theme_colours(id);
    Ok(())
}

/// Lost an attached client.
#[expect(unsafe_code)]
pub unsafe fn server_client_attached_lost(c: *mut client) {
    unsafe {
        log_debug!("lost attached client {:p}", c);

        // By this point the session in the client has been cleared so walk all
        // windows to find any with this client as the latest.
        for w in all_windows().map(NonNull::as_ptr) {
            if (*w).latest != Some(client_id_of(c)) {
                continue;
            }

            let mut found: *mut client = null_mut();
            for loop_ in all_clients().map(NonNull::as_ptr) {
                let s = (*loop_).session_ptr();
                if loop_ == c || s.is_null() || (*(*s).curw_ptr()).window_ptr() != w {
                    continue;
                }
                if found.is_null()
                    || timer::new(&raw const (*loop_).activity_time)
                        > timer::new(&raw const (*found).activity_time)
                {
                    found = loop_;
                }
            }
            if !found.is_null() {
                server_client_update_latest(client_id_of(found));
            }
        }
    }
}

/// Add the session, window, window index and pane of the target of a client event to a payload.
fn server_client_add_target(ep: &mut event_payload, fs: &cmd_find_state) {
    if let Some(w) = fs.live_w() {
        event_payload_set_window_id(ep, "window", w);
    }
    if let Some(idx) = fs
        .wl
        .and_then(|wl| with_state(|st| st.winlinks.with(wl, |wl| wl.idx)))
    {
        event_payload_set_int(ep, "window_index", idx);
    } else if fs.idx != -1 {
        event_payload_set_int(ep, "window_index", fs.idx);
    }
    if let Some(wp) = fs.live_wp() {
        event_payload_set_pane_id(ep, "pane", wp);
    }
}

/// Fire the event for a client that is attached to another session, with the old and new session.
#[expect(unsafe_code)]
unsafe fn server_client_fire_session_changed(c: *mut client, old: *mut session) {
    unsafe {
        let mut ep = event_payload_create();
        let mut fs = cmd_find_state::default();

        fs.store(
            cmd_find_state::from_client_id(Some(client_id_of(c)), cmd_find_flags::empty()),
            cmd_find_flags::empty(),
        );
        event_payload_set_target(&mut ep, &fs);
        event_payload_set_client_id(&mut ep, "client", client_id_of(c));
        if let Some(s) = fs.live_s() {
            event_payload_set_session_id(&mut ep, "session", s);
            event_payload_set_session_id(&mut ep, "new_session", s);
        }
        if !old.is_null() {
            event_payload_set_session_id(&mut ep, "old_session", session_id_of(old));
        }
        server_client_add_target(&mut ep, &fs);
        events_fire("client-session-changed", ep);
    }
}

/// Fire the event for a resized client, with the size before and after.
#[expect(unsafe_code)]
unsafe fn server_client_fire_resized(c: *mut client, old_sx: u32, old_sy: u32) {
    unsafe {
        let mut ep = event_payload_create();
        let mut fs = cmd_find_state::default();

        fs.store(
            cmd_find_state::from_client_id(Some(client_id_of(c)), cmd_find_flags::empty()),
            cmd_find_flags::empty(),
        );
        event_payload_set_target(&mut ep, &fs);
        event_payload_set_client_id(&mut ep, "client", client_id_of(c));
        if let Some(s) = fs.live_s() {
            event_payload_set_session_id(&mut ep, "session", s);
        }
        server_client_add_target(&mut ep, &fs);
        event_payload_set_uint(&mut ep, "width", (*c).tty.sx);
        event_payload_set_uint(&mut ep, "height", (*c).tty.sy);
        event_payload_set_uint(&mut ep, "old_width", old_sx);
        event_payload_set_uint(&mut ep, "old_height", old_sy);
        events_fire("client-resized", ep);
    }
}

/// Set client session.
#[expect(unsafe_code)]
pub unsafe fn server_client_set_session(c: *mut client, s: *mut session) {
    unsafe {
        let old = (*c).session_ptr();
        let new = (!s.is_null()).then(|| session_id_of(s));

        if new.is_some() && (*c).session.is_some() && (*c).session != new {
            client_save_last_session_id(client_id_of(c));
        } else if s.is_null() {
            client_clear_last_session_id(client_id_of(c));
        }
        client_store_session(client_id_of(c), new);
        (*c).flags |= client_flag::FOCUSED;

        if !old.is_null() && !(*old).curw_ptr().is_null() {
            window_update_focus((*(*old).curw_ptr()).window_ptr());
        }
        if !s.is_null() {
            (*(*(*s).curw_ptr()).window_ptr()).latest = Some(client_id_of(c));
            recalculate_sizes();
            window_update_focus((*(*s).curw_ptr()).window_ptr());
            session_update_activity_id(session_id_of(s), None);
            session_theme_changed(session_id_of(s));
            libc::gettimeofday(&raw mut (*s).last_attached_time, null_mut());
            (*(*s).curw_ptr()).flags &= !WINLINK_ALERTFLAGS;
            alerts_check_session(session_id_of(s));
            tty_update_client_offset(client_id_of(c));
            status_timer_start(client_id_of(c));
            server_client_fire_session_changed(c, old);
            server_redraw_client(c);
        }

        server_check_unattached();
        server_update_socket();
    }
}

/// Run `f` on a client of the table (live or closed) to change it. The scope lasts for `f` only:
/// `f` calls no server code. It gives none if the client is gone.
fn client_update<R>(id: ClientId, f: impl FnOnce(&mut client) -> R) -> Option<R> {
    with_state(|st| st.clients.with_mut_any(id, f))
}

/// Lost a client (adapter for the callers that hold a client pointer).
///
/// # Safety
/// `c` is a client in the table.
#[expect(unsafe_code)]
pub unsafe fn server_client_lost(c: *mut client) {
    // SAFETY: as the caller says.
    server_client_lost_id(unsafe { client_id_of(c) });
}

/// Lost a client. The steps are in the order of C; the descriptors are closed where C closes them.
#[expect(unsafe_code)]
pub fn server_client_lost_id(id: ClientId) {
    let c = client_ptr_any(id);
    if c.is_null() {
        return;
    }
    cfg_client_lost(id);
    client_update(id, |c| c.flags |= client_flag::DEAD);

    server_client_clear_overlay(id);
    status_prompt_clear_id(id);
    status_message_clear_id(id);

    file_lost_client(id, libc::EINTR);

    with_state(|s| s.clients.close(id));
    log_debug!("lost client {:p}", c);

    // The entry is closed, not freed: the client holds a reference to itself until the unref at
    // the end, so `c` is valid for all the calls below, and no scope is open.
    cmd_wait_for_client_lost(id);
    cmdq_next_in(Some(id));

    let flags_of = || with_client(id, |c| c.flags).unwrap_or(client_flag::empty());
    if flags_of().intersects(client_flag::ATTACHED) {
        // SAFETY: as above.
        unsafe { server_client_attached_lost(c) };
        events_fire_client("client-detached", id);
    }
    let named = with_client(id, |c| c.name.is_some()) == Some(true);
    if named && flags_of().intersects(client_flag::CONTROL | client_flag::TERMINAL) {
        events_fire_client("client-closed", id);
    }

    if flags_of().intersects(client_flag::CONTROL) {
        // SAFETY: as above.
        unsafe { control_stop(c) };
    }
    if flags_of().intersects(client_flag::TERMINAL) {
        // The tty stops and closes in a scope: it calls no server code.
        client_update(id, tty_free);
    }
    client_update(id, |c| {
        drop(c.ttyname.take());
        drop(c.term_name.take());
        drop(c.term_caps.take());
        drop(c.term_type.take());
    });

    // SAFETY: as above.
    unsafe {
        status_free(c);
    }
    input_cancel_requests(id);

    let keytable = client_update(id, |c| {
        drop(c.title.take());
        drop(c.path.take());
        drop(c.cwd.take());
        drop(c.exit_session.take());
        drop(c.exit_message.take());

        c.repeat_timer.del();
        c.click_timer.del();
        c.exit_timer.del();
        c.cycle_timer.del();
        c.keytable
    })
    .flatten();

    // The client holds a reference to its key table until this unref.
    if let Some(keytable) = keytable {
        key_tables_unref(keytable);
    }

    client_update(id, |c| c.message_timer.del());

    format_lost_client(id);
    client_update(id, |c| drop(c.environ.take()));

    if let Some(peer) = client_update(id, |c| c.peer).flatten() {
        proc_remove_peer(peer);
    }
    client_update(id, |c| c.peer = None);

    // The descriptors close here, the output one first, as in C.
    if let Some((out_fd, fd)) = client_update(id, |c| (c.out_fd.take(), c.fd.take())) {
        drop(out_fd);
        drop(fd);
    }
    // SAFETY: `c` is valid until the unref (see above).
    unsafe { server_client_unref(c) };

    server_add_accept(0); // may be more file descriptors now

    recalculate_sizes();
    server_check_unattached();
    // SAFETY: the function reads the tables and the socket path of the server, and the server
    // thread is the only one that runs.
    unsafe { server_update_socket() };
}

/// Remove reference from a client.
#[expect(unsafe_code)]
pub unsafe fn server_client_unref(c: *mut client) {
    unsafe {
        log_debug!("unref client {:p} ({} references)", c, (*c).references);

        (*c).references -= 1;
        if (*c).references == 0 {
            let arg = id_bits(ClientId((*c).id));
            event_once(-1, EV_TIMEOUT, Some(server_client_free), arg, null_mut());
        }
    }
}

/// A held ID of a client counts in the `references` field of the client: the table entry has no
/// count, and the free comes from `server_client_unref` at the last reference, as in C (adapter
/// for the code that keeps the count in the client).
#[expect(unsafe_code)]
impl Counted for ClientId {
    fn add_ref(self, _from: &'static str) {
        let c = client_ptr_any(self);
        if !c.is_null() {
            // SAFETY: the entry exists, so the client is valid until `server_client_free`.
            unsafe { (*c).references += 1 };
        }
    }

    fn remove_ref(self, _from: &'static str) {
        let c = client_ptr_any(self);
        if !c.is_null() {
            // SAFETY: the entry exists, so the client is valid until `server_client_free`.
            unsafe { server_client_unref(c) };
        }
    }
}

/// Free a dead client that has no references (`arg` is the [`id_bits`] of its ID). A client with a
/// reference again is freed when that reference goes. When the references go 0, 1, 0, the free is
/// scheduled twice: the second call finds no client and does nothing. C frees the queue on each
/// call, so it frees it twice, or stops on a queue that is not empty yet.
#[expect(unsafe_code)]
pub unsafe extern "C-unwind" fn server_client_free(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: ClientId = id_from_bits(arg);
    let Some(c) = with_state(|s| s.clients.get(id)) else {
        return;
    };
    let c = c.as_ptr();
    // SAFETY: the table holds `c` until the remove below, so it is valid here.
    unsafe {
        log_debug!("free client {:p} ({} references)", c, (*c).references);

        if (*c).references == 0 {
            drop((*c).redraw_scene.take());
            // The files hold a reference to the client, so none is left.
            drop(std::mem::take(&mut (*c).files));
            // The timers are deleted when they drop.
            drop((*c).message_string.take());
            drop(std::mem::take(&mut (*c).status.timer));
            drop(std::mem::take(&mut (*c).cycle_timer));
            drop(std::mem::take(&mut (*c).message_timer));
            cmdq_free(id);
            drop((*c).name.take());
            drop((*c).user.take());
            let removed = with_state(|s| s.clients.remove(id));
            debug_assert!(
                removed
                    .as_deref()
                    .is_some_and(|b| std::ptr::eq(b.as_ptr(), c))
            );
            // The box is the owner: this is the free of the client.
            drop(removed);
        }
    }
}

/// Execute command to replace a client.
pub fn server_client_exec(c: ClientId, cmd: &[u8]) {
    let session = with_client(c, client_session_id).flatten();
    let cmd = until_nul(cmd);
    if cmd.is_empty() {
        return;
    }

    let mut shell = session
        .and_then(|s| {
            options_read(&[OptionsOwner::Session(s)], |sets| {
                sets.first().map(|oo| oo.string("default-shell"))
            })
            .flatten()
        })
        .unwrap_or_else(|| options_global_s_string("default-shell"));
    if !checkshell_bytes(&shell) {
        shell = _PATH_BSHELL_STR.as_bytes().to_vec();
    }

    // The message is the command and the shell, each as a C string.
    let mut msg = cmd.to_vec();
    msg.push(b'\0');
    msg.extend_from_slice(&shell);
    msg.push(b'\0');
    client_send(c, msgtype::MSG_EXEC, &msg);
}

/// Is this point inside the area of an auto-hide scrollbar that reacts to the mouse?
#[expect(unsafe_code)]
unsafe fn server_client_in_scrollbar_area(wp: *mut window_pane, px: i64, py: i64) -> bool {
    unsafe {
        let w = (*wp).window_ptr();

        if !window_pane_scrollbar_overlay(wp) {
            return false;
        }
        let (yoff, psy) = (i64::from((*wp).yoff), i64::from((*wp).sy));
        if py < yoff || py >= yoff + psy {
            return false;
        }

        let psx = i64::from((*wp).sx);
        let mut total =
            i64::from((*wp).scrollbar_style.width) + i64::from((*wp).scrollbar_style.pad);
        if total == 0 || total > psx {
            total = psx;
        }

        let xoff = i64::from((*wp).xoff);
        let (start, end) = if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
            (xoff, xoff + total - 1)
        } else {
            let end = xoff + psx - 1;
            (end - total + 1, end)
        };
        px >= start && px <= end
    }
}

/// Show the auto-hide scrollbars the mouse is over, and start the timer of the others, when the
/// mouse moves.
#[expect(unsafe_code)]
unsafe fn server_client_update_scrollbar_hover(
    c: *mut client,
    type_: key_code_type,
    px: i64,
    py: i64,
) {
    unsafe {
        if type_ != key_code_type::KEYC_TYPE_MOUSEMOVE {
            return;
        }

        let w = (*(*(*c).session_ptr()).curw_ptr()).window_ptr();
        for wp in window_panes(w).map(NonNull::as_ptr) {
            if !window_pane_is_visible(wp) {
                continue;
            }
            if server_client_in_scrollbar_area(wp, px, py) {
                window_pane_scrollbar_show(wp, true);
            } else {
                window_pane_scrollbar_start_timer(wp);
            }
        }
    }
}

/// Work out where a position in the window is: pane, scrollbar, border or nowhere.
#[expect(unsafe_code)]
unsafe fn server_client_check_mouse_in_pane(
    wp: *mut window_pane,
    px: u32,
    py: u32,
    sl_mpos: &mut u32,
) -> key_code_mouse_location {
    use crate::key_code_mouse_location::*;
    unsafe {
        let w = (*wp).window_ptr();
        let sb_pos = (*w).sb_pos;
        let pane_status = window_pane_get_pane_status(wp);

        // Positions are signed (like the ints of C): a border can be at -1.
        let (xoff, yoff) = ((*wp).xoff as i64, (*wp).yoff as i64);
        let (psx, psy) = ((*wp).sx as i64, (*wp).sy as i64);
        let (px, py) = (px as i64, py as i64);
        let floating = window_pane_is_floating(wp);

        let sb_overlay = window_pane_scrollbar_overlay(wp);
        let (mut sb_w, sb_pad) = if window_pane_scrollbar_visible(wp) {
            (
                (*wp).scrollbar_style.width as i64,
                (*wp).scrollbar_style.pad as i64,
            )
        } else {
            (0, 0)
        };
        if sb_overlay && sb_w > psx {
            sb_w = psx;
        }

        let pane_status_line = if pane_status == pane_status::PANE_STATUS_TOP as i32 {
            yoff - 1
        } else if pane_status == pane_status::PANE_STATUS_BOTTOM as i32 {
            yoff + psy
        } else {
            -1 // not used
        };
        let mut bdr_left = xoff - 1;
        if !sb_overlay && sb_pos == PANE_SCROLLBARS_LEFT {
            bdr_left -= sb_pad + sb_w;
        }

        // An overlay scrollbar is inside the pane: the rest of the pane has no border.
        if sb_overlay && sb_w != 0 && py >= yoff && py < yoff + psy && px >= xoff && px < xoff + psx
        {
            let (sb_start, sb_end) = if sb_pos == PANE_SCROLLBARS_LEFT {
                (xoff, xoff + sb_w - 1)
            } else {
                let sb_end = xoff + psx - 1;
                (sb_end - sb_w + 1, sb_end)
            };
            if px >= sb_start && px <= sb_end {
                let slider_y = (*wp).sb_slider_y as i64;
                let sl_top = yoff + slider_y;
                let sl_bottom = yoff + slider_y + (*wp).sb_slider_h as i64 - 1;
                return if py < sl_top {
                    KEYC_MOUSE_LOCATION_SCROLLBAR_UP
                } else if py <= sl_bottom {
                    *sl_mpos = (py - slider_y - yoff) as u32;
                    KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER
                } else {
                    KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN
                };
            }
            return KEYC_MOUSE_LOCATION_PANE;
        }

        // Check if point is within the pane or scrollbar.
        if ((pane_status != pane_status::PANE_STATUS_OFF as i32
            && py != pane_status_line
            && py != yoff + psy)
            || (yoff == 0 && py < psy)
            || (py >= yoff && py < yoff + psy))
            && ((sb_pos == PANE_SCROLLBARS_RIGHT && px < xoff + psx + sb_pad + sb_w)
                || (sb_pos == PANE_SCROLLBARS_LEFT && px < xoff + psx - sb_pad - sb_w))
        {
            // Check if in the scrollbar.
            if (sb_pos == PANE_SCROLLBARS_RIGHT
                && (px >= xoff + psx + sb_pad && px < xoff + psx + sb_pad + sb_w))
                || (sb_pos == PANE_SCROLLBARS_LEFT
                    && (px >= xoff - sb_pad - sb_w && px < xoff - sb_pad))
            {
                // Check where inside the scrollbar.
                let slider_y = (*wp).sb_slider_y as i64;
                let sl_top = yoff + slider_y;
                let sl_bottom = yoff + slider_y + (*wp).sb_slider_h as i64 - 1;
                if py < sl_top {
                    KEYC_MOUSE_LOCATION_SCROLLBAR_UP
                } else if py >= sl_top && py <= sl_bottom {
                    *sl_mpos = (py - slider_y - yoff) as u32;
                    KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER
                } else {
                    // py > sl_bottom
                    KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN
                }
            } else if floating
                && window_pane_get_pane_lines(wp) != pane_lines::PANE_LINES_NONE
                && (px == bdr_left || py == yoff - 1 || py == yoff + psy)
            {
                // Floating pane left, bottom or top border.
                KEYC_MOUSE_LOCATION_BORDER
            } else {
                // Must be inside the pane.
                KEYC_MOUSE_LOCATION_PANE
            }
        } else {
            // Try the pane borders.
            let border = window_panes(w).any(|fwp| {
                let fwp = fwp.as_ptr();
                if !window_pane_is_visible(fwp) {
                    return false;
                }
                if window_pane_is_floating(fwp)
                    && window_pane_get_pane_lines(fwp) == pane_lines::PANE_LINES_NONE
                {
                    return false;
                }
                let (fxoff, fyoff) = ((*fwp).xoff as i64, (*fwp).yoff as i64);
                let (fsx, fsy) = ((*fwp).sx as i64, (*fwp).sy as i64);
                // The borders are outside the scrollbar of that pane.
                let (sb_w, sb_pad) = if window_pane_scrollbar_reserve(fwp) {
                    (
                        (*fwp).scrollbar_style.width as i64,
                        (*fwp).scrollbar_style.pad as i64,
                    )
                } else {
                    (0, 0)
                };
                let bdr_top = fyoff - 1;
                let bdr_bottom = fyoff + fsy;
                let mut bdr_left = fxoff - 1;
                let bdr_right = if sb_pos == PANE_SCROLLBARS_LEFT {
                    bdr_left -= sb_pad + sb_w;
                    fxoff + fsx
                } else {
                    // PANE_SCROLLBARS_RIGHT or none.
                    fxoff + fsx + sb_pad + sb_w
                };
                // C 3.7 (9aa9a92f72) checks the top border only for a floating pane here, which
                // would make the top border of a tiled pane with a status line "nowhere"; 3.8
                // checks it for all panes.
                (py >= fyoff - 1
                    && py <= fyoff + fsy
                    && (px == bdr_right
                        // Floating pane, check left border.
                        || (floating && px == bdr_left)))
                    || (px >= bdr_left && px <= fxoff + fsx && (py == bdr_bottom || py == bdr_top))
            });
            if border {
                KEYC_MOUSE_LOCATION_BORDER
            } else {
                KEYC_MOUSE_LOCATION_NOWHERE
            }
        }
    }
}

/// What the type of a mouse event depends on in the client: its click flags and the state of the
/// drag that it has in its terminal.
#[derive(Clone, Copy)]
struct MouseState {
    flags: client_flag,
    drag_flag: i32,
    drag_status: i32,
    drag_x: u32,
    drag_y: u32,
}

/// The type of a mouse event, the position and the button that its key uses, and what the client
/// has to do about the event.
#[derive(Clone, Copy)]
struct MouseStep {
    type_: key_code_type,
    x: u32,
    y: u32,
    b: u32,
    ignore: i32,
    /// The flags of the client after the event (the click flags change).
    flags: client_flag,
    /// The timer of the click is to be deleted.
    delete_click_timer: bool,
    /// A drag starts: it does not come from the status line (yet).
    clear_drag_status: bool,
}

/// Work out what a mouse event is (as `server_client_check_mouse` does at its start), with no
/// effect on the client. None for a drag that did not move: it is not a key.
fn mouse_step(m: &mouse_event, key: key_code, state: &MouseState) -> Option<MouseStep> {
    let mut step = MouseStep {
        type_: key_code_type::KEYC_TYPE_NOTYPE,
        x: 0,
        y: 0,
        b: 0,
        ignore: 0,
        flags: state.flags,
        delete_click_timer: false,
        clear_drag_status: false,
    };
    let (x, y) = (m.x, m.y);

    if key == keyc::KEYC_DOUBLECLICK as u64 {
        step.type_ = key_code_type::KEYC_TYPE_DOUBLECLICK;
        (step.x, step.y, step.b, step.ignore) = (x, y, m.b, 1);
        log_debug!("double-click at {},{}", step.x, step.y);
    } else if (m.sgr_type != b' ' as u32 && MOUSE_DRAG(m.sgr_b) && MOUSE_RELEASE(m.sgr_b))
        || (m.sgr_type == b' ' as u32
            && MOUSE_DRAG(m.b)
            && MOUSE_RELEASE(m.b)
            && MOUSE_RELEASE(m.lb))
    {
        step.type_ = key_code_type::KEYC_TYPE_MOUSEMOVE;
        (step.x, step.y, step.b) = (x, y, 0);
        log_debug!("move at {},{}", step.x, step.y);
    } else if MOUSE_DRAG(m.b) {
        step.type_ = key_code_type::KEYC_TYPE_MOUSEDRAG;
        if state.drag_flag != 0 {
            (step.x, step.y, step.b) = (x, y, m.b);
            if x == m.lx && y == m.ly {
                return None;
            }
            if state.drag_status != 0 {
                (step.x, step.y) = (state.drag_x, state.drag_y);
            }
            log_debug!("drag update at {},{}", step.x, step.y);
        } else {
            (step.x, step.y, step.b) = (m.lx, m.ly, m.lb);
            step.clear_drag_status = true;
            log_debug!("drag start at {},{}", step.x, step.y);
        }
    } else if MOUSE_WHEEL(m.b) {
        step.type_ = if (m.b & MOUSE_MASK_BUTTONS) == MOUSE_WHEEL_UP {
            key_code_type::KEYC_TYPE_WHEELUP
        } else {
            key_code_type::KEYC_TYPE_WHEELDOWN
        };
        (step.x, step.y, step.b) = (x, y, m.b);
        log_debug!("wheel at {},{}", step.x, step.y);
    } else if MOUSE_RELEASE(m.b) {
        step.type_ = key_code_type::KEYC_TYPE_MOUSEUP;
        (step.x, step.y, step.b) = (x, y, m.lb);
        if m.sgr_type == b'm' as u32 {
            step.b = m.sgr_b;
        }
        log_debug!("up at {},{}", step.x, step.y);
    } else if step.flags.intersects(client_flag::DOUBLECLICK) {
        step.delete_click_timer = true;
        step.flags &= !client_flag::DOUBLECLICK;
        step.type_ = key_code_type::KEYC_TYPE_SECONDCLICK;
        (step.x, step.y, step.b) = (x, y, m.b);
        log_debug!("second-click at {},{}", step.x, step.y);
        step.flags |= client_flag::TRIPLECLICK;
    } else if step.flags.intersects(client_flag::TRIPLECLICK) {
        step.delete_click_timer = true;
        step.flags &= !client_flag::TRIPLECLICK;
        step.type_ = key_code_type::KEYC_TYPE_TRIPLECLICK;
        (step.x, step.y, step.b) = (x, y, m.b);
        log_debug!("triple-click at {},{}", step.x, step.y);
    } else {
        // DOWN is the only remaining event type.
        step.type_ = key_code_type::KEYC_TYPE_MOUSEDOWN;
        (step.x, step.y, step.b) = (x, y, m.b);
        log_debug!("down at {},{}", step.x, step.y);
        step.flags |= client_flag::DOUBLECLICK;
    }
    Some(step)
}

/// Does an event that continues a click sequence (a second or a third click) start the sequence
/// again? It does if its button, its place or its pane is not the one of the click before.
/// `event` and `last` are (button, place, pane).
fn click_sequence_resets(
    type_: key_code_type,
    event: (u32, i32, i32),
    last: (u32, i32, i32),
) -> bool {
    type_ != key_code_type::KEYC_TYPE_MOUSEDOWN && event != last
}

/// The number of the button in a mouse key. A move has no button: its `b` is 0, which is
/// `MOUSE_BUTTON_1`, and the keys of the moves have button 0.
fn mouse_key_button(type_: key_code_type, b: u32) -> u32 {
    if type_ == key_code_type::KEYC_TYPE_MOUSEMOVE {
        return 0;
    }
    match MOUSE_BUTTONS(b) {
        crate::MOUSE_BUTTON_1 => 1,
        crate::MOUSE_BUTTON_2 => 2,
        crate::MOUSE_BUTTON_3 => 3,
        crate::MOUSE_BUTTON_6 => 6,
        crate::MOUSE_BUTTON_7 => 7,
        crate::MOUSE_BUTTON_8 => 8,
        crate::MOUSE_BUTTON_9 => 9,
        crate::MOUSE_BUTTON_10 => 10,
        crate::MOUSE_BUTTON_11 => 11,
        _ => 0,
    }
}

/// The modifier bits that a mouse key gets from the button bits of its event.
fn mouse_key_modifiers(b: u32) -> key_code {
    let mut key = 0;
    if b & MOUSE_MASK_META != 0 {
        key |= KEYC_META;
    }
    if b & MOUSE_MASK_CTRL != 0 {
        key |= KEYC_CTRL;
    }
    if b & MOUSE_MASK_SHIFT != 0 {
        key |= KEYC_SHIFT;
    }
    key
}

/// Check for mouse keys.
#[expect(unsafe_code)]
pub unsafe fn server_client_check_mouse(c: *mut client, event: *mut key_event) -> key_code {
    unsafe {
        let m = &raw mut (*event).m;
        let s = (*c).session_ptr();
        let w = (*(*s).curw_ptr()).window_ptr();
        let fs: *mut session;

        let fwl: *mut winlink;
        let mut wp: *mut window_pane = null_mut();
        let fwp: *mut window_pane;

        // u_int sx, sy, px, py;
        let mut px: u32 = 0;
        let mut py: u32 = 0;
        // Are px and py the position of the event in the window? (C reads them unset after a
        // status line event.)
        let mut have_pos = false;
        let mut sl_mpos: u32 = 0;
        let mut lwp: *mut window_pane = null_mut();

        let mut key: key_code;
        let mut tv: libc::timeval = zeroed();

        let mut loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_NOWHERE;

        log_debug!(
            "{} mouse 0x{:02x} at {},{} (last {},{}) ({})",
            _b(client_name_of(&(*c).name)),
            (*m).b,
            (*m).x,
            (*m).y,
            (*m).lx,
            (*m).ly,
            (*c).tty.mouse_drag_flag
        );

        // Find last pane, if any.
        if (*c).tty.mouse_last_pane != -1 {
            lwp = window_pane_find_by_id((*c).tty.mouse_last_pane as u32);
            if !lwp.is_null() {
                log_debug!(
                    "{} mouse last pane %%{}",
                    _b(client_name_of(&(*c).name)),
                    (*lwp).id
                );
            }
        }

        // What type of event is this?
        let state = MouseState {
            flags: (*c).flags,
            drag_flag: (*c).tty.mouse_drag_flag,
            drag_status: (*c).tty.mouse_drag_status,
            drag_x: (*c).tty.mouse_drag_x,
            drag_y: (*c).tty.mouse_drag_y,
        };
        let Some(step) = mouse_step(&*m, (*event).key, &state) else {
            return KEYC_UNKNOWN;
        };
        (*c).flags = step.flags;
        if step.clear_drag_status {
            (*c).tty.mouse_drag_status = 0;
        }
        if step.delete_click_timer {
            (*c).click_timer.del();
        }
        let MouseStep {
            mut type_,
            x,
            y,
            b,
            ignore,
            ..
        } = step;

        // Save the session.
        (*m).s = (*s).id as i32;
        (*m).w = -1;
        (*m).wp = -1;
        (*m).ignore = ignore;

        // Is this on the status line?
        (*m).statusat = status_at_line(c);
        (*m).statuslines = status_line_size(c);
        (*m).sidebar = sidebar_width(&*c);
        if (*m).statusat != -1
            && y >= (*m).statusat as u32
            && y < (*m).statusat as u32 + (*m).statuslines
        {
            if type_ == key_code_type::KEYC_TYPE_MOUSEDRAG && (*c).tty.mouse_drag_flag == 0 {
                (*c).tty.mouse_drag_status = 1;
            }
            if let Some(sr) = status_get_range(client_id_of(c), x, y - (*m).statusat as u32) {
                match sr.type_ {
                    style_range_type::STYLE_RANGE_NONE => return KEYC_UNKNOWN,
                    style_range_type::STYLE_RANGE_LEFT => {
                        log_debug!("mouse range: left");
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS_LEFT;
                    }
                    style_range_type::STYLE_RANGE_RIGHT => {
                        log_debug!("mouse range: right");
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS_RIGHT;
                    }
                    style_range_type::STYLE_RANGE_PANE => {
                        fwp = window_pane_find_by_id(sr.argument);
                        if fwp.is_null() {
                            return KEYC_UNKNOWN;
                        }
                        (*m).wp = sr.argument as i32;

                        log_debug!("mouse range: pane %%{}", (*m).wp);
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                    }
                    style_range_type::STYLE_RANGE_WINDOW => {
                        fwl = winlink_find_by_index(&raw mut (*s).windows, sr.argument as i32);
                        if fwl.is_null() {
                            return KEYC_UNKNOWN;
                        }
                        (*m).w = (*(*fwl).window_ptr()).id as i32;

                        log_debug!("mouse range: window @{}", (*m).w);
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                    }
                    style_range_type::STYLE_RANGE_SESSION => {
                        fs = transmute_ptr(session_find_by_id(sr.argument));
                        if fs.is_null() {
                            return KEYC_UNKNOWN;
                        }
                        (*m).s = sr.argument as i32;

                        log_debug!("mouse range: session ${}", (*m).s);
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                    }
                    style_range_type::STYLE_RANGE_USER => {
                        log_debug!("mouse range: user");
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                    }
                    style_range_type::STYLE_RANGE_CONTROL => {
                        let n = sr.argument; // parsing keeps this < 10
                        log_debug!("mouse range: control {}", n);
                        loc = keyc_mouse_location_control(n);
                    }
                }
            } else {
                loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS_DEFAULT;
            }
        }

        // Not on status line. Adjust position and check for border, pane, or
        // scrollbar.
        if loc == key_code_mouse_location::KEYC_MOUSE_LOCATION_NOWHERE {
            if (*c).tty.mouse_scrolling_flag != 0 {
                if !lwp.is_null() {
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER;
                    (*m).wp = (*lwp).id as i32;
                    (*m).w = (*(*lwp).window_ptr()).id as i32;
                }
            } else {
                if (*m).statusat == 0 && y >= (*m).statuslines {
                    py = y - (*m).statuslines;
                } else if (*m).statusat > 0 && y >= (*m).statusat as u32 {
                    py = (*m).statusat as u32 - 1;
                } else {
                    py = y;
                }

                // The window area starts after the sidebar. An event in the sidebar columns
                // belongs to the sidebar and is not a key: it can click an entry or scroll.
                // (A drag that is going on goes on in the window, at its left edge.)
                if x < (*m).sidebar
                    && (*c).tty.mouse_drag_flag == 0
                    && !((*m).statusat > 0 && y >= (*m).statusat as u32)
                {
                    // No click sequence starts in the sidebar.
                    (*c).flags &= !(client_flag::DOUBLECLICK | client_flag::TRIPLECLICK);
                    server_client_update_scrollbar_hover(c, type_, -1, -1);
                    agent_sidebar_mouse(client_id_of(c), type_, b, py);
                    return KEYC_UNKNOWN;
                }
                px = x.saturating_sub((*m).sidebar);

                let (_, ox, oy, sx, sy) = tty_window_offset(&(*c).tty);
                ((*m).ox, (*m).oy) = (ox, oy);
                log_debug!(
                    "mouse window @{} at {},{} ({}x{})",
                    (*(*(*s).curw_ptr()).window_ptr()).id,
                    (*m).ox,
                    (*m).oy,
                    sx,
                    sy
                );
                if px > sx || py > sy {
                    server_client_update_scrollbar_hover(c, type_, -1, -1);
                    return KEYC_UNKNOWN;
                }
                px += (*m).ox;
                py += (*m).oy;
                let mut modal_drag = false;
                if !(*w).modal_ptr().is_null() && !window_pane_contains((*w).modal_ptr(), px, py) {
                    if lwp == (*w).modal_ptr()
                        && (*c).tty.mouse_drag_flag != 0
                        && matches!(
                            type_,
                            key_code_type::KEYC_TYPE_MOUSEDRAG | key_code_type::KEYC_TYPE_MOUSEUP
                        )
                    {
                        modal_drag = true;
                        wp = lwp;
                        loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE;
                        (*m).wp = (*wp).id as i32;
                        (*m).w = (*(*wp).window_ptr()).id as i32;
                    } else {
                        server_client_update_scrollbar_hover(c, type_, -1, -1);
                        (*c).tty.mouse_drag_update = MouseDragUpdate::Off;
                        (*c).tty.mouse_drag_release = MouseDragRelease::Off;
                        (*c).tty.mouse_drag_flag = 0;
                        (*c).tty.mouse_scrolling_flag = 0;
                        (*c).tty.mouse_slider_mpos = -1;
                        (*c).tty.mouse_last_pane = -1;
                        if (*(*w).modal_ptr())
                            .flags
                            .intersects(window_pane_flags::PANE_CLOSEONCLICK)
                            && matches!(
                                type_,
                                key_code_type::KEYC_TYPE_MOUSEDOWN
                                    | key_code_type::KEYC_TYPE_SECONDCLICK
                                    | key_code_type::KEYC_TYPE_TRIPLECLICK
                            )
                        {
                            server_kill_pane((*w).modal_ptr());
                        }
                        return KEYC_UNKNOWN;
                    }
                }
                server_client_update_scrollbar_hover(c, type_, i64::from(px), i64::from(py));

                have_pos = true;

                if modal_drag {
                    // Keep the drag with the modal pane.
                } else if type_ == key_code_type::KEYC_TYPE_MOUSEDRAG && !lwp.is_null() {
                    // Use pane from last mouse event.
                    wp = lwp;
                } else {
                    // Try inside the pane.
                    wp = window_get_active_at((*(*s).curw_ptr()).window_ptr(), px, py);
                }
                if wp.is_null() {
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_EMPTY;
                    (*m).w = (*(*(*s).curw_ptr()).window_ptr()).id as i32;
                    log_debug!("mouse {},{} on empty area", x, y);
                } else {
                    if !modal_drag {
                        loc = server_client_check_mouse_in_pane(wp, px, py, &mut sl_mpos);
                    }

                    if loc == key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE {
                        log_debug!("mouse {},{} on pane %%{}", x, y, (*wp).id);
                    } else if loc == key_code_mouse_location::KEYC_MOUSE_LOCATION_BORDER {
                        if let Some(sr) = window_pane_status_get_range(wp, px, py) {
                            loc = keyc_mouse_location_control(sr.argument);
                        }
                        log_debug!("mouse on pane %%{} border", (*wp).id);
                    } else if matches!(
                        loc,
                        key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_UP
                            | key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER
                            | key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN
                    ) {
                        log_debug!("mouse on pane %%{} scrollbar", (*wp).id);
                    }
                    (*m).wp = (*wp).id as i32;
                    (*m).w = (*(*wp).window_ptr()).id as i32;
                }
            }
        } else {
            server_client_update_scrollbar_hover(c, type_, -1, -1);
        }

        // Reset click type or add a click timer if needed.
        if matches!(
            type_,
            key_code_type::KEYC_TYPE_MOUSEDOWN
                | key_code_type::KEYC_TYPE_SECONDCLICK
                | key_code_type::KEYC_TYPE_TRIPLECLICK
        ) {
            if click_sequence_resets(
                type_,
                ((*m).b, loc as i32, (*m).wp),
                ((*c).click_button, (*c).click_loc, (*c).click_wp),
            ) {
                type_ = key_code_type::KEYC_TYPE_MOUSEDOWN;
                log_debug!("click sequence reset at {},{}", x, y);
                (*c).flags &= !client_flag::TRIPLECLICK;
                (*c).flags |= client_flag::DOUBLECLICK;
            }

            if type_ != key_code_type::KEYC_TYPE_TRIPLECLICK && KEYC_CLICK_TIMEOUT != 0 {
                memcpy__(&raw mut (*c).click_event, m);
                (*c).click_button = (*m).b;
                (*c).click_loc = loc as i32;
                (*c).click_wp = (*m).wp;

                log_debug!("click timer started");
                tv.tv_sec = KEYC_CLICK_TIMEOUT as i64 / 1000;
                tv.tv_usec = ((KEYC_CLICK_TIMEOUT % 1000) * 1000) as libc::suseconds_t;
                (*c).click_timer.del();
                (*c).click_timer.add(Some(&tv));
            }
        }

        key = KEYC_UNKNOWN;

        // Stop dragging if needed.
        if !matches!(
            type_,
            key_code_type::KEYC_TYPE_MOUSEDRAG
                | key_code_type::KEYC_TYPE_WHEELUP
                | key_code_type::KEYC_TYPE_WHEELDOWN
                | key_code_type::KEYC_TYPE_DOUBLECLICK
                | key_code_type::KEYC_TYPE_TRIPLECLICK
        ) && (*c).tty.mouse_drag_flag != 0
        {
            // The event is copied: the release keeps no reference to it.
            let ev = *m;
            (*c).tty.mouse_drag_release.run(client_id_of(c), &ev);

            (*c).tty.mouse_drag_update = MouseDragUpdate::Off;
            (*c).tty.mouse_drag_release = MouseDragRelease::Off;
            (*c).tty.mouse_scrolling_flag = 0;

            // End a mouse drag by passing a MouseDragEnd key corresponding
            // to the button that started the drag.
            type_ = key_code_type::KEYC_TYPE_MOUSEDRAGEND;
            (*c).tty.mouse_drag_flag = 0;
            (*c).tty.mouse_slider_mpos = -1;
            (*c).tty.mouse_last_pane = -1;
        }

        // Convert to a key binding.
        if type_ == key_code_type::KEYC_TYPE_MOUSEMOVE
            && loc == key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE
        {
            key = KEYC_MOUSEMOVE_PANE;
            if !wp.is_null()
                && wp != (*w).active_ptr()
                && (*s).options_ref().number("focus-follows-mouse") != 0
            {
                window_redraw_active_switch(w, wp);
                window_set_active_pane(w, wp, 1);
                server_redraw_window_borders(w);
                server_status_window(w);
            }
        }
        if type_ == key_code_type::KEYC_TYPE_MOUSEDRAG {
            if (*c).tty.mouse_drag_update != MouseDragUpdate::Off {
                key = keyc::KEYC_DRAGGING as u64;
            }

            // Begin a drag by setting the flag to a non-zero value that
            // corresponds to the mouse button in use. If starting to drag
            // the scrollbar, store the relative position in the slider
            // where the user grabbed. (px and py are 0 after an event on the status line, where
            // C reads them unset.)
            if (*c).tty.mouse_drag_flag == 0 {
                if (*c).tty.mouse_drag_status != 0 {
                    (*c).tty.mouse_drag_x = x;
                    (*c).tty.mouse_drag_y = y;
                } else {
                    (*c).tty.mouse_drag_x = px;
                    (*c).tty.mouse_drag_y = py;
                }
            }
            (*c).tty.mouse_drag_flag = MOUSE_BUTTONS(b) as i32 + 1;

            // Change the pane if the drag did not start on status line. (C does not check for a
            // missing pane or for an event on the status line, where px and py are not set.)
            if (*c).tty.mouse_drag_status == 0 && lwp.is_null() && have_pos {
                let first_wp = window_get_active_at(w, px, py);
                if !first_wp.is_null() {
                    (*c).tty.mouse_last_pane = (*first_wp).id as i32;
                }
            }
            if (*c).tty.mouse_scrolling_flag == 0
                && loc == key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER
            {
                (*c).tty.mouse_scrolling_flag = 1;
                if (*m).statusat == 0 {
                    (*c).tty.mouse_slider_mpos = sl_mpos as i32 + (*m).statuslines as i32;
                } else {
                    (*c).tty.mouse_slider_mpos = sl_mpos as i32;
                }
            }
        }

        if key == KEYC_UNKNOWN {
            key = KEYC_MAKE_MOUSE_KEY(type_, mouse_key_button(type_, b), loc);
        }

        // Apply modifiers if any.
        key |= mouse_key_modifiers(b);

        if log_get_level() != 0 {
            log_debug!("mouse key is {}", _b(&key_string_lookup_key(key, 1)));
        }

        key
    }
}

/// Is this a bracket paste key?
fn server_client_is_bracket_paste(c: ClientId, key: key_code) -> bool {
    if (key & KEYC_MASK_KEY) == keyc::KEYC_PASTE_START as u64 {
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                c.flags |= client_flag::BRACKETPASTING;
                c.paste_time = current_time();
            })
        });
        log_debug!("{}: bracket paste on", _b(&client_name_bytes(c)));
        return false;
    }

    if (key & KEYC_MASK_KEY) == keyc::KEYC_PASTE_END as u64 {
        with_state(|st| {
            st.clients
                .with_mut_any(c, |c| c.flags &= !client_flag::BRACKETPASTING)
        });
        log_debug!("{}: bracket paste off", _b(&client_name_bytes(c)));
        return false;
    }

    with_client(c, |c| c.flags.intersects(client_flag::BRACKETPASTING)).unwrap_or(false)
}

/// Is the gap between two events (the activity time and the one before it) shorter than `t`
/// milliseconds? C takes the seconds and the microseconds of the difference.
fn server_client_is_fast(activity: timeval, last: timeval, t: i32) -> bool {
    let mut sec = activity.tv_sec - last.tv_sec;
    let mut usec = activity.tv_usec - last.tv_usec;
    if usec < 0 {
        sec -= 1;
        usec += 1000000;
    }
    sec == 0 && usec < t as libc::suseconds_t * 1000
}

/// Is this fast enough to probably be a paste?
fn server_client_is_assume_paste(c: ClientId) -> bool {
    let Some((flags, session, activity, last, bracketed_paste)) = with_client(c, |c| {
        (
            c.flags,
            client_session_id(c),
            c.activity_time,
            c.last_activity_time,
            c.tty
                .term
                .as_deref()
                .is_some_and(|term| term.has(tty_code_code::TTYC_ENBP)),
        )
    }) else {
        return false;
    };

    if flags.intersects(client_flag::BRACKETPASTING) {
        return false;
    }
    let t = session
        .and_then(|s| {
            options_read(&[OptionsOwner::Session(s)], |sets| {
                sets.first().map(|oo| oo.number("assume-paste-time") as i32)
            })
            .flatten()
        })
        .unwrap_or(0);
    if t == 0 {
        return false;
    }
    if bracketed_paste {
        return false;
    }

    if server_client_is_fast(activity, last, t) {
        if flags.intersects(client_flag::ASSUMEPASTING) {
            return true;
        }
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                c.flags |= client_flag::ASSUMEPASTING;
                c.paste_time = current_time();
            })
        });
        log_debug!("{}: assume paste on", _b(&client_name_bytes(c)));
        return false;
    }
    if flags.intersects(client_flag::ASSUMEPASTING) {
        with_state(|st| {
            st.clients
                .with_mut_any(c, |c| c.flags &= !client_flag::ASSUMEPASTING)
        });
        log_debug!("{}: assume paste off", _b(&client_name_bytes(c)));
    }

    false
}

/// Get repeat time.
fn server_client_repeat_time(c: ClientId, bd: &key_binding) -> u32 {
    if bd.flags & KEY_BINDING_REPEAT == 0 {
        return 0;
    }
    let Some((session, repeating, last_key)) = with_client(c, |c| {
        (
            client_session_id(c),
            c.flags.intersects(client_flag::REPEAT),
            c.last_key,
        )
    }) else {
        return 0;
    };
    let Some((mut repeat, initial)) = session.and_then(|s| {
        options_read(&[OptionsOwner::Session(s)], |sets| {
            sets.first().map(|oo| {
                (
                    oo.number("repeat-time") as u32,
                    oo.number("initial-repeat-time") as u32,
                )
            })
        })
        .flatten()
    }) else {
        return 0;
    };

    if repeat == 0 {
        return 0;
    }
    if (!repeating || bd.key != last_key) && initial != 0 {
        repeat = initial;
    }
    repeat
}

/// Has the latest client changed?
fn server_client_update_latest(c: ClientId) {
    let Some(w) = client_window(c) else {
        return;
    };

    let latest = (!client_ptr_any(c).is_null()).then_some(c);
    let changed = with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            let changed = w.latest != latest;
            w.latest = latest;
            changed
        })
    });
    if changed != Some(true) {
        return;
    }

    let size = options_read(&[OptionsOwner::Window(w)], |sets| {
        sets.first().map(|oo| oo.number("window-size") as i32)
    })
    .flatten();
    if size.map(window_size_option::try_from) == Some(Ok(window_size_option::WINDOW_SIZE_LATEST)) {
        recalculate_size(w, false);
    }

    events_fire_client("client-active", c);
}

/// Handle data key input from client. This owns and can modify the key event it is given and is responsible for freeing it.
/// Handle a key press which closes a dead pane.
fn server_client_handle_dead_key(wp: Option<PaneId>, key: key_code) -> bool {
    let Some(wp) = wp else {
        return false;
    };
    let exited = with_state(|st| {
        st.panes
            .with(wp, |p| p.flags.intersects(window_pane_flags::PANE_EXITED))
    });
    if exited != Some(true) || KEYC_IS_MOUSE(key) || KEYC_IS_PASTE(key) {
        return false;
    }
    let remain_on_exit = options_read(&[OptionsOwner::Pane(wp)], |sets| {
        sets.first().map(|oo| oo.number("remain-on-exit"))
    })
    .flatten();
    if remain_on_exit != Some(3) && remain_on_exit != Some(4) {
        return false;
    }
    options_write(OptionsOwner::Pane(wp), |oo| {
        oo.set_number("remain-on-exit", 0)
    });
    server_destroy_pane_id(wp, false);
    true
}

/// The callback of the queue item of a key: it handles the key. The callback of the queue owns the
/// event (it is freed after the call, or with the item if the item is removed before).
///
/// # Safety
/// `item_id` is the item of the callback.
#[expect(unsafe_code)]
unsafe fn server_client_key_callback(item_id: CmdqItemId, owned: &mut key_event) -> cmd_retval {
    // The raw pointer is for the body, which reads and writes the event and gives it to
    // `server_client_check_mouse`.
    let event: *mut key_event = owned;
    unsafe {
        let item = cmdq_item_exists(item_id).then_some(item_id);
        // The client of a key from send-keys -K is not the client of the queue.
        let ec = (*event).client;
        let c = match ec {
            Some(ec) => client_ptr_any(ec),
            None => cmdq_get_client_id(item_id).map_or(null_mut(), client_ptr_any),
        };
        let cid = client_id_of(c);
        let mut key = (*event).key;
        let m = &raw mut (*event).m;
        let s = (*c).session_ptr();

        let mut tv: libc::timeval = zeroed();
        let mut bd: *mut key_binding;
        let mut table: KeyTableId;
        let mut first: KeyTableId;
        let mut fs = cmd_find_state::default();
        let wl: *mut winlink;
        let wp: *mut window_pane;

        let repeat: u32;
        let mut flags: client_flag;
        let mut prefix_delay: u64;
        let mut key0: key_code;
        let mut prefix: key_code;
        let mut prefix2: key_code;

        'out: {
            'paste_key: {
                'forward_key: {
                    // Check the client is good to accept input.
                    if s.is_null() || (*c).flags.intersects(CLIENT_UNATTACHEDFLAGS) {
                        break 'out;
                    }
                    wl = (*s).curw_ptr();

                    // Update the activity timer.
                    (*c).last_activity_time = (*c).activity_time;
                    if libc::gettimeofday(&raw mut (*c).activity_time, null_mut()) != 0 {
                        fatal("gettimeofday failed");
                    }
                    session_update_activity_id(session_id_of(s), Some((*c).activity_time));

                    // Check for mouse keys.
                    (*m).valid = false;
                    if key == keyc::KEYC_MOUSE as u64 || key == keyc::KEYC_DOUBLECLICK as u64 {
                        if (*c).flags.intersects(client_flag::READONLY) {
                            break 'out;
                        }
                        key = server_client_check_mouse(c, event);
                        if key == KEYC_UNKNOWN {
                            break 'out;
                        }

                        (*m).valid = true;
                        (*m).key = key;

                        // Mouse drag is in progress, so fire the callback (now that
                        // the mouse event is valid).
                        if (key & KEYC_MASK_KEY) == keyc::KEYC_DRAGGING as u64 {
                            // The key is KEYC_DRAGGING only when an update is set. The event is
                            // copied: the update keeps no reference to it.
                            let ev = *m;
                            (*c).tty.mouse_drag_update.run(client_id_of(c), &ev);
                            break 'out;
                        }
                        (*event).key = key;
                    }

                    // Find affected pane.
                    if !KEYC_IS_MOUSE(key)
                        || fs.store(
                            cmd_find_state::from_mouse(&*m, cmd_find_flags::empty()),
                            cmd_find_flags::empty(),
                        ) != 0
                    {
                        fs.store(
                            cmd_find_state::from_client_id(
                                Some(client_id_of(c)),
                                cmd_find_flags::empty(),
                            ),
                            cmd_find_flags::empty(),
                        );
                    }
                    wp = fs.wp.map_or(null_mut(), pane_ptr_any);

                    // Forward mouse keys if disabled.
                    if KEYC_IS_MOUSE(key) && (*s).options_ref().number("mouse") == 0 {
                        break 'forward_key;
                    }

                    // Forward if bracket pasting.
                    if server_client_is_bracket_paste(client_id_of(c), key) {
                        break 'paste_key;
                    }

                    // Treat everything as a regular key when pasting is detected.
                    if !KEYC_IS_MOUSE(key)
                        && key != keyc::KEYC_FOCUS_IN as u64
                        && key != keyc::KEYC_FOCUS_OUT as u64
                        && (!key & KEYC_SENT) != 0
                        && server_client_is_assume_paste(client_id_of(c))
                    {
                        break 'paste_key;
                    }

                    // Forward keys directly if this pane is capturing all keys.
                    if !wp.is_null()
                        && (*wp)
                            .flags
                            .intersects(window_pane_flags::PANE_CAPTUREALLKEYS)
                        && !(*wp).flags.intersects(window_pane_flags::PANE_EXITED)
                        && !KEYC_IS_MOUSE(key)
                        && window_pane_mode_first(wp).is_null()
                    {
                        break 'forward_key;
                    }

                    // Focus events are not keys and cannot be bound.
                    if key == keyc::KEYC_FOCUS_IN as u64 || key == keyc::KEYC_FOCUS_OUT as u64 {
                        break 'forward_key;
                    }

                    // A sidebar with the focus takes its keys (not in server_client_handle_key0:
                    // that runs when the key is read, before the prefix changes the key table).
                    if agent_sidebar_key(cid, key) {
                        break 'out;
                    }

                    // Work out the current key table. If the pane is in a mode, use
                    // the mode table instead of the default key table.
                    table = if server_client_is_default_key_table(cid, client_key_table(cid))
                        && !wp.is_null()
                        && let Some(wme) = NonNull::new(window_pane_mode_first(wp))
                        && let Some(name) = window_pane_mode_key_table(wme)
                        && let Some(mode_table) =
                            key_tables_get(CStr::from_ptr(name.cast()).to_bytes(), true)
                    {
                        mode_table
                    } else {
                        client_key_table(cid)
                    };
                    first = table;

                    'table_changed: loop {
                        // The prefix always takes precedence and forces a switch to the prefix
                        // table, unless we are already there.
                        prefix = (*s).options_ref().number("prefix") as key_code;
                        prefix2 = (*s).options_ref().number("prefix2") as key_code;
                        key0 = key & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS);
                        if (key0 == (prefix & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS))
                            || key0 == (prefix2 & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS)))
                            && !key_table_is(table, b"prefix")
                        {
                            server_client_set_key_table(cid, Some(b"prefix"));
                            server_status_client(c);
                            break 'out;
                        }
                        flags = (*c).flags;

                        'try_again: loop {
                            // Log key table.
                            if wp.is_null() {
                                log_debug!("key table {} (no pane)", table_name(table));
                            } else {
                                log_debug!("key table {} (pane %%{})", table_name(table), (*wp).id);
                            }
                            if (*c).flags.intersects(client_flag::REPEAT) {
                                log_debug!("currently repeating");
                            }

                            bd = key_bindings_get(table, key0);

                            // If prefix-timeout is enabled and we're in the prefix table, see if
                            // the timeout has been exceeded. Revert to the root table if so.
                            prefix_delay = options_global_number("prefix-timeout") as u64;
                            if prefix_delay > 0
                                && key_table_is(table, b"prefix")
                                && server_client_key_table_activity_diff(cid) > prefix_delay
                            {
                                if !bd.is_null()
                                    && (*c).flags.intersects(client_flag::REPEAT)
                                    && (*bd).flags & KEY_BINDING_REPEAT != 0
                                {
                                    log_debug!("prefix timeout ignored, repeat is active");
                                } else {
                                    log_debug!("prefix timeout exceeded");
                                    server_client_set_key_table(cid, None);
                                    table = client_key_table(cid);
                                    first = table;
                                    server_status_client(c);
                                    continue 'table_changed;
                                }
                            } // If repeating is active and this is a repeating binding,
                            // ignore the timeout.

                            // Try to see if there is a key binding in the current table.
                            if !bd.is_null() {
                                // Key was matched in this table. If currently repeating but a
                                // non-repeating binding was found, stop repeating and try
                                // again in the root table.
                                if (*c).flags.intersects(client_flag::REPEAT)
                                    && (*bd).flags & KEY_BINDING_REPEAT == 0
                                {
                                    log_debug!(
                                        "found in key table {} (not repeating)",
                                        table_name(table)
                                    );
                                    server_client_set_key_table(cid, None);
                                    table = client_key_table(cid);
                                    first = table;
                                    (*c).flags &= !client_flag::REPEAT;
                                    server_status_client(c);
                                    continue 'table_changed;
                                }
                                log_debug!("found in key table {}", table_name(table));

                                // Take a reference to this table to make sure the key binding
                                // doesn't disappear.
                                key_tables_ref(table);

                                // If this is a repeating key, start the timer. Otherwise reset
                                // the client back to the root table.
                                repeat = server_client_repeat_time(client_id_of(c), &*bd);
                                if repeat != 0 {
                                    (*c).flags |= client_flag::REPEAT;
                                    (*c).last_key = (*bd).key;

                                    tv.tv_sec = (repeat / 1000) as libc::time_t;
                                    tv.tv_usec = (repeat % 1000) as libc::suseconds_t * 1000;
                                    (*c).repeat_timer.del();
                                    (*c).repeat_timer.add(Some(&tv));
                                } else {
                                    (*c).flags &= !client_flag::REPEAT;
                                    server_client_set_key_table(cid, None);
                                }
                                server_status_client(c);

                                // Execute the key binding.
                                // `bd` is in a table that this function holds a reference of,
                                // `item` is null or an item in the queue, `c` is a live client
                                // (used above), and `event` is valid.
                                key_bindings_dispatch(
                                    &*bd,
                                    item,
                                    Some(client_id_of(c)),
                                    event.as_ref(),
                                    Some(&fs),
                                );
                                key_tables_unref(table);
                                break 'out;
                            }

                            // No match, try the ANY key.
                            if key0 != keyc::KEYC_ANY as u64 {
                                key0 = keyc::KEYC_ANY as u64;
                                continue 'try_again;
                            }

                            // Binding movement keys is useless since we only turn them on when the
                            // application requests, so don't let them exit the prefix table.
                            if key == KEYC_MOUSEMOVE_PANE
                                || key == KEYC_MOUSEMOVE_STATUS
                                || key == KEYC_MOUSEMOVE_STATUS_LEFT
                                || key == KEYC_MOUSEMOVE_STATUS_RIGHT
                                || key == KEYC_MOUSEMOVE_STATUS_DEFAULT
                                || key == KEYC_MOUSEMOVE_BORDER
                            {
                                break 'forward_key;
                            }

                            // No match in this table. If not in the root table or if repeating
                            // switch the client back to the root table and try again.
                            log_debug!("not found in key table {}", table_name(table));
                            if !server_client_is_default_key_table(cid, table)
                                || (*c).flags.intersects(client_flag::REPEAT)
                            {
                                log_debug!("trying in root table");
                                server_client_set_key_table(cid, None);
                                table = client_key_table(cid);
                                if (*c).flags.intersects(client_flag::REPEAT) {
                                    first = table;
                                }
                                (*c).flags &= !client_flag::REPEAT;
                                server_status_client(c);
                                continue 'table_changed;
                            }

                            // No match in the root table either. If this wasn't the first table
                            // tried, don't pass the key to the pane.
                            if first != table && !flags.intersects(client_flag::REPEAT) {
                                server_client_set_key_table(cid, None);
                                server_status_client(c);
                                break 'out;
                            }

                            break;
                        } // 'try_again
                        break;
                    } // 'table_changed
                } // forward_key:
                // Not for a read-only client (C closes the pane before the check).
                if !(*c).flags.intersects(client_flag::READONLY)
                    && server_client_handle_dead_key((!wp.is_null()).then(|| pane_id_of(wp)), key)
                {
                    break 'out;
                }
                if (*c).flags.intersects(client_flag::READONLY) {
                    break 'out;
                }
                if !wp.is_null() {
                    window_pane_key(wp, c, s, wl, key, m);
                }
                break 'out;
            } // paste_key:
            if (*c).flags.intersects(client_flag::READONLY) {
                break 'out;
            }
            if let Some(buf) = &(*event).buf
                && !wp.is_null()
            {
                window_pane_paste(wp, key, buf.as_ptr().cast_mut(), buf.len());
            }
            key = KEYC_NONE;
        } // 'out:
        if !s.is_null() && key != keyc::KEYC_FOCUS_OUT as u64 {
            server_client_update_latest(client_id_of(c));
        }
        if let Some(ec) = ec {
            server_client_unref(client_ptr_any(ec));
        }
        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Move a mouse event of the terminal to the window: the cells of the window area, scrolled by
/// (`ox`, `oy`). A position on a status line or in the sidebar goes to (`u32::MAX`, `u32::MAX`).
/// `m.statusat`, `m.statuslines` and `m.sidebar` tell where they are.
fn mouse_to_window(m: &mut mouse_event, ox: u32, oy: u32) {
    let in_sidebar = m.x < m.sidebar;
    m.x = m.x.wrapping_sub(m.sidebar).wrapping_add(ox);
    if in_sidebar {
        m.x = u32::MAX;
        m.y = u32::MAX;
    } else if m.statusat == 0 {
        if m.y < m.statuslines {
            m.x = u32::MAX;
            m.y = u32::MAX;
        } else {
            m.y = m.y.wrapping_sub(m.statuslines).wrapping_add(oy);
        }
    } else if m.statusat > 0 && m.y >= m.statusat as u32 {
        m.x = u32::MAX;
        m.y = u32::MAX;
    } else {
        m.y = m.y.wrapping_add(oy);
    }
}

/// Handle a key event for the menu of the window, if there is one.
#[expect(unsafe_code)]
unsafe fn server_client_handle_menu_key(c: &mut client, event: &key_event) -> bool {
    // SAFETY: the client has a session with a current window; the pointers that the other
    // functions get are made from the references, and the window is found again after the key.
    unsafe {
        let c_ptr = &raw mut *c;
        let w = (*(*c.session_ptr()).curw_ptr()).window_ptr();
        let Some(menu) = (*w).menu else {
            return false;
        };

        // A shallow copy, as in C: it is never freed, the event keeps its buffer and client.
        let mut new_event: key_event = event.clone();
        if KEYC_IS_MOUSE(event.key) {
            let m = &mut new_event.m;
            m.statusat = status_at_line(c_ptr);
            m.statuslines = status_line_size(c_ptr);
            m.sidebar = sidebar_width(c);
            mouse_to_window(m, c.tty.oox, c.tty.ooy);
        }

        // The key may destroy the window (C closes the menu of the freed window then).
        let id = (*w).id;
        if menu_key(client_id_of(c_ptr), menu, &new_event) && window_find_by_id(id) == w {
            menu_close(WindowId(id));
        }
        true
    }
}

/// The keys that a dead pane, a modal pane or a pane that captures all keys get at once, not
/// through the queue. It gives true if the pane took the key.
///
/// # Safety
/// `c` is the pointer of a client in the table, which has the session `s`.
#[expect(unsafe_code)]
unsafe fn server_client_handle_capture_key(
    c: *mut client,
    s: SessionId,
    event: &mut key_event,
) -> bool {
    // SAFETY: the pointers are the ones of the objects in the tables, and no scope is open.
    unsafe {
        let s = session_ptr(s);
        let capture = (*(*(*s).curw_ptr()).window_ptr()).active_ptr();
        if server_client_handle_dead_key(
            (!capture.is_null()).then(|| pane_id_of(capture)),
            event.key,
        ) {
            return true;
        }
        if !capture.is_null()
            && capture == (*(*capture).window_ptr()).modal_ptr()
            && (*capture)
                .flags
                .intersects(window_pane_flags::PANE_CLOSEONCANCEL)
            && (event.key == '\u{1b}' as key_code || event.key == ('c' as key_code | KEYC_CTRL))
        {
            server_kill_pane(capture);
            return true;
        }
        if !capture.is_null()
            && (*capture)
                .flags
                .intersects(window_pane_flags::PANE_CAPTUREALLKEYS)
            && window_pane_mode_first(capture).is_null()
            && !KEYC_IS_MOUSE(event.key)
            && !(*capture).flags.intersects(window_pane_flags::PANE_EXITED)
        {
            window_pane_key(capture, c, s, (*s).curw_ptr(), event.key, &raw mut event.m);
            return true;
        }

        server_client_handle_menu_key(&mut *c, event)
    }
}

/// A prompt of a pane: the active pane first, else a visible pane that has one. It gives true if
/// the key is not to go on. The keys of a read-only client never get here.
///
/// # Safety
/// `c` is the pointer of a client that has the session `s`.
#[expect(unsafe_code)]
unsafe fn server_client_handle_pane_prompt_key(
    c: *mut client,
    s: SessionId,
    event: &mut key_event,
) -> bool {
    // SAFETY: the pointers are the ones of the objects in the tables, and no scope is open.
    unsafe {
        let s = session_ptr(s);
        let w = (*(*s).curw_ptr()).window_ptr();
        let mut wp = (*w).active_ptr();
        if wp.is_null() || !window_pane_has_prompt(wp) {
            wp = window_panes(w)
                .map(NonNull::as_ptr)
                .find(|&loop_| window_pane_has_prompt(loop_) && window_pane_is_visible(loop_))
                .unwrap_or(null_mut());
        }
        if !wp.is_null() && window_pane_has_prompt(wp) && window_pane_is_visible(wp) {
            match window_pane_prompt_key(wp, c, event.key, &raw mut event.m) {
                prompt_key_result::PROMPT_KEY_HANDLED
                | prompt_key_result::PROMPT_KEY_CLOSE
                | prompt_key_result::PROMPT_KEY_MOVE => return true,
                prompt_key_result::PROMPT_KEY_NOT_HANDLED => {
                    if KEYC_IS_MOUSE(event.key) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Handle a key event. With `after`, the key is run after that queue item (and the new item is
/// given back in `next`) instead of at the end of the queue of the client. The queued callback
/// owns the event. A key that is not queued (the client is gone, has no session or cannot take
/// input, or a prompt or an overlay took the key) gives the event back.
#[expect(unsafe_code)]
fn server_client_handle_key0(
    id: ClientId,
    mut event: Box<key_event>,
    after: Option<CmdqItemId>,
    next: Option<&mut Option<CmdqItemId>>,
) -> Result<(), Box<key_event>> {
    let ev = &mut *event;

    // Check the client is good to accept input.
    let Some((Some(s), flags)) = with_client(id, |c| (client_session_id(c), c.flags)) else {
        return Err(event);
    };
    if flags.intersects(CLIENT_UNATTACHEDFLAGS) {
        return Err(event);
    }
    let c = client_ptr_any(id);

    // Handle theme reporting keys before overlays so they work even when a popup is open.
    if ev.key == keyc::KEYC_REPORT_LIGHT_THEME as u64 {
        server_client_report_theme(id, client_theme::THEME_LIGHT);
        return Err(event);
    }
    if ev.key == keyc::KEYC_REPORT_DARK_THEME as u64 {
        server_client_report_theme(id, client_theme::THEME_DARK);
        return Err(event);
    }

    // Key presses in overlay mode, dead panes waiting for a key, modal cancel
    // keys, panes capturing all keys and the command prompt are special cases.
    // The queue might be blocked so they need to be processed immediately
    // rather than queued.
    if !flags.intersects(client_flag::READONLY) {
        let message = with_client(id, |c| {
            c.message_string.is_some().then_some(c.message_ignore_keys)
        });
        if let Some(Some(ignore)) = message {
            if ignore != 0 {
                return Err(event);
            }
            status_message_clear_id(id);
        }
        if let Some((ops, popup)) = with_client(id, |c| c.tty.overlay).flatten() {
            let close = (ops.key)(id, popup, ev);
            if close {
                server_client_clear_overlay(id);
            }
            return Err(event);
        }

        // A dead pane that waits for a key, the cancel keys of a modal pane and a pane that
        // captures all keys get them at once, not through the queue.
        // SAFETY: `c` is the pointer of a client in the table, and `s` is its session.
        if unsafe { server_client_handle_capture_key(c, s, ev) } {
            return Err(event);
        }
        if with_client(id, |c| c.prompt_id.is_some()).unwrap_or(false) {
            match status_prompt_key_id(id, ev.key, Some(ev.m)) {
                prompt_key_result::PROMPT_KEY_HANDLED | prompt_key_result::PROMPT_KEY_CLOSE => {
                    return Err(event);
                }
                prompt_key_result::PROMPT_KEY_NOT_HANDLED | prompt_key_result::PROMPT_KEY_MOVE => {}
            }
        }

        // SAFETY: as above.
        if unsafe { server_client_handle_pane_prompt_key(c, s, ev) } {
            return Err(event);
        }
    }

    // Add the key to the queue so it happens after any commands queued by previous keys. The
    // callback owns the event.
    if after.is_some() {
        event.client = Some(id);
    }
    let item = cmdq_new_callback("server_client_key_callback", move |item| {
        // SAFETY: `item` is the item of this callback.
        unsafe { server_client_key_callback(item, &mut event) }
    });
    if let Some(after) = after {
        with_state(|st| st.clients.with_mut_any(id, |c| c.references += 1));
        let item = cmdq_insert_after_id(after, item);
        if let Some(next) = next {
            *next = item;
        }
        return Ok(());
    }
    cmdq_append_id(Some(id), item);
    Ok(())
}

/// Handle a key event: queue it at the end of the queue of the client. The queued callback owns
/// the event; a key that is not queued gives the event back.
pub fn server_client_handle_key(id: ClientId, event: Box<key_event>) -> Result<(), Box<key_event>> {
    server_client_handle_key0(id, event, None, None)
}

/// Handle a key event: run it after a queue item (send-keys -K). It gives the result of the
/// handler and the last new item. `after` is an item in a queue.
pub fn server_client_handle_key_after(
    id: ClientId,
    event: Box<key_event>,
    after: CmdqItemId,
) -> (Result<(), Box<key_event>>, Option<CmdqItemId>) {
    let mut last = None;
    let result = server_client_handle_key0(id, event, Some(after), Some(&mut last));
    (result, last)
}

/// Client functions that need to happen every loop.
#[expect(unsafe_code)]
pub fn server_client_loop() {
    // Check for window resize. This is done before redrawing.
    for w in all_window_ids() {
        server_client_check_window_resize(w);
    }

    // Notify modes that pane styles may have changed.
    for w in all_window_ids() {
        for wp in window_pane_ids_with_flags(w, window_pane_flags::PANE_STYLECHANGED) {
            // SAFETY: the pane is a pane of the table that was found just now, and no scope is
            // open.
            unsafe { window_pane_mode_style_changed(pane_ptr_any(wp)) };
        }
    }

    // Check clients.
    for c in all_client_ids() {
        let ptr = client_ptr_any(c);
        if ptr.is_null() {
            continue;
        }
        server_client_check_exit(c, 0);
        if client_window(c).is_some() {
            server_client_check_modes(c);
            server_client_check_redraw(c);
            // SAFETY: as above; the client has a session with a current window.
            unsafe { server_client_reset_state(ptr) };
        }
    }

    // Any windows will have been redrawn as part of clients, so clear their flags now.
    for w in all_window_ids() {
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            let Some((has_pty, queued)) = with_state(|st| {
                st.panes
                    .with(wp, |p| (p.has_pty(), !p.resize_queue.is_empty()))
            }) else {
                continue;
            };
            if has_pty {
                // The queue is empty almost always: skip the lookup of the pane then.
                if queued {
                    server_client_check_pane_resize(wp);
                }
                server_client_check_pane_buffer(wp);
            }
            with_state(|st| {
                st.panes.with_mut(wp, |p| {
                    p.flags &= !(window_pane_flags::PANE_REDRAW
                        | window_pane_flags::PANE_REDRAWSCROLLBAR
                        | window_pane_flags::PANE_ACTIVITY);
                })
            });
        }
        check_window_name(w);
    }

    // Send theme updates.
    for w in all_window_ids() {
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            window_pane_send_theme_update_id(wp);
        }
    }
}

/// The panes of a window (in list order) that have one of the flags. It makes no vector for a
/// window that has none, so the loop that asks for every window does not allocate.
fn window_pane_ids_with_flags(w: WindowId, flags: window_pane_flags) -> Vec<PaneId> {
    with_state(|st| {
        st.windows.with(w, |win| {
            win.panes
                .iter()
                .filter(|i| st.panes.with(i.id, |p| p.flags.intersects(flags)) == Some(true))
                .map(|i| i.id)
                .collect()
        })
    })
    .unwrap_or_default()
}

/// Check if window needs to be resized.
pub fn server_client_check_window_resize(w: WindowId) {
    let Some((flags, sx, sy, xpixel, ypixel)) = with_state(|st| {
        st.windows.with(w, |w| {
            (w.flags, w.new_sx, w.new_sy, w.new_xpixel, w.new_ypixel)
        })
    }) else {
        return;
    };
    if !flags.intersects(window_flag::RESIZE) {
        return;
    }

    // Is the window the current window of an attached session?
    let shown = window_winlink_ids(w).any(|wl| {
        winlink_session(wl).is_some_and(|s| {
            session_curw(s) == Some(wl)
                && with_state(|st| st.sessions.with_any(s, |s| s.attached != 0)) == Some(true)
        })
    });
    if !shown {
        return;
    }

    log_debug!(
        "{}: resizing window @{}",
        "server_client_check_window_resize",
        w.0
    );
    resize_window(w, sx, sy, xpixel as i32, ypixel as i32);
}

/// Resize timer event (`arg` has the ID of the pane in the bits, see `id_bits`). A pane that is
/// gone does nothing.
extern "C-unwind" fn server_client_resize_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: PaneId = id_from_bits(arg);
    with_state(|st| {
        st.panes.with_any(id, |wp| {
            log_debug!(
                "{}: %%{} resize timer expired",
                "server_client_resize_timer",
                wp.id
            );
            wp.resize_timer.del();
        })
    });
}

/// Check if pane should be resized.
pub fn server_client_check_pane_resize(id: PaneId) {
    let mut tv: libc::timeval = libc::timeval {
        tv_sec: 0,
        tv_usec: 250000,
    };

    // The state of the queue and of the timer, read in one scope. The calls that tell the program
    // and arm the timer come after it.
    let queue = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            if wp.resize_queue.is_empty() {
                return None;
            }

            if !wp.resize_timer.initialized() {
                wp.resize_timer
                    .set(server_client_resize_timer, id_bits(PaneId(wp.id)));
            }
            if wp.resize_timer.pending() {
                return None;
            }

            log_debug!(
                "{}: %%{} needs to be resized",
                "server_client_check_pane_resize",
                wp.id
            );
            for r in &wp.resize_queue {
                log_debug!("queued resize: {}x{} -> {}x{}", r.osx, r.osy, r.sx, r.sy);
            }
            // The first resize, the last one and the one before it (the same as the first one if
            // the queue has one resize).
            let first = *wp.resize_queue.front()?;
            let last = *wp.resize_queue.back()?;
            let before_last = wp
                .resize_queue
                .len()
                .checked_sub(2)
                .and_then(|i| wp.resize_queue.get(i).copied());
            Some((first, last, before_last))
        })
    })
    .flatten();
    let Some((first, last, before_last)) = queue else {
        return;
    };

    // There are three cases that matter:
    //
    // - Only one resize. It can just be applied.
    //
    // - Multiple resizes and the ending size is different from the
    //   starting size. We can discard all resizes except the most recent.
    //
    // - Multiple resizes and the ending size is the same as the starting
    //   size. We must resize at least twice to force the application to
    //   redraw. So apply the first and leave the last on the queue for
    //   next time.
    match before_last {
        None => {
            // Only one resize.
            window_pane_send_resize_id(id, first.sx, first.sy);
            with_state(|st| st.panes.with_mut_any(id, |wp| wp.resize_queue.pop_front()));
        }
        Some(_) if last.sx != first.osx || last.sy != first.osy => {
            // Multiple resizes ending up with a different size.
            window_pane_send_resize_id(id, last.sx, last.sy);
            window_pane_clear_resizes_id(id, false);
        }
        Some(r) => {
            // Multiple resizes ending up with the same size. There will
            // not be more than one to the same size in succession so we
            // can just use the last-but-one on the list and leave the last
            // for later. We reduce the time until the next check to avoid
            // a long delay between the resizes.
            window_pane_send_resize_id(id, r.sx, r.sy);
            window_pane_clear_resizes_id(id, true);
            tv.tv_usec = 10000;
        }
    }
    with_state(|st| st.panes.with_any(id, |wp| wp.resize_timer.add(Some(&tv))));
}

/// Check pane buffer size.
#[expect(unsafe_code)]
fn server_client_check_pane_buffer(id: PaneId) {
    let wp = pane_ptr(id);
    if wp.is_null() {
        return;
    }
    // SAFETY: the pointer is the one of a live pane in the table, and no scope is open.
    unsafe { server_client_trim_pane_buffer(wp) }
}

/// Drain what every client has used from the buffer of a pane and stop or go on reading it.
///
/// # Safety
/// `wp` is a live pane.
#[expect(unsafe_code)]
unsafe fn server_client_trim_pane_buffer(wp: *mut window_pane) {
    unsafe {
        // A pane that has no event has nothing to trim.
        let Some(event) = (*wp).event.as_ref() else {
            return;
        };
        let mut minimum: usize;
        let mut wpo: *mut window_pane_offset;
        let mut off = 1;
        let mut flag: i32 = 0;
        let mut attached_clients = 0;
        let mut new_size: usize = 0;

        'out: {
            // Work out the minimum used size. This is the most that can be removed
            // from the buffer.
            minimum = (*wp).offset.used;
            if (*wp).pipe_fd.is_some() && (*wp).pipe_offset.used < minimum {
                minimum = (*wp).pipe_offset.used;
            }
            for c in all_clients().map(NonNull::as_ptr) {
                if (*c).session.is_none() {
                    continue;
                }
                attached_clients += 1;

                if !(*c).flags.intersects(client_flag::CONTROL) {
                    off = 0;
                    continue;
                }
                wpo = control_pane_offset(c, wp, &raw mut flag);
                if wpo.is_null() {
                    if flag == 0 {
                        off = 0;
                    }
                    continue;
                }
                if flag == 0 {
                    off = 0;
                }

                window_pane_get_new_data(wp, wpo, &raw mut new_size);
                // log_debug("%s: %s has %zu bytes used and %zu left for %%%u", __func__, (*c).name, (*wpo).used - (*wp).base_offset, new_size, (*wp).id);
                if (*wpo).used < minimum {
                    minimum = (*wpo).used;
                }
            }
            if attached_clients == 0 {
                off = 0;
            }
            minimum -= (*wp).base_offset;
            if minimum == 0 {
                break 'out;
            }

            // Drain the buffer.
            log_debug!(
                "{}: %%{} has {} minimum (of {}) bytes used",
                "server_client_check_pane_buffer",
                (*wp).id,
                minimum,
                event.input().len()
            );
            event.input().drain(minimum);

            // Adjust the base offset. If it would roll over, all the offsets into
            // the buffer need to be adjusted.
            if (*wp).base_offset > (usize::MAX - minimum) {
                // log_debug("%s: %%%u base offset has wrapped", __func__, (*wp).id);
                (*wp).offset.used -= (*wp).base_offset;
                if (*wp).pipe_fd.is_some() {
                    (*wp).pipe_offset.used -= (*wp).base_offset;
                }
                for c in all_clients().map(NonNull::as_ptr) {
                    if (*c).session.is_none() || !(*c).flags.intersects(client_flag::CONTROL) {
                        continue;
                    }
                    wpo = control_pane_offset(c, wp, &raw mut flag);
                    if !wpo.is_null() && flag == 0 {
                        (*wpo).used -= (*wp).base_offset;
                    }
                }
                (*wp).base_offset = minimum;
            } else {
                (*wp).base_offset += minimum;
            }
        } // 'out:

        // If there is data remaining, and there are no clients able to consume
        // it, do not read any more. This is true when there are attached
        // clients, all of which are control clients which are not able to
        // accept any more data.
        // log_debug("%s: pane %%%u is %s", __func__, (*wp).id, off ? "off" : "on");
        if off != 0 {
            event.disable(EV_READ);
        } else {
            event.enable(EV_READ);
        }
    }
}

/// Move the cursor for the prompt of a pane. Returns false if the pane has no prompt. The cursor
/// of the pane is off; it is on only when the cursor of the prompt can be seen.
#[expect(unsafe_code)]
unsafe fn server_client_prompt_cursor(
    c: *mut client,
    wp: *mut window_pane,
    mode: &mut mode_flag,
    cx: &mut u32,
    cy: &mut u32,
) -> bool {
    unsafe {
        let tty = &raw mut (*c).tty;

        if !window_pane_has_prompt(wp) {
            return false;
        }
        *mode &= !mode_flag::MODE_CURSOR;

        // The positions are signed: a floating pane can be partly outside the window.
        let (_, ox, oy, sx, sy) = tty_window_offset(&*tty);
        let (ox, oy, sx, sy) = (ox as i64, oy as i64, sx as i64, sy as i64);
        let py = if status_at_line(c) == 0 {
            (*wp).yoff as i64
        } else {
            (*wp).yoff as i64 + (*wp).sy as i64 - 1
        };
        let px = (*wp).xoff as i64 + (*wp).prompt_cx as i64;
        if px < ox || px > ox + sx || py < oy || py > oy + sy {
            return true;
        }

        *cx = (px - ox) as u32 + sidebar_width(&*c);
        *cy = (py - oy) as u32;

        // The cursor must not be under a floating pane (the ranges are in window positions).
        let r = window_visible_ranges_id(pane_id_of(wp), px as u32, py as u32, 1, None);
        if window_position_is_visible(Some(&r), px as u32) {
            if status_at_line(c) == 0 {
                *cy += status_line_size(c);
            }
            *mode |= mode_flag::MODE_CURSOR;
        }
        true
    }
}

/// Update cursor position and mode settings. The scroll region and attributes
/// are cleared when idle (waiting for an event) as this is the most likely time
/// a user may interrupt tmux, for example with ~^Z in ssh(1). This is a
/// compromise between excessive resets and likelihood of an interrupt.
///
/// `tty_region/tty_reset/tty_update_mode` already take care of not resetting
/// things that are already in their default state.
#[expect(unsafe_code)]
pub unsafe fn server_client_reset_state(c: *mut client) {
    unsafe {
        let tty = &raw mut (*c).tty;
        let w = (*(*(*c).session_ptr()).curw_ptr()).window_ptr();
        let wp = (*w).active_ptr();
        let mut s = null_mut();
        let oo = (*(*c).session_ptr()).options_ref();
        let mut mode = mode_flag::empty();
        let mut pane_mode = mode_flag::empty();
        let mut cursor;
        let mut prompt = false;

        let mut cx = 0;
        let mut cy = 0;

        if (*c)
            .flags
            .intersects(client_flag::CONTROL | client_flag::SUSPENDED)
        {
            return;
        }

        // Disable the block flag.
        let flags = (*tty).flags & tty_flags::TTY_BLOCK;
        (*tty).flags &= !tty_flags::TTY_BLOCK;

        // Get mode from overlay if any, else from screen.
        if let Some((ops, id)) = (*c).tty.overlay {
            if let Some((overlay_s, overlay_cx, overlay_cy)) = (ops.mode)(id) {
                (s, cx, cy) = (overlay_s, overlay_cx, overlay_cy);
            }
        } else if let Some(menu) = (*w).menu {
            if let Some(cursor) = menu_get_cursor(menu) {
                (cx, cy) = cursor;
            }
            s = menu_screen(menu);
        } else if !wp.is_null() && (*c).prompt_id.is_none() {
            s = window_pane_screen_ptr(wp);
        } else {
            s = (*c).status.active_ptr().cast_mut();
        }
        if !s.is_null() {
            mode = (*s).mode;
        }
        if log_get_level() != 0 {
            // log_debug( "%s: client %s mode %s", __func__, (*c).name, screen_mode_to_string(mode),);
        }

        // Reset region and margin.
        tty_region_off(&mut *tty);
        tty_margin_off(&mut *tty);

        // Move cursor to pane cursor and offset.
        if (*c).prompt_id.is_some() {
            prompt = true;
            (cx, cy) = status_prompt_cursor(client_id_of(c));
        } else if !wp.is_null() && (*c).tty.overlay.is_none() {
            if (*w).menu.is_some() {
                let (_, ox, oy, sx, sy) = tty_window_offset(&*tty);
                if cx < ox || cx >= ox.wrapping_add(sx) || cy < oy || cy >= oy.wrapping_add(sy) {
                    mode &= !mode_flag::MODE_CURSOR;
                } else {
                    cx = cx - ox + sidebar_width(&*c);
                    cy -= oy;
                    if status_at_line(c) == 0 {
                        cy += status_line_size(c);
                    }
                }
                prompt = true;
            } else {
                prompt = server_client_prompt_cursor(c, wp, &mut mode, &mut cx, &mut cy);
            }
            if !prompt {
                cursor = 0;
                pane_mode = (*s).mode;

                let (_, ox, oy, sx, sy) = tty_window_offset(&*tty);
                // The pane offsets are signed (a floating pane can be partly outside the window).
                let wcx = (*wp).xoff as i64 + (*s).cx as i64;
                let wcy = (*wp).yoff as i64 + (*s).cy as i64;
                if wcx >= ox as i64
                    && wcx <= ox as i64 + sx as i64
                    && wcy >= oy as i64
                    && wcy <= oy as i64 + sy as i64
                {
                    cursor = 1;

                    cx = (wcx - ox as i64) as u32 + sidebar_width(&*c);
                    cy = (wcy - oy as i64) as u32;

                    if status_at_line(c) == 0 {
                        cy += status_line_size(c);
                    }

                    // The cursor must not be under a floating pane. The ranges are in window
                    // positions (differences.md).
                    let r =
                        window_visible_ranges_id(pane_id_of(wp), wcx as u32, wcy as u32, 1, None);
                    if !window_position_is_visible(Some(&r), wcx as u32) {
                        cursor = 0;
                    }

                    // The cursor must not be under an overlay scrollbar.
                    if window_pane_scrollbar_overlay_visible(wp) {
                        let sb_w = ((*wp).scrollbar_style.width.max(0) as u32).min((*wp).sx);
                        if sb_w != 0 && (*w).sb_pos == PANE_SCROLLBARS_LEFT {
                            if (*s).cx < sb_w {
                                cursor = 0;
                            }
                        } else if sb_w != 0 && (*s).cx >= (*wp).sx - sb_w {
                            cursor = 0;
                        }
                    }
                }
                if cursor == 0 {
                    mode &= !mode_flag::MODE_CURSOR;
                }
            }
        } else if (*c).tty.overlay.is_none() || s.is_null() {
            mode &= !mode_flag::MODE_CURSOR;
        }
        if !pane_mode.intersects(mode_flag::MODE_SYNC) {
            // log_debug!("%s: cursor to %u,%u", __func__, cx, cy);
            tty_cursor(&mut *tty, cx, cy);
        } else {
            mode &= !CURSOR_MODES;
            mode |= (*tty).mode & CURSOR_MODES;
            s = null_mut();
        }

        // Set mouse mode if requested. To support dragging, always use button
        // mode.
        // For focus-follows-mouse, we need all-motion mode to receive
        // movement events.
        if oo.number("mouse") != 0 {
            if (*c).tty.overlay.is_none() && (*w).menu.is_none() {
                mode &= !ALL_MOUSE_MODES;
                for loop_ in window_panes(w).map(NonNull::as_ptr) {
                    if window_pane_with_shown_screen(&*loop_, |s| {
                        s.mode.intersects(mode_flag::MODE_MOUSE_ALL)
                    }) == Some(true)
                    {
                        mode |= mode_flag::MODE_MOUSE_ALL;
                    }
                }
            }
            if oo.number("focus-follows-mouse") != 0
                || (*w).sb == PANE_SCROLLBARS_MODAL
                || (*w).sb == PANE_SCROLLBARS_AUTOHIDE
            {
                mode |= mode_flag::MODE_MOUSE_ALL;
            } else if !mode.intersects(mode_flag::MODE_MOUSE_ALL) {
                mode |= mode_flag::MODE_MOUSE_BUTTON;
            }
        }

        // Clear bracketed paste mode if at the prompt.
        if (*c).tty.overlay.is_none() && prompt {
            mode &= !mode_flag::MODE_BRACKETPASTE;
        }

        // Set the terminal mode and reset attributes.
        tty_update_mode(&mut *tty, mode, s.as_ref());
        tty_reset(&mut *tty);

        // All writing must be done, send a sync end (if it was started).
        tty_sync_end(&mut *tty);
        (*tty).flags |= flags;
    }
}

/// Repeat time callback (`arg` has the ID of the client in the bits, see `id_bits`). The timers
/// are deleted in `server_client_lost`, so a client is there when one fires: if it is not, nothing
/// is done.
extern "C-unwind" fn server_client_repeat_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: ClientId = id_from_bits(arg);
    if with_client(id, |c| c.flags.intersects(client_flag::REPEAT)) != Some(true) {
        return;
    }
    server_client_set_key_table(id, None);
    client_update(id, |c| c.flags &= !client_flag::REPEAT);
    server_status_client_id(id);
}

/// Double-click callback (`arg` has the ID of the client).
extern "C-unwind" fn server_client_click_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: ClientId = id_from_bits(arg);
    let Some((triple, click_event)) = with_client(id, |c| {
        (c.flags.intersects(client_flag::TRIPLECLICK), c.click_event)
    }) else {
        return;
    };
    log_debug!("click timer expired");

    if triple {
        // Waiting for a third click that hasn't happened, so this must have been a double click.
        // A key that is not queued is dropped.
        let _ = server_client_handle_key(
            id,
            Box::new(key_event {
                client: None,
                key: keyc::KEYC_DOUBLECLICK as u64,
                m: click_event,
                buf: None,
            }),
        );
    }
    client_update(id, |c| {
        c.flags &= !(client_flag::DOUBLECLICK | client_flag::TRIPLECLICK);
    });
}

/// Start client exit timer.
fn server_client_start_exit_timer(c: &client) {
    let tv = libc::timeval {
        tv_sec: 10,
        tv_usec: 0,
    };

    if !c.exit_timer.pending() {
        c.exit_timer.add(Some(&tv));
    }
}

/// Exit timer has expired: stop waiting for the client (`arg` has the ID of the client).
extern "C-unwind" fn server_client_exit_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: ClientId = id_from_bits(arg);
    let Some((flags, name)) = with_client(id, |c| (c.flags, c.name.clone())) else {
        return;
    };

    if flags.intersects(client_flag::DEAD | client_flag::SUSPENDED) {
        return;
    }

    if flags.intersects(client_flag::EXITED) {
        log_debug!(
            "server_client_exit_timer: {} took too long to exit",
            _b(client_name_of(&name))
        );
        server_client_lost_id(id);
    } else if flags.intersects(client_flag::EXIT) {
        log_debug!(
            "server_client_exit_timer: {} took too long to flush",
            _b(client_name_of(&name))
        );
        server_client_check_exit(id, 1);
    }
}

/// Check if client should be exited, abandoning buffered output if forced. A client that is gone is
/// left alone.
#[expect(unsafe_code)]
pub fn server_client_check_exit(id: ClientId, force: i32) {
    let Some((flags, has_control_state)) =
        with_client(id, |c| (c.flags, c.control_state.is_some()))
    else {
        return;
    };
    if flags.intersects(client_flag::DEAD | client_flag::EXITED) {
        return;
    }
    if !flags.intersects(client_flag::EXIT) {
        return;
    }

    if flags.intersects(client_flag::CONTROL) && has_control_state {
        let c = client_ptr_any(id);
        if force != 0 {
            // SAFETY: the table gave the pointer of the client just now, and no scope is open.
            unsafe { control_discard_all(c) };
        } else {
            // SAFETY: as above.
            let done = unsafe {
                control_discard(c);
                control_all_done(c)
            };
            if done == 0 {
                client_update(id, |c| server_client_start_exit_timer(c));
                return;
            }
        }
    }
    if force == 0 && file_has_unsent(id) {
        client_update(id, |c| server_client_start_exit_timer(c));
        return;
    }

    // The client is borrowed to set the flag, to start the timer and to send the message: none of
    // these calls looks a client up by its ID.
    client_update(id, |c| {
        c.flags |= client_flag::EXITED;

        c.exit_timer.del();
        server_client_start_exit_timer(c);

        match c.exit_type {
            exit_type::CLIENT_EXIT_RETURN => {
                let mut data = c.retval.to_ne_bytes().to_vec();
                if let Some(message) = &c.exit_message {
                    data.extend_from_slice(message);
                    data.push(b'\0');
                }
                client_peer_send(c, msgtype::MSG_EXIT, &data);
            }
            exit_type::CLIENT_EXIT_SHUTDOWN => {
                client_peer_send(c, msgtype::MSG_SHUTDOWN, &[]);
            }
            exit_type::CLIENT_EXIT_DETACH => {
                // C reads a null name here and stops; the name is set with the exit type.
                let mut name = c.exit_session.as_deref().unwrap_or_default().to_vec();
                name.push(b'\0');
                client_peer_send(c, c.exit_msgtype, &name);
            }
        }
    });
}

thread_local! {
    /// The timer that ends the wait for the output of a client to go (one for all clients).
    static REDRAW_TIMER: RefCell<Timer> = const { RefCell::new(Timer::new()) };
}

/// Redraw timer callback.
extern "C-unwind" fn server_client_redraw_timer(_fd: i32, _events: i16, _: *mut c_void) {
    log_debug!("redraw timer fired");
}

// Check if modes need to be updated. Only modes in the current window are
// updated and it is done when the status line is redrawn.
#[expect(unsafe_code)]
fn server_client_check_modes(c: ClientId) {
    let Some(flags) = with_client(c, |c| c.flags) else {
        return;
    };
    if flags.intersects(client_flag::CONTROL | client_flag::SUSPENDED) {
        return;
    }
    if !flags.intersects(client_flag::REDRAWSTATUS) {
        return;
    }
    let Some(w) = client_window(c) else {
        return;
    };
    for wp in window_pane_ids_of(w, PaneList::Panes) {
        let ptr = pane_ptr(wp);
        if !ptr.is_null() {
            // SAFETY: the pointer is the one of a live pane in the table, and no scope is open.
            unsafe { window_pane_mode_update(ptr) };
        }
    }
}

/// Check if any panes need to be redrawn.
fn server_client_any_pane_redraw(c: ClientId) -> bool {
    if with_client(c, |c| c.flags.intersects(client_flag::REDRAWWINDOW)) == Some(true) {
        return true;
    }
    let Some(w) = client_window(c) else {
        return false;
    };
    !window_pane_ids_with_flags(
        w,
        window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR,
    )
    .is_empty()
}

/// Check for client redraws. A client with no current window (or that is gone) has none.
fn server_client_check_redraw(id: ClientId) {
    if let Some(w) = client_window(id) {
        server_client_redraw_client(id, w);
    }
}

/// The flags of a client now: none for a client that is gone.
fn client_flags_now(id: ClientId) -> client_flag {
    with_client(id, |c| c.flags).unwrap_or(client_flag::empty())
}

/// Log a line of the redraw of a client, with its name: the name is read only if the log is on.
fn log_client_redraw(id: ClientId, what: std::fmt::Arguments) {
    if log_get_level() != 0 {
        log_debug!("{}: {}", _b(&client_name_bytes(id)), what);
    }
}

/// Check for client redraws: `w` is the current window of the client. The client is borrowed to
/// read or change its own fields; the redraw of the panes and of the screen runs with no client
/// borrowed.
fn server_client_redraw_client(id: ClientId, w: WindowId) {
    let Some((s, flags, mode)) = with_client(id, |c| (c.session, c.flags, c.tty.mode)) else {
        return;
    };
    let tv = libc::timeval {
        tv_sec: 0,
        tv_usec: 1000,
    };

    if flags.intersects(client_flag::CONTROL | client_flag::SUSPENDED) {
        return;
    }
    if flags.intersects(CLIENT_ALLREDRAWFLAGS) {
        log_client_redraw(
            id,
            format_args!(
                "redraw{}{}{}{}{}",
                if flags.intersects(client_flag::REDRAWWINDOW) {
                    " window"
                } else {
                    ""
                },
                if flags.intersects(client_flag::REDRAWSTATUS) {
                    " status"
                } else {
                    ""
                },
                if flags.intersects(client_flag::REDRAWBORDERS) {
                    " borders"
                } else {
                    ""
                },
                if flags.intersects(client_flag::REDRAWOVERLAY) {
                    " overlay"
                } else {
                    ""
                },
                if flags.intersects(client_flag::REDRAWMENU) {
                    " menu"
                } else {
                    ""
                },
            ),
        );
    }

    // Work out if a redraw is actually needed.
    let needed = flags.intersects(CLIENT_ALLREDRAWFLAGS | client_flag::REDRAWSCROLLBARS)
        || server_client_any_pane_redraw(id);
    if !needed {
        if flags.intersects(client_flag::STATUSFORCE) {
            client_update(id, |c| c.flags &= !client_flag::STATUSFORCE);
        }
        return;
    }

    // If there is outstanding data, defer the redraw until it has been
    // consumed. We can just add a timer to get out of the event loop and
    // end up back here.
    let Some((n, tty_flags_now)) = with_client(id, |c| (c.tty.out_len(), c.tty.flags)) else {
        return;
    };
    if n != 0 || tty_flags_now.intersects(tty_flags::TTY_BLOCK) {
        if n != 0 {
            log_client_redraw(id, format_args!("redraw deferred ({n} left)"));
        } else {
            log_client_redraw(id, format_args!("redraw deferred (blocked)"));
        }
        REDRAW_TIMER.with_borrow_mut(|timer| {
            if !timer.initialized() {
                timer.set(server_client_redraw_timer, null_mut());
            }
            if !timer.pending() {
                log_debug!("redraw timer started");
                timer.add(Some(&tv));
            }
        });
        // Check the panes again, so the flag is set if a pane wants a redraw: the pane flags
        // are cleared at the end of the loop, the client flag stays. A pane that wants only
        // its scrollbar redrawn does not redraw the whole window.
        let mut add = client_flag::empty();
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            let Some(pane_flags) = with_state(|st| st.panes.with(wp, |p| p.flags)) else {
                continue;
            };
            if pane_flags.intersects(window_pane_flags::PANE_REDRAW) {
                add |= client_flag::REDRAWWINDOW;
                break;
            }
            if pane_flags.intersects(window_pane_flags::PANE_REDRAWSCROLLBAR) {
                add |= client_flag::REDRAWSCROLLBARS;
            }
        }
        client_update(id, |c| c.flags |= add);
        return;
    }

    // Unfreeze the tty and turn off the cursor.
    log_client_redraw(id, format_args!("redraw needed"));
    let Some(tflags) = client_update(id, |c| {
        let tflags =
            c.tty.flags & (tty_flags::TTY_BLOCK | tty_flags::TTY_FREEZE | tty_flags::TTY_NOCURSOR);
        c.tty.flags = (c.tty.flags & !(tty_flags::TTY_BLOCK | tty_flags::TTY_FREEZE))
            | tty_flags::TTY_NOCURSOR;
        tflags
    }) else {
        return;
    };

    // If not redrawing the entire window, check whether each pane needs to
    // be redrawn.
    if !client_flags_now(id).intersects(client_flag::REDRAWWINDOW) {
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            let Some(pane_flags) = with_state(|st| st.panes.with(wp, |p| p.flags)) else {
                continue;
            };
            if pane_flags.intersects(window_pane_flags::PANE_REDRAW) {
                log_debug!("{}: redraw pane %{}", "server_client_check_redraw", wp.0);
                redraw_pane_id(id, wp);
            } else if pane_flags.intersects(window_pane_flags::PANE_REDRAWSCROLLBAR)
                || client_flags_now(id).intersects(client_flag::REDRAWSCROLLBARS)
            {
                log_debug!(
                    "{}: redraw scrollbar %{}",
                    "server_client_check_redraw",
                    wp.0
                );
                redraw_pane_scrollbar_id(id, wp);
            }
        }
    }

    // Set titles etc and do the redraw if there are redraw flags (and we
    // aren't here just to redraw panes).
    if client_flags_now(id).intersects(CLIENT_ALLREDRAWFLAGS) {
        if s.and_then(|s| session_number_option(s, "set-titles"))
            .is_some_and(|set_titles| set_titles != 0)
        {
            server_client_set_title(id);
            server_client_set_path(id);
        }
        server_client_set_progress_bar(id);
        redraw_screen_id(id);
    }

    // Put the tty back how it was, then all the redraw flags can be cleared. Also record how many
    // bytes were written.
    let redraw = client_update(id, |c| {
        c.tty.flags = (c.tty.flags & !tty_flags::TTY_NOCURSOR) | (tflags & tty_flags::TTY_NOCURSOR);
        tty_update_mode(&mut c.tty, mode, None);
        c.tty.flags = (c.tty.flags
            & !(tty_flags::TTY_BLOCK | tty_flags::TTY_FREEZE | tty_flags::TTY_NOCURSOR))
            | tflags;

        c.flags &=
            !(CLIENT_ALLREDRAWFLAGS | client_flag::REDRAWSCROLLBARS | client_flag::STATUSFORCE);
        c.redraw = c.tty.out_len();
        c.redraw
    });
    if let Some(redraw) = redraw {
        log_client_redraw(id, format_args!("redraw added {redraw} bytes"));
    }
}

/// Set client title. The title is expanded with no client borrowed: the expansion reads the client
/// by its ID.
pub fn server_client_set_title(id: ClientId) {
    let Some(s) = with_client(id, client_session_id).flatten() else {
        return;
    };
    let Some(template) = session_string_option(s, "set-titles-string") else {
        return;
    };

    let title = {
        let mut ft = FormatTree::new(Some(id), None, FORMAT_NONE, format_flags::empty());
        ft.defaults(Some(id), None, None, None);
        // The title is a C string: it ends at its first NUL byte.
        ft.expand_time(until_nul(&template))
    };
    let text = until_nul(&title);
    client_update(id, |c| {
        if c.title.as_deref() != Some(text) {
            c.title = Some(text.into());
            tty_set_title(&mut c.tty, text);
        }
    });
}

/// Set client path: the path of the active pane of the current window, or "".
pub fn server_client_set_path(id: ClientId) {
    let Some(wp) = client_window(id).and_then(window_active_id) else {
        return;
    };
    let Some(path) = with_state(|st| {
        st.panes.with(wp, |p| {
            p.base
                .path
                .as_deref()
                .map_or_else(Vec::new, |path| path.to_bytes().to_vec())
        })
    }) else {
        return;
    };
    client_update(id, |c| {
        if c.path.as_deref() != Some(&path[..]) {
            c.path = Some(path.as_slice().into());
            tty_set_path(&mut c.tty, &path);
        }
    });
}

/// Set client progress bar: the one of the active pane of the current window.
fn server_client_set_progress_bar(id: ClientId) {
    let Some(wp) = client_window(id).and_then(window_active_id) else {
        return;
    };
    let Some(pane_pb) = with_state(|st| st.panes.with(wp, |p| p.base.progress_bar)) else {
        return;
    };
    client_update(id, |c| {
        if pane_pb.state == c.progress_bar.state && pane_pb.progress == c.progress_bar.progress {
            return;
        }
        c.progress_bar = pane_pb;
        tty_set_progress_bar(&mut c.tty, c.progress_bar);
    });
}

/// Dispatch a message from a client. `msg` is none when the peer of the client is lost or has an
/// error. A client that is gone gets nothing (C would use the freed client).
#[expect(unsafe_code)]
pub fn server_client_dispatch(id: ClientId, msg: Option<&mut Imsg>) {
    let Some(flags) = with_client(id, |c| c.flags) else {
        return;
    };
    if flags.intersects(client_flag::DEAD) {
        return;
    }

    let Some(msg) = msg else {
        // SAFETY: the pointer is the one of a client in the table, which is not freed while it is
        // in the table.
        unsafe { server_client_lost(client_ptr_any(id)) };
        return;
    };

    server_client_dispatch_message(id, msg);

    // The fd of a message that nobody took stays open, as in tmux 3.8.
    if let Some(fd) = msg.fd.take() {
        let _ = std::os::fd::IntoRawFd::into_raw_fd(fd);
    }
}

/// Handle a message of a client (see `server_client_dispatch`).
fn server_client_dispatch_message(id: ClientId, msg: &mut Imsg) {
    let datalen = msg.data.len();

    // A type which is not known is ignored, as for the types handled elsewhere.
    let Ok(type_) = msgtype::try_from(msg.hdr.type_) else {
        return;
    };
    // A message which is not valid disconnects the client, the server does not exit.
    let valid = match type_ {
        msgtype::MSG_IDENTIFY_CLIENTPID
        | msgtype::MSG_IDENTIFY_CWD
        | msgtype::MSG_IDENTIFY_ENVIRON
        | msgtype::MSG_IDENTIFY_FEATURES
        | msgtype::MSG_IDENTIFY_FLAGS
        | msgtype::MSG_IDENTIFY_LONGFLAGS
        | msgtype::MSG_IDENTIFY_STDIN
        | msgtype::MSG_IDENTIFY_STDOUT
        | msgtype::MSG_IDENTIFY_TERM
        | msgtype::MSG_IDENTIFY_TERMINFO
        | msgtype::MSG_IDENTIFY_TTYNAME
        | msgtype::MSG_IDENTIFY_DONE => server_client_dispatch_identify(id, msg) == 0,
        msgtype::MSG_COMMAND => server_client_dispatch_command(id, msg) == 0,
        msgtype::MSG_RESIZE => {
            datalen == 0 && {
                server_client_dispatch_resize(id);
                true
            }
        }
        msgtype::MSG_EXITING => {
            datalen == 0 && {
                server_client_dispatch_exiting(id);
                true
            }
        }
        msgtype::MSG_WAKEUP | msgtype::MSG_UNLOCK => {
            datalen == 0 && {
                server_client_dispatch_wakeup(id);
                true
            }
        }
        msgtype::MSG_SHELL => datalen == 0 && server_client_dispatch_shell(id) == 0,
        msgtype::MSG_WRITE_READY => file_write_ready(id, &msg.data) == 0,
        msgtype::MSG_WRITE_DONE => file_write_done(id, &msg.data) == 0,
        msgtype::MSG_READ => file_read_data(id, &msg.data) == 0,
        msgtype::MSG_READ_DONE => file_read_done(id, &msg.data) == 0,
        _ => true,
    };
    if valid {
        return;
    }

    log_debug!(
        "client {:p} invalid message type {}",
        client_ptr_any(id),
        msg.hdr.type_
    );
    client_kill(id);
}

/// Queue a message with no fd for the peer of a client: 0, or -1 when it is not queued. A client
/// that is gone or has no peer gets nothing.
pub(crate) fn client_send(c: ClientId, type_: msgtype, data: &[u8]) -> i32 {
    let Some(peer) = with_client(c, |c| c.peer).flatten() else {
        return -1;
    };
    proc_send_id(peer, type_, None, data).map_or(-1, |()| 0)
}

/// Make the peer of a client bad. A client that is gone or has no peer has nothing to kill.
fn client_kill(c: ClientId) {
    if let Some(peer) = with_client(c, |c| c.peer).flatten() {
        proc_kill_peer_id(peer);
    }
}

/// The client has a new size: a control client has none, so it is left as it is.
#[expect(unsafe_code)]
fn server_client_dispatch_resize(id: ClientId) {
    if with_client(id, |c| c.flags.intersects(client_flag::CONTROL)).unwrap_or(true) {
        return;
    }

    server_client_update_latest(id);
    // The tty calls no server code.
    let Some((old_sx, old_sy)) = client_update(id, |c| {
        let old = (c.tty.sx, c.tty.sy);
        tty_resize(c);
        tty_repeat_requests(&mut c.tty, false);
        old
    }) else {
        return;
    };
    recalculate_sizes();
    if let Some((ops, popup)) = with_client(id, |c| c.tty.overlay).flatten() {
        (ops.resize)(popup);
    }
    server_redraw_client_id(id);
    if with_client(id, |c| c.session.is_some()).unwrap_or(false) {
        let c = client_ptr_any(id);
        // SAFETY: `c` is the pointer of a client in the table, and no scope is open.
        unsafe { server_client_fire_resized(c, old_sx, old_sy) };
    }
}

/// The client is exiting: it leaves its session, its terminal is closed, and it is told.
fn server_client_dispatch_exiting(id: ClientId) {
    server_client_set_session_id(id, None);
    recalculate_sizes();
    // The tty closes in a scope: it calls no server code.
    client_update(id, tty_close);
    client_send(id, msgtype::MSG_EXITED, &[]);
}

/// The client is back from a suspend: its terminal starts again.
fn server_client_dispatch_wakeup(id: ClientId) {
    let Some((suspended, has_fd, session)) = with_client(id, |c| {
        (
            c.flags.intersects(client_flag::SUSPENDED),
            c.fd.is_some(),
            client_session_id(c),
        )
    }) else {
        return;
    };
    if !suspended {
        return;
    }
    with_state(|st| {
        st.clients
            .with_mut_any(id, |c| c.flags &= !client_flag::SUSPENDED)
    });

    // The client has exited already.
    let Some(session) = session.filter(|_| has_fd) else {
        return;
    };

    let Some(now) = now() else {
        fatal("gettimeofday failed");
    };
    client_update(id, |c| c.activity_time = now);

    // The tty starts in a scope: it calls no server code.
    client_update(id, tty_start_tty);
    server_redraw_client_id(id);
    recalculate_sizes();

    let activity = with_client(id, |c| c.activity_time);
    session_update_activity_id(session, activity);
}

/// Callback when command is not allowed.
fn server_client_read_only(item: CmdqItemId) -> cmd_retval {
    cmdq_error_id!(item, "client is read-only");
    cmd_retval::CMD_RETURN_ERROR
}

/// Callback for default command.
fn server_client_default_command(item: CmdqItemId) -> cmd_retval {
    let Some(c) = cmdq_get_client_id(item) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(cmdlist) = options_read(&[OptionsOwner::Server], |sets| {
        sets.first()
            .and_then(|oo| oo.command("default-client-command"))
    })
    .flatten() else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let read_only = with_client(c, |c| c.flags.intersects(client_flag::READONLY)).unwrap_or(false);
    let new_item = if read_only && !cmdlist.all_have(cmd_flag::CMD_READONLY) {
        cmdq_new_callback("server_client_read_only", server_client_read_only)
    } else {
        cmdq_new_commands(&cmdlist, None)
    };
    cmdq_insert_after_id(item, new_item);
    cmd_retval::CMD_RETURN_NORMAL
}

/// Callback when command is done.
#[expect(unsafe_code)]
fn server_client_command_done(item: CmdqItemId) -> cmd_retval {
    let Some(id) = cmdq_get_client_id(item) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(flags) = with_client(id, |c| c.flags) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if !flags.intersects(client_flag::ATTACHED) {
        with_state(|st| {
            st.clients
                .with_mut_any(id, |c| c.flags |= client_flag::EXIT)
        });
    } else if !flags.intersects(client_flag::EXIT) {
        let c = client_ptr_any(id);
        // SAFETY: `c` is the pointer of a client in the table.
        unsafe {
            if flags.intersects(client_flag::CONTROL) {
                control_ready(c);
            }
            tty_send_requests(&mut (*c).tty);
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Handle command message. Returns 0, or -1 if the message is not valid.
fn server_client_dispatch_command(id: ClientId, msg: &Imsg) -> i32 {
    if with_client(id, |c| c.flags.intersects(client_flag::EXIT)).unwrap_or(true) {
        return 0;
    }

    // The data is the number of arguments and then the arguments as C strings.
    let Some((head, args)) = msg.data.split_first_chunk::<{ size_of::<msg_command>() }>() else {
        return -1;
    };
    let argc = i32::from_ne_bytes(*head);
    if args.last().is_some_and(|&last| last != b'\0') {
        return -1;
    }

    let parsed = argv_unpack(&mut args.to_vec(), argc)
        .map_err(|_| b"command too long".to_vec())
        .and_then(|argv| {
            if argv.is_empty() {
                return Ok(cmdq_new_callback(
                    "server_client_default_command",
                    server_client_default_command,
                ));
            }
            let values: Vec<args_value> = argv.iter().map(|arg| args_value::string(arg)).collect();
            let cmdlist = cmd_parse_arguments(&values, None)?;
            let read_only =
                with_client(id, |c| c.flags.intersects(client_flag::READONLY)).unwrap_or(false);
            Ok(if read_only && !cmdlist.all_have(cmd_flag::CMD_READONLY) {
                cmdq_new_callback("server_client_read_only", server_client_read_only)
            } else {
                cmdq_new_commands(&cmdlist, None)
            })
        });

    match parsed {
        Ok(new_item) => {
            cmdq_append_id(Some(id), new_item);
            cmdq_append_id(
                Some(id),
                cmdq_new_callback("server_client_command_done", server_client_command_done),
            );
        }
        Err(cause) => {
            let error = cmdq_new_callback("cmdq_error_callback", move |item| {
                cmdq_error_bytes_id(item, &cause);
                cmd_retval::CMD_RETURN_NORMAL
            });
            cmdq_append_id(Some(id), error);
            with_state(|st| {
                st.clients
                    .with_mut_any(id, |c| c.flags |= client_flag::EXIT)
            });
        }
    }
    0
}

/// A message of the identification of a client, checked: the numbers and the strings that it
/// carries. A string is the bytes before the first NUL.
enum Identify<'a> {
    Features(i32),
    Flags(u64),
    Term(&'a [u8]),
    Terminfo(&'a [u8]),
    TtyName(&'a [u8]),
    Cwd(&'a [u8]),
    Environ(&'a [u8]),
    Stdin,
    Stdout,
    ClientPid(i32),
    Done,
    /// A type that is not an identify message: it is ignored.
    Other,
}

/// Check an identify message and read what it carries. None if the message is not valid.
fn identify_parse(type_: u32, data: &[u8]) -> Option<Identify<'_>> {
    // The data of a string ends with a NUL: it is not empty, and its last byte is the NUL.
    let string = || {
        data.last()
            .is_some_and(|&last| last == b'\0')
            .then(|| until_nul(data))
    };
    let number = |size: usize| (data.len() == size).then_some(data);
    let none = || data.is_empty().then_some(());

    Some(match msgtype::try_from(type_) {
        Ok(msgtype::MSG_IDENTIFY_FEATURES) => Identify::Features(i32::from_ne_bytes(
            number(size_of::<i32>())?.try_into().ok()?,
        )),
        // The flags are a number of 32 bits that C widens with its sign.
        Ok(msgtype::MSG_IDENTIFY_FLAGS) => {
            Identify::Flags(i32::from_ne_bytes(number(size_of::<i32>())?.try_into().ok()?) as u64)
        }
        Ok(msgtype::MSG_IDENTIFY_LONGFLAGS) => Identify::Flags(u64::from_ne_bytes(
            number(size_of::<u64>())?.try_into().ok()?,
        )),
        Ok(msgtype::MSG_IDENTIFY_TERM) => Identify::Term(string()?),
        Ok(msgtype::MSG_IDENTIFY_TERMINFO) => Identify::Terminfo(string()?),
        Ok(msgtype::MSG_IDENTIFY_TTYNAME) => Identify::TtyName(string()?),
        Ok(msgtype::MSG_IDENTIFY_CWD) => Identify::Cwd(string()?),
        Ok(msgtype::MSG_IDENTIFY_STDIN) => {
            none()?;
            Identify::Stdin
        }
        Ok(msgtype::MSG_IDENTIFY_STDOUT) => {
            none()?;
            Identify::Stdout
        }
        Ok(msgtype::MSG_IDENTIFY_ENVIRON) => Identify::Environ(string()?),
        Ok(msgtype::MSG_IDENTIFY_CLIENTPID) => Identify::ClientPid(i32::from_ne_bytes(
            number(size_of::<i32>())?.try_into().ok()?,
        )),
        Ok(msgtype::MSG_IDENTIFY_DONE) => Identify::Done,
        _ => Identify::Other,
    })
}

/// Handle identify message. Returns 0, or -1 if the message is not valid.
fn server_client_dispatch_identify(id: ClientId, msg: &mut Imsg) -> i32 {
    match with_client(id, |c| c.flags.intersects(client_flag::IDENTIFIED)) {
        Some(false) => {}
        _ => return -1,
    }

    let Some(identify) = identify_parse(msg.hdr.type_, &msg.data) else {
        return -1;
    };

    // The string of the directory is checked outside the scope of the client.
    let cwd = match identify {
        Identify::Cwd(text) => Some(identify_cwd(text)),
        _ => None,
    };
    // The client owns the descriptor of the message from here.
    let fd = match identify {
        Identify::Stdin | Identify::Stdout => msg.fd.take().map(Box::new),
        _ => None,
    };

    with_state(|st| {
        st.clients.with_mut_any(id, |c| match identify {
            Identify::Features(features) => c.term_features |= features,
            Identify::Flags(bits) => c.flags |= client_flag::from_bits_truncate(bits),
            Identify::Term(text) => c.term_name = Some(text.into()),
            Identify::Terminfo(text) => {
                let mut caps = c.term_caps.take().map_or_else(Vec::new, Vec::from);
                caps.push(text.into());
                c.term_caps = Some(caps.into_boxed_slice());
            }
            Identify::TtyName(text) => c.ttyname = Some(text.into()),
            Identify::Cwd(_) => c.cwd = cwd.map(Into::into),
            // A second message closes the earlier descriptor. tmux 3.8 overwrites it and leaks it.
            Identify::Stdin => c.fd = fd,
            Identify::Stdout => c.out_fd = fd,
            Identify::Environ(text) => {
                if let Some(env) = &mut c.environ {
                    env.put(text, environ_flags::empty());
                }
            }
            Identify::ClientPid(pid) => {
                c.pid = pid;
                log_debug!(
                    "client {:p} IDENTIFY_CLIENTPID {}",
                    std::ptr::from_ref(c),
                    c.pid
                );
            }
            Identify::Done | Identify::Other => {}
        })
    });

    if matches!(identify, Identify::Done) {
        server_client_identify_done(id);
    }
    0
}

/// The directory that a client gives: it, if it can be entered, else the home directory, else the
/// root.
#[expect(unsafe_code)]
fn identify_cwd(text: &[u8]) -> Vec<u8> {
    // SAFETY: `path` is a C string for the call.
    let enter = CString::new(text)
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0);
    if enter {
        text.to_vec()
    } else if let Some(home) = find_home() {
        home.to_bytes().to_vec()
    } else {
        b"/".to_vec()
    }
}

/// The end of the identification: the client gets its name and its terminal, and the first client
/// loads the configuration.
#[expect(unsafe_code)]
fn server_client_identify_done(id: ClientId) {
    let name_set = with_state(|st| {
        st.clients.with_mut_any(id, |c| {
            c.flags |= client_flag::IDENTIFIED;

            if c.term_name.as_deref().is_none_or(<[u8]>::is_empty) {
                c.term_name = Some(Box::from(*b"unknown"));
            }

            // Other code compares the name of the terminal, so it is never null (C 3.8 allows
            // null).
            let ttyname = c.ttyname.get_or_insert_default();
            c.name = Some(if ttyname.is_empty() {
                format!("client-{}", c.pid).into_bytes().into_boxed_slice()
            } else {
                ttyname.clone()
            });
        })
    });
    if name_set.is_none() {
        return;
    }

    let c = client_ptr_any(id);
    // SAFETY: `c` is the pointer of a client in the table. These functions are old code that holds
    // the pointer.
    unsafe {
        if (*c).flags.intersects(client_flag::CONTROL) {
            control_start(c);
        } else if (*c).fd.is_some() {
            if tty_init(&mut *c).is_err() {
                drop((*c).fd.take());
            } else {
                tty_resize(&mut *c);
                (*c).flags |= client_flag::TERMINAL;
            }
            drop((*c).out_fd.take());
        }
    }
    let flags = with_client(id, |c| c.flags).unwrap_or_else(client_flag::empty);
    if flags.intersects(client_flag::CONTROL | client_flag::TERMINAL) {
        events_fire_client("client-created", id);
    }

    // If pasting has taken too long, turn it off. (As in C 3.8 this runs only when the client
    // is identified, when it cannot be pasting yet.)
    with_state(|st| {
        st.clients.with_mut_any(id, |c| {
            if c.flags
                .intersects(client_flag::BRACKETPASTING | client_flag::ASSUMEPASTING)
                && current_time() - c.paste_time > CLIENT_PASTE_TIME_LIMIT
            {
                log_debug!("{}: paste time limit exceeded", _b(client_name_of(&c.name)));
                c.flags &= !(client_flag::BRACKETPASTING | client_flag::ASSUMEPASTING);
            }
        })
    });

    // If this is the first client, load configuration files. Any later
    // clients are allowed to continue with their command even if the
    // config has not been loaded - they might have been run from inside it
    if !with_client(id, |c| c.flags.intersects(client_flag::EXIT)).unwrap_or(true)
        && !CFG_FINISHED.load(atomic::Ordering::Acquire)
        && with_state(|s| s.clients.next_live(None)).map(|(first, _)| first) == Some(id)
    {
        start_cfg();
    }
}

/// Handle shell message. Returns 0, or -1 if the message is not valid.
fn server_client_dispatch_shell(id: ClientId) -> i32 {
    let mut shell = options_global_s_string("default-shell");
    if !checkshell_bytes(&shell) {
        shell = _PATH_BSHELL_STR.as_bytes().to_vec();
    }
    // The shell is sent as a C string.
    shell.push(b'\0');
    client_send(id, msgtype::MSG_SHELL, &shell);

    client_kill(id);
    0
}

/// Get client flags. This is only flags useful to show to users.
///
/// The text is at most about 140 bytes, so the 255 bytes that C keeps never cut it.
pub fn server_client_get_flags(c: &client) -> Vec<u8> {
    let mut flags = String::new();
    for (flag, name) in [
        (client_flag::ATTACHED, "attached"),
        (client_flag::FOCUSED, "focused"),
        (client_flag::CONTROL, "control-mode"),
        (client_flag::IGNORESIZE, "ignore-size"),
        (client_flag::NO_DETACH_ON_DESTROY, "no-detach-on-destroy"),
        (client_flag::CONTROL_NOOUTPUT, "no-output"),
        (client_flag::CONTROL_WAITEXIT, "wait-exit"),
        (client_flag::CONTROL_NEWLAYOUTS, "new-layouts"),
    ] {
        if c.flags.intersects(flag) {
            flags.push_str(name);
            flags.push(',');
        }
    }
    if c.flags.intersects(client_flag::CONTROL_PAUSEAFTER) {
        flags.push_str(&format!("pause-after={},", c.pause_age / 1000));
    }
    for (flag, name) in [
        (client_flag::READONLY, "read-only"),
        (client_flag::SUSPENDED, "suspended"),
        (client_flag::UTF8, "UTF-8"),
    ] {
        if c.flags.intersects(flag) {
            flags.push_str(name);
            flags.push(',');
        }
    }
    flags.pop();
    flags.into_bytes()
}

/// Print to a client.
#[expect(unsafe_code)]
pub unsafe fn server_client_print(c: *mut client, parse: i32, evb: *mut evbuffer) {
    unsafe {
        let data = EVBUFFER_DATA(evb);
        let mut size = EVBUFFER_LENGTH(evb);
        let msg: *mut u8;

        'out: {
            if parse == 0 {
                // SAFETY: the evbuffer owns size bytes at data.
                let bytes: &[u8] = if size == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(data.cast::<u8>(), size)
                };
                msg = xstrdup_bytes(&utf8_stravis(
                    bytes,
                    vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_NOSLASH,
                ))
                .as_ptr();
            } else if size == 0 {
                msg = c!("").cast_mut();
            } else {
                if *EVBUFFER_DATA(evb).add(size - 1) != b'\0' {
                    evbuffer_add(evb, c!("").cast(), 1);
                }
                // Read the data after the add, which can move it.
                msg = EVBUFFER_DATA(evb).cast();
            }
            log_debug!("server_client_print: {}", _s(msg));

            if c.is_null() {
                break 'out;
            }

            if (*c).session.is_none() || (*c).flags.intersects(client_flag::CONTROL) {
                if !(*c).flags.intersects(client_flag::UTF8) {
                    let sanitized = utf8_sanitize(CStr::from_ptr(msg.cast()).to_bytes());
                    if (*c).flags.intersects(client_flag::CONTROL) {
                        control_write!(c, "{}", _b(&sanitized));
                    } else {
                        file_vprint_id(client_id_of(c), format_args!("{}\n", _b(&sanitized)));
                    }
                } else {
                    // SAFETY: msg is NUL-terminated (checked above) and the bytes are written as they are.
                    let mut line = CStr::from_ptr(msg.cast()).to_bytes().to_vec();
                    if (*c).flags.intersects(client_flag::CONTROL) {
                        control_write_bytes(c, &line);
                    } else {
                        line.push(b'\n');
                        file_print_bytes(client_id_of(c), &line);
                    }
                }
                break 'out;
            }

            let wp = (*(*(*(*c).session_ptr()).curw_ptr()).window_ptr()).active_ptr();
            if window_pane_mode_first_of(wp, &raw const WINDOW_VIEW_MODE).is_null() {
                window_pane_set_mode(
                    wp,
                    null_mut(),
                    &raw const WINDOW_VIEW_MODE,
                    None,
                    null_mut(),
                    null_mut(),
                );
            }
            let pane = pane_id_of(wp);
            if parse != 0 {
                // The bytes go to the input parser as they are: a byte that is not valid UTF-8
                // shows as U+FFFD, as in tmux 3.8.
                loop {
                    let line =
                        evbuffer_readln(evb, null_mut(), evbuffer_eol_style::EVBUFFER_EOL_LF);
                    if line.is_null() {
                        break;
                    }
                    window_copy_add_bytes(pane, CStr::from_ptr(line.cast()).to_bytes());
                    free_(line);
                }

                size = EVBUFFER_LENGTH(evb);
                if size != 0 {
                    // SAFETY: the evbuffer owns size bytes at its data.
                    let rest = std::slice::from_raw_parts(EVBUFFER_DATA(evb).cast::<u8>(), size);
                    window_copy_add_bytes(pane, until_nul(rest));
                }
            } else {
                window_copy_add_args(pane, false, format_args!("{}", _s(msg)));
            }
        } // out:
        if parse == 0 {
            free_(msg);
        }
    }
}

/// Update the theme colours of a client from the server options. A client that is gone is left
/// alone. The client is borrowed for each write of a colour, not while a format is expanded: the
/// expansion reads the client by its ID.
pub fn server_client_update_theme_colours(id: ClientId) {
    let option = options_global_number("theme");
    if option == 1 {
        client_update(id, |c| {
            for (i, colour) in c
                .tty
                .theme_colours
                .iter_mut()
                .enumerate()
                .take(COLOUR_THEME_COUNT)
            {
                *colour = colour_theme_terminal_colour(i as u32);
            }
        });
        return;
    }

    let Some((mut theme, bg)) = with_client(id, |c| (c.tty.theme, c.tty.bg)) else {
        return;
    };
    let mut ft = FormatTree::new(Some(id), None, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
    ft.defaults(Some(id), None, None, None);

    // Without a theme report from the terminal, use the theme of its background colour.
    if theme == client_theme::THEME_UNKNOWN {
        theme = colour_totheme(bg);
    }
    match option {
        2 => theme = client_theme::THEME_LIGHT,
        3 => theme = client_theme::THEME_DARK,
        _ => (),
    }
    for i in 0..COLOUR_THEME_COUNT {
        client_update(id, |c| c.tty.theme_colours[i] = 8);
        let Some(name) = colour_theme_option(i as u32, theme) else {
            continue;
        };
        let value = CString::new(options_global_string(name)).unwrap_or_default();
        // The expanded text is a C string: it ends at its first NUL byte.
        let expanded = ft.expand(value.to_bytes());
        let colour = colour_fromstring(&String::from_utf8_lossy(until_nul(&expanded)));
        if colour == -1 || colour & COLOUR_FLAG_THEME != 0 {
            continue;
        }
        client_update(id, |c| c.tty.theme_colours[i] = colour);
    }
}

/// A client terminal has reported its theme.
fn server_client_report_theme(id: ClientId, theme: client_theme) {
    let Some(old) = with_client(id, |c| c.tty.theme) else {
        return;
    };

    // The theme is set before the event fires: a hook reads it.
    if theme == client_theme::THEME_LIGHT {
        client_update(id, |c| c.tty.theme = client_theme::THEME_LIGHT);
        events_fire_client("client-light-theme", id);
    } else {
        client_update(id, |c| c.tty.theme = client_theme::THEME_DARK);
        events_fire_client("client-dark-theme", id);
    }

    // If the theme has changed, update the theme colours and redraw the client.
    if with_client(id, |c| c.tty.theme != old) == Some(true) {
        server_client_update_theme_colours(id);
        client_update(id, |c| {
            if c.tty.flags.intersects(tty_flags::TTY_OPENED) {
                tty_invalidate(&mut c.tty);
            }
        });
        server_redraw_client_id(id);
    }

    // Request foreground and background colour again. Don't forward 2031 to panes until a
    // response is received.
    client_update(id, |c| tty_repeat_requests(&mut c.tty, true));
}

#[cfg(test)]
#[expect(unsafe_code)]
mod tests {
    use super::*;
    use crate::compat::imsg::{IMSG_HEADER_SIZE, ImsgHdr};

    /// The ranges of the line `py`, from `px` for `nx` cells, outside of an overlay at 10,5 of
    /// 20x3 cells, as (start, length) pairs.
    fn overlay_range(px: u32, py: u32, nx: u32) -> Vec<(u32, u32)> {
        let mut r = visible_ranges::default();
        server_client_overlay_range(10, 5, 20, 3, px, py, nx, &mut r);
        r.ranges.iter().map(|rr| (rr.px, rr.nx)).collect()
    }

    /// The position (x, y) of a mouse event after `mouse_to_window` with the status lines at
    /// `statusat` (`statuslines` of them) and the window scrolled by (ox, oy).
    fn to_window(x: u32, y: u32, statusat: i32, statuslines: u32, ox: u32, oy: u32) -> (u32, u32) {
        // SAFETY: an all-zero mouse event is valid.
        let mut m: mouse_event = unsafe { zeroed() };
        (m.x, m.y, m.statusat, m.statuslines) = (x, y, statusat, statuslines);
        mouse_to_window(&mut m, ox, oy);
        (m.x, m.y)
    }

    /// A new client has the state that all zero bytes had, and the values that a client that has
    /// just connected gets (one reference, the focus, 80x24 cells, 8 for each theme colour, no
    /// click pane, and an environment with no variables).
    #[test]
    fn a_new_client_is_blank_except_for_what_a_connected_client_gets() {
        let c = client::new(7);
        assert_eq!((c.id, c.references), (7, 1));
        assert!(c.flags == client_flag::FOCUSED);
        assert_eq!(c.click_wp, -1);
        assert!(c.environ.is_some());
        assert_eq!((c.tty.sx, c.tty.sy), (80, 24));
        assert_eq!(c.tty.theme_colours, [8; COLOUR_THEME_COUNT]);
        assert!(c.tty.theme == client_theme::THEME_UNKNOWN);
        assert!(c.creation_time.tv_sec > 0);
        assert_eq!(
            (c.activity_time.tv_sec, c.activity_time.tv_usec),
            (c.creation_time.tv_sec, c.creation_time.tv_usec)
        );
        assert_eq!(
            (c.last_activity_time.tv_sec, c.last_activity_time.tv_usec),
            (0, 0)
        );

        // None, off or 0.
        assert!(c.name.is_none() && c.user.is_none() && c.title.is_none() && c.path.is_none());
        assert!(c.cwd.is_none() && c.term_name.is_none() && c.term_type.is_none());
        assert!(c.term_caps.is_none() && c.ttyname.is_none() && c.message_string.is_none());
        assert!(c.exit_session.is_none() && c.exit_message.is_none());
        assert!(c.peer.is_none() && c.fd.is_none() && c.out_fd.is_none());
        assert!(c.session.is_none() && c.last_session.is_none() && c.pan_window.is_none());
        assert!(c.keytable.is_none() && c.prompt_id.is_none() && c.control_state.is_none());
        assert!(c.redraw_scene.is_none() && c.files.is_empty());
        assert_eq!(
            (c.pid, c.retval, c.redraw, c.last_key, c.paste_time),
            (0, 0, 0, 0, 0)
        );
        assert_eq!((c.term_features, c.term_nofeatures), (0, 0));
        assert_eq!((c.pan_ox, c.pan_oy, c.pause_age), (0, 0, 0));
        assert_eq!(
            (c.click_loc, c.click_button, c.source_file_depth),
            (0, 0, 0)
        );
        assert_eq!((c.message_ignore_keys, c.message_ignore_styles), (0, 0));
        assert!(matches!(c.exit_type, exit_type::CLIENT_EXIT_RETURN));
        assert!(matches!(c.exit_msgtype, msgtype::MSG_ZERO));
        assert_eq!(
            c.progress_bar.state,
            progress_bar_state::PROGRESS_BAR_HIDDEN
        );
        assert_eq!(c.progress_bar.progress, 0);
        assert!(!c.click_event.valid);
        assert!(c.status.pushed.is_none() && c.status.references == 0);
        assert_eq!(c.status.prompt_cx, 0);
        assert!(
            c.status
                .entries
                .iter()
                .all(|e| e.expanded.is_none() && e.ranges.is_none())
        );
        for timer in [
            &c.repeat_timer,
            &c.click_timer,
            &c.exit_timer,
            &c.cycle_timer,
            &c.message_timer,
            &c.status.timer,
        ] {
            assert!(!timer.initialized());
        }
    }

    #[test]
    fn a_menu_mouse_position_is_in_the_window_cells() {
        const GONE: (u32, u32) = (u32::MAX, u32::MAX);
        // No status line: the window is scrolled by the offset.
        assert_eq!(to_window(4, 6, -1, 0, 2, 3), (6, 9));
        // The status line at the top takes the first rows; a click on it is outside.
        assert_eq!(to_window(4, 0, 0, 1, 2, 3), GONE);
        assert_eq!(to_window(4, 1, 0, 1, 2, 3), (6, 3));
        assert_eq!(to_window(4, 3, 0, 2, 0, 0), (4, 1));
        // The status line at the bottom: a click on it is outside, the rows above are the window.
        assert_eq!(to_window(4, 23, 23, 1, 2, 3), GONE);
        assert_eq!(to_window(4, 22, 23, 1, 2, 3), (6, 25));
    }

    #[test]
    fn a_menu_mouse_position_is_after_the_sidebar() {
        // SAFETY: an all-zero mouse event is valid.
        let mut m: mouse_event = unsafe { zeroed() };
        (m.x, m.y, m.statusat, m.statuslines, m.sidebar) = (30, 6, 0, 1, 26);
        mouse_to_window(&mut m, 2, 3);
        assert_eq!((m.x, m.y), (6, 8));
        // A position in the sidebar is outside the window, as a status line is.
        (m.x, m.y, m.sidebar) = (25, 6, 26);
        mouse_to_window(&mut m, 2, 3);
        assert_eq!((m.x, m.y), (u32::MAX, u32::MAX));
    }

    #[test]
    fn overlay_range_other_line_is_all_visible() {
        assert_eq!(overlay_range(0, 4, 80), [(0, 80)]);
        assert_eq!(overlay_range(0, 8, 80), [(0, 80)]);
    }

    #[test]
    fn overlay_range_splits_in_two_around_the_overlay() {
        assert_eq!(overlay_range(0, 5, 80), [(0, 10), (30, 50)]);
        assert_eq!(overlay_range(0, 7, 80), [(0, 10), (30, 50)]);
        // Next to the overlay on each side.
        assert_eq!(overlay_range(5, 6, 30), [(5, 5), (30, 5)]);
    }

    #[test]
    fn overlay_range_keeps_empty_ranges() {
        // Entirely left of the overlay: nothing on the right.
        assert_eq!(overlay_range(2, 5, 6), [(2, 6), (0, 0)]);
        // Entirely right of the overlay: nothing on the left.
        assert_eq!(overlay_range(40, 5, 6), [(0, 0), (40, 6)]);
        // Entirely under the overlay.
        assert_eq!(overlay_range(12, 5, 6), [(0, 0), (0, 0)]);
        // Ends where the overlay starts, starts where it ends.
        assert_eq!(overlay_range(4, 5, 6), [(4, 6), (0, 0)]);
        assert_eq!(overlay_range(30, 5, 4), [(0, 0), (30, 4)]);
    }

    #[test]
    fn overlay_range_does_not_overflow() {
        assert_eq!(
            overlay_range(0, 5, u32::MAX),
            [(0, 10), (30, u32::MAX - 30)]
        );
        let mut r = visible_ranges::default();
        server_client_overlay_range(u32::MAX, 0, u32::MAX, 0, 1, 1, 1, &mut r);
        assert_eq!(r.ranges.len(), 1);
    }

    #[test]
    fn ranges_is_empty_when_no_range_has_cells() {
        let mut r = visible_ranges::default();
        assert!(server_client_ranges_is_empty(&r));
        server_client_overlay_range(10, 5, 20, 3, 12, 5, 6, &mut r);
        assert!(server_client_ranges_is_empty(&r));
        server_client_overlay_range(10, 5, 20, 3, 8, 5, 6, &mut r);
        assert!(!server_client_ranges_is_empty(&r));
    }

    /// A message with `data`.
    fn message(type_: u32, data: &[u8]) -> Imsg {
        Imsg {
            hdr: ImsgHdr {
                type_,
                len: (IMSG_HEADER_SIZE + data.len()) as u32,
                peerid: 0,
                pid: 0,
            },
            fd: None,
            data: data.to_vec(),
        }
    }

    /// Make an imsg header of `type_` with no data, and dispatch it to a blank client.
    fn dispatch_no_data(type_: u32) {
        let c = blank_client();
        server_client_dispatch(c.key, Some(&mut message(type_, &[])));
    }

    #[test]
    fn unknown_message_type_is_ignored() {
        dispatch_no_data(4000);
        dispatch_no_data(0xffff_ffff);
    }

    /// A blank client without a terminal, as before its identify messages. It is in the table of
    /// clients while it lives. It has the EXIT flag, so that the first identified client does not
    /// load the configuration.
    struct Blank {
        key: ClientId,
        /// The client in the table, which keeps its box until the drop of this value.
        c: NonNull<client>,
    }

    impl std::ops::Deref for Blank {
        type Target = client;
        fn deref(&self) -> &client {
            // SAFETY: the client is in the table until the drop of this value, and the test is
            // the only code that changes it while it holds this reference.
            unsafe { self.c.as_ref() }
        }
    }

    impl std::ops::DerefMut for Blank {
        fn deref_mut(&mut self) -> &mut client {
            // SAFETY: as in `deref`.
            unsafe { self.c.as_mut() }
        }
    }

    impl Drop for Blank {
        fn drop(&mut self) {
            drop(with_state(|st| st.clients.remove(self.key)));
        }
    }

    fn blank_client() -> Blank {
        static NEXT: AtomicU64 = AtomicU64::new(1000);
        // SAFETY: an all-zero client is a valid blank client.
        let mut c: Box<client> = unsafe { Box::new(zeroed()) };
        let key = ClientId(NEXT.fetch_add(1, atomic::Ordering::Relaxed));
        c.id = key.0;
        c.flags = client_flag::EXIT;
        let c = with_state(|st| st.clients.insert(key, c, 0));
        Blank { key, c }
    }

    #[test]
    fn a_client_with_no_peer_gets_no_message_and_has_no_user() {
        let c = blank_client();
        // All zero bytes are none for the peer and the pan window.
        assert_eq!(c.peer, None);
        assert_eq!(c.pan_window, None);
        // C passes the null peer to proc_send and proc_get_peer_uid and crashes.
        assert_eq!(client_peer_send(&c, msgtype::MSG_READY, &[]), -1);
        assert_eq!(client_peer_uid_or_unknown(&c), uid_t::MAX);
        client_kill(c.key);
    }

    /// Dispatch an identify message of `type_` with `data` to `c`: the return value.
    fn identify(c: &Blank, type_: msgtype, data: &[u8]) -> i32 {
        server_client_dispatch_identify(c.key, &mut message(type_ as u32, data))
    }

    #[test]
    fn identify_rejects_bad_strings_and_sizes() {
        let c = blank_client();
        // No NUL at the end, and no data at all (the data pointer is null).
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERM, b"xterm"), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TTYNAME, b""), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_CWD, b""), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_ENVIRON, b"A=b"), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERMINFO, b""), -1);
        // A wrong size for a number, or data where there must be none.
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_FLAGS, b"\0"), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_FEATURES, b"\0\0"), -1);
        assert_eq!(
            identify(&c, msgtype::MSG_IDENTIFY_LONGFLAGS, b"\0\0\0\0"),
            -1
        );
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_CLIENTPID, b"\0"), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_STDIN, b"\0"), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_STDOUT, b"\0"), -1);
        // None of them identified the client.
        assert!(!c.flags.intersects(client_flag::IDENTIFIED));
    }

    /// A message of `type_` that carries the descriptor `fd`.
    fn message_with_fd(type_: msgtype, fd: std::os::fd::OwnedFd) -> Imsg {
        let mut msg = message(type_ as u32, b"");
        msg.fd = Some(fd);
        msg
    }

    #[test]
    fn a_second_stdin_or_stdout_message_closes_the_earlier_descriptor() {
        use std::io::Read;
        use std::os::unix::net::UnixStream;

        // tmux 3.8 overwrites the descriptor and leaks it: this closes it, on purpose. A closed
        // end gives the other end of the pair end-of-file; an open one gives "would block".
        for type_ in [msgtype::MSG_IDENTIFY_STDIN, msgtype::MSG_IDENTIFY_STDOUT] {
            let c = blank_client();
            let (mut kept, first) = UnixStream::pair().unwrap();
            let (mut kept2, second) = UnixStream::pair().unwrap();
            kept.set_nonblocking(true).unwrap();
            kept2.set_nonblocking(true).unwrap();
            let mut byte = [0u8; 1];

            let mut msg = message_with_fd(type_, first.into());
            assert_eq!(server_client_dispatch_identify(c.key, &mut msg), 0);
            let err = kept.read(&mut byte).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);

            let mut msg = message_with_fd(type_, second.into());
            assert_eq!(server_client_dispatch_identify(c.key, &mut msg), 0);
            assert_eq!(kept.read(&mut byte).unwrap(), 0);
            // The new descriptor is still open.
            let err = kept2.read(&mut byte).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
        }
    }

    #[test]
    fn identify_done_sets_a_term_name_once() {
        // No TERM message, then an empty one: both are "unknown".
        let c = blank_client();
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_DONE, b""), 0);
        assert_eq!(c.term_name.as_deref(), Some(&b"unknown"[..]));
        // The name of the client comes from the process ID with no terminal name.
        assert_eq!(c.name.as_deref(), Some(&b"client-0"[..]));

        let c = blank_client();
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERM, b"\0"), 0);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TTYNAME, b"/dev/x\0"), 0);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_DONE, b""), 0);
        assert_eq!(c.term_name.as_deref(), Some(&b"unknown"[..]));
        assert_eq!(c.name.as_deref(), Some(&b"/dev/x"[..]));

        let c = blank_client();
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERM, b"xterm\0"), 0);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_DONE, b""), 0);
        assert_eq!(c.term_name.as_deref(), Some(&b"xterm"[..]));
        // A message after the end of the identification is out of order.
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERM, b"vt100\0"), -1);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_DONE, b""), -1);
        assert_eq!(c.term_name.as_deref(), Some(&b"xterm"[..]));
    }

    /// The directory, terminal name and tty name that the identify messages stored in `c`.
    fn cwd_of(c: &client) -> Option<Vec<u8>> {
        c.cwd.as_deref().map(<[u8]>::to_vec)
    }
    fn term_name_of(c: &client) -> Option<Vec<u8>> {
        c.term_name.as_deref().map(<[u8]>::to_vec)
    }
    fn ttyname_of(c: &client) -> Option<Vec<u8>> {
        c.ttyname.as_deref().map(<[u8]>::to_vec)
    }

    /// The capabilities that the identify messages stored in `c`, in the order they came.
    fn caps_of(c: &client) -> Vec<Vec<u8>> {
        c.term_caps
            .iter()
            .flat_map(|caps| caps.iter().map(|cap| cap.to_vec()))
            .collect()
    }

    #[test]
    fn identify_terminfo_keeps_each_capability_in_order() {
        let c = blank_client();
        assert!(caps_of(&c).is_empty());
        for cap in [&b"am\0"[..], b"cup=\x1b[%i%p1%d;%p2%dH\0", b"x\0y\0", b"\0"] {
            assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERMINFO, cap), 0);
        }
        // An empty string is kept, a message that does not end with a NUL is not.
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERMINFO, b"ab"), -1);
        assert_eq!(
            caps_of(&c),
            [
                b"am".to_vec(),
                b"cup=\x1b[%i%p1%d;%p2%dH".to_vec(),
                b"x".to_vec(),
                Vec::new()
            ]
        );
    }

    /// The directory that a command of `c` runs in (no session is given).
    fn get_cwd(c: &Blank) -> Vec<u8> {
        server_client_get_cwd_id(Some(c.key), None).into_bytes()
    }

    #[test]
    fn the_directory_of_a_client_with_no_session_is_its_cwd_or_the_home() {
        let c = blank_client();
        let home = find_home().map_or(b"/".to_vec(), |home| home.to_bytes().to_vec());
        assert_eq!(get_cwd(&c), home);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_CWD, b"/tmp\0"), 0);
        assert_eq!(get_cwd(&c), b"/tmp");
    }

    #[test]
    fn identify_cwd_is_the_directory_or_the_home() {
        let c = blank_client();
        assert_eq!(cwd_of(&c), None);
        // A directory that can be entered is kept.
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_CWD, b"/\0"), 0);
        assert_eq!(cwd_of(&c), Some(b"/".to_vec()));
        // One that cannot is the home directory, or the root without one.
        let want = find_home().map_or(b"/".to_vec(), |home| home.to_bytes().to_vec());
        assert_eq!(
            identify(&c, msgtype::MSG_IDENTIFY_CWD, b"/no/such/directory\0"),
            0
        );
        assert_eq!(cwd_of(&c), Some(want));
    }

    #[test]
    fn identify_strings_stop_at_the_first_nul() {
        let c = blank_client();
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERM, b"xt\0erm\0"), 0);
        assert_eq!(term_name_of(&c), Some(b"xt".to_vec()));
        // A new message replaces the string.
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_TERM, b"vt100\0"), 0);
        assert_eq!(term_name_of(&c), Some(b"vt100".to_vec()));
        assert_eq!(
            identify(&c, msgtype::MSG_IDENTIFY_TTYNAME, b"/dev/a\0b\0"),
            0
        );
        assert_eq!(ttyname_of(&c), Some(b"/dev/a".to_vec()));
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_CWD, b"/\0x\0"), 0);
        assert_eq!(cwd_of(&c), Some(b"/".to_vec()));
    }

    #[test]
    fn identify_done_makes_an_empty_tty_name_when_none_came() {
        let c = blank_client();
        assert_eq!(ttyname_of(&c), None);
        assert_eq!(identify(&c, msgtype::MSG_IDENTIFY_DONE, b""), 0);
        assert_eq!(ttyname_of(&c), Some(Vec::new()));
    }

    #[test]
    fn the_paste_keys_set_and_clear_the_bracket_paste_flag() {
        let c = blank_client();
        let (start, end) = (keyc::KEYC_PASTE_START as u64, keyc::KEYC_PASTE_END as u64);
        assert!(!server_client_is_bracket_paste(c.key, 'a' as u64));
        // The start key and the end key are not pasted themselves.
        assert!(!server_client_is_bracket_paste(c.key, start));
        assert!(c.flags.intersects(client_flag::BRACKETPASTING));
        assert!(server_client_is_bracket_paste(c.key, 'a' as u64));
        assert!(!server_client_is_bracket_paste(c.key, end));
        assert!(!c.flags.intersects(client_flag::BRACKETPASTING));
    }

    fn press(b: u32, x: u32, y: u32) -> mouse_event {
        mouse_event {
            b,
            x,
            y,
            sgr_type: b' ' as u32,
            ..Default::default()
        }
    }

    fn idle() -> MouseState {
        MouseState {
            flags: client_flag::empty(),
            drag_flag: 0,
            drag_status: 0,
            drag_x: 0,
            drag_y: 0,
        }
    }

    #[test]
    fn a_press_is_a_down_that_starts_a_click_sequence_and_the_next_ones_continue_it() {
        let m = press(MOUSE_BUTTON_1, 4, 2);
        let down = mouse_step(&m, keyc::KEYC_MOUSE as u64, &idle()).unwrap();
        assert!(down.type_ == key_code_type::KEYC_TYPE_MOUSEDOWN);
        assert_eq!((down.x, down.y, down.b, down.ignore), (4, 2, 0, 0));
        assert!(down.flags == client_flag::DOUBLECLICK);
        assert!(!down.delete_click_timer);

        let state = MouseState {
            flags: down.flags,
            ..idle()
        };
        let second = mouse_step(&m, keyc::KEYC_MOUSE as u64, &state).unwrap();
        assert!(second.type_ == key_code_type::KEYC_TYPE_SECONDCLICK);
        assert!(second.flags == client_flag::TRIPLECLICK);
        assert!(second.delete_click_timer);

        let state = MouseState {
            flags: second.flags,
            ..idle()
        };
        let third = mouse_step(&m, keyc::KEYC_MOUSE as u64, &state).unwrap();
        assert!(third.type_ == key_code_type::KEYC_TYPE_TRIPLECLICK);
        assert!(third.flags.is_empty());
        assert!(third.delete_click_timer);
    }

    #[test]
    fn a_double_click_event_is_ignored_by_the_pane_and_keeps_the_flags() {
        let m = press(MOUSE_BUTTON_1, 1, 1);
        let step = mouse_step(&m, keyc::KEYC_DOUBLECLICK as u64, &idle()).unwrap();
        assert!(step.type_ == key_code_type::KEYC_TYPE_DOUBLECLICK);
        assert_eq!(step.ignore, 1);
        assert!(step.flags.is_empty());
    }

    #[test]
    fn a_release_has_the_button_of_the_press_and_sgr_gives_its_own() {
        let mut m = press(3, 7, 8);
        m.lb = MOUSE_BUTTON_3;
        let up = mouse_step(&m, keyc::KEYC_MOUSE as u64, &idle()).unwrap();
        assert!(up.type_ == key_code_type::KEYC_TYPE_MOUSEUP);
        assert_eq!(up.b, MOUSE_BUTTON_3);

        m.sgr_type = b'm' as u32;
        m.sgr_b = MOUSE_BUTTON_2;
        let up = mouse_step(&m, keyc::KEYC_MOUSE as u64, &idle()).unwrap();
        assert_eq!(up.b, MOUSE_BUTTON_2);
    }

    #[test]
    fn a_drag_starts_at_the_last_position_and_is_no_key_if_it_did_not_move() {
        let mut m = press(MOUSE_MASK_DRAG, 5, 5);
        (m.lx, m.ly, m.lb) = (3, 4, MOUSE_BUTTON_1);
        let start = mouse_step(&m, keyc::KEYC_MOUSE as u64, &idle()).unwrap();
        assert!(start.type_ == key_code_type::KEYC_TYPE_MOUSEDRAG);
        assert_eq!((start.x, start.y), (3, 4));
        assert!(start.clear_drag_status);

        let going = MouseState {
            drag_flag: 1,
            ..idle()
        };
        let update = mouse_step(&m, keyc::KEYC_MOUSE as u64, &going).unwrap();
        assert_eq!((update.x, update.y), (5, 5));
        assert!(!update.clear_drag_status);

        // The drag that began on the status line goes on at the place that it began.
        let from_status = MouseState {
            drag_status: 1,
            drag_x: 9,
            drag_y: 0,
            ..going
        };
        let update = mouse_step(&m, keyc::KEYC_MOUSE as u64, &from_status).unwrap();
        assert_eq!((update.x, update.y), (9, 0));

        (m.lx, m.ly) = (5, 5);
        assert!(mouse_step(&m, keyc::KEYC_MOUSE as u64, &going).is_none());
    }

    #[test]
    fn a_wheel_is_up_or_down_and_a_move_has_no_button() {
        let up = mouse_step(
            &press(MOUSE_WHEEL_UP, 1, 1),
            keyc::KEYC_MOUSE as u64,
            &idle(),
        );
        assert!(up.unwrap().type_ == key_code_type::KEYC_TYPE_WHEELUP);
        let down = mouse_step(
            &press(MOUSE_WHEEL_DOWN, 1, 1),
            keyc::KEYC_MOUSE as u64,
            &idle(),
        );
        assert!(down.unwrap().type_ == key_code_type::KEYC_TYPE_WHEELDOWN);

        let mut m = press(MOUSE_MASK_DRAG | 3, 2, 2);
        m.lb = 3;
        let mv = mouse_step(&m, keyc::KEYC_MOUSE as u64, &idle()).unwrap();
        assert!(mv.type_ == key_code_type::KEYC_TYPE_MOUSEMOVE);
        assert_eq!(mv.b, 0);
    }

    #[test]
    fn a_click_sequence_goes_on_only_for_the_same_button_place_and_pane() {
        let second = key_code_type::KEYC_TYPE_SECONDCLICK;
        let last = (MOUSE_BUTTON_1, 3, 7);
        assert!(!click_sequence_resets(second, last, last));
        assert!(click_sequence_resets(second, (MOUSE_BUTTON_2, 3, 7), last));
        assert!(click_sequence_resets(second, (MOUSE_BUTTON_1, 4, 7), last));
        assert!(click_sequence_resets(second, (MOUSE_BUTTON_1, 3, 8), last));
        // A down starts a sequence, so it never starts it again.
        let down = key_code_type::KEYC_TYPE_MOUSEDOWN;
        assert!(!click_sequence_resets(down, (MOUSE_BUTTON_2, 0, 0), last));
    }

    #[test]
    fn the_button_of_a_mouse_key_has_its_number_and_a_move_has_none() {
        let down = key_code_type::KEYC_TYPE_MOUSEDOWN;
        assert_eq!(mouse_key_button(down, MOUSE_BUTTON_1), 1);
        assert_eq!(mouse_key_button(down, MOUSE_BUTTON_3), 3);
        assert_eq!(mouse_key_button(down, crate::MOUSE_BUTTON_11), 11);
        // The modifier and drag bits are not part of the button.
        assert_eq!(
            mouse_key_button(down, MOUSE_BUTTON_1 | MOUSE_MASK_CTRL | MOUSE_MASK_DRAG),
            1
        );
        // A button that has no key gives 0 (the wheel is one).
        assert_eq!(mouse_key_button(down, MOUSE_WHEEL_UP), 0);
        assert_eq!(
            mouse_key_button(key_code_type::KEYC_TYPE_MOUSEMOVE, MOUSE_BUTTON_3),
            0
        );
    }

    #[test]
    fn the_modifier_bits_of_a_mouse_event_are_the_modifiers_of_its_key() {
        assert_eq!(mouse_key_modifiers(MOUSE_BUTTON_1), 0);
        assert_eq!(mouse_key_modifiers(MOUSE_MASK_META), KEYC_META);
        assert_eq!(
            mouse_key_modifiers(MOUSE_MASK_CTRL | MOUSE_MASK_SHIFT),
            KEYC_CTRL | KEYC_SHIFT
        );
        assert_eq!(
            mouse_key_modifiers(MOUSE_MASK_META | MOUSE_MASK_CTRL | MOUSE_MASK_SHIFT),
            KEYC_META | KEYC_CTRL | KEYC_SHIFT
        );
    }

    #[test]
    fn a_gap_shorter_than_the_paste_time_is_fast() {
        let tv = |tv_sec, tv_usec| timeval { tv_sec, tv_usec };
        assert!(server_client_is_fast(tv(5, 20_000), tv(5, 10_000), 20));
        // The limit is not inside the range.
        assert!(!server_client_is_fast(tv(5, 30_000), tv(5, 10_000), 20));
        // The microseconds borrow from the seconds.
        assert!(server_client_is_fast(tv(6, 5_000), tv(5, 990_000), 20));
        // A gap of seconds is never fast.
        assert!(!server_client_is_fast(tv(7, 0), tv(5, 0), 20_000));
    }

    /// The name, terminal name and tty of a client that has not sent its identify messages yet
    /// are not set: the formats for them have no value, not the text "(null)".
    #[test]
    fn a_client_that_is_not_identified_has_no_name_terminal_or_tty() {
        let mut blank = blank_client();
        // The tree holds the client by its ID: the client is in the table.
        let mut owner = FormatTree::new(None, None, 0, format_flags::empty());
        owner.tree_mut().c = Some(blank.key);
        let ft = owner.tree();
        assert!(matches!(format_cb_client_name(ft), format_table_type::None));
        assert!(matches!(
            format_cb_client_termname(ft),
            format_table_type::None
        ));
        assert!(matches!(format_cb_client_tty(ft), format_table_type::None));

        blank.name = Some(Box::from(*b"main"));
        blank.term_name = Some(Box::from(*b"xterm"));
        blank.ttyname = Some(Box::from(*b"/dev/pts/9"));
        assert!(matches!(format_cb_client_name(ft), format_table_type::String(s) if s == "main"));
        assert!(
            matches!(format_cb_client_termname(ft), format_table_type::String(s) if s == "xterm")
        );
        assert!(
            matches!(format_cb_client_tty(ft), format_table_type::String(s) if s == "/dev/pts/9")
        );
        drop(owner);
    }

    /// A client that is to exit and has nothing left to send is marked exited: the check borrows
    /// the client to set the flag and to send the message, and no call in that scope looks the
    /// client up again by its ID.
    #[test]
    fn a_client_that_is_to_exit_is_marked_exited() {
        let c = blank_client();
        server_client_check_exit(c.key, 0);
        assert!(c.flags.intersects(client_flag::EXITED));
        // A second check leaves an exited client alone.
        server_client_check_exit(c.key, 1);
        assert!(c.flags.intersects(client_flag::EXITED));
    }

    #[test]
    fn a_client_that_is_not_to_exit_or_is_gone_is_left_alone() {
        let mut c = blank_client();
        c.flags = client_flag::empty();
        server_client_check_exit(c.key, 1);
        assert!(!c.flags.intersects(client_flag::EXITED));
        c.flags = client_flag::EXIT | client_flag::DEAD;
        server_client_check_exit(c.key, 1);
        assert!(!c.flags.intersects(client_flag::EXITED));

        let key = c.key;
        drop(c);
        server_client_check_exit(key, 1);
    }

    /// The exit timer of a client that took too long to flush forces the exit; it does nothing for
    /// a client that is dead or suspended, or gone.
    #[test]
    fn the_exit_timer_forces_the_exit_of_a_client_that_took_too_long_to_flush() {
        let mut c = blank_client();
        c.flags = client_flag::EXIT | client_flag::SUSPENDED;
        server_client_exit_timer(-1, 0, id_bits(c.key));
        assert!(!c.flags.intersects(client_flag::EXITED));

        c.flags = client_flag::EXIT;
        server_client_exit_timer(-1, 0, id_bits(c.key));
        assert!(c.flags.intersects(client_flag::EXITED));

        let key = c.key;
        drop(c);
        server_client_exit_timer(-1, 0, id_bits(key));
    }

    /// The repeat timer clears the repeat flag, and the click timer the click flags; both leave a
    /// client that is gone alone.
    #[test]
    fn the_repeat_and_click_timers_clear_their_flags() {
        let mut c = blank_client();
        c.flags = client_flag::REPEAT | client_flag::DOUBLECLICK;
        server_client_click_timer(-1, 0, id_bits(c.key));
        assert!(!c.flags.intersects(client_flag::DOUBLECLICK));
        assert!(c.flags.intersects(client_flag::REPEAT));

        server_client_repeat_timer(-1, 0, id_bits(c.key));
        assert!(!c.flags.intersects(client_flag::REPEAT));

        let key = c.key;
        drop(c);
        server_client_repeat_timer(-1, 0, id_bits(key));
        server_client_click_timer(-1, 0, id_bits(key));
    }
}
