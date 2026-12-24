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
#![forbid(unsafe_code)]

use std::rc::Rc;

use crate::json::is_c_space;
use crate::libc::{FNM_CASEFOLD, Regex, fnmatch_c, host_name, winsize};
use crate::options_::{
    OptionsOwner, options_get_number___, options_global_number, options_set_parent,
};
use crate::*;

/// Default pixel cell sizes.
pub const DEFAULT_XPIXEL: u32 = 16;
pub const DEFAULT_YPIXEL: u32 = 32;

impl winlink {
    /// A winlink with an index and no session or window, in no index and in no list.
    fn new(idx: i32) -> Self {
        Self {
            idx,
            session_id: None,
            window_id: None,
            window_ref: None,
            flags: winlink_flags::empty(),
        }
    }
}

/// The first winlink of an index, in index order, that `pred` accepts.
fn index_find(index: &winlinks, pred: impl Fn(&winlink) -> bool) -> Option<WinlinkId> {
    index
        .iter()
        .map(|(_, id)| id)
        .find(|&id| with_state(|st| st.winlinks.with(id, &pred)) == Some(true))
}

/// The winlink at a window index. A negative index is a bug of the caller: the server stops, as
/// in C.
fn index_at(index: &winlinks, idx: i32) -> Option<WinlinkId> {
    if idx < 0 {
        fatalx("bad index");
    }

    index.get(&idx)
}

/// The first free window index from `idx` on, and it wraps at `i32::MAX`. None if every index is
/// in use.
fn index_next_free(index: &winlinks, idx: i32) -> Option<i32> {
    let mut i = idx;

    loop {
        if index_at(index, i).is_none() {
            return Some(i);
        }

        if i == i32::MAX {
            i = 0;
        } else {
            i += 1;
        }

        if i == idx {
            break;
        }
    }

    None
}

/// Make a winlink in the table and put it in the index at `idx`. A negative `idx` asks for the
/// first free index from `!idx` on. None if the index is in use. The winlink has no session and
/// no window.
fn index_add(index: &mut winlinks, idx: i32) -> Option<WinlinkId> {
    let idx = if idx < 0 {
        index_next_free(index, !idx)? // -idx - 1 without overflow at i32::MIN
    } else if index_at(index, idx).is_some() {
        return None;
    } else {
        idx
    };

    let id = with_state(|st| {
        let id = WinlinkId(st.next_winlink.get());
        st.next_winlink.set(id.0.wrapping_add(1));
        id
    });
    // The table owns the winlink until winlink_remove takes it back.
    with_state(|st| st.winlinks.insert(id, Box::new(winlink::new(idx)), 0));
    index.insert(idx, id);

    Some(id)
}

/// Take a winlink out of the list of the winlinks of a window.
fn window_unlink_winlink(w: WindowId, wl: WinlinkId) {
    with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            if let Some(pos) = w.winlinks.iter().position(|&i| i == wl) {
                w.winlinks.remove(pos);
            }
        })
    });
}

/// Show a window in a winlink. The reference to the old window goes first, and then the winlink
/// goes to the end of the list of the winlinks of the new window and holds a reference to it.
pub fn winlink_set_window_id(wl: WinlinkId, w: WindowId) {
    let old = with_state(|st| st.winlinks.with_mut(wl, |x| x.window_ref.take())).flatten();
    if let Some(old) = old {
        window_unlink_winlink(old.id(), wl);
        old.release("winlink_set_window");
    }
    with_state(|st| st.windows.with_mut_any(w, |win| win.winlinks.push(wl)));
    let held = Held::with_drop_from(w, "winlink_set_window", "winlink_remove");
    with_state(|st| {
        st.winlinks.with_mut(wl, |x| {
            x.window_id = Some(w);
            x.window_ref = Some(held);
        })
    });
}

/// The first step of a remove: the winlink gives its reference to its window back. The last
/// reference fires "window-closed" and destroys the window. The winlink is still in its index, as
/// C removes the reference there.
fn winlink_drop_window(wl: WinlinkId) {
    let old = with_state(|st| st.winlinks.with_mut(wl, |x| x.window_ref.take())).flatten();
    if let Some(window_ref) = old {
        window_unlink_winlink(window_ref.id(), wl);
        drop(window_ref);
    }
}

/// The last step of a remove: the table gives the winlink back, and the drop frees it. Old
/// pointers to it dangle after this, as after a C free.
fn winlink_free(wl: WinlinkId) {
    drop(with_state(|st| st.winlinks.remove(wl)));
}

/// The ID of the window that a winlink shows (the window that its reference holds).
pub fn winlink_window(wl: WinlinkId) -> Option<WindowId> {
    with_state(|st| {
        st.winlinks
            .with(wl, |x| x.window_ref.as_ref().map(Held::id))
    })
    .flatten()
}

/// The window index of a winlink.
pub fn winlink_idx(wl: WinlinkId) -> Option<i32> {
    with_state(|st| st.winlinks.with(wl, |x| x.idx))
}

/// True if a winlink has a bell, an activity or a silence alert.
pub fn winlink_has_alert(wl: WinlinkId) -> bool {
    with_state(|st| {
        st.winlinks
            .with(wl, |x| x.flags.intersects(WINLINK_ALERTFLAGS))
    }) == Some(true)
}

/// The flags of a winlink (none if it is gone).
pub fn winlink_flags_of(wl: WinlinkId) -> winlink_flags {
    with_state(|st| st.winlinks.with(wl, |x| x.flags)).unwrap_or(winlink_flags::empty())
}

/// Change the flags of a winlink with `f`.
pub fn winlink_update_flags(wl: WinlinkId, f: impl FnOnce(&mut winlink_flags)) {
    with_state(|st| st.winlinks.with_mut(wl, |x| f(&mut x.flags)));
}

/// Put a winlink at the bottom of the stack of the last windows of a session (the order that
/// the old stack had when a session group makes a new one).
pub fn winlink_stack_append_id(s: SessionId, wl: WinlinkId) {
    with_state(|st| st.sessions.with_mut_any(s, |s| s.lastw.push(wl)));
    winlink_update_flags(wl, |f| *f |= winlink_flags::WINLINK_VISITED);
}

/// The number of winlinks of a session.
pub fn session_winlink_count(s: SessionId) -> u32 {
    with_state(|st| st.sessions.with_any(s, |s| s.windows.len() as u32)).unwrap_or(0)
}

/// The first winlink of a session, in index order, that shows a window.
pub fn session_winlink_for_window(s: SessionId, w: WindowId) -> Option<WinlinkId> {
    with_state(|st| {
        st.sessions.with_any(s, |s| {
            index_find(&s.windows, |wl| {
                wl.window_ref.as_ref().map(Held::id) == Some(w)
            })
        })
    })
    .flatten()
}

/// Remove a winlink from an index that the caller owns (a local one that `RbIndex::take` gave)
/// and free it. The steps are the steps of `winlink_remove`: the window reference first, so the
/// last reference fires "window-closed" while the winlink is in the index.
pub fn winlink_remove_from(index: &mut winlinks, wl: WinlinkId) {
    let Some(idx) = winlink_idx(wl) else {
        return;
    };

    winlink_drop_window(wl);
    if index.get(&idx) == Some(wl) {
        index.remove(&idx);
    }
    winlink_free(wl);
}

/// Remove a winlink from the index of a session and free it (the steps of `winlink_remove`).
pub fn session_winlink_remove(s: SessionId, wl: WinlinkId) {
    let Some(idx) = with_state(|st| st.winlinks.with(wl, |x| x.idx)) else {
        return;
    };

    // The reference goes before the winlink leaves the index, as in C.
    winlink_drop_window(wl);
    with_state(|st| {
        st.sessions.with_mut_any(s, |s| {
            if s.windows.get(&idx) == Some(wl) {
                s.windows.remove(&idx);
            }
        })
    });
    winlink_free(wl);
}

/// The winlink of a session at a window index. A negative index is a bug of the caller: the
/// server stops, as in C.
pub fn session_winlink_at(s: SessionId, idx: i32) -> Option<WinlinkId> {
    with_state(|st| st.sessions.with_any(s, |s| index_at(&s.windows, idx))).flatten()
}

/// Add a winlink to a session at `idx` (a negative `idx` asks for the first free index from `!idx`
/// on). None if the index is in use. The winlink has the session, and no window yet.
pub fn session_winlink_add(s: SessionId, idx: i32) -> Option<WinlinkId> {
    let wl = with_state(|st| {
        st.sessions
            .with_mut_any(s, |s| index_add(&mut s.windows, idx))
    })
    .flatten()?;
    winlink_set_session_id(wl, s);
    Some(wl)
}

/// Set the session of a winlink.
pub fn winlink_set_session_id(wl: WinlinkId, s: SessionId) {
    with_state(|st| st.winlinks.with_mut(wl, |x| x.session_id = Some(s)));
}

/// The first winlink of a session in index order.
pub fn session_first_winlink(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.windows.first().map(|(_, id)| id))
    })
    .flatten()
}

/// The last winlink of a session in index order.
pub fn session_last_winlink(s: SessionId) -> Option<WinlinkId> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.windows.last().map(|(_, id)| id))
    })
    .flatten()
}

/// The winlink next to another one in the index of its session: `step` gets the index and the
/// window index of the winlink. None if the winlink has no session.
fn winlink_neighbour(
    wl: WinlinkId,
    step: impl FnOnce(&winlinks, &i32) -> Option<(i32, WinlinkId)>,
) -> Option<WinlinkId> {
    let (s, idx) = with_state(|st| st.winlinks.with(wl, |x| (x.session_id, x.idx)))?;
    with_state(|st| st.sessions.with_any(s?, |s| step(&s.windows, &idx)))
        .flatten()
        .map(|(_, id)| id)
}

/// The winlink after another one in the index of its session.
pub fn winlink_next_id(wl: WinlinkId) -> Option<WinlinkId> {
    winlink_neighbour(wl, RbIndex::next)
}

/// The winlink before another one in the index of its session.
pub fn winlink_previous_id(wl: WinlinkId) -> Option<WinlinkId> {
    winlink_neighbour(wl, RbIndex::prev)
}

/// Go `n` winlinks on from `wl`, and from the last one to the first one of the session `s`. None
/// if the session has no winlink.
pub fn winlink_next_by_number_id(mut wl: WinlinkId, s: SessionId, n: i32) -> Option<WinlinkId> {
    for _ in 0..n {
        wl = match winlink_next_id(wl) {
            Some(next) => next,
            None => session_first_winlink(s)?,
        };
    }

    Some(wl)
}

/// Go `n` winlinks back from `wl`, and from the first one to the last one of the session `s`.
/// None if the session has no winlink.
pub fn winlink_previous_by_number_id(mut wl: WinlinkId, s: SessionId, n: i32) -> Option<WinlinkId> {
    for _ in 0..n {
        wl = match winlink_previous_id(wl) {
            Some(previous) => previous,
            None => session_last_winlink(s)?,
        };
    }

    Some(wl)
}

/// Put a winlink on the top of the stack of the last windows of a session. It is in the stack
/// once.
pub fn winlink_stack_push_id(s: SessionId, wl: WinlinkId) {
    winlink_stack_remove_id(s, wl);
    with_state(|st| st.sessions.with_mut_any(s, |s| s.lastw.insert(0, wl)));
    with_state(|st| {
        st.winlinks
            .with_mut(wl, |x| x.flags |= winlink_flags::WINLINK_VISITED)
    });
}

/// Take a winlink out of the stack of the last windows of a session, if it is in it.
pub fn winlink_stack_remove_id(s: SessionId, wl: WinlinkId) {
    let visited = with_state(|st| {
        st.winlinks
            .with(wl, |x| x.flags.intersects(winlink_flags::WINLINK_VISITED))
    });
    if visited != Some(true) {
        return;
    }

    with_state(|st| {
        st.sessions.with_mut_any(s, |s| {
            if let Some(pos) = s.lastw.iter().position(|&i| i == wl) {
                s.lastw.remove(pos);
            }
        })
    });
    with_state(|st| {
        st.winlinks
            .with_mut(wl, |x| x.flags &= !winlink_flags::WINLINK_VISITED)
    });
}

/// Swap the windows of two winlinks (swap-window and the swap of choose-tree). Each winlink gets
/// the window of the other one, at the end of the list of the winlinks of that window, and takes
/// the reference to it with it, so each window keeps its number of references.
///
/// A winlink that has no window, or is gone, changes nothing.
pub fn winlink_swap_windows_id(a: WinlinkId, b: WinlinkId) {
    let (Some(wa), Some(wb)) = (winlink_window(a), winlink_window(b)) else {
        return;
    };
    window_unlink_winlink(wa, a);
    window_unlink_winlink(wb, b);

    // The references change places in two steps; the window IDs of the winlinks go with them.
    let held_a = with_state(|st| {
        st.winlinks.with_mut(a, |x| {
            x.window_id = Some(wb);
            x.window_ref.take()
        })
    })
    .flatten();
    let held_b = with_state(|st| {
        st.winlinks.with_mut(b, |x| {
            x.window_id = Some(wa);
            std::mem::replace(&mut x.window_ref, held_a)
        })
    })
    .flatten();
    with_state(|st| st.winlinks.with_mut(a, |x| x.window_ref = held_b));
    with_state(|st| st.windows.with_mut_any(wb, |w| w.winlinks.push(a)));
    with_state(|st| st.windows.with_mut_any(wa, |w| w.winlinks.push(b)));
}

/// The owner of a list of winlink IDs that a walk reads: the winlinks that show a window, or the
/// stack of the last windows of a session.
#[derive(Clone, Copy)]
enum WinlinkListOwner {
    Window(WindowId),
    Session(SessionId),
}

/// A list of winlink IDs (of a live or closed owner) for `IdWalk`. Each step asks the owner
/// again, so the body of a loop can change the list. The list is empty when the owner is gone.
struct WinlinkList(WinlinkListOwner);

impl WinlinkList {
    fn with_ids<R>(&self, f: impl FnOnce(&[WinlinkId]) -> R) -> Option<R> {
        with_state(|st| match self.0 {
            WinlinkListOwner::Window(w) => st.windows.with_any(w, |w| f(&w.winlinks)),
            WinlinkListOwner::Session(s) => st.sessions.with_any(s, |s| f(&s.lastw)),
        })
    }
}

impl IdList for WinlinkList {
    type Id = WinlinkId;

    fn first(&self) -> Option<WinlinkId> {
        self.with_ids(|ids| ids.first().copied()).flatten()
    }

    fn after(&self, id: WinlinkId) -> Option<WinlinkId> {
        self.with_ids(|ids| {
            let pos = ids.iter().position(|&i| i == id)?;
            ids.get(pos + 1).copied()
        })
        .flatten()
    }

    fn contains(&self, id: WinlinkId) -> bool {
        self.with_ids(|ids| ids.contains(&id)) == Some(true)
    }
}

/// The IDs of the winlinks that show a window, in the order of the links. The walk has the next
/// winlink before the body of a loop runs (see `IdWalk`).
pub fn window_winlink_ids(w: WindowId) -> impl Iterator<Item = WinlinkId> {
    IdWalk::new(WinlinkList(WinlinkListOwner::Window(w)))
}

/// The IDs of the winlinks in the stack of the last windows of a session, the top first. The
/// same walk as `window_winlink_ids`.
pub fn session_lastw_ids(s: SessionId) -> impl Iterator<Item = WinlinkId> {
    IdWalk::new(WinlinkList(WinlinkListOwner::Session(s)))
}

/// The live window with this number, as an ID (none if there is no such window).
pub fn window_find_id(id: u32) -> Option<WindowId> {
    let id = WindowId(id);
    with_state(|s| s.windows.contains(id)).then_some(id)
}

/// Set a number option of a window. A window that is gone, or has no options, changes nothing.
pub fn window_set_number_option_id(id: WindowId, name: &str, value: i64) {
    with_state(|st| {
        st.windows.with_mut_any(id, |win| {
            if let Some(oo) = win.options.as_deref_mut() {
                oo.set_number(name, value);
            }
        })
    });
}

/// The size of a window in cells (x, y) and in pixels of a cell (x, y), or none if it is gone.
pub fn window_size_id(id: WindowId) -> Option<(u32, u32, u32, u32)> {
    with_state(|st| {
        st.windows
            .with_any(id, |win| (win.sx, win.sy, win.xpixel, win.ypixel))
    })
}

impl window {
    /// A window with no pane, no link and no flag, created now, with a size in cells and in pixels
    /// of a cell. The scrollbar options (`sb`, `sb_pos`) are 0: the caller reads them from the
    /// options.
    pub(crate) fn new(
        id: u32,
        sx: u32,
        sy: u32,
        xpixel: u32,
        ypixel: u32,
        options: Option<Box<options>>,
    ) -> Self {
        let zero_time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        Self {
            id,
            latest: None,
            name: CString::default(),
            name_event: Timer::new(),
            name_time: zero_time,
            alerts_timer: Timer::new(),
            offset_timer: Timer::new(),
            activity_time: zero_time,
            creation_time: now().unwrap_or_else(|| fatal("gettimeofday failed")),
            active_id: None,
            modal_id: None,
            modal_last: None,
            was_zoomed: None,
            last_panes: Vec::new(),
            z_index: Vec::new(),
            panes: Vec::new(),
            lastlayout: -1,
            layout: LayoutTree::new(),
            old_layout: None,
            sx,
            sy,
            manual_sx: sx,
            manual_sy: sy,
            xpixel,
            ypixel,
            new_sx: 0,
            new_sy: 0,
            new_xpixel: 0,
            new_ypixel: 0,
            redraw_scene_generation: 0,
            damage: Vec::new(),
            #[cfg(feature = "images")]
            scroll_generation: 0,
            #[cfg(feature = "images")]
            scroll_pending: false,
            menu: None,
            menu_last_px: 0,
            menu_last_py: 0,
            last_new_pane_x: 0,
            last_new_pane_y: 0,
            sb: 0,
            sb_pos: 0,
            inside_cell: grid_cell::ZERO,
            outside_cell: grid_cell::ZERO,
            flags: window_flag::empty(),
            alerts_queued: 0,
            options,
            winlinks: Vec::new(),
        }
    }
}

/// Make a window of a size in cells and in pixels of a cell (0 pixels: the default).
pub fn window_create_id(sx: u32, sy: u32, mut xpixel: u32, mut ypixel: u32) -> WindowId {
    if xpixel == 0 {
        xpixel = DEFAULT_XPIXEL;
    }
    if ypixel == 0 {
        ypixel = DEFAULT_YPIXEL;
    }
    let id = take_next_window_id();
    let options = options::new(Some(OptionsOwner::GlobalWindow));
    let sb = options_get_number___(&options, "pane-scrollbars");
    let sb_pos = options_get_number___(&options, "pane-scrollbars-position");
    let mut wn = Box::new(window::new(id, sx, sy, xpixel, ypixel, Some(options)));
    wn.sb = sb;
    wn.sb_pos = sb_pos;
    // The table owns the window until window_destroy takes it back.
    let w = WindowId(id);
    with_state(|s| s.windows.insert(w, wn, 0));

    window_update_activity(w);

    log_debug!(
        "{}: @{} create {}x{} ({}x{})",
        "window_create",
        id,
        sx,
        sy,
        xpixel,
        ypixel,
    );
    w
}

/// Set the name of a window as it is (the name ends at its first NUL byte), with no event and no
/// check: for the code that makes a window and gives it a name that it has cleaned.
pub fn window_store_name_id(id: WindowId, name: &[u8]) {
    with_state(|st| st.windows.with_mut_any(id, |win| win.set_name_bytes(name)));
}

/// Set the client that used a window last (the size of the window follows it with the option
/// `window-size latest`). A client that is gone from its table is kept as none.
pub fn window_set_latest_id(id: WindowId, c: ClientId) {
    let latest = with_state(|st| st.clients.contains_any(c)).then_some(c);
    with_state(|st| st.windows.with_mut_any(id, |win| win.latest = latest));
}

/// Set the activity time of a window to now, and queue the activity alert.
pub fn window_update_activity(id: WindowId) {
    let tv = now();
    with_state(|st| {
        st.windows.with_mut_any(id, |win| {
            if let Some(tv) = tv {
                win.activity_time = tv;
            }
        })
    });
    alerts_queue_id(id, window_flag::ACTIVITY);
}

/// Destroy a window that has no reference left: its panes, its layout, its timers and its options
/// go, and the table lets it go.
fn window_destroy(w: WindowId) {
    log_debug!(
        "window @{} destroyed ({} references)",
        w.0,
        window_references(w)
    );

    // Reset the zoom by hand: window_unzoom can fire events, which can release the last
    // reference to the window and destroy it again.
    if window_is_zoomed_id(w) {
        with_state(|st| {
            st.windows
                .with_mut_any(w, |win| win.flags &= !window_flag::ZOOMED)
        });
        for wp in window_pane_ids(w) {
            with_state(|st| {
                st.panes.with_mut_any(wp, |p| {
                    p.flags &= !window_pane_flags::PANE_ZOOMED;
                    p.saved_layout_cell = None;
                })
            });
        }
    }
    with_state(|s| s.windows.close(w));

    if let Some(root) = layout_root(w) {
        layout_free_cell_id(w, root, false);
    }
    if let Some(root) = layout_saved_root(w) {
        layout_free_cell_id(w, root, false);
    }
    with_state(|st| st.windows.with_mut_any(w, |win| win.old_layout = None));

    menu_destroy(w);
    window_destroy_panes_id(w);

    // The drop frees the options here, as `options_free` did.
    let options = with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            win.name_event.del();
            win.alerts_timer.del();
            win.offset_timer.del();
            win.options.take()
        })
    });
    drop(options);

    // The drop frees the window (its options are taken out above, so it frees nothing else).
    drop(with_state(|s| s.windows.remove(w)));
}

/// Can a pane that has exited be destroyed now? False if the pane is gone.
pub fn window_pane_destroy_ready_id(id: PaneId) -> bool {
    with_state(|st| {
        st.panes.with_any(id, |wp| {
            if wp.pipe_fd.is_some()
                && wp
                    .pipe_event
                    .as_ref()
                    .is_some_and(|event| !event.output().is_empty())
            {
                return false;
            }
            // Not while the pty still has output to read, piped or not. FIONREAD of Linux does not
            // count all of it: poll makes it do so.
            if wp.pty().is_some_and(|fd| {
                if cfg!(target_os = "linux") {
                    let _ = crate::sys::wait_readable(fd, 0);
                }
                crate::sys::fionread(fd).is_ok_and(|n| n > 0)
            }) {
                return false;
            }

            if !wp.flags.intersects(window_pane_flags::PANE_EXITED) {
                return false;
            }

            // If a command queue item is blocked on this pane, wait for the exit status of the
            // child before destroying it.
            if wp.wait_item.is_some() && !wp.flags.intersects(window_pane_flags::PANE_STATUSREADY) {
                return false;
            }
            // The same for an editor, which needs the status to know if it has finished.
            if wp.editor.is_some() && !wp.flags.intersects(window_pane_flags::PANE_STATUSREADY) {
                return false;
            }
            true
        })
    })
    .unwrap_or(false)
}

/// The references to a window, live or closed (0 if the window is gone).
pub fn window_references(id: WindowId) -> u32 {
    with_state(|s| s.windows.references(id)).unwrap_or(0)
}

/// Add a reference to a window by ID. `from` is the name of the caller for the log.
pub fn window_add_ref_id(id: WindowId, from: impl std::fmt::Display) {
    let Some(refs) = with_state(|s| s.windows.add_ref(id)) else {
        return;
    };
    log_debug!("{}: @{} {}, now {}", "window_add_ref", id.0, from, refs);
}

/// Remove a reference from a window by ID. At the last reference the window-closed event fires
/// before the count goes down, and at 0 the window is destroyed now.
pub fn window_remove_ref_id(id: WindowId, from: impl std::fmt::Display) {
    // One reference means that the entry exists.
    if window_references(id) == 1 {
        events_fire_window("window-closed", id);
    }

    let Some(refs) = with_state(|s| s.windows.remove_ref(id)) else {
        return;
    };
    log_debug!("{}: @{} {}, now {}", "window_remove_ref", id.0, from, refs);

    if refs == 0 && with_state(|s| s.windows.contains_any(id)) {
        window_destroy(id);
    }
}

impl Counted for WindowId {
    fn add_ref(self, from: &'static str) {
        window_add_ref_id(self, from);
    }

    fn remove_ref(self, from: &'static str) {
        window_remove_ref_id(self, from);
    }
}

/// The references to a pane, live or closed (0 if the pane is gone).
pub fn window_pane_references(id: PaneId) -> u32 {
    with_state(|s| s.panes.references(id)).unwrap_or(0)
}

/// Add a reference to a pane by ID: it is freed when the last reference is removed, not when it
/// is destroyed.
pub fn window_pane_add_ref_id(id: PaneId, from: impl std::fmt::Display) {
    let Some(refs) = with_state(|s| s.panes.add_ref(id)) else {
        return;
    };
    log_debug!(
        "{}: %{} {}, now {}",
        "window_pane_add_ref",
        id.0,
        from,
        refs
    );
}

/// Remove a reference from a pane by ID. At 0 the pane is freed now.
pub fn window_pane_remove_ref_id(id: PaneId, from: impl std::fmt::Display) {
    let Some(refs) = with_state(|s| s.panes.remove_ref(id)) else {
        return;
    };
    log_debug!(
        "{}: %{} {}, now {}",
        "window_pane_remove_ref",
        id.0,
        from,
        refs
    );

    if refs == 0 {
        window_pane_free_id(id);
    }
}

impl Counted for PaneId {
    fn add_ref(self, from: &'static str) {
        window_pane_add_ref_id(self, from);
    }

    fn remove_ref(self, from: &'static str) {
        window_pane_remove_ref_id(self, from);
    }
}

/// Fire the event for a renamed window with the old and the new name.
fn window_fire_renamed(id: WindowId, old_name: &[u8], new_name: &[u8]) {
    let mut ep = event_payload_create();

    events_set_target_window(&mut ep, id);
    event_payload_set_window_id(&mut ep, "window", id);
    event_payload_set_string(&mut ep, "old_name", old_name);
    event_payload_set_string(&mut ep, "new_name", new_name);
    events_fire("window-renamed", ep);
}

/// Fire the event for a new active pane of a window, with the pane that was active before it.
fn window_fire_pane_changed(window: WindowId, pane: PaneId, old_pane: Option<PaneId>) {
    let mut ep = event_payload_create();

    events_set_target_pane(&mut ep, pane);
    event_payload_set_window_id(&mut ep, "window", window);
    event_payload_set_pane_id(&mut ep, "pane", pane);
    event_payload_set_pane_id(&mut ep, "new_pane", pane);
    if let Some(old_pane) = old_pane {
        event_payload_set_pane_id(&mut ep, "old_pane", old_pane);
    }
    events_fire("window-pane-changed", ep);
}

/// Fire the event for a pane that moved to another window, with the old and new window and index.
pub fn window_fire_pane_moved_id(
    pane: PaneId,
    old_window: WindowId,
    old_idx: i32,
    new_window: WindowId,
    new_idx: i32,
) {
    let mut ep = event_payload_create();

    events_set_target_pane(&mut ep, pane);
    event_payload_set_pane_id(&mut ep, "pane", pane);
    event_payload_set_window_id(&mut ep, "window", new_window);
    event_payload_set_window_id(&mut ep, "old_window", old_window);
    event_payload_set_window_id(&mut ep, "new_window", new_window);
    if old_idx != -1 {
        event_payload_set_int(&mut ep, "old_window_index", old_idx);
    }
    if new_idx != -1 {
        event_payload_set_int(&mut ep, "window_index", new_idx);
        event_payload_set_int(&mut ep, "new_window_index", new_idx);
    }
    events_fire("pane-moved", ep);
}

/// Fire the event for a prompt that was opened or closed in a pane, with its type.
fn window_fire_pane_prompt(name: &str, wp: PaneId, type_: prompt_type) {
    let mut ep = events_pane_payload(wp);
    event_payload_set_string(&mut ep, "prompt_type", prompt_type_string(type_).as_bytes());
    events_fire(name, ep);
}

/// Fire the event for a change of the mode of a pane: the name of the mode before and after it,
/// each missing if the pane has none, and if a mode was entered or left.
fn window_fire_pane_mode_changed(
    name: &str,
    wp: PaneId,
    previous: Option<&str>,
    current: Option<&str>,
    entered: bool,
) {
    let mut ep = events_pane_payload(wp);

    if let Some(current) = current {
        event_payload_set_string(&mut ep, "current_mode", current.as_bytes());
    }
    if let Some(previous) = previous {
        event_payload_set_string(&mut ep, "previous_mode", previous.as_bytes());
    }
    event_payload_set_int(&mut ep, "mode_entered", entered as i32);

    events_fire(name, ep);
}

/// Rename a window to the cleaned name (`clean_name_bytes`), and fire the event with the old and
/// the new name. The name stays if it is not valid UTF-8, and nothing is fired. The event fires
/// after the name is set, outside any scope.
pub fn window_set_name_id(id: WindowId, new_name: &[u8], untrusted: bool) {
    let Some(name) = clean_name_bytes(new_name, untrusted) else {
        return;
    };
    let names = with_state(|st| {
        st.windows.with_mut_any(id, |win| {
            let old = win.name_bytes().to_vec();
            win.set_name_bytes(name.as_bytes());
            (old, win.name_bytes().to_vec())
        })
    });
    if let Some((old, new)) = names {
        window_fire_renamed(id, &old, &new);
    }
}

/// Set the size of a window, and the size of its cells in pixels (-1: keep it; 0: the default).
/// A menu of the window is resized and the clients redraw the window; the redraw scenes of the
/// window are out of date after it.
pub fn window_resize_id(id: WindowId, sx: u32, sy: u32, mut xpixel: i32, mut ypixel: i32) {
    if xpixel == 0 {
        xpixel = DEFAULT_XPIXEL as i32;
    }
    if ypixel == 0 {
        ypixel = DEFAULT_YPIXEL as i32;
    }

    let Some((old_xpixel, old_ypixel)) =
        with_state(|st| st.windows.with_any(id, |win| (win.xpixel, win.ypixel)))
    else {
        return;
    };
    log_debug!(
        "{}: @{} resize {}x{} ({}x{})",
        "window_resize",
        id.0,
        sx,
        sy,
        if xpixel == -1 {
            old_xpixel
        } else {
            xpixel as u32
        },
        if ypixel == -1 {
            old_ypixel
        } else {
            ypixel as u32
        },
    );

    let menu = with_state(|st| {
        st.windows.with_mut_any(id, |win| {
            win.sx = sx;
            win.sy = sy;
            win.menu
        })
    })
    .flatten();
    if let Some(menu) = menu {
        menu_resize(menu, id);
        server_redraw_window_id(id);
    }
    with_state(|st| {
        st.windows.with_mut_any(id, |win| {
            if xpixel != -1 {
                win.xpixel = xpixel as u32;
            }
            if ypixel != -1 {
                win.ypixel = ypixel as u32;
            }
        })
    });
    redraw_invalidate_scene_id(id);
}

impl window_pane {
    /// The pty of the pane, if it has one.
    pub fn pty(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        self.fd.as_ref().map(std::os::fd::AsFd::as_fd)
    }

    /// Does the pane have a pty (a process runs in it, or did and has not been closed yet)?
    pub fn has_pty(&self) -> bool {
        self.fd.is_some()
    }
}

/// Add a utmp record for the terminal of a pane with a process, if the option utmp is on and it has
/// none. Without the feature utempter there are no records.
pub fn window_pane_utmp_add(id: PaneId) {
    #[cfg(feature = "utempter")]
    {
        use window_pane_flags as f;
        if options_global_number("utmp") == 0 {
            return;
        }
        let host =
            CString::new(format!("tmux({}).%{}", std::process::id(), id.0)).unwrap_or_default();
        let added = with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                if p.flags
                    .intersects(f::PANE_EMPTY | f::PANE_EXITED | f::PANE_UTMP)
                {
                    return false;
                }
                let Some(fd) = p.pty() else {
                    return false;
                };
                crate::utempter::add_record(fd, &host);
                p.flags |= f::PANE_UTMP;
                true
            })
        });
        if added == Some(true) {
            let _ = crate::sys::kill(std::process::id() as i32, libc::SIGCHLD);
        }
    }
    #[cfg(not(feature = "utempter"))]
    let _ = id;
}

/// Remove the utmp record of the terminal of a pane, if it has one.
pub fn window_pane_utmp_remove(id: PaneId) {
    #[cfg(feature = "utempter")]
    {
        let removed = with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                if !p.flags.intersects(window_pane_flags::PANE_UTMP) {
                    return false;
                }
                if let Some(fd) = p.pty() {
                    crate::utempter::remove_record(fd);
                }
                p.flags &= !window_pane_flags::PANE_UTMP;
                true
            })
        });
        if removed == Some(true) {
            let _ = crate::sys::kill(std::process::id() as i32, libc::SIGCHLD);
        }
    }
    #[cfg(not(feature = "utempter"))]
    let _ = id;
}

/// Close the pty of a pane, if it has one: the utmp record is removed, the event of the pty is
/// freed first, and then the descriptor closes.
pub fn window_pane_close_pty(id: PaneId) {
    window_pane_utmp_remove(id);
    // The pty and the event are taken out of the pane in one scope; the calls that free them run
    // after it.
    let taken = with_state(|st| {
        st.panes
            .with_mut_any(id, |p| p.fd.take().map(|fd| (fd, p.event.take())))
    })
    .flatten();
    let Some((fd, event)) = taken else {
        return;
    };
    drop(event);
    crate::sys::close(fd);
}

/// Tell the program in a pane that the pane has a new size.
pub fn window_pane_send_resize_id(wp: PaneId, sx: u32, sy: u32) {
    let Some((has_pty, window)) =
        with_state(|st| st.panes.with_any(wp, |p| (p.has_pty(), p.window_id)))
    else {
        return;
    };
    if !has_pty {
        return;
    }

    log_debug!(
        "{}: %%{} resize to {},{}",
        "window_pane_send_resize",
        wp.0,
        sx,
        sy,
    );

    let (xpixel, ypixel) = window
        .and_then(|w| with_state(|st| st.windows.with_any(w, |win| (win.xpixel, win.ypixel))))
        .unwrap_or((0, 0));
    let ws = winsize {
        ws_row: sy as u16,
        ws_col: sx as u16,
        // C makes these sums in unsigned int and truncates them to 16 bits.
        ws_xpixel: (xpixel as u16).wrapping_mul(sx as u16),
        ws_ypixel: (ypixel as u16).wrapping_mul(sy as u16),
    };

    // TODO sun ifdef

    let done = with_state(|st| {
        st.panes
            .with_any(wp, |p| p.pty().map(|fd| crate::sys::tiocswinsz(fd, &ws)))
    })
    .flatten();
    if done.is_some_and(|result| result.is_err()) {
        fatal("ioctl failed");
    }
}

/// Has the window a floating pane?
pub fn window_has_floating_panes_id(w: WindowId) -> bool {
    with_pane_list(w, PaneList::Panes, |v| {
        v.iter().any(|i| pane_is_floating_id(i.id))
    }) == Some(true)
}

/// Is the pane in the list of panes of the window?
pub fn window_has_pane_id(w: WindowId, wp: PaneId) -> bool {
    with_pane_list(w, PaneList::Panes, |v| v.iter().any(|i| i.id == wp)) == Some(true)
}

/// Set the window of a pane (the only writer).
pub fn window_pane_link_window_id(wp: PaneId, w: Option<WindowId>) {
    with_state(|st| st.panes.with_mut_any(wp, |p| p.window_id = w));
}

/// Make the options of a window the parent of the options of a pane. Nothing happens if the pane
/// has no options or the window is gone.
pub fn window_pane_set_options_parent_id(wp: PaneId, w: WindowId) {
    if !with_state(|st| st.windows.contains_any(w)) {
        return;
    }
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if let Some(oo) = p.options.as_mut() {
                options_set_parent(oo, Some(OptionsOwner::Window(w)));
            }
        })
    });
}

/// Take the palette of a pane from its options.
pub fn window_pane_palette_from_options_id(wp: PaneId) {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if let Some(oo) = p.options.as_deref() {
                colour_palette_from_option(Some(&mut p.palette), oo);
            }
        })
    });
}

/// Set the active pane of a window (the only writer).
pub fn window_link_active_id(w: WindowId, wp: Option<PaneId>) {
    with_state(|st| st.windows.with_mut_any(w, |w| w.active_id = wp));
}

/// Set the modal pane of a window (the only writer).
pub fn window_link_modal_id(w: WindowId, wp: Option<PaneId>) {
    with_state(|st| st.windows.with_mut_any(w, |w| w.modal_id = wp));
}

/// Is the cell at x,y inside the pane, borders of a floating pane included? False if the pane is
/// gone.
pub fn window_pane_contains_id(wp: PaneId, x: u32, y: u32) -> bool {
    pane_geometry(wp).is_some_and(|g| g.contains(x, y))
}

pub fn window_update_focus_id(w: WindowId) {
    log_debug!("{}: @{}", "window_update_focus", w.0);
    if let Some(active) = window_links(w).and_then(|l| l.0) {
        window_pane_update_focus_id(active);
    }
}

/// Is the pane `wp` the active pane of its window `w`, and does a client that has focus show that
/// window with no menu over it? The client has an attached session, and the window is the current
/// window of the session.
fn window_pane_has_focus_id(wp: PaneId, w: WindowId) -> bool {
    let active = with_state(|st| {
        st.windows
            .with_any(w, |win| win.active_id == Some(wp) && win.menu.is_none())
    });
    if active != Some(true) {
        return false;
    }
    all_client_ids().any(|c| {
        let shown = with_state(|st| {
            st.clients
                .with(c, |c| (c.session, c.flags.intersects(client_flag::FOCUSED)))
        });
        let Some((Some(s), true)) = shown else {
            return false;
        };
        with_state(|st| st.sessions.with_any(s, |s| s.attached != 0)) == Some(true)
            && session_curw(s).and_then(winlink_window) == Some(w)
    })
}

/// Send the focus in or the focus out to a pane, and fire its event, when the focus of the pane
/// changed. A pane that is gone, or has exited, does nothing.
pub fn window_pane_update_focus_id(wp: PaneId) {
    let Some((flags, focus_on, window)) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            (
                p.flags,
                p.base.mode.intersects(mode_flag::MODE_FOCUSON),
                p.window_id,
            )
        })
    }) else {
        return;
    };
    if flags.intersects(window_pane_flags::PANE_EXITED) {
        return;
    }

    let focused = window.is_some_and(|w| window_pane_has_focus_id(wp, w));
    // A pane that has the mode `MODE_FOCUSON` reads the focus from its pty.
    let write = |bytes: &[u8]| {
        if focus_on {
            with_state(|st| {
                st.panes.with_any(wp, |p| {
                    if let Some(event) = p.event.as_ref() {
                        event.write(bytes);
                    }
                })
            });
        }
    };
    if !focused && flags.intersects(window_pane_flags::PANE_FOCUSED) {
        log_debug!("{}: %%{} focus out", "window_pane_update_focus", wp.0);
        write(b"\x1b[O");
        events_fire_pane("pane-focus-out", wp);
        with_state(|st| {
            st.panes
                .with_mut_any(wp, |p| p.flags &= !window_pane_flags::PANE_FOCUSED)
        });
    } else if focused && !flags.intersects(window_pane_flags::PANE_FOCUSED) {
        log_debug!("{}: %%{} focus in", "window_pane_update_focus", wp.0);
        write(b"\x1b[I");
        events_fire_pane("pane-focus-in", wp);
        with_state(|st| {
            st.panes
                .with_mut_any(wp, |p| p.flags |= window_pane_flags::PANE_FOCUSED)
        });
    } else {
        log_debug!("{}: %%{} focus unchanged", "window_pane_update_focus", wp.0);
    }
}

/// Make a pane the active pane of its window. False if it is active already, or the window has
/// another modal pane (nothing changes then).
pub fn window_set_active_pane_id(w: WindowId, wp: PaneId, notify: bool) -> bool {
    log_debug!("{}: pane %%{}", "window_set_active_pane", wp.0);

    let Some((active, modal)) = window_links(w) else {
        return false;
    };
    if !window_pane_exists_any(wp) || active == Some(wp) {
        return false;
    }
    if modal.is_some() && modal != Some(wp) {
        return false;
    }
    let unzoomed = window_is_zoomed_id(w) && !window_pane_is_visible_id(wp);
    if unzoomed {
        window_unzoom_id(w, true);
    }
    // The unzoom can change the active pane.
    let lastwp = window_links(w).and_then(|l| l.0);

    window_pane_stack_remove_id(w, wp);
    if let Some(l) = lastwp {
        window_pane_stack_push_id(w, l);
    }

    window_link_active_id(w, Some(wp));
    let point = with_state(|st| {
        let point = st.next_active_point.get();
        st.next_active_point.set(point.wrapping_add(1));
        point
    });
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.active_point = point;
            p.flags |= window_pane_flags::PANE_CHANGED;
        })
    });

    if options_global_number("focus-events") != 0 {
        if let Some(last) = lastwp {
            window_pane_update_focus_id(last);
        }
        window_pane_update_focus_id(wp);
    }

    tty_update_window_offset(w);

    // An unzoom moves every pane and needs a full redraw. Else only the borders and status of the
    // old and new active pane look different.
    if unzoomed {
        server_redraw_window_id(w);
    } else {
        server_redraw_window_borders_id(w);
        server_status_window_id(w);
    }
    if notify {
        window_fire_pane_changed(w, wp, lastwp);
    }
    true
}

fn window_pane_get_palette(wp: Option<&window_pane>, c: i32) -> i32 {
    if let Some(wp) = wp {
        colour_palette_get(Some(&wp.palette), c)
    } else {
        -1
    }
}

/// The class of a pane in the Z order: a class is in front of the classes after it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ZindexClass {
    Modal,
    AlwaysOnTop,
    Normal,
}

/// The Z order class of a pane of a window.
pub fn window_pane_zindex_class_id(w: WindowId, wp: PaneId) -> ZindexClass {
    if window_modal_id(w) == Some(wp) {
        ZindexClass::Modal
    } else if pane_flags_of(wp).intersects(window_pane_flags::PANE_ALWAYSONTOP) {
        ZindexClass::AlwaysOnTop
    } else {
        ZindexClass::Normal
    }
}

/// Is the pane floating, also when it is hidden (it has no cell and its floating cell is saved)?
pub fn window_pane_is_floating_with_hidden_id(wp: PaneId) -> bool {
    let flags_of = |(w, lc): (WindowId, LayoutCellId)| layout_cell_flags(w, lc);
    layout_pane_cell(wp)
        .and_then(flags_of)
        .or_else(|| layout_pane_saved_cell(wp).and_then(flags_of))
        .is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0)
}

fn window_pane_has_cell_id(wp: PaneId) -> bool {
    with_state(|st| st.panes.with_any(wp, |p| p.layout_cell.is_some())) == Some(true)
}

/// The floating pane of the same class next to `wp` in the Z order, in front of it (`front`) or
/// behind it. Hidden panes are skipped.
pub fn window_pane_zindex_adjacent_id(w: WindowId, wp: PaneId, front: bool) -> Option<PaneId> {
    let step = |from| pane_list_neighbour(w, PaneList::ZIndex, from, !front).map(|i| i.id);
    let mut other = step(wp)?;
    while !window_pane_has_cell_id(other) {
        other = step(other)?;
    }
    (pane_is_floating_id(other)
        && window_pane_zindex_class_id(w, other) == window_pane_zindex_class_id(w, wp))
    .then_some(other)
}

/// Put a pane before the first pane of the Z order, the modal pane excepted, for which `stop` is
/// true.
fn window_pane_z_move(w: WindowId, wp: PaneId, stop: impl Fn(PaneId) -> bool) {
    pane_list_remove(w, PaneList::ZIndex, wp);
    let modal = window_modal_id(w);
    let before = window_pane_ids_of(w, PaneList::ZIndex)
        .into_iter()
        .find(|&other| modal != Some(other) && stop(other));
    let pos = before.map_or(PaneListPos::Tail, PaneListPos::Before);
    pane_list_insert(w, PaneList::ZIndex, pos, wp);
}

pub fn window_pane_is_always_on_top_id(wp: PaneId) -> bool {
    pane_flags_of(wp).intersects(window_pane_flags::PANE_ALWAYSONTOP)
}

/// Move a floating or hidden pane to the front of its class.
pub fn window_raise_pane_id(w: WindowId, wp: PaneId) {
    if window_pane_has_cell_id(wp) && !pane_is_floating_id(wp) {
        return;
    }
    let previous = || pane_list_neighbour(w, PaneList::ZIndex, wp, false).map(|i| i.id);
    let old = previous();
    let on_top = window_pane_is_always_on_top_id(wp);
    window_pane_z_move(w, wp, |other| {
        on_top
            || !window_pane_is_always_on_top_id(other)
            || !window_pane_is_floating_with_hidden_id(other)
    });
    if previous() == old {
        return;
    }
    if let Some(place) = window_pane_place_id(wp) {
        window_redraw_floating_pane(wp, place);
    }
    redraw_invalidate_scene_id(w);
}

/// Move a pane to the back of its class.
pub fn window_lower_pane_id(w: WindowId, wp: PaneId) {
    if window_modal_id(w) == Some(wp) {
        return;
    }
    let on_top = window_pane_is_always_on_top_id(wp);
    window_pane_z_move(w, wp, |other| {
        !window_pane_is_floating_with_hidden_id(other)
            || (on_top && !window_pane_is_always_on_top_id(other))
    });
    window_pane_set_flags_id(wp, window_pane_flags::PANE_REDRAW);
    redraw_invalidate_scene_id(w);
}

/// Restore the Z order after panes change their places: always-on-top floating panes are in front,
/// and the modal pane is first.
pub fn window_fix_pane_zindex_id(w: WindowId) {
    let (mut order, rest): (Vec<PaneId>, Vec<PaneId>) = window_pane_ids_of(w, PaneList::ZIndex)
        .into_iter()
        .partition(|&wp| window_pane_is_always_on_top_id(wp) && pane_is_floating_id(wp));
    order.extend(rest);
    if let Some(modal) = window_modal_id(w) {
        order.retain(|&wp| wp != modal);
        order.insert(0, modal);
    }
    for wp in order {
        pane_list_insert(w, PaneList::ZIndex, PaneListPos::Tail, wp);
    }
}

/// Bring a floating pane to the front if `raise`, and redraw the panes from `wp` to the active
/// pane if their active and inactive styles differ.
pub fn window_redraw_active_switch_id(w: WindowId, wp: PaneId, raise: bool) {
    let Some((active, modal)) = window_links(w) else {
        return;
    };
    if modal.is_some() && modal != Some(wp) {
        return;
    }
    if raise
        && pane_is_floating_id(wp)
        && pane_list_first(w, PaneList::ZIndex).map(|i| i.id) != Some(wp)
    {
        window_raise_pane_id(w, wp);
    }
    if active == Some(wp) {
        return;
    }
    let mut cur = wp;
    loop {
        // If the active and inactive styles or palettes are different,
        // need to redraw the panes.
        let found = with_state(|st| {
            st.panes.with_mut_any(cur, |p| {
                let (gc1, gc2) = (&p.cached_gc, &p.cached_active_gc);
                let palette = |c| window_pane_get_palette(Some(&*p), c);
                let differs = !grid_cells_look_equal(gc1, gc2)
                    || p.cached_dim != p.cached_active_dim
                    || palette(gc1.fg) != palette(gc2.fg)
                    || palette(gc1.bg) != palette(gc2.bg);
                if differs {
                    p.flags |= window_pane_flags::PANE_REDRAW;
                }
            })
        });
        if found.is_none() {
            return;
        }
        let active = window_links(w).and_then(|l| l.0);
        if active == Some(cur) {
            break;
        }

        match active {
            Some(a) => cur = a,
            None => break,
        }
    }
}

/// Record the damage of a floating pane at the given place, with its border and scrollbar.
fn window_damage_floating_pane(
    w: WindowId,
    id: PaneId,
    (xoff, yoff, sx, sy): (i32, i32, u32, u32),
) {
    let (mut sb_left, mut sb_right) = (0, 0);
    if window_pane_scrollbar_reserve_id(id)
        && let Some((left, width)) = with_state(|st| {
            let left = st
                .windows
                .with_any(w, |win| win.sb_pos == PANE_SCROLLBARS_LEFT)?;
            let width = st.panes.with_any(id, |p| {
                p.scrollbar_style
                    .width
                    .saturating_add(p.scrollbar_style.pad)
            })?;
            Some((left, i64::from(width)))
        })
    {
        if left {
            sb_left = width;
        } else {
            sb_right = width;
        }
    }
    let x0 = (i64::from(xoff) - 1 - sb_left).max(0);
    let x1 = i64::from(xoff) + i64::from(sx) + sb_right;
    let y0 = (i64::from(yoff) - 1).max(0);
    let y1 = i64::from(yoff) + i64::from(sy);
    if x1 >= x0 && y1 >= y0 {
        let cells = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        redraw_damage_window(
            w,
            cells(x0),
            cells(y0),
            cells(x1 - x0 + 1),
            cells(y1 - y0 + 1),
        );
    }
}

/// Draw the old area of a floating pane that moved or changed size, and its new one. `old` is the
/// offset and size before: (xoff, yoff, sx, sy).
pub fn window_redraw_floating_pane(id: PaneId, old: (i32, i32, u32, u32)) {
    let Some(w) = pane_window_id(id) else {
        return;
    };
    window_damage_floating_pane(w, id, old);
    if let Some(new) = window_pane_place_id(id) {
        window_damage_floating_pane(w, id, new);
    }
    server_status_window_id(w);
}

/// The offset and size of a pane: (xoff, yoff, sx, sy).
pub fn window_pane_place_id(id: PaneId) -> Option<(i32, i32, u32, u32)> {
    with_state(|st| st.panes.with_any(id, |p| (p.xoff, p.yoff, p.sx, p.sy)))
}

/// Does a floating pane, including its borders and scrollbar, overlap any cell of another pane,
/// including its scrollbar?
pub fn window_pane_floating_overlaps_id(fwp: PaneId, wp: PaneId) -> bool {
    let Some(f) = pane_geometry(fwp) else {
        return false;
    };
    f.floating && pane_geometry(wp).is_some_and(|o| f.overlaps(&o))
}

/// The pane at the cell x,y of a window: the modal pane if there is one, else the first pane in
/// z order that contains the cell.
pub fn window_get_active_at_id(w: WindowId, x: u32, y: u32) -> Option<PaneId> {
    let win = window_facts(w)?;

    if let Some(modal) = win.modal {
        return pane_geometry_in(modal, &win)
            .filter(|g| g.contains(x, y))
            .map(|g| g.id);
    }

    let z: Vec<PaneGeometry> = window_pane_ids_of(w, PaneList::ZIndex)
        .into_iter()
        .filter_map(|id| pane_geometry_in(id, &win))
        .collect();
    active_at(win.status, win.separate, &z, x, y)
}

/// The pane at a place of a window that a name gives: top, bottom, left, right, top-left,
/// top-right, bottom-left or bottom-right (in any case).
pub fn window_find_string_id(w: WindowId, s: &str) -> Option<PaneId> {
    let win = window_facts(w)?;
    let mut top: u32 = 0;
    let mut bottom: u32 = win.sy.wrapping_sub(1);
    let right_edge = win.sx.wrapping_sub(1);

    let mut x = win.sx / 2;
    let mut y = win.sy / 2;

    match win.status {
        pane_status::PANE_STATUS_TOP => top += 1,
        pane_status::PANE_STATUS_BOTTOM => bottom = bottom.wrapping_sub(1),
        _ => (),
    }

    if s.eq_ignore_ascii_case("top") {
        y = top;
    } else if s.eq_ignore_ascii_case("bottom") {
        y = bottom;
    } else if s.eq_ignore_ascii_case("left") {
        x = 0;
    } else if s.eq_ignore_ascii_case("right") {
        x = right_edge;
    } else if s.eq_ignore_ascii_case("top-left") {
        x = 0;
        y = top;
    } else if s.eq_ignore_ascii_case("top-right") {
        x = right_edge;
        y = top;
    } else if s.eq_ignore_ascii_case("bottom-left") {
        x = 0;
        y = bottom;
    } else if s.eq_ignore_ascii_case("bottom-right") {
        x = right_edge;
        y = bottom;
    } else {
        return None;
    }

    // With separate borders the edge of the window is a border: take the cell inside it.
    if win.separate {
        if x == 0 {
            x = 1;
        } else if x == right_edge && win.sx > 1 {
            x = win.sx - 2;
        }
        if y == top {
            y = top.wrapping_add(1);
        } else if y == bottom && bottom > top {
            y = bottom - 1;
        }
    }

    window_get_active_at_id(w, x, y)
}

/// The flags of a pane (none if the pane is gone).
fn pane_flags_of(wp: PaneId) -> window_pane_flags {
    with_state(|st| st.panes.with_any(wp, |p| p.flags)).unwrap_or(window_pane_flags::empty())
}

/// Zoom a pane. -1 if the pane is gone, in a zoomed window or alone in its window.
pub fn window_zoom_id(wp: PaneId) -> i32 {
    // A pane that is not live has no zoom.
    let Some(w) = with_state(|st| st.panes.with(wp, |p| p.window_id)).flatten() else {
        return -1;
    };

    if window_is_zoomed_id(w) {
        return -1;
    }

    if window_count_panes_id(w, true) == 1 {
        return -1;
    }

    let active = window_active_id(w);
    if active != Some(wp)
        && active.is_none_or(|a| {
            !pane_flags_of(a).intersects(window_pane_flags::PANE_ALWAYSONTOP)
                || !pane_is_floating_id(a)
        })
    {
        window_set_active_pane_id(w, wp, true);
    }
    window_pane_set_flags_id(wp, window_pane_flags::PANE_ZOOMED);

    for wp1 in window_pane_ids(w) {
        with_state(|st| {
            st.panes.with_mut_any(wp1, |p| {
                p.saved_layout_cell = p.layout_cell;
                p.layout_cell = None;
            })
        });
    }

    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let root = win.layout.root();
            win.layout.set_saved_root(root);
        })
    });
    layout_init(w, wp);
    for wp1 in window_pane_ids(w) {
        let Some((saved_cell, flags)) =
            with_state(|st| st.panes.with_any(wp1, |p| (p.saved_layout_cell, p.flags)))
        else {
            continue;
        };
        let saved = saved_cell.and_then(|id| {
            with_state(|st| {
                st.windows.with_any(w, |win| {
                    win.layout
                        .get(id)
                        .filter(|lc| lc.flags & LAYOUT_CELL_FLOATING != 0)
                        .map(|lc| lc.g)
                })
            })
            .flatten()
        });
        let Some(lg) = saved else {
            continue;
        };
        if wp1 == wp || !flags.intersects(window_pane_flags::PANE_ALWAYSONTOP) {
            continue;
        }
        if let Some(lc) = layout_floating_pane(w, Some(wp), lg) {
            layout_assign_pane(lc, wp1, false);
        }
    }
    // A floating zoom target is now tiled, so put it behind the floats; a modal pane stays first.
    let saved_cell = with_state(|st| st.panes.with_any(wp, |p| p.saved_layout_cell)).flatten();
    if window_modal_id(w) != Some(wp)
        && pane_cell_flags_id(wp, saved_cell).is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0)
    {
        pane_list_insert(w, PaneList::ZIndex, PaneListPos::Tail, wp);
    }
    with_state(|st| {
        st.windows
            .with_mut_any(w, |win| win.flags |= window_flag::ZOOMED)
    });
    events_fire_window("window-zoomed", w);
    events_fire_window("window-layout-changed", w);

    redraw_invalidate_scene_id(w);
    0
}

/// The flags of the layout cell `id` in the layout of the window of a pane. None if the pane has no
/// window, or the cell is not in its layout.
fn pane_cell_flags_id(wp: PaneId, id: Option<LayoutCellId>) -> Option<i32> {
    let w = with_state(|st| st.panes.with_any(wp, |p| p.window_id)).flatten()?;
    with_state(|st| {
        st.windows
            .with_any(w, |win| win.layout.get(id?).map(|lc| lc.flags))
    })
    .flatten()
}

/// Unzoom a window. -1 if the window is gone or not zoomed.
pub fn window_unzoom_id(w: WindowId, notify: bool) -> i32 {
    // A window that is not live has no zoom.
    if !with_state(|st| st.windows.contains(w)) || !window_is_zoomed_id(w) {
        return -1;
    }

    let mut zoomed = None;
    for wp in window_pane_ids(w) {
        let Some((flags, saved_cell, cell)) = with_state(|st| {
            st.panes
                .with_any(wp, |p| (p.flags, p.saved_layout_cell, p.layout_cell))
        }) else {
            continue;
        };
        if flags.intersects(window_pane_flags::PANE_ZOOMED) {
            zoomed = Some(wp);
        }
        if !flags.intersects(window_pane_flags::PANE_ALWAYSONTOP) {
            continue;
        }
        if flags.intersects(window_pane_flags::PANE_ZOOMED) {
            continue;
        }
        // The saved cell takes the geometry that the pane has now.
        let (Some(slc), Some(lc)) = (saved_cell, cell) else {
            continue;
        };
        with_state(|st| {
            st.windows.with_mut_any(w, |win| {
                let tree = &mut win.layout;
                let Some((g, fg)) = tree.get(lc).map(|c| (c.g, c.fg)) else {
                    return;
                };
                if let Some(saved) = tree.get_mut(slc) {
                    saved.g = g;
                    saved.fg = fg;
                }
            })
        });
    }

    with_state(|st| {
        st.windows
            .with_mut_any(w, |win| win.flags &= !window_flag::ZOOMED)
    });
    layout_free(w, false);
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let saved = win.layout.saved_root();
            win.layout.set_root(saved);
            win.layout.set_saved_root(None);
        })
    });

    for wp in window_pane_ids(w) {
        with_state(|st| {
            st.panes.with_mut_any(wp, |p| {
                p.layout_cell = p.saved_layout_cell;
                p.saved_layout_cell = None;
                p.flags &= !window_pane_flags::PANE_ZOOMED;
            })
        });
    }
    // Put a floating zoom target back into the floating part of the list.
    if let Some(zoomed) = zoomed
        && pane_is_floating_id(zoomed)
    {
        if Some(zoomed) == window_active_id(w) {
            window_raise_pane_id(w, zoomed);
        } else {
            window_lower_pane_id(w, zoomed);
        }
    }
    layout_fix_panes(w, None);

    if notify {
        events_fire_window("window-unzoomed", w);
        events_fire_window("window-layout-changed", w);
    }

    redraw_invalidate_scene_id(w);
    0
}

/// The pane the window is zoomed on: the last tiled pane in the z-order, or none if the window is
/// not zoomed.
pub fn window_zoomed_pane_id(w: WindowId) -> Option<PaneId> {
    if !window_is_zoomed_id(w) {
        return None;
    }
    window_z_pane_ids(w).rev().find(|&wp| {
        with_state(|st| st.panes.with_any(wp, |p| p.layout_cell.is_some())) == Some(true)
            && !pane_is_floating_id(wp)
    })
}

/// Is the window zoomed? False if the window is gone.
pub fn window_is_zoomed_id(w: WindowId) -> bool {
    with_state(|st| {
        st.windows
            .with_any(w, |win| win.flags.intersects(window_flag::ZOOMED))
    }) == Some(true)
}

/// Is the active pane a floating pane that stays above the zoom? False if the window is gone.
pub fn window_active_pane_is_over_zoom_id(w: WindowId) -> bool {
    if !window_is_zoomed_id(w) {
        return false;
    }
    let Some(active) = with_state(|st| st.windows.with_any(w, |win| win.active_id)).flatten()
    else {
        return false;
    };
    let over = with_state(|st| {
        st.panes.with_any(active, |p| {
            p.flags.intersects(window_pane_flags::PANE_ALWAYSONTOP)
        })
    });
    over == Some(true) && layout_pane_is_floating(active)
}

/// Unzoom a window and note that it was zoomed, so that `window_pop_zoom_id` can zoom it again.
/// False if the window is gone.
pub fn window_push_zoom_id(w: WindowId, always: bool, flag: bool) -> bool {
    // A window that is not live has no zoom.
    if !with_state(|st| st.windows.contains(w)) {
        return false;
    }
    let wp = window_zoomed_pane_id(w);

    let zoomed = window_is_zoomed_id(w);
    log_debug!(
        "{}: @{} {}",
        "window_push_zoom",
        w.0,
        (flag && zoomed) as i32,
    );
    let was_zoomed = flag && (always || zoomed);
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            win.flags.set(window_flag::WASZOOMED, was_zoomed);
            win.was_zoomed = if was_zoomed { wp } else { None };
        })
    });
    window_unzoom_id(w, true) == 0
}

/// Zoom the pane again, if `window_push_zoom_id` noted a zoom. False if the window is gone.
pub fn window_pop_zoom_id(w: WindowId) -> bool {
    // A window that is not live has no zoom.
    let Some((mut wp, was_zoomed)) = with_state(|st| {
        st.windows.with(w, |win| {
            (win.was_zoomed, win.flags.intersects(window_flag::WASZOOMED))
        })
    }) else {
        return false;
    };

    log_debug!("{}: @{} {}", "window_pop_zoom", w.0, was_zoomed as i32);
    if was_zoomed {
        with_state(|st| {
            st.windows.with_mut_any(w, |win| {
                win.flags &= !window_flag::WASZOOMED;
                win.was_zoomed = None;
            })
        });
        let active = window_active_id(w);
        if let Some(a) = active
            && (!pane_flags_of(a).intersects(window_pane_flags::PANE_ALWAYSONTOP)
                || !pane_is_floating_id(a))
        {
            wp = Some(a);
        }
        // The pane that was zoomed can be in another window now, or gone.
        if wp.is_none_or(|p| !window_has_pane_id(w, p)) {
            wp = active;
        }
        if let Some(wp) = wp {
            return window_zoom_id(wp) == 0;
        }
    }

    false
}

/// Make a pane in a window and put it in the lists. `other` is the pane next to the new one (the
/// active pane if none). Gives none if the window is gone.
pub fn window_add_pane_id(
    w: WindowId,
    other: Option<PaneId>,
    hlimit: u32,
    flags: spawn_flags,
) -> Option<PaneId> {
    let func = "window_add_pane";
    let (sx, sy) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy)))?;
    let active = window_active_id(w);
    let other = other.or(active);

    let wp = window_pane_create_id(w, sx, sy, hlimit)?;
    let list = PaneList::Panes;
    if pane_list_is_empty(w, list) {
        log_debug!("{}: @{} at start", func, w.0);
        pane_list_insert(w, list, PaneListPos::Head, wp);
    } else if flags.intersects(SPAWN_BEFORE) {
        log_debug!("{}: @{} before %%{}", func, w.0, wp.0);
        let pos = match other {
            _ if flags.intersects(SPAWN_FULLSIZE) => PaneListPos::Head,
            // C reads a null pane here and crashes: the pane goes to the end.
            None => PaneListPos::Tail,
            Some(o) => PaneListPos::Before(o),
        };
        pane_list_insert(w, list, pos, wp);
    } else {
        log_debug!("{}: @{} after %%{}", func, w.0, wp.0);
        let pos = match other {
            _ if flags.intersects(SPAWN_FULLSIZE | spawn_flags::SPAWN_FLOATING) => {
                PaneListPos::Tail
            }
            // C reads a null pane here and crashes: the pane goes to the end.
            None => PaneListPos::Tail,
            Some(o) => PaneListPos::After(o),
        };
        pane_list_insert(w, list, pos, wp);
    }
    if !flags.intersects(spawn_flags::SPAWN_FLOATING) {
        pane_list_insert(w, PaneList::ZIndex, PaneListPos::Tail, wp);
    } else {
        if flags.intersects(spawn_flags::SPAWN_ALWAYSONTOP) {
            window_pane_set_flags_id(wp, window_pane_flags::PANE_ALWAYSONTOP);
        }
        pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, wp);
        if !flags.intersects(spawn_flags::SPAWN_MODAL) {
            window_raise_pane_id(w, wp);
        }
    }

    redraw_invalidate_scene_id(w);
    Some(wp)
}

/// The active and the modal pane of a window, or none if the window is gone.
fn window_links(w: WindowId) -> Option<(Option<PaneId>, Option<PaneId>)> {
    with_state(|st| st.windows.with_any(w, |w| (w.active_id, w.modal_id)))
}

/// The active pane of a window.
pub fn window_active_id(w: WindowId) -> Option<PaneId> {
    window_links(w).and_then(|(active, _)| active)
}

/// The modal pane of a window.
pub fn window_modal_id(w: WindowId) -> Option<PaneId> {
    window_links(w).and_then(|(_, modal)| modal)
}

/// Set flags on a pane (nothing if the pane is gone).
pub fn window_pane_set_flags_id(wp: PaneId, flags: window_pane_flags) {
    with_state(|st| st.panes.with_mut_any(wp, |p| p.flags |= flags));
}

/// Clear flags on a pane (nothing if the pane is gone).
pub fn window_pane_clear_flags_id(wp: PaneId, flags: window_pane_flags) {
    with_state(|st| st.panes.with_mut_any(wp, |p| p.flags &= !flags));
}

/// The bytes of a string option of a pane, here or in a parent. None if the pane or its options
/// are gone. It stops the process for a name that is not a string option, as C does.
pub fn window_pane_string_option_id(wp: PaneId, name: &str) -> Option<Vec<u8>> {
    with_state(|st| {
        st.panes
            .with_any(wp, |p| p.options.as_deref().map(|o| o.string(name)))
    })
    .flatten()
}

/// Set a string option of a pane. False if the pane or its options are gone.
pub fn window_pane_set_string_option_id(wp: PaneId, name: &str, value: &[u8]) -> bool {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.options
                .as_mut()
                .map(|o| o.set_string(name, false, value))
                .is_some()
        })
    }) == Some(true)
}

/// Set a number option of a pane (nothing if the pane or its options are gone).
pub fn window_pane_set_number_option_id(wp: PaneId, name: &str, value: i64) {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if let Some(o) = p.options.as_deref_mut() {
                o.set_number(name, value);
            }
        })
    });
}

/// Make a command queue item wait until the command of a pane exits (nothing if the pane is
/// gone); `window_pane_wait_finish_id` continues it.
pub fn window_pane_set_wait_item_id(wp: PaneId, item: CmdqItemId) {
    // An item that is gone is no item.
    let item = cmdq_item_exists(item).then_some(item);
    with_state(|st| st.panes.with_mut_any(wp, |p| p.wait_item = item));
}

/// Does a command queue item wait for the command of this pane?
pub fn window_pane_has_wait_item_id(wp: PaneId) -> bool {
    with_state(|st| st.panes.with_any(wp, |p| p.wait_item.is_some())) == Some(true)
}

/// Set the title of a pane. False if the pane is gone or the title is not valid.
pub fn window_pane_set_title_id(wp: PaneId, title: &[u8]) -> bool {
    with_state(|st| {
        st.panes
            .with_mut_any(wp, |p| screen_set_title(&mut p.base, title, false))
    }) == Some(true)
}

/// Has the pane a mode (copy mode, view mode, a tree mode and so on)?
pub fn window_pane_has_mode_id(id: PaneId) -> bool {
    pane_first_mode(id).is_some()
}

/// Remove the lines of history from the end of the history to the cursor line of a pane that has
/// no mode (resize-pane -T): the cursor moves down by the lines that are removed.
pub fn window_pane_trim_history_id(wp: PaneId) {
    if window_pane_has_mode_id(wp) {
        return;
    }
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            let cy = p.base.cy;
            let gd = p.base.grid_mut();
            let mut lines = gd.sy.wrapping_sub(1).wrapping_sub(cy);
            if lines > gd.hsize {
                lines = gd.hsize;
            }
            grid_remove_history(gd, lines);
            p.base.cy = cy.wrapping_add(lines);
            p.flags |= window_pane_flags::PANE_REDRAW;
        })
    });
}

/// Fire the event for a new title of a pane.
pub fn window_pane_fire_title_changed_id(wp: PaneId, title: &[u8]) {
    let mut ep = events_pane_payload(wp);
    event_payload_set_string(&mut ep, "new_title", title);
    events_fire("pane-title-changed", ep);
}

/// A pane is gone from a window: forget it in the links, and choose a new active pane.
pub fn window_lost_pane_id(w: WindowId, wp: PaneId) {
    window_lost_pane_after_remove_id(w, wp, None);
}

/// `window_lost_pane_id` for a pane that already left the list of panes of its window. `stale` is
/// what `pane_neighbours` read before the pane left: C reads the links of the removed list entry
/// to choose the new active pane. None if the pane is still in the list.
pub fn window_lost_pane_after_remove_id(w: WindowId, wp: PaneId, stale: Option<PaneNeighbours>) {
    log_debug!("{}: @{} pane %%{}", "window_lost_pane", w.0, wp.0);
    if window_links(w).is_none() {
        return;
    }
    window_forget_pane_id(w, wp);
    let Some((active, modal)) = window_links(w) else {
        return;
    };
    if active == Some(wp) {
        let mut last = None;
        if modal == Some(wp) {
            last = with_state(|st| st.windows.with_mut_any(w, |w| w.modal_last.take())).flatten();
            window_link_modal_id(w, None);
        }
        match last.filter(|&l| window_has_pane_id(w, l)) {
            Some(l) => window_link_active_id(w, Some(l)),
            None => window_link_active_id(w, pane_list_first(w, PaneList::LastPanes).map(|i| i.id)),
        }
        if window_links(w).and_then(|l| l.0).is_none() {
            let (prev, next) = match stale {
                Some(n) => (n.prev, n.next),
                None => (
                    pane_list_neighbour(w, PaneList::Panes, wp, false).map(|i| i.id),
                    pane_list_neighbour(w, PaneList::Panes, wp, true).map(|i| i.id),
                ),
            };
            window_link_active_id(w, prev);
            if window_links(w).and_then(|l| l.0).is_none() {
                window_link_active_id(w, next);
            }
        }
        if let Some(a) = window_links(w).and_then(|l| l.0) {
            window_pane_stack_remove_id(w, a);
            with_state(|st| {
                st.panes
                    .with_mut_any(a, |p| p.flags |= window_pane_flags::PANE_CHANGED)
            });
            window_fire_pane_changed(w, a, Some(wp));
            window_update_focus_id(w);
        }
    } else if modal == Some(wp) {
        window_link_modal_id(w, None);
        with_state(|st| st.windows.with_mut_any(w, |w| w.modal_last = None));
    }
}

/// The modal pane of a window does not give the focus back to a pane that left the window.
pub fn window_forget_modal_last_id(w: WindowId, wp: PaneId) {
    with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            if w.modal_last == Some(wp) {
                w.modal_last = None;
            }
        })
    });
}

/// Forget the links of a window to a pane that goes: the mark, the modal and the zoom history and
/// the stack of last panes.
fn window_forget_pane_id(w: WindowId, wp: PaneId) {
    if marked_pane() == Some(wp) {
        server_clear_marked();
    }
    with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            if w.modal_last == Some(wp) {
                w.modal_last = None;
            }
            if w.was_zoomed == Some(wp) {
                w.was_zoomed = None;
            }
        })
    });
    window_pane_stack_remove_id(w, wp);
    redraw_invalidate_scene_id(w);
}

/// Take a pane out of a window and destroy it.
pub fn window_remove_pane_id(w: WindowId, wp: PaneId) {
    window_lost_pane_id(w, wp);

    pane_list_remove(w, PaneList::Panes, wp);
    pane_list_remove(w, PaneList::ZIndex, wp);
    redraw_invalidate_scene_id(w);
    // `window_pane_destroy_id` is the last use of the pane.
    window_pane_destroy_id(wp);
}

/// The `pane-base-index` of a window (0 if the window is gone).
fn pane_base_index(w: WindowId) -> u32 {
    with_state(|st| {
        st.windows.with_any(w, |win| {
            options_get_number___::<u32>(win.options_ref(), "pane-base-index")
        })
    })
    .unwrap_or(0)
}

/// The ID of the window of a pane.
pub fn pane_window_id(wp: PaneId) -> Option<WindowId> {
    with_state(|st| st.panes.with_any(wp, |p| p.window_id)).flatten()
}

/// The pane with a number (the place in the list of panes plus `pane-base-index`).
pub fn window_pane_at_index_id(w: WindowId, idx: u32) -> Option<PaneId> {
    let at = idx.checked_sub(pane_base_index(w))?;
    with_pane_list(w, PaneList::Panes, |v| v.get(at as usize).map(|i| i.id)).flatten()
}

/// The pane `n` places after a pane in the list of panes, and round to the first.
pub fn window_pane_next_by_number_id(w: WindowId, wp: Option<PaneId>, n: u32) -> Option<PaneId> {
    let mut cur = wp;
    for _ in 0..n {
        cur = cur
            .and_then(|p| pane_list_neighbour(w, PaneList::Panes, p, true))
            .or_else(|| pane_list_first(w, PaneList::Panes))
            .map(|i| i.id);
    }
    cur
}

/// The pane `n` places before a pane in the list of panes, and round to the last.
pub fn window_pane_previous_by_number_id(
    w: WindowId,
    wp: Option<PaneId>,
    n: u32,
) -> Option<PaneId> {
    let mut cur = wp;
    for _ in 0..n {
        cur = cur
            .and_then(|p| pane_list_neighbour(w, PaneList::Panes, p, false))
            .or_else(|| pane_list_last(w, PaneList::Panes))
            .map(|i| i.id);
    }
    cur
}

/// The number of a pane (its place in the list of panes plus `pane-base-index`), and whether the
/// pane is in the list. If it is not, the number is the one after the last pane.
pub fn window_pane_index_id(wp: PaneId) -> (u32, bool) {
    let Some(w) = pane_window_id(wp) else {
        return (0, false);
    };
    let (at, found) = pane_list_index(w, PaneList::Panes, wp);
    (pane_base_index(w) + at, found)
}

/// The place of a pane in a list of a window, and whether it is in the list. If it is not, the
/// place is the length of the list (what a count over the whole list gives).
fn pane_list_index(w: WindowId, list: PaneList, wp: PaneId) -> (u32, bool) {
    with_pane_list(w, list, |v| match v.iter().position(|i| i.id == wp) {
        Some(p) => (p as u32, true),
        None => (v.len() as u32, false),
    })
    .unwrap_or((0, false))
}

/// The place of a pane in the stacking order: the number of floating panes in front of it, and one
/// more for a tiled pane (which is behind all of them). -1 if the pane is not in the window.
pub fn window_pane_zindex_id(wp: PaneId) -> (u32, bool) {
    let Some(w) = pane_window_id(wp) else {
        return (0, false);
    };
    let modal = window_modal_id(w);
    with_pane_list(w, PaneList::ZIndex, |v| {
        let mut i = 0;
        for item in v {
            let raised = modal == Some(item.id) || pane_is_floating_id(item.id);
            if item.id == wp {
                return (i + u32::from(!raised), true);
            }
            i += u32::from(raised);
        }
        (i, false)
    })
    .unwrap_or((0, false))
}

/// The place of a pane in the list of the last panes of its window, the most recent first, and
/// whether the pane is in the list.
pub fn window_pane_last_index_id(wp: PaneId) -> (u32, bool) {
    match pane_window_id(wp) {
        Some(w) => pane_list_index(w, PaneList::LastPanes, wp),
        None => (0, false),
    }
}

/// Count the panes of a window, with the floating panes if `with_floating` is set.
pub fn window_count_panes_id(w: WindowId, with_floating: bool) -> u32 {
    with_pane_list(w, PaneList::Panes, |v| {
        v.iter()
            .filter(|i| with_floating || !pane_is_floating_id(i.id))
            .count() as u32
    })
    .unwrap_or(0)
}

/// The panes in a list of a window, in order.
pub fn window_pane_ids_of(w: WindowId, list: PaneList) -> Vec<PaneId> {
    with_pane_list(w, list, |v| v.iter().map(|i| i.id).collect()).unwrap_or_default()
}

/// Destroy all the panes of a window.
pub fn window_destroy_panes_id(w: WindowId) {
    while let Some(i) = pane_list_first(w, PaneList::LastPanes) {
        window_pane_stack_remove_id(w, i.id);
    }

    while let Some(i) = pane_list_first(w, PaneList::Panes) {
        window_forget_pane_id(w, i.id);
        if let Some((active, modal)) = window_links(w) {
            if active == Some(i.id) {
                window_link_active_id(w, None);
            }
            if modal == Some(i.id) {
                window_link_modal_id(w, None);
            }
        }
        pane_list_remove(w, PaneList::Panes, i.id);
        pane_list_remove(w, PaneList::ZIndex, i.id);
        window_pane_destroy_id(i.id);
    }
    // The cached scenes point to the panes that are gone.
    redraw_invalidate_scene_id(w);
}

/// The flags of a winlink for the `window_flags` format: # activity (## with `escape`), ! bell,
/// ~ silence, * current, - last, M marked, O modal, Z zoomed.
/// None if the winlink is not in the table, or has no session or window.
pub fn window_printable_flags_id(wl: WinlinkId, escape: bool) -> Option<String> {
    let (wl_flags, s, w) = with_state(|st| {
        st.winlinks
            .with(wl, |l| (l.flags, l.session_id, l.window_id))
    })?;
    let (s, w) = (s?, w?);
    let (curw, lastw) = with_state(|st| {
        st.sessions
            .with_any(s, |s| (s.curw_id, s.lastw.first().copied()))
    })?;
    let (_, modal) = window_links(w)?;

    let mut flags = String::with_capacity(12);
    if wl_flags.intersects(winlink_flags::WINLINK_ACTIVITY) {
        flags.push('#');
        if escape {
            flags.push('#');
        }
    }
    if wl_flags.intersects(winlink_flags::WINLINK_BELL) {
        flags.push('!');
    }
    if wl_flags.intersects(winlink_flags::WINLINK_SILENCE) {
        flags.push('~');
    }
    if curw == Some(wl) {
        flags.push('*');
    }
    if lastw == Some(wl) {
        flags.push('-');
    }
    if server_check_marked() && marked_winlink() == Some(wl) {
        flags.push('M');
    }
    if modal.is_some() {
        flags.push('O');
    }
    if window_is_zoomed_id(w) {
        flags.push('Z');
    }
    Some(flags)
}

/// The flags of a pane for the `pane_flags` format: * active, - last, Z zoomed, F floating, O modal.
pub fn window_pane_printable_flags_id(wp: PaneId) -> String {
    let mut flags = String::new();
    let Some(w) = pane_window_id(wp) else {
        return flags;
    };
    let Some((active, modal)) = window_links(w) else {
        return flags;
    };
    let pane_flags =
        with_state(|st| st.panes.with_any(wp, |p| p.flags)).unwrap_or(window_pane_flags::empty());

    if active == Some(wp) {
        flags.push('*');
    }
    if pane_list_first(w, PaneList::LastPanes).map(|i| i.id) == Some(wp) {
        flags.push('-');
    }
    if pane_flags.intersects(window_pane_flags::PANE_ZOOMED) {
        flags.push('Z');
    }
    if pane_is_floating_id(wp) {
        flags.push('F');
    }
    if pane_flags.intersects(window_pane_flags::PANE_ALWAYSONTOP) {
        flags.push('A');
    }
    if modal == Some(wp) {
        flags.push('O');
    }
    flags
}

/// Is a pane floating? False if the pane is gone. The flag is in the layout cell of the pane,
/// which is in the layout of the window of the pane.
pub fn pane_is_floating_id(id: PaneId) -> bool {
    let Some((cell, w)) = with_state(|st| st.panes.with_any(id, |p| (p.layout_cell, p.window_id)))
    else {
        return false;
    };
    let (Some(cell), Some(w)) = (cell, w) else {
        return false;
    };
    with_state(|st| {
        st.windows.with_any(w, |win| {
            win.layout
                .get(cell)
                .is_some_and(|lc| lc.flags & LAYOUT_CELL_FLOATING != 0)
        })
    }) == Some(true)
}

/// The live pane that a text names: `%` and the number of the pane.
pub fn window_pane_find_by_id_str(s: &str) -> Option<PaneId> {
    let id = PaneId(strtonum_(s.strip_prefix('%')?, 0, u32::MAX).ok()?);
    with_state(|st| st.panes.contains(id)).then_some(id)
}

/// The live pane with this number, as an ID (none if there is no such pane).
pub fn window_pane_find_id(id: u32) -> Option<PaneId> {
    let id = PaneId(id);
    with_state(|s| s.panes.contains(id)).then_some(id)
}

impl window_pane {
    /// A pane with no pty, no pipe, no mode, no layout cell and no flag, in no list. `window_id`
    /// and `options` are what the pane has of its window, if it has any. The screens are empty
    /// (`screen::default`): a screen that works needs the global options, so the caller makes
    /// `base` and `status_screen` with `screen_new`.
    pub(crate) fn new(
        id: u32,
        window_id: Option<WindowId>,
        options: Option<Box<options>>,
        sx: u32,
        sy: u32,
    ) -> Self {
        let zero_time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        Self {
            id,
            active_point: 0,
            window_id,
            options,
            layout_cell: None,
            saved_layout_cell: None,
            sx,
            sy,
            xoff: 0,
            yoff: 0,
            flags: window_pane_flags::empty(),
            visible_scenes: 0,
            sb_slider_y: 0,
            sb_slider_h: 0,
            sb_auto_visible: false,
            sb_auto_timer: Timer::new(),
            scrollbar_style: style::ZERO,
            argv: Vec::new(),
            shell: None,
            cwd: None,
            pid: 0,
            tty: [0; TTY_NAME_MAX],
            status: 0,
            dead_time: zero_time,
            wait_item: None,
            editor: None,
            output_generation: 0,
            agent_checked: 0,
            last_output_time: 0,
            last_prompt_time: 0,
            cmd_start_time: 0,
            cmd_end_time: 0,
            cmd_status: -1,
            cmd_line: None,
            program: None,
            event: None,
            fd: None,
            offset: window_pane_offset { used: 0 },
            base_offset: 0,
            resize_queue: VecDeque::new(),
            resize_timer: Timer::new(),
            sync_timer: Timer::new(),
            write_timer: Timer::new(),
            ictx: None,
            cached_gc: grid_cell::ZERO,
            cached_active_gc: grid_cell::ZERO,
            cached_dim: 0,
            cached_active_dim: 0,
            palette: colour_palette_init(),
            last_theme: client_theme::THEME_UNKNOWN,
            border_status_line: style_line_entry {
                expanded: None,
                ranges: None,
            },
            pipe_event: None,
            pipe_fd: None,
            pipe_pid: 0,
            pipe_offset: window_pane_offset { used: 0 },
            screen: ShownScreen::Base,
            base: screen::default(),
            status_screen: screen::default(),
            status_generation: 0,
            status_dim: 0,
            modes: Vec::new(),
            searchstr: None,
            searchregex: 0,
            prompt_id: None,
            prompt_cx: 0,
            border_gc_set: 0,
            border_gc: grid_cell::ZERO,
            active_border_gc_set: 0,
            active_border_gc: grid_cell::ZERO,
            border_dim: 0,
            active_border_dim: 0,
            control_bg: -1,
            control_fg: -1,
        }
    }
}

/// Make a pane in a window, with one reference (the window one: `window_pane_destroy` removes it).
/// The table owns the pane. Gives none if the window is gone.
pub fn window_pane_create_id(w: WindowId, sx: u32, sy: u32, hlimit: u32) -> Option<PaneId> {
    // None if the window is gone.
    with_state(|st| st.windows.with_any(w, |_| ()))?;
    let id = take_next_pane_id();
    let options = Some(options::new(Some(OptionsOwner::Window(w))));
    // The list heads and `screen` point into the pane itself, so they are set after the pane has
    // its place.
    let mut wpn = Box::new(window_pane::new(id, Some(w), options, sx, sy));
    wpn.flags = window_pane_flags::PANE_STYLECHANGED;
    wpn.base = screen_new(sx, sy, hlimit);
    wpn.status_screen = screen_new(1, 1, 0);

    // These do not depend on the place of the pane.
    let set = wpn
        .options
        .as_deref()
        .unwrap_or_else(|| fatalx("the pane has no options"));
    style_set_scrollbar_style_from_option(&mut wpn.scrollbar_style, set);
    colour_palette_from_option(Some(&mut wpn.palette), set);
    // The set of the new pane is empty: the options come from its window.
    screen_set_default_cursor(&mut wpn.base, OptionsOwner::Window(w));
    wpn.sb_auto_timer
        .set(window_pane_scrollbar_timer, id_bits(PaneId(id)));
    if let Some(host) = host_name() {
        screen_set_title(&mut wpn.base, &host, false);
    }

    // The table owns the pane until window_pane_free takes it back. A new pane has one reference,
    // that window_pane_destroy removes.
    let wp = PaneId(id);
    with_state(|s| s.panes.insert(wp, wpn, 1));
    Some(wp)
}

/// Continue the command queue item that waits for the pane to exit (new-pane -W), with the exit
/// status of the pane as the status of the client.
pub fn window_pane_wait_finish_id(id: PaneId) {
    // The item and the status are read in one scope. The command queue runs after it.
    let waiting = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            let item = wp.wait_item.take()?;

            let mut retval = 128 + libc::SIGHUP;
            if wp.flags.intersects(window_pane_flags::PANE_STATUSREADY) {
                if libc::WIFEXITED(wp.status) {
                    retval = libc::WEXITSTATUS(wp.status);
                } else if libc::WIFSIGNALED(wp.status) {
                    retval = libc::WTERMSIG(wp.status) + 128;
                }
            }
            Some((item, retval))
        })
    })
    .flatten();
    let Some((item, retval)) = waiting else {
        return;
    };

    if let Some(c) = cmdq_get_client_id(item) {
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                if c.session.is_none() {
                    c.retval = retval;
                }
            })
        });
    }
    cmdq_continue_id(item);
}

// Free the modes without window_pane_reset_mode, which may try to destroy the pane again.
fn window_pane_free_modes(id: PaneId) {
    // Each entry is taken out of the list before its mode `free` function runs, so no entry is
    // freed twice, and the loop reads the head again each time. No mode function frees the pane.
    while let Some(mode) = window_pane_mode_take_first(id) {
        window_mode_free(mode);
        window_mode_entry_remove(mode);
    }

    with_state(|st| st.panes.with_mut_any(id, |p| p.screen = ShownScreen::Base));
}

/// Is the mode in the table? False if the mode is gone.
pub fn window_mode_entry_exists(mode: ModeId) -> bool {
    with_state(|st| st.modes.contains(mode))
}

/// The mode static of a mode, or none if the mode is gone.
fn window_mode_static(mode: ModeId) -> Option<&'static window_mode> {
    with_state(|st| st.modes.with_any(mode, |wme| wme.mode))
}

/// Set the `kill` flag of a mode (the pane is killed when the mode ends). A mode that is gone
/// changes nothing.
fn window_mode_set_kill(mode: ModeId, kill: bool) {
    with_state(|st| st.modes.with_mut_any(mode, |wme| wme.kill = kill));
}

/// Set the repeat count that the next command of a mode uses (`send-keys -N`). A mode that is gone
/// changes nothing.
pub fn window_mode_set_prefix(mode: ModeId, prefix: u32) {
    with_state(|st| st.modes.with_mut_any(mode, |wme| wme.prefix = prefix));
}

/// Does the pane exist in the table, live or closed?
fn window_pane_exists_any(id: PaneId) -> bool {
    with_state(|st| st.panes.contains_any(id))
}

/// The ID of the first mode of a pane (the one that shows), or none if the pane has no mode or is
/// gone.
pub fn window_pane_mode_first_id(id: PaneId) -> Option<ModeId> {
    with_state(|st| st.panes.with_any(id, |p| p.modes.first().copied())).flatten()
}

/// The modes of a pane, the first one that shows first.
pub fn window_pane_mode_ids(id: PaneId) -> Vec<ModeId> {
    with_state(|st| st.panes.with_any(id, |p| p.modes.clone())).unwrap_or_default()
}

/// Take the first mode of a pane out of its list. The entry stays in the table: the caller runs
/// the `free` function of its mode, then calls `window_mode_entry_remove`.
fn window_pane_mode_take_first(id: PaneId) -> Option<ModeId> {
    with_state(|st| {
        let mode = st
            .panes
            .with_mut_any(id, |p| (!p.modes.is_empty()).then(|| p.modes.remove(0)))
            .flatten()?;
        st.modes.contains_any(mode).then_some(mode)
    })
}

/// End the entry of a mode that left its pane (it frees the entry as C `free`).
fn window_mode_entry_remove(mode: ModeId) {
    // The entry is dropped here, after it left the table.
    drop(with_state(|st| st.modes.remove(mode)));
}

/// Start a mode. The result is false if the mode cannot start (or is gone).
fn window_mode_init(
    mode: ModeId,
    item: Option<CmdqItemId>,
    fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> bool {
    let Some(ms) = window_mode_static(mode) else {
        return false;
    };
    (ms.ops.init)(mode, item, fs, args)
}

/// Run `f` on the screen of a mode (the screen that its pane shows while the mode is the first
/// one). It gets no call if the mode is gone. `f` calls no server code.
pub fn window_mode_with_screen(mode: ModeId, f: &mut dyn FnMut(&mut screen)) {
    let Some(mode) = with_state(|st| st.modes.with_any(mode, |wme| (wme.mode, wme.id))) else {
        return;
    };
    (mode.0.ops.with_screen)(mode.1, f);
}

/// Run `f` on the screen that a pane shows: its base screen, or the screen of its first mode. It
/// gets no call if the mode is gone. `f` calls no server code.
pub fn window_pane_with_shown_screen<R>(
    wp: &window_pane,
    f: impl FnOnce(&screen) -> R,
) -> Option<R> {
    match wp.screen {
        ShownScreen::Base => Some(f(&wp.base)),
        ShownScreen::Mode(mode) => {
            let mut f = Some(f);
            let mut out = None;
            window_mode_with_screen(mode, &mut |s| {
                if let Some(f) = f.take() {
                    out = Some(f(s));
                }
            });
            out
        }
    }
}

/// Run `f` on the screen that a pane shows, to change it: its base screen, or the screen of its
/// first mode. A pane whose mode is gone shows its base screen. `f` calls no server code.
fn window_pane_with_shown_screen_mut<R>(
    wp: &mut window_pane,
    f: impl FnOnce(&mut screen) -> R,
) -> R {
    let mut f = Some(f);
    let mut out = None;
    if let ShownScreen::Mode(mode) = wp.screen {
        window_mode_with_screen(mode, &mut |s| {
            if let Some(f) = f.take() {
                out = Some(f(s));
            }
        });
    }
    match (out, f) {
        (Some(out), _) => out,
        (None, Some(f)) => f(&mut wp.base),
        // `f` ran, so `out` has its result.
        (None, None) => fatalx("the screen of a pane ran no function"),
    }
}

/// The pointer of the screen that a pane shows, or null if the pane is gone (for the screen writer,
/// which keeps the pointer: it dereferences nothing here). A pane whose mode is gone shows its base
/// screen. The pointer is valid until the mode, or the pane, is freed.
pub fn window_pane_screen_ptr_id(id: PaneId) -> *mut screen {
    with_state(|st| {
        st.panes.with_any(id, |p| {
            window_pane_with_shown_screen(p, |s| std::ptr::from_ref(s).cast_mut())
                .unwrap_or_else(|| (&raw const p.base).cast_mut())
        })
    })
    .unwrap_or(null_mut())
}

/// Run the `free` function of a mode that has left the list of its pane. A mode that is gone does
/// nothing.
fn window_mode_free(mode: ModeId) {
    if let Some(ms) = window_mode_static(mode) {
        (ms.ops.free)(mode);
    }
}

/// Tell a mode that the pane has a new size. A mode that is gone does nothing.
fn window_mode_resize(mode: ModeId, sx: u32, sy: u32) {
    if let Some(ms) = window_mode_static(mode) {
        (ms.ops.resize)(mode, sx, sy);
    }
}

/// Close a pane: run what is waiting for it, free its modes, its pty, its input and its timers,
/// and remove the reference that the window had. The pane is freed when the last reference goes
/// (see `window_pane_free_id`). A pane that is destroyed or gone is left as it is.
fn window_pane_destroy_id(id: PaneId) {
    if !window_pane_exists_any(id) {
        return;
    }
    let destroyed = with_state(|st| {
        st.panes.with_any(id, |p| {
            p.flags.intersects(window_pane_flags::PANE_DESTROYED)
        })
    });
    if destroyed != Some(false) {
        return;
    }

    // The pane stays in the table until the last reference goes (the last step). No scope is
    // active across a call below.
    window_pane_wait_finish_id(id);
    spawn_editor_finish(id);

    with_state(|s| s.panes.close(id));
    with_state(|s| {
        s.panes
            .with_mut_any(id, |p| p.flags |= window_pane_flags::PANE_DESTROYED)
    });
    window_pane_clear_prompt(id);

    window_pane_free_modes(id);
    screen_write_clear_pending(id);

    window_pane_close_pty(id);
    // The parser goes out of the table first: its drop calls server code.
    let ictx = with_state(|s| s.panes.with_mut_any(id, |p| p.ictx.take())).flatten();
    drop(ictx);

    // The event goes first, then the descriptor (the order of the C code).
    let pipe = with_state(|s| {
        s.panes
            .with_mut_any(id, |p| (p.pipe_event.take(), p.pipe_fd.take()))
    });
    drop(pipe);

    with_state(|s| {
        s.panes.with_any(id, |p| {
            p.resize_timer.del();
            p.sync_timer.del();
            p.write_timer.del();
            p.sb_auto_timer.del();
        })
    });
    window_pane_clear_resizes_id(id, false);

    window_pane_remove_ref_id(id, "window_pane_destroy");
}

/// Free a pane when the last reference is gone: its screens, options, strings and palette, and
/// the pane itself.
fn window_pane_free_id(id: PaneId) {
    log_debug!(
        "pane %{} freed ({} references)",
        id.0,
        window_pane_references(id)
    );

    // The frees that need no call into other code. The options are freed after the scope, as
    // their free can call into other code.
    let options = with_state(|s| {
        s.panes.with_mut_any(id, |wp| {
            wp.searchstr = None;
            screen_free(&mut wp.status_screen);
            screen_free(&mut wp.base);
            wp.options.take()
        })
    });
    // The drop frees the options here, as `options_free` did.
    drop(options);
    let owned = with_state(|s| {
        s.panes.with_mut_any(id, |wp| {
            (wp.cwd.take(), wp.shell.take(), std::mem::take(&mut wp.argv))
        })
    });
    // The drop frees the directory, the shell and the arguments here, as C frees them.
    drop(owned);
    let expanded = with_state(|s| {
        s.panes.with_mut_any(id, |wp| {
            colour_palette_free(Some(&mut wp.palette));
            style_ranges_free(&mut wp.border_status_line.ranges);
            wp.border_status_line.expanded.take()
        })
    });
    // The drop frees the string here, as C frees it.
    drop(expanded);
    // The drop frees the pane. The two screens, the palette and the options are empty after the
    // frees above, so their fields drop nothing more.
    drop(with_state(|s| s.panes.remove(id)));
}

extern "C-unwind" fn window_pane_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let id: PaneId = id_from_bits(data);
    // The pane is gone if its pty was closed: the destroy frees the buffer event before. The
    // bytes that the pipe has not seen go to it in the same scope (the write adds to the output of
    // the pipe event and runs no callback).
    let Some(size) = with_state(|s| {
        s.panes.with_mut(id, |p| {
            let size = p.event.as_ref()?.input().len();
            if p.pipe_fd.is_some()
                && let (Some(event), Some(pipe)) = (p.event.as_ref(), p.pipe_event.as_ref())
            {
                let input = event.input();
                let used = p.pipe_offset.used - p.base_offset;
                let new_data = input.data().get(used..).unwrap_or_default();
                if !new_data.is_empty() {
                    pipe.write(new_data);
                    p.pipe_offset.used += new_data.len();
                }
            }
            Some(size)
        })
    })
    .flatten() else {
        return;
    };

    log_debug!("%%{} has {} bytes", id.0, size);
    for c in all_client_ids() {
        let control = with_state(|s| {
            s.clients.with(c, |c| {
                c.session.is_some() && c.flags.intersects(client_flag::CONTROL)
            })
        });
        if control == Some(true) {
            control_write_output(c, id);
        }
    }
    input_parse_pane(id);
    // The parser can destroy the pane: then there is no event to stop.
    with_state(|s| {
        s.panes.with(id, |p| {
            if let Some(event) = p.event.as_ref() {
                event.disable(EV_READ);
            }
        })
    });
}

extern "C-unwind" fn window_pane_error_callback(
    _bufev: *mut bufferevent,
    _what: c_short,
    data: *mut c_void,
) {
    let id: PaneId = id_from_bits(data);
    let found = with_state(|s| {
        s.panes.with_mut(id, |p| {
            log_debug!("%%{} error", p.id);
            p.flags |= window_pane_flags::PANE_EXITED;
        })
    });
    if found.is_none() {
        return;
    }

    if window_pane_destroy_ready_id(id) {
        server_destroy_pane_id(id, true);
    }
}

/// Make the buffer event and the input parser of the pty of a pane, and start to read it.
pub fn window_pane_set_event_id(id: PaneId) {
    if !with_state(|s| s.panes.contains(id)) {
        return;
    }
    // A pane that runs no command (`SPAWN_EMPTY`) has no pty: its event has no descriptor. The pane
    // closes the pty after it drops the event.
    let event = with_state(|s| {
        s.panes.with_any(id, |p| match p.pty() {
            Some(fd) => {
                let _ = crate::sys::setblocking(fd, false);
                BufferEvent::new(
                    fd,
                    Some(window_pane_read_callback),
                    None,
                    Some(window_pane_error_callback),
                    id_bits(id),
                )
            }
            None => BufferEvent::without_fd(
                Some(window_pane_read_callback),
                None,
                Some(window_pane_error_callback),
                id_bits(id),
            ),
        })
    });
    let Some(event) = event else {
        return;
    };
    // An old event (if any) drops outside the scope.
    let old = with_state(|s| s.panes.with_mut(id, |p| p.event.replace(event))).flatten();
    drop(old);
    let ictx = input_new(InputOwner::Pane(id));
    let old = with_state(|s| s.panes.with_mut(id, |p| p.ictx.replace(ictx))).flatten();
    // The old parser (if any) drops outside the scope: its drop calls server code.
    drop(old);

    with_state(|s| {
        s.panes.with(id, |p| {
            if let Some(event) = p.event.as_ref() {
                event.enable(EV_READ | EV_WRITE);
            }
        })
    });
}

/// Free the queue of pending resizes of a pane, except the last one if `keep_last` is set.
pub fn window_pane_clear_resizes_id(id: PaneId, keep_last: bool) {
    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            let last = wp.resize_queue.pop_back();
            wp.resize_queue.clear();
            if keep_last {
                wp.resize_queue.extend(last);
            }
        })
    });
}

/// Set the size of a pane: queue the resize for the program in the pane, resize the screen and the
/// mode, and fire the event.
pub fn window_pane_resize_id(id: PaneId, sx: u32, sy: u32) {
    let Some(same) = with_state(|st| st.panes.with_any(id, |wp| wp.sx == sx && wp.sy == sy)) else {
        return;
    };
    if same {
        return;
    }

    screen_write_flush_batch(id);
    screen_write_stop_sync_id(id);

    // The queue, the size and the screen change in one scope. The mode and the event come after
    // it.
    let changed = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            let r = window_pane_resize {
                sx,
                sy,
                osx: wp.sx,
                osy: wp.sy,
            };
            wp.resize_queue.push_back(r);

            wp.sx = sx;
            wp.sy = sy;

            log_debug!("{}: %%{} resize {}x{}", "window_pane_resize", wp.id, sx, sy,);
            let reflow = wp.base.saved_grid.is_none();
            screen_resize(&mut wp.base, sx, sy, reflow);
            // Show more of the images that were cut at the right edge.
            #[cfg(feature = "images")]
            if sx > r.osx {
                crate::image_grid::image_grid_resize_width(wp.base.grid(), sx);
            }

            (r, wp.modes.first().copied())
        })
    });
    let Some((r, mode)) = changed else {
        return;
    };

    if let Some(mode) = mode {
        window_mode_resize(mode, sx, sy);
    }

    let mut ep = events_pane_payload(id);
    event_payload_set_uint(&mut ep, "width", sx);
    event_payload_set_uint(&mut ep, "height", sy);
    event_payload_set_uint(&mut ep, "old_width", r.osx);
    event_payload_set_uint(&mut ep, "old_height", r.osy);
    events_fire("pane-resized", ep);
}

/// Run `f`, a command on the modes of a pane. For a read-only client the modes have no kill flag
/// while it runs, so a mode that it ends leaves the pane. A mode that stays gets its flag back.
pub fn window_pane_keep_through<R>(id: PaneId, read_only: bool, f: impl FnOnce() -> R) -> R {
    if !read_only {
        return f();
    }
    let held: Vec<ModeId> = window_pane_mode_ids(id)
        .into_iter()
        .filter(|&mode| with_state(|st| st.modes.with_any(mode, |wme| wme.kill)) == Some(true))
        .collect();
    for &mode in &held {
        window_mode_set_kill(mode, false);
    }
    let result = f();
    // A mode that is gone, also with its pane, changes nothing.
    for mode in held {
        window_mode_set_kill(mode, true);
    }
    result
}

/// Put a pane in a mode, or make a mode of the pane the first one. The result is 0 if the pane is
/// in the mode now, 1 if it was in the mode already (the first one), or the mode cannot start, or
/// the pane is gone, and -1 if leaving the mode that shows killed the pane. A mode that does not
/// stack (`WINDOW_MODE_NO_STACK`) first leaves the mode that shows. `item`, `fs` and `args` are for the `init` function of the mode, which reads them
/// and keeps none of them; `-k` in `args` kills the pane when the mode ends.
pub fn window_pane_set_mode_id(
    id: PaneId,
    swp: Option<PaneId>,
    mode: &'static window_mode,
    item: Option<CmdqItemId>,
    fs: Option<&cmd_find_state>,
    args: Option<&args>,
) -> i32 {
    if !window_pane_exists_any(id) {
        return 1;
    }
    // A source pane that is gone is none.
    let swp = swp.filter(|&s| window_pane_exists_any(s));
    let name = mode.name;
    // An item that is gone is no item.
    let item = item.filter(|&item| cmdq_item_exists(item));
    let fs = fs.copied();

    if let Some((head, head_mode)) =
        window_pane_mode_first_id(id).and_then(|m| Some((m, window_mode_static(m)?)))
    {
        if std::ptr::eq(head_mode, mode) {
            return 1;
        }
        if head_mode.flags & WINDOW_MODE_NO_STACK != 0 {
            // The reset kills the pane of a mode with -k (display-panes -k).
            let kill = with_state(|st| st.modes.with_any(head, |wme| wme.kill)) == Some(true);
            window_pane_reset_mode_id(id);
            if kill {
                return -1;
            }
        }
    }
    let p = window_pane_mode_first_id(id)
        .and_then(window_mode_static)
        .map(|first| first.name);

    let same = window_pane_mode_ids(id)
        .into_iter()
        .find(|&m| window_mode_static(m).is_some_and(|ms| std::ptr::eq(ms, mode)));

    let mode_id = if let Some(found) = same {
        with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                p.modes.retain(|&m| m != found);
                p.modes.insert(0, found);
            })
        });
        found
    } else {
        let mode_id = take_next_mode_id();
        with_state(|st| {
            st.modes.insert(
                mode_id,
                Box::new(window_mode_entry {
                    id: mode_id,
                    pane: id,
                    swp,
                    mode,
                    mode_data: ModeData::None,
                    prefix: 1,
                    kill: false,
                }),
                0,
            );
            st.panes.with_mut_any(id, |p| p.modes.insert(0, mode_id));
        });
        if !window_mode_init(mode_id, item, fs, args) {
            with_state(|st| {
                st.panes
                    .with_mut_any(id, |p| p.modes.retain(|&m| m != mode_id))
            });
            window_mode_entry_remove(mode_id);
            return 1;
        }
        mode_id
    };
    window_mode_set_kill(mode_id, args.is_some_and(|a| a.has(b'k')));
    with_state(|st| {
        st.panes
            .with_mut_any(id, |p| p.screen = ShownScreen::Mode(mode_id))
    });
    // A copy mode that comes back to the front can have missed a resize. With the redraw flag set
    // first, the resize sends nothing to the terminal: the redraw of the pane does.
    if std::ptr::eq(mode, &raw const WINDOW_COPY_MODE)
        && let Some((sx, sy)) = with_state(|st| st.panes.with_any(id, |p| (p.sx, p.sy)))
    {
        window_pane_set_flags_id(id, window_pane_flags::PANE_REDRAW);
        window_mode_resize(mode_id, sx, sy);
    }

    window_pane_mode_redraw(id);
    window_fire_pane_mode_changed("pane-mode-entered", id, p, Some(name), true);
    window_fire_pane_mode_changed("pane-mode-changed", id, p, Some(name), true);

    0
}

/// What is under the mouse in the window may have changed.
pub fn window_set_update_pointer(w: WindowId) {
    with_state(|st| {
        st.windows
            .with_mut_any(w, |win| win.flags |= window_flag::UPDATEPOINTER)
    });
}

/// After a mode was set or reset: ask for a redraw of the pane, fix the layout, and redraw the
/// borders and the status lines that show the pane.
fn window_pane_mode_redraw(id: PaneId) {
    let w = with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            p.flags |= window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_REDRAWSCROLLBAR
                | window_pane_flags::PANE_CHANGED;
            p.window_id
        })
    })
    .flatten();
    let Some(w) = w else {
        return;
    };
    layout_fix_panes(w, None);
    window_set_update_pointer(w);

    server_redraw_window_borders_id(w);
    server_status_window_id(w);
}

/// Leave the first mode of a pane, and show the next one (or the base screen). A pane that is
/// marked to be killed with its mode is killed after the events.
pub fn window_pane_reset_mode_id(id: PaneId) {
    let func = "window_pane_reset_mode";
    if !window_pane_exists_any(id) {
        return;
    }

    // The entry leaves the list before its mode is freed, and no mode function frees the pane.
    let Some(wme) = window_pane_mode_take_first(id) else {
        return;
    };
    let Some((p, kill)) = with_state(|st| st.modes.with_any(wme, |wme| (wme.mode.name, wme.kill)))
    else {
        return;
    };
    window_mode_free(wme);
    window_mode_entry_remove(wme);
    let next = window_pane_mode_first_id(id).and_then(|m| Some((m, window_mode_static(m)?)));

    let name = if let Some((next_id, mode)) = next {
        let name = mode.name;
        log_debug!("{}: next mode is {}", func, name);
        let size = with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                p.screen = ShownScreen::Mode(next_id);
                (p.sx, p.sy)
            })
        });
        if let Some((sx, sy)) = size {
            window_mode_resize(next_id, sx, sy);
        }
        Some(name)
    } else {
        log_debug!("{}: no next mode", func);
        with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                p.flags &= !window_pane_flags::PANE_UNSEENCHANGES;
                p.screen = ShownScreen::Base;
            })
        });
        None
    };

    window_pane_mode_redraw(id);
    window_fire_pane_mode_changed("pane-mode-exited", id, Some(p), name, false);
    window_fire_pane_mode_changed("pane-mode-changed", id, Some(p), name, false);

    if kill {
        server_kill_pane_id(id);
    }
}

/// Leave all the modes of a pane, and do not kill the pane (a pane that is gone changes nothing).
pub fn window_pane_reset_mode_all_id(id: PaneId) {
    // The callers (pane destroy, respawn, clear-history) go on using the pane: do not kill it here.
    for mode in window_pane_mode_ids(id) {
        window_mode_set_kill(mode, false);
    }
    while window_pane_mode_first_id(id).is_some() {
        window_pane_reset_mode_id(id);
    }
}

/// A screen of a pane that a command reads (see `window_pane_with_screen_id`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaneScreen {
    /// The screen of the pane.
    Base,
    /// The screen that the pane has saved while it shows the alternate screen.
    Alternate,
    /// The screen of the first mode of the pane, or the base screen if the mode has none.
    Mode,
}

/// Run `f` on a screen of a pane, with its grid and the width of the base screen. None if the pane
/// is gone, or if the alternate screen is asked for and there is none. `f` must not call other
/// server code.
pub fn window_pane_with_screen_id<R>(
    id: PaneId,
    which: PaneScreen,
    f: impl FnOnce(&screen, &grid, u32) -> R,
) -> Option<R> {
    with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            let sx = p.base.grid().sx;
            match which {
                PaneScreen::Base => Some(f(&p.base, p.base.grid(), sx)),
                PaneScreen::Alternate => {
                    let saved = p.base.saved_grid.as_deref()?;
                    Some(f(&p.base, saved, sx))
                }
                PaneScreen::Mode => {
                    // `f` runs in a scope of the table of the modes inside the scope of the
                    // pane: it calls no server code, so nothing changes the modes.
                    let mut f = Some(f);
                    let mut out = None;
                    if let Some(&mode) = p.modes.first() {
                        window_mode_with_backing_screen(mode, &mut |s| {
                            if let Some(f) = f.take() {
                                out = Some(f(s, s.grid(), sx));
                            }
                        });
                    }
                    match (out, f) {
                        (Some(out), _) => Some(out),
                        (None, Some(f)) => Some(f(&p.base, p.base.grid(), sx)),
                        (None, None) => None,
                    }
                }
            }
        })
    })
    .flatten()
}

/// The bytes that the parser of a pane has read since the last ground state (the part of an
/// escape sequence that is not finished). None if the pane is gone or has no parser.
pub fn window_pane_pending_id(id: PaneId) -> Option<Vec<u8>> {
    with_state(|st| {
        st.panes.with_any(id, |p| {
            p.ictx.as_deref().map(|ictx| input_pending(ictx).to_vec())
        })
    })
    .flatten()
}

/// Replace the program status of a pane and tell the clients that show the pane as active.
pub fn window_pane_set_program_status(wp: PaneId, status: Option<program_status>) {
    let changed = with_state(|st| {
        st.panes
            .with_mut_any(wp, |p| p.program = status.map(Box::new))
    });
    if changed.is_some() && window_pane_exists_any(wp) {
        server_client_program_status_changed(wp);
    }
}

/// Clear the program status of a pane. Without `all`, done and error stay. Gives true if the pane
/// had a status.
pub fn window_pane_clear_program_status(wp: PaneId, all: bool) -> bool {
    let Some(state) = with_state(|st| {
        st.panes
            .with_any(wp, |p| p.program.as_ref().map(|s| s.state))
    })
    .flatten() else {
        return false;
    };
    if all || !matches!(state, "done" | "error") {
        window_pane_set_program_status(wp, None);
    }
    true
}

/// Open a prompt owned by a pane, drawn over the pane instead of the status line. `c` is the
/// client that opens it (the callbacks get the client that types). A pane that is not in the table
/// gets no prompt.
pub fn window_pane_set_prompt(
    wp: PaneId,
    c: Option<ClientId>,
    fs: Option<cmd_find_state>,
    msg: &[u8],
    input: &[u8],
    handler: Rc<dyn PromptHandler>,
    flags: prompt_flags,
    prompt_type: prompt_type,
) {
    if !window_pane_exists_any(wp) {
        return;
    }
    window_pane_clear_prompt(wp);

    let mut pd = prompt_create_data::new();
    prompt_set_options_id(
        &mut pd,
        c.and_then(client_flags_and_session).and_then(|(_, s)| s),
    );
    pd.fs = fs;
    pd.prompt = msg.to_vec();
    pd.input = input.to_vec();
    pd.type_ = prompt_type;
    pd.flags = flags;
    pd.handler = Some(handler);
    // The prompt is stored before the incremental start reads it, and the prompt code owns it
    // until `prompt_free`.
    let id = prompt_create(&pd);
    window_pane_store_prompt(wp, Some(id));
    window_pane_set_flags(wp, window_pane_flags::PANE_REDRAW);

    prompt_incremental_start(id, c);
    window_fire_pane_prompt("pane-prompt-opened", wp, prompt_type);
}

/// Set flags on a pane that is in the table.
fn window_pane_set_flags(wp: PaneId, flags: window_pane_flags) {
    with_state(|st| st.panes.with_mut_any(wp, |p| p.flags |= flags));
}

/// Set the prompt of a pane (the only writer). A pane that is gone is not changed.
fn window_pane_store_prompt(wp: PaneId, id: Option<PromptId>) {
    with_state(|st| st.panes.with_mut_any(wp, |p| p.prompt_id = id));
}

/// The prompt of a pane, if it has one.
fn window_pane_prompt_id(wp: PaneId) -> Option<PromptId> {
    with_state(|st| st.panes.with_any(wp, |p| p.prompt_id)).flatten()
}

/// Close a pane prompt.
pub fn window_pane_clear_prompt(wp: PaneId) {
    // The ID is taken out of the pane before the prompt is freed, so no second free can follow.
    let Some(id) = window_pane_prompt_id(wp) else {
        return;
    };
    let type_ = prompt_get_type(id).unwrap_or_default();

    // The free callback runs with no prompt on the pane.
    window_pane_store_prompt(wp, None);
    prompt_free(id);
    let destroyed = with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.flags |= window_pane_flags::PANE_REDRAW;
            p.flags.intersects(window_pane_flags::PANE_DESTROYED)
        })
    })
    .unwrap_or(true);

    if !destroyed {
        window_fire_pane_prompt("pane-prompt-closed", wp, type_);
    }
}

/// Does this pane have an open prompt?
pub fn window_pane_has_prompt_id(wp: PaneId) -> bool {
    window_pane_prompt_id(wp).is_some()
}

/// Replace the message and input of an open pane prompt.
pub fn window_pane_update_prompt(wp: PaneId, msg: &[u8], input: &[u8]) {
    if let Some(id) = window_pane_prompt_id(wp) {
        prompt_update(id, msg, input);
        window_pane_set_flags(wp, window_pane_flags::PANE_REDRAW);
    }
}

/// A mouse event for the prompt of a pane: only a click of the first button on the row of the
/// prompt is for it.
fn window_pane_prompt_mouse(
    wp: PaneId,
    c: Option<ClientId>,
    prompt: PromptId,
    m: Option<mouse_event>,
    redraw: &mut bool,
) -> prompt_key_result {
    let not_handled = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let Some(m) = m.filter(|m| {
        MOUSE_BUTTONS(m.b) == MOUSE_BUTTON_1 && !MOUSE_DRAG(m.b) && !MOUSE_RELEASE(m.b)
    }) else {
        return not_handled;
    };
    let Some((x, y)) = mouse_at(wp, &m, false) else {
        return not_handled;
    };
    let Some((sx, sy)) = with_state(|st| st.panes.with_any(wp, |p| (p.sx, p.sy))) else {
        return not_handled;
    };
    // The prompt is on the last row of the pane, the first one with the status line at the top.
    let at_top = c.is_some_and(status_position_top);
    let py = if at_top { Some(0) } else { sy.checked_sub(1) };
    if py != Some(y) {
        return not_handled;
    }
    prompt_mouse(prompt, x, 0, sx, redraw)
}

/// Pass a key to a pane prompt. `c` is the client that types: the callback gets it. The prompt or
/// the pane can be freed by the callback. `m` is the mouse event of a mouse key: a click of the
/// first button on the row of the prompt moves the cursor or takes a completion.
pub fn window_pane_prompt_key_id(
    wp: PaneId,
    c: Option<ClientId>,
    key: key_code,
    m: Option<mouse_event>,
) -> prompt_key_result {
    let Some(prompt) = window_pane_prompt_id(wp) else {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    };
    let mut redraw = false;

    // The callback of the prompt can free the prompt and the pane: the pane is looked up again
    // after the key, and the prompt is only read again (by `prompt_closed`) while it is still in
    // the table.
    let result = if KEYC_IS_MOUSE(key) {
        window_pane_prompt_mouse(wp, c, prompt, m, &mut redraw)
    } else {
        prompt_key(prompt, c, key, &mut redraw)
    };

    if window_pane_find_id(wp.0).is_none() {
        return result;
    }

    // Only an explicit close or the prompt marking itself closed ends it; cursor movement
    // and editing keep it open.
    let alive = prompt_is_open(prompt);
    if alive && (result == prompt_key_result::PROMPT_KEY_CLOSE || prompt_closed(prompt)) {
        window_pane_clear_prompt(wp);
    }
    if redraw || !alive {
        window_pane_set_flags(wp, window_pane_flags::PANE_REDRAW);
    }
    result
}

/// Does the option `synchronize-panes` of the pane say that its input goes to the other panes of
/// its window? False if the pane is gone or has no options.
fn pane_synchronizes(p: &window_pane) -> bool {
    p.options
        .as_ref()
        .is_some_and(|o| options_get_number___::<i64>(o, "synchronize-panes") != 0)
}

/// Is a pane seen? Always when its window is not zoomed, else only if it has a cell. False if the
/// pane or its window is gone.
pub fn window_pane_is_visible_id(id: PaneId) -> bool {
    let Some((has_cell, w)) = with_state(|st| {
        st.panes
            .with_any(id, |p| (p.layout_cell.is_some(), p.window_id))
    }) else {
        return false;
    };
    let Some(zoomed) = w.and_then(|w| {
        with_state(|st| {
            st.windows
                .with_any(w, |win| win.flags.intersects(window_flag::ZOOMED))
        })
    }) else {
        return false;
    };
    !zoomed || has_cell
}

/// The other panes of the window of a pane that get a copy of its input: the panes with no mode,
/// with a pty that takes input, that are seen and have `synchronize-panes` set, in list order.
fn synchronized_panes(id: PaneId) -> Vec<PaneId> {
    let Some(w) = pane_window_id(id) else {
        return Vec::new();
    };
    window_pane_ids_of(w, PaneList::Panes)
        .into_iter()
        .filter(|&other| {
            other != id
                && with_state(|st| {
                    st.panes.with_any(other, |p| {
                        p.modes.is_empty()
                            && p.has_pty()
                            && !p.flags.intersects(window_pane_flags::PANE_INPUTOFF)
                    })
                }) == Some(true)
                && window_pane_is_visible_id(other)
                && with_state(|st| st.panes.with_any(other, pane_synchronizes)) == Some(true)
        })
        .collect()
}

/// Does the screen that the pane shows (its base screen, or the screen of its first mode) have
/// the bracketed paste mode? A pane that is gone has not.
pub fn window_pane_bracket_paste_id(id: PaneId) -> bool {
    with_state(|st| {
        st.panes.with_any(id, |p| {
            window_pane_with_shown_screen(p, |s| s.mode.intersects(mode_flag::MODE_BRACKETPASTE))
        })
    })
    .flatten()
    .unwrap_or(false)
}

/// Write bytes to the pty of a pane. Nothing if the pane is gone, or its pty is closed (the pane
/// has no event then).
pub fn window_pane_write_id(id: PaneId, buf: &[u8]) {
    // The write adds to the output of the event and runs no callback, so it is safe in the scope.
    with_state(|st| {
        st.panes.with_any(id, |p| {
            if let Some(event) = p.event.as_ref() {
                event.write(buf);
            }
        })
    });
}

fn window_pane_copy_paste(id: PaneId, key: key_code, buf: &[u8]) {
    for other in synchronized_panes(id) {
        if !window_pane_takes_paste(other, key) {
            continue;
        }
        log_debug!("window_pane_copy_paste: {}", String::from_utf8_lossy(buf));
        window_pane_write_id(other, buf);
    }
}

/// The markers of a paste go only to a pane with the bracketed paste mode. The pane has no mode,
/// so it shows its base screen.
fn window_pane_takes_paste(id: PaneId, key: key_code) -> bool {
    !KEYC_IS_PASTE(key)
        || with_state(|st| {
            st.panes
                .with_any(id, |p| p.base.mode.intersects(mode_flag::MODE_BRACKETPASTE))
        }) == Some(true)
}

fn window_pane_copy_key(id: PaneId, key: key_code) {
    for other in synchronized_panes(id) {
        input_key_pane(other, key, None);
    }
}

/// Write pasted data to the pane exactly as it was received.
pub fn window_pane_paste_id(id: PaneId, key: key_code, buf: &[u8]) {
    let Some(sync) = with_state(|st| {
        st.panes.with_any(id, |p| {
            if !p.modes.is_empty()
                || !p.has_pty()
                || p.flags.intersects(window_pane_flags::PANE_INPUTOFF)
            {
                return None;
            }
            Some(pane_synchronizes(p))
        })
    })
    .flatten() else {
        return;
    };

    if window_pane_takes_paste(id, key) {
        log_debug!("window_pane_paste: {}", String::from_utf8_lossy(buf));
        window_pane_write_id(id, buf);
    }

    if sync {
        window_pane_copy_paste(id, key, buf);
    }
}

/// Send a key to a pane: to its mode, or to its program, and to the other panes if the panes are
/// synchronized. The mode gets the client, the session and the winlink that the key came from. A
/// mouse key needs a mouse event: without one the result is -1.
pub fn window_pane_key_ids(
    id: PaneId,
    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    mut key: key_code,
    m: Option<&mouse_event>,
) -> i32 {
    if KEYC_IS_MOUSE(key) && m.is_none() {
        return -1;
    }
    let Some((first, no_input, sync)) = with_state(|st| {
        st.panes.with_any(id, |p| {
            (
                p.modes
                    .first()
                    .and_then(|&m| st.modes.with(m, |wme| (wme.mode, wme.id))),
                !p.has_pty() || p.flags.intersects(window_pane_flags::PANE_INPUTOFF),
                pane_synchronizes(p),
            )
        })
    }) else {
        return 0;
    };

    // No mode uses mouse motion events, so drop them here rather than passing them on and
    // causing a redraw on every movement.
    if first.is_some()
        && (key & KEYC_MASK_TYPE) == KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_MOUSEMOVE)
    {
        return 0;
    }

    // The first mode of the pane takes the key, if it takes keys and the key came from a client.
    if let Some((mode, mode_id)) = first
        && let Some(key_fn) = mode.ops.key
        && c.is_some()
    {
        key &= !KEYC_MASK_FLAGS;
        key_fn(mode_id, c, s, wl, key, m);
        return 0;
    }

    if no_input {
        return 0;
    }

    // A mouse key has a mouse event (checked above).
    if input_key_pane(id, key, m) != 0 {
        return -1;
    }

    if KEYC_IS_MOUSE(key) {
        return 0;
    }
    if sync {
        window_pane_copy_key(id, key);
    }

    0
}

/// Has the program in the pane exited (or has the pane no pty)? A pane that is gone has.
pub fn window_pane_exited_id(id: PaneId) -> bool {
    with_state(|st| {
        st.panes.with_any(id, |p| {
            !p.has_pty() || p.flags.intersects(window_pane_flags::PANE_EXITED)
        })
    })
    .unwrap_or(true)
}

/// Search the screen of a pane for a text (a glob pattern `*term*`, or a regular expression if
/// `regex` is set). Return the number of the first line that matches (1 is the first line), or 0
/// if no line matches or the regular expression is wrong.
pub fn window_pane_search_id(id: PaneId, term: &CStr, regex: bool, ignore: bool) -> u32 {
    let mut flags = 0;
    if ignore {
        flags |= if regex { REG_ICASE } else { FNM_CASEFOLD };
    }
    // The glob has the bytes of the text, also when they are not UTF-8.
    let glob =
        (!regex).then(|| CString::new([b"*", term.to_bytes(), b"*"].concat()).unwrap_or_default());
    let re = if regex {
        let Some(re) = Regex::new(term, flags | REG_EXTENDED) else {
            return 0;
        };
        Some(re)
    } else {
        None
    };

    // The scope only reads the base screen of the pane and runs the matching functions of libc:
    // they call no server code.
    let found = with_state(|st| {
        st.panes.with_any(id, |p| {
            let s = &p.base;
            (0..s.grid().sy).find(|&i| {
                let mut line = grid_view_string_cells(s.grid(), 0, i, s.grid().sx);
                // The line is a C string: it ends at its first NUL byte. As C, the white space at
                // its end is cut.
                line.truncate(line.iter().position(|&c| c == 0).unwrap_or(line.len()));
                let len = line
                    .iter()
                    .rposition(|&c| !is_c_space(c))
                    .map_or(0, |n| n + 1);
                line.truncate(len);
                line.push(b'\0');

                log_debug!(
                    "{}: {}",
                    "window_pane_search",
                    String::from_utf8_lossy(&line[..line.len() - 1])
                );
                match (&glob, &re) {
                    (Some(pattern), _) => fnmatch_c(
                        pattern,
                        CStr::from_bytes_with_nul(&line).unwrap_or_default(),
                        flags,
                    ),
                    (None, Some(re)) => re.exec(&line).is_some(),
                    (None, None) => false,
                }
            })
        })
    })
    .flatten();

    found.map_or(0, |i| i + 1)
}

/// What the functions that find a pane by its place know of a window, read in one scope by
/// `window_facts`.
#[derive(Clone, Copy)]
struct WindowFacts {
    sx: u32,
    sy: u32,
    /// Is the window zoomed?
    zoomed: bool,
    /// The options `pane-scrollbars` and `pane-scrollbars-position` (see `window.sb`).
    sb: i32,
    sb_pos: i32,
    active: Option<PaneId>,
    modal: Option<PaneId>,
    /// The `pane-border-status` of the window for its tiled panes (a status that is only for
    /// floating panes counts as off).
    status: pane_status,
    /// The `pane-border-lines` of the window.
    lines: pane_lines,
    /// Each tiled pane has its own borders.
    separate: bool,
}

impl WindowFacts {
    /// The cells between the content of two tiled panes that are side by side.
    fn gap(&self) -> i32 {
        if self.separate { 2 } else { 1 }
    }
}

/// Read what the navigation functions need of a window. None if the window is gone, or has no
/// options (it is being destroyed).
fn window_facts(w: WindowId) -> Option<WindowFacts> {
    with_state(|st| {
        st.windows.with_any(w, |win| {
            let oo = win.options.as_deref()?;
            let status = options_get_number___::<i32>(oo, "pane-border-status");
            let status = if status == pane_status::PANE_STATUS_TOP_FLOATING as i32
                || status == pane_status::PANE_STATUS_BOTTOM_FLOATING as i32
            {
                pane_status::PANE_STATUS_OFF
            } else {
                pane_status::try_from(status).unwrap_or(pane_status::PANE_STATUS_OFF)
            };
            Some(WindowFacts {
                sx: win.sx,
                sy: win.sy,
                zoomed: win.flags.intersects(window_flag::ZOOMED),
                sb: win.sb,
                sb_pos: win.sb_pos,
                active: win.active_id,
                modal: win.modal_id,
                status,
                lines: pane_lines::try_from(options_get_number___::<i32>(oo, "pane-border-lines"))
                    .unwrap_or_default(),
                separate: options_get_number___::<i32>(oo, "pane-border-type")
                    != PANE_BORDER_TYPE_JOINED,
            })
        })
    })
    .flatten()
}

/// The mode that shows in a pane (the first of its modes): its address, to compare with the
/// mode statics, and its flags. None if the pane is gone or has no mode.
fn pane_first_mode(id: PaneId) -> Option<(*const window_mode, i32)> {
    let mode = window_pane_mode_first_id(id).and_then(window_mode_static)?;
    Some((std::ptr::from_ref(mode), mode.flags))
}

/// Does the mode that shows in a pane (the first of its modes) hide the scrollbars?
fn pane_mode_hides_scrollbars(id: PaneId) -> bool {
    pane_first_mode(id).is_some_and(|(_, flags)| flags & WINDOW_MODE_HIDE_SCROLLBARS != 0)
}

/// What the functions that find a pane by its place know of a pane, read by `pane_geometry_in`.
/// The functions on it are pure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PaneGeometry {
    id: PaneId,
    /// Can the pane be seen? Not while the window is zoomed, unless the pane has a cell.
    visible: bool,
    floating: bool,
    /// The border lines of the pane (the pane lines of a floating pane, else of the window) are
    /// off.
    no_lines: bool,
    /// The place and the size of the pane.
    xoff: i32,
    yoff: i32,
    sx: u32,
    sy: u32,
    /// The place and the size with the area of the scrollbars if they were visible, without the
    /// borders: (xoff, yoff, sx, sy).
    full: (i32, i32, u32, u32),
    /// The order of use of the pane: a higher value is a more recent use.
    active_point: u32,
}

/// Read the geometry of a pane of a window whose facts are known. None if the pane is gone.
fn pane_geometry_in(id: PaneId, win: &WindowFacts) -> Option<PaneGeometry> {
    let (cell, xoff, yoff, sx, sy, sb_size, alternate, active_point, window) = with_state(|st| {
        st.panes.with_any(id, |p| {
            (
                p.layout_cell,
                p.xoff,
                p.yoff,
                p.sx,
                p.sy,
                p.scrollbar_style.width + p.scrollbar_style.pad,
                p.base.saved_grid.is_some(),
                p.active_point,
                p.window_id,
            )
        })
    })?;
    let floating = match (cell, window) {
        (Some(cell), Some(w)) => {
            with_state(|st| {
                st.windows.with_any(w, |win| {
                    win.layout
                        .get(cell)
                        .is_some_and(|lc| lc.flags & LAYOUT_CELL_FLOATING != 0)
                })
            }) == Some(true)
        }
        _ => false,
    };
    let lines = if floating {
        // The pane lines of a floating pane are its own option.
        with_state(|st| {
            st.panes.with_any(id, |p| {
                pane_lines::try_from(options_get_number___::<i32>(
                    p.options.as_deref()?,
                    "pane-border-lines",
                ))
                .ok()
            })
        })
        .flatten()
        .unwrap_or_default()
    } else {
        win.lines
    };

    // The scrollbar takes room from the pane only when it is on all the time and can be shown.
    let reserve = !alternate
        && win.sb == PANE_SCROLLBARS_ALWAYS
        && !(win.zoomed && win.active.is_some_and(pane_mode_hides_scrollbars));
    let sb_w = if reserve { sb_size as u32 } else { 0 };
    let full_xoff = if win.sb_pos == PANE_SCROLLBARS_LEFT {
        xoff.wrapping_sub(sb_w as i32)
    } else {
        // sb_pos == PANE_SCROLLBARS_RIGHT
        xoff
    };
    Some(PaneGeometry {
        id,
        visible: !win.zoomed || cell.is_some(),
        floating,
        no_lines: lines == pane_lines::PANE_LINES_NONE,
        xoff,
        yoff,
        sx,
        sy,
        full: (full_xoff, yoff, sx + sb_w, sy),
        active_point,
    })
}

/// Read the geometry of a pane. None if the pane or its window is gone.
fn pane_geometry(id: PaneId) -> Option<PaneGeometry> {
    let w = pane_window_id(id)?;
    pane_geometry_in(id, &window_facts(w)?)
}

impl PaneGeometry {
    /// Is the cell at x,y inside the pane, borders of a floating pane included?
    fn contains(&self, x: u32, y: u32) -> bool {
        if !self.visible {
            return false;
        }

        let (xoff, yoff, sx, sy) = self.full;
        let (xoff, yoff, sx, sy) = (xoff as i64, yoff as i64, sx as i64, sy as i64);
        let (x, y) = (x as i64, y as i64);
        if !self.floating {
            if x < xoff || x > xoff + sx {
                return false;
            }
            if y < yoff || y > yoff + sy {
                return false;
            }
        } else if self.no_lines {
            if x < xoff || x >= xoff + sx {
                return false;
            }
            if y < yoff || y >= yoff + sy {
                return false;
            }
        } else {
            if x < xoff - 1 || x > xoff + sx {
                return false;
            }
            if y < yoff - 1 || y > yoff + sy {
                return false;
            }
        }
        true
    }

    /// Does this pane, if it is floating, including its borders and scrollbar, overlap any cell
    /// of another pane, including its scrollbar?
    fn overlaps(&self, other: &PaneGeometry) -> bool {
        if !self.floating {
            return false;
        }

        let (fxoff, fyoff, fsx, fsy) = self.full;
        let (xoff, yoff, sx, sy) = other.full;
        // The sums are in 64 bits: a pane may start outside the window.
        let (fxoff, fyoff, fsx, fsy) = (fxoff as i64, fyoff as i64, fsx as i64, fsy as i64);
        let (xoff, yoff, sx, sy) = (xoff as i64, yoff as i64, sx as i64, sy as i64);
        let border = i64::from(!self.no_lines);

        if fxoff - border >= xoff + sx || fxoff + fsx + border <= xoff {
            return false;
        }
        if fyoff - border >= yoff + sy || fyoff + fsy + border <= yoff {
            return false;
        }
        true
    }
}

/// The pane at the cell x,y of a window that has no modal pane. `z` is the panes in z order.
fn active_at(
    status: pane_status,
    separate: bool,
    z: &[PaneGeometry],
    x: u32,
    y: u32,
) -> Option<PaneId> {
    // A floating pane is above every tiled pane, including their status lines, so check those
    // first.
    if let Some(g) = z.iter().find(|g| g.floating && g.contains(x, y)) {
        return Some(g.id);
    }

    // When panes share a border, prefer the pane for which the border is the status line.
    // Without it the pane above gets the click and the mouse controls on the status line of the
    // lower pane stop working.
    if status == pane_status::PANE_STATUS_TOP {
        for g in z {
            if !g.visible || g.floating {
                continue;
            }
            let (xoff, yoff, sx, _) = g.full;
            if (x as i64) < xoff as i64 || x as i64 > xoff as i64 + sx as i64 {
                continue;
            }
            if y as i64 == yoff as i64 - 1 {
                return Some(g.id);
            }
        }
    }

    for g in z {
        if !g.visible {
            continue;
        }
        let (xoff, yoff, sx, sy) = g.full;
        // The offsets are signed: a pane with a scrollbar on the left may start before 0.
        let (xoff, yoff) = (xoff as i64, yoff as i64);
        let (x, y, sx, sy) = (x as i64, y as i64, sx as i64, sy as i64);
        if !g.floating && separate {
            // Tiled with its own borders: all of them.
            if x < xoff - 1 || x > xoff + sx {
                continue;
            }
            if y < yoff - 1 || y > yoff + sy {
                continue;
            }
        } else if !g.floating {
            // Tiled - to and including the right border, excluding the bottom border.
            if x < xoff || x > xoff + sx {
                continue;
            }
            if status == pane_status::PANE_STATUS_TOP {
                if y < yoff - 1 || y > yoff + sy {
                    continue;
                }
            } else if y < yoff || y > yoff + sy {
                continue;
            }
        } else if g.no_lines {
            // Floating with no border.
            if x < xoff || x >= xoff + sx {
                continue;
            }
            if y < yoff || y >= yoff + sy {
                continue;
            }
        } else {
            // Floating - include all borders.
            if x < xoff - 1 || x > xoff + sx {
                continue;
            }
            if y < yoff - 1 || y > yoff + sy {
                continue;
            }
        }
        return Some(g.id);
    }
    None
}

/// Get MRU pane from a list: the first one with the highest `active_point`.
fn window_pane_choose_best<'a>(list: impl Iterator<Item = &'a PaneGeometry>) -> Option<PaneId> {
    let mut best: Option<&PaneGeometry> = None;
    for next in list {
        if best.is_none_or(|b| next.active_point > b.active_point) {
            best = Some(next);
        }
    }
    best.map(|b| b.id)
}

/// Does a pane that spans start..=end touch the span lo..=hi (it starts inside it, ends inside it,
/// or goes over it on both sides)?
fn spans_touch(start: i32, end: i32, lo: i32, hi: i32) -> bool {
    (start < lo && end > hi) || (start >= lo && start <= hi) || (end >= lo && end <= hi)
}

/// Find the pane directly above another. We build a list of those adjacent to top edge and then
/// choose the best.
fn find_up(win: &WindowFacts, me: &PaneGeometry, panes: &[PaneGeometry]) -> Option<PaneId> {
    let (xoff, yoff, sx, _sy) = me.full;

    let mut edge = yoff;
    match win.status {
        pane_status::PANE_STATUS_TOP => {
            if edge == 1 {
                edge = win.sy as i32 + 1;
            }
        }
        pane_status::PANE_STATUS_BOTTOM => {
            if edge == win.gap() - 1 {
                edge = win.sy as i32 + win.gap() - 1;
            }
        }
        _ => {
            if edge == win.gap() - 1 {
                edge = win.sy as i32 + 1;
            }
        }
    }

    let left = xoff;
    let right = xoff.wrapping_add(sx as i32);

    window_pane_choose_best(panes.iter().filter(|next| {
        let (xoff, yoff, sx, sy) = next.full;
        if next.id == me.id {
            return false;
        }
        if yoff.wrapping_add(sy as i32).wrapping_add(win.gap()) != edge {
            return false;
        }
        let end = xoff.wrapping_add(sx as i32).wrapping_sub(1);
        spans_touch(xoff, end, left, right)
    }))
}

/// Find the pane directly below another.
fn find_down(win: &WindowFacts, me: &PaneGeometry, panes: &[PaneGeometry]) -> Option<PaneId> {
    let (_, yoff, _, sy) = me.full;

    let mut edge = yoff.wrapping_add(sy as i32).wrapping_add(win.gap());
    match win.status {
        pane_status::PANE_STATUS_TOP => {
            if edge >= win.sy as i32 {
                edge = 1;
            }
        }
        pane_status::PANE_STATUS_BOTTOM => {
            if edge >= win.sy as i32 + win.gap() - 2 {
                edge = win.gap() - 1;
            }
        }
        _ => {
            if edge >= win.sy as i32 {
                edge = win.gap() - 1;
            }
        }
    }

    // The span of the pane itself, without its scrollbar (as C).
    let left = me.xoff;
    let right = left.wrapping_add(me.sx as i32);

    window_pane_choose_best(panes.iter().filter(|next| {
        let (xoff, yoff, sx, _sy) = next.full;
        if next.id == me.id {
            return false;
        }
        if yoff != edge {
            return false;
        }
        let end = xoff.wrapping_add(sx as i32).wrapping_sub(1);
        spans_touch(xoff, end, left, right)
    }))
}

/// Find the pane directly to the left of another.
fn find_left(win: &WindowFacts, me: &PaneGeometry, panes: &[PaneGeometry]) -> Option<PaneId> {
    let (xoff, yoff, _sx, sy) = me.full;

    let mut edge = xoff;
    if edge == win.gap() - 1 {
        edge = win.sx as i32 + 1;
    }

    let top = yoff;
    let bottom = yoff.wrapping_add(sy as i32);

    window_pane_choose_best(panes.iter().filter(|next| {
        let (xoff, yoff, sx, sy) = next.full;
        if next.id == me.id {
            return false;
        }
        if xoff.wrapping_add(sx as i32).wrapping_add(win.gap()) != edge {
            return false;
        }
        let end = yoff.wrapping_add(sy as i32).wrapping_sub(1);
        spans_touch(yoff, end, top, bottom)
    }))
}

/// Find the pane directly to the right of another.
fn find_right(win: &WindowFacts, me: &PaneGeometry, panes: &[PaneGeometry]) -> Option<PaneId> {
    let (xoff, _yoff, sx, _sy) = me.full;

    let mut edge = xoff.wrapping_add(sx as i32).wrapping_add(win.gap());
    if edge >= win.sx as i32 {
        edge = win.gap() - 1;
    }

    // The span of the pane itself, without its scrollbar (as C).
    let top = me.yoff;
    let bottom = top.wrapping_add(me.sy as i32);

    window_pane_choose_best(panes.iter().filter(|next| {
        let (xoff, yoff, _sx, sy) = next.full;
        if next.id == me.id {
            return false;
        }
        if xoff != edge {
            return false;
        }
        let end = yoff.wrapping_add(sy as i32).wrapping_sub(1);
        spans_touch(yoff, end, top, bottom)
    }))
}

/// Find a pane next to another with `find`: the facts of the window, the geometry of the pane and
/// the geometry of all the panes of its window, in list order. None if the pane is gone.
fn window_pane_find_next_to(
    wp: PaneId,
    find: fn(&WindowFacts, &PaneGeometry, &[PaneGeometry]) -> Option<PaneId>,
) -> Option<PaneId> {
    let w = pane_window_id(wp)?;
    let win = window_facts(w)?;
    let me = pane_geometry_in(wp, &win)?;
    let panes: Vec<PaneGeometry> = window_pane_ids_of(w, PaneList::Panes)
        .into_iter()
        .filter_map(|id| pane_geometry_in(id, &win))
        .collect();
    find(&win, &me, &panes)
}

/// Find the pane directly above another.
pub fn window_pane_find_up_id(wp: PaneId) -> Option<PaneId> {
    window_pane_find_next_to(wp, find_up)
}

/// Find the pane directly below another.
pub fn window_pane_find_down_id(wp: PaneId) -> Option<PaneId> {
    window_pane_find_next_to(wp, find_down)
}

/// Find the pane directly to the left of another.
pub fn window_pane_find_left_id(wp: PaneId) -> Option<PaneId> {
    window_pane_find_next_to(wp, find_left)
}

/// Find the pane directly to the right of another.
pub fn window_pane_find_right_id(wp: PaneId) -> Option<PaneId> {
    window_pane_find_next_to(wp, find_right)
}

/// One of the three lists of panes of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneList {
    /// The panes in list order (the order of the pane indexes).
    Panes,
    /// The panes in z order, the top pane first.
    ZIndex,
    /// The stack of the last used panes, the last used pane first.
    LastPanes,
}

/// Where `pane_list_insert` puts a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneListPos {
    Head,
    Tail,
    /// Before this pane (at the tail if it is not in the list).
    Before(PaneId),
    /// After this pane (at the tail if it is not in the list).
    After(PaneId),
}

/// A pane in a list of panes of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneItem {
    pub id: PaneId,
}

impl window {
    fn pane_list(&self, list: PaneList) -> &Vec<PaneItem> {
        match list {
            PaneList::Panes => &self.panes,
            PaneList::ZIndex => &self.z_index,
            PaneList::LastPanes => &self.last_panes,
        }
    }

    fn pane_list_mut(&mut self, list: PaneList) -> &mut Vec<PaneItem> {
        match list {
            PaneList::Panes => &mut self.panes,
            PaneList::ZIndex => &mut self.z_index,
            PaneList::LastPanes => &mut self.last_panes,
        }
    }
}

/// Run `f` on a list of panes of a live or closed window. None if the window is gone.
fn with_pane_list<R>(w: WindowId, list: PaneList, f: impl FnOnce(&[PaneItem]) -> R) -> Option<R> {
    with_state(|st| st.windows.with_any(w, |w| f(w.pane_list(list))))
}

/// Insert a pane in a list of a window. A pane is in a list once: an old place of it goes first.
/// A `Before` or `After` pane that is not in the list gives the tail. Nothing happens if the
/// window is gone.
pub fn pane_list_insert(w: WindowId, list: PaneList, pos: PaneListPos, wp: PaneId) {
    pane_lists_changed();
    with_state(|st| {
        // A pane that is not in the table cannot be in a list.
        if !st.panes.contains_any(wp) {
            return;
        }
        st.windows.with_mut_any(w, |w| {
            let v = w.pane_list_mut(list);
            v.retain(|i| i.id != wp);
            let at = match pos {
                PaneListPos::Head => 0,
                PaneListPos::Tail => v.len(),
                PaneListPos::Before(other) => {
                    v.iter().position(|i| i.id == other).unwrap_or(v.len())
                }
                PaneListPos::After(other) => v
                    .iter()
                    .position(|i| i.id == other)
                    .map_or(v.len(), |p| p + 1),
            };
            v.insert(at, PaneItem { id: wp });
        });
    });
}

/// Take a pane out of a list of a window (nothing happens if it is not in the list). True if it
/// was in the list.
pub fn pane_list_remove(w: WindowId, list: PaneList, wp: PaneId) -> bool {
    pane_lists_changed();
    with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            let v = w.pane_list_mut(list);
            let n = v.len();
            v.retain(|i| i.id != wp);
            v.len() != n
        })
    })
    .unwrap_or(false)
}

/// Put `new` in the place of `old` in a list of a window, and take `old` out. Nothing happens if
/// `old` is not in the list.
pub fn pane_list_replace(w: WindowId, list: PaneList, old: PaneId, new: PaneId) {
    pane_lists_changed();
    with_state(|st| {
        if !st.panes.contains_any(new) {
            return;
        }
        st.windows.with_mut_any(w, |w| {
            let v = w.pane_list_mut(list);
            if let Some(pos) = v.iter().position(|i| i.id == old) {
                v[pos] = PaneItem { id: new };
                // `new` is in the list once.
                let mut seen = false;
                v.retain(|i| i.id != new || !std::mem::replace(&mut seen, true));
            }
        });
    });
}

/// The first pane of a list of a window.
pub fn pane_list_first(w: WindowId, list: PaneList) -> Option<PaneItem> {
    with_pane_list(w, list, |v| v.first().copied()).flatten()
}

/// The last pane of a list of a window.
pub fn pane_list_last(w: WindowId, list: PaneList) -> Option<PaneItem> {
    with_pane_list(w, list, |v| v.last().copied()).flatten()
}

/// The pane after (`forward`) or before a pane in a list of a window.
pub fn pane_list_neighbour(
    w: WindowId,
    list: PaneList,
    wp: PaneId,
    forward: bool,
) -> Option<PaneItem> {
    with_pane_list(w, list, |v| {
        let pos = v.iter().position(|i| i.id == wp)?;
        if forward {
            v.get(pos + 1).copied()
        } else {
            pos.checked_sub(1).and_then(|p| v.get(p)).copied()
        }
    })
    .flatten()
}

/// True if a list of a window has no panes (or the window is gone).
pub fn pane_list_is_empty(w: WindowId, list: PaneList) -> bool {
    with_pane_list(w, list, <[PaneItem]>::is_empty).unwrap_or(true)
}

/// The panes before and after a pane in the list of panes of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneNeighbours {
    prev: Option<PaneId>,
    next: Option<PaneId>,
}

/// The neighbours of a pane in the list of panes of a window, to read after the pane left the list
/// (C reads the links of a removed list entry).
pub fn pane_neighbours(w: WindowId, wp: PaneId) -> PaneNeighbours {
    PaneNeighbours {
        prev: pane_list_neighbour(w, PaneList::Panes, wp, false).map(|i| i.id),
        next: pane_list_neighbour(w, PaneList::Panes, wp, true).map(|i| i.id),
    }
}

/// A list of pane IDs (of a live or closed window) for `IdWalk`. Each step asks the window again,
/// so the body of a loop can change the list.
#[derive(Clone, Copy)]
struct PaneIds {
    w: WindowId,
    list: PaneList,
    /// Walk from the end.
    rev: bool,
}

impl IdList for PaneIds {
    type Id = PaneItem;

    fn first(&self) -> Option<PaneItem> {
        if self.rev {
            pane_list_last(self.w, self.list)
        } else {
            pane_list_first(self.w, self.list)
        }
    }

    fn after(&self, item: PaneItem) -> Option<PaneItem> {
        pane_list_neighbour(self.w, self.list, item.id, !self.rev)
    }

    fn contains(&self, item: PaneItem) -> bool {
        with_pane_list(self.w, self.list, |v| v.iter().any(|i| i.id == item.id)) == Some(true)
    }

    /// The same step as the default, with one read of the list.
    fn advance(&self, cur: PaneItem, next: PaneItem) -> Option<(PaneItem, Option<PaneItem>)> {
        with_pane_list(self.w, self.list, |v| {
            let at = |item: PaneItem| v.iter().position(|i| i.id == item.id);
            let after = |p: usize| {
                if self.rev {
                    p.checked_sub(1)
                } else {
                    Some(p + 1).filter(|&q| q < v.len())
                }
            };
            let p = at(next).or_else(|| at(cur).and_then(after))?;
            Some((v[p], after(p).map(|q| v[q])))
        })
        .flatten()
    }
}

/// A walk over one of the pane lists of a window. The walk has the next pane before the body of a
/// loop runs, so the body can remove the current pane (see `IdWalk`). `rev` walks the same list
/// from its other end.
pub(crate) struct PaneWalk {
    ids: PaneIds,
    mode: WalkMode,
    copy: WalkCopy,
    /// The walk that asks, in the mode `Ask`.
    ask: Option<IdWalk<PaneIds>>,
}

/// The most panes that a walk copies at its first step.
const WALK_COPY: usize = 12;

thread_local! {
    /// Counts the changes of the lists of panes (every `pane_list_*` call that writes). A walk
    /// that copied a list knows from it that the copy is still the list.
    static PANE_LIST_CHANGES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn pane_lists_changed() {
    PANE_LIST_CHANGES.set(PANE_LIST_CHANGES.get().wrapping_add(1));
}

/// A copy of a list of panes (their IDs) that a walk made at its first step.
struct WalkCopy {
    changes: u64,
    len: usize,
    /// The number of panes given so far.
    at: usize,
    /// The walk gave its last pane (it never starts again).
    done: bool,
    items: [PaneItem; WALK_COPY],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WalkMode {
    /// No step yet.
    Fresh,
    /// The list was short: the steps read the copy while no list changed.
    Copy,
    /// A list changed (or is long): each step asks the window again (see `IdWalk`).
    Ask,
}

impl PaneWalk {
    fn new(ids: PaneIds) -> Self {
        Self {
            ids,
            mode: WalkMode::Fresh,
            copy: WalkCopy {
                changes: 0,
                len: 0,
                at: 0,
                done: false,
                items: [PaneItem { id: PaneId(0) }; WALK_COPY],
            },
            ask: None,
        }
    }

    /// Read the list for the first step: copy it if it is short, else ask at each step.
    fn first_step(&mut self) {
        let ids = self.ids;
        let c = &mut self.copy;
        let copied = with_pane_list(ids.w, ids.list, |v| {
            if v.len() > WALK_COPY {
                return false;
            }
            c.changes = PANE_LIST_CHANGES.get();
            c.len = v.len();
            c.items[..v.len()].copy_from_slice(v);
            if ids.rev {
                c.items[..v.len()].reverse();
            }
            true
        });
        // A window that is gone has no pane: the walk that asks finds none.
        if copied == Some(true) {
            self.mode = WalkMode::Copy;
        } else {
            self.mode = WalkMode::Ask;
            self.ask = Some(IdWalk::new(ids));
        }
    }
}

impl PaneWalk {
    /// The next pane of the walk.
    fn next_item(&mut self) -> Option<PaneItem> {
        if self.mode == WalkMode::Fresh {
            self.first_step();
        }
        if self.mode == WalkMode::Copy {
            let c = &mut self.copy;
            if c.done {
                return None;
            }
            if c.changes == PANE_LIST_CHANGES.get() {
                let item = c.items[..c.len].get(c.at).copied();
                c.at += usize::from(item.is_some());
                c.done = item.is_none();
                return item;
            }
            // A list changed: go on from the pane given last, with the pane after it as the next.
            let next = c.items[..c.len].get(c.at).copied();
            self.ask = Some(match c.at.checked_sub(1) {
                Some(last) => IdWalk::resume(self.ids, c.items[last], next),
                None => IdWalk::new(self.ids),
            });
            self.mode = WalkMode::Ask;
        }
        self.ask.as_mut()?.next()
    }
}

/// A walk over one of the pane lists of a window that gives the ID of each pane: the same walk as
/// `PaneWalk`, with the same steps.
pub(crate) struct PaneIdWalk(PaneWalk);

impl PaneIdWalk {
    /// The same panes from the other end of the list.
    pub fn rev(self) -> PaneIdWalk {
        PaneIdWalk(PaneWalk::new(PaneIds {
            rev: !self.0.ids.rev,
            ..self.0.ids
        }))
    }
}

impl Iterator for PaneIdWalk {
    type Item = PaneId;

    fn next(&mut self) -> Option<PaneId> {
        self.0.next_item().map(|i| i.id)
    }
}

/// The IDs of the panes of a window in list order. The walk has the next pane before the body of a
/// loop runs, so the body can remove the current pane (see `IdWalk`).
pub fn window_pane_ids(w: WindowId) -> PaneIdWalk {
    PaneIdWalk(PaneWalk::new(PaneIds {
        w,
        list: PaneList::Panes,
        rev: false,
    }))
}

/// The IDs of the panes of a window in z order, the top pane first: the same walk as
/// `window_pane_ids`.
pub fn window_z_pane_ids(w: WindowId) -> PaneIdWalk {
    PaneIdWalk(PaneWalk::new(PaneIds {
        w,
        list: PaneList::ZIndex,
        rev: false,
    }))
}

/// The pane over a pane in the z order of its window `w`, if there is one.
pub fn window_pane_z_prev_id(w: WindowId, wp: PaneId) -> Option<PaneId> {
    pane_list_neighbour(w, PaneList::ZIndex, wp, false).map(|i| i.id)
}

/// Put a pane on the top of the stack of the last panes of a window, and mark it as visited.
pub fn window_pane_stack_push_id(w: WindowId, wp: PaneId) {
    window_pane_stack_remove_id(w, wp);
    pane_list_insert(w, PaneList::LastPanes, PaneListPos::Head, wp);
    with_state(|st| {
        st.panes
            .with_mut_any(wp, |p| p.flags |= window_pane_flags::PANE_VISITED)
    });
}

/// Take a pane out of the stack of the last panes of a window if it is marked as visited. The
/// mark is the pane's own: C takes the entry out of the list that holds it, whichever head is
/// given (swap-pane between windows leaves a pane in the stack of its old window). So if the
/// pane is not in the stack of `w`, it leaves the stack of the window that holds it.
pub fn window_pane_stack_remove_id(w: WindowId, wp: PaneId) {
    let visited = with_state(|st| {
        st.panes
            .with_any(wp, |p| p.flags.intersects(window_pane_flags::PANE_VISITED))
    });
    if visited == Some(true) {
        if !pane_list_remove(w, PaneList::LastPanes, wp) {
            for o in all_window_ids().collect::<Vec<_>>() {
                if pane_list_remove(o, PaneList::LastPanes, wp) {
                    break;
                }
            }
        }
        with_state(|st| {
            st.panes
                .with_mut_any(wp, |p| p.flags &= !window_pane_flags::PANE_VISITED)
        });
    }
}

/// Respawn: take the first pane out of the list of panes, free the layout, destroy all the other
/// panes, and put the first pane at the head again. Gives the first pane, or none if the window
/// is gone or has none (then nothing else happens).
pub fn window_respawn_first_pane_id(w: WindowId) -> Option<PaneId> {
    // A window that is not live has no respawn.
    if !with_state(|st| st.windows.contains(w)) {
        return None;
    }
    let wp0 = pane_list_first(w, PaneList::Panes)?.id;
    pane_list_remove(w, PaneList::Panes, wp0);

    layout_free(w, false);
    window_destroy_panes_id(w);

    pane_list_insert(w, PaneList::Panes, PaneListPos::Head, wp0);
    Some(wp0)
}

/// Clear the alert flags of the window of a winlink, and of all the winlinks that show it. A
/// winlink that had a flag has its session redrawn.
pub fn winlink_clear_flags_id(wl: WinlinkId) {
    let window = with_state(|st| {
        st.winlinks
            .with(wl, |x| x.window_ref.as_ref().map(Held::id))
    });
    let Some(window) = window.flatten() else {
        return;
    };

    with_state(|st| {
        st.windows
            .with_mut_any(window, |w| w.flags &= !WINDOW_ALERTFLAGS)
    });
    for id in window_winlink_ids(window) {
        let session = with_state(|st| {
            st.winlinks.with_mut(id, |x| {
                x.flags.intersects(WINLINK_ALERTFLAGS).then(|| {
                    x.flags &= !WINLINK_ALERTFLAGS;
                    x.session_id
                })
            })
        });
        if let Some(Some(Some(session))) = session {
            server_status_session_id(session);
        }
    }
}

/// Shuffle window indexes up: make room at the index of a winlink (`before`), or after it, by
/// moving the winlinks from there up by one to the first free index. It gives the index that is
/// free now, or -1 if there is no winlink, or no free index.
pub fn winlink_shuffle_up_id(s: SessionId, wl: Option<WinlinkId>, before: bool) -> i32 {
    let Some(wl) = wl else {
        return -1;
    };
    let Some(wl_idx) = with_state(|st| st.winlinks.with(wl, |x| x.idx)) else {
        return -1;
    };
    if wl_idx == i32::MAX {
        return -1;
    }
    let idx = if before { wl_idx } else { wl_idx + 1 };

    with_state(|st| {
        st.sessions.with_mut_any(s, |s| {
            // Find the next free index; last reaches INT_MAX if there is none.
            let mut last = idx;
            while last < i32::MAX {
                if index_at(&s.windows, last).is_none() {
                    break;
                }
                last += 1;
            }
            if last == i32::MAX {
                return -1;
            }

            // Move everything from last - 1 to idx up a bit.
            while last > idx {
                if let Some(id) = index_at(&s.windows, last - 1) {
                    s.windows.remove(&(last - 1));
                    st.winlinks.with_mut(id, |x| x.idx += 1);
                    s.windows.insert(last, id);
                }
                last -= 1;
            }

            idx
        })
    })
    .unwrap_or(-1)
}

/// Start to read the standard input of the client of an item into a pane (`split-window -I`,
/// `display-message -I`). Err is a cause for the user. False means nothing is read (the client has
/// no terminal to read from, or the item has no client), and the caller goes on. True means the
/// read has started, and the item continues when it ends.
pub fn window_pane_start_input_id(wp: PaneId, item: CmdqItemId) -> Result<bool, String> {
    let Some(empty) = with_state(|st| {
        st.panes
            .with(wp, |p| p.flags.intersects(window_pane_flags::PANE_EMPTY))
    }) else {
        return Ok(false);
    };
    if !empty {
        return Err("pane is not empty".to_string());
    }
    // From the configuration file there is no client to read from (C dereferences it).
    let Some(c) = cmdq_get_client_id(item) else {
        return Ok(false);
    };
    match client_flags_and_session(c) {
        Some((flags, None)) if !flags.intersects(client_flag::DEAD | client_flag::EXITED) => (),
        _ => return Ok(false),
    }

    let file: Rc<std::cell::Cell<Option<FileId>>> = Rc::new(std::cell::Cell::new(None));
    let handler_file = Rc::clone(&file);
    let mut held = Some(Held::new(c, "window_pane_start_input_id"));
    let handler: FileHandler = Box::new(move |event| {
        let (call, done) = match event {
            FileEvent::Read(call) => (call, false),
            FileEvent::Done(call) => (call, true),
            FileEvent::Check(_) => return,
        };
        let alive = with_state(|st| st.panes.contains(wp));
        let file = handler_file.get();
        if file.is_some() && !alive {
            with_state(|st| {
                st.clients.with_mut_any(c, |c| {
                    c.retval = 1;
                    c.flags |= client_flag::EXIT;
                })
            });
        }
        if file.is_none() || done || call.error != 0 {
            cmdq_continue_id(item);
            drop(held.take());
        } else if let Some(id) = file
            && !alive
        {
            file_cancel_id(id);
        } else {
            let len = call.buffer.len();
            let data = call.buffer.data();
            input_parse_buffer(wp, data);
            call.buffer.drain(len);
        }
    });
    file.set(file_read_path(Some(c), b"-", Some(handler)));
    Ok(true)
}

thread_local! {
    /// The buffer that `window_pane_with_new_data` copies the new data to.
    static NEW_DATA: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
}

/// The most that `NEW_DATA` keeps between two reads of a pane.
const NEW_DATA_KEEP: usize = 1 << 20;

/// Give `f` the new data of a live pane (what the offset of the pane has not used), and then mark
/// it as used. The time of the last output is set if there is data. A pane that is gone, or that
/// has no event, has no data.
pub fn window_pane_with_new_data(id: PaneId, f: impl FnOnce(&[u8])) {
    // The data is copied in a scope and `f` runs outside it: the parser reads and writes the
    // table, and the pane can go while it runs. The buffer is the one of the last call: a read
    // allocates only when it is longer than the reads before. A call that runs inside `f` finds
    // the buffer empty and makes its own.
    let mut data = NEW_DATA.take();
    data.clear();
    let found = with_state(|s| {
        s.panes.with_mut(id, |p| {
            let input = p.event.as_ref()?.input();
            let new_data = input
                .data()
                .get(p.offset.used - p.base_offset..)
                .unwrap_or_default();
            if !new_data.is_empty() {
                p.last_output_time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as time_t);
            }
            data.extend_from_slice(new_data);
            Some(())
        })
    })
    .flatten();
    if found.is_none() {
        NEW_DATA.set(data);
        return;
    }
    let new_size = data.len();
    f(&data);
    // A buffer that a large read made is not kept.
    if data.capacity() <= NEW_DATA_KEEP {
        NEW_DATA.set(data);
    }
    // The pane can be gone after `f`: then there is nothing to mark.
    with_state(|s| {
        s.panes.with_mut(id, |p| {
            let len = p.event.as_ref().map_or(0, |event| event.input().len());
            let used = p.offset.used - p.base_offset;
            p.offset.used += new_size.min(len.saturating_sub(used));
        })
    });
}

/// Give `f` the new data of a pane for an offset (what the offset has not used), and give back
/// what `f` gives. None if the pane is gone. A pane that has no event (its pty is closed) has no
/// data: `f` gets an empty slice. The caller keeps the offset (`PaneBuffer::advance` gives the next
/// one). `f` runs in a scope of the table of panes: it calls no server code.
pub fn window_pane_get_new_data_id<R>(
    id: PaneId,
    wpo: window_pane_offset,
    f: impl FnOnce(&[u8]) -> R,
) -> Option<R> {
    with_state(|s| {
        s.panes.with_any(id, |p| {
            let Some(event) = p.event.as_ref() else {
                return f(&[]);
            };
            let input = event.input();
            let new_data = input
                .data()
                .get(wpo.used - p.base_offset..)
                .unwrap_or_default();
            f(new_data)
        })
    })
}

/// What the code of a control client needs of the buffer of a pane, read in one scope: the offset
/// of the pane, its window, the start of the buffer in the offsets (`base_offset`) and the length of
/// the input (0 for a pane that has no event).
#[derive(Clone, Copy)]
pub struct PaneBuffer {
    pub offset: window_pane_offset,
    pub window: Option<WindowId>,
    base: usize,
    len: usize,
}

impl PaneBuffer {
    /// The size of the new data for an offset. An offset that is behind the start of the buffer or
    /// after its end has none (C reads outside the buffer there).
    pub fn new_size(&self, wpo: window_pane_offset) -> usize {
        self.len.saturating_sub(wpo.used.wrapping_sub(self.base))
    }

    /// Mark up to `size` bytes of the new data as used in an offset. The size is cut to what the
    /// buffer still has after the offset. An offset that is behind the start of the buffer (a paused
    /// pane that the server cut the buffer after) wraps, as in C: the offset goes to the end of the
    /// buffer.
    pub fn advance(&self, wpo: &mut window_pane_offset, size: usize) {
        let used = wpo.used.wrapping_sub(self.base);
        wpo.used = wpo.used.wrapping_add(size.min(self.len.wrapping_sub(used)));
    }
}

/// The buffer of a pane, live or closed. None if the pane is gone.
pub fn window_pane_buffer(id: PaneId) -> Option<PaneBuffer> {
    with_state(|s| {
        s.panes.with_any(id, |p| PaneBuffer {
            offset: p.offset,
            window: p.window_id,
            base: p.base_offset,
            len: p.event.as_ref().map_or(0, |event| event.input().len()),
        })
    })
}

/// Set the cursor of the screen that a pane shows to the default of its options, or to the copy
/// mode cursor of its window in copy and view mode (the options are read first). Do nothing if the
/// pane is gone.
pub fn window_pane_default_cursor_id(id: PaneId) {
    // The options are read before the screen is borrowed: the screen can be in the pane.
    let cursor = if window_pane_mode_id(id) == WINDOW_PANE_NO_MODE {
        screen_default_cursor(OptionsOwner::Pane(id))
    } else {
        pane_window_id(id).and_then(screen_copy_cursor)
    };
    let Some(cursor) = cursor else {
        return;
    };
    with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            window_pane_with_shown_screen_mut(p, |s| screen_apply_default_cursor(s, cursor));
        })
    });
}

/// What the scrollbar functions need of a pane and of its window, read in one scope by
/// `scrollbar_facts`.
#[derive(Clone, Copy)]
struct ScrollbarFacts {
    /// The pane shows its alternate screen: it has no scrollbar.
    alternate: bool,
    /// Is the window zoomed?
    zoomed: bool,
    /// The active pane of the window.
    active: Option<PaneId>,
    /// The option `pane-scrollbars` of the window (see `window.sb`).
    sb: i32,
    /// Is the auto-hide scrollbar of the pane shown now?
    auto_visible: bool,
}

/// Read what the scrollbar functions need. None if the pane or its window is gone.
fn scrollbar_facts(id: PaneId) -> Option<ScrollbarFacts> {
    let (alternate, auto_visible, w) = with_state(|st| {
        st.panes.with_any(id, |p| {
            (p.base.saved_grid.is_some(), p.sb_auto_visible, p.window_id)
        })
    })?;
    with_state(|st| {
        st.windows.with_any(w?, |win| ScrollbarFacts {
            alternate,
            zoomed: win.flags.intersects(window_flag::ZOOMED),
            active: win.active_id,
            sb: win.sb,
            auto_visible,
        })
    })
}

impl ScrollbarFacts {
    /// Is the scrollbar of the pane `id` shown, or does it show when a mode starts?
    fn shows(&self, id: PaneId) -> bool {
        if self.alternate {
            return false;
        }
        if self.zoomed && self.active.is_some_and(pane_mode_hides_scrollbars) {
            return false;
        }
        self.sb == PANE_SCROLLBARS_ALWAYS
            || self.sb == PANE_SCROLLBARS_AUTOHIDE
            || (self.sb == PANE_SCROLLBARS_MODAL && window_pane_mode_id(id) != WINDOW_PANE_NO_MODE)
    }

    /// Is the scrollbar a modal or auto-hide one (so it hides again after a timeout)?
    fn auto_hide(&self) -> bool {
        self.sb == PANE_SCROLLBARS_MODAL || self.sb == PANE_SCROLLBARS_AUTOHIDE
    }
}

/// Does the scrollbar take space from the pane? Only a scrollbar that is always on does: an
/// auto-hide or modal scrollbar is drawn over the pane.
pub fn window_pane_scrollbar_reserve_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && f.sb == PANE_SCROLLBARS_ALWAYS)
}

/// Is the scrollbar drawn over the pane (it can be hidden) rather than beside it?
pub fn window_pane_scrollbar_overlay_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && f.auto_hide())
}

/// Is the scrollbar drawn now? An auto-hide scrollbar is drawn only while it is shown.
pub fn window_pane_scrollbar_visible_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && (!f.auto_hide() || f.auto_visible))
}

/// Is an overlay scrollbar drawn over the pane now?
pub fn window_pane_scrollbar_overlay_visible_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && f.auto_hide() && f.auto_visible)
}

/// The timer of an auto-hide scrollbar ended: hide it (`arg` has the ID of the pane in the bits,
/// see `id_bits`). A pane that is gone does nothing.
extern "C-unwind" fn window_pane_scrollbar_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    window_pane_scrollbar_hide_id(id_from_bits(arg));
}

/// The visibility of an auto-hide scrollbar changed: the scene and the pane must be redrawn.
fn window_pane_scrollbar_redraw_visibility(id: PaneId) {
    let Some(w) = with_state(|st| st.panes.with_any(id, |p| p.window_id)).flatten() else {
        return;
    };
    with_state(|st| {
        st.windows.with_mut_any(w, redraw_invalidate_scene);
        st.panes
            .with_mut_any(id, |p| p.flags |= window_pane_flags::PANE_REDRAW);
    });
    server_redraw_window_id(w);
}

/// Start the timer that hides an auto-hide scrollbar.
pub fn window_pane_scrollbar_start_timer_id(id: PaneId) {
    let Some(f) = scrollbar_facts(id) else {
        return;
    };
    if !f.auto_hide() || !f.auto_visible {
        return;
    }
    with_state(|st| {
        let Some(w) = st.panes.with_any(id, |p| p.window_id).flatten() else {
            return;
        };
        let delay = st.windows.with_any(w, |win| {
            win.options
                .as_ref()
                .map(|o| options_get_number___::<u32>(o, "pane-scrollbars-timeout"))
        });
        let Some(Some(delay)) = delay else {
            return;
        };
        let delay = u64::from(delay);
        let tv = timeval {
            tv_sec: (delay / 1000) as _,
            tv_usec: ((delay % 1000) * 1000) as _,
        };
        st.panes.with_any(id, |p| {
            p.sb_auto_timer.del();
            p.sb_auto_timer.add(Some(&tv));
        });
    });
}

/// Show an auto-hide scrollbar, and hide it again after the timeout if `start_timer` is true.
pub fn window_pane_scrollbar_show_id(id: PaneId, start_timer: bool) {
    let Some(f) = scrollbar_facts(id) else {
        return;
    };
    if !f.auto_hide() || !f.shows(id) {
        return;
    }
    with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            p.sb_auto_visible = true;
            p.sb_auto_timer.del();
        })
    });
    if start_timer {
        window_pane_scrollbar_start_timer_id(id);
    }
    if !f.auto_visible {
        window_pane_scrollbar_redraw_visibility(id);
    }
}

/// Hide an auto-hide scrollbar now.
pub fn window_pane_scrollbar_hide_id(id: PaneId) {
    let was_visible = with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            p.sb_auto_timer.del();
            std::mem::replace(&mut p.sb_auto_visible, false)
        })
    });
    if was_visible == Some(true) {
        window_pane_scrollbar_redraw_visibility(id);
    }
}

/// Ask for a redraw of the scrollbar of a pane, if it has one.
pub fn window_pane_scrollbar_redraw_id(id: PaneId) {
    let Some(f) = scrollbar_facts(id) else {
        return;
    };
    if !f.shows(id) || (f.auto_hide() && !f.auto_visible) {
        return;
    }
    // An overlay scrollbar is drawn over the pane: the pane is redrawn with it.
    let flag = if f.auto_hide() {
        window_pane_flags::PANE_REDRAW
    } else {
        window_pane_flags::PANE_REDRAWSCROLLBAR
    };
    with_state(|st| st.panes.with_mut_any(id, |p| p.flags |= flag));
}

/// The mode of the pane for the old code: `WINDOW_PANE_NO_MODE`, or `WINDOW_PANE_COPY_MODE` or
/// `WINDOW_PANE_VIEW_MODE` for the first mode of the pane.
pub fn window_pane_mode_id(id: PaneId) -> i32 {
    match pane_first_mode(id) {
        Some((mode, _)) if mode.addr() == (&raw const WINDOW_COPY_MODE).addr() => {
            WINDOW_PANE_COPY_MODE
        }
        Some((mode, _)) if mode.addr() == (&raw const WINDOW_VIEW_MODE).addr() => {
            WINDOW_PANE_VIEW_MODE
        }
        _ => WINDOW_PANE_NO_MODE,
    }
}

/// Tell the first mode of a pane that the styles of the pane changed, if the mode wants to know.
pub fn window_pane_mode_style_changed_id(id: PaneId) {
    let Some(first) = window_pane_mode_first_id(id) else {
        return;
    };
    let Some((mode, mode_id)) = with_state(|st| st.modes.with_any(first, |wme| (wme.mode, wme.id)))
    else {
        return;
    };
    if let Some(style_changed) = mode.ops.style_changed {
        style_changed(mode_id);
    }
}

/// Let the first mode of a pane update itself (before a redraw), if the mode has an update
/// function.
pub fn window_pane_mode_update_id(id: PaneId) {
    let Some(first) = window_pane_mode_first_id(id) else {
        return;
    };
    let Some((mode, mode_id)) = with_state(|st| st.modes.with_any(first, |wme| (wme.mode, wme.id)))
    else {
        return;
    };
    if let Some(update) = mode.ops.update {
        update(mode_id);
    }
}

/// The name of the key table of a mode, or none if the mode has no key table or is gone.
pub fn window_mode_key_table_id(mode: ModeId) -> Option<&'static CStr> {
    let (mode, id) = with_state(|st| st.modes.with_any(mode, |wme| (wme.mode, wme.id)))?;
    Some((mode.ops.key_table?)(id))
}

/// Does a mode take commands (`send-keys -X`)? False if the mode is gone.
pub fn window_mode_has_command_id(mode: ModeId) -> bool {
    with_state(|st| {
        st.modes
            .with_any(mode, |wme| wme.mode.ops.command.is_some())
    }) == Some(true)
}

/// Run a command of a mode. Do nothing if the mode takes no commands, or is gone.
pub fn window_mode_command_id(
    mode: ModeId,
    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    args: &args,
    m: Option<&mouse_event>,
) {
    let Some((mode, id)) = with_state(|st| st.modes.with_any(mode, |wme| (wme.mode, wme.id)))
    else {
        return;
    };
    if let Some(command) = mode.ops.command {
        command(id, c, s, wl, args, m);
    }
}

/// Run `f` on the backing screen of a mode, if the mode has one that differs from the screen of the
/// pane (the mode has `get_screen` and it gives one). `f` calls no server code.
fn window_mode_with_backing_screen(mode: ModeId, f: &mut dyn FnMut(&mut screen)) {
    if let Some(get_screen) = window_mode_static(mode).and_then(|ms| ms.ops.get_screen) {
        get_screen(mode, f);
    }
}

/// What a client reports (its background, its foreground and its theme), if it is attached and
/// shows the window.
fn client_colours_for(c: ClientId, w: WindowId) -> Option<(i32, i32, client_theme)> {
    let (flags, s, bg, fg, theme) = with_state(|st| {
        st.clients.with(c, |c| {
            (
                c.flags,
                client_session_id(c),
                c.tty.bg,
                c.tty.fg,
                c.tty.theme,
            )
        })
    })?;
    if flags.intersects(CLIENT_UNATTACHEDFLAGS) {
        return None;
    }
    session_has_window(s?, w).then_some((bg, fg, theme))
}

/// Is any client a control mode client?
fn control_client_exists() -> bool {
    all_client_ids().any(|c| {
        with_state(|st| {
            st.clients
                .with(c, |c| c.flags.intersects(client_flag::CONTROL))
        }) == Some(true)
    })
}

/// The default colours of a pane, from its style (only the colours of the cell are set), or None
/// if the pane is gone.
pub fn window_pane_default_colours_id(id: PaneId) -> Option<grid_cell> {
    let (fg, bg, _) = tty_default_colours(id)?;
    Some(grid_cell {
        fg,
        bg,
        ..GRID_DEFAULT_CELL
    })
}

/// Get the background colour of a pane: from a control client, the style of the pane or a client.
pub fn window_pane_get_bg_id(id: PaneId) -> i32 {
    let mut c = window_pane_get_bg_control_client_id(id);
    if c == -1 {
        let Some(defaults) = window_pane_default_colours_id(id) else {
            return -1;
        };
        if COLOUR_DEFAULT(defaults.bg) {
            c = window_get_bg_client_id(id);
        } else {
            c = defaults.bg;
        }
    }
    c
}

/// Get a client with a background for the pane.
pub fn window_get_bg_client_id(id: PaneId) -> i32 {
    let Some(w) = pane_window_id(id) else {
        return -1;
    };
    all_client_ids()
        .filter_map(|c| client_colours_for(c, w))
        .map(|(bg, _, _)| bg)
        .find(|&bg| bg != -1)
        .unwrap_or(-1)
}

/// If any control mode client exists that has provided a bg color, return it. Otherwise, return -1.
pub fn window_pane_get_bg_control_client_id(id: PaneId) -> i32 {
    match with_state(|st| st.panes.with_any(id, |p| p.control_bg)) {
        Some(bg) if bg != -1 && control_client_exists() => bg,
        _ => -1,
    }
}

/// Get a client with a foreground for the pane. There isn't much to choose between them so just
/// use the first.
pub fn window_pane_get_fg_id(id: PaneId) -> i32 {
    let Some(w) = pane_window_id(id) else {
        return -1;
    };
    all_client_ids()
        .filter_map(|c| client_colours_for(c, w))
        .map(|(_, fg, _)| fg)
        .find(|&fg| fg != -1)
        .unwrap_or(-1)
}

/// If any control mode client exists that has provided a fg color, return it. Otherwise, return -1.
pub fn window_pane_get_fg_control_client_id(id: PaneId) -> i32 {
    match with_state(|st| st.panes.with_any(id, |p| p.control_fg)) {
        Some(fg) if fg != -1 && control_client_exists() => fg,
        _ => -1,
    }
}

/// Get the theme of a pane: from its background colour or else from the clients that show it.
pub fn window_pane_get_theme_id(id: PaneId) -> client_theme {
    let Some(w) = pane_window_id(id) else {
        return client_theme::THEME_UNKNOWN;
    };
    let mut found_light = false;
    let mut found_dark = false;

    // Prefer a theme reported by an attached client with mode 2031 or DSR 996: the terminal
    // knows its own light or dark mode.
    for (_, _, theme) in all_client_ids().filter_map(|c| client_colours_for(c, w)) {
        match theme {
            client_theme::THEME_LIGHT => found_light = true,
            client_theme::THEME_DARK => found_dark = true,
            client_theme::THEME_UNKNOWN => (),
        }
    }

    if found_dark && !found_light {
        client_theme::THEME_DARK
    } else if found_light && !found_dark {
        client_theme::THEME_LIGHT
    } else {
        // Otherwise guess from the pane background colour, for terminals which do not report
        // a theme themselves.
        colour_totheme(window_pane_get_bg_id(id))
    }
}

/// Fire the hook of a pane that became visible or invisible on the clients. True if it did.
pub fn window_pane_update_visible(id: PaneId) -> bool {
    let visible = with_state(|st| {
        st.panes.with_mut(id, |p| {
            let visible = p.visible_scenes != 0;
            if p.flags.intersects(window_pane_flags::PANE_DESTROYED)
                || visible == p.flags.intersects(window_pane_flags::PANE_VISIBLE)
            {
                return None;
            }
            p.flags.set(window_pane_flags::PANE_VISIBLE, visible);
            Some(visible)
        })
    })
    .flatten();
    let Some(visible) = visible else {
        return false;
    };
    let name = if visible {
        "pane-visible"
    } else {
        "pane-invisible"
    };
    log_debug!("window_pane_update_visible: %{} {}", id.0, name);
    events_fire_pane(name, id);
    true
}

/// Tell the pane about a change of theme, if it has asked for them.
pub fn window_pane_send_theme_update_id(id: PaneId) {
    if window_pane_exited_id(id) {
        return;
    }
    let Some((changed, updates)) = with_state(|st| {
        st.panes.with_any(id, |p| {
            (
                p.flags.intersects(window_pane_flags::PANE_THEMECHANGED),
                window_pane_with_shown_screen(p, |s| {
                    s.mode.intersects(mode_flag::MODE_THEME_UPDATES)
                }),
            )
        })
    }) else {
        return;
    };
    if !changed || updates != Some(true) {
        return;
    }

    let theme = window_pane_get_theme_id(id);
    let Some(last) = with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            let last = p.last_theme;
            if theme != last {
                p.last_theme = theme;
                p.flags &= !window_pane_flags::PANE_THEMECHANGED;
            }
            last
        })
    }) else {
        return;
    };
    if theme == last {
        return;
    }

    match theme {
        client_theme::THEME_LIGHT => {
            log_debug!("window_pane_send_theme_update: %{} light theme", id.0);
            window_pane_write_id(id, b"\x1b[?997;2n");
        }
        client_theme::THEME_DARK => {
            log_debug!("window_pane_send_theme_update: %{} dark theme", id.0);
            window_pane_write_id(id, b"\x1b[?997;1n");
        }
        client_theme::THEME_UNKNOWN => {
            log_debug!("window_pane_send_theme_update: %{} unknown theme", id.0);
        }
    }
}

/// Get the range at a position of the pane border status line, if there is one there. None if the
/// pane is gone.
pub fn window_pane_status_get_range_id(id: PaneId, x: u32, y: u32) -> Option<style_range> {
    let pane_status = window_pane_get_pane_status_id(id);
    let (xoff, yoff, sy) = with_state(|st| st.panes.with_any(id, |p| (p.xoff, p.yoff, p.sy)))?;
    let line = if pane_status == pane_status::PANE_STATUS_TOP as i32 {
        (yoff as u32).wrapping_sub(1)
    } else if pane_status == pane_status::PANE_STATUS_BOTTOM as i32 {
        (yoff as u32).wrapping_add(sy)
    } else {
        return None;
    };
    if line != y {
        return None;
    }

    // The border formats start 2 off but that isn't reflected in the stored bounds of the
    // range.
    with_state(|st| {
        st.panes.with_any(id, |p| {
            style_ranges_get_range(
                &p.border_status_line.ranges,
                x.wrapping_sub(xoff as u32).wrapping_sub(2),
            )
        })
    })
    .flatten()
}

/// The value of the option `pane-border-lines` in a set of options. The option is a choice, so the
/// value is in range.
fn pane_lines_of(oo: &options) -> pane_lines {
    pane_lines::try_from(options_get_number___::<i32>(oo, "pane-border-lines")).unwrap_or_default()
}

/// Get the pane-border-lines setting of a window. A window with no options (it is being
/// destroyed) has the default.
pub fn window_get_pane_lines_id(w: WindowId) -> pane_lines {
    with_state(|st| {
        st.windows
            .with_any(w, |win| win.options.as_deref().map(pane_lines_of))
    })
    .flatten()
    .unwrap_or_default()
}

/// Get the pane-border-lines setting of a pane: a floating pane has its own.
pub fn window_pane_get_pane_lines_id(id: PaneId) -> pane_lines {
    if pane_is_floating_id(id) {
        with_state(|st| {
            st.panes
                .with_any(id, |p| p.options.as_deref().map(pane_lines_of))
        })
        .flatten()
        .unwrap_or_default()
    } else {
        pane_window_id(id).map_or_else(Default::default, window_get_pane_lines_id)
    }
}

/// Get the pane-border-status setting of a window, for its tiled panes. A window with no options
/// (it is being destroyed) has no status.
pub fn window_get_pane_status_id(w: WindowId) -> i32 {
    let status = with_state(|st| {
        st.windows.with_any(w, |win| {
            win.options
                .as_deref()
                .map(|o| options_get_number___::<i32>(o, "pane-border-status"))
        })
    })
    .flatten();
    match status {
        Some(status)
            if status != pane_status::PANE_STATUS_TOP_FLOATING as i32
                && status != pane_status::PANE_STATUS_BOTTOM_FLOATING as i32 =>
        {
            status
        }
        _ => pane_status::PANE_STATUS_OFF as i32,
    }
}

/// Does each tiled pane of the window have its own borders (`pane-border-type` is not `joined`)?
pub fn window_border_type_is_separate_id(w: WindowId) -> bool {
    window_border_type_id(w) != PANE_BORDER_TYPE_JOINED
}

/// The option `pane-border-type` of a window. A window with no options has the default.
pub fn window_border_type_id(w: WindowId) -> i32 {
    with_state(|st| {
        st.windows.with_any(w, |win| {
            win.options
                .as_deref()
                .map(|o| options_get_number___::<i32>(o, "pane-border-type"))
        })
    })
    .flatten()
    .unwrap_or(PANE_BORDER_TYPE_JOINED)
}

/// Does the mode that shows in a pane (the first of its modes) fill the whole zoomed window?
pub fn pane_mode_fills_window(id: PaneId) -> bool {
    pane_first_mode(id).is_some_and(|(_, flags)| flags & WINDOW_MODE_FILL_WINDOW != 0)
}

/// Get the pane-border-status setting of a pane: a floating pane has its own.
pub fn window_pane_get_pane_status_id(id: PaneId) -> i32 {
    let hidden_by_mode = pane_first_mode(id)
        .is_some_and(|(_, flags)| flags & WINDOW_MODE_HIDE_PANE_STATUS != 0)
        && with_state(|st| {
            st.panes
                .with_any(id, |p| p.flags.intersects(window_pane_flags::PANE_ZOOMED))
        }) == Some(true);
    if hidden_by_mode {
        return pane_status::PANE_STATUS_OFF as i32;
    }

    if !pane_is_floating_id(id) {
        return pane_window_id(id).map_or(pane_status::PANE_STATUS_OFF as i32, |w| {
            window_get_pane_status_id(w)
        });
    }
    if window_pane_get_pane_lines_id(id) == pane_lines::PANE_LINES_NONE {
        return pane_status::PANE_STATUS_OFF as i32;
    }

    let status = with_state(|st| {
        st.panes.with_any(id, |p| {
            p.options
                .as_deref()
                .map(|o| options_get_number___::<i32>(o, "pane-border-status"))
        })
    })
    .flatten()
    .unwrap_or(pane_status::PANE_STATUS_OFF as i32);
    if status == pane_status::PANE_STATUS_TOP_FLOATING as i32 {
        return pane_status::PANE_STATUS_TOP as i32;
    }
    if status == pane_status::PANE_STATUS_BOTTOM_FLOATING as i32 {
        return pane_status::PANE_STATUS_BOTTOM as i32;
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>>= const { RefCell::new(Vec::new()) };
    }

    /// Says the name of the event and the references to the window of the ID in `data`.
    fn cb_seen(name: &str, _ep: &event_payload, data: *mut c_void) {
        let refs = window_references(WindowId(id_from_data(data)));
        SEEN.with_borrow_mut(|seen| seen.push(format!("{name} refs={refs}")));
    }

    fn id_from_data(data: *mut c_void) -> u32 {
        data as usize as u32
    }

    /// Add a sink whose data is a number: the callbacks of these tests do not read it as a
    /// pointer.
    fn add_sink(name: &str, cb: events_cb, data: *mut c_void) -> EventsSinkId {
        events_add_sink(name, cb, data)
    }

    /// A window with no panes and no session, in the table with `refs` references.
    fn new_window(id: u32, refs: u32) {
        let b = Box::new(window::new(id, 0, 0, 0, 0, Some(options::new_root())));
        with_state(|s| s.windows.insert(WindowId(id), b, refs));
    }

    #[test]
    fn window_closed_fires_at_the_last_reference_before_the_count_goes_down() {
        new_window(900, 1);
        let sink = add_sink("window-closed", cb_seen, 900 as *mut c_void);
        window_remove_ref_id(WindowId(900), "test");
        events_remove_sink(sink);
        // The payload of the event holds a second reference: the count is 2 while the sink runs,
        // so the last reference of the caller is not removed yet.
        assert_eq!(
            SEEN.with_borrow_mut(std::mem::take),
            ["window-closed refs=2"]
        );
        // The count went to 0 and the window is destroyed now.
        assert_eq!(window_references(WindowId(900)), 0);
        assert!(!with_state(|s| s.windows.contains_any(WindowId(900))));
    }

    #[test]
    fn window_with_more_references_is_not_closed_or_destroyed() {
        new_window(901, 2);
        let sink = add_sink("window-closed", cb_seen, 901 as *mut c_void);
        window_remove_ref_id(WindowId(901), "test");
        assert!(SEEN.with_borrow(std::vec::Vec::is_empty));
        assert_eq!(window_references(WindowId(901)), 1);
        assert!(with_state(|s| s.windows.contains(WindowId(901))));
        // The last one fires the event and destroys the window.
        window_remove_ref_id(WindowId(901), "test");
        events_remove_sink(sink);
        assert_eq!(
            SEEN.with_borrow_mut(std::mem::take),
            ["window-closed refs=2"]
        );
        assert!(!with_state(|s| s.windows.contains_any(WindowId(901))));
    }

    #[test]
    fn closed_window_keeps_its_references() {
        new_window(902, 0);
        with_state(|s| s.windows.close(WindowId(902)));
        window_add_ref_id(WindowId(902), "test");
        assert_eq!(window_references(WindowId(902)), 1);
        // The last reference of a closed window destroys it, as window_destroy does when it
        // takes the entry out.
        window_remove_ref_id(WindowId(902), "test");
        assert_eq!(window_references(WindowId(902)), 0);
        assert!(!with_state(|s| s.windows.contains_any(WindowId(902))));
    }

    thread_local! {
        static CLOSED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    /// Says the ID of the window of a "window-closed" event.
    fn cb_closed(_name: &str, ep: &event_payload, _data: *mut c_void) {
        let id = event_payload_get_window(ep, "window").map(|id| id.0);
        CLOSED.with_borrow_mut(|closed| closed.extend(id));
    }

    /// The drop of the last reference of a window fires "window-closed", so the order in which a
    /// payload drops its references is the order of the events: the items in key order, then the
    /// target.
    #[test]
    fn payload_drops_its_items_in_key_order_and_then_its_target() {
        for id in [910, 911, 912] {
            new_window(id, 0);
        }
        let sink = add_sink("window-closed", cb_closed, null_mut());
        let mut ep = event_payload_create();
        // The items are set in the wrong order on purpose, and the target first.
        event_payload_set_target_id(&mut ep, -1, None, Some(WindowId(912)), None);
        event_payload_set_window_id(&mut ep, "b", WindowId(911));
        event_payload_set_window_id(&mut ep, "a", WindowId(910));
        for id in [910, 911, 912] {
            assert_eq!(window_references(WindowId(id)), 1);
        }
        drop(ep);
        events_remove_sink(sink);
        assert_eq!(CLOSED.with_borrow_mut(std::mem::take), [910, 911, 912]);
        for id in [910, 911, 912] {
            assert!(!with_state(|s| s.windows.contains_any(WindowId(id))));
        }
    }

    #[test]
    #[should_panic(expected = "events_fire: a with or with_mut is active")]
    fn events_fire_inside_a_scope_panics() {
        new_window(903, 1);
        with_state(|s| {
            s.windows
                .with(WindowId(903), |_| events_fire("x", event_payload_create()))
        });
    }

    #[test]
    #[should_panic(expected = "remove_ref: a with or with_mut is active")]
    fn window_remove_ref_inside_a_scope_panics() {
        new_window(904, 2);
        with_state(|s| {
            s.windows.with(WindowId(904), |_| {
                window_remove_ref_id(WindowId(904), "test");
            })
        });
    }

    /// A session with ID 0 that is in the table and has no winlink. Each test runs in its own
    /// thread, so it has its own table.
    fn new_session() -> SessionId {
        let zero = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        insert_session(Box::new(session {
            id: 0,
            name: "test".into(),
            cwd: None,
            creation_time: zero,
            last_attached_time: zero,
            activity_time: zero,
            last_activity_time: zero,
            lock_timer: Timer::new(),
            curw_id: None,
            lastw: Vec::new(),
            windows: RbIndex::new(),
            statusat: 0,
            statuslines: 0,
            sidestatusat: -1,
            sidestatuswidth: 0,
            options: None,
            flags: 0,
            attached: 0,
            tio: None,
            environ: None,
        }));
        SessionId(0)
    }

    /// Link a new winlink with index `idx` in `s` to the window `id` (made with `new_window`).
    fn link(s: SessionId, idx: i32, id: u32) -> WinlinkId {
        let wl = session_winlink_add(s, idx).unwrap_or_else(|| panic!("index {idx} is in use"));
        winlink_set_window_id(wl, WindowId(id));
        wl
    }

    /// A winlink with index `idx` in the index of `s`, with no session and no window.
    fn add_unlinked(s: SessionId, idx: i32) -> WinlinkId {
        with_state(|st| {
            st.sessions
                .with_mut_any(s, |s| index_add(&mut s.windows, idx))
        })
        .flatten()
        .unwrap_or_else(|| panic!("index {idx} is in use"))
    }

    /// The window indexes of the winlinks of a session, in the order of a walk.
    fn indexes(s: SessionId) -> Vec<i32> {
        session_winlink_ids(s).filter_map(winlink_idx).collect()
    }

    /// The winlinks that show a window, in the order of its list.
    fn window_winlinks(w: u32) -> Vec<WinlinkId> {
        with_state(|st| st.windows.with_any(WindowId(w), |w| w.winlinks.clone()))
            .unwrap_or_default()
    }

    #[test]
    fn winlinks_are_in_index_order_and_an_index_in_use_is_refused() {
        new_window(920, 1);
        let s = new_session();
        for idx in [2, 0, 1] {
            link(s, idx, 920);
        }
        assert_eq!(indexes(s), [0, 1, 2]);
        assert_eq!(session_winlink_count(s), 3);
        assert!(session_winlink_add(s, 1).is_none());
        // A negative index asks for the first free index at or above `!idx`.
        let wl = add_unlinked(s, -1);
        assert_eq!(winlink_idx(wl), Some(3));
        let wl = add_unlinked(s, -3);
        assert_eq!(winlink_idx(wl), Some(4));
        assert_eq!(indexes(s), [0, 1, 2, 3, 4]);
        assert!(session_winlink_at(s, 7).is_none());
        let wl = session_winlink_at(s, 2);
        assert_eq!(wl.and_then(winlink_idx), Some(2));
        assert_eq!(session_first_winlink(s).and_then(winlink_idx), Some(0));
        assert_eq!(session_last_winlink(s).and_then(winlink_idx), Some(4));
        assert_eq!(session_winlink_count(s), 5);
        // The two that index_add made last have no window yet.
        assert_eq!(
            session_winlink_for_window(s, WindowId(920)).and_then(winlink_idx),
            Some(0)
        );
    }

    #[test]
    fn next_and_previous_follow_the_index_and_wrap_by_number() {
        new_window(921, 1);
        let s = new_session();
        let ids: Vec<WinlinkId> = [0, 2, 5].iter().map(|&i| link(s, i, 921)).collect();
        assert_eq!(winlink_next_id(ids[0]), Some(ids[1]));
        assert_eq!(winlink_next_id(ids[1]), Some(ids[2]));
        assert!(winlink_next_id(ids[2]).is_none());
        assert!(winlink_previous_id(ids[0]).is_none());
        assert_eq!(winlink_previous_id(ids[2]), Some(ids[1]));
        assert_eq!(winlink_next_by_number_id(ids[1], s, 2), Some(ids[0]));
        assert_eq!(winlink_previous_by_number_id(ids[1], s, 2), Some(ids[2]));
        assert_eq!(winlink_next_by_number_id(ids[0], s, 0), Some(ids[0]));
    }

    /// A walk in which the body removes the current winlink sees all the winlinks, in order.
    #[test]
    fn a_walk_can_remove_the_current_winlink() {
        new_window(922, 1);
        let s = new_session();
        for idx in 0..4 {
            link(s, idx, 922);
        }
        let mut seen = Vec::new();
        for wl in session_winlink_ids(s) {
            seen.extend(winlink_idx(wl));
            session_winlink_remove(s, wl);
        }
        assert_eq!(seen, [0, 1, 2, 3]);
        assert_eq!(session_winlink_count(s), 0);
        // The window has only the reference of the test: the winlinks gave theirs back.
        assert_eq!(window_references(WindowId(922)), 1);
    }

    /// A walk in which the body removes the next winlink goes on after the current one (C reads
    /// the freed winlink here).
    #[test]
    fn a_walk_goes_on_when_the_body_removes_the_next_winlink() {
        new_window(923, 1);
        let s = new_session();
        for idx in [0, 1, 2, 4] {
            link(s, idx, 923);
        }
        let mut seen = Vec::new();
        for wl in session_winlink_ids(s) {
            let idx = winlink_idx(wl);
            seen.extend(idx);
            if idx == Some(0) {
                session_winlink_remove(s, session_winlink_at(s, 1).expect("index 1 is linked"));
            }
        }
        assert_eq!(seen, [0, 2, 4]);
        assert_eq!(indexes(s), [0, 2, 4]);
    }

    /// The next winlink is read before the body runs: a winlink that the body adds right after the
    /// current one is not in the walk, and one that it adds later is.
    #[test]
    fn a_walk_does_not_see_a_winlink_added_right_after_the_current_one() {
        new_window(928, 1);
        let s = new_session();
        for idx in [0, 2, 5] {
            link(s, idx, 928);
        }
        let mut seen = Vec::new();
        for wl in session_winlink_ids(s) {
            let idx = winlink_idx(wl);
            seen.extend(idx);
            if idx == Some(0) {
                link(s, 1, 928);
            } else if idx == Some(2) {
                link(s, 3, 928);
                link(s, 6, 928);
            }
        }
        assert_eq!(seen, [0, 2, 5, 6]);
        assert_eq!(indexes(s), [0, 1, 2, 3, 5, 6]);
    }

    /// `winlink_shuffle_up_id` moves the winlinks up by one to make room, and the index follows.
    #[test]
    fn shuffle_up_moves_the_winlinks_in_the_index() {
        new_window(924, 1);
        let s = new_session();
        let ids: Vec<WinlinkId> = [0, 1, 2, 4].iter().map(|&i| link(s, i, 924)).collect();
        assert_eq!(winlink_shuffle_up_id(s, Some(ids[1]), false), 2);
        assert_eq!(indexes(s), [0, 1, 3, 4]);
        assert_eq!(session_winlink_at(s, 3), Some(ids[2]));
        assert_eq!(winlink_next_id(ids[1]), Some(ids[2]));
        assert_eq!(winlink_previous_id(ids[3]), Some(ids[2]));
        // The room before an index.
        assert_eq!(winlink_shuffle_up_id(s, Some(ids[0]), true), 0);
        assert_eq!(indexes(s), [1, 2, 3, 4]);
        assert_eq!(session_winlink_at(s, 1), Some(ids[0]));
    }

    thread_local! {
        static AT_CLOSE: RefCell<Vec<(usize, u32)>> = const { RefCell::new(Vec::new()) };
    }

    /// Says how many winlinks the session in `data` (its ID in the bits) has, and the references
    /// to the window of the event, when the window closes.
    fn cb_at_close(_name: &str, ep: &event_payload, data: *mut c_void) {
        let n = session_winlink_count(id_from_bits(data)) as usize;
        let refs = event_payload_get_window(ep, "window").map_or(0, window_references);
        AT_CLOSE.with_borrow_mut(|v| v.push((n, refs)));
    }

    /// The reference to the window goes before the winlink leaves the index: the last reference
    /// fires "window-closed" and destroys the window while the winlink is still in the index.
    #[test]
    fn remove_gives_back_the_window_before_the_winlink_leaves_the_index() {
        new_window(925, 0);
        let s = new_session();
        let wl = link(s, 0, 925);
        assert_eq!(window_references(WindowId(925)), 1);
        assert_eq!(winlink_window(wl), Some(WindowId(925)));
        assert_eq!(window_winlinks(925), [wl]);

        let sink = add_sink("window-closed", cb_at_close, id_bits(s));
        session_winlink_remove(s, wl);
        events_remove_sink(sink);

        // The event had the winlink in the index, and the payload held a second reference.
        assert_eq!(AT_CLOSE.with_borrow_mut(std::mem::take), [(1, 2)]);
        assert_eq!(session_winlink_count(s), 0);
        assert!(!with_state(|st| st.winlinks.contains_any(wl)));
        // The last reference destroyed the window.
        assert!(!with_state(|st| st.windows.contains_any(WindowId(925))));
    }

    #[test]
    fn a_winlink_keeps_one_reference_to_its_window_and_a_new_window_replaces_it() {
        new_window(926, 0);
        new_window(927, 5);
        let s = new_session();
        let wl = link(s, 0, 927);
        assert_eq!(window_references(WindowId(927)), 6);
        let wl2 = link(s, 1, 927);
        assert_eq!(window_references(WindowId(927)), 7);
        // A second window: the first one gives its reference back.
        winlink_set_window_id(wl, WindowId(926));
        assert_eq!(window_references(WindowId(927)), 6);
        assert_eq!(window_references(WindowId(926)), 1);
        assert_eq!(winlink_window(wl), Some(WindowId(926)));
        assert_eq!(window_winlinks(927), [wl2]);
        session_winlink_remove(s, wl2);
        assert_eq!(window_references(WindowId(927)), 5);
    }

    /// A swap gives each winlink the window of the other one, at the end of the list of that
    /// window, and the reference goes with the window.
    #[test]
    fn swapping_windows_moves_the_references_and_the_list_entries() {
        new_window(930, 0);
        new_window(931, 0);
        let s = new_session();
        let (wa, wb) = (WindowId(930), WindowId(931));
        let (a1, b1, a2) = (link(s, 0, 930), link(s, 1, 931), link(s, 2, 930));
        assert_eq!(window_winlinks(930), [a1, a2]);
        winlink_swap_windows_id(a1, b1);
        assert_eq!(
            (winlink_window(a1), winlink_window(b1)),
            (Some(wb), Some(wa))
        );
        assert_eq!(window_winlinks(930), [a2, b1]);
        assert_eq!(window_winlinks(931), [a1]);
        assert_eq!(window_references(WindowId(930)), 2);
        assert_eq!(window_references(WindowId(931)), 1);
        // A winlink that goes away gives back the reference of the window that it shows.
        session_winlink_remove(s, a1);
        assert_eq!(window_references(WindowId(931)), 0);
        assert_eq!(window_references(WindowId(930)), 2);
    }

    /// The functions on IDs give the same results as the adapters, and a winlink without a
    /// session has no neighbour.
    #[test]
    fn the_functions_on_ids_follow_the_index_and_the_stack() {
        new_window(940, 1);
        let s = new_session();
        let ids: Vec<WinlinkId> = [1, 3, 6].iter().map(|&i| link(s, i, 940)).collect();
        assert_eq!(winlink_next_id(ids[0]), Some(ids[1]));
        assert_eq!(winlink_previous_id(ids[0]), None);
        assert_eq!(winlink_next_by_number_id(ids[2], s, 1), Some(ids[0]));
        assert_eq!(winlink_previous_by_number_id(ids[0], s, 2), Some(ids[1]));
        assert_eq!(session_first_winlink(s), Some(ids[0]));
        assert_eq!(session_last_winlink(s), Some(ids[2]));
        // A winlink that has no session is in no index.
        let orphan = add_unlinked(s, 9);
        assert_eq!(winlink_next_id(orphan), None);

        winlink_stack_push_id(s, ids[0]);
        winlink_stack_push_id(s, ids[1]);
        assert_eq!(session_lastw_ids(s).collect::<Vec<_>>(), [ids[1], ids[0]]);
        winlink_stack_remove_id(s, ids[1]);
        assert_eq!(session_lastw_ids(s).collect::<Vec<_>>(), [ids[0]]);

        assert_eq!(winlink_shuffle_up_id(s, None, true), -1);
        assert_eq!(winlink_shuffle_up_id(s, Some(ids[0]), false), 2);
        assert_eq!(winlink_shuffle_up_id(s, Some(ids[1]), true), 3);
        assert_eq!(indexes(s), [1, 4, 6, 9]);
    }

    /// The window functions of a session that do not move the current window.
    #[test]
    fn the_window_functions_of_a_session_work_on_ids() {
        new_window(942, 1);
        new_window(943, 1);
        let s = new_session();
        let ids: Vec<WinlinkId> = [0, 1, 2, 3].iter().map(|&i| link(s, i, 942)).collect();
        // A window that is in the session, and one that is not.
        assert!(session_has_window(s, WindowId(942)));
        assert!(!session_has_window(s, WindowId(943)));
        assert!(!session_has_window(SessionId(7), WindowId(942)));
        // A window with one reference is not linked outside the session (the C quirk: the
        // count of the references decides). The other has 5.
        assert!(session_is_linked(s, WindowId(942)));
        assert!(!session_is_linked(s, WindowId(943)));

        // The alert functions skip the winlinks that have no alert.
        assert_eq!(session_next_alert(Some(ids[0])), None);
        assert_eq!(session_previous_alert(Some(ids[3])), None);
        let flag = |id: WinlinkId| {
            with_state(|st| {
                st.winlinks
                    .with_mut(id, |x| x.flags |= winlink_flags::WINLINK_BELL)
            });
        };
        flag(ids[1]);
        flag(ids[3]);
        assert_eq!(session_next_alert(Some(ids[0])), Some(ids[1]));
        assert_eq!(session_next_alert(Some(ids[2])), Some(ids[3]));
        assert_eq!(session_previous_alert(Some(ids[2])), Some(ids[1]));
        assert_eq!(session_next_alert(None), None);

        // An index in use is refused with the text that the user sees.
        assert_eq!(
            session_attach(s, WindowId(943), 2),
            Err(b"index in use: 2".to_vec())
        );
    }

    /// The only window of a session is not detached: the caller destroys the session.
    #[test]
    fn the_only_window_of_a_session_is_not_detached() {
        new_window(944, 0);
        let s = new_session();
        let wl = link(s, 5, 944);
        assert!(!session_detach(s, wl));
        assert_eq!(indexes(s), [5]);
        assert_eq!(window_references(WindowId(944)), 1);
    }

    /// The flags of a window and of all its winlinks go together.
    #[test]
    fn clearing_the_flags_of_a_winlink_clears_the_window_and_all_its_winlinks() {
        new_window(941, 0);
        let s = new_session();
        let (a, b) = (link(s, 0, 941), link(s, 1, 941));
        let w = WindowId(941);
        let window_flags = || with_state(|st| st.windows.with_any(w, |w| w.flags)).unwrap();
        with_state(|st| st.windows.with_mut_any(w, |w| w.flags |= WINDOW_ALERTFLAGS));
        winlink_update_flags(a, |f| {
            *f |= WINLINK_ALERTFLAGS | winlink_flags::WINLINK_VISITED;
        });
        winlink_update_flags(b, |f| *f |= winlink_flags::WINLINK_BELL);
        winlink_clear_flags_id(a);
        assert!(!window_flags().intersects(WINDOW_ALERTFLAGS));
        assert!(!winlink_flags_of(a).intersects(WINLINK_ALERTFLAGS));
        assert!(winlink_flags_of(a).intersects(winlink_flags::WINLINK_VISITED));
        assert!(winlink_flags_of(b).is_empty());
        assert_eq!(window_winlink_ids(WindowId(941)).count(), 2);
        assert_eq!(window_winlink_ids(WindowId(999)).count(), 0);
    }

    /// The setters write the ID.
    #[test]
    fn the_setters_of_the_links_write_the_ids() {
        new_window(933, 0);
        let s = new_session();
        let wl = add_unlinked(s, 0);
        let session_of = || with_state(|st| st.winlinks.with(wl, |x| x.session_id)).unwrap();
        assert!(session_of().is_none());
        winlink_set_session_id(wl, s);
        assert_eq!(session_of(), Some(SessionId(0)));
        assert!(session_curw(s).is_none());
        session_set_curw_id(s, Some(wl));
        assert_eq!(session_curw(s), Some(wl));
        session_set_curw_id(s, None);
        assert!(session_curw(s).is_none());
    }

    /// The stack of the last windows has the last pushed winlink first, and a winlink is in it
    /// once.
    #[test]
    fn the_stack_of_last_windows_has_the_newest_first() {
        new_window(932, 0);
        let s = new_session();
        let (a, b) = (link(s, 0, 932), link(s, 1, 932));
        winlink_stack_push_id(s, a);
        winlink_stack_push_id(s, b);
        assert_eq!(session_lastw_ids(s).next(), Some(b));
        winlink_stack_push_id(s, a);
        assert_eq!(session_lastw_ids(s).collect::<Vec<_>>(), [a, b]);
        winlink_stack_remove_id(s, a);
        assert_eq!(session_lastw_ids(s).collect::<Vec<_>>(), [b]);
        assert!(!winlink_flags_of(a).intersects(winlink_flags::WINLINK_VISITED));
    }

    /// Each new window gets the next ID, and the counter wraps like the C `u_int`.
    #[test]
    fn the_next_window_id_counts_and_wraps() {
        assert_eq!(take_next_window_id(), 0);
        assert_eq!(take_next_window_id(), 1);
        with_state(|st| st.next_window.set(u32::MAX));
        assert_eq!(take_next_window_id(), u32::MAX);
        assert_eq!(take_next_window_id(), 0);
    }

    /// Each new pane gets the next ID, and the counter wraps like the C `u_int`.
    #[test]
    fn the_next_pane_id_counts_and_wraps() {
        assert_eq!(take_next_pane_id(), 0);
        assert_eq!(take_next_pane_id(), 1);
        with_state(|st| st.next_pane.set(u32::MAX));
        assert_eq!(take_next_pane_id(), u32::MAX);
        assert_eq!(take_next_pane_id(), 0);
    }

    /// A visible tiled pane at x,y with a size, with no scrollbar.
    fn tiled(id: u32, x: i32, y: i32, sx: u32, sy: u32, active_point: u32) -> PaneGeometry {
        PaneGeometry {
            id: PaneId(id),
            visible: true,
            floating: false,
            no_lines: false,
            xoff: x,
            yoff: y,
            sx,
            sy,
            full: (x, y, sx, sy),
            active_point,
        }
    }

    fn facts(status: pane_status) -> WindowFacts {
        WindowFacts {
            sx: 80,
            sy: 24,
            zoomed: false,
            sb: PANE_SCROLLBARS_OFF,
            sb_pos: PANE_SCROLLBARS_RIGHT,
            active: None,
            modal: None,
            status,
            lines: pane_lines::PANE_LINES_SINGLE,
            separate: false,
        }
    }

    /// With separate borders two content cells are between two panes, and the first pane
    /// starts at 1.
    #[test]
    fn separate_borders_have_two_cells_between_panes() {
        let mut win = facts(pane_status::PANE_STATUS_OFF);
        win.separate = true;
        let a = tiled(1, 1, 1, 38, 22, 0);
        let b = tiled(2, 41, 1, 38, 22, 0);
        let all = [a, b];
        for find in [find_right, find_left] {
            assert_eq!(find(&win, &a, &all), Some(PaneId(2)));
            assert_eq!(find(&win, &b, &all), Some(PaneId(1)));
        }
        let status = pane_status::PANE_STATUS_OFF;
        assert_eq!(active_at(status, true, &all, 0, 0), Some(PaneId(1)));
        assert_eq!(active_at(status, true, &all, 40, 5), Some(PaneId(2)));
    }

    /// The pane that is next to another in each direction is the one that touches its edge, the
    /// most recently used one if there are several, and a direction wraps to the other side.
    #[test]
    fn the_pane_next_to_a_pane_touches_its_edge_and_directions_wrap() {
        // A and B side by side over C (one cell of border between them).
        let a = tiled(1, 0, 0, 40, 11, 1);
        let b = tiled(2, 41, 0, 39, 11, 2);
        let c = tiled(3, 0, 12, 80, 12, 0);
        let all = [a, b, c];
        let win = facts(pane_status::PANE_STATUS_OFF);

        assert_eq!(find_right(&win, &a, &all), Some(PaneId(2)));
        assert_eq!(find_left(&win, &b, &all), Some(PaneId(1)));
        assert_eq!(find_down(&win, &a, &all), Some(PaneId(3)));
        assert_eq!(find_down(&win, &b, &all), Some(PaneId(3)));
        // C touches both A and B: the one used last is B.
        assert_eq!(find_up(&win, &c, &all), Some(PaneId(2)));
        // Wrap: right of B goes to the left edge, where A and C start, and only A is in line.
        assert_eq!(find_right(&win, &b, &all), Some(PaneId(1)));
        assert_eq!(find_left(&win, &a, &all), Some(PaneId(2)));
        assert_eq!(find_up(&win, &a, &all), Some(PaneId(3)));
        assert_eq!(find_down(&win, &c, &all), Some(PaneId(2)));
        // A pane alone has nothing next to it.
        assert_eq!(find_up(&win, &a, &[a]), None);
    }

    /// The most recently used pane is the first one of those with the highest use.
    #[test]
    fn the_best_pane_is_the_first_of_the_most_recently_used() {
        let list = [
            tiled(1, 0, 0, 1, 1, 5),
            tiled(2, 0, 0, 1, 1, 7),
            tiled(3, 0, 0, 1, 1, 7),
        ];
        assert_eq!(window_pane_choose_best(list.iter()), Some(PaneId(2)));
        assert_eq!(window_pane_choose_best([].iter()), None);
    }

    /// A floating pane gets a cell before a tiled pane, and with borders it takes one more cell on
    /// the top and the left; with no lines it takes only its own cells.
    #[test]
    fn the_cell_at_a_place_belongs_to_the_floating_pane_in_front() {
        let tile = tiled(1, 0, 0, 80, 23, 0);
        let mut float = tiled(2, 10, 5, 20, 5, 0);
        float.floating = true;
        let z = [float, tile];
        let status = pane_status::PANE_STATUS_OFF;

        assert_eq!(active_at(status, false, &z, 12, 6), Some(PaneId(2)));
        // The top left border cell of the floating pane.
        assert_eq!(active_at(status, false, &z, 9, 4), Some(PaneId(2)));
        assert_eq!(active_at(status, false, &z, 8, 4), Some(PaneId(1)));
        let mut bare = float;
        bare.no_lines = true;
        assert_eq!(
            active_at(status, false, &[bare, tile], 9, 4),
            Some(PaneId(1))
        );
        assert_eq!(
            active_at(status, false, &[bare, tile], 10, 5),
            Some(PaneId(2))
        );
        // Outside the window.
        assert_eq!(active_at(status, false, &[tile], 200, 0), None);
        // A pane that is not visible has no cell.
        let mut hidden = tile;
        hidden.visible = false;
        assert!(!hidden.contains(1, 1));
        assert_eq!(active_at(status, false, &[hidden], 1, 1), None);
    }

    /// The status line of a pane (the line over it) belongs to the pane when the status is on top.
    #[test]
    fn the_status_line_over_a_pane_belongs_to_the_pane() {
        let a = tiled(1, 0, 1, 80, 10, 0);
        let b = tiled(2, 0, 12, 80, 11, 0);
        let z = [a, b];
        // The border line between them is the status line of the lower pane.
        assert_eq!(
            active_at(pane_status::PANE_STATUS_TOP, false, &z, 5, 11),
            Some(PaneId(2))
        );
        assert_eq!(
            active_at(pane_status::PANE_STATUS_OFF, false, &z, 5, 11),
            Some(PaneId(1))
        );
    }

    /// A floating pane overlaps a pane that shares a cell with it, borders included; a tiled pane
    /// never counts as the floating one.
    #[test]
    fn a_floating_pane_overlaps_the_panes_that_share_a_cell_with_it() {
        let tile = tiled(1, 0, 0, 20, 10, 0);
        let mut float = tiled(2, 20, 0, 10, 5, 0);
        float.floating = true;
        // The border of the floating pane is on the last column of the tiled pane.
        assert!(float.overlaps(&tile));
        float.no_lines = true;
        assert!(!float.overlaps(&tile));
        float.full.0 = 19;
        assert!(float.overlaps(&tile));
        assert!(!tile.overlaps(&float));
    }

    /// The queue of resizes of a pane clears whole, or keeps the last resize.
    #[test]
    fn the_resize_queue_clears_whole_or_keeps_the_last_resize() {
        window_with_panes(920, 1);
        let id = PaneId(0);
        let fill = || {
            with_state(|st| {
                st.panes.with_mut_any(id, |wp| {
                    wp.resize_queue.clear();
                    for n in 1..=3 {
                        wp.resize_queue.push_back(window_pane_resize {
                            sx: n,
                            sy: n,
                            osx: n - 1,
                            osy: n - 1,
                        });
                    }
                })
            });
        };
        let queue = || {
            with_state(|st| {
                st.panes.with_any(id, |wp| {
                    wp.resize_queue.iter().map(|r| r.sx).collect::<Vec<_>>()
                })
            })
            .unwrap()
        };
        fill();
        window_pane_clear_resizes_id(id, true);
        assert_eq!(queue(), [3]);
        fill();
        window_pane_clear_resizes_id(id, false);
        assert!(queue().is_empty());
        // A pane that is gone does nothing.
        window_pane_clear_resizes_id(PaneId(99), true);
    }

    /// The text of the last search is owned bytes: it ends at a NUL byte, and a pane that never
    /// searched has none.
    #[test]
    fn the_search_text_of_a_pane_is_owned_bytes() {
        window_with_panes(921, 1);
        with_state(|st| {
            st.panes.with_mut_any(PaneId(0), |wp| {
                assert!(wp.searchstr.is_none());
                wp.set_searchstr(b"abc\0def");
                assert_eq!(wp.searchstr.as_deref(), Some(c"abc"));
                wp.set_searchstr(b"");
                assert_eq!(wp.searchstr.as_deref(), Some(c""));
            })
        });
    }

    /// Each new session gets the next ID, the format that shows the next one does not take it, and
    /// the working directory of a session is owned bytes that a set replaces.
    #[test]
    fn the_next_session_id_counts_and_the_working_directory_is_owned() {
        assert_eq!(peek_next_session_id(), 0);
        assert_eq!(take_next_session_id(), 0);
        assert_eq!(take_next_session_id(), 1);
        assert_eq!(peek_next_session_id(), 2);

        let id = new_session();
        let cwd = || with_state(|st| st.sessions.with_any(id, |s| s.cwd.clone())).flatten();
        assert!(cwd().is_none());
        session_set_cwd(id, c"/tmp/one");
        session_set_cwd(id, c"/tmp/two");
        assert_eq!(cwd().as_deref().map(CStr::to_bytes), Some(&b"/tmp/two"[..]));
    }

    /// A group lists its sessions in the order that they joined, a session is in one group, the
    /// walk survives the removal of the current session, and the last removal drops the group.
    #[test]
    fn a_session_group_keeps_the_order_of_joining_and_ends_with_its_last_session() {
        // A group stores IDs only: the sessions need not be in the table.
        let ids = [SessionId(30), SessionId(10), SessionId(20)];
        session_group_new("test-group-order");
        for &s in &ids {
            session_group_add_id("test-group-order", s);
        }
        // A session in a group is not added to a second one.
        session_group_new("test-group-other");
        session_group_add_id("test-group-other", ids[0]);
        assert_eq!(
            session_group_session_ids("test-group-order").collect::<Vec<_>>(),
            ids
        );
        assert!(session_group_exists("test-group-other"));
        assert_eq!(
            session_group_of(ids[1]).as_deref(),
            Some("test-group-order")
        );
        // A group that is there is not made again: it keeps its sessions.
        session_group_new("test-group-order");
        assert_eq!(
            with_session_group("test-group-order", session_group::count),
            Some(3)
        );

        let mut seen = Vec::new();
        for s in session_group_session_ids("test-group-order") {
            seen.push(s);
            session_group_remove(s);
        }
        assert_eq!(seen, ids);
        assert!(!session_group_exists("test-group-order"));
        // The other group never had a session: it stays until someone removes it.
        drop(remove_session_group("test-group-other"));
        assert_eq!(session_group_of(ids[0]), None);
    }

    /// A window with no panes in the table, and `n` panes (IDs 0 to n-1) in the pane table that
    /// are in no list. Gives the window and the panes.
    fn window_with_panes(id: u32, n: u32) -> WindowId {
        new_window(id, 1);
        for i in 0..n {
            let b = Box::new(window_pane::new(i, None, None, 0, 0));
            with_state(|s| s.panes.insert(PaneId(i), b, 1));
        }
        WindowId(id)
    }

    /// The flags of a pane in the table.
    fn pane_flags(id: PaneId) -> window_pane_flags {
        with_state(|st| st.panes.with_any(id, |p| p.flags)).expect("the pane is in the table")
    }

    /// The kernel can still hold output that `FIONREAD` does not count: the pane must wait for it.
    #[test]
    fn a_pane_with_output_that_was_just_written_is_not_ready_to_be_destroyed() {
        use std::io::{Read as _, Write as _};
        let (master, slave) = crate::sys::openpty();
        let mut reader = std::fs::File::from(master.try_clone().unwrap());
        let mut writer = std::fs::File::from(slave);
        let id = PaneId(0);
        let mut wp = Box::new(window_pane::new(id.0, None, None, 0, 0));
        wp.fd = Some(master);
        wp.flags |= window_pane_flags::PANE_EXITED;
        with_state(|s| s.panes.insert(id, wp, 1));

        assert!(window_pane_destroy_ready_id(id));
        for i in 0..2000 {
            writer.write_all(b"x").unwrap();
            assert!(!window_pane_destroy_ready_id(id), "write {i}");
            reader.read_exact(&mut [0]).unwrap();
        }
        assert!(window_pane_destroy_ready_id(id));
    }

    #[test]
    fn the_pane_walks_keep_the_list_order_and_read_the_next_pane_first() {
        let wid = window_with_panes(910, 3);
        let p = [PaneId(0), PaneId(1), PaneId(2)];
        let last_panes = || {
            PaneIdWalk(PaneWalk::new(PaneIds {
                w: wid,
                list: PaneList::LastPanes,
                rev: false,
            }))
        };
        let near =
            |list, wp, forward| pane_list_neighbour(wid, list, wp, forward).map(|item| item.id);
        assert!(pane_list_is_empty(wid, PaneList::Panes));
        assert!(pane_list_first(wid, PaneList::Panes).is_none());
        assert!(pane_list_last(wid, PaneList::Panes).is_none());
        assert!(pane_list_first(wid, PaneList::LastPanes).is_none());
        assert!(window_pane_ids(wid).next().is_none());

        // List order p0 p1 p2, z order p2 p0 p1, stack of last panes p1 p0.
        for wp in p {
            pane_list_insert(wid, PaneList::Panes, PaneListPos::Tail, wp);
        }
        for wp in [p[2], p[0], p[1]] {
            pane_list_insert(wid, PaneList::ZIndex, PaneListPos::Tail, wp);
        }
        window_pane_stack_push_id(wid, p[0]);
        window_pane_stack_push_id(wid, p[1]);

        assert!(!pane_list_is_empty(wid, PaneList::Panes));
        assert_eq!(window_pane_ids(wid).collect::<Vec<_>>(), [p[0], p[1], p[2]]);
        assert_eq!(
            window_pane_ids(wid).rev().collect::<Vec<_>>(),
            [p[2], p[1], p[0]]
        );
        assert_eq!(
            window_z_pane_ids(wid).collect::<Vec<_>>(),
            [p[2], p[0], p[1]]
        );
        assert_eq!(
            window_z_pane_ids(wid).rev().collect::<Vec<_>>(),
            [p[1], p[0], p[2]]
        );
        assert_eq!(last_panes().collect::<Vec<_>>(), [p[1], p[0]]);
        assert_eq!(
            pane_list_first(wid, PaneList::Panes).map(|i| i.id),
            Some(p[0])
        );
        assert_eq!(
            pane_list_last(wid, PaneList::Panes).map(|i| i.id),
            Some(p[2])
        );
        assert_eq!(
            pane_list_first(wid, PaneList::LastPanes).map(|i| i.id),
            Some(p[1])
        );
        assert_eq!(near(PaneList::Panes, p[0], true), Some(p[1]));
        assert!(near(PaneList::Panes, p[2], true).is_none());
        assert_eq!(near(PaneList::Panes, p[2], false), Some(p[1]));
        assert!(near(PaneList::Panes, p[0], false).is_none());
        assert_eq!(near(PaneList::ZIndex, p[2], true), Some(p[0]));
        assert!(near(PaneList::ZIndex, p[1], true).is_none());
        assert_eq!(window_pane_z_prev_id(wid, p[1]), Some(p[0]));
        assert!(window_pane_z_prev_id(wid, p[2]).is_none());
        assert!(pane_flags(p[0]).intersects(window_pane_flags::PANE_VISITED));

        // A body that removes the current pane still reaches the others.
        let mut seen = Vec::new();
        for wp in window_pane_ids(wid) {
            seen.push(wp);
            pane_list_remove(wid, PaneList::Panes, wp);
        }
        assert_eq!(seen, [p[0], p[1], p[2]]);
        assert!(pane_list_is_empty(wid, PaneList::Panes));

        // A body that removes the next pane: the walk goes on after the current pane.
        for wp in p {
            pane_list_insert(wid, PaneList::Panes, PaneListPos::Tail, wp);
        }
        let mut seen = Vec::new();
        for wp in window_pane_ids(wid) {
            seen.push(wp);
            pane_list_remove(wid, PaneList::Panes, p[1]);
        }
        assert_eq!(seen, [p[0], p[2]]);

        // Take the stack apart as `window_destroy_panes` does.
        while let Some(item) = pane_list_first(wid, PaneList::LastPanes) {
            window_pane_stack_remove_id(wid, item.id);
        }
        assert!(last_panes().next().is_none());
        assert!(!pane_flags(p[0]).intersects(window_pane_flags::PANE_VISITED));
        assert_eq!(
            pane_list_first(wid, PaneList::Panes).map(|i| i.id),
            Some(PaneId(0))
        );
    }

    #[test]
    fn the_insert_positions_and_the_replace_keep_the_tailq_results() {
        let wid = window_with_panes(911, 10);
        let list = || {
            with_pane_list(wid, PaneList::Panes, |v| {
                v.iter().map(|p| p.id.0).collect::<Vec<_>>()
            })
            .unwrap()
        };
        let ins = |pos, p| pane_list_insert(wid, PaneList::Panes, pos, PaneId(p));
        // An empty list takes the head, the tail, and a missing neighbour.
        ins(PaneListPos::Head, 0);
        assert_eq!(list(), [0]);
        ins(PaneListPos::Tail, 1);
        ins(PaneListPos::Head, 2);
        assert_eq!(list(), [2, 0, 1]);
        ins(PaneListPos::Before(PaneId(0)), 3);
        assert_eq!(list(), [2, 3, 0, 1]);
        ins(PaneListPos::After(PaneId(1)), 4);
        assert_eq!(list(), [2, 3, 0, 1, 4]);
        // A pane is in a list once: a new place takes the old one.
        ins(PaneListPos::After(PaneId(2)), 4);
        assert_eq!(list(), [2, 4, 3, 0, 1]);
        // A neighbour that is not in the list gives the tail.
        ins(PaneListPos::Before(PaneId(9)), 2);
        assert_eq!(list(), [4, 3, 0, 1, 2]);
        // Replace puts the new pane in the place of the old one.
        pane_list_replace(wid, PaneList::Panes, PaneId(0), PaneId(9));
        assert_eq!(list(), [4, 3, 9, 1, 2]);
        pane_list_replace(wid, PaneList::Panes, PaneId(7), PaneId(8));
        assert_eq!(list(), [4, 3, 9, 1, 2]);
        // The neighbours are read as the old links of a removed pane are.
        let n = pane_neighbours(wid, PaneId(9));
        pane_list_remove(wid, PaneList::Panes, PaneId(9));
        assert_eq!(n.prev, Some(PaneId(3)));
        assert_eq!(n.next, Some(PaneId(1)));
        assert_eq!(
            pane_neighbours(wid, PaneId(4)),
            PaneNeighbours {
                prev: None,
                next: Some(PaneId(3))
            }
        );
    }

    #[test]
    fn the_id_walks_and_the_find_forms_give_what_the_pointer_forms_give() {
        let wid = window_with_panes(912, 3);
        for wp in 0..3 {
            pane_list_insert(wid, PaneList::Panes, PaneListPos::Tail, PaneId(wp));
        }
        for wp in [2, 0, 1] {
            pane_list_insert(wid, PaneList::ZIndex, PaneListPos::Tail, PaneId(wp));
        }
        let ids = |v: &[u32]| v.iter().map(|&i| PaneId(i)).collect::<Vec<_>>();
        assert_eq!(window_pane_ids(wid).collect::<Vec<_>>(), ids(&[0, 1, 2]));
        assert_eq!(
            window_pane_ids(wid).rev().collect::<Vec<_>>(),
            ids(&[2, 1, 0])
        );
        assert_eq!(window_z_pane_ids(wid).collect::<Vec<_>>(), ids(&[2, 0, 1]));
        assert_eq!(
            window_z_pane_ids(wid).rev().collect::<Vec<_>>(),
            ids(&[1, 0, 2])
        );
        // A body that removes the current pane still reaches the others.
        let mut seen = Vec::new();
        for wp in window_pane_ids(wid) {
            seen.push(wp);
            pane_list_remove(wid, PaneList::Panes, wp);
        }
        assert_eq!(seen, ids(&[0, 1, 2]));

        assert_eq!(window_pane_z_prev_id(wid, PaneId(0)), Some(PaneId(2)));
        assert_eq!(window_pane_z_prev_id(wid, PaneId(2)), None);
        assert_eq!(window_pane_find_id(1), Some(PaneId(1)));
        assert_eq!(window_pane_find_id(7), None);
        assert_eq!(window_find_id(912), Some(wid));
        assert_eq!(window_find_id(913), None);
        assert_eq!(window_pane_screen_ptr_id(PaneId(7)), null_mut());
        let base = with_state(|st| {
            st.panes
                .with_any(PaneId(1), |p| (&raw const p.base).cast_mut())
        });
        assert_eq!(Some(window_pane_screen_ptr_id(PaneId(1))), base);

        // A pane with no event has no data, and its offset does not move.
        let offset = window_pane_offset { used: 0 };
        assert_eq!(
            window_pane_get_new_data_id(PaneId(1), offset, <[u8]>::len),
            Some(0)
        );
        assert_eq!(
            window_pane_get_new_data_id(PaneId(7), offset, <[u8]>::len),
            None
        );
        let advance = |mut offset: window_pane_offset, size| {
            let buffer = window_pane_buffer(PaneId(1)).expect("the pane is in the table");
            buffer.advance(&mut offset, size);
            offset.used
        };
        assert_eq!(advance(offset, usize::MAX), 0);

        // An offset behind the start of the buffer wraps as in C: it goes to the end of the buffer
        // (the start plus its length, here 10 + 0).
        with_state(|s| s.panes.with_mut_any(PaneId(1), |p| p.base_offset = 10));
        let behind = window_pane_offset { used: 3 };
        assert_eq!(advance(behind, usize::MAX), 10);
        // It has no new data.
        let buffer = window_pane_buffer(PaneId(1)).expect("the pane is in the table");
        assert_eq!(buffer.new_size(behind), 0);
    }

    #[test]
    fn a_long_list_is_walked_in_order_and_a_change_in_the_body_is_seen() {
        let n = WALK_COPY as u32 + 3;
        let w = window_with_panes(914, n);
        let p: Vec<PaneId> = (0..n).map(PaneId).collect();
        for &wp in &p {
            pane_list_insert(w, PaneList::Panes, PaneListPos::Tail, wp);
        }
        assert_eq!(window_pane_ids(w).collect::<Vec<_>>(), p);
        let back: Vec<_> = p.iter().rev().copied().collect();
        assert_eq!(window_pane_ids(w).rev().collect::<Vec<_>>(), back);
        // The body takes out the next pane: the walk skips it (a long list asks at each step).
        let mut seen = Vec::new();
        for wp in window_pane_ids(w) {
            seen.push(wp);
            if wp == p[0] {
                pane_list_remove(w, PaneList::Panes, p[1]);
            }
        }
        assert_eq!(seen.len(), p.len() - 1);
        assert!(!seen.contains(&p[1]));
        // A short list does the same after a change: take out the pane after the next one.
        pane_list_insert(w, PaneList::Panes, PaneListPos::After(p[0]), p[1]);
        for &wp in &p[5..] {
            pane_list_remove(w, PaneList::Panes, wp);
        }
        let mut seen = Vec::new();
        for wp in window_pane_ids(w) {
            seen.push(wp);
            if wp == p[0] {
                pane_list_remove(w, PaneList::Panes, p[2]);
            }
        }
        assert_eq!(seen, [p[0], p[1], p[3], p[4]]);
        // A pane added in the body is not in the walk, and a walk that is over stays over.
        let mut walk = window_pane_ids(w);
        while walk.next().is_some() {}
        pane_list_insert(w, PaneList::Panes, PaneListPos::Tail, p[9]);
        assert!(walk.next().is_none());
    }

    #[test]
    fn the_list_functions_on_ids_count_walk_round_and_find_places() {
        window_with_panes(917, 3);
        let (w, ids) = (WindowId(917), [PaneId(0), PaneId(1), PaneId(2)]);
        for id in ids {
            window_pane_link_window_id(id, Some(w));
            pane_list_insert(w, PaneList::Panes, PaneListPos::Tail, id);
        }
        // Z order p2 p0 p1, stack of last panes p1 p0.
        for id in [ids[2], ids[0], ids[1]] {
            pane_list_insert(w, PaneList::ZIndex, PaneListPos::Tail, id);
        }
        window_pane_stack_push_id(w, ids[0]);
        window_pane_stack_push_id(w, ids[1]);

        assert_eq!(window_count_panes_id(w, true), 3);
        assert_eq!(window_count_panes_id(w, false), 3);
        assert!(window_has_pane_id(w, ids[1]));
        assert!(!window_has_pane_id(w, PaneId(9)));
        // The next pane wraps to the first, the previous to the last, and 0 stays.
        let some = Some;
        assert_eq!(
            window_pane_next_by_number_id(w, some(ids[1]), 0),
            some(ids[1])
        );
        assert_eq!(
            window_pane_next_by_number_id(w, some(ids[1]), 2),
            some(ids[0])
        );
        assert_eq!(window_pane_next_by_number_id(w, None, 1), some(ids[0]));
        assert_eq!(
            window_pane_previous_by_number_id(w, some(ids[0]), 1),
            some(ids[2])
        );
        assert_eq!(window_pane_previous_by_number_id(w, None, 0), None);
        // A pane that is not floating counts one after the floating panes in front of it.
        assert_eq!(window_pane_zindex_id(ids[1]), (1, true));
        assert_eq!(window_pane_zindex_id(PaneId(9)), (0, false));
        assert_eq!(window_pane_last_index_id(ids[1]), (0, true));
        assert_eq!(window_pane_last_index_id(ids[0]), (1, true));
        assert_eq!(window_pane_last_index_id(ids[2]), (2, false));
        // A pane that is not marked as visited stays in the stack.
        with_state(|st| {
            st.panes
                .with_mut_any(ids[1], |p| p.flags &= !window_pane_flags::PANE_VISITED)
        });
        window_pane_stack_remove_id(w, ids[1]);
        assert_eq!(window_last_pane_ids(w), [ids[1], ids[0]]);
        window_pane_stack_remove_id(w, ids[0]);
        assert_eq!(window_last_pane_ids(w), [ids[1]]);
    }

    fn window_last_pane_ids(w: WindowId) -> Vec<PaneId> {
        with_pane_list(w, PaneList::LastPanes, |v| v.iter().map(|i| i.id).collect()).unwrap()
    }

    #[test]
    fn the_setters_of_the_pane_links_write_the_ids() {
        let wid = window_with_panes(916, 2);
        let pid = PaneId(1);
        window_pane_link_window_id(PaneId(0), Some(wid));
        window_link_active_id(wid, Some(PaneId(0)));
        window_link_modal_id(wid, Some(pid));
        assert_eq!(pane_window_id(PaneId(0)), Some(wid));
        assert_eq!(window_links(wid), Some((Some(PaneId(0)), Some(pid))));
        #[cfg(debug_assertions)]
        graph_check();

        window_link_active_id(wid, None);
        window_link_modal_id(wid, None);
        window_pane_link_window_id(PaneId(0), None);
        assert_eq!(window_links(wid), Some((None, None)));
        assert_eq!(pane_window_id(PaneId(0)), None);
        #[cfg(debug_assertions)]
        graph_check();
    }

    #[test]
    fn the_stack_remove_takes_a_visited_pane_out_of_the_stack_that_holds_it() {
        let a = window_with_panes(912, 1);
        let p = PaneId(0);
        new_window(913, 1);
        let b = WindowId(913);
        // swap-pane between windows leaves a pane in the stack of its old window, and asks
        // for the remove with the other window.
        window_pane_stack_push_id(a, p);
        window_pane_stack_remove_id(b, p);
        assert!(pane_list_first(a, PaneList::LastPanes).is_none());
        assert!(!pane_flags(p).intersects(window_pane_flags::PANE_VISITED));
        // A pane that is not marked is left as it is.
        pane_list_insert(a, PaneList::LastPanes, PaneListPos::Head, p);
        window_pane_stack_remove_id(a, p);
        assert_eq!(
            pane_list_first(a, PaneList::LastPanes).map(|i| i.id),
            Some(p)
        );
    }

    thread_local! {
        static FOCUS_SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// Says the name of the event and whether the pane in `data` has the flag `PANE_FOCUSED` while
    /// the sink runs. The read of the pane panics if a scope of the table of panes is active.
    fn cb_focus(name: &str, _ep: &event_payload, data: *mut c_void) {
        let focused =
            pane_flags(PaneId(id_from_data(data))).intersects(window_pane_flags::PANE_FOCUSED);
        FOCUS_SEEN.with_borrow_mut(|seen| seen.push(format!("{name} focused={focused}")));
    }

    /// A pane with the focus flag that no client shows loses it, after the event runs with no
    /// scope of a table active. A pane that has exited, or is gone, is left as it is.
    #[test]
    fn the_focus_out_fires_its_event_outside_a_scope_and_then_clears_the_flag() {
        let w = window_with_panes(950, 2);
        window_pane_link_window_id(PaneId(0), Some(w));
        window_link_active_id(w, Some(PaneId(0)));
        with_state(|st| {
            st.panes.with_mut_any(PaneId(0), |p| {
                p.flags |= window_pane_flags::PANE_FOCUSED;
            });
            st.panes.with_mut_any(PaneId(1), |p| {
                p.flags |= window_pane_flags::PANE_FOCUSED | window_pane_flags::PANE_EXITED;
            });
        });
        let sink = add_sink("pane-focus-out", cb_focus, null_mut());
        window_pane_update_focus_id(PaneId(1));
        window_pane_update_focus_id(PaneId(9));
        assert!(FOCUS_SEEN.with_borrow(std::vec::Vec::is_empty));
        assert!(pane_flags(PaneId(1)).intersects(window_pane_flags::PANE_FOCUSED));
        window_pane_update_focus_id(PaneId(0));
        events_remove_sink(sink);
        assert_eq!(
            FOCUS_SEEN.with_borrow_mut(std::mem::take),
            ["pane-focus-out focused=true"]
        );
        assert!(!pane_flags(PaneId(0)).intersects(window_pane_flags::PANE_FOCUSED));
    }

    thread_local! {
        static MODE_LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn mode_log(line: impl Into<String>) {
        MODE_LOG.with_borrow_mut(|log| log.push(line.into()));
    }

    fn take_mode_log() -> Vec<String> {
        MODE_LOG.with_borrow_mut(std::mem::take)
    }

    /// Change the entry of a mode in a scope of the table of the modes, as the real modes do.
    fn touch_mode(mode: ModeId) {
        with_state(|st| st.modes.with_mut_any(mode, |wme| wme.prefix += 1));
    }

    // The functions of a test mode change the entry of their mode. They panic if the code that
    // calls them keeps a scope of the table of the modes open: this is the check of the tests
    // below.
    fn test_mode_init(
        mode: ModeId,
        _item: Option<CmdqItemId>,
        _fs: Option<cmd_find_state>,
        _args: Option<&args>,
    ) -> bool {
        touch_mode(mode);
        mode_log("init");
        true
    }

    fn test_mode_refuse(
        _mode: ModeId,
        _item: Option<CmdqItemId>,
        _fs: Option<cmd_find_state>,
        _args: Option<&args>,
    ) -> bool {
        mode_log("refuse");
        false
    }

    fn test_mode_free(mode: ModeId) {
        touch_mode(mode);
        let pane = with_state(|st| st.modes.with_any(mode, |wme| wme.pane)).unwrap();
        mode_log(format!(
            "free (modes in the list: {})",
            window_pane_mode_ids(pane).len()
        ));
    }

    fn test_mode_resize(mode: ModeId, sx: u32, sy: u32) {
        touch_mode(mode);
        mode_log(format!("resize {sx}x{sy}"));
    }

    fn test_mode_with_screen(_mode: ModeId, _f: &mut dyn FnMut(&mut screen)) {}

    const fn test_ops(
        init: fn(ModeId, Option<CmdqItemId>, Option<cmd_find_state>, Option<&args>) -> bool,
    ) -> ModeOps {
        ModeOps {
            init,
            free: test_mode_free,
            resize: test_mode_resize,
            update: None,
            style_changed: None,
            key: None,
            key_table: None,
            command: None,
            formats: None,
            get_screen: None,
            with_screen: test_mode_with_screen,
        }
    }

    static TEST_MODE_A: window_mode = window_mode {
        name: "test-a",
        default_format: None,
        flags: 0,
        ops: test_ops(test_mode_init),
    };

    static TEST_MODE_NO_STACK: window_mode = window_mode {
        name: "test-no-stack",
        default_format: None,
        flags: WINDOW_MODE_NO_STACK,
        ops: test_ops(test_mode_init),
    };

    static TEST_MODE_REFUSE: window_mode = window_mode {
        name: "test-refuse",
        default_format: None,
        flags: 0,
        ops: test_ops(test_mode_refuse),
    };

    /// A pane with no window, in the table.
    fn mode_pane() -> PaneId {
        let b = Box::new(window_pane::new(0, None, None, 80, 24));
        with_state(|s| s.panes.insert(PaneId(0), b, 1));
        PaneId(0)
    }

    fn set_mode(id: PaneId, mode: &'static window_mode) -> i32 {
        window_pane_set_mode_id(id, None, mode, None, None, None)
    }

    fn shown(id: PaneId) -> Option<ShownScreen> {
        with_state(|st| st.panes.with_any(id, |p| p.screen))
    }

    #[test]
    fn a_mode_starts_stacks_and_ends_in_the_order_of_the_modes() {
        let id = mode_pane();
        assert_eq!(set_mode(id, &TEST_MODE_A), 0);
        assert_eq!(take_mode_log(), ["init"]);
        let a = window_pane_mode_first_id(id).unwrap();
        assert_eq!(shown(id), Some(ShownScreen::Mode(a)));

        // The same mode again is refused and does not start twice.
        assert_eq!(set_mode(id, &TEST_MODE_A), 1);
        assert!(take_mode_log().is_empty());

        // A mode that cannot start leaves the list as it was.
        assert_eq!(set_mode(id, &TEST_MODE_REFUSE), 1);
        assert_eq!(take_mode_log(), ["refuse"]);
        assert_eq!(window_pane_mode_ids(id), [a]);
        assert_eq!(shown(id), Some(ShownScreen::Mode(a)));

        // Another mode stacks on the first one, and it shows.
        assert_eq!(set_mode(id, &TEST_MODE_NO_STACK), 0);
        take_mode_log();
        let b = window_pane_mode_first_id(id).unwrap();
        assert_eq!(window_pane_mode_ids(id), [b, a]);
        assert_eq!(shown(id), Some(ShownScreen::Mode(b)));

        // The mode that ends is out of the list when it is freed. The mode below shows, with the
        // size of the pane.
        window_pane_reset_mode_id(id);
        assert_eq!(
            take_mode_log(),
            ["free (modes in the list: 1)", "resize 80x24"]
        );
        assert!(!with_state(|st| st.modes.contains(b)));
        assert_eq!(shown(id), Some(ShownScreen::Mode(a)));

        window_pane_reset_mode_id(id);
        assert_eq!(take_mode_log(), ["free (modes in the list: 0)"]);
        assert_eq!(shown(id), Some(ShownScreen::Base));
        assert!(window_pane_mode_ids(id).is_empty());

        // A pane with no mode does nothing.
        window_pane_reset_mode_id(id);
        assert!(take_mode_log().is_empty());
    }

    #[test]
    fn a_mode_that_cannot_start_leaves_no_entry() {
        let id = mode_pane();
        assert_eq!(set_mode(id, &TEST_MODE_REFUSE), 1);
        assert_eq!(take_mode_log(), ["refuse"]);
        assert!(window_pane_mode_ids(id).is_empty());
        assert_eq!(shown(id), Some(ShownScreen::Base));
        // A pane that is gone takes no mode.
        assert_eq!(set_mode(PaneId(99), &TEST_MODE_A), 1);
        assert!(take_mode_log().is_empty());
    }

    #[test]
    fn a_mode_that_does_not_stack_leaves_before_the_next_one_starts() {
        let id = mode_pane();
        assert_eq!(set_mode(id, &TEST_MODE_NO_STACK), 0);
        assert_eq!(set_mode(id, &TEST_MODE_A), 0);
        assert_eq!(
            take_mode_log(),
            ["init", "free (modes in the list: 0)", "init"]
        );
        assert_eq!(window_pane_mode_ids(id).len(), 1);
    }

    #[test]
    fn all_the_modes_of_a_pane_end_and_the_pane_shows_its_screen() {
        let id = mode_pane();
        set_mode(id, &TEST_MODE_A);
        set_mode(id, &TEST_MODE_NO_STACK);
        take_mode_log();
        let modes = window_pane_mode_ids(id);
        window_pane_reset_mode_all_id(id);
        assert_eq!(
            take_mode_log(),
            [
                "free (modes in the list: 1)",
                "resize 80x24",
                "free (modes in the list: 0)"
            ]
        );
        assert!(
            modes
                .iter()
                .all(|&m| !with_state(|st| st.modes.contains(m)))
        );
        assert_eq!(shown(id), Some(ShownScreen::Base));
    }
}
