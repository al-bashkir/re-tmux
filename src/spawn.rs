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
// No forbid: two items use `unsafe`, each with its own `expect`: `spawn_reset_control_clients`
// (the control code takes pointers of the client and of the pane), and
// `spawn_editor_draw_waiting` (the screen write takes the pointer of a screen).
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;

use crate::cmd_::{argv_log, argv_stringify};
use crate::libc::{STDERR_FILENO, TCSANOW, VERASE};
use crate::options_::*;
use crate::*;

/// What the spawn code needs to make a window or a pane: the objects by ID, and the arguments, the
/// environment and the directory that the command gave. A command gives a `WindowSpec` or a
/// `PaneSpec`, and the `_spec` functions make this from it.
struct Spawn<'a> {
    /// The command queue item of the command that spawns (none: not made by a command).
    item: Option<CmdqItemId>,
    s: SessionId,
    wl: Option<WinlinkId>,
    /// The client that makes the window or pane (none, or a client that is gone, is no client).
    tc: Option<ClientId>,
    wp0: Option<PaneId>,
    /// The layout cell of the new pane.
    cell: Option<LayoutCellId>,
    /// The name of the window (it ends at its first NUL byte).
    name: Option<&'a [u8]>,
    argv: &'a [&'a CStr],
    environ: &'a Environ,
    idx: i32,
    cwd: Option<&'a CStr>,
    flags: spawn_flags,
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

/// A string option of a session, up to its first NUL byte (empty if the session or its options are
/// gone).
fn session_string_option(s: SessionId, name: &str) -> Vec<u8> {
    with_state(|st| {
        st.sessions.with_any(s, |s| {
            s.options
                .as_deref()
                .map(|o| until_nul(&o.string(name)).to_vec())
        })
    })
    .flatten()
    .unwrap_or_default()
}

/// The name of a session.
fn session_name(s: SessionId) -> String {
    with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())).unwrap_or_default()
}

/// Log a spawn.
fn spawn_log(from: &str, g: &Spawn) {
    let name = g.name.map_or(&b"none"[..], until_nul);
    log_debug!("{}: name={}, flags={:#x}", from, _b(name), g.flags);

    let tmp = match (g.wl, g.wp0) {
        (Some(wl), Some(wp)) => format!("wl={} wp0=%{}", winlink_idx(wl).unwrap_or(0), wp.0),
        (Some(wl), None) => format!("wl={} wp0=none", winlink_idx(wl).unwrap_or(0)),
        (None, Some(wp)) => format!("wl=none wp0=%{}", wp.0),
        (None, None) => "wl=none wp0=none".to_string(),
    };
    log_debug!("{}: s=${} {} idx={}", from, g.s.0, tmp, g.idx);
}

/// Fire the event for a new pane, with its command and current path.
fn spawn_fire_pane_created(g: &Spawn<'_>, wp: PaneId) {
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

/// What a command gives to make a window, or to respawn the first pane of one (`wl` and the
/// `SPAWN_RESPAWN` flag).
pub struct WindowSpec<'a> {
    /// The command that makes the window, none for the restore of a saved state.
    pub item: Option<CmdqItemId>,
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

/// Make a window in a session, or respawn one. An error is the text that the user sees.
pub fn spawn_window_spec(spec: &WindowSpec) -> Result<WinlinkId, String> {
    if session_ptr_any(spec.s).is_null() {
        // The session is gone: C would use the pointer that it freed.
        return Err(String::new());
    }
    let mut g = Spawn {
        // An item, a winlink or a client that is gone is none.
        item: spec.item.filter(|&item| cmdq_item_exists(item)),
        s: spec.s,
        wl: spec.wl.filter(|&wl| !winlink_ptr(wl).is_null()),
        tc: spec.tc.filter(|&tc| !client_ptr_any(tc).is_null()),
        wp0: None,
        cell: None,
        name: spec.name,
        argv: &spec.argv,
        environ: &spec.environ,
        idx: spec.idx,
        cwd: spec.cwd,
        flags: spec.flags,
    };
    spawn_window_graph(&mut g)
}

/// The steps of `spawn_window`. An error is the text that the user sees.
fn spawn_window_graph(g: &mut Spawn<'_>) -> Result<WinlinkId, String> {
    let s = g.s;
    let mut idx = g.idx;
    let respawn = g.flags.intersects(SPAWN_RESPAWN);

    spawn_log("spawn_window", g);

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

        let Some(wp0) = window_respawn_first_pane_id(w) else {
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
        let tc = g.tc;
        let size = default_window_size(tc, s, None, None);
        let w = window_create_id(size.sx, size.sy, size.xpixel, size.ypixel);
        if session_curw(s).is_none() {
            session_set_curw_id(s, Some(wl));
        }
        with_state(|st| st.windows.with_mut_any(w, |win| win.latest = tc));
        winlink_set_window_id(wl, w);
        window = Some(w);
    }
    g.flags |= SPAWN_NONOTIFY;

    // Spawn the pane.
    if let Err(text) = spawn_pane_graph(g) {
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
        if let Some(name) = g.name {
            with_state(|st| {
                st.windows.with_mut_any(w, |win| {
                    win.set_name_bytes(until_nul(name));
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
        window_set_fill_cells_id(w);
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
        .any(|wp| with_state(|st| st.panes.with_any(wp, window_pane::has_pty)) == Some(true))
}

/// The current winlink of a session.
fn session_curw(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| st.sessions.with_any(s, |s| s.curw_id)).flatten()
}

/// What a command gives to make a pane in a window, or to respawn one (the `SPAWN_RESPAWN` flag).
pub struct PaneSpec<'a> {
    /// The command that makes the pane, none for the restore of a saved state or for an editor.
    pub item: Option<CmdqItemId>,
    pub s: SessionId,
    pub wl: WinlinkId,
    /// The client that makes the pane: with no item, it is the client of the pane.
    pub tc: Option<ClientId>,
    /// The pane to split, or to respawn.
    pub wp0: Option<PaneId>,
    /// The layout cell of the new pane.
    pub cell: Option<LayoutCellId>,
    pub argv: Vec<&'a CStr>,
    pub environ: Environ,
    pub cwd: Option<&'a CStr>,
    pub flags: spawn_flags,
}

/// Make a pane in a window, or respawn one. An error is the text that the user sees.
pub fn spawn_pane_spec(spec: &PaneSpec) -> Result<PaneId, String> {
    if session_ptr_any(spec.s).is_null() || winlink_ptr(spec.wl).is_null() {
        // The session or the winlink is gone: C would use the pointer that it freed.
        return Err(String::new());
    }
    let g = Spawn {
        // An item, a client or a pane that is gone is none.
        item: spec.item.filter(|&item| cmdq_item_exists(item)),
        s: spec.s,
        wl: Some(spec.wl),
        tc: spec.tc.filter(|&tc| !client_ptr_any(tc).is_null()),
        wp0: spec.wp0.filter(|&wp| !pane_ptr_any(wp).is_null()),
        cell: spec.cell,
        name: None,
        argv: &spec.argv,
        environ: &spec.environ,
        idx: -1,
        cwd: spec.cwd,
        flags: spec.flags,
    };
    spawn_pane_graph(&g)
}

/// The working directory of a new pane (none if the pane keeps the directory that it has). The
/// directory of the command is expanded as a format, and a relative one is joined to the
/// directory of the client.
fn spawn_cwd(g: &Spawn<'_>, c: Option<ClientId>, ts: Option<SessionId>) -> Option<CString> {
    if let Some(dir) = g.cwd {
        let cwd = if g.item.is_none() {
            dir.to_owned()
        } else {
            let expanded = FormatTree::defaulted(g.item, c, ts, None, None).expand(dir.to_bytes());
            // The directory is a C string: it ends at its first NUL byte.
            CString::new(until_nul(&expanded)).unwrap_or_default()
        };
        if cwd.to_bytes().first() == Some(&b'/') {
            return Some(cwd);
        }
        let mut joined = server_client_get_cwd_id(c, ts).into_bytes();
        if !cwd.to_bytes().is_empty() {
            joined.push(b'/');
        }
        joined.extend_from_slice(cwd.to_bytes());
        // The pieces are C strings: they have no NUL, so the conversion cannot fail.
        Some(CString::new(joined).unwrap_or_default())
    } else if !g.flags.intersects(SPAWN_RESPAWN) {
        Some(server_client_get_cwd_id(c, ts))
    } else {
        None
    }
}

/// Tell the control clients that the buffer of a pane is replaced: what they had queued of the old
/// buffer is dropped (adapter for the control code, which takes pointers).
#[expect(
    unsafe_code,
    reason = "control_reset_pane takes the pointers of a client and of a pane"
)]
fn spawn_reset_control_clients(wp: PaneId) {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    for c in all_clients().map(NonNull::as_ptr) {
        // SAFETY: the table gave the client just now, and the pane is the pointer of a pane that
        // the table holds. `control_reset_pane` removes neither of them.
        unsafe {
            if (*c).flags.intersects(client_flag::CONTROL) {
                control_reset_pane(c, wp);
            }
        }
    }
}

/// Get rid of the old process of a pane that is respawned: its buffer, its descriptor, its modes,
/// its screen and its parser, and what the control clients had queued. The pane is live and has
/// no process (or has one that `SPAWN_KILL` says to replace).
fn spawn_reset_pane(wp: PaneId) {
    // The event goes first, then the descriptor.
    let old = with_state(|st| st.panes.with_mut_any(wp, |p| (p.event.take(), p.fd.take())));
    if let Some((event, fd)) = old {
        drop(event);
        if let Some(fd) = fd {
            sys::close(fd);
        }
    }
    window_pane_reset_mode_all_id(wp);
    let ictx = with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            screen_reinit(&mut p.base);
            p.ictx.take()
        })
    })
    .flatten();
    // The parser drops outside the scope: its drop calls server code.
    drop(ictx);

    // The old buffer is gone and the new one starts empty, so
    // offsets into the old buffer no longer mean anything. Reset
    // them, and drop output control clients still had queued.
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.offset.used = 0;
            p.base_offset = 0;
            p.pipe_offset.used = 0;
        })
    });
    spawn_reset_control_clients(wp);

    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.flags &= !(window_pane_flags::PANE_STATUSREADY | window_pane_flags::PANE_STATUSDRAWN);
        })
    });
}

/// Store the command, the arguments and the working directory in a new pane.
fn spawn_set_command(g: &Spawn<'_>, wp: PaneId, cwd: Option<CString>) {
    // Now we have a pane with nothing running in it ready for the new
    // process. Work out the command and arguments and store the working
    // directory.
    let argv: Vec<CString> = if g.argv.is_empty() && !g.flags.intersects(SPAWN_RESPAWN) {
        let cmd = session_string_option(g.s, "default-command");
        if cmd.is_empty() {
            Vec::new()
        } else {
            // The text ends at its first NUL byte, so it has none inside.
            vec![CString::new(cmd).unwrap_or_default()]
        }
    } else {
        g.argv.iter().map(|&arg| arg.to_owned()).collect()
    };
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if cwd.is_some() {
                p.cwd = cwd;
            }
            // Replace the stored arguments if there are new ones. If not, the
            // existing ones will be used (they will only exist for respawn).
            if !argv.is_empty() {
                p.argv = argv;
            }
        })
    });
}

/// The steps of `spawn_pane`. An error is the text that the user sees.
fn spawn_pane_graph(g: &Spawn<'_>) -> Result<PaneId, String> {
    let s = g.s;
    // There is no command queue item when the pane is not made by a command (the editor of
    // a mode): the session of the pane and the client of the spawn stand in for them.
    let (ts, c) = match g.item {
        None => (Some(s), g.tc),
        Some(item) => (
            cmdq_get_target_id(item)
                .s
                .filter(|&s| !session_ptr_any(s).is_null()),
            cmdq_get_client_id(item).filter(|&c| !client_ptr_any(c).is_null()),
        ),
    };
    let (Some(wl), Some(w)) = (g.wl, g.wl.and_then(winlink_window)) else {
        return Err(String::new());
    };

    spawn_log("spawn_pane", g);

    if g.flags.intersects(spawn_flags::SPAWN_MODAL) {
        if !g.flags.intersects(spawn_flags::SPAWN_FLOATING) {
            return Err("modal pane must be floating".to_string());
        }
        let modal = with_state(|st| st.windows.with_any(w, |win| win.modal_id)).flatten();
        if modal.is_some() {
            return Err("window already has a modal pane".to_string());
        }
    }

    let cwd = spawn_cwd(g, c, ts);

    // If we are respawning then get rid of the old process. Otherwise
    // either create a new cell or assign to the one we are given.
    let hlimit = session_number_option(s, "history-limit") as u32;
    let new_wp;
    if g.flags.intersects(SPAWN_RESPAWN) {
        let Some(wp0) = g.wp0 else {
            return Err(String::new());
        };
        let active = with_state(|st| st.panes.with_any(wp0, window_pane::has_pty)) == Some(true);
        if active && !g.flags.intersects(SPAWN_KILL) {
            let (idx, _) = window_pane_index_id(wp0);
            return Err(format!(
                "pane {}:{}.{} still active",
                session_name(s),
                winlink_idx(wl).unwrap_or(0),
                idx
            ));
        }
        spawn_reset_pane(wp0);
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

    spawn_set_command(g, new_wp, cwd);

    spawn_process(g, new_wp, w, c)?;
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

/// The program that the child of a pane runs, with its arguments and its environment `env`. With
/// more than one argument it is the first argument, found in the `PATH` of the child. With one
/// argument it is `$SHELL -c` that argument, and with none it is a login shell. A pane with no shell
/// has no program (the exec of a null shell fails in C, and the child ends).
fn spawn_child_exec(
    env: &Environ,
    shell: Option<&CStr>,
    argv: &[CString],
) -> Option<sys::ChildExec> {
    let vars = environ_vars(env);
    if argv.len() > 1 {
        return Some(sys::ChildExec::new(
            &vars,
            argv[0].clone(),
            argv.to_vec(),
            true,
        ));
    }
    let shell = shell?;
    let argv0 =
        CString::new(shell_argv0_bytes(shell.to_bytes(), argv.is_empty())).unwrap_or_default();
    let args = match argv {
        [tmp] => vec![argv0, c"-c".to_owned(), tmp.clone()],
        _ => vec![argv0],
    };
    Some(sys::ChildExec::new(&vars, shell.to_owned(), args, false))
}

/// Start the process of a pane: its environment, its size, and the fork. The child changes its
/// terminal and runs the command or the shell. The parent gives the pane its descriptor, its
/// process and its event. A pane of an empty command has no process. If the fork fails, a pane
/// that was new is taken out of the window again and the error is the text that the user sees
/// (adapter for the process, pty, environment and signal code, which take pointers).
fn spawn_process(
    g: &Spawn<'_>,
    wp: PaneId,
    w: WindowId,
    c: Option<ClientId>,
) -> Result<(), String> {
    let (xpixel, ypixel) =
        with_state(|st| st.windows.with_any(w, |win| (win.xpixel, win.ypixel))).unwrap_or_default();
    // Create an environment for this pane.
    let none = environ_flags::empty();
    let mut child = environ_for_session(Some(g.s), false);
    g.environ.copy_to(&mut child);
    child.set(b"TMUX_PANE", none, format!("%{}", wp.0).as_bytes());

    // Then the PATH environment variable. The session one is replaced from
    // the client if there is one because otherwise running "tmux new
    // myprogram" wouldn't work if myprogram isn't in the session's path.
    let client_path = c.and_then(|c| {
        with_state(|st| {
            st.clients.with_any(c, |c| {
                // only unattached clients
                if client_session_id(c).is_some() {
                    return None;
                }
                // A removed variable prints as a null pointer does.
                c.environ_ref()
                    .and_then(|env| env.find(b"PATH"))
                    .map(|ee| ee.value().unwrap_or(b"(null)").to_vec())
            })
        })
        .flatten()
    });
    if let Some(path) = client_path {
        child.set(b"PATH", none, &path);
    }
    if child.find(b"PATH").is_none() {
        child.set(b"PATH", none, _PATH_DEFPATH_STR.as_bytes());
    }

    // Then the shell. If respawning, use the old one.
    if !g.flags.intersects(SPAWN_RESPAWN) {
        let mut tmp = session_string_option(g.s, "default-shell");
        if !checkshell_bytes(&tmp) {
            tmp = _PATH_BSHELL_STR.as_bytes().to_vec();
        }
        // The text ends at its first NUL byte, so it has none inside.
        let shell = CString::new(tmp).unwrap_or_default();
        with_state(|st| st.panes.with_mut_any(wp, |p| p.shell = Some(shell)));
    }
    // What the pane has now. The child gets copies: it must not read the tables.
    let (shell, argv, cwd, size) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            (
                p.shell.clone(),
                p.argv.clone(),
                p.cwd.clone(),
                (p.base.size_x(), p.base.size_y()),
            )
        })
    })
    .unwrap_or_default();
    // A pane that has no shell shows as "(null)", as C prints a null string.
    let shell_text = shell
        .as_ref()
        .map_or(&b"(null)"[..], |shell| shell.to_bytes());
    child.set(b"SHELL", none, shell_text);

    // Log the arguments we are going to use.
    log_debug!("spawn_pane: shell={}", _b(shell_text));
    let words: Vec<&[u8]> = argv.iter().map(|arg| arg.to_bytes()).collect();
    if !words.is_empty() {
        let cp = String::from_utf8_lossy(&argv_stringify(&words)).into_owned();
        log_debug!("spawn_pane: cmd={}", cp);
    }
    log_debug!(
        "spawn_pane: cwd={}",
        _b(cwd.as_ref().map_or(&b"(null)"[..], |cwd| cwd.to_bytes()))
    );
    argv_log("spawn_pan", &words);
    child.log("spawn_pan: environment ");

    // Initialize the window size.
    let (cols, rows) = (size.0 as u16, size.1 as u16);
    let ws = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: (xpixel * cols as u32) as u16,
        ws_ypixel: (ypixel * rows as u32) as u16,
    };

    // The terminal characters of the session and of the options, for the child to set: they are
    // read here, so the child reads no table.
    let session_cc = with_state(|st| {
        st.sessions
            .with_any(g.s, |s| s.tio.as_deref().map(|tio| tio.c_cc))
    })
    .flatten();
    let backspace = options_global_number("backspace") as u64;
    let verase = if backspace >= 0x7f {
        b'\x7f'
    } else {
        backspace as u8
    };

    // Block signals until fork has completed.
    let oldset = sys::sigprocmask_block_all().unwrap_or_default();
    'complete: {
        // If the command is empty, don't fork a child process.
        if g.flags.intersects(SPAWN_EMPTY) {
            with_state(|st| {
                st.panes.with_mut_any(wp, |p| {
                    p.flags |= window_pane_flags::PANE_EMPTY;
                    p.base.mode &= !mode_flag::MODE_CURSOR;
                    p.base.mode |= mode_flag::MODE_CRLF;
                    // The process of a respawned pane has gone (or is going): its exit must not
                    // close the empty pane.
                    p.pid = 0;
                })
            });
            break 'complete;
        }
        with_state(|st| {
            st.panes
                .with_mut_any(wp, |p| p.flags &= !window_pane_flags::PANE_EMPTY)
        });

        // Store current working directory and change to new one.
        let home = find_home();
        let path = std::env::current_dir();
        let mut actual_cwd: Option<&CStr> = None;
        if path.is_ok() {
            if let Some(cwd) = &cwd
                && std::env::set_current_dir(OsStr::from_bytes(cwd.to_bytes())).is_ok()
            {
                actual_cwd = Some(cwd);
            } else if let Some(home) = home
                && std::env::set_current_dir(OsStr::from_bytes(home.to_bytes())).is_ok()
            {
                actual_cwd = Some(home);
            } else if std::env::set_current_dir("/").is_ok() {
                actual_cwd = Some(c"/");
            }
        }
        // Change back to the old working directory, or home, or /.
        let restore_cwd = || {
            if actual_cwd.is_some()
                && !path
                    .as_ref()
                    .is_ok_and(|p| std::env::set_current_dir(p).is_ok())
                && !home.is_some_and(|h| {
                    std::env::set_current_dir(OsStr::from_bytes(h.to_bytes())).is_ok()
                })
            {
                let _ = std::env::set_current_dir("/");
            }
        };

        // Everything that the child needs is made here, before the fork: the PWD variable, the
        // program with its arguments and its environment, and the process of the server (for the
        // signals).
        if let Some(cwd) = actual_cwd {
            child.set(b"PWD", none, cwd.to_bytes());
        }
        let exec = spawn_child_exec(&child, shell.as_deref(), &argv);
        let tp = server_proc();

        // Fork the new process. The name of the terminal comes in `tty`: the child keeps its copy
        // of the tables, so only the parent writes it into the pane.
        let mut proc_child = None;
        let mut tty = [0u8; TTY_NAME_MAX];
        match sys::forkpty(&ws, Some(&mut tty)) {
            Err(error) => {
                with_state(|st| {
                    st.panes.with_mut_any(wp, |p| {
                        p.pid = -1;
                        p.fd = None;
                    })
                });
                restore_cwd();
                let cause = format!("fork failed: {error}");
                if !g.flags.intersects(SPAWN_RESPAWN) {
                    server_client_remove_pane_id(wp);
                    layout_close_pane(wp);
                    window_remove_pane_id(w, wp);
                }
                let _ = sys::sigprocmask_set(&oldset);
                return Err(cause);
            }
            Ok(sys::ForkPty::Parent(pid, master)) => {
                with_state(|st| {
                    st.panes.with_mut_any(wp, |p| {
                        p.pid = pid;
                        p.fd = Some(master);
                        p.tty = tty;
                    })
                });
            }
            Ok(sys::ForkPty::Child(token)) => {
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
                let pid = with_state(|st| st.panes.with_any(wp, |p| p.pid)).unwrap_or(-1);
                if let Err(cause) = crate::compat::systemd::systemd_move_pid_to_new_cgroup(pid) {
                    log_debug!(
                        "spawn_process: moving pane to new cgroup failed: {}",
                        _b(&cause.unwrap_or_default())
                    );
                }
            }
            break 'complete;
        };

        // Child process. It takes no lock and makes no allocation: all that it needs was made
        // before the fork (see `sys::fork` for why, and for the order of the steps).
        // The PWD variable is in the environment that `exec` holds.
        // Update terminal escape characters from the session if available and
        // force VERASE to tmux's backspace.
        let Ok(mut now) = sys::tcgetattr_stdin() else {
            sys::exit_now(1);
        };
        if let Some(cc) = session_cc {
            now.c_cc = cc;
        }
        now.c_cc[VERASE] = verase;
        // Both supported targets (Linux, macOS) have IUTF8.
        now.c_iflag |= crate::libc::IUTF8;
        if sys::tcsetattr_stdin(TCSANOW, &now).is_err() {
            sys::exit_now(1);
        }

        // Clean up file descriptors and signals. (3.8 closes the log file after `closefrom`, so
        // it can only write to a closed descriptor: the child does not close it.)
        proc_clear_signals(tp, 1);
        sys::closefrom(STDERR_FILENO + 1);
        let _ = sys::sigprocmask_set(&oldset);

        // Update the environment and run the command, or the shell. (A pane with no shell
        // has no program, and the child ends.)
        match &exec {
            Some(exec) => exec.run(&proc_child),
            None => sys::exit_now(1),
        }
    }

    // complete:
    #[cfg(feature = "utempter")]
    {
        let cp = CString::new(format!("tmux({}).%{}", std::process::id() as c_long, wp.0))
            .unwrap_or_default();
        let added = with_state(|st| {
            st.panes.with_any(wp, |p| {
                let pty = p
                    .pty()
                    .filter(|_| !p.flags.intersects(window_pane_flags::PANE_EMPTY));
                pty.map(|fd| crate::utempter::add_record(fd, &cp)).is_some()
            })
        });
        if added == Some(true) {
            let _ = sys::kill(std::process::id() as i32, SIGCHLD);
        }
    }

    with_state(|st| {
        st.panes
            .with_mut_any(wp, |p| p.flags &= !window_pane_flags::PANE_EXITED)
    });

    let _ = sys::sigprocmask_set(&oldset);
    window_pane_set_event_id(wp);
    Ok(())
}

/// What an editor does when it has ended: it gets the new text, or none if the editor failed or
/// the file is empty.
pub type EditDone = Box<dyn FnOnce(Option<Vec<u8>>)>;

/// An editor that runs in a pane. The pane keeps it (`window_pane.editor`) until the pane has
/// exited. The file of the editor goes with the state.
pub struct spawn_editor_state {
    path: String,
    pid: pid_t,
    /// What to do with the new text (none after the edit is cancelled).
    done: Option<EditDone>,
}

impl Drop for spawn_editor_state {
    fn drop(&mut self) {
        _ = std::fs::remove_file(&self.path);
    }
}

/// The edit that runs in the pane `editor` is not wanted any more: the editor goes on, but the
/// closure is not called. Nothing happens if the pane has no editor.
pub fn spawn_cancel_editor(editor: PaneId) {
    // The closure is dropped outside the scope: its drop is code of the caller.
    let done = with_state(|st| {
        st.panes
            .with_mut_any(editor, |p| p.editor.as_mut().and_then(|es| es.done.take()))
    })
    .flatten();
    drop(done);
}

/// While an editor is open, say so in the middle of the screen of the mode of the pane `pane`. The
/// editor runs in the pane `editor`. Nothing is drawn if the pane has no editor (it has ended).
#[expect(
    unsafe_code,
    reason = "the screen of the pane is written through a pointer: the write context takes one"
)]
pub fn spawn_editor_draw_waiting(pane: PaneId, editor: PaneId) {
    let Some(pid) = with_state(|st| {
        st.panes
            .with_any(editor, |p| p.editor.as_ref().map(|es| es.pid))
    })
    .flatten() else {
        return;
    };
    let wp = pane_ptr_any(pane);
    if wp.is_null() {
        return;
    }
    // SAFETY: `wp` is the pointer of a pane that the table holds, and so is its screen. The context
    // starts and stops in this block, and nothing else writes the screen here.
    unsafe {
        let s = window_pane_screen_ptr(wp);
        let sx = (*s).size_x();
        let sy = (*s).size_y();
        if sx == 0 || sy == 0 {
            return;
        }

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

        let gc = GRID_DEFAULT_CELL;
        let mut ctx = screen_write_start(s);
        ctx.cursormove(x as i32, y as i32, 0);
        ctx.draw_box(box_w, box_h, box_lines::BOX_LINES_DEFAULT, Some(&gc));
        ctx.cursormove(x as i32 + 1, y as i32 + 1, 0);
        ctx.clearcharacter(box_w - 2, gc.bg as u32);
        ctx.cursormove(text_x as i32, y as i32 + 1, 0);
        screen_write_nputs!(ctx, (box_w - 2) as isize, &gc, "{}", text);
        ctx.stop();
    }
}

/// The pane of an editor has exited: read the file and call the closure. Nothing happens if the
/// pane has no editor.
pub fn spawn_editor_finish(wp: PaneId) {
    let Some((mut es, ready, pane_status)) = with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            let es = p.editor.take()?;
            Some((
                es,
                p.flags.intersects(window_pane_flags::PANE_STATUSREADY),
                p.status,
            ))
        })
    })
    .flatten() else {
        return;
    };

    let mut status = 128 + libc::SIGHUP;
    if ready {
        if libc::WIFEXITED(pane_status) {
            status = libc::WEXITSTATUS(pane_status);
        } else if libc::WIFSIGNALED(pane_status) {
            status = libc::WTERMSIG(pane_status) + 128;
        }
    }

    // The state (and with it the file) goes after the closure has run.
    let Some(done) = es.done.take() else {
        return;
    };
    if status != 0 {
        done(None);
        return;
    }

    // A file that cannot be read, or is empty, is a failed edit.
    done(std::fs::read(&es.path).ok().filter(|data| !data.is_empty()));
}

/// Run the editor on a copy of `buf` in a floating pane of the current window of the session of
/// the client `client`. When it has exited, `done` gets the new text. Return the pane of the
/// editor, or none if the editor could not be started (`done` is dropped then).
pub fn spawn_editor(client: ClientId, buf: &[u8], done: EditDone) -> Option<PaneId> {
    let s = with_state(|st| st.clients.with(client, client_session_id)).flatten()?;
    let wl = session_curw(s)?;
    let w = winlink_window(wl)?;

    if with_state(|st| st.windows.with_any(w, |win| win.modal_id.is_some())) == Some(true) {
        return None;
    }

    let editor = options_global_string("editor");
    if editor.is_empty() {
        return None;
    }

    // The file is made by mkstemp, so that it is private to the user and nobody else can have
    // made it before.
    let (fd, path) = sys::mkstemp(b"/tmp/tmux.XXXXXXXX").ok()?;
    let path = String::from_utf8_lossy(&path).into_owned();
    let mut f = std::fs::File::from(fd);
    if std::io::Write::write_all(&mut f, buf).is_err() {
        drop(f);
        _ = std::fs::remove_file(&path);
        return None;
    }
    drop(f);

    // The state removes the file when it is dropped.
    let mut es = Box::new(spawn_editor_state {
        path,
        pid: -1,
        done: Some(done),
    });

    let (wsx, wsy, active) = with_state(|st| {
        st.windows
            .with_any(w, |win| (win.sx, win.sy, win.active_id))
    })
    .unwrap_or_default();
    let sx = (wsx * 9 / 10).clamp(PANE_MINIMUM, wsx.max(PANE_MINIMUM));
    let sy = (wsy * 9 / 10).clamp(PANE_MINIMUM, wsy.max(PANE_MINIMUM));
    let px = (wsx / 2).saturating_sub(sx / 2);
    let py = (wsy / 2).saturating_sub(sy / 2);
    window_push_zoom_id(w, false, true);
    let lg = layout_geometry {
        sx,
        sy,
        xoff: px as i32,
        yoff: py as i32,
    };
    let Some(lc) = layout_floating_pane(w, None, lg) else {
        window_pop_zoom_id(w);
        return None;
    };

    // The command is the editor and the file, the same text as for the popup editor. The
    // file name has only letters and digits.
    let cmd = format!("{} {}", String::from_utf8_lossy(&editor), es.path);
    // A C string ends at its first NUL.
    let cmd = CString::new(until_nul(cmd.as_bytes())).unwrap_or_default();
    let spec = PaneSpec {
        item: None,
        s,
        wl,
        tc: Some(client),
        wp0: active,
        cell: Some(lc),
        argv: vec![cmd.as_c_str()],
        environ: Environ::new(),
        cwd: Some(c"/tmp/"),
        flags: spawn_flags::SPAWN_FLOATING
            | spawn_flags::SPAWN_MODAL
            | spawn_flags::SPAWN_FLOATOVERZOOM,
    };
    let result = spawn_pane_spec(&spec);
    window_pop_zoom_id(w);
    let Ok(wp) = result else {
        return None;
    };
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if let Some(oo) = p.options.as_deref_mut() {
                oo.set_number("remain-on-exit", 0);
            }
            es.pid = p.pid;
            p.editor = Some(es);
        })
    });
    Some(wp)
}
