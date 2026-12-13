// Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>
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
// No forbid: the spawn context (`spawn_context`) holds raw pointers to the session, winlink, pane
// and client, which the command code and the restore code fill, and the functions that take it
// are `unsafe fn` (`Spawn::read`, `spawn_window`, `spawn_pane`, `spawn_window_graph`,
// `spawn_pane_graph`, `spawn_set_command`, `spawn_log`, `spawn_cwd`, `spawn_reset_pane`,
// `spawn_process`), and the two `_spec` functions build the context and call them. The editor
// state (`spawn_editor_state`) is a raw pointer in the pane and in the editor mode (`spawn_editor`,
// `spawn_editor_finish`, `spawn_cancel_editor`, `spawn_get_editor_pid`, `spawn_editor_free`,
// `spawn_editor_draw_waiting`). Each of these items has its own `expect`.
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::OsStr;
use std::os::fd::{AsFd, IntoRawFd};
use std::os::unix::ffi::OsStrExt as _;

use crate::cmd_::{argv_log, argv_stringify};
use crate::libc::{STDERR_FILENO, TCSANOW, VERASE, close};
use crate::options_::*;
#[cfg(feature = "utempter")]
use crate::utempter::utempter_add_record;
use crate::*;

/// The graph part of a spawn context, as IDs. The command code makes the context with pointers:
/// `read` and `write` are the only places that follow them.
struct Spawn {
    s: SessionId,
    wl: Option<WinlinkId>,
    wp0: Option<PaneId>,
    cell: Option<LayoutCellId>,
    flags: spawn_flags,
    idx: i32,
}

impl Spawn {
    /// # Safety
    /// `sc` points to a valid context: `s` points to a valid session, and `wl` and `wp0` are null
    /// or point to valid objects.
    #[expect(unsafe_code)]
    unsafe fn read(sc: *const spawn_context) -> Self {
        // SAFETY: as the caller says.
        unsafe {
            Self {
                s: session_id_of((*sc).s),
                wl: NonNull::new((*sc).wl).map(|wl| (*wl.as_ptr()).id),
                wp0: NonNull::new((*sc).wp0).map(|wp| pane_id_of(wp.as_ptr())),
                cell: (*sc).cell(),
                flags: (*sc).flags,
                idx: (*sc).idx,
            }
        }
    }
}

/// A number option of a session (0 if the session or its options are gone).
fn session_number_option(s: SessionId, name: &str) -> i64 {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.options.as_deref().map(|o| o.number(name)))
    })
    .flatten()
    .unwrap_or(0)
}

/// The name of a session.
fn session_name(s: SessionId) -> String {
    with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())).unwrap_or_default()
}

/// Log a spawn context.
///
/// # Safety
/// `sc` points to a valid context: its name is null or a C string.
#[expect(unsafe_code)]
unsafe fn spawn_log(from: &str, sc: *const spawn_context, g: &Spawn) {
    // SAFETY: as the caller says.
    let name = unsafe { (*sc).name };
    let name = if name.is_null() { c!("none") } else { name };

    // SAFETY: `name` is a C string.
    let shown = unsafe { _s(name) };
    log_debug!("{}: name={}, flags={:#x}", from, shown, g.flags);

    let tmp = match (g.wl, g.wp0) {
        (Some(wl), Some(wp)) => format!("wl={} wp0=%{}", winlink_idx(wl).unwrap_or(0), wp.0),
        (Some(wl), None) => format!("wl={} wp0=none", winlink_idx(wl).unwrap_or(0)),
        (None, Some(wp)) => format!("wl=none wp0=%{}", wp.0),
        (None, None) => "wl=none wp0=none".to_string(),
    };
    log_debug!("{}: s=${} {} idx={}", from, g.s.0, tmp, g.idx);
}

/// Fire the event for a new pane, with its command and current path.
fn spawn_fire_pane_created(g: &Spawn, wp: PaneId) {
    let mut ep = event_payload_create();

    if let Some(wl) = g.wl.filter(|&wl| winlink_idx(wl).is_some()) {
        events_set_target_winlink_pane(&mut ep, wl, wp);
    }
    event_payload_set_session_id(&mut ep, "session", g.s);
    events_set_window_of_pane(&mut ep, "window", wp);
    event_payload_set_int(
        &mut ep,
        "window_index",
        g.wl.and_then(winlink_idx).unwrap_or(0),
    );
    event_payload_set_pane_id(&mut ep, "pane", wp);

    let fields = with_state(|st| {
        st.panes
            .with_any(wp, |p| (pane_argv(p), p.shell.clone(), p.cwd.clone()))
    });
    if let Some((argv, shell, cwd)) = fields {
        let cmd = String::from_utf8_lossy(&argv_stringify(&argv)).into_owned();
        if !cmd.is_empty() {
            event_payload_set_string(&mut ep, "pane_command", cmd.as_bytes());
        } else if let Some(shell) = &shell {
            event_payload_set_string(&mut ep, "pane_command", shell.to_bytes());
        }

        if let Some(cwd) = &cwd {
            event_payload_set_string(&mut ep, "pane_current_path", cwd.to_bytes());
        }
    }

    event_payload_set_int(
        &mut ep,
        "created_empty",
        g.flags.intersects(SPAWN_EMPTY) as i32,
    );
    event_payload_set_int(
        &mut ep,
        "created_respawn",
        g.flags.intersects(SPAWN_RESPAWN) as i32,
    );

    events_fire("pane-created", ep);
}

/// Make a window of the context, which has no item (adapter for the restore of the saved
/// sessions, which has no command). It gives the winlink, or null with the error text in `cause`.
///
/// # Safety
/// `sc` points to a valid context (see `Spawn::read`) with an empty or valid name, and `cause`
/// points to a place for the error text.
#[expect(unsafe_code)]
pub unsafe fn spawn_window(sc: *mut spawn_context, cause: *mut *mut u8) -> *mut winlink {
    // SAFETY: as the caller says.
    let mut g = unsafe { Spawn::read(sc) };
    // SAFETY: as the caller says.
    match unsafe { spawn_window_graph(sc, &mut g) } {
        Ok(wl) => winlink_ptr(wl),
        Err(text) => {
            // SAFETY: as the caller says.
            unsafe { *cause = format_nul!("{}", text) };
            null_mut()
        }
    }
}

/// What a command gives to make a window, or to respawn the first pane of one (`wl` and the
/// `SPAWN_RESPAWN` flag).
pub struct WindowSpec<'a> {
    pub item: CmdqItemId,
    pub s: SessionId,
    /// The winlink of the window to respawn, none for a new window.
    pub wl: Option<WinlinkId>,
    pub tc: Option<ClientId>,
    /// The name of the window: checked, expanded and cleaned by the command.
    pub name: Option<&'a [u8]>,
    pub argv: Vec<&'a CStr>,
    pub environ: Environ,
    pub idx: i32,
    pub cwd: Option<&'a CStr>,
    pub flags: spawn_flags,
}

/// Make a window in a session, or respawn one (`spawn_window` for the commands that have IDs and
/// Rust values). An error is the text that the user sees.
#[expect(unsafe_code)]
pub fn spawn_window_spec(spec: &mut WindowSpec) -> Result<WinlinkId, String> {
    let name = spec
        .name
        .map(|name| CString::new(until_nul(name)).unwrap_or_default());
    // The context only reads the arguments (the pane copies them).
    let mut argv: Vec<*mut u8> = spec
        .argv
        .iter()
        .map(|arg| arg.as_ptr().cast_mut().cast())
        .collect();
    let mut sc = spawn_context {
        item: None,
        s: session_ptr_any(spec.s),
        wl: spec.wl.map_or(null_mut(), winlink_ptr),
        tc: spec.tc.map_or(null_mut(), client_ptr_any),
        wp0: null_mut(),
        lc: None,
        name: name.as_ref().map_or(null(), |name| name.as_ptr().cast()),
        argc: argv.len() as i32,
        argv: if argv.is_empty() {
            null_mut()
        } else {
            argv.as_mut_ptr()
        },
        environ: &raw mut spec.environ,
        idx: spec.idx,
        cwd: spec.cwd.map_or(null(), |cwd| cwd.as_ptr().cast()),
        flags: spec.flags,
    };
    // An item that is gone is no item.
    if cmdq_item_exists(spec.item) {
        sc.set_item(spec.item);
    }
    if sc.s.is_null() {
        // The session is gone: C would use the pointer that it freed.
        return Err(String::new());
    }
    // SAFETY: the context is valid: the session is the pointer of a session in its table (checked
    // above), the winlink, the item and the client are null or pointers of objects in their tables,
    // and the name, the arguments, the environment and the directory live until this call ends.
    unsafe {
        let mut g = Spawn::read(&sc);
        spawn_window_graph(&mut sc, &mut g)
    }
}

/// The steps of `spawn_window` on IDs. An error is the text that the user sees.
///
/// # Safety
/// `sc` points to a valid context.
#[expect(unsafe_code)]
unsafe fn spawn_window_graph(sc: *mut spawn_context, g: &mut Spawn) -> Result<WinlinkId, String> {
    let s = g.s;
    let mut idx = g.idx;
    let respawn = g.flags.intersects(SPAWN_RESPAWN);

    // SAFETY: as the caller says.
    unsafe { spawn_log("spawn_window", sc, g) };

    // If the window already exists, we are respawning, so destroy all the
    // panes except one.
    let mut window = None;
    if respawn {
        let (Some(wl), Some(w)) = (g.wl, g.wl.and_then(winlink_window)) else {
            return Err(String::new());
        };
        if !g.flags.intersects(SPAWN_KILL) && window_has_active_pane(w) {
            return Err(format!(
                "window {}:{} still active",
                session_name(s),
                winlink_idx(wl).unwrap_or(0),
            ));
        }

        // SAFETY: the table gave the pointer of a live window just now.
        let wp0 = unsafe { window_respawn_first_pane(window_ptr(w)) };
        // SAFETY: the pane is the first pane of the window, which the call above gave back.
        let Some(wp0) = NonNull::new(wp0).map(|wp| unsafe { pane_id_of(wp.as_ptr()) }) else {
            return Err(String::new());
        };
        g.wp0 = Some(wp0);
        let (sx, sy) =
            with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))).unwrap_or_default();
        window_pane_resize_id(wp0, sx, sy);

        layout_init(w, wp0);
        window_link_active_id(w, None);
        window_set_active_pane_id(w, wp0, false);
        window = Some(w);
    }

    // Otherwise we have no window so we will need to create one. First
    // check if the given index already exists and destroy it if so.
    if !respawn && idx != -1 {
        let existing = session_winlink_at(s, idx);
        if existing.is_some() && !g.flags.intersects(SPAWN_KILL) {
            return Err(format!("index {idx} in use"));
        }
        if let Some(wl) = existing {
            // Can't use session_detach as it won't detach the only window.
            winlink_update_flags(wl, |f| *f &= !WINLINK_ALERTFLAGS);
            events_fire_winlink_id("window-unlinked", wl);
            winlink_stack_remove_id(s, wl);
            session_winlink_remove(s, wl);

            if session_curw(s) == Some(wl) {
                session_set_curw_id(s, None);
                g.flags &= !SPAWN_DETACHED;
            }
        }
    }

    // Then create a window if needed.
    if !respawn {
        if idx == -1 {
            idx = -1 - session_number_option(s, "base-index") as i32;
        }
        let Some(wl) = session_winlink_add(s, idx) else {
            return Err(format!("couldn't add window {idx}"));
        };
        g.wl = Some(wl);
        // SAFETY: as the caller says.
        let tc = unsafe { (*sc).tc };
        // SAFETY: the client of a context is null or valid.
        let tc = NonNull::new(tc).map(|tc| unsafe { client_id_of(tc.as_ptr()) });
        let size = default_window_size(tc, s, None, None);
        // SAFETY: a new window has no precondition: the pointer is its own.
        let w = unsafe { window_create(size.sx, size.sy, size.xpixel, size.ypixel) };
        if w.is_null() {
            session_winlink_remove(s, wl);
            return Err(format!("couldn't create window {idx}"));
        }
        // SAFETY: `window_create` gave a valid window.
        let w = unsafe { window_id_of(w) };
        if session_curw(s).is_none() {
            session_set_curw_id(s, Some(wl));
        }
        with_state(|st| st.windows.with_mut_any(w, |win| win.latest = tc));
        winlink_set_window_id(wl, w);
        window = Some(w);
    }
    g.flags |= SPAWN_NONOTIFY;

    // Spawn the pane.
    // SAFETY: as the caller says.
    if let Err(text) = unsafe { spawn_pane_graph(sc, g) } {
        if !respawn && let Some(wl) = g.wl {
            session_winlink_remove(s, wl);
        }
        return Err(text);
    }
    let (Some(wl), Some(w)) = (g.wl, window) else {
        return Err(String::new());
    };

    // Set the name of the new window.
    if !respawn {
        // The name was checked, expanded and cleaned by the command.
        // SAFETY: as the caller says, the name is null or a C string.
        let name = unsafe {
            let name = (*sc).name;
            (!name.is_null()).then(|| CStr::from_ptr(name.cast()).to_bytes().to_vec())
        };
        if let Some(name) = name {
            with_state(|st| {
                st.windows.with_mut_any(w, |win| {
                    win.set_name_bytes(&name);
                    if let Some(oo) = win.options.as_deref_mut() {
                        oo.set_number("automatic-rename", 0);
                    }
                })
            });
        } else {
            let name = default_window_name(w);
            with_state(|st| {
                st.windows
                    .with_mut_any(w, |win| win.set_name_bytes(name.as_bytes()))
            });
        }
        // SAFETY: the table gives the pointer of the live window just now.
        unsafe { window_set_fill_cells(window_ptr(w)) };
    }

    // Switch to the new window if required.
    if !g.flags.intersects(SPAWN_DETACHED) {
        session_select_id(s, winlink_idx(wl).unwrap_or(0));
    }

    // Fire notification if new window.
    if !respawn {
        events_fire_window("window-created", w);
        events_fire_winlink_id("window-linked", wl);
    }

    session_group_synchronize_from(s);
    Ok(wl)
}

/// True if a pane of the window has a process (a file descriptor).
fn window_has_active_pane(w: WindowId) -> bool {
    window_pane_ids_of(w, PaneList::Panes)
        .into_iter()
        .any(|wp| with_state(|st| st.panes.with_any(wp, |p| p.fd != -1)) == Some(true))
}

/// The current winlink of a session.
fn session_curw(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| st.sessions.with_any(s, |s| s.curw_id)).flatten()
}

/// Make a pane in a window, or respawn one (see `Spawn`).
///
/// # Safety
/// `sc` points to a valid context (see `Spawn::read`) that has a winlink, and `cause` points to a
/// place for the error text.
#[expect(unsafe_code)]
pub unsafe fn spawn_pane(sc: *mut spawn_context, cause: *mut *mut u8) -> *mut window_pane {
    // SAFETY: as the caller says.
    let g = unsafe { Spawn::read(sc) };
    // SAFETY: as the caller says.
    match unsafe { spawn_pane_graph(sc, &g) } {
        Ok(wp) => pane_ptr_any(wp),
        Err(text) => {
            // SAFETY: as the caller says.
            unsafe { *cause = format_nul!("{}", text) };
            null_mut()
        }
    }
}

/// What a command gives to make a pane in a window, or to respawn one (the `SPAWN_RESPAWN` flag).
pub struct PaneSpec<'a> {
    pub item: CmdqItemId,
    pub s: SessionId,
    pub wl: WinlinkId,
    /// The pane to split, or to respawn.
    pub wp0: Option<PaneId>,
    /// The layout cell of the new pane.
    pub cell: Option<LayoutCellId>,
    pub argv: Vec<&'a CStr>,
    pub environ: Environ,
    pub cwd: Option<&'a CStr>,
    pub flags: spawn_flags,
}

/// Make a pane in a window, or respawn one (`spawn_pane` for the commands that have IDs and Rust
/// values). An error is the text that the user sees.
#[expect(unsafe_code)]
pub fn spawn_pane_spec(spec: &mut PaneSpec) -> Result<PaneId, String> {
    // The context only reads the arguments (the pane copies them).
    let mut argv: Vec<*mut u8> = spec
        .argv
        .iter()
        .map(|arg| arg.as_ptr().cast_mut().cast())
        .collect();
    let mut sc = spawn_context {
        item: None,
        s: session_ptr_any(spec.s),
        wl: winlink_ptr(spec.wl),
        tc: null_mut(),
        wp0: spec.wp0.map_or(null_mut(), pane_ptr_any),
        lc: None,
        name: null(),
        argc: argv.len() as i32,
        argv: if argv.is_empty() {
            null_mut()
        } else {
            argv.as_mut_ptr()
        },
        environ: &raw mut spec.environ,
        idx: -1,
        cwd: spec.cwd.map_or(null(), |cwd| cwd.as_ptr().cast()),
        flags: spec.flags,
    };
    if let Some(cell) = spec.cell {
        sc.set_cell(cell);
    }
    // An item that is gone is no item.
    if cmdq_item_exists(spec.item) {
        sc.set_item(spec.item);
    }
    if sc.s.is_null() || sc.wl.is_null() {
        // The session or the winlink is gone: C would use the pointer that it freed.
        return Err(String::new());
    }
    // SAFETY: the context is valid: the session and the winlink are pointers of objects in their
    // tables (checked above), the item and the first pane are null or pointers of objects in their
    // tables, and the arguments, the environment and the directory live until this call ends.
    unsafe {
        let g = Spawn::read(&sc);
        spawn_pane_graph(&mut sc, &g)
    }
}

/// The working directory of a new pane (none if the pane keeps the directory that it has). The
/// directory of the command is expanded as a format, and a relative one is joined to the
/// directory of the client (adapter for the client code, which takes pointers).
///
/// # Safety
/// `sc` points to a valid context; `c` and `ts` are what `server_client_get_cwd` takes (null or
/// valid clients and sessions).
#[expect(unsafe_code)]
unsafe fn spawn_cwd(
    sc: *const spawn_context,
    flags: spawn_flags,
    item: Option<CmdqItemId>,
    c: *mut client,
    ts: *mut session,
) -> Option<CString> {
    // SAFETY: as the caller says.
    unsafe {
        if !(*sc).cwd.is_null() {
            let cwd = if item.is_none() {
                CStr::from_ptr((*sc).cwd.cast()).to_owned()
            } else {
                let expanded = FormatTree::defaulted(
                    item,
                    (!c.is_null()).then(|| client_id_of(c)),
                    (!ts.is_null()).then(|| session_id_of(ts)),
                    None,
                    None,
                )
                .expand(CStr::from_ptr((*sc).cwd.cast()).to_bytes());
                // The directory is a C string: it ends at its first NUL byte.
                CString::new(until_nul(&expanded)).unwrap_or_default()
            };
            if cwd.to_bytes().first() == Some(&b'/') {
                return Some(cwd);
            }
            let mut joined = server_client_get_cwd_id(
                (!c.is_null()).then(|| client_id_of(c)),
                (!ts.is_null()).then(|| session_id_of(ts)),
            )
            .into_bytes();
            if !cwd.to_bytes().is_empty() {
                joined.push(b'/');
            }
            joined.extend_from_slice(cwd.to_bytes());
            // The pieces are C strings: they have no NUL, so the conversion cannot fail.
            Some(CString::new(joined).unwrap_or_default())
        } else if !flags.intersects(SPAWN_RESPAWN) {
            Some(server_client_get_cwd_id(
                (!c.is_null()).then(|| client_id_of(c)),
                (!ts.is_null()).then(|| session_id_of(ts)),
            ))
        } else {
            None
        }
    }
}

/// Get rid of the old process of a pane that is respawned: its buffer, its descriptor, its modes,
/// its screen and its parser, and what the control clients had queued (adapter for the pane
/// input and output code).
///
/// # Safety
/// `wp` is a live pane that has no process (or has one that `SPAWN_KILL` says to replace).
#[expect(unsafe_code)]
unsafe fn spawn_reset_pane(wp: PaneId) {
    let wp = pane_ptr_any(wp);
    // SAFETY: the table gave the pane just now. Its buffer, descriptor, parser and offsets are
    // written by the pane code (window_.rs, input.rs), which does not run here.
    unsafe {
        drop((*wp).event.take());
        if (*wp).fd != -1 {
            close((*wp).fd);
            (*wp).fd = -1;
        }
        window_pane_reset_mode_all(wp);
        screen_reinit(&mut (*wp).base);
        drop((*wp).ictx.take());

        // The old buffer is gone and the new one starts empty, so
        // offsets into the old buffer no longer mean anything. Reset
        // them, and drop output control clients still had queued.
        (*wp).offset.used = 0;
        (*wp).base_offset = 0;
        (*wp).pipe_offset.used = 0;
        for loop_ in all_clients().map(NonNull::as_ptr) {
            if (*loop_).flags.intersects(client_flag::CONTROL) {
                control_reset_pane(loop_, wp);
            }
        }

        (*wp).flags &= !(window_pane_flags::PANE_STATUSREADY | window_pane_flags::PANE_STATUSDRAWN);
    }
}

/// Store the command, the arguments and the working directory in a new pane (adapter for the
/// spawn code of the process, which reads them as C strings).
///
/// # Safety
/// `sc` points to a valid context.
#[expect(unsafe_code)]
unsafe fn spawn_set_command(sc: *const spawn_context, g: &Spawn, wp: PaneId, cwd: Option<CString>) {
    let new_wp = pane_ptr_any(wp);
    let s = session_ptr_any(g.s);
    // SAFETY: the table gave the pane and the session just now. The arguments, the shell and the
    // directory of a pane are written here and in `spawn_process`, and read by the pane code.
    unsafe {
        let mut cmd: *const u8;
        let argc;
        let argv: *mut *mut u8;

        // Now we have a pane with nothing running in it ready for the new
        // process. Work out the command and arguments and store the working
        // directory.
        if (*sc).argc == 0 && !g.flags.intersects(SPAWN_RESPAWN) {
            cmd = options_get_string_((*s).options_ref(), "default-command");
            if !cmd.is_null() && *cmd != b'\0' {
                argc = 1;
                argv = &raw mut cmd as *mut *mut u8;
            } else {
                argc = 0;
                argv = null_mut();
            }
        } else {
            argc = (*sc).argc;
            argv = (*sc).argv;
        }
        if cwd.is_some() {
            (*new_wp).cwd = cwd;
        }

        // Replace the stored arguments if there are new ones. If not, the
        // existing ones will be used (they will only exist for respawn).
        if argc > 0 {
            (*new_wp).argv = (0..argc as usize)
                .map(|i| {
                    let arg = *argv.add(i);
                    if arg.is_null() {
                        CString::default()
                    } else {
                        CStr::from_ptr(arg.cast()).to_owned()
                    }
                })
                .collect();
        }
    }
}

/// The steps of `spawn_pane` on IDs. An error is the text that the user sees.
///
/// # Safety
/// `sc` points to a valid context that has a winlink.
#[expect(unsafe_code)]
unsafe fn spawn_pane_graph(sc: *mut spawn_context, g: &Spawn) -> Result<PaneId, String> {
    let s = g.s;
    // SAFETY: as the caller says.
    let (item, tc) = unsafe { ((*sc).item(), (*sc).tc) };
    // There is no command queue item when the pane is not made by a command (the editor of
    // a mode): the session of the pane and the client of the context stand in for them.
    let (ts, c) = match item {
        None => (session_ptr_any(s), tc),
        Some(item) => (
            cmdq_get_target_id(item).s_ptr(),
            cmdq_get_client_id(item).map_or(null_mut(), client_ptr_any),
        ),
    };
    let (Some(wl), Some(w)) = (g.wl, g.wl.and_then(winlink_window)) else {
        return Err(String::new());
    };

    // SAFETY: as the caller says.
    unsafe { spawn_log("spawn_pane", sc, g) };

    if g.flags.intersects(spawn_flags::SPAWN_MODAL) {
        if !g.flags.intersects(spawn_flags::SPAWN_FLOATING) {
            return Err("modal pane must be floating".to_string());
        }
        let modal = with_state(|st| st.windows.with_any(w, |win| win.modal_id)).flatten();
        if modal.is_some() {
            return Err("window already has a modal pane".to_string());
        }
    }

    // SAFETY: as the caller says; `c` and `ts` come from the item or the context.
    let cwd = unsafe { spawn_cwd(sc, g.flags, item, c, ts) };

    // If we are respawning then get rid of the old process. Otherwise
    // either create a new cell or assign to the one we are given.
    let hlimit = session_number_option(s, "history-limit") as u32;
    let new_wp;
    if g.flags.intersects(SPAWN_RESPAWN) {
        let Some(wp0) = g.wp0 else {
            return Err(String::new());
        };
        let active = with_state(|st| st.panes.with_any(wp0, |p| p.fd != -1)) == Some(true);
        if active && !g.flags.intersects(SPAWN_KILL) {
            let (idx, _) = window_pane_index_id(wp0);
            return Err(format!(
                "pane {}:{}.{} still active",
                session_name(s),
                winlink_idx(wl).unwrap_or(0),
                idx
            ));
        }
        // SAFETY: the pane is live (the table holds it).
        unsafe { spawn_reset_pane(wp0) };
        new_wp = wp0;
    } else {
        let added = if let Some(lc) = g.cell {
            let added = window_add_pane_id(w, g.wp0, hlimit, g.flags);
            if let Some(added) = added {
                layout_assign_pane(lc, added, g.flags.intersects(SPAWN_ZOOM));
            }
            added
        } else {
            let added = window_add_pane_id(w, None, hlimit, g.flags);
            if let Some(added) = added {
                layout_init(w, added);
            }
            added
        };
        let Some(added) = added else {
            return Err(String::new());
        };
        new_wp = added;

        if g.flags.intersects(spawn_flags::SPAWN_FLOATING)
            && let Some((cw, lc)) = layout_pane_cell(new_wp)
        {
            layout_set_cell_floating(cw, lc, true);
        }
        if g.flags.intersects(spawn_flags::SPAWN_FLOATOVERZOOM) {
            with_state(|st| {
                st.panes.with_mut_any(new_wp, |p| {
                    p.flags |= window_pane_flags::PANE_FLOATOVERZOOM;
                })
            });
        }

        // If the window is currently zoomed, window_set_active_pane calls window_unzoom,
        // which copies back the saved_layout_cell. A respawned pane keeps its own.
        let zoomed = with_state(|st| {
            st.windows
                .with_any(w, |win| win.flags.intersects(window_flag::ZOOMED))
        }) == Some(true);
        if zoomed {
            with_state(|st| {
                st.panes
                    .with_mut_any(new_wp, |p| p.saved_layout_cell = p.layout_cell)
            });
        }
    }

    // SAFETY: as the caller says.
    unsafe { spawn_set_command(sc, g, new_wp, cwd) };

    // SAFETY: as the caller says; `c` comes from the item or the context.
    unsafe { spawn_process(sc, g, new_wp, w, c)? };
    spawn_fire_pane_created(g, new_wp);

    if g.flags.intersects(SPAWN_RESPAWN) {
        return Ok(new_wp);
    }
    let notify = !g.flags.intersects(SPAWN_NONOTIFY);
    if g.flags.intersects(spawn_flags::SPAWN_MODAL) {
        with_state(|st| {
            st.windows
                .with_mut_any(w, |win| win.modal_last = win.active_id)
        });
        window_link_modal_id(w, Some(new_wp));
        window_redraw_active_switch_id(w, new_wp);
        window_set_active_pane_id(w, new_wp, notify);
    } else {
        let (active, modal) =
            with_state(|st| st.windows.with_any(w, |win| (win.active_id, win.modal_id)))
                .unwrap_or_default();
        if (!g.flags.intersects(SPAWN_DETACHED) || active.is_none()) && modal.is_none() {
            window_set_active_pane_id(w, new_wp, notify);
        }
    }
    if notify {
        events_fire_window("window-layout-changed", w);
    }

    Ok(new_wp)
}

/// Start the process of a pane: its environment, its size, and the fork. The child changes its
/// terminal and runs the command or the shell. The parent gives the pane its descriptor, its
/// process and its event. A pane of an empty command has no process. If the fork fails, a pane
/// that was new is taken out of the window again and the error is the text that the user sees
/// (adapter for the process, pty, environment and signal code, which take pointers).
///
/// # Safety
/// `sc` points to a valid context; `c` is null or a valid client; the pane `wp` is in the window
/// `w`, and has the arguments, the shell and the directory that `spawn_set_command` stored.
#[expect(unsafe_code)]
unsafe fn spawn_process(
    sc: *mut spawn_context,
    g: &Spawn,
    wp: PaneId,
    w: WindowId,
    c: *mut client,
) -> Result<(), String> {
    let new_wp = pane_ptr_any(wp);
    let s = session_ptr_any(g.s);
    let (xpixel, ypixel) =
        with_state(|st| st.windows.with_any(w, |win| (win.xpixel, win.ypixel))).unwrap_or_default();
    // SAFETY: the table gave the pane and the session just now. The descriptor, the process, the
    // terminal name and the flags of the pane are written here, and by the pane code that does not
    // run here. The child process runs only code of this block until it executes.
    unsafe {
        let mut ws: libc::winsize = zeroed();

        // Create an environment for this pane.
        let child = environ_for_session(s, 0);
        if !(*sc).environ.is_null() {
            environ_copy((*sc).environ, child);
        }
        environ_set!(
            child,
            c!("TMUX_PANE"),
            environ_flags::empty(),
            "%{}",
            (*new_wp).id,
        );

        // Then the PATH environment variable. The session one is replaced from
        // the client if there is one because otherwise running "tmux new
        // myprogram" wouldn't work if myprogram isn't in the session's path.
        if !c.is_null() && (*c).session.is_none() {
            // only unattached clients
            if let Some(ee) = (*c).environ.as_deref().and_then(|env| env.find(b"PATH")) {
                environ_set!(
                    child,
                    c!("PATH"),
                    environ_flags::empty(),
                    "{}",
                    _s(ee.value_ptr())
                );
            }
        }
        if environ_find(child, c!("PATH")).is_null() {
            environ_set!(
                child,
                c!("PATH"),
                environ_flags::empty(),
                "{}",
                _s(_PATH_DEFPATH)
            );
        }

        // Then the shell. If respawning, use the old one.
        if !g.flags.intersects(SPAWN_RESPAWN) {
            let mut tmp = options_get_string_((*s).options_ref(), "default-shell");
            if !checkshell_(tmp) {
                tmp = _PATH_BSHELL;
            }
            (*new_wp).shell = Some(CStr::from_ptr(tmp.cast()).to_owned());
        }
        // A pane that has no shell shows as "(null)", as C prints a null string.
        let shell_text = (*new_wp)
            .shell
            .as_ref()
            .map_or(&b"(null)"[..], |shell| shell.to_bytes());
        environ_set!(
            child,
            c!("SHELL"),
            environ_flags::empty(),
            "{}",
            _b(shell_text)
        );

        // Log the arguments we are going to use.
        log_debug!("spawn_pane: shell={}", _b(shell_text));
        let words: Vec<&[u8]> = (*new_wp).argv.iter().map(|arg| arg.to_bytes()).collect();
        if !words.is_empty() {
            let cp = String::from_utf8_lossy(&argv_stringify(&words)).into_owned();
            log_debug!("spawn_pane: cmd={}", cp);
        }
        log_debug!(
            "spawn_pane: cwd={}",
            _b((*new_wp)
                .cwd
                .as_ref()
                .map_or(&b"(null)"[..], |cwd| cwd.to_bytes()))
        );
        argv_log("spawn_pan", &words);
        environ_log!(child, "spawn_pan: environment ");

        // Initialize the window size.
        memset0(&raw mut ws);
        ws.ws_col = (*new_wp).base.size_x() as u16;
        ws.ws_row = (*new_wp).base.size_y() as u16;
        ws.ws_xpixel = (xpixel * ws.ws_col as u32) as u16;
        ws.ws_ypixel = (ypixel * ws.ws_row as u32) as u16;

        // Block signals until fork has completed.
        let oldset = sys::sigprocmask_block_all().unwrap_or_default();

        'complete: {
            // If the command is empty, don't fork a child process.
            if g.flags.intersects(SPAWN_EMPTY) {
                (*new_wp).flags |= window_pane_flags::PANE_EMPTY;
                (*new_wp).base.mode &= !mode_flag::MODE_CURSOR;
                (*new_wp).base.mode |= mode_flag::MODE_CRLF;
                // The process of a respawned pane has gone (or is going): its exit must not close the empty pane.
                (*new_wp).pid = 0;
                break 'complete;
            }
            (*new_wp).flags &= !window_pane_flags::PANE_EMPTY;

            // Store current working directory and change to new one.
            let home = find_home();
            let path = std::env::current_dir();
            let mut actual_cwd: *const u8 = std::ptr::null();
            if path.is_ok() {
                if let Some(cwd) = &(*new_wp).cwd
                    && std::env::set_current_dir(OsStr::from_bytes(cwd.to_bytes())).is_ok()
                {
                    actual_cwd = cwd.as_ptr().cast();
                } else if let Some(home) = home
                    && std::env::set_current_dir(cstr_to_os(home.as_ptr().cast())).is_ok()
                {
                    actual_cwd = home.as_ptr().cast();
                } else if std::env::set_current_dir("/").is_ok() {
                    actual_cwd = c!("/");
                }
            }
            // Change back to the old working directory, or home, or /.
            let restore_cwd = || {
                if !actual_cwd.is_null()
                    && !path
                        .as_ref()
                        .is_ok_and(|p| std::env::set_current_dir(p).is_ok())
                    && !home.is_some_and(|h| {
                        std::env::set_current_dir(cstr_to_os(h.as_ptr().cast())).is_ok()
                    })
                {
                    let _ = std::env::set_current_dir("/");
                }
            };

            // Fork the new process.
            let mut proc_child = None;
            match sys::forkpty(&ws, Some(&mut (*new_wp).tty)) {
                Err(error) => {
                    (*new_wp).pid = -1;
                    restore_cwd();
                    let cause = format!("fork failed: {error}");
                    (*new_wp).fd = -1;
                    if !g.flags.intersects(SPAWN_RESPAWN) {
                        server_client_remove_pane_id(pane_id_of(new_wp));
                        layout_close_pane(wp);
                        window_remove_pane_id(w, wp);
                    }
                    let _ = sys::sigprocmask_set(&oldset);
                    environ_free(child);
                    return Err(cause);
                }
                Ok(sys::ForkPty::Parent(pid, master)) => {
                    (*new_wp).pid = pid;
                    (*new_wp).fd = master.into_raw_fd();
                }
                Ok(sys::ForkPty::Child(token)) => {
                    (*new_wp).pid = 0;
                    proc_child = Some(token);
                }
            }

            // In the parent process, everything is done now. Change the
            // working directory back.
            let Some(proc_child) = proc_child else {
                restore_cwd();
                #[cfg(all(feature = "systemd", feature = "cgroups"))]
                {
                    // Move the child process into a new cgroup for systemd-oomd
                    // isolation.
                    let mut cause: *mut u8 = null_mut();
                    if (systemd_move_pid_to_new_cgroup((*new_wp).pid, &raw mut cause) < 0) {
                        log_debug!(
                            "{}: moving pane to new cgroup failed: {}",
                            _s(__func__),
                            _s(cause)
                        );
                        free_(cause);
                    }
                }
                break 'complete;
            };

            // Child process. Set PWD to the working directory.
            if !actual_cwd.is_null() {
                environ_set_cstr(child, c!("PWD"), environ_flags::empty(), actual_cwd);
            }

            // Update terminal escape characters from the session if available and
            // force VERASE to tmux's backspace.
            let stdin = std::io::stdin();
            let Ok(mut now) = sys::tcgetattr(stdin.as_fd()) else {
                sys::exit_now(1);
            };
            if let Some(tio) = &(*s).tio {
                now.c_cc = tio.c_cc;
            }
            let key = options_global_number("backspace") as u64;
            if key >= 0x7f {
                now.c_cc[VERASE] = b'\x7f';
            } else {
                now.c_cc[VERASE] = key as u8;
            }
            // Both supported targets (Linux, macOS) have IUTF8.
            now.c_iflag |= crate::libc::IUTF8;
            if sys::tcsetattr(stdin.as_fd(), TCSANOW, &now).is_err() {
                sys::exit_now(1);
            }

            // Clean up file descriptors and signals and update the environment.
            proc_clear_signals(server_proc(), 1);
            sys::closefrom(STDERR_FILENO + 1);
            let _ = sys::sigprocmask_set(&oldset);
            log_close();
            environ_push(&proc_child, &*child);

            // If given multiple arguments, use execvp().
            let argv = &(*new_wp).argv;
            if argv.len() > 1 {
                let args: Vec<&CStr> = argv.iter().map(CString::as_c_str).collect();
                sys::execvp(args[0], &args);
                sys::exit_now(1);
            }

            // If one argument, pass it to $SHELL -c. Otherwise create a login
            // shell. (A pane with no shell passes null, and the exec fails.)
            let shell = (*new_wp).shell.as_deref();
            let argv0 = CString::new(shell_argv0_bytes(
                shell.map_or(&[][..], CStr::to_bytes),
                argv.is_empty(),
            ))
            .unwrap_or_default();
            if let Some(shell) = shell {
                if let [tmp] = argv.as_slice() {
                    sys::execv(shell, &[argv0.as_c_str(), c"-c", tmp.as_c_str()]);
                    sys::exit_now(1);
                }
                sys::execv(shell, &[argv0.as_c_str()]);
            }
            sys::exit_now(1);
        }

        // complete:
        #[cfg(feature = "utempter")]
        {
            if !(*new_wp).flags.intersects(window_pane_flags::PANE_EMPTY) {
                let cp = CString::new(format!(
                    "tmux({}).%{}",
                    std::process::id() as c_long,
                    (*new_wp).id
                ))
                .unwrap_or_default();
                utempter_add_record((*new_wp).fd, cp.as_ptr().cast());
                kill(std::process::id() as i32, SIGCHLD);
            }
        }

        (*new_wp).flags &= !window_pane_flags::PANE_EXITED;

        let _ = sys::sigprocmask_set(&oldset);
        window_pane_set_event_id(wp);

        environ_free(child);
    }
    Ok(())
}

/// Called with the new text when the editor of `spawn_editor` has finished, or with a null buffer
/// if it failed. The callback owns the buffer (it is made by malloc).
pub type spawn_finish_edit_cb = Option<unsafe fn(*mut u8, usize, *mut c_void)>;

/// An editor that runs in a pane. It is kept in the pane (`window_pane.editor`) until the pane has
/// exited.
pub struct spawn_editor_state {
    path: String,
    pid: pid_t,
    cb: spawn_finish_edit_cb,
    arg: *mut c_void,
}

/// Remove the file of the editor and free the state.
///
/// # Safety
/// `es` was made by `spawn_editor` (a `Box`), and nothing uses it after this call.
#[expect(unsafe_code)]
unsafe fn spawn_editor_free(es: *mut spawn_editor_state) {
    // SAFETY: as the caller says.
    let es = unsafe { Box::from_raw(es) };
    _ = std::fs::remove_file(&es.path);
}

/// The edit is not wanted any more: the editor goes on, but the callback is not called.
///
/// # Safety
/// `es` is null or points to a state that `spawn_editor` made.
#[expect(unsafe_code)]
pub unsafe fn spawn_cancel_editor(es: *mut spawn_editor_state) {
    // SAFETY: as the caller says.
    if let Some(es) = unsafe { es.as_mut() } {
        es.cb = None;
        es.arg = null_mut();
    }
}

/// The process of the editor, or -1 if there is none.
///
/// # Safety
/// `es` is null or points to a state that `spawn_editor` made.
#[expect(unsafe_code)]
pub unsafe fn spawn_get_editor_pid(es: *mut spawn_editor_state) -> pid_t {
    // SAFETY: as the caller says.
    unsafe { es.as_ref() }.map_or(-1, |es| es.pid)
}

/// While an editor is open, say so in the middle of the screen of the mode of the pane (adapter
/// for the screen code).
///
/// # Safety
/// `wp` is a valid pane and `es` is null or points to a state that `spawn_editor` made.
#[expect(unsafe_code)]
pub unsafe fn spawn_editor_draw_waiting(wp: *mut window_pane, es: *mut spawn_editor_state) {
    if es.is_null() {
        return;
    }
    // SAFETY: as the caller says. The screen is written by the screen code, which does not run
    // here.
    unsafe {
        let s = window_pane_screen_ptr(wp);
        let sx = (*s).size_x();
        let sy = (*s).size_y();
        if sx == 0 || sy == 0 {
            return;
        }

        let pid = spawn_get_editor_pid(es);
        let text = if pid == -1 {
            "WAITING FOR EDITOR".to_string()
        } else {
            format!("WAITING FOR EDITOR (PID {pid})")
        };

        let textlen = text.len() as u32;
        let box_w = textlen + 4;
        let box_h = 3;
        if sx < box_w || sy < box_h {
            return;
        }
        let x = (sx - box_w) / 2;
        let y = (sy - box_h) / 2;
        let text_x = x + (box_w - textlen) / 2;

        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        let mut ctx = screen_write_start(s);
        ctx.cursormove(x as i32, y as i32, 0);
        ctx.draw_box(box_w, box_h, box_lines::BOX_LINES_DEFAULT, Some(&gc));
        ctx.cursormove(x as i32 + 1, y as i32 + 1, 0);
        ctx.clearcharacter(box_w - 2, gc.bg as u32);
        ctx.cursormove(text_x as i32, y as i32 + 1, 0);
        screen_write_nputs!(ctx, (box_w - 2) as isize, &gc, "{}", text);
        screen_write_stop(&raw mut ctx);
    }
}

/// The pane of an editor has exited: read the file and call the callback.
///
/// # Safety
/// `wp` is a valid pane. Its editor is null or a state that `spawn_editor` made, and the callback
/// of the state is valid for its argument.
#[expect(unsafe_code)]
pub unsafe fn spawn_editor_finish(wp: *mut window_pane) {
    // SAFETY: as the caller says. The editor field is written by `spawn_editor`.
    let es = unsafe {
        let es = (*wp).editor;
        if es.is_null() {
            return;
        }
        (*wp).editor = null_mut();
        es
    };

    let mut status = 128 + libc::SIGHUP;
    // SAFETY: as the caller says.
    let (ready, pane_status) = unsafe {
        (
            (*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY),
            (*wp).status,
        )
    };
    if ready {
        if libc::WIFEXITED(pane_status) {
            status = libc::WEXITSTATUS(pane_status);
        } else if libc::WIFSIGNALED(pane_status) {
            status = libc::WTERMSIG(pane_status) + 128;
        }
    }

    // SAFETY: `es` is a state that `spawn_editor` made, and this call is its last user.
    let (cb, arg, path) = unsafe { ((*es).cb, (*es).arg, (*es).path.clone()) };
    let Some(cb) = cb else {
        // SAFETY: as above.
        unsafe { spawn_editor_free(es) };
        return;
    };
    if status != 0 {
        // SAFETY: as the caller says; a null buffer says that the edit failed.
        unsafe { cb(null_mut(), 0, arg) };
        // SAFETY: as above.
        unsafe { spawn_editor_free(es) };
        return;
    }

    let mut buf: *mut u8 = null_mut();
    let mut len = 0;
    if let Ok(data) = std::fs::read(&path)
        && !data.is_empty()
    {
        // SAFETY: the buffer is new, and `data` has `data.len()` bytes for it.
        unsafe {
            buf = xmalloc(data.len()).as_ptr().cast();
            std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
        }
        len = data.len();
    }

    // SAFETY: as the caller says; the callback owns the buffer.
    unsafe { cb(buf, len, arg) };
    // SAFETY: as above.
    unsafe { spawn_editor_free(es) };
}

/// Run the editor on a copy of `buf` in a floating pane of the current window of the session of
/// `c`. When it has exited, `cb` gets the new text. Return null if the editor could not be
/// started.
///
/// # Safety
/// `c` is null or a valid client, and `cb` is valid for `arg`.
#[expect(unsafe_code)]
pub unsafe fn spawn_editor(
    c: *mut client,
    buf: &[u8],
    cb: spawn_finish_edit_cb,
    arg: *mut c_void,
) -> *mut spawn_editor_state {
    // SAFETY: as the caller says.
    let Some(client) = NonNull::new(c).map(|c| unsafe { client_id_of(c.as_ptr()) }) else {
        return null_mut();
    };
    let Some(s) = with_state(|st| st.clients.with(client, client_session_id)).flatten() else {
        return null_mut();
    };
    let Some(wl) = session_curw(s) else {
        return null_mut();
    };
    let Some(w) = winlink_window(wl) else {
        return null_mut();
    };

    if with_state(|st| st.windows.with_any(w, |win| win.modal_id.is_some())) == Some(true) {
        return null_mut();
    }

    let editor = options_global_string("editor");
    if editor.is_empty() {
        return null_mut();
    }

    // The file is made by mkstemp, so that it is private to the user and nobody else can have
    // made it before.
    let mut path = *b"/tmp/tmux.XXXXXXXX\0";
    // SAFETY: `path` is a writable C string that ends in the six `X` that mkstemp wants.
    let fd = unsafe { libc::mkstemp(path.as_mut_ptr().cast()) };
    if fd == -1 {
        return null_mut();
    }
    let path = String::from_utf8_lossy(&path[..path.len() - 1]).into_owned();
    // SAFETY: fd is a file that mkstemp has just opened and nothing else owns.
    let mut f = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
    if std::io::Write::write_all(&mut f, buf).is_err() {
        drop(f);
        _ = std::fs::remove_file(&path);
        return null_mut();
    }
    drop(f);

    let es = Box::into_raw(Box::new(spawn_editor_state {
        path,
        pid: -1,
        cb,
        arg,
    }));

    let (wsx, wsy, active) = with_state(|st| {
        st.windows
            .with_any(w, |win| (win.sx, win.sy, win.active_id))
    })
    .unwrap_or_default();
    let sx = (wsx * 9 / 10).clamp(PANE_MINIMUM, wsx.max(PANE_MINIMUM));
    let sy = (wsy * 9 / 10).clamp(PANE_MINIMUM, wsy.max(PANE_MINIMUM));
    let px = (wsx / 2).saturating_sub(sx / 2);
    let py = (wsy / 2).saturating_sub(sy / 2);
    // SAFETY: the table gives the pointer of the live window just now.
    unsafe { window_push_zoom(window_ptr(w), false, true) };
    let lg = layout_geometry {
        sx,
        sy,
        xoff: px as i32,
        yoff: py as i32,
    };
    let Some(lc) = layout_floating_pane(w, None, lg) else {
        // SAFETY: as above.
        unsafe { window_pop_zoom(window_ptr(w)) };
        // SAFETY: `es` is the state that was made above, and nothing else has it.
        unsafe { spawn_editor_free(es) };
        return null_mut();
    };

    // The command is the editor and the file, the same text as for the popup editor. The
    // file name has only letters and digits.
    // SAFETY: `es` is the state that was made above.
    let cmd = unsafe { format!("{} {}", String::from_utf8_lossy(&editor), (*es).path) };
    // A C string ends at its first NUL.
    let cmd = CString::new(until_nul(cmd.as_bytes())).unwrap_or_default();
    let mut cmd_ptr: *mut u8 = cmd.as_ptr().cast_mut().cast();
    let env = environ_create().as_ptr();
    // SAFETY: a context is valid with all zero bytes (no pointers, no flags, no cell).
    let mut sc: spawn_context = unsafe { zeroed() };
    sc.s = session_ptr_any(s);
    sc.wl = winlink_ptr(wl);
    sc.tc = c;
    sc.wp0 = active.map_or(null_mut(), pane_ptr_any);
    sc.set_cell(lc);
    sc.argc = 1;
    sc.argv = &raw mut cmd_ptr;
    sc.environ = env;
    sc.idx = -1;
    sc.cwd = c!("/tmp/");
    sc.flags =
        spawn_flags::SPAWN_FLOATING | spawn_flags::SPAWN_MODAL | spawn_flags::SPAWN_FLOATOVERZOOM;

    let mut cause = null_mut();
    // SAFETY: the context is valid, and `cause` is a place for the error text.
    let wp = unsafe { spawn_pane(&raw mut sc, &raw mut cause) };
    // SAFETY: `env` is an environment that this function made.
    unsafe { environ_free(env) };
    drop(cmd);
    let Some(wp) = NonNull::new(wp).map(|wp| {
        // SAFETY: `spawn_pane` gave a valid pane.
        unsafe { pane_id_of(wp.as_ptr()) }
    }) else {
        // SAFETY: as above.
        unsafe { free_(cause) };
        // SAFETY: as above.
        unsafe { window_pop_zoom(window_ptr(w)) };
        // SAFETY: as above.
        unsafe { spawn_editor_free(es) };
        return null_mut();
    };
    // SAFETY: as above.
    unsafe { window_pop_zoom(window_ptr(w)) };
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if let Some(oo) = p.options.as_deref_mut() {
                oo.set_number("remain-on-exit", 0);
            }
            // SAFETY: `es` is valid: the pane keeps it until the editor has finished.
            unsafe { (*es).pid = p.pid };
            p.editor = es;
        })
    });
    es
}
