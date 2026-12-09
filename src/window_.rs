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

use crate::compat::HOST_NAME_MAX;
use crate::json::is_c_space;
use crate::libc::{
    FIONREAD, FNM_CASEFOLD, TIOCSWINSZ, close, fnmatch, free, gethostname, gettimeofday, ioctl,
    regcomp, regex_t, regexec, regfree, winsize,
};
use crate::options_::{options_create, options_get_number___, options_set_parent};
#[cfg(feature = "utempter")]
use crate::utempter::utempter_remove_record;
use crate::*;

/// Default pixel cell sizes.
pub const DEFAULT_XPIXEL: u32 = 16;
pub const DEFAULT_YPIXEL: u32 = 32;

#[repr(C)]
#[derive(Copy, Clone)]
pub struct window_pane_input_data {
    item: *mut cmdq_item,
    wp: u32,
    file: *mut client_file,
}

impl winlink {
    /// A winlink with an index and no session or window, in no index and in no list.
    fn new(id: WinlinkId, idx: i32) -> Self {
        Self {
            id,
            idx,
            session_id: None,
            session: null_mut(),
            window: null_mut(),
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
    with_state(|st| st.winlinks.insert(id, Box::new(winlink::new(id, idx)), 0));
    index.insert(idx, id);

    Some(id)
}

/// The winlink in an index that shows a window (adapter for the old callers that have the index
/// and the window as pointers).
///
/// # Safety
/// `wwl` points to an index that stays valid for this call.
pub unsafe fn winlink_find_by_window(
    wwl: *mut winlinks,
    w: *mut window,
) -> Option<NonNull<winlink>> {
    // SAFETY: the caller gives a valid index. The reference lives for this call only.
    index_find(unsafe { &*wwl }, |wl| wl.window == w).and_then(|id| NonNull::new(winlink_ptr(id)))
}

/// The winlink at a window index, or null (adapter for the old callers that have the index as a
/// pointer).
///
/// # Safety
/// `wwl` points to an index that stays valid for this call.
pub unsafe fn winlink_find_by_index(wwl: *mut winlinks, idx: i32) -> *mut winlink {
    // SAFETY: the caller gives a valid index. The reference lives for this call only.
    index_at(unsafe { &*wwl }, idx).map_or(null_mut(), winlink_ptr)
}

/// The number of winlinks in an index (adapter for the old callers that have the index as a
/// pointer).
///
/// # Safety
/// `wwl` points to an index that stays valid for this call.
pub unsafe fn winlink_count(wwl: *mut winlinks) -> u32 {
    // SAFETY: the caller gives a valid index. The reference lives for this call only.
    unsafe { (*wwl).len() as u32 }
}

/// Add a winlink to an index at `idx` (a negative `idx` asks for the first free index from `!idx`
/// on), or null if the index is in use (adapter for the old callers that have the index as a
/// pointer). The winlink has no session and no window yet.
///
/// # Safety
/// `wwl` points to an index that stays valid for this call.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn winlink_add(wwl: *mut winlinks, idx: i32) -> *mut winlink {
    // SAFETY: the caller gives a valid index. The reference lives for this call only.
    index_add(unsafe { &mut *wwl }, idx).map_or(null_mut(), winlink_ptr)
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

/// Set the session of a winlink and the mirror pointer of it (adapter for the old callers that
/// have pointers).
///
/// # Safety
/// `wl` points to a live winlink and `s` to a live or closed session.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn winlink_set_session(wl: *mut winlink, s: *mut session) {
    // SAFETY: the caller gives a valid winlink and session.
    winlink_set_session_id(unsafe { (*wl).id }, SessionId(unsafe { (*s).id }));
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
    let window = window_ptr_any(w);
    let held = Held::with_drop_from(w, "winlink_set_window", "winlink_remove");
    with_state(|st| {
        st.winlinks.with_mut(wl, |x| {
            x.window = window;
            x.window_ref = Some(held);
        })
    });
}

/// Show a window in a winlink (adapter for the old callers that have pointers).
///
/// # Safety
/// `wl` points to a live winlink and `w` to a live or closed window.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn winlink_set_window(wl: *mut winlink, w: *mut window) {
    // SAFETY: the caller gives a valid winlink and window.
    winlink_set_window_id(unsafe { (*wl).id }, WindowId(unsafe { (*w).id }));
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

/// Remove a winlink from an index and free it (adapter for the old callers that have the index
/// and the winlink as pointers). The index is the one of the session, or an old one that a
/// caller took with `RbIndex::take`.
///
/// # Safety
/// `wwl` points to an index that stays valid for this call, and `wl` to a live winlink.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn winlink_remove(wwl: *mut winlinks, wl: *mut winlink) {
    // SAFETY: the caller gives a valid winlink.
    let (id, idx) = unsafe { ((*wl).id, (*wl).idx) };

    // The reference goes before the winlink leaves the index, as in C: the last reference
    // destroys the window and fires "window-closed" while the winlink is still in the index.
    winlink_drop_window(id);

    // SAFETY: the caller gives a valid index. The reference lives for this step only, so the
    // hooks that the step before fired did not run with a reference to the index.
    let index = unsafe { &mut *wwl };
    if index.get(&idx) == Some(id) {
        index.remove(&idx);
    }
    winlink_free(id);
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

/// Set the session of a winlink and the mirror pointer of it (the only writer of both).
pub fn winlink_set_session_id(wl: WinlinkId, s: SessionId) {
    let session = session_ptr_any(s);
    with_state(|st| {
        st.winlinks.with_mut(wl, |x| {
            x.session_id = Some(s);
            x.session = session;
        })
    });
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

/// The winlink after another one in the index of its session, or null (adapter for the old
/// callers that have a pointer).
///
/// # Safety
/// `wl` points to a live winlink.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects use it")
)]
pub unsafe fn winlink_next(wl: *mut winlink) -> *mut winlink {
    // SAFETY: the caller gives a valid winlink.
    winlink_next_id(unsafe { (*wl).id }).map_or(null_mut(), winlink_ptr)
}

/// The winlink before another one in the index of its session, or null (adapter for the old
/// callers that have a pointer).
///
/// # Safety
/// `wl` points to a live winlink.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects use it")
)]
pub unsafe fn winlink_previous(wl: *mut winlink) -> *mut winlink {
    // SAFETY: the caller gives a valid winlink.
    winlink_previous_id(unsafe { (*wl).id }).map_or(null_mut(), winlink_ptr)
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

/// Take a winlink out of the stack of the last windows of a session (adapter for the old callers
/// that have pointers). A null winlink is not removed.
///
/// # Safety
/// `s` points to a live or closed session, and `wl` is null or points to a live winlink.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn winlink_stack_remove(s: *mut session, wl: *mut winlink) {
    if wl.is_null() {
        return;
    }

    // SAFETY: the caller gives a valid session and winlink.
    winlink_stack_remove_id(SessionId(unsafe { (*s).id }), unsafe { (*wl).id });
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

    // The references change places in two steps; the mirror pointers of the windows go with them.
    let (pa, pb) = (window_ptr_any(wa), window_ptr_any(wb));
    let held_a = with_state(|st| {
        st.winlinks.with_mut(a, |x| {
            x.window = pb;
            x.window_ref.take()
        })
    })
    .flatten();
    let held_b = with_state(|st| {
        st.winlinks.with_mut(b, |x| {
            x.window = pa;
            std::mem::replace(&mut x.window_ref, held_a)
        })
    })
    .flatten();
    with_state(|st| st.winlinks.with_mut(a, |x| x.window_ref = held_b));
    with_state(|st| st.windows.with_mut_any(wb, |w| w.winlinks.push(a)));
    with_state(|st| st.windows.with_mut_any(wa, |w| w.winlinks.push(b)));
}

/// Swap the windows of two winlinks (adapter for the old callers that have pointers).
///
/// # Safety
/// `a` and `b` point to two different winlinks that have a window.
pub unsafe fn winlink_swap_windows(a: *mut winlink, b: *mut winlink) {
    // SAFETY: the caller gives valid winlinks.
    winlink_swap_windows_id(unsafe { (*a).id }, unsafe { (*b).id });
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

/// The winlinks that show a window, in the order of the links (adapter for the old loops over
/// `w.winlinks`). The walk has the next winlink before the body of a loop runs (see `IdWalk`).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn window_winlinks(w: *const window) -> impl Iterator<Item = NonNull<winlink>> {
    // SAFETY: the caller gives a valid window. The walk asks the table for the winlinks, so it
    // does not keep the pointer.
    window_winlink_ids(WindowId(unsafe { (*w).id }))
        .filter_map(|id| with_state(|st| st.winlinks.find(id)))
}

/// The winlinks in the stack of the last windows of a session, the top first (adapter for the old
/// loops over `s.lastw`). The same walk as `window_winlinks`.
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_lastw(s: *const session) -> impl Iterator<Item = NonNull<winlink>> {
    // SAFETY: the caller gives a valid session. The walk asks the table for the winlinks, so it
    // does not keep the pointer.
    session_lastw_ids(SessionId(unsafe { (*s).id }))
        .filter_map(|id| with_state(|st| st.winlinks.find(id)))
}

/// The winlink on the top of the stack of the last windows of a session, or null if the stack is
/// empty (adapter for the old code that reads `s.lastw`).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn session_lastw_first(s: *const session) -> *mut winlink {
    // SAFETY: the caller gives a valid session.
    unsafe { (*s).lastw.first() }.map_or(null_mut(), |&id| winlink_ptr(id))
}

pub fn window_find_by_id(id: u32) -> *mut window {
    with_state(|s| s.windows.find(WindowId(id))).map_or(null_mut(), NonNull::as_ptr)
}

/// Set a number option of a window. A window that is gone, or has no options, changes nothing.
pub fn window_set_number_option_id(id: WindowId, name: &str, value: i64) {
    with_state(|st| {
        st.windows.with_mut_any(id, |win| {
            if let Some(oo) = win.options.as_mut() {
                oo.get_mut().set_number(name, value);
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

/// Make a window of a size in cells and in pixels of a cell (0 pixels: the default).
pub fn window_create_id(sx: u32, sy: u32, xpixel: u32, ypixel: u32) -> WindowId {
    // SAFETY: a new window has no precondition: the pointer is its own.
    let w = unsafe { window_create(sx, sy, xpixel, ypixel) };
    // SAFETY: `window_create` gave the pointer of the new window, which is in the table.
    WindowId(unsafe { (*w).id })
}

/// Set the name of a window as it is (the name ends at its first NUL byte), with no event and no
/// check: for the code that makes a window and gives it a name that it has cleaned.
pub fn window_store_name_id(id: WindowId, name: &[u8]) {
    with_state(|st| st.windows.with_mut_any(id, |win| win.set_name_bytes(name)));
}

/// Set the client that used a window last (the size of the window follows it with the option
/// `window-size latest`). A client that is gone from its table is kept as none.
pub fn window_set_latest_id(id: WindowId, c: ClientId) {
    let c = client_ptr_any(c);
    with_state(|st| st.windows.with_mut_any(id, |win| win.latest = c.cast()));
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

pub unsafe fn window_create(sx: u32, sy: u32, mut xpixel: u32, mut ypixel: u32) -> *mut window {
    if xpixel == 0 {
        xpixel = DEFAULT_XPIXEL;
    }
    if ypixel == 0 {
        ypixel = DEFAULT_YPIXEL;
    }
    // SAFETY: `options_create` gives a new set of options, which `OwnedOptions::from_raw` takes
    // over (so `&*options` is valid until the window frees it); `w` is the pointer that the table
    // gave back for the `Box` just inserted, and nothing removes the window before the end of
    // this block (`window_destroy` is the only function that does).
    unsafe {
        let id = take_next_window_id();
        let options = options_create(GLOBAL_W_OPTIONS);
        let zero_time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        let wn = Box::new(window {
            id,
            latest: null_mut(),
            name: CString::default(),
            name_event: Timer::new(),
            name_time: zero_time,
            alerts_timer: Timer::new(),
            offset_timer: Timer::new(),
            activity_time: zero_time,
            creation_time: zero_time,
            active_id: None,
            active: null_mut(),
            modal_id: None,
            modal: null_mut(),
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
            menu: null_mut(),
            menu_last_px: 0,
            menu_last_py: 0,
            last_new_pane_x: 0,
            last_new_pane_y: 0,
            sb: options_get_number___(&*options, "pane-scrollbars"),
            sb_pos: options_get_number___(&*options, "pane-scrollbars-position"),
            inside_cell: grid_cell::ZERO,
            outside_cell: grid_cell::ZERO,
            flags: window_flag::empty(),
            alerts_queued: 0,
            options: OwnedOptions::from_raw(options),
            winlinks: Vec::new(),
        });
        // The table owns the window until window_destroy takes it back.
        let w: *mut window = with_state(|s| s.windows.insert(WindowId(id), wn, 0)).as_ptr();

        if gettimeofday(&raw mut (*w).creation_time, null_mut()) != 0 {
            fatal("gettimeofday failed");
        }
        window_update_activity(WindowId(id));

        log_debug!(
            "{}: @{} create {}x{} ({}x{})",
            "window_create",
            (*w).id,
            sx,
            sy,
            (*w).xpixel,
            (*w).ypixel,
        );
        w
    }
}

unsafe fn window_destroy(w: *mut window) {
    // SAFETY: the caller gives a live window that the table holds (the `Box` is in the table
    // until the `remove` at the end of this block, which is the only place that frees it).
    // `window_destroy_panes` and `menu_destroy` run with `w` and do not free the window; the
    // panes of the window are valid until `window_destroy_panes` destroys them.
    unsafe {
        log_debug!(
            "window @{} destroyed ({} references)",
            (*w).id,
            window_references(WindowId((*w).id))
        );

        // Reset the zoom by hand: window_unzoom can fire events, which can release the last
        // reference to the window and destroy it again.
        if (*w).flags.intersects(window_flag::ZOOMED) {
            (*w).flags &= !window_flag::ZOOMED;
            for wp in window_panes(w).map(NonNull::as_ptr) {
                (*wp).flags &= !window_pane_flags::PANE_ZOOMED;
                (*wp).saved_layout_cell = None;
            }
        }
        with_state(|s| s.windows.close(WindowId((*w).id)));

        let wid = WindowId((*w).id);
        if let Some(root) = layout_root(wid) {
            layout_free_cell_id(wid, root, false);
        }
        if let Some(root) = layout_saved_root(wid) {
            layout_free_cell_id(wid, root, false);
        }
        (*w).old_layout = None;

        menu_destroy(w);
        window_destroy_panes(w);

        (*w).name_event.del();
        (*w).alerts_timer.del();
        (*w).offset_timer.del();

        // The drop frees the options here, as `options_free` did.
        drop((*w).options.take());

        let removed = with_state(|s| s.windows.remove(WindowId((*w).id)));
        debug_assert!(removed.as_deref().is_some_and(|b| std::ptr::eq(b, w)));
        // The drop frees the window (its options are taken out above, so it frees nothing else).
        drop(removed);
    }
}

/// Can a pane that has exited be destroyed now? False if the pane is gone (adapter for the code
/// that has an ID: the old function reads the pipe, the pty and the wait item of the pane).
pub fn window_pane_destroy_ready_id(id: PaneId) -> bool {
    let wp = pane_ptr_any(id);
    if wp.is_null() {
        return false;
    }
    // SAFETY: the table gave the pointer of a live or closed pane just now.
    unsafe { window_pane_destroy_ready(wp) }
}

pub unsafe fn window_pane_destroy_ready(wp: *mut window_pane) -> bool {
    let mut n = 0;
    // SAFETY: the caller gives a live or closed pane. While `pipe_fd` is not -1 the pane has a
    // pipe buffer event in `pipe_event` (the pipe code sets both together); `fd` is the pty
    // of the pane, and `n` is a local int for the ioctl.
    unsafe {
        if (*wp).pipe_fd != -1 && EVBUFFER_LENGTH((*(*wp).pipe_event).output) != 0 {
            return false;
        }
        // Not while the pty still has output to read, piped or not.
        if ioctl((*wp).fd, FIONREAD, &raw mut n) != -1 && n > 0 {
            return false;
        }

        if !(*wp).flags.intersects(window_pane_flags::PANE_EXITED) {
            return false;
        }

        // If a command queue item is blocked on this pane, wait for the exit status of the child
        // before destroying it.
        if !(*wp).wait_item.is_null()
            && !(*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY)
        {
            return false;
        }
        // The same for an editor, which needs the status to know if it has finished.
        if !(*wp).editor.is_null() && !(*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY) {
            return false;
        }
    }

    true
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

    if refs == 0
        && let Some(w) = with_state(|s| s.windows.get(id))
    {
        // SAFETY: the entry exists, so the window is valid. window_destroy takes it out.
        unsafe { window_destroy(w.as_ptr()) };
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
        // SAFETY: the pane stores strings and an argument vector that it owns, and the pane code
        // alone sets them.
        unsafe { window_pane_free_id(id) };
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
///
/// # Safety
/// `w` and `wp` are live or closed objects; `lastwp` is null, or a live or closed pane.
unsafe fn window_fire_pane_changed(w: *mut window, wp: *mut window_pane, lastwp: *mut window_pane) {
    let mut ep = event_payload_create();
    // SAFETY: the caller gives a valid pane, window, and last pane (or null for the last pane).
    let (pane, window, old_pane) = unsafe {
        (
            pane_id_of(wp),
            window_id_of(w),
            (!lastwp.is_null()).then(|| pane_id_of(lastwp)),
        )
    };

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

/// Rename a window (adapter for the old callers, which have a pointer and a C string).
///
/// # Safety
/// `w` is a valid window and `new_name` a NUL terminated string.
pub unsafe fn window_set_name(w: *mut window, new_name: *const u8, untrusted: bool) {
    // SAFETY: the caller gives a valid window and a C string.
    unsafe {
        window_set_name_id(
            WindowId((*w).id),
            CStr::from_ptr(new_name.cast()).to_bytes(),
            untrusted,
        );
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
    .unwrap_or(null_mut());
    let w = window_ptr_any(id);
    if !menu.is_null() {
        // SAFETY: the table gave the pointer of the window and of its menu, and the scope is over.
        unsafe {
            menu_resize(menu, w);
        }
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
    // SAFETY: the table gave the pointer of the window, and the scope is over.
    unsafe { redraw_invalidate_scene(w) };
}

/// Tell the kernel the size of the terminal of a pty (adapter for `ioctl`).
fn pty_set_window_size(fd: c_int, ws: winsize) -> bool {
    // SAFETY: TIOCSWINSZ reads a `winsize` and keeps no pointer to it.
    unsafe { ioctl(fd, TIOCSWINSZ, &ws) != -1 }
}

/// Tell the program in a pane that the pane has a new size.
pub fn window_pane_send_resize_id(wp: PaneId, sx: u32, sy: u32) {
    let Some((fd, window)) = with_state(|st| st.panes.with_any(wp, |p| (p.fd, p.window_id))) else {
        return;
    };
    if fd == -1 {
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
    // SAFETY: all zero bytes are a valid `winsize`.
    let mut ws: winsize = unsafe { core::mem::zeroed() };
    ws.ws_col = sx as u16;
    ws.ws_row = sy as u16;
    // C makes these sums in unsigned int and truncates them to 16 bits.
    ws.ws_xpixel = (xpixel as u16).wrapping_mul(ws.ws_col);
    ws.ws_ypixel = (ypixel as u16).wrapping_mul(ws.ws_row);

    // TODO sun ifdef

    if !pty_set_window_size(fd, ws) {
        fatal("ioctl failed");
    }
}

/// Tell the program in a pane that the pane has a new size (adapter for the old callers, which
/// have a pointer).
///
/// # Safety
/// `wp` is a valid pane.
pub unsafe fn window_pane_send_resize(wp: *mut window_pane, sx: u32, sy: u32) {
    // SAFETY: the caller gives a valid pane.
    window_pane_send_resize_id(unsafe { pane_id_of(wp) }, sx, sy);
}

/// Has the window a floating pane?
pub fn window_has_floating_panes_id(w: WindowId) -> bool {
    with_pane_list(w, PaneList::Panes, |v| {
        v.iter()
            // SAFETY: the pointer of an item is the table pointer of a live pane.
            .any(|i| unsafe { window_pane_is_floating(i.ptr.as_ptr()) })
    }) == Some(true)
}

/// Is the pane in the list of panes of the window?
pub fn window_has_pane_id(w: WindowId, wp: PaneId) -> bool {
    with_pane_list(w, PaneList::Panes, |v| v.iter().any(|i| i.id == wp)) == Some(true)
}

pub unsafe fn window_has_pane(w: *mut window, wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid window.
    let id = unsafe { window_id_of(w) };
    // `wp` can be a pointer to a freed pane (`cmd_find_valid_state`): only compare it, like C.
    with_pane_list(id, PaneList::Panes, |v| {
        v.iter().any(|i| i.ptr.as_ptr() == wp)
    }) == Some(true)
}

/// The ID of a pane, or none for null.
///
/// # Safety
/// `wp` is null or points to a live or closed pane.
unsafe fn pane_id_opt(wp: *mut window_pane) -> Option<PaneId> {
    // SAFETY: the caller gives a valid pane if it is not null.
    (!wp.is_null()).then(|| unsafe { pane_id_of(wp) })
}

/// Set the window of a pane, as an ID and a mirror pointer (the only writer of both).
pub fn window_pane_link_window_id(wp: PaneId, w: Option<WindowId>) {
    let ptr = w.map_or(null_mut(), window_ptr_any);
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.window_id = w;
            p.window = ptr;
        })
    });
}

/// Make the options of a window the parent of the options of a pane (adapter for the options code,
/// which links by pointer). Nothing happens if the pane has no options or the window is gone.
pub fn window_pane_set_options_parent_id(wp: PaneId, w: WindowId) {
    let parent = window_ptr_any(w);
    if parent.is_null() {
        return;
    }
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            let Some(oo) = p.options.as_mut() else {
                return;
            };
            // SAFETY: the table gave the pointer of a live or closed window just now. The options of
            // a window stay valid as long as the pane is in the window (the pane code sets the
            // parent again when the pane moves), as in C.
            unsafe {
                let parent = (*parent).options_ptr();
                options_set_parent(oo.get_mut(), parent);
            }
        })
    });
}

/// Take the palette of a pane from its options (adapter for the colour code, which reads the
/// options by pointer).
pub fn window_pane_palette_from_options_id(wp: PaneId) {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            let oo = p.options_ptr();
            // SAFETY: the options of the pane are valid while the pane is in the table.
            unsafe { colour_palette_from_option(Some(&mut p.palette), oo) };
        })
    });
}

/// Set the window of a pane (adapter for the old code that has pointers).
///
/// # Safety
/// `wp` points to a live or closed pane, and `w` is null or points to a live or closed window.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_pane_link_window(wp: *mut window_pane, w: *mut window) {
    // SAFETY: the caller gives a valid pane, and a valid window if it is not null.
    unsafe {
        window_pane_link_window_id(pane_id_of(wp), (!w.is_null()).then(|| window_id_of(w)));
    }
}

/// Set the active pane of a window, as an ID and a mirror pointer (the only writer of both).
pub fn window_link_active_id(w: WindowId, wp: Option<PaneId>) {
    let ptr = wp.map_or(null_mut(), pane_ptr_any);
    with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            w.active_id = wp;
            w.active = ptr;
        })
    });
}

/// Set the active pane of a window (adapter for the old code that has pointers).
///
/// # Safety
/// `w` points to a live or closed window, and `wp` is null or points to a live or closed pane.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_link_active(w: *mut window, wp: *mut window_pane) {
    // SAFETY: the caller gives a valid window, and a valid pane if it is not null.
    unsafe { window_link_active_id(window_id_of(w), pane_id_opt(wp)) }
}

/// Set the modal pane of a window, as an ID and a mirror pointer (the only writer of both).
pub fn window_link_modal_id(w: WindowId, wp: Option<PaneId>) {
    let ptr = wp.map_or(null_mut(), pane_ptr_any);
    with_state(|st| {
        st.windows.with_mut_any(w, |w| {
            w.modal_id = wp;
            w.modal = ptr;
        })
    });
}

/// Set the modal pane of a window (adapter for the old code that has pointers).
///
/// # Safety
/// `w` points to a live or closed window, and `wp` is null or points to a live or closed pane.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the tests of the objects set them up with it")
)]
pub unsafe fn window_link_modal(w: *mut window, wp: *mut window_pane) {
    // SAFETY: the caller gives a valid window, and a valid pane if it is not null.
    unsafe { window_link_modal_id(window_id_of(w), pane_id_opt(wp)) }
}

/// Is the cell at x,y inside the pane, borders of a floating pane included? False if the pane is
/// gone.
pub fn window_pane_contains_id(wp: PaneId, x: u32, y: u32) -> bool {
    pane_geometry(wp).is_some_and(|g| g.contains(x, y))
}

/// Is the cell at x,y inside the pane (adapter for the old callers that have a pointer)?
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_contains(wp: *mut window_pane, x: u32, y: u32) -> bool {
    // SAFETY: the caller gives a valid pane.
    window_pane_contains_id(unsafe { pane_id_of(wp) }, x, y)
}

pub fn window_update_focus_id(w: WindowId) {
    log_debug!("{}: @{}", "window_update_focus", w.0);
    let active = window_links(w).and_then(|l| l.0);
    // SAFETY: the table gives a pointer to a live pane, or null.
    unsafe { window_pane_update_focus(active.map_or(null_mut(), pane_ptr_any)) };
}

pub unsafe fn window_update_focus(w: *mut window) {
    if !w.is_null() {
        // SAFETY: the caller gives a valid window.
        window_update_focus_id(unsafe { window_id_of(w) });
    }
}

pub unsafe fn window_pane_update_focus(wp: *mut window_pane) {
    // SAFETY: the caller gives a live pane `wp`, or null (the block checks for it). The mirror
    // pointers it follows are `window` of the pane, `active` and `menu` of the window, and for each
    // client `session` and its `curw`. Only the link setters write them (always with their IDs,
    // and `graph_check` compares the two), so each is null or valid for a live object. As in C,
    // a session with an attached client has a current winlink. `event` is the buffer event of the
    // pty of the pane: a pane whose base screen has `MODE_FOCUSON` read its output from the pty.
    // `events_fire_pane` runs with no reference held.
    unsafe {
        let mut focused = false;

        if !wp.is_null() && !(*wp).flags.intersects(window_pane_flags::PANE_EXITED) {
            if wp != (*(*wp).window).active {
                focused = false;
            } else {
                for c in all_clients().map(NonNull::as_ptr) {
                    if !(*c).session.is_null()
                        && (*(*c).session).attached != 0
                        && (*c).flags.intersects(client_flag::FOCUSED)
                        && (*(*(*c).session).curw).window == (*wp).window
                        && (*c).overlay_draw.is_none()
                        && (*(*wp).window).menu.is_null()
                    {
                        focused = true;
                        break;
                    }
                }
            }
            if !focused && (*wp).flags.intersects(window_pane_flags::PANE_FOCUSED) {
                log_debug!("{}: %%{} focus out", "window_pane_update_focus", (*wp).id);
                if (*wp).base.mode.intersects(mode_flag::MODE_FOCUSON) {
                    bufferevent_write((*wp).event, c!("\x1b[O") as _, 3);
                }
                events_fire_pane("pane-focus-out", pane_id_of(wp));
                (*wp).flags &= !window_pane_flags::PANE_FOCUSED;
            } else if focused && !(*wp).flags.intersects(window_pane_flags::PANE_FOCUSED) {
                log_debug!("{}: %%{} focus in", "window_pane_update_focus", (*wp).id);
                if (*wp).base.mode.intersects(mode_flag::MODE_FOCUSON) {
                    bufferevent_write((*wp).event, c!("\x1b[I") as _, 3);
                }
                events_fire_pane("pane-focus-in", pane_id_of(wp));
                (*wp).flags |= window_pane_flags::PANE_FOCUSED;
            } else {
                log_debug!(
                    "{}: %%{} focus unchanged",
                    "window_pane_update_focus",
                    (*wp).id,
                );
            }
        }
    }
}

/// Make a pane the active pane of its window. False if it is active already, or the window has
/// another modal pane (nothing changes then).
pub fn window_set_active_pane_id(w: WindowId, wp: PaneId, notify: bool) -> bool {
    log_debug!("{}: pane %%{}", "window_set_active_pane", wp.0);

    let (wptr, wpptr) = (window_ptr_any(w), pane_ptr_any(wp));
    let Some((active, modal)) = window_links(w) else {
        return false;
    };
    if wptr.is_null() || wpptr.is_null() || active == Some(wp) {
        return false;
    }
    if modal.is_some() && modal != Some(wp) {
        return false;
    }
    // SAFETY: the table gives pointers to a live window and pane.
    unsafe {
        if (*wptr).flags.intersects(window_flag::ZOOMED) && !window_pane_is_visible(wpptr) {
            window_unzoom(wptr, 1);
        }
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

    let lastptr = lastwp.map_or(null_mut(), pane_ptr_any);
    // SAFETY: the table gives pointers to a live window and panes (`lastptr` can be null).
    unsafe {
        if options_get_number___::<i64>(&*GLOBAL_OPTIONS, "focus-events") != 0 {
            window_pane_update_focus(lastptr);
            window_pane_update_focus(wpptr);
        }

        tty_update_window_offset(wptr);
        server_redraw_window_id(w);

        if notify {
            window_fire_pane_changed(wptr, wpptr, lastptr);
        }
    }
    true
}

pub unsafe fn window_set_active_pane(w: *mut window, wp: *mut window_pane, notify: i32) -> i32 {
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    i32::from(window_set_active_pane_id(w, wp, notify != 0))
}

fn window_pane_get_palette(wp: Option<&window_pane>, c: i32) -> i32 {
    if let Some(wp) = wp {
        colour_palette_get(Some(&wp.palette), c)
    } else {
        -1
    }
}

pub unsafe fn window_redraw_active_switch(w: *mut window, wp: *mut window_pane) {
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    window_redraw_active_switch_id(w, wp);
}

/// Redraw the panes from `wp` to the active pane if their active and inactive styles differ, and
/// bring a floating pane to the front.
pub fn window_redraw_active_switch_id(w: WindowId, wp: PaneId) {
    let Some((active, modal)) = window_links(w) else {
        return;
    };
    if modal.is_some() && modal != Some(wp) {
        return;
    }
    if active == Some(wp) {
        return;
    }
    let wptr = window_ptr_any(w);
    let mut cur = wp;
    loop {
        let wp = pane_ptr_any(cur);
        if wp.is_null() {
            return;
        }
        // SAFETY: the table gives a pointer to a live or closed pane.
        unsafe {
            // If the active and inactive styles or palettes are different,
            // need to redraw the panes.
            let gc1 = &raw mut (*wp).cached_gc;
            let gc2 = &raw mut (*wp).cached_active_gc;
            if !grid_cells_look_equal(&*gc1, &*gc2) || (*wp).cached_dim != (*wp).cached_active_dim {
                (*wp).flags |= window_pane_flags::PANE_REDRAW;
            } else {
                let mut c1 = window_pane_get_palette(ptr_to_ref(wp), (*gc1).fg);
                let mut c2 = window_pane_get_palette(ptr_to_ref(wp), (*gc2).fg);
                if c1 != c2 {
                    (*wp).flags |= window_pane_flags::PANE_REDRAW;
                } else {
                    c1 = window_pane_get_palette(ptr_to_ref(wp), (*gc1).bg);
                    c2 = window_pane_get_palette(ptr_to_ref(wp), (*gc2).bg);
                    if c1 != c2 {
                        (*wp).flags |= window_pane_flags::PANE_REDRAW;
                    }
                }
            }
        }
        let active = window_links(w).and_then(|l| l.0);
        if active == Some(cur) {
            break;
        }

        // If the pane is floating, move to the front.
        // SAFETY: the table gives pointers to a live or closed pane and a live window.
        unsafe {
            if window_pane_is_floating(wp) {
                pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, cur);
                (*wp).flags |= window_pane_flags::PANE_REDRAW;
                redraw_invalidate_scene(wptr);
            }
        }

        match active {
            Some(a) => cur = a,
            None => break,
        }
    }
}

/// Does a floating pane, including its borders and scrollbar, overlap any cell of another pane,
/// including its scrollbar?
pub fn window_pane_floating_overlaps_id(fwp: PaneId, wp: PaneId) -> bool {
    let Some(f) = pane_geometry(fwp) else {
        return false;
    };
    f.floating && pane_geometry(wp).is_some_and(|o| f.overlaps(&o))
}

/// Does a floating pane overlap another pane (adapter for the old callers that have pointers)?
/// The first check needs no lookup: it is the common answer.
///
/// # Safety
/// `fwp` and `wp` are live or closed panes.
pub unsafe fn window_pane_floating_overlaps(fwp: *mut window_pane, wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives valid panes.
    unsafe {
        window_pane_is_floating(fwp)
            && window_pane_floating_overlaps_id(pane_id_of(fwp), pane_id_of(wp))
    }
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
    active_at(win.status, &z, x, y)
}

/// The pane at the cell x,y of a window (adapter for the old callers that have pointers).
///
/// # Safety
/// `w` is a live or closed window.
pub unsafe fn window_get_active_at(w: *mut window, x: u32, y: u32) -> *mut window_pane {
    // SAFETY: the caller gives a valid window.
    window_get_active_at_id(unsafe { window_id_of(w) }, x, y).map_or(null_mut(), pane_ptr_any)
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

    window_get_active_at_id(w, x, y)
}

/// Zoom a pane (adapter for `window_zoom`, which takes a pointer). -1 if the pane is gone, in a
/// zoomed window or alone in its window.
pub fn window_zoom_id(wp: PaneId) -> i32 {
    let wp = pane_ptr(wp);
    if wp.is_null() {
        return -1;
    }
    // SAFETY: the table gave the pointer of a live pane just now, and nothing removes it before
    // this call ends.
    unsafe { window_zoom(wp) }
}

/// Unzoom a window (adapter for `window_unzoom`, which takes a pointer). -1 if the window is gone
/// or not zoomed.
pub fn window_unzoom_id(w: WindowId, notify: bool) -> i32 {
    let w = window_ptr(w);
    if w.is_null() {
        return -1;
    }
    // SAFETY: the table gave the pointer of a live window just now, and nothing removes it before
    // this call ends.
    unsafe { window_unzoom(w, i32::from(notify)) }
}

pub unsafe fn window_zoom(wp: *mut window_pane) -> i32 {
    // SAFETY: the caller gives a live pane `wp` in a window. `window` is the mirror pointer of that
    // window (written with `window_id` by the link setter), and `active` is the mirror of
    // `active_id`: each is null or valid for a live object (a pane that is gone leaves the
    // list of its window first). The panes that `window_panes` gives are live panes of `w`, and
    // the loops write fields of panes and of the window but not the pane lists. The events fire
    // after the writes, with no reference held.
    unsafe {
        let w = (*wp).window;

        if (*w).flags.intersects(window_flag::ZOOMED) {
            return -1;
        }

        if window_count_panes(w, true) == 1 {
            return -1;
        }

        if (*w).active != wp
            && ((*w).active.is_null()
                || !(*(*w).active)
                    .flags
                    .intersects(window_pane_flags::PANE_FLOATOVERZOOM)
                || !window_pane_is_floating((*w).active))
        {
            window_set_active_pane(w, wp, 1);
        }
        (*wp).flags |= window_pane_flags::PANE_ZOOMED;

        for wp1 in window_panes(w).map(NonNull::as_ptr) {
            (*wp1).saved_layout_cell = (*wp1).layout_cell;
            (*wp1).layout_cell = None;
        }

        let root = (*w).layout.root();
        (*w).layout.set_saved_root(root);
        layout_init(window_id_of(w), pane_id_of(wp));
        for wp1 in window_panes(w).map(NonNull::as_ptr) {
            let saved = (*wp1)
                .saved_layout_cell
                .and_then(|id| (*w).layout.get(id))
                .filter(|lc| lc.flags & LAYOUT_CELL_FLOATING != 0)
                .map(|lc| lc.g);
            let Some(lg) = saved else {
                continue;
            };
            if wp1 == wp
                || !(*wp1)
                    .flags
                    .intersects(window_pane_flags::PANE_FLOATOVERZOOM)
            {
                continue;
            }
            if let Some(lc) = layout_floating_pane(window_id_of(w), Some(pane_id_of(wp)), lg) {
                layout_assign_pane(lc, pane_id_of(wp1), false);
            }
        }
        // A floating zoom target is now tiled, so put it behind the floats.
        if pane_cell_flags(wp, (*wp).saved_layout_cell)
            .is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0)
        {
            window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Tail);
        }
        (*w).flags |= window_flag::ZOOMED;
        events_fire_window("window-zoomed", window_id_of(w));
        events_fire_window("window-layout-changed", window_id_of(w));

        redraw_invalidate_scene(w);
        0
    }
}

pub unsafe fn window_unzoom(w: *mut window, notify: i32) -> i32 {
    // SAFETY: the caller gives a live window `w`. The panes that `window_panes` gives are live
    // panes of `w`; the loop writes fields of panes and of the layout tree of `w`, and changes no
    // pane list. `tree` is a reference to the layout tree of `w` that ends with each iteration,
    // before any call that reads the tree. `active` and `window` are mirror pointers written
    // with their IDs, each null or valid for a live object.
    unsafe {
        let mut zoomed: *mut window_pane = null_mut();

        if !(*w).flags.intersects(window_flag::ZOOMED) {
            return -1;
        }

        for wp in window_panes(w).map(NonNull::as_ptr) {
            if (*wp).flags.intersects(window_pane_flags::PANE_ZOOMED) {
                zoomed = wp;
            }
            if !(*wp)
                .flags
                .intersects(window_pane_flags::PANE_FLOATOVERZOOM)
            {
                continue;
            }
            if (*wp).flags.intersects(window_pane_flags::PANE_ZOOMED) {
                continue;
            }
            // The saved cell takes the geometry that the pane has now.
            let (Some(slc), Some(lc)) = ((*wp).saved_layout_cell, (*wp).layout_cell) else {
                continue;
            };
            let tree = &mut (*w).layout;
            let Some((g, fg)) = tree.get(lc).map(|c| (c.g, c.fg)) else {
                continue;
            };
            if let Some(saved) = tree.get_mut(slc) {
                saved.g = g;
                saved.fg = fg;
            }
        }

        (*w).flags &= !window_flag::ZOOMED;
        layout_free(window_id_of(w), false);
        let saved = (*w).layout.saved_root();
        (*w).layout.set_root(saved);
        (*w).layout.set_saved_root(None);

        for wp in window_panes(w).map(NonNull::as_ptr) {
            (*wp).layout_cell = (*wp).saved_layout_cell;
            (*wp).saved_layout_cell = None;
            (*wp).flags &= !window_pane_flags::PANE_ZOOMED;
        }
        // Put a floating zoom target back into the floating part of the list.
        if !zoomed.is_null() && window_pane_is_floating(zoomed) {
            window_pane_list_remove(w, PaneList::ZIndex, zoomed);
            if zoomed == (*w).active {
                window_pane_list_insert(w, PaneList::ZIndex, zoomed, PaneListPos::Head);
            } else {
                let wp = window_z_panes(w)
                    .map(NonNull::as_ptr)
                    .find(|&wp| !window_pane_is_floating(wp))
                    .unwrap_or(null_mut());
                if wp.is_null() {
                    window_pane_list_insert(w, PaneList::ZIndex, zoomed, PaneListPos::Tail);
                } else {
                    let pos = window_pane_list_before(wp);
                    window_pane_list_insert(w, PaneList::ZIndex, zoomed, pos);
                }
            }
        }
        layout_fix_panes(window_id_of(w), None);

        if notify != 0 {
            events_fire_window("window-unzoomed", window_id_of(w));
            events_fire_window("window-layout-changed", window_id_of(w));
        }

        redraw_invalidate_scene(w);
        0
    }
}

/// The pane the window is zoomed on: the last tiled pane in the z-order, or null if the window is
/// not zoomed.
pub unsafe fn window_zoomed_pane(w: *mut window) -> *mut window_pane {
    // SAFETY: the caller gives a live window `w`. The panes of `window_z_panes` are live panes of
    // `w`, and the body only reads them.
    unsafe {
        if !(*w).flags.intersects(window_flag::ZOOMED) {
            return null_mut();
        }
        window_z_panes(w)
            .rev()
            .map(NonNull::as_ptr)
            .find(|&wp| (*wp).layout_cell.is_some() && !window_pane_is_floating(wp))
            .unwrap_or(null_mut())
    }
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
            p.flags.intersects(window_pane_flags::PANE_FLOATOVERZOOM)
        })
    });
    over == Some(true) && layout_pane_is_floating(active)
}

/// Unzoom a window and note that it was zoomed (adapter for `window_push_zoom`). False if the
/// window is gone.
pub fn window_push_zoom_id(w: WindowId, always: bool, flag: bool) -> bool {
    let w = window_ptr(w);
    if w.is_null() {
        return false;
    }
    // SAFETY: the table gave the pointer of a live window just now, and nothing removes it before
    // this call ends.
    unsafe { window_push_zoom(w, always, flag) }
}

/// Zoom the pane again, if `window_push_zoom_id` noted a zoom (adapter for `window_pop_zoom`).
/// False if the window is gone.
pub fn window_pop_zoom_id(w: WindowId) -> bool {
    let w = window_ptr(w);
    if w.is_null() {
        return false;
    }
    // SAFETY: the table gave the pointer of a live window just now, and nothing removes it before
    // this call ends.
    unsafe { window_pop_zoom(w) }
}

pub unsafe fn window_push_zoom(w: *mut window, always: bool, flag: bool) -> bool {
    // SAFETY: the caller gives a live window `w`. The pane that `window_zoomed_pane` returns is
    // null or a live pane of `w`, and only its ID is kept.
    unsafe {
        let wp = window_zoomed_pane(w);

        log_debug!(
            "{}: @{} {}",
            "window_push_zoom",
            (*w).id,
            (flag && (*w).flags.intersects(window_flag::ZOOMED)) as i32,
        );
        if flag && (always || (*w).flags.intersects(window_flag::ZOOMED)) {
            (*w).flags |= window_flag::WASZOOMED;
        } else {
            (*w).flags &= !window_flag::WASZOOMED;
        }
        (*w).was_zoomed = if (*w).flags.intersects(window_flag::WASZOOMED) {
            pane_id_opt(wp)
        } else {
            None
        };
        window_unzoom(w, 1) == 0
    }
}

pub unsafe fn window_pop_zoom(w: *mut window) -> bool {
    // SAFETY: the caller gives a live window `w`. `pane_ptr_any` gives null or a pane that the
    // table holds, and `window_has_pane` checks that the pane is in `w` before `window_zoom`
    // uses it. `active` is the mirror of `active_id`: null (checked) or a valid live pane.
    unsafe {
        let mut wp = (*w).was_zoomed.map_or(null_mut(), pane_ptr_any);

        log_debug!(
            "{}: @{} {}",
            "window_pop_zoom",
            (*w).id,
            (*w).flags.intersects(window_flag::WASZOOMED) as i32,
        );
        if (*w).flags.intersects(window_flag::WASZOOMED) {
            (*w).flags &= !window_flag::WASZOOMED;
            (*w).was_zoomed = None;
            if !(*w).active.is_null()
                && (!(*(*w).active)
                    .flags
                    .intersects(window_pane_flags::PANE_FLOATOVERZOOM)
                    || !window_pane_is_floating((*w).active))
            {
                wp = (*w).active;
            }
            if wp.is_null() || !window_has_pane(w, wp) {
                wp = (*w).active;
            }
            if !wp.is_null() {
                return window_zoom(wp) == 0;
            }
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
    let wptr = window_ptr_any(w);
    if wptr.is_null() {
        return None;
    }
    let (sx, sy) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy)))?;
    let (active, modal) = window_links(w)?;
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
    let pos = match modal {
        _ if !flags.intersects(spawn_flags::SPAWN_FLOATING) => PaneListPos::Tail,
        Some(m) => PaneListPos::After(m),
        None => PaneListPos::Head,
    };
    pane_list_insert(w, PaneList::ZIndex, pos, wp);

    // SAFETY: `wptr` is the pointer that the table gave for the window `w` at the start of this
    // function (a non-null window that the table holds); no window is removed in between.
    unsafe { redraw_invalidate_scene(wptr) };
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
        st.panes.with_any(wp, |p| {
            p.options.as_ref().map(|o| o.get().string(name).to_vec())
        })
    })
    .flatten()
}

/// Set a string option of a pane. False if the pane or its options are gone, or the option cannot
/// be made.
pub fn window_pane_set_string_option_id(wp: PaneId, name: &str, value: &[u8]) -> bool {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.options
                .as_mut()
                .is_some_and(|o| o.get_mut().set_string(name, false, value).is_some())
        })
    }) == Some(true)
}

/// Set a number option of a pane (nothing if the pane or its options are gone).
pub fn window_pane_set_number_option_id(wp: PaneId, name: &str, value: i64) {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if let Some(o) = p.options.as_mut() {
                o.get_mut().set_number(name, value);
            }
        })
    });
}

/// Make a command queue item wait until the command of a pane exits (nothing if the pane is
/// gone); `window_pane_wait_finish_id` continues it.
pub fn window_pane_set_wait_item_id(wp: PaneId, item: CmdqItemId) {
    let item = cmdq_item_ptr(item);
    with_state(|st| st.panes.with_mut_any(wp, |p| p.wait_item = item));
}

/// Start to read the input of an empty pane from the client of the item (adapter for
/// `window_pane_start_input`). True if the item waits for the input; false if there is no input
/// to read (no client, or one that is attached) or the pane or the item is gone. The error is the
/// text of the message (the pane is not empty).
pub fn window_pane_start_input_id(wp: PaneId, item: CmdqItemId) -> Result<bool, String> {
    let (wp, item) = (pane_ptr(wp), cmdq_item_ptr(item));
    if wp.is_null() || item.is_null() {
        return Ok(false);
    }
    let mut cause: *mut u8 = null_mut();
    // SAFETY: the table gave the pointers of a live pane and a live item just now, and `cause`
    // is a pointer to write. The text of the cause is a C string that is freed here.
    unsafe {
        match window_pane_start_input(wp, item, &raw mut cause) {
            -1 => {
                let text = _s(cause).to_string();
                free_(cause);
                Err(text)
            }
            1 => Ok(false),
            _ => Ok(true),
        }
    }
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
    let wptr = window_ptr_any(w);
    if wptr.is_null() {
        return;
    }
    if pane_ptr_any(wp) == marked_wp() {
        // SAFETY: the function has no `with` scope or reference of the server state open here, and
        // clears the marked pane, which is the pane that this function removes.
        unsafe { server_clear_marked() };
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
            // SAFETY: the table gives pointers to a live window and panes.
            unsafe { window_fire_pane_changed(wptr, pane_ptr_any(a), pane_ptr_any(wp)) };
            window_update_focus_id(w);
        }
    } else if modal == Some(wp) {
        window_link_modal_id(w, None);
        with_state(|st| st.windows.with_mut_any(w, |w| w.modal_last = None));
    }
    // SAFETY: the table gives a pointer to a live window.
    unsafe { redraw_invalidate_scene(wptr) };
}

/// Take a pane out of a window and destroy it.
pub fn window_remove_pane_id(w: WindowId, wp: PaneId) {
    window_lost_pane_id(w, wp);

    pane_list_remove(w, PaneList::Panes, wp);
    pane_list_remove(w, PaneList::ZIndex, wp);
    // SAFETY: the table gives a pointer to a live or closed window. The pointers that the pane
    // stores are valid, as the pane code keeps them; `window_pane_destroy_id` is the last use of
    // the pane.
    unsafe {
        redraw_invalidate_scene(window_ptr_any(w));
        window_pane_destroy_id(wp);
    }
}

/// The `pane-base-index` of a window (0 if the window is gone).
fn pane_base_index(w: WindowId) -> u32 {
    let wptr = window_ptr_any(w);
    if wptr.is_null() {
        return 0;
    }
    // SAFETY: the table gives a pointer to a live or closed window.
    unsafe { options_get_number___::<u32>(&*(*wptr).options_ptr(), "pane-base-index") }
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

pub unsafe fn window_pane_at_index(w: *mut window, idx: u32) -> *mut window_pane {
    // SAFETY: the caller gives a valid window.
    window_pane_at_index_id(unsafe { window_id_of(w) }, idx).map_or(null_mut(), pane_ptr_any)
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

pub unsafe fn window_pane_index(wp: *mut window_pane, i: *mut u32) -> i32 {
    // SAFETY: the caller gives a valid pane and a place for the number.
    unsafe {
        let (at, found) = window_pane_index_id(pane_id_of(wp));
        *i = at;
        if found { 0 } else { -1 }
    }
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

/// The flags of the cell of a pane with this ID, if the cell is in the layout of the window of
/// the pane.
///
/// # Safety
/// `wp` is a valid pane, and its window is null or valid.
unsafe fn pane_cell_flags(wp: *mut window_pane, id: Option<LayoutCellId>) -> Option<i32> {
    // SAFETY: the caller gives a valid pane with a window that is null or valid.
    unsafe {
        if (*wp).window.is_null() {
            return None;
        }
        (*(*wp).window).layout.get(id?).map(|lc| lc.flags)
    }
}

/// Whether a pane is floating: the flag is in its layout cell.
pub unsafe fn window_pane_is_floating(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane.
    unsafe { pane_cell_flags(wp, (*wp).layout_cell).is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0) }
}

/// The place of a pane in the stacking order: the number of floating panes in front of it, and one
/// more for a tiled pane (which is behind all of them). -1 if the pane is not in the window.
pub fn window_pane_zindex_id(wp: PaneId) -> (u32, bool) {
    let Some(w) = pane_window_id(wp) else {
        return (0, false);
    };
    with_pane_list(w, PaneList::ZIndex, |v| {
        let mut i = 0;
        for item in v {
            // SAFETY: the pointer of an item is the table pointer of a live pane.
            let floating = unsafe { window_pane_is_floating(item.ptr.as_ptr()) };
            if item.id == wp {
                return (i + u32::from(!floating), true);
            }
            i += u32::from(floating);
        }
        (i, false)
    })
    .unwrap_or((0, false))
}

pub unsafe fn window_pane_zindex(wp: *mut window_pane, i: *mut u32) -> i32 {
    // SAFETY: the caller gives a valid pane and a place for the number.
    unsafe {
        let (at, found) = window_pane_zindex_id(pane_id_of(wp));
        *i = at;
        if found { 0 } else { -1 }
    }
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
            // SAFETY: the pointer of an item is the table pointer of a live pane.
            .filter(|i| with_floating || !unsafe { window_pane_is_floating(i.ptr.as_ptr()) })
            .count() as u32
    })
    .unwrap_or(0)
}

/// The panes in a list of a window, in order.
pub fn window_pane_ids_of(w: WindowId, list: PaneList) -> Vec<PaneId> {
    with_pane_list(w, list, |v| v.iter().map(|i| i.id).collect()).unwrap_or_default()
}

/// Count the panes of a window, with the floating panes if `with_floating` is set.
pub unsafe fn window_count_panes(w: *mut window, with_floating: bool) -> u32 {
    // SAFETY: the caller gives a valid window.
    window_count_panes_id(unsafe { window_id_of(w) }, with_floating)
}

/// Destroy all the panes of a window.
pub fn window_destroy_panes_id(w: WindowId) {
    while let Some(i) = pane_list_first(w, PaneList::LastPanes) {
        window_pane_stack_remove_id(w, i.id);
    }

    while let Some(i) = pane_list_first(w, PaneList::Panes) {
        pane_list_remove(w, PaneList::Panes, i.id);
        pane_list_remove(w, PaneList::ZIndex, i.id);
        // SAFETY: the pointers that the pane stores are valid, as the pane code keeps them.
        unsafe { window_pane_destroy_id(i.id) };
    }
    // The cached scenes point to the panes that are gone.
    // SAFETY: the table gives a pointer to a live window.
    unsafe { redraw_invalidate_scene(window_ptr_any(w)) };
}

pub unsafe fn window_destroy_panes(w: *mut window) {
    // SAFETY: the caller gives a valid window.
    window_destroy_panes_id(unsafe { window_id_of(w) });
}

/// The flags of a winlink for the `window_flags` format: # activity (## with `escape`), ! bell,
/// ~ silence, * current, - last, M marked, O modal, Z zoomed.
///
/// # Safety
/// `wl` is a valid winlink with a valid session and window.
pub unsafe fn window_printable_flags(wl: *mut winlink, escape: i32) -> String {
    // SAFETY: the caller gives a valid winlink with a session and a window.
    unsafe {
        let s = (*wl).session;

        let mut flags = String::with_capacity(12);
        if (*wl).flags.intersects(winlink_flags::WINLINK_ACTIVITY) {
            flags.push('#');
            if escape != 0 {
                flags.push('#');
            }
        }
        if (*wl).flags.intersects(winlink_flags::WINLINK_BELL) {
            flags.push('!');
        }
        if (*wl).flags.intersects(winlink_flags::WINLINK_SILENCE) {
            flags.push('~');
        }
        if wl == (*s).curw {
            flags.push('*');
        }
        if wl == session_lastw_first(s) {
            flags.push('-');
        }
        if server_check_marked() && wl == marked_wl() {
            flags.push('M');
        }
        if !(*(*wl).window).modal.is_null() {
            flags.push('O');
        }
        if (*(*wl).window).flags.intersects(window_flag::ZOOMED) {
            flags.push('Z');
        }
        flags
    }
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
    if pane_flags.intersects(window_pane_flags::PANE_FLOATOVERZOOM) {
        flags.push('A');
    }
    if modal == Some(wp) {
        flags.push('O');
    }
    flags
}

/// Is a pane floating? False if the pane is gone. The flag is in the layout cell of the pane,
/// which is in the layout of the window of the pane.
fn pane_is_floating_id(id: PaneId) -> bool {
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

/// The flags of a pane for the `pane_flags` format (adapter for the old code that has pointers).
///
/// # Safety
/// `wp` points to a live or closed pane.
pub unsafe fn window_pane_printable_flags(wp: *mut window_pane) -> String {
    // SAFETY: the caller gives a valid pane.
    window_pane_printable_flags_id(unsafe { pane_id_of(wp) })
}

pub fn window_pane_find_by_id_str(s: &str) -> *mut window_pane {
    if !s.starts_with('%') {
        return null_mut();
    }

    match strtonum_(&s[1..], 0, u32::MAX) {
        Ok(id) => window_pane_find_by_id(id),
        Err(_errstr) => null_mut(),
    }
}

pub fn window_pane_find_by_id(id: u32) -> *mut window_pane {
    with_state(|s| s.panes.find(PaneId(id))).map_or(null_mut(), NonNull::as_ptr)
}

/// The name of this host as bytes, or none if the system call fails.
fn host_name() -> Option<Vec<u8>> {
    let mut host = [0u8; HOST_NAME_MAX + 1];
    // SAFETY: the buffer is valid for a write of its length, and `gethostname` ends the name with
    // NUL when it fits (the last byte of the buffer stays 0 when it does not).
    let ok = unsafe { gethostname(host.as_mut_ptr(), size_of_val(&host)) } == 0;
    ok.then(|| {
        let end = host.iter().position(|&b| b == 0).unwrap_or(host.len());
        host[..end].to_vec()
    })
}

/// Make a pane in a window, with one reference (the window one: `window_pane_destroy` removes it).
/// The table owns the pane. Gives none if the window is gone.
pub fn window_pane_create_id(w: WindowId, sx: u32, sy: u32, hlimit: u32) -> Option<PaneId> {
    let parent = with_state(|st| st.windows.with_any(w, window::options_ptr))?;
    // The mirror pointer of the window (see `window_pane_link_window_id`).
    let window_ptr = window_ptr_any(w);
    let id = take_next_pane_id();
    let zero_time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `parent` is the set of options of the window, which the table holds, and nothing
    // has removed it since the lookup. The new set is owned by the pane only.
    let options = unsafe { OwnedOptions::from_raw(options_create(parent)) };
    // The list heads and `screen` point into the pane itself, so they are set after the pane has
    // its place.
    let mut wpn = Box::new(window_pane {
        id,
        active_point: 0,
        window_id: Some(w),
        window: window_ptr,
        options,
        layout_cell: None,
        saved_layout_cell: None,
        sx,
        sy,
        xoff: 0,
        yoff: 0,
        flags: window_pane_flags::PANE_STYLECHANGED,
        sb_slider_y: 0,
        sb_slider_h: 0,
        sb_auto_visible: false,
        sb_auto_timer: Timer::new(),
        scrollbar_style: style::ZERO,
        argc: 0,
        argv: null_mut(),
        shell: null_mut(),
        cwd: null_mut(),
        pid: 0,
        tty: [0; TTY_NAME_MAX],
        status: 0,
        dead_time: zero_time,
        wait_item: null_mut(),
        editor: null_mut(),
        output_generation: 0,
        agent_checked: 0,
        last_output_time: 0,
        last_prompt_time: 0,
        cmd_start_time: 0,
        cmd_end_time: 0,
        cmd_status: -1,
        fd: -1,
        event: null_mut(),
        offset: window_pane_offset { used: 0 },
        base_offset: 0,
        resize_queue: VecDeque::new(),
        resize_timer: Timer::new(),
        sync_timer: Timer::new(),
        sync_dirty: null_mut(),
        sync_dirty_size: 0,
        ictx: null_mut(),
        cached_gc: grid_cell::ZERO,
        cached_active_gc: grid_cell::ZERO,
        cached_dim: 0,
        cached_active_dim: 0,
        palette: colour_palette_init(),
        last_theme: client_theme::THEME_UNKNOWN,
        border_status_line: style_line_entry {
            expanded: null_mut(),
            ranges: None,
        },
        pipe_fd: -1,
        pipe_pid: 0,
        pipe_event: null_mut(),
        pipe_offset: window_pane_offset { used: 0 },
        screen: null_mut(),
        base: screen_new(sx, sy, hlimit),
        status_screen: screen_new(1, 1, 0),
        modes: Vec::new(),
        searchstr: None,
        searchregex: 0,
        prompt_id: None,
        prompt: null_mut(),
        prompt_cx: 0,
        border_gc_set: 0,
        border_gc: grid_cell::ZERO,
        active_border_gc_set: 0,
        active_border_gc: grid_cell::ZERO,
        control_bg: -1,
        control_fg: -1,
    });

    // These do not depend on the place of the pane.
    let oo = wpn.options_ptr();
    // SAFETY: `oo` is the set of options that the pane owns, valid until the free of the pane.
    unsafe {
        style_set_scrollbar_style_from_option(&raw mut wpn.scrollbar_style, oo);
        colour_palette_from_option(Some(&mut wpn.palette), oo);
        screen_set_default_cursor(&mut wpn.base, oo);
    }
    wpn.sb_auto_timer
        .set(window_pane_scrollbar_timer, id_bits(PaneId(id)));
    if let Some(host) = host_name() {
        screen_set_title(&mut wpn.base, &host, false);
    }

    // The table owns the pane until window_pane_free takes it back. A new pane has one reference,
    // that window_pane_destroy removes.
    let wp = PaneId(id);
    with_state(|s| s.panes.insert(wp, wpn, 1));
    // The pointers into the pane are set now that it has its place: the table keeps the Box on the
    // heap until it gives the Box back.
    with_state(|s| {
        s.panes.with_mut_any(wp, |p| {
            p.screen = &raw mut p.base;
        })
    });
    Some(wp)
}

/// Continue the command queue item that waits for the pane to exit (new-pane -W), with the exit
/// status of the pane as the status of the client.
///
/// # Safety
/// The wait item of the pane (the command queue item that new-pane -W stored) is null or a valid
/// item that is not continued yet.
pub unsafe fn window_pane_wait_finish_id(id: PaneId) {
    // The item and the status are read in one scope. The command queue runs after it.
    let waiting = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            let item = std::mem::replace(&mut wp.wait_item, null_mut());
            if item.is_null() {
                return None;
            }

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

    // SAFETY: the item is valid (see the safety section of this function), and the scope is over.
    unsafe {
        let c = cmdq_get_client(item);
        if !c.is_null() && (*c).session.is_null() {
            (*c).retval = retval;
        }
        cmdq_continue(item);
    }
}

// Free the modes without window_pane_reset_mode, which may try to destroy the pane again.
unsafe fn window_pane_free_modes(wp: *mut window_pane) {
    // SAFETY: the caller gives a live or closed pane `wp` that the table holds.
    let id = unsafe { pane_id_of(wp) };
    // Each entry is taken out of the list before its mode `free` function runs, so no entry is
    // freed twice, and the loop reads the head again each time. No mode function frees the pane.
    while let Some(wme) = window_pane_mode_take_first(id) {
        // SAFETY: the entry stays in the table until `window_mode_entry_remove`, so it is valid
        // for its mode function.
        unsafe { window_mode_free(wme) };
        // SAFETY: the entry is out of the list, and its free function has run.
        window_mode_entry_remove(unsafe { wme.as_ref().id });
    }

    // SAFETY: the caller gives a pane that the table holds.
    unsafe { (*wp).screen = &raw mut (*wp).base };
}

/// The entry of a mode, or none if the mode is gone.
pub fn window_mode_entry_find(mode: ModeId) -> Option<NonNull<window_mode_entry>> {
    with_state(|st| st.modes.find(mode))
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
fn window_pane_mode_take_first(id: PaneId) -> Option<NonNull<window_mode_entry>> {
    with_state(|st| {
        let mode = st
            .panes
            .with_mut_any(id, |p| (!p.modes.is_empty()).then(|| p.modes.remove(0)))
            .flatten()?;
        st.modes.get(mode)
    })
}

/// End the entry of a mode that left its pane (it frees the entry as C `free`).
fn window_mode_entry_remove(mode: ModeId) {
    // The entry is dropped here, after it left the table.
    drop(with_state(|st| st.modes.remove(mode)));
}

/// Start the mode of an entry. The result is the screen of the mode, null if the mode cannot start.
///
/// # Safety
/// `wme` is an entry of the table. `item`, `fs` and `args` are null or valid for the `init` function
/// of the mode.
unsafe fn window_mode_init(
    wme: NonNull<window_mode_entry>,
    item: *mut cmdq_item,
    fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    let (mode, id) = unsafe { ((*wme.as_ptr()).mode, (*wme.as_ptr()).id) };
    match &mode.ops {
        // SAFETY: the caller gives valid arguments for the mode.
        ModeOps::Raw(ops) => unsafe { (ops.init)(wme, item, fs, args) },
        ModeOps::Safe(ops) => {
            let item = (!item.is_null())
                // SAFETY: the caller gives a valid item if it is not null.
                .then(|| unsafe { cmdq_item_id_of(item) });
            // SAFETY: the caller gives a valid state and valid arguments if they are not null.
            let (fs, args) = unsafe { (fs.as_ref().copied(), args.as_ref()) };
            (ops.init)(id, item, fs, args).map_or(null_mut(), NonNull::as_ptr)
        }
    }
}

/// Run the `free` function of the mode of an entry.
///
/// # Safety
/// `wme` is an entry of the table that has left the list of its pane.
unsafe fn window_mode_free(wme: NonNull<window_mode_entry>) {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    let (mode, id) = unsafe { ((*wme.as_ptr()).mode, (*wme.as_ptr()).id) };
    match &mode.ops {
        // SAFETY: the caller gives a valid entry.
        ModeOps::Raw(ops) => unsafe { (ops.free)(wme) },
        ModeOps::Safe(ops) => (ops.free)(id),
    }
}

/// Tell the mode of an entry that the pane has a new size.
///
/// # Safety
/// `wme` is an entry of the table.
unsafe fn window_mode_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    let (mode, id) = unsafe { ((*wme.as_ptr()).mode, (*wme.as_ptr()).id) };
    match &mode.ops {
        // SAFETY: the caller gives a valid entry.
        ModeOps::Raw(ops) => unsafe { (ops.resize)(wme, sx, sy) },
        ModeOps::Safe(ops) => (ops.resize)(id, sx, sy),
    }
}

/// Close a pane: run what is waiting for it, free its modes, its pty, its input and its timers,
/// and remove the reference that the window had. The pane is freed when the last reference goes
/// (see `window_pane_free_id`). A pane that is destroyed or gone is left as it is.
///
/// # Safety
/// The pointers that the pane stores for other code are null or valid: the wait item, the editor,
/// the mode entries, the input context, the buffer events of the pty and of the pipe. Only the
/// code that makes them changes them.
unsafe fn window_pane_destroy_id(id: PaneId) {
    let wp = pane_ptr_any(id);
    if wp.is_null() {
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

    // SAFETY: `wp` is the pointer of the pane that the table holds, and it stays valid until the
    // last reference goes (the last step). The stored pointers are valid (see the safety section
    // of this function). No scope is active across a call below.
    unsafe {
        window_pane_wait_finish_id(id);
        spawn_editor_finish(wp);

        with_state(|s| s.panes.close(id));
        with_state(|s| {
            s.panes
                .with_mut_any(id, |p| p.flags |= window_pane_flags::PANE_DESTROYED)
        });
        window_pane_clear_prompt(id);

        window_pane_free_modes(wp);
        screen_write_clear_dirty(wp);

        let pty = with_state(|s| {
            s.panes
                .with_any(id, |p| (p.fd != -1).then_some((p.fd, p.event)))
        })
        .flatten();
        if let Some((fd, event)) = pty {
            #[cfg(feature = "utempter")]
            {
                utempter_remove_record(fd);
                libc::kill(libc::getpid(), libc::SIGCHLD);
            }
            bufferevent_free(event);
            with_state(|s| {
                s.panes.with_mut_any(id, |p| {
                    p.event = null_mut();
                    p.fd = -1;
                })
            });
            close(fd);
        }
        let ictx = with_state(|s| s.panes.with_any(id, |p| p.ictx)).unwrap_or(null_mut());
        if !ictx.is_null() {
            input_free(ictx);
            with_state(|s| s.panes.with_mut_any(id, |p| p.ictx = null_mut()));
        }

        let pipe = with_state(|s| {
            s.panes.with_any(id, |p| {
                (p.pipe_fd != -1).then_some((p.pipe_fd, p.pipe_event))
            })
        })
        .flatten();
        if let Some((fd, event)) = pipe {
            bufferevent_free(event);
            with_state(|s| {
                s.panes.with_mut_any(id, |p| {
                    p.pipe_event = null_mut();
                    p.pipe_fd = -1;
                })
            });
            close(fd);
        }

        with_state(|s| {
            s.panes.with_any(id, |p| {
                p.resize_timer.del();
                p.sync_timer.del();
                p.sb_auto_timer.del();
            })
        });
        window_pane_clear_resizes_id(id, false);

        window_pane_remove_ref_id(id, "window_pane_destroy");
    }
}

/// Free a pane when the last reference is gone: its screens, options, strings and palette, and
/// the pane itself.
///
/// # Safety
/// The strings and the argument vector that the pane stores (`cwd`, `shell`, `argv`, the expanded
/// pane border) are null or made by the allocator of the crate, and the pane owns them.
unsafe fn window_pane_free_id(id: PaneId) {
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
            let owned = (wp.cwd, wp.shell, wp.argc, wp.argv);
            wp.cwd = null_mut();
            wp.shell = null_mut();
            wp.argc = 0;
            wp.argv = null_mut();
            owned
        })
    });
    if let Some((cwd, shell, argc, argv)) = owned {
        // SAFETY: the pane owned these (see the safety section of this function), and the fields
        // are null now.
        unsafe {
            free(cwd as _);
            free(shell as _);
            cmd_free_argv(argc, argv);
        }
    }
    let expanded = with_state(|s| {
        s.panes.with_mut_any(id, |wp| {
            colour_palette_free(Some(&mut wp.palette));
            style_ranges_free(&mut wp.border_status_line.ranges);
            std::mem::replace(&mut wp.border_status_line.expanded, null_mut())
        })
    });
    if let Some(expanded) = expanded {
        // SAFETY: the pane owned the string (see the safety section of this function), and the
        // field is null now.
        unsafe { free_(expanded) };
    }
    // The drop frees the pane. The two screens, the palette and the options are empty after the
    // frees above, so their fields drop nothing more.
    drop(with_state(|s| s.panes.remove(id)));
}

extern "C-unwind" fn window_pane_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    // The pane is gone if its pty was closed: the destroy frees the buffer event before.
    let Some(wp) = with_state(|s| s.panes.find(id_from_bits::<PaneId>(data))) else {
        return;
    };
    let wp = wp.as_ptr();
    // SAFETY: the table gave the pointer of a live pane, and nothing has removed it. The pointers
    // that the pane stores for the pty and the pipe are valid while the pty is open.
    unsafe {
        let evb: *mut evbuffer = (*(*wp).event).input;
        let wpo: *mut window_pane_offset = &raw mut (*wp).pipe_offset;
        let size = EVBUFFER_LENGTH(evb);
        let mut new_size: usize = 0;

        if (*wp).pipe_fd != -1 {
            let new_data = window_pane_get_new_data(wp, wpo, &raw mut new_size);
            if new_size > 0 {
                bufferevent_write((*wp).pipe_event, new_data, new_size);
                window_pane_update_used_data(wp, wpo, new_size);
            }
        }

        log_debug!("%%{} has {} bytes", (*wp).id, size);
        for c in all_clients().map(NonNull::as_ptr) {
            if !(*c).session.is_null() && (*c).flags.intersects(client_flag::CONTROL) {
                control_write_output(c, wp);
            }
        }
        input_parse_pane(wp);
        bufferevent_disable((*wp).event, EV_READ);
    }
}

extern "C-unwind" fn window_pane_error_callback(
    _bufev: *mut bufferevent,
    _what: c_short,
    data: *mut c_void,
) {
    let id: PaneId = id_from_bits(data);
    let Some(wp) = with_state(|s| s.panes.find(id)) else {
        return;
    };
    let wp = wp.as_ptr();
    // SAFETY: the table gave the pointer of a live pane, and nothing has removed it. The pointers
    // that the pane stores for the pty and the pipe are valid while the pty is open.
    unsafe {
        log_debug!("%%{} error", (*wp).id);
        (*wp).flags |= window_pane_flags::PANE_EXITED;

        if window_pane_destroy_ready(wp) {
            server_destroy_pane(wp, 1);
        }
    }
}

/// Make the buffer event and the input parser of the pty of a pane, and start to read it.
pub fn window_pane_set_event_id(id: PaneId) {
    let Some(wp) = with_state(|s| s.panes.find(id)) else {
        return;
    };
    let wp = wp.as_ptr();
    let fd = with_state(|s| s.panes.with_any(id, |p| p.fd)).unwrap_or(-1);

    // SAFETY: the table gave the pointer of a live pane, and nothing has removed it. The buffer
    // event is new, and the pane stores it before the input parser reads it.
    unsafe {
        setblocking(fd, 0);

        let event = bufferevent_new(
            fd,
            Some(window_pane_read_callback),
            None,
            Some(window_pane_error_callback),
            id_bits(id),
        );
        if event.is_null() {
            fatalx("out of memory");
        }
        (*wp).event = event;
        (*wp).ictx = input_init(wp, event, &raw mut (*wp).palette, null_mut());

        bufferevent_enable(event, EV_READ | EV_WRITE);
    }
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

    // SAFETY: the table gives a pointer to a live or closed pane.
    unsafe { screen_write_stop_sync(pane_ptr_any(id)) };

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

            (r, wp.modes.first().copied())
        })
    });
    let Some((r, mode)) = changed else {
        return;
    };

    if let Some(wme) = mode.and_then(window_mode_entry_find) {
        // SAFETY: the entry is the first of the modes of the pane, and it is in the table. Only
        // the mode functions change the list, and none runs here.
        unsafe { window_mode_resize(wme, sx, sy) };
    }

    let mut ep = events_pane_payload(id);
    event_payload_set_uint(&mut ep, "width", sx);
    event_payload_set_uint(&mut ep, "height", sy);
    event_payload_set_uint(&mut ep, "old_width", r.osx);
    event_payload_set_uint(&mut ep, "old_height", r.osy);
    events_fire("pane-resized", ep);
}

/// Set the size of a pane (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_resize(wp: *mut window_pane, sx: u32, sy: u32) {
    // SAFETY: the caller gives a valid pane.
    window_pane_resize_id(unsafe { pane_id_of(wp) }, sx, sy);
}

/// Put a pane in a mode (adapter for the old callers that have pointers; see
/// `window_pane_set_mode_id`).
///
/// # Safety
/// `wp` is a live pane. `mode` is a mode static. `swp`, `item`, `fs` and `args` are null or valid
/// for the `init` function of the mode.
pub unsafe fn window_pane_set_mode(
    wp: *mut window_pane,
    swp: *mut window_pane,
    mode: *const window_mode,
    item: *mut cmdq_item,
    fs: *mut cmd_find_state,
    args: *mut args,
) -> i32 {
    // SAFETY: the caller gives valid pointers (see above); a mode static lives for the whole run.
    unsafe {
        window_pane_set_mode_id(
            pane_id_of(wp),
            (!swp.is_null()).then(|| pane_id_of(swp)),
            &*mode,
            (!item.is_null()).then(|| cmdq_item_id_of(item)),
            fs.as_ref(),
            args.as_ref(),
        )
    }
}

/// Put a pane in a mode, or make a mode of the pane the first one. The result is 0 if the pane is
/// in the mode now, and 1 if it was in the mode already (the first one), or the mode cannot start,
/// or the pane is gone. A mode that does not stack (`WINDOW_MODE_NO_STACK`) first leaves the mode
/// that shows. `item`, `fs` and `args` are for the `init` function of the mode, which reads them
/// and keeps none of them; `-k` in `args` kills the pane when the mode ends.
pub fn window_pane_set_mode_id(
    id: PaneId,
    swp: Option<PaneId>,
    mode: &'static window_mode,
    item: Option<CmdqItemId>,
    fs: Option<&cmd_find_state>,
    args: Option<&args>,
) -> i32 {
    let wp = pane_ptr_any(id);
    if wp.is_null() {
        return 1;
    }
    let swp = swp.map_or(null_mut(), pane_ptr_any);
    let name = mode.name;
    let item = item.map_or(null_mut(), cmdq_item_ptr);
    let mut fs = fs.copied();
    let fs = fs.as_mut().map_or(null_mut(), std::ptr::from_mut);
    let args_ptr = args.map_or(null_mut(), |a| std::ptr::from_ref(a).cast_mut());

    // SAFETY: `wp` is the pointer of a pane that the table holds (it stays valid for the whole
    // call: only a later free of the pane would end it, and none runs here). `item`, `fs` and
    // `args_ptr` are null or valid for the `init` function of the mode, for this call. An entry is
    // valid from its insert in the table to its remove, and only the mode functions (this one and
    // `window_pane_reset_mode_id`) change the list of the pane.
    unsafe {
        if let Some(head) = window_pane_mode_first_id(id).and_then(window_mode_entry_find) {
            if std::ptr::eq((*head.as_ptr()).mode, mode) {
                return 1;
            }
            if (*head.as_ptr()).mode.flags & WINDOW_MODE_NO_STACK != 0 {
                // C kills the pane here (display-panes -k) and goes on to use it.
                (*head.as_ptr()).kill = false;
                window_pane_reset_mode_id(id);
            }
        }
        let p = window_pane_mode_first_id(id)
            .and_then(window_mode_entry_find)
            .map(|first| (*first.as_ptr()).mode.name);

        let same = window_pane_mode_ids(id)
            .into_iter()
            .filter_map(window_mode_entry_find)
            .find(|wme| std::ptr::eq((*wme.as_ptr()).mode, mode));

        let wme = if let Some(wme) = same {
            let found = (*wme.as_ptr()).id;
            with_state(|st| {
                st.panes.with_mut_any(id, |p| {
                    p.modes.retain(|&m| m != found);
                    p.modes.insert(0, found);
                })
            });
            wme
        } else {
            let mode_id = take_next_mode_id();
            let wme = with_state(|st| {
                let wme = st.modes.insert(
                    mode_id,
                    Box::new(window_mode_entry {
                        id: mode_id,
                        pane: id,
                        wp,
                        swp,
                        mode,
                        data: null_mut(),
                        screen: null_mut(),
                        prefix: 1,
                        kill: false,
                    }),
                    0,
                );
                st.panes.with_mut_any(id, |p| p.modes.insert(0, mode_id));
                wme
            });
            (*wme.as_ptr()).screen = window_mode_init(wme, item, fs, args_ptr);
            if (*wme.as_ptr()).screen.is_null() {
                with_state(|st| {
                    st.panes
                        .with_mut_any(id, |p| p.modes.retain(|&m| m != mode_id))
                });
                window_mode_entry_remove(mode_id);
                return 1;
            }
            wme
        };
        (*wme.as_ptr()).kill = args.is_some_and(|a| a.has(b'k'));
        (*wp).screen = (*wme.as_ptr()).screen;

        window_pane_mode_redraw(id);
        window_fire_pane_mode_changed("pane-mode-entered", id, p, Some(name), true);
        window_fire_pane_mode_changed("pane-mode-changed", id, p, Some(name), true);

        0
    }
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

    server_redraw_window_borders_id(w);
    server_status_window_id(w);
}

/// Leave the first mode of a pane, and show the next one (or the base screen). A pane that is
/// marked to be killed with its mode is killed after the events.
pub fn window_pane_reset_mode_id(id: PaneId) {
    let func = "window_pane_reset_mode";
    let wp = pane_ptr_any(id);
    if wp.is_null() {
        return;
    }

    // SAFETY: `wp` is the pointer of a pane that the table holds: it stays valid until the pane
    // is freed, and no mode function frees it. An entry leaves the list before it is freed, and
    // only the mode functions change the list (the mode code owns it).
    let (p, kill, next) = unsafe {
        let Some(wme) = window_pane_mode_take_first(id) else {
            return;
        };
        let p = (*wme.as_ptr()).mode.name;
        let kill = (*wme.as_ptr()).kill;
        window_mode_free(wme);
        window_mode_entry_remove((*wme.as_ptr()).id);
        (
            p,
            kill,
            window_pane_mode_first_id(id).and_then(window_mode_entry_find),
        )
    };

    let name = if let Some(next) = next {
        // SAFETY: `next` is the first entry of the modes of the pane (see above), and its mode
        // is a mode static.
        let (screen, mode) = unsafe { ((*next.as_ptr()).screen, (*next.as_ptr()).mode) };
        let name = mode.name;
        log_debug!("{}: next mode is {}", func, name);
        let size = with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                p.screen = screen;
                (p.sx, p.sy)
            })
        });
        if let Some((sx, sy)) = size {
            // SAFETY: `next` is a valid entry (see above), and `sx` and `sy` are the size of the
            // pane.
            unsafe { window_mode_resize(next, sx, sy) };
        }
        Some(name)
    } else {
        log_debug!("{}: no next mode", func);
        with_state(|st| {
            st.panes.with_mut_any(id, |p| {
                p.flags &= !window_pane_flags::PANE_UNSEENCHANGES;
                p.screen = &raw mut p.base;
            })
        });
        None
    };

    window_pane_mode_redraw(id);
    window_fire_pane_mode_changed("pane-mode-exited", id, Some(p), name, false);
    window_fire_pane_mode_changed("pane-mode-changed", id, Some(p), name, false);

    if kill {
        // SAFETY: `wp` is valid (see above): the table still holds the pane.
        unsafe { server_kill_pane(wp) };
    }
}

/// Leave the first mode of a pane (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_reset_mode(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    window_pane_reset_mode_id(unsafe { pane_id_of(wp) });
}

/// Leave all the modes of a pane, and do not kill the pane (adapter for the old callers that have
/// a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_reset_mode_all(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    window_pane_reset_mode_all_id(unsafe { pane_id_of(wp) });
}

/// Leave all the modes of a pane, and do not kill the pane (a pane that is gone changes nothing).
pub fn window_pane_reset_mode_all_id(id: PaneId) {
    // The callers (pane destroy, respawn, clear-history) go on using the pane: do not kill it here.
    for wme in window_pane_mode_ids(id)
        .into_iter()
        .filter_map(window_mode_entry_find)
    {
        // SAFETY: the entry is in the table, and no mode function runs here.
        unsafe { (*wme.as_ptr()).kill = false };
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
                    // SAFETY: the first entry of `modes` is in the table, so it is valid. The
                    // screen of a mode is a part of the data of the mode, which the entry holds
                    // while the pane is in the table and nothing changes the modes (`f` calls no
                    // server code).
                    let mode_screen = unsafe {
                        p.modes
                            .first()
                            .and_then(|&m| st.modes.find(m))
                            .and_then(|wme| window_mode_get_screen(wme))
                            .and_then(|s| s.as_ptr().as_ref())
                    };
                    match mode_screen {
                        Some(s) => Some(f(s, s.grid(), sx)),
                        None => Some(f(&p.base, p.base.grid(), sx)),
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
            if p.ictx.is_null() {
                return None;
            }
            // SAFETY: the input context of a pane is valid while the pane is in the table, and
            // its buffer holds `EVBUFFER_LENGTH` bytes at `EVBUFFER_DATA`. The bytes are copied
            // here.
            unsafe {
                let pending = input_pending(p.ictx);
                if pending.is_null() {
                    return None;
                }
                // An empty buffer can have a null pointer for its data.
                let len = EVBUFFER_LENGTH(pending);
                if len == 0 {
                    return Some(Vec::new());
                }
                Some(std::slice::from_raw_parts(EVBUFFER_DATA(pending), len).to_vec())
            }
        })
    })
    .flatten()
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
    if pane_ptr_any(wp).is_null() {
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

/// Set the prompt of a pane: the ID and the mirror pointer that other files read (the only writer
/// of both). A pane that is gone is not changed.
fn window_pane_store_prompt(wp: PaneId, id: Option<PromptId>) {
    let mirror = id.map_or(null_mut(), prompt_ptr);
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.prompt_id = id;
            p.prompt = mirror;
        })
    });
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

/// Does this pane have an open prompt (adapter for the code that has a pane pointer)?
///
/// # Safety
/// `wp` points to a live or closed pane.
pub unsafe fn window_pane_has_prompt(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane.
    window_pane_has_prompt_id(unsafe { pane_id_of(wp) })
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
    // SAFETY: the pointer of a client that the table holds; the function reads it.
    let at_top = c
        .map(client_ptr_any)
        .is_some_and(|c| !c.is_null() && unsafe { status_at_line(c) } == 0);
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

    if window_pane_find_by_id(wp.0).is_null() {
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

/// Pass a key to a pane prompt (adapter for the code that has pointers).
///
/// # Safety
/// `wp` points to a live pane. `c` is null or points to a live client. `m` is null or points to a
/// valid mouse event.
pub unsafe fn window_pane_prompt_key(
    wp: *mut window_pane,
    c: *mut client,
    key: key_code,
    m: *mut mouse_event,
) -> prompt_key_result {
    // SAFETY: the caller gives a live pane, a client that is null or live, and a mouse event
    // that is null or valid.
    unsafe {
        window_pane_prompt_key_id(
            pane_id_of(wp),
            prompt_client(c),
            key,
            (!m.is_null()).then(|| *m),
        )
    }
}

/// Does the option `synchronize-panes` of the pane say that its input goes to the other panes of
/// its window? False if the pane is gone or has no options.
fn pane_synchronizes(p: &window_pane) -> bool {
    p.options
        .as_ref()
        .is_some_and(|o| options_get_number___::<i64>(o.get(), "synchronize-panes") != 0)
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
                            && p.fd != -1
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
            // SAFETY: `screen` of a pane is null, or points to its base screen or to the screen of
            // its first mode, which live as long as the pane entry does.
            unsafe { p.screen.as_ref() }
                .is_some_and(|screen| screen.mode.intersects(mode_flag::MODE_BRACKETPASTE))
        })
    })
    .unwrap_or(false)
}

/// Write bytes to the pty of a pane. Nothing if the pane is gone.
pub fn window_pane_write_id(id: PaneId, buf: &[u8]) {
    let Some(event) = with_state(|st| st.panes.with_any(id, |p| p.event)) else {
        return;
    };
    // SAFETY: `event` is the field `event` of the pane (the buffer event of its pty: the pty code
    // sets it before the pane reads, and clears it when the pty closes), and `buf` is valid for
    // its length.
    unsafe { bufferevent_write(event, buf.as_ptr().cast(), buf.len()) };
}

fn window_pane_copy_paste(id: PaneId, buf: &[u8]) {
    for other in synchronized_panes(id) {
        log_debug!("window_pane_copy_paste: {}", String::from_utf8_lossy(buf));
        window_pane_write_id(other, buf);
    }
}

fn window_pane_copy_key(id: PaneId, key: key_code) {
    for other in synchronized_panes(id) {
        let wp = pane_ptr_any(other);
        if wp.is_null() {
            continue;
        }
        // SAFETY: the table gave the pointer of a pane that it holds, and no pane is removed
        // between the lookup and the call.
        unsafe { input_key_pane(wp, key, null_mut()) };
    }
}

/// Write pasted data to the pane exactly as it was received.
pub fn window_pane_paste_id(id: PaneId, key: key_code, buf: &[u8]) {
    let Some(sync) = with_state(|st| {
        st.panes.with_any(id, |p| {
            if !p.modes.is_empty()
                || p.fd == -1
                || p.flags.intersects(window_pane_flags::PANE_INPUTOFF)
            {
                return None;
            }
            // A pane with no mode shows its base screen.
            if KEYC_IS_PASTE(key) && !p.base.mode.intersects(mode_flag::MODE_BRACKETPASTE) {
                return None;
            }
            Some(pane_synchronizes(p))
        })
    })
    .flatten() else {
        return;
    };

    log_debug!("window_pane_paste: {}", String::from_utf8_lossy(buf));
    window_pane_write_id(id, buf);

    if sync {
        window_pane_copy_paste(id, buf);
    }
}

/// Write pasted data to the pane exactly as it was received (adapter for the old callers that have
/// a pointer).
///
/// # Safety
/// `wp` is a live or closed pane. `buf` is null, or valid for `len` bytes.
pub unsafe fn window_pane_paste(wp: *mut window_pane, key: key_code, buf: *mut u8, len: usize) {
    let buf = if buf.is_null() {
        &[]
    } else {
        // SAFETY: the caller gives a buffer of `len` bytes.
        unsafe { std::slice::from_raw_parts(buf, len) }
    };
    // SAFETY: the caller gives a valid pane.
    window_pane_paste_id(unsafe { pane_id_of(wp) }, key, buf);
}

/// Send a key to a pane: to its mode, or to its program, and to the other panes if the panes are
/// synchronized.
///
/// # Safety
/// `c`, `s`, `wl` and `m` are null, or valid for the mode function that gets them (the key
/// function of the mode of the pane reads them).
pub unsafe fn window_pane_key_id(
    id: PaneId,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    mut key: key_code,
    m: *mut mouse_event,
) -> i32 {
    if KEYC_IS_MOUSE(key) && m.is_null() {
        return -1;
    }
    let Some((wme, no_input, sync)) = with_state(|st| {
        st.panes.with_any(id, |p| {
            (
                p.modes.first().and_then(|&m| st.modes.find(m)),
                p.fd == -1 || p.flags.intersects(window_pane_flags::PANE_INPUTOFF),
                pane_synchronizes(p),
            )
        })
    }) else {
        return 0;
    };

    // No mode uses mouse motion events, so drop them here rather than passing them on and
    // causing a redraw on every movement.
    if wme.is_some()
        && (key & KEYC_MASK_TYPE) == KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_MOUSEMOVE)
    {
        return 0;
    }

    if let Some(wme) = wme
        // SAFETY: `wme` is the first entry of the modes of the pane, read a moment ago, and its
        // mode is a mode static. No mode function has run since.
        && unsafe { window_mode_has_key(wme) }
        && !c.is_null()
    {
        key &= !KEYC_MASK_FLAGS;
        // SAFETY: the caller gives valid `c`, `s`, `wl` and `m` for the mode function.
        unsafe { window_mode_key(wme, c, s, wl, key, m) };
        return 0;
    }

    if no_input {
        return 0;
    }

    let wp = pane_ptr_any(id);
    // SAFETY: the table gave the pointer of a pane that it holds. `m` is null or valid (the
    // caller). A mouse key has a non-null `m` (checked above).
    if wp.is_null() || unsafe { input_key_pane(wp, key, m) } != 0 {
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

/// Send a key to a pane (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane. `c`, `s`, `wl` and `m` as for `window_pane_key_id`.
pub unsafe fn window_pane_key(
    wp: *mut window_pane,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    key: key_code,
    m: *mut mouse_event,
) -> i32 {
    // SAFETY: the caller gives a valid pane and valid `c`, `s`, `wl` and `m`.
    unsafe { window_pane_key_id(pane_id_of(wp), c, s, wl, key, m) }
}

pub unsafe fn window_pane_is_visible(wp: *const window_pane) -> bool {
    // SAFETY: the caller gives a live pane `wp` in a window: `window` is the mirror pointer of
    // that window, written together with `window_id`, and valid while the pane is in the window.
    // The function reads the mirror because it runs for each cell that the visible ranges find.
    unsafe {
        if !(*(*wp).window).flags.intersects(window_flag::ZOOMED) {
            return true;
        }
        (*wp).layout_cell.is_some()
    }
}

/// Has the program in the pane exited (or has the pane no pty)? A pane that is gone has.
pub fn window_pane_exited_id(id: PaneId) -> bool {
    with_state(|st| {
        st.panes.with_any(id, |p| {
            p.fd == -1 || p.flags.intersects(window_pane_flags::PANE_EXITED)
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
    // The glob has the text as it prints (see `_b`), as the format code always has.
    let glob =
        (!regex).then(|| CString::new(format!("*{}*", _b(term.to_bytes()))).unwrap_or_default());
    // SAFETY: `regex_t` is plain C data, and `regcomp` fills it before it is read.
    let mut r: regex_t = unsafe { zeroed() };
    if regex {
        // SAFETY: `r` is a local `regex_t`, and `term` is a C string.
        if unsafe { regcomp(&raw mut r, term.as_ptr().cast(), flags | REG_EXTENDED) } != 0 {
            return 0;
        }
    }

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
                let line = line.as_ptr();

                // SAFETY: `line` is a C string of the vector that lives to the end of this
                // closure.
                log_debug!("{}: {}", "window_pane_search", unsafe { _s(line) });
                match &glob {
                    // SAFETY: `pattern` and `line` are C strings.
                    Some(pattern) => unsafe { fnmatch(pattern.as_ptr().cast(), line, flags) == 0 },
                    // SAFETY: `r` was filled by `regcomp`, and `line` is a C string.
                    None => unsafe { regexec(&r, line, 0, null_mut(), 0) == 0 },
                }
            })
        })
    })
    .flatten();

    if regex {
        // SAFETY: `r` was filled by a successful `regcomp`, and is not used after this.
        unsafe { regfree(&raw mut r) };
    }

    found.map_or(0, |i| i + 1)
}

/// Search the screen of a pane for a text (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane. `term` is a C string.
pub unsafe fn window_pane_search(
    wp: *mut window_pane,
    term: *const u8,
    regex: i32,
    ignore: i32,
) -> u32 {
    // SAFETY: the caller gives a valid pane and a C string.
    unsafe {
        window_pane_search_id(
            pane_id_of(wp),
            CStr::from_ptr(term.cast()),
            regex != 0,
            ignore != 0,
        )
    }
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
}

/// Read what the navigation functions need of a window. None if the window is gone, or has no
/// options (it is being destroyed).
fn window_facts(w: WindowId) -> Option<WindowFacts> {
    with_state(|st| {
        st.windows.with_any(w, |win| {
            let oo = win.options.as_ref()?.get();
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
            })
        })
    })
    .flatten()
}

/// The mode that shows in a pane (the first of its modes): its address, to compare with the
/// mode statics, and its flags. None if the pane is gone or has no mode. (Adapter for the mode
/// code, which owns the list of modes: the function follows the field `modes` of the pane.)
fn pane_first_mode(id: PaneId) -> Option<(*const window_mode, i32)> {
    let wme = window_pane_mode_first_id(id).and_then(window_mode_entry_find)?;
    // SAFETY: `wme` is the first entry of the modes of the pane. Only the functions that set and
    // reset a mode (and the free of the pane) change the list, and each one takes an entry out of
    // the list before it frees it. `mode` of an entry is the pointer that `window_pane_set_mode`
    // got, a mode static, which is valid for the whole run.
    unsafe {
        let mode = (*wme.as_ptr()).mode;
        Some((std::ptr::from_ref(mode), mode.flags))
    }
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
                    p.options.as_ref()?.get(),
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
fn active_at(status: pane_status, z: &[PaneGeometry], x: u32, y: u32) -> Option<PaneId> {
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
        if !g.floating {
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
            if edge == 0 {
                edge = win.sy as i32;
            }
        }
        _ => {
            if edge == 0 {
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
        if yoff.wrapping_add(sy as i32).wrapping_add(1) != edge {
            return false;
        }
        let end = xoff.wrapping_add(sx as i32).wrapping_sub(1);
        spans_touch(xoff, end, left, right)
    }))
}

/// Find the pane directly below another.
fn find_down(win: &WindowFacts, me: &PaneGeometry, panes: &[PaneGeometry]) -> Option<PaneId> {
    let (_, yoff, _, sy) = me.full;

    let mut edge = yoff.wrapping_add(sy as i32).wrapping_add(1);
    match win.status {
        pane_status::PANE_STATUS_TOP => {
            if edge >= win.sy as i32 {
                edge = 1;
            }
        }
        pane_status::PANE_STATUS_BOTTOM => {
            if edge >= win.sy as i32 - 1 {
                edge = 0;
            }
        }
        _ => {
            if edge >= win.sy as i32 {
                edge = 0;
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
    if edge == 0 {
        edge = win.sx as i32 + 1;
    }

    let top = yoff;
    let bottom = yoff.wrapping_add(sy as i32);

    window_pane_choose_best(panes.iter().filter(|next| {
        let (xoff, yoff, sx, sy) = next.full;
        if next.id == me.id {
            return false;
        }
        if xoff.wrapping_add(sx as i32).wrapping_add(1) != edge {
            return false;
        }
        let end = yoff.wrapping_add(sy as i32).wrapping_sub(1);
        spans_touch(yoff, end, top, bottom)
    }))
}

/// Find the pane directly to the right of another.
fn find_right(win: &WindowFacts, me: &PaneGeometry, panes: &[PaneGeometry]) -> Option<PaneId> {
    let (xoff, _yoff, sx, _sy) = me.full;

    let mut edge = xoff.wrapping_add(sx as i32).wrapping_add(1);
    if edge >= win.sx as i32 {
        edge = 0;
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

/// A pane in a list of panes of a window. The ID is the truth. `ptr` is a mirror of the table
/// pointer of the ID: only the `pane_list_*` functions write it, `graph_check` checks it, and
/// the walks and `window_has_pane` read it, so they need no table lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneItem {
    pub id: PaneId,
    pub ptr: NonNull<window_pane>,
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
        let Some(ptr) = st.panes.get(wp) else {
            return;
        };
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
            v.insert(at, PaneItem { id: wp, ptr });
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
        let Some(ptr) = st.panes.get(new) else {
            return;
        };
        st.windows.with_mut_any(w, |w| {
            let v = w.pane_list_mut(list);
            if let Some(pos) = v.iter().position(|i| i.id == old) {
                v[pos] = PaneItem { id: new, ptr };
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

/// A copy of a list of panes (with their pointers) that a walk made at its first step.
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
                items: [PaneItem {
                    id: PaneId(0),
                    ptr: NonNull::dangling(),
                }; WALK_COPY],
            },
            ask: None,
        }
    }

    /// The same panes from the other end of the list.
    pub fn rev(self) -> impl Iterator<Item = NonNull<window_pane>> {
        Self::new(PaneIds {
            rev: !self.ids.rev,
            ..self.ids
        })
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

impl Iterator for PaneWalk {
    type Item = NonNull<window_pane>;

    fn next(&mut self) -> Option<NonNull<window_pane>> {
        if self.mode == WalkMode::Fresh {
            self.first_step();
        }
        if self.mode == WalkMode::Copy {
            let c = &mut self.copy;
            if c.done {
                return None;
            }
            if c.changes == PANE_LIST_CHANGES.get() {
                let item = c.items[..c.len].get(c.at).map(|i| i.ptr);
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
        self.ask.as_mut()?.next().map(|i| i.ptr)
    }
}

/// The panes of a window in list order (adapter for the old loops over `w.panes`).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn window_panes(w: *mut window) -> PaneWalk {
    PaneWalk::new(PaneIds {
        // SAFETY: the caller gives a valid window.
        w: unsafe { window_id_of(w) },
        list: PaneList::Panes,
        rev: false,
    })
}

/// The panes of a window in z order, the top pane first (adapter for the old loops over
/// `w.z_index`).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn window_z_panes(w: *mut window) -> PaneWalk {
    PaneWalk::new(PaneIds {
        // SAFETY: the caller gives a valid window.
        w: unsafe { window_id_of(w) },
        list: PaneList::ZIndex,
        rev: false,
    })
}

/// The panes of a window in z order, the bottom pane first, read from the list of the window with
/// no table lookup (adapter for the loop of `window_visible_ranges`, which runs for each cell of
/// output). The walk reads the list again at each step, by position.
///
/// # Safety
/// `w` points to a live or closed window while the walk runs, and the body of the loop changes no
/// list of panes of `w` (the walk does not have the next pane before the body runs, as
/// `window_z_panes` does).
pub unsafe fn window_z_panes_bottom_up(
    w: *const window,
) -> impl Iterator<Item = NonNull<window_pane>> {
    // SAFETY: the caller gives a valid window.
    let mut i = unsafe { (*w).z_index.len() };
    std::iter::from_fn(move || {
        i = i.checked_sub(1)?;
        // SAFETY: the caller gives a valid window. The reference to the list lives for this read
        // only, and `get` checks the position.
        let list: &Vec<PaneItem> = unsafe { &(*w).z_index };
        list.get(i).map(|item| item.ptr)
    })
}

/// The panes of a window in the stack of the last panes, the last used pane first (adapter for the
/// old loops over `w.last_panes`).
///
/// # Safety
/// `w` points to a live or closed window.
#[cfg(test)]
pub unsafe fn window_last_panes(w: *mut window) -> PaneWalk {
    PaneWalk::new(PaneIds {
        // SAFETY: the caller gives a valid window.
        w: unsafe { window_id_of(w) },
        list: PaneList::LastPanes,
        rev: false,
    })
}

/// The first pane of a window in list order, or null (adapter for the old code that reads
/// `w.panes`).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn window_pane_first(w: *mut window) -> *mut window_pane {
    // SAFETY: the caller gives a valid window.
    pane_list_first(unsafe { window_id_of(w) }, PaneList::Panes).map_or(null_mut(), item_ptr)
}

/// The last pane of a window in list order, or null (adapter for the old code that reads
/// `w.panes`).
///
/// # Safety
/// `w` points to a live or closed window.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_pane_last(w: *mut window) -> *mut window_pane {
    // SAFETY: the caller gives a valid window.
    pane_list_last(unsafe { window_id_of(w) }, PaneList::Panes).map_or(null_mut(), item_ptr)
}

/// The pane after a pane in the list of panes of its window `w`, or null (adapter for the old code
/// that reads the list entry).
///
/// # Safety
/// `w` points to a live or closed window and `wp` to a live or closed pane.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_pane_next(w: *mut window, wp: *mut window_pane) -> *mut window_pane {
    if wp.is_null() {
        return null_mut();
    }
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    pane_list_neighbour(w, PaneList::Panes, wp, true).map_or(null_mut(), item_ptr)
}

/// The pane before a pane in the list of panes of its window `w`, or null (adapter for the old code
/// that reads the list entry).
///
/// # Safety
/// `w` points to a live or closed window and `wp` to a live or closed pane.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_pane_prev(w: *mut window, wp: *mut window_pane) -> *mut window_pane {
    if wp.is_null() {
        return null_mut();
    }
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    pane_list_neighbour(w, PaneList::Panes, wp, false).map_or(null_mut(), item_ptr)
}

/// The pane under a pane in the z order of its window `w`, or null (adapter for the old code that
/// reads the z entry).
///
/// # Safety
/// `w` points to a live or closed window and `wp` to a live or closed pane.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_pane_z_next(w: *mut window, wp: *mut window_pane) -> *mut window_pane {
    if wp.is_null() {
        return null_mut();
    }
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    pane_list_neighbour(w, PaneList::ZIndex, wp, true).map_or(null_mut(), item_ptr)
}

/// The pane over a pane in the z order of its window `w`, or null (adapter for the old code that
/// reads the z entry).
///
/// # Safety
/// `w` points to a live or closed window and `wp` to a live or closed pane.
pub unsafe fn window_pane_z_prev(w: *mut window, wp: *mut window_pane) -> *mut window_pane {
    if wp.is_null() {
        return null_mut();
    }
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    pane_list_neighbour(w, PaneList::ZIndex, wp, false).map_or(null_mut(), item_ptr)
}

/// The last used pane of a window (the top of the stack of the last panes), or null (adapter for
/// the old code that reads `w.last_panes`).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn window_last_pane_first(w: *mut window) -> *mut window_pane {
    // SAFETY: the caller gives a valid window.
    pane_list_first(unsafe { window_id_of(w) }, PaneList::LastPanes).map_or(null_mut(), item_ptr)
}

fn item_ptr(item: PaneItem) -> *mut window_pane {
    item.ptr.as_ptr()
}

/// True if a window has no panes (adapter for the old code that reads `w.panes`).
///
/// # Safety
/// `w` points to a live or closed window.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_panes_empty(w: *mut window) -> bool {
    // SAFETY: the caller gives a valid window.
    pane_list_is_empty(unsafe { window_id_of(w) }, PaneList::Panes)
}

/// Insert a pane in a list of a window (adapter for the old code that has pointers). Use
/// `window_pane_list_before` and `window_pane_list_after` to make a position from a pane pointer.
///
/// # Safety
/// `w` points to a live or closed window and `wp` to a live or closed pane.
pub unsafe fn window_pane_list_insert(
    w: *mut window,
    list: PaneList,
    wp: *mut window_pane,
    pos: PaneListPos,
) {
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    pane_list_insert(w, list, pos, wp);
}

/// Take a pane out of a list of a window (adapter for the old code that has pointers).
///
/// # Safety
/// `w` points to a live or closed window and `wp` to a live or closed pane.
pub unsafe fn window_pane_list_remove(w: *mut window, list: PaneList, wp: *mut window_pane) {
    // SAFETY: the caller gives a valid window and pane.
    let (w, wp) = unsafe { (window_id_of(w), pane_id_of(wp)) };
    pane_list_remove(w, list, wp);
}

/// The position before a pane, for `window_pane_list_insert` (adapter for the old code that has
/// pointers).
///
/// # Safety
/// `wp` points to a live or closed pane.
pub unsafe fn window_pane_list_before(wp: *mut window_pane) -> PaneListPos {
    // SAFETY: the caller gives a valid pane.
    PaneListPos::Before(unsafe { pane_id_of(wp) })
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

/// `window_pane_stack_remove_id` for the old code that has pointers (`wp` can be null).
///
/// # Safety
/// `w` points to a live window, and `wp` is null or points to a live pane.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the pane lists use it")
)]
pub unsafe fn window_pane_stack_remove(w: *mut window, wp: *mut window_pane) {
    // SAFETY: the caller gives a valid window, and a valid pane if `wp` is not null.
    unsafe {
        if !wp.is_null() {
            window_pane_stack_remove_id(window_id_of(w), pane_id_of(wp));
        }
    }
}

/// Respawn: take the first pane out of the list of panes, free the layout, destroy all the other
/// panes, and put the first pane at the head again. Gives the first pane, or null if the window
/// has none (then nothing else happens).
///
/// # Safety
/// `w` points to a live window.
pub unsafe fn window_respawn_first_pane(w: *mut window) -> *mut window_pane {
    // SAFETY: the caller gives a live window `w`. `wp0` is a live pane of `w` (the first of its
    // list): the pane is taken out of the list, the other panes are destroyed, and `wp0` is put
    // back, so the pointer stays valid; `window_destroy_panes` does not touch `wp0`, which is not
    // in the list while it runs.
    unsafe {
        let wp0 = window_pane_first(w);
        if wp0.is_null() {
            return null_mut();
        }
        window_pane_list_remove(w, PaneList::Panes, wp0);

        layout_free(window_id_of(w), false);
        window_destroy_panes(w);

        window_pane_list_insert(w, PaneList::Panes, wp0, PaneListPos::Head);
        wp0
    }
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

/// Shuffle window indexes up (adapter for the old callers that have pointers).
///
/// # Safety
/// `s` points to a live or closed session, and `wl` is null or points to a live winlink.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests of the winlinks use it")
)]
pub unsafe fn winlink_shuffle_up(s: *mut session, wl: *mut winlink, before: bool) -> i32 {
    // SAFETY: the caller gives a valid session, and a valid winlink if `wl` is not null.
    let (s, wl) = unsafe { (SessionId((*s).id), (!wl.is_null()).then(|| (*wl).id)) };
    winlink_shuffle_up_id(s, wl, before)
}

unsafe fn window_pane_input_callback(
    c: *mut client,
    _path: *mut u8,
    error: i32,
    closed: i32,
    buffer: *mut evbuffer,
    data: *mut c_void,
) {
    // SAFETY: libevent runs this callback with the `data` that `window_pane_start_input` gave
    // to `file_read`: the leaked `window_pane_input_data`, valid until the branch below that
    // frees it (the file code calls the callback no more after that one), the client `c` that
    // holds a reference (taken in `window_pane_start_input`, dropped in the same branch), and
    // `buffer` of that client's file. `wp` comes from a lookup by ID and is null or a live pane.
    unsafe {
        let cdata: *mut window_pane_input_data = data as *mut window_pane_input_data;
        let buf: *mut c_uchar = EVBUFFER_DATA(buffer);
        let len: usize = EVBUFFER_LENGTH(buffer);

        let wp = window_pane_find_by_id((*cdata).wp);
        if !(*cdata).file.is_null() && (wp.is_null() || (*c).flags.intersects(client_flag::DEAD)) {
            if wp.is_null() {
                (*c).retval = 1;
                (*c).flags |= client_flag::EXIT;
            }
            file_cancel((*cdata).file);
        } else if (*cdata).file.is_null() || closed != 0 || error != 0 {
            cmdq_continue((*cdata).item);
            server_client_unref(c);
            free(cdata as _);
        } else {
            input_parse_buffer(wp, buf, len);
            evbuffer_drain(buffer, len);
        }
    }
}

pub unsafe fn window_pane_start_input(
    wp: *mut window_pane,
    item: *mut cmdq_item,
    cause: *mut *mut u8,
) -> i32 {
    // SAFETY: the caller gives a live pane `wp`, a queue item `item` that is valid, and `cause`
    // that points to a pointer to write. `c` is null or the live client of the item (checked
    // before each use). `cdata` is a new leaked allocation that the callback frees, and
    // `file_read` keeps the pointer for the callback; the reference that this function adds to
    // the client is dropped by the callback.
    unsafe {
        let c: *mut client = cmdq_get_client(item);

        if !(*wp).flags.intersects(window_pane_flags::PANE_EMPTY) {
            *cause = xstrdup(c!("pane is not empty")).cast().as_ptr();
            return -1;
        }
        // From the configuration file there is no client to read from (C dereferences it).
        if c.is_null()
            || (*c)
                .flags
                .intersects(client_flag::DEAD | client_flag::EXITED)
        {
            return 1;
        }
        if !(*c).session.is_null() {
            return 1;
        }

        let cdata = Box::leak(Box::new(window_pane_input_data {
            item,
            wp: (*wp).id,
            file: null_mut(),
        })) as *mut window_pane_input_data;
        (*cdata).file = file_read(c, c!("-"), Some(window_pane_input_callback), cdata as _);
        (*c).references += 1;

        0
    }
}

pub unsafe fn window_pane_get_new_data(
    wp: *mut window_pane,
    wpo: *mut window_pane_offset,
    size: *mut usize,
) -> *mut c_void {
    // SAFETY: the caller gives a live pane `wp` with a buffer event (`event`) of its pty, an
    // offset `wpo` (the offset of the pane or of a pipe or control reader) that is valid, and
    // `size` that is valid to write. `used` is not less than `base_offset` and not more than the
    // buffer length (the callers keep the offsets with `window_pane_update_used_data`), so the
    // pointer is inside the buffer.
    unsafe {
        let used = (*wpo).used - (*wp).base_offset;

        *size = EVBUFFER_LENGTH((*(*wp).event).input) - used;
        EVBUFFER_DATA((*(*wp).event).input).add(used) as _
    }
}

pub unsafe fn window_pane_update_used_data(
    wp: *mut window_pane,
    wpo: *mut window_pane_offset,
    mut size: usize,
) {
    // SAFETY: the caller gives a live pane `wp` with a buffer event (`event`) of its pty, and a
    // valid offset `wpo` (see `window_pane_get_new_data`). The size is cut to what the buffer
    // still has after `used`.
    unsafe {
        let used = (*wpo).used - (*wp).base_offset;

        if size > EVBUFFER_LENGTH((*(*wp).event).input) - used {
            size = EVBUFFER_LENGTH((*(*wp).event).input) - used;
        }
        (*wpo).used += size;
    }
}

pub unsafe fn window_pane_default_cursor(wp: *mut window_pane) {
    // SAFETY: the caller gives a live pane `wp`. `screen` is the screen that the pane shows: its
    // base screen, or the screen of its first mode, valid while the mode is in the list (the mode
    // code owns it), and nothing changes the modes during the call.
    unsafe {
        screen_set_default_cursor(&mut *(*wp).screen, (*wp).options_ptr());
    }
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

/// Does the scrollbar take space from the pane? (adapter for the old callers that have a pointer)
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_reserve(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_reserve_id(unsafe { pane_id_of(wp) })
}

/// Is the scrollbar drawn over the pane (it can be hidden) rather than beside it?
pub fn window_pane_scrollbar_overlay_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && f.auto_hide())
}

/// Is the scrollbar drawn over the pane? (adapter for the old callers that have a pointer)
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_overlay(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_overlay_id(unsafe { pane_id_of(wp) })
}

/// Is the scrollbar drawn now? An auto-hide scrollbar is drawn only while it is shown.
pub fn window_pane_scrollbar_visible_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && (!f.auto_hide() || f.auto_visible))
}

/// Is the scrollbar drawn now? (adapter for the old callers that have a pointer)
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_visible(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_visible_id(unsafe { pane_id_of(wp) })
}

/// Is an overlay scrollbar drawn over the pane now?
pub fn window_pane_scrollbar_overlay_visible_id(id: PaneId) -> bool {
    scrollbar_facts(id).is_some_and(|f| f.shows(id) && f.auto_hide() && f.auto_visible)
}

/// Is an overlay scrollbar drawn over the pane now? (adapter for the old callers that have a
/// pointer)
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_overlay_visible(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_overlay_visible_id(unsafe { pane_id_of(wp) })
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
        st.windows.with_mut_any(w, |win| {
            win.redraw_scene_generation = win.redraw_scene_generation.wrapping_add(1);
        });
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
                .map(|o| options_get_number___::<u32>(o.get(), "pane-scrollbars-timeout"))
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

/// Start the timer that hides an auto-hide scrollbar (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_start_timer(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_start_timer_id(unsafe { pane_id_of(wp) });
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

/// Show an auto-hide scrollbar (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_show(wp: *mut window_pane, start_timer: bool) {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_show_id(unsafe { pane_id_of(wp) }, start_timer);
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

/// Hide an auto-hide scrollbar now (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_hide(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_hide_id(unsafe { pane_id_of(wp) });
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

/// Ask for a redraw of the scrollbar of a pane, if it has one (adapter for the old callers that
/// have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_scrollbar_redraw(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    window_pane_scrollbar_redraw_id(unsafe { pane_id_of(wp) });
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

/// The mode of the pane for the old code (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_mode(wp: *mut window_pane) -> i32 {
    // SAFETY: the caller gives a valid pane.
    window_pane_mode_id(unsafe { pane_id_of(wp) })
}

/// The first mode of a pane (the head of its list of modes), or null if it has none. The mode
/// code and the code that calls it read the list of modes only through this function and the ones
/// that follow it.
///
/// # Safety
/// `wp` is a live or closed pane. The entry is valid until the mode leaves the pane.
#[inline]
pub unsafe fn window_pane_mode_first(wp: *mut window_pane) -> *mut window_mode_entry {
    // SAFETY: the caller gives a valid pane.
    let id = unsafe { pane_id_of(wp) };
    window_pane_mode_first_id(id)
        .and_then(window_mode_entry_find)
        .map_or(null_mut(), NonNull::as_ptr)
}

/// The first mode of a pane if its mode is `mode` (one of the mode statics), else null.
///
/// # Safety
/// `wp` is a live or closed pane, and `mode` is a mode static.
pub unsafe fn window_pane_mode_first_of(
    wp: *mut window_pane,
    mode: *const window_mode,
) -> *mut window_mode_entry {
    // SAFETY: the caller gives a valid pane.
    let wme = unsafe { window_pane_mode_first(wp) };
    // SAFETY: `wme` is null or the first entry of the modes of the pane.
    if wme.is_null() || !std::ptr::eq(unsafe { (*wme).mode }, mode) {
        return null_mut();
    }
    wme
}

/// The number of modes of a pane.
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_mode_count(wp: *mut window_pane) -> u32 {
    // SAFETY: the caller gives a valid pane.
    let id = unsafe { pane_id_of(wp) };
    with_state(|st| st.panes.with_any(id, |p| p.modes.len() as u32)).unwrap_or(0)
}

/// The name of the first mode of a pane, or none if it has no mode.
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_mode_name(wp: *mut window_pane) -> Option<&'static str> {
    // SAFETY: the caller gives a valid pane. `mode` of an entry is a mode static, which is valid
    // for the whole run.
    unsafe {
        let wme = window_pane_mode_first(wp);
        if wme.is_null() {
            return None;
        }
        Some((*wme).mode.name)
    }
}

/// Add the format keys of the first mode of a pane to a format tree, if the mode has any.
///
/// # Safety
/// `wp` is a live or closed pane, and `ft` is a valid format tree.
pub unsafe fn window_pane_mode_formats(wp: *mut window_pane, ft: *mut format_tree) {
    // SAFETY: the caller gives a valid pane and tree. The entry is the first of the modes of the
    // pane, and its mode is a mode static.
    unsafe {
        let wme = window_pane_mode_first(wp);
        let Some(wme) = NonNull::new(wme) else {
            return;
        };
        let (mode, id) = ((*wme.as_ptr()).mode, (*wme.as_ptr()).id);
        match &mode.ops {
            ModeOps::Raw(ops) => {
                if let Some(formats) = ops.formats {
                    formats(wme.as_ptr(), ft);
                }
            }
            ModeOps::Safe(ops) => {
                if let Some(formats) = ops.formats {
                    formats(id, &mut *ft);
                }
            }
        }
    }
}

/// Tell the first mode of a pane that the styles of the pane changed, if the mode wants to know.
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_mode_style_changed(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane. The entry is the first of the modes of the pane, and
    // its mode is a mode static.
    unsafe {
        let Some(wme) = NonNull::new(window_pane_mode_first(wp)) else {
            return;
        };
        let (mode, id) = ((*wme.as_ptr()).mode, (*wme.as_ptr()).id);
        match &mode.ops {
            ModeOps::Raw(ops) => {
                if let Some(style_changed) = ops.style_changed {
                    style_changed(wme);
                }
            }
            ModeOps::Safe(ops) => {
                if let Some(style_changed) = ops.style_changed {
                    style_changed(id);
                }
            }
        }
    }
}

/// Let the first mode of a pane update itself (before a redraw), if the mode has an update
/// function.
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_mode_update(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane. The entry is the first of the modes of the pane, and
    // its mode is a mode static.
    unsafe {
        let Some(wme) = NonNull::new(window_pane_mode_first(wp)) else {
            return;
        };
        let (mode, id) = ((*wme.as_ptr()).mode, (*wme.as_ptr()).id);
        match &mode.ops {
            ModeOps::Raw(ops) => {
                if let Some(update) = ops.update {
                    update(wme);
                }
            }
            ModeOps::Safe(ops) => {
                if let Some(update) = ops.update {
                    update(id);
                }
            }
        }
    }
}

/// The name of the key table of the mode of an entry, a C string that stays valid, or none if the
/// mode has no key table.
///
/// # Safety
/// `wme` is an entry of the list of modes of a pane.
pub unsafe fn window_pane_mode_key_table(wme: NonNull<window_mode_entry>) -> Option<*const u8> {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    unsafe {
        let (mode, id) = ((*wme.as_ptr()).mode, (*wme.as_ptr()).id);
        match &mode.ops {
            ModeOps::Raw(ops) => Some((ops.key_table?)(wme.as_ptr())),
            ModeOps::Safe(ops) => Some((ops.key_table?)(id).as_ptr().cast()),
        }
    }
}

/// Does the mode of an entry take commands (`send-keys -X`)?
///
/// # Safety
/// `wme` is an entry of the list of modes of a pane.
pub unsafe fn window_pane_mode_has_command(wme: NonNull<window_mode_entry>) -> bool {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    match unsafe { &(*wme.as_ptr()).mode.ops } {
        ModeOps::Raw(ops) => ops.command.is_some(),
        ModeOps::Safe(ops) => ops.command.is_some(),
    }
}

/// Does the mode of an entry take keys?
///
/// # Safety
/// `wme` is an entry of the table.
unsafe fn window_mode_has_key(wme: NonNull<window_mode_entry>) -> bool {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    match unsafe { &(*wme.as_ptr()).mode.ops } {
        ModeOps::Raw(ops) => ops.key.is_some(),
        ModeOps::Safe(ops) => ops.key.is_some(),
    }
}

/// Send a key to the mode of an entry. Do nothing if the mode takes no keys.
///
/// # Safety
/// `wme` is an entry of the table. `c`, `s`, `wl` and `m` are null or valid for the `key` function
/// of the mode.
unsafe fn window_mode_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    key: key_code,
    m: *mut mouse_event,
) {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    let (mode, id) = unsafe { ((*wme.as_ptr()).mode, (*wme.as_ptr()).id) };
    match &mode.ops {
        ModeOps::Raw(ops) => {
            if let Some(key_fn) = ops.key {
                // SAFETY: the caller gives valid arguments for the mode function.
                unsafe { key_fn(wme, c, s, wl, key, m) };
            }
        }
        ModeOps::Safe(ops) => {
            if let Some(key_fn) = ops.key {
                // SAFETY: the caller gives null or valid pointers for `c`, `s`, `wl` and `m`.
                let (c, s, wl, m) = unsafe {
                    (
                        (!c.is_null()).then(|| client_id_of(c)),
                        (!s.is_null()).then(|| session_id_of(s)),
                        (!wl.is_null()).then(|| winlink_id_of(wl)),
                        m.as_ref(),
                    )
                };
                key_fn(id, c, s, wl, key, m);
            }
        }
    }
}

/// The screen of the mode of an entry, if the mode has one that differs from the screen of the
/// pane (the mode has `get_screen` and it gives one).
///
/// # Safety
/// `wme` is an entry of the table.
unsafe fn window_mode_get_screen(wme: NonNull<window_mode_entry>) -> Option<NonNull<screen>> {
    // SAFETY: the caller gives a valid entry, and its mode is a mode static.
    let (mode, id) = unsafe { ((*wme.as_ptr()).mode, (*wme.as_ptr()).id) };
    match &mode.ops {
        // SAFETY: the caller gives a valid entry.
        ModeOps::Raw(ops) => NonNull::new(unsafe { (ops.get_screen?)(wme.as_ptr()) }),
        ModeOps::Safe(ops) => (ops.get_screen?)(id),
    }
}

/// Run a command of the mode of an entry. Do nothing if the mode takes no commands.
///
/// # Safety
/// `wme` is an entry of the list of modes of a pane. `c`, `s`, `wl`, `args` and `m` are null or
/// valid for the mode `command` function.
pub unsafe fn window_pane_mode_command(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    args: *mut args,
    m: *mut mouse_event,
) {
    // SAFETY: the caller gives a valid entry and valid arguments. The mode is a mode static.
    unsafe {
        let (mode, id) = ((*wme.as_ptr()).mode, (*wme.as_ptr()).id);
        match &mode.ops {
            ModeOps::Raw(ops) => {
                if let Some(command) = ops.command {
                    command(wme, c, s, wl, args, m);
                }
            }
            ModeOps::Safe(ops) => {
                if let Some(command) = ops.command
                    && let Some(args) = args.as_ref()
                {
                    command(
                        id,
                        (!c.is_null()).then(|| client_id_of(c)),
                        (!s.is_null()).then(|| session_id_of(s)),
                        (!wl.is_null()).then(|| winlink_id_of(wl)),
                        args,
                        m.as_ref(),
                    );
                }
            }
        }
    }
}

/// What a client reports (its background, its foreground and its theme), if it is attached and
/// shows the window.
fn client_colours_for(c: ClientId, w: WindowId) -> Option<(i32, i32, client_theme)> {
    let (flags, s, bg, fg, theme) = with_state(|st| {
        st.clients.with(c, |c| {
            (c.flags, client_session_id(c), c.tty.bg, c.tty.fg, c.theme)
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

/// Get the background colour of a pane: from a control client, the style of the pane or a client.
pub fn window_pane_get_bg_id(id: PaneId) -> i32 {
    let mut c = window_pane_get_bg_control_client_id(id);
    if c == -1 {
        let wp = pane_ptr_any(id);
        if wp.is_null() {
            return -1;
        }
        // `tty_default_colours` sets the colours and no other field.
        let mut defaults = GRID_DEFAULT_CELL;
        // SAFETY: the table gave the pointer of a live or closed pane, and `defaults` is a local
        // cell. The null pointer for the dim is allowed.
        unsafe { tty_default_colours(&raw mut defaults, wp, null_mut()) };
        if COLOUR_DEFAULT(defaults.bg) {
            c = window_get_bg_client_id(id);
        } else {
            c = defaults.bg;
        }
    }
    c
}

/// Get the background colour of a pane (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_get_bg(wp: *mut window_pane) -> i32 {
    // SAFETY: the caller gives a valid pane.
    window_pane_get_bg_id(unsafe { pane_id_of(wp) })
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

/// Get a client with a foreground for the pane (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_get_fg(wp: *mut window_pane) -> i32 {
    // SAFETY: the caller gives a valid pane.
    window_pane_get_fg_id(unsafe { pane_id_of(wp) })
}

/// If any control mode client exists that has provided a fg color, return it. Otherwise, return -1.
pub fn window_pane_get_fg_control_client_id(id: PaneId) -> i32 {
    match with_state(|st| st.panes.with_any(id, |p| p.control_fg)) {
        Some(fg) if fg != -1 && control_client_exists() => fg,
        _ => -1,
    }
}

/// If any control mode client exists that has provided a fg color, return it (adapter for the old
/// callers that have a pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_get_fg_control_client(wp: *mut window_pane) -> i32 {
    // SAFETY: the caller gives a valid pane.
    window_pane_get_fg_control_client_id(unsafe { pane_id_of(wp) })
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

/// Get the theme of a pane (adapter for the old callers that have a pointer). A null pane has
/// an unknown theme.
///
/// # Safety
/// `wp` is null, or a live or closed pane.
pub unsafe fn window_pane_get_theme(wp: *mut window_pane) -> client_theme {
    if wp.is_null() {
        return client_theme::THEME_UNKNOWN;
    }
    // SAFETY: the caller gives a valid pane, and `wp` is not null here.
    window_pane_get_theme_id(unsafe { pane_id_of(wp) })
}

/// Tell the pane about a change of theme, if it has asked for them.
pub fn window_pane_send_theme_update_id(id: PaneId) {
    if window_pane_exited_id(id) {
        return;
    }
    let Some((changed, screen)) = with_state(|st| {
        st.panes.with_any(id, |p| {
            (
                p.flags.intersects(window_pane_flags::PANE_THEMECHANGED),
                p.screen,
            )
        })
    }) else {
        return;
    };
    if !changed {
        return;
    }
    // SAFETY: `screen` is the field `screen` of the pane: the base screen of the pane, or the
    // screen of its first mode. The mode code owns that pointer and keeps it valid while the
    // mode is in the list, and nothing between the read and this use sets or resets a mode.
    if !unsafe { (*screen).mode }.intersects(mode_flag::MODE_THEME_UPDATES) {
        return;
    }

    let theme = window_pane_get_theme_id(id);
    let Some((event, last)) = with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            let last = p.last_theme;
            if theme != last {
                p.last_theme = theme;
                p.flags &= !window_pane_flags::PANE_THEMECHANGED;
            }
            (p.event, last)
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
            // SAFETY: `event` is the buffer event of the pane (field `event`, which the pty code
            // sets and clears), and the string is a C string of 9 bytes.
            unsafe { bufferevent_write(event, c!("\x1b[?997;2n") as _, 9) };
        }
        client_theme::THEME_DARK => {
            log_debug!("window_pane_send_theme_update: %{} dark theme", id.0);
            // SAFETY: `event` is the buffer event of the pane (see the light theme), and the
            // string is a C string of 9 bytes.
            unsafe { bufferevent_write(event, c!("\x1b[?997;1n") as _, 9) };
        }
        client_theme::THEME_UNKNOWN => {
            log_debug!("window_pane_send_theme_update: %{} unknown theme", id.0);
        }
    }
}

/// Tell the pane about a change of theme (adapter for the old callers that have a pointer). A
/// null pane gets nothing.
///
/// # Safety
/// `wp` is null, or a live or closed pane.
pub unsafe fn window_pane_send_theme_update(wp: *mut window_pane) {
    if wp.is_null() {
        return;
    }
    // SAFETY: the caller gives a valid pane, and `wp` is not null here.
    window_pane_send_theme_update_id(unsafe { pane_id_of(wp) });
}

/// Get the range at a position of the pane border status line, if there is one there.
///
/// # Safety
/// `wp` is null, or a live or closed pane.
pub unsafe fn window_pane_status_get_range(
    wp: *mut window_pane,
    x: u32,
    y: u32,
) -> Option<style_range> {
    if wp.is_null() {
        return None;
    }
    // SAFETY: the caller gives a valid pane, and `wp` is not null here.
    let id = unsafe { pane_id_of(wp) };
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
    // SAFETY: the caller gives a valid pane, so the field is in valid memory. The list of ranges
    // is the list of the border status line, which the format code fills and clears.
    unsafe {
        style_ranges_get_range(
            &(*wp).border_status_line.ranges,
            x.wrapping_sub(xoff as u32).wrapping_sub(2),
        )
    }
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
        st.windows.with_any(w, |win| {
            win.options.as_ref().map(|o| pane_lines_of(o.get()))
        })
    })
    .flatten()
    .unwrap_or_default()
}

/// Get the pane-border-lines setting of a pane: a floating pane has its own.
pub fn window_pane_get_pane_lines_id(id: PaneId) -> pane_lines {
    if pane_is_floating_id(id) {
        with_state(|st| {
            st.panes
                .with_any(id, |p| p.options.as_ref().map(|o| pane_lines_of(o.get())))
        })
        .flatten()
        .unwrap_or_default()
    } else {
        pane_window_id(id).map_or_else(Default::default, window_get_pane_lines_id)
    }
}

/// Get the pane-border-lines setting of a pane (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_get_pane_lines(wp: *mut window_pane) -> pane_lines {
    // SAFETY: the caller gives a valid pane.
    window_pane_get_pane_lines_id(unsafe { pane_id_of(wp) })
}

/// Get the pane-border-status setting of a window, for its tiled panes. A window with no options
/// (it is being destroyed) has no status.
pub fn window_get_pane_status_id(w: WindowId) -> i32 {
    let status = with_state(|st| {
        st.windows.with_any(w, |win| {
            win.options
                .as_ref()
                .map(|o| options_get_number___::<i32>(o.get(), "pane-border-status"))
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

/// Get the pane-border-status setting of a window (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `w` is a live or closed window.
pub unsafe fn window_get_pane_status(w: *mut window) -> i32 {
    // SAFETY: the caller gives a valid window.
    window_get_pane_status_id(unsafe { window_id_of(w) })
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
                .as_ref()
                .map(|o| options_get_number___::<i32>(o.get(), "pane-border-status"))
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

/// Get the pane-border-status setting of a pane (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `wp` is a live or closed pane.
pub unsafe fn window_pane_get_pane_status(wp: *mut window_pane) -> i32 {
    // SAFETY: the caller gives a valid pane.
    window_pane_get_pane_status_id(unsafe { pane_id_of(wp) })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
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
        // SAFETY: all zero bytes are a valid window, except for the lists (Vecs), which are
        // written before anything reads them.
        let mut b = unsafe { xcalloc_box::<window>() };
        // SAFETY: the fields are valid for writes, and the zero bytes are not dropped.
        unsafe {
            std::ptr::write(&raw mut b.winlinks, Vec::new());
            std::ptr::write(&raw mut b.panes, Vec::new());
            std::ptr::write(&raw mut b.z_index, Vec::new());
            std::ptr::write(&raw mut b.last_panes, Vec::new());
            std::ptr::write(&raw mut b.layout, LayoutTree::new());
            std::ptr::write(&raw mut b.name, CString::default());
        }
        b.id = id;
        // SAFETY: a set of options with no parent.
        b.options = unsafe { OwnedOptions::from_raw(options_create(null_mut())) };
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
        assert!(with_state(|s| s.windows.get(WindowId(900))).is_none());
    }

    #[test]
    fn window_with_more_references_is_not_closed_or_destroyed() {
        new_window(901, 2);
        let sink = add_sink("window-closed", cb_seen, 901 as *mut c_void);
        window_remove_ref_id(WindowId(901), "test");
        assert!(SEEN.with_borrow(std::vec::Vec::is_empty));
        assert_eq!(window_references(WindowId(901)), 1);
        assert!(with_state(|s| s.windows.find(WindowId(901))).is_some());
        // The last one fires the event and destroys the window.
        window_remove_ref_id(WindowId(901), "test");
        events_remove_sink(sink);
        assert_eq!(
            SEEN.with_borrow_mut(std::mem::take),
            ["window-closed refs=2"]
        );
        assert!(with_state(|s| s.windows.get(WindowId(901))).is_none());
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
        assert!(with_state(|s| s.windows.get(WindowId(902))).is_none());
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
            assert!(with_state(|s| s.windows.get(WindowId(id))).is_none());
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
    fn new_session() -> *mut session {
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
            curw: null_mut(),
            lastw: Vec::new(),
            windows: RbIndex::new(),
            statusat: 0,
            statuslines: 0,
            options: None,
            flags: 0,
            attached: 0,
            tio: None,
            environ: null_mut(),
        }))
        .as_ptr()
    }

    /// Link a new winlink with index `idx` in `s` to the window `id` (made with `new_window`).
    unsafe fn link(s: *mut session, idx: i32, id: u32) -> *mut winlink {
        // SAFETY: the callers give a session from `new_session` and a window from `new_window`.
        unsafe {
            let wl = winlink_add(&raw mut (*s).windows, idx);
            assert!(!wl.is_null(), "index {idx} is in use");
            winlink_set_session(wl, s);
            winlink_set_window(wl, window_find_by_id(id));
            wl
        }
    }

    /// The window indexes of the winlinks of a session, in the order of a walk.
    unsafe fn indexes(s: *mut session) -> Vec<i32> {
        // SAFETY: the callers give a session from `new_session`, and the walk is read only.
        unsafe { session_winlinks(s).map(|wl| (*wl.as_ptr()).idx).collect() }
    }

    #[test]
    fn winlinks_are_in_index_order_and_an_index_in_use_is_refused() {
        new_window(920, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            for idx in [2, 0, 1] {
                link(s, idx, 920);
            }
            assert_eq!(indexes(s), [0, 1, 2]);
            assert_eq!(winlink_count(&raw mut (*s).windows), 3);
            assert!(winlink_add(&raw mut (*s).windows, 1).is_null());
            // A negative index asks for the first free index at or above `!idx`.
            let wl = winlink_add(&raw mut (*s).windows, -1);
            assert_eq!((*wl).idx, 3);
            let wl = winlink_add(&raw mut (*s).windows, -3);
            assert_eq!((*wl).idx, 4);
            assert_eq!(indexes(s), [0, 1, 2, 3, 4]);
            assert!(winlink_find_by_index(&raw mut (*s).windows, 7).is_null());
            let wl = winlink_find_by_index(&raw mut (*s).windows, 2);
            assert_eq!((*wl).idx, 2);
            assert_eq!((*session_winlink_first(s)).idx, 0);
            assert_eq!((*session_winlink_last(s)).idx, 4);
            assert_eq!(session_winlink_count(SessionId((*s).id)), 5);
            // The two that winlink_add made last have no window yet.
            assert_eq!(
                winlink_find_by_window(&raw mut (*s).windows, window_find_by_id(920))
                    .map(|wl| (*wl.as_ptr()).idx),
                Some(0)
            );
        }
    }

    #[test]
    fn next_and_previous_follow_the_index_and_wrap_by_number() {
        new_window(921, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let wls: Vec<*mut winlink> = [0, 2, 5].iter().map(|&i| link(s, i, 921)).collect();
            assert_eq!(winlink_next(wls[0]), wls[1]);
            assert_eq!(winlink_next(wls[1]), wls[2]);
            assert!(winlink_next(wls[2]).is_null());
            assert!(winlink_previous(wls[0]).is_null());
            assert_eq!(winlink_previous(wls[2]), wls[1]);
            let ids: Vec<WinlinkId> = wls.iter().map(|&wl| winlink_id_of(wl)).collect();
            let sid = session_id_of(s);
            assert_eq!(winlink_next_by_number_id(ids[1], sid, 2), Some(ids[0]));
            assert_eq!(winlink_previous_by_number_id(ids[1], sid, 2), Some(ids[2]));
            assert_eq!(winlink_next_by_number_id(ids[0], sid, 0), Some(ids[0]));
        }
    }

    /// A walk in which the body removes the current winlink sees all the winlinks, in order.
    #[test]
    fn a_walk_can_remove_the_current_winlink() {
        new_window(922, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            for idx in 0..4 {
                link(s, idx, 922);
            }
            let mut seen = Vec::new();
            for wl in session_winlinks(s).map(NonNull::as_ptr) {
                seen.push((*wl).idx);
                winlink_remove(&raw mut (*s).windows, wl);
            }
            assert_eq!(seen, [0, 1, 2, 3]);
            assert_eq!(session_winlink_count(SessionId((*s).id)), 0);
            // The window has only the reference of the test: the winlinks gave theirs back.
            assert_eq!(window_references(WindowId(922)), 1);
        }
    }

    /// A walk in which the body removes the next winlink goes on after the current one (C reads
    /// the freed winlink here).
    #[test]
    fn a_walk_goes_on_when_the_body_removes_the_next_winlink() {
        new_window(923, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            for idx in [0, 1, 2, 4] {
                link(s, idx, 923);
            }
            let mut seen = Vec::new();
            for wl in session_winlinks(s).map(NonNull::as_ptr) {
                seen.push((*wl).idx);
                if (*wl).idx == 0 {
                    winlink_remove(
                        &raw mut (*s).windows,
                        winlink_find_by_index(&raw mut (*s).windows, 1),
                    );
                }
            }
            assert_eq!(seen, [0, 2, 4]);
            assert_eq!(indexes(s), [0, 2, 4]);
        }
    }

    /// The next winlink is read before the body runs: a winlink that the body adds right after the
    /// current one is not in the walk, and one that it adds later is.
    #[test]
    fn a_walk_does_not_see_a_winlink_added_right_after_the_current_one() {
        new_window(928, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            for idx in [0, 2, 5] {
                link(s, idx, 928);
            }
            let mut seen = Vec::new();
            for wl in session_winlinks(s).map(NonNull::as_ptr) {
                seen.push((*wl).idx);
                if (*wl).idx == 0 {
                    link(s, 1, 928);
                } else if (*wl).idx == 2 {
                    link(s, 3, 928);
                    link(s, 6, 928);
                }
            }
            assert_eq!(seen, [0, 2, 5, 6]);
            assert_eq!(indexes(s), [0, 1, 2, 3, 5, 6]);
        }
    }

    /// `winlink_shuffle_up` moves the winlinks up by one to make room, and the index follows.
    #[test]
    fn shuffle_up_moves_the_winlinks_in_the_index() {
        new_window(924, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let wls: Vec<*mut winlink> = [0, 1, 2, 4].iter().map(|&i| link(s, i, 924)).collect();
            assert_eq!(winlink_shuffle_up(s, wls[1], false), 2);
            assert_eq!(indexes(s), [0, 1, 3, 4]);
            assert_eq!(winlink_find_by_index(&raw mut (*s).windows, 3), wls[2]);
            assert_eq!(winlink_next(wls[1]), wls[2]);
            assert_eq!(winlink_previous(wls[3]), wls[2]);
            // The room before an index.
            assert_eq!(winlink_shuffle_up(s, wls[0], true), 0);
            assert_eq!(indexes(s), [1, 2, 3, 4]);
            assert_eq!(winlink_find_by_index(&raw mut (*s).windows, 1), wls[0]);
        }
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
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let wl = link(s, 0, 925);
            let id = (*wl).id;
            assert_eq!(window_references(WindowId(925)), 1);
            assert!(!(*wl).window.is_null());
            let w = window_find_by_id(925);
            assert_eq!((*w).winlinks, [id]);

            let sink = add_sink("window-closed", cb_at_close, id_bits(SessionId((*s).id)));
            winlink_remove(&raw mut (*s).windows, wl);
            events_remove_sink(sink);

            // The event had the winlink in the index, and the payload held a second reference.
            assert_eq!(AT_CLOSE.with_borrow_mut(std::mem::take), [(1, 2)]);
            assert_eq!(session_winlink_count(SessionId((*s).id)), 0);
            assert!(with_state(|st| st.winlinks.get(id)).is_none());
            // The last reference destroyed the window.
            assert!(with_state(|st| st.windows.get(WindowId(925))).is_none());
        }
    }

    #[test]
    fn a_winlink_keeps_one_reference_to_its_window_and_a_new_window_replaces_it() {
        new_window(926, 0);
        new_window(927, 5);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let wl = link(s, 0, 927);
            assert_eq!(window_references(WindowId(927)), 6);
            let wl2 = link(s, 1, 927);
            assert_eq!(window_references(WindowId(927)), 7);
            // A second window: the first one gives its reference back.
            winlink_set_window(wl, window_find_by_id(926));
            assert_eq!(window_references(WindowId(927)), 6);
            assert_eq!(window_references(WindowId(926)), 1);
            assert_eq!((*(*wl).window).id, 926);
            let w927 = window_find_by_id(927);
            assert_eq!((*w927).winlinks, [(*wl2).id]);
            winlink_remove(&raw mut (*s).windows, wl2);
            assert_eq!(window_references(WindowId(927)), 5);
        }
    }

    /// A swap gives each winlink the window of the other one, at the end of the list of that
    /// window, and the reference goes with the window.
    #[test]
    fn swapping_windows_moves_the_references_and_the_list_entries() {
        new_window(930, 0);
        new_window(931, 0);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let (wa, wb) = (window_find_by_id(930), window_find_by_id(931));
            let (a1, b1, a2) = (link(s, 0, 930), link(s, 1, 931), link(s, 2, 930));
            assert_eq!((*wa).winlinks, [(*a1).id, (*a2).id]);
            winlink_swap_windows(a1, b1);
            assert_eq!(((*a1).window, (*b1).window), (wb, wa));
            assert_eq!((*wa).winlinks, [(*a2).id, (*b1).id]);
            assert_eq!((*wb).winlinks, [(*a1).id]);
            assert_eq!(window_references(WindowId(930)), 2);
            assert_eq!(window_references(WindowId(931)), 1);
            // A winlink that goes away gives back the reference of the window that it shows.
            winlink_remove(&raw mut (*s).windows, a1);
            assert_eq!(window_references(WindowId(931)), 0);
            assert_eq!(window_references(WindowId(930)), 2);
        }
    }

    /// The functions on IDs give the same results as the adapters, and a winlink without a
    /// session has no neighbour.
    #[test]
    fn the_functions_on_ids_follow_the_index_and_the_stack() {
        new_window(940, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let ids: Vec<WinlinkId> = [1, 3, 6].iter().map(|&i| (*link(s, i, 940)).id).collect();
            let sid = SessionId((*s).id);
            assert_eq!(winlink_next_id(ids[0]), Some(ids[1]));
            assert_eq!(winlink_previous_id(ids[0]), None);
            assert_eq!(winlink_next_by_number_id(ids[2], sid, 1), Some(ids[0]));
            assert_eq!(winlink_previous_by_number_id(ids[0], sid, 2), Some(ids[1]));
            assert_eq!(session_first_winlink(sid), Some(ids[0]));
            assert_eq!(session_last_winlink(sid), Some(ids[2]));
            // A winlink that has no session is in no index.
            let orphan = winlink_add(&raw mut (*s).windows, 9);
            assert_eq!(winlink_next_id((*orphan).id), None);

            winlink_stack_push_id(sid, ids[0]);
            winlink_stack_push_id(sid, ids[1]);
            assert_eq!(session_lastw_ids(sid).collect::<Vec<_>>(), [ids[1], ids[0]]);
            winlink_stack_remove_id(sid, ids[1]);
            assert_eq!(session_lastw_ids(sid).collect::<Vec<_>>(), [ids[0]]);

            assert_eq!(winlink_shuffle_up_id(sid, None, true), -1);
            assert_eq!(winlink_shuffle_up_id(sid, Some(ids[0]), false), 2);
            assert_eq!(winlink_shuffle_up_id(sid, Some(ids[1]), true), 3);
            assert_eq!(indexes(s), [1, 4, 6, 9]);
        }
    }

    /// The window functions of a session that do not move the current window.
    #[test]
    fn the_window_functions_of_a_session_work_on_ids() {
        new_window(942, 1);
        new_window(943, 1);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let sid = SessionId((*s).id);
            let ids: Vec<WinlinkId> = [0, 1, 2, 3]
                .iter()
                .map(|&i| (*link(s, i, 942)).id)
                .collect();
            // A window that is in the session, and one that is not.
            assert!(session_has_window(sid, WindowId(942)));
            assert!(!session_has_window(sid, WindowId(943)));
            assert!(!session_has_window(SessionId(7), WindowId(942)));
            assert!(session_has(s, window_find_by_id(942)));
            assert!(!session_has(null_mut(), window_find_by_id(942)));
            // A window with one reference is not linked outside the session (the C quirk: the
            // count of the references decides). The other has 5.
            assert!(session_is_linked(sid, WindowId(942)));
            assert!(!session_is_linked(sid, WindowId(943)));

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
                session_attach(sid, WindowId(943), 2),
                Err(b"index in use: 2".to_vec())
            );
        }
    }

    /// The only window of a session is not detached: the caller destroys the session.
    #[test]
    fn the_only_window_of_a_session_is_not_detached() {
        new_window(944, 0);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlink is made here.
        unsafe {
            let wl = link(s, 5, 944);
            assert!(!session_detach(SessionId((*s).id), (*wl).id));
            assert_eq!(indexes(s), [5]);
            assert_eq!(window_references(WindowId(944)), 1);
        }
    }

    /// The flags of a window and of all its winlinks go together.
    #[test]
    fn clearing_the_flags_of_a_winlink_clears_the_window_and_all_its_winlinks() {
        new_window(941, 0);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let (a, b) = (link(s, 0, 941), link(s, 1, 941));
            let w = window_find_by_id(941);
            (*w).flags |= WINDOW_ALERTFLAGS;
            (*a).flags |= WINLINK_ALERTFLAGS | winlink_flags::WINLINK_VISITED;
            (*b).flags |= winlink_flags::WINLINK_BELL;
            winlink_clear_flags_id((*a).id);
            assert!(!(*w).flags.intersects(WINDOW_ALERTFLAGS));
            assert!(!(*a).flags.intersects(WINLINK_ALERTFLAGS));
            assert!((*a).flags.intersects(winlink_flags::WINLINK_VISITED));
            assert!((*b).flags.is_empty());
            assert_eq!(window_winlink_ids(WindowId(941)).count(), 2);
            assert_eq!(window_winlink_ids(WindowId(999)).count(), 0);
        }
    }

    /// The setters write the ID and the mirror pointer together.
    #[test]
    fn the_setters_of_the_links_write_the_id_and_the_mirror() {
        new_window(933, 0);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let wl = winlink_add(&raw mut (*s).windows, 0);
            assert!((*wl).session.is_null() && (*wl).session_id.is_none());
            winlink_set_session(wl, s);
            assert_eq!(((*wl).session, (*wl).session_id), (s, Some(SessionId(0))));
            assert!((*s).curw.is_null() && (*s).curw_id.is_none());
            session_set_curw(s, wl);
            assert_eq!(((*s).curw, (*s).curw_id), (wl, Some((*wl).id)));
            session_set_curw(s, null_mut());
            assert!((*s).curw.is_null() && (*s).curw_id.is_none());
        }
    }

    /// The stack of the last windows has the last pushed winlink first, and a winlink is in it
    /// once.
    #[test]
    fn the_stack_of_last_windows_has_the_newest_first() {
        new_window(932, 0);
        let s = new_session();
        // SAFETY: `s` is a session from `new_session`, and the winlinks are made here.
        unsafe {
            let (a, b) = (link(s, 0, 932), link(s, 1, 932));
            let sid = SessionId((*s).id);
            winlink_stack_push_id(sid, (*a).id);
            winlink_stack_push_id(sid, (*b).id);
            assert_eq!(session_lastw_first(s), b);
            winlink_stack_push_id(sid, (*a).id);
            assert_eq!((*s).lastw, [(*a).id, (*b).id]);
            assert_eq!(session_lastw(s).count(), 2);
            winlink_stack_remove(s, a);
            assert_eq!((*s).lastw, [(*b).id]);
            assert!(!(*a).flags.intersects(winlink_flags::WINLINK_VISITED));
        }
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
        }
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

        assert_eq!(active_at(status, &z, 12, 6), Some(PaneId(2)));
        // The top left border cell of the floating pane.
        assert_eq!(active_at(status, &z, 9, 4), Some(PaneId(2)));
        assert_eq!(active_at(status, &z, 8, 4), Some(PaneId(1)));
        let mut bare = float;
        bare.no_lines = true;
        assert_eq!(active_at(status, &[bare, tile], 9, 4), Some(PaneId(1)));
        assert_eq!(active_at(status, &[bare, tile], 10, 5), Some(PaneId(2)));
        // Outside the window.
        assert_eq!(active_at(status, &[tile], 200, 0), None);
        // A pane that is not visible has no cell.
        let mut hidden = tile;
        hidden.visible = false;
        assert!(!hidden.contains(1, 1));
        assert_eq!(active_at(status, &[hidden], 1, 1), None);
    }

    /// The status line of a pane (the line over it) belongs to the pane when the status is on top.
    #[test]
    fn the_status_line_over_a_pane_belongs_to_the_pane() {
        let a = tiled(1, 0, 1, 80, 10, 0);
        let b = tiled(2, 0, 12, 80, 11, 0);
        let z = [a, b];
        // The border line between them is the status line of the lower pane.
        assert_eq!(
            active_at(pane_status::PANE_STATUS_TOP, &z, 5, 11),
            Some(PaneId(2))
        );
        assert_eq!(
            active_at(pane_status::PANE_STATUS_OFF, &z, 5, 11),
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
        let (_w, p) = window_with_panes(920, 1);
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
        let _ = p;
    }

    /// The text of the last search is owned bytes: it ends at a NUL byte, and a pane that never
    /// searched has none.
    #[test]
    fn the_search_text_of_a_pane_is_owned_bytes() {
        let (_w, _p) = window_with_panes(921, 1);
        with_state(|st| {
            st.panes.with_mut_any(PaneId(0), |wp| {
                assert!(wp.searchstr_ptr().is_null());
                wp.set_searchstr(b"abc\0def");
                // SAFETY: the pointer is the C string of the field.
                assert_eq!(unsafe { CStr::from_ptr(wp.searchstr_ptr().cast()) }, c"abc");
                wp.set_searchstr(b"");
                // SAFETY: the pointer is the C string of the field (empty, not null).
                assert_eq!(unsafe { CStr::from_ptr(wp.searchstr_ptr().cast()) }, c"");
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

        let s = new_session();
        // SAFETY: `s` is a session from `new_session`.
        let id = unsafe { SessionId((*s).id) };
        // SAFETY: `s` is the session from `new_session`, which nothing frees in this test.
        assert!(unsafe { (*s).cwd_ptr() }.is_null());
        session_set_cwd(id, c"/tmp/one");
        session_set_cwd(id, c"/tmp/two");
        // SAFETY: as above, and the pointer is a C string that the session owns.
        let cwd = unsafe { CStr::from_ptr((*s).cwd_ptr().cast()) };
        assert_eq!(cwd.to_bytes(), b"/tmp/two");
    }

    /// A group lists its sessions in the order that they joined, a session is in one group, the
    /// walk survives the removal of the current session, and the last removal drops the group.
    #[test]
    fn a_session_group_keeps_the_order_of_joining_and_ends_with_its_last_session() {
        // A group stores IDs only: the sessions need not be in the table.
        let ids = [SessionId(30), SessionId(10), SessionId(20)];
        let sg = session_group_new("test-group-order");
        assert_eq!(session_group_new("test-group-order"), sg);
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
        assert!(find_session_group("test-group-other").is_some());
        assert_eq!(
            session_group_of(ids[1]).as_deref(),
            Some("test-group-order")
        );
        // SAFETY: `sg` is the group that was made above.
        assert_eq!(unsafe { session_group_count(sg) }, 3);

        let mut seen = Vec::new();
        for s in session_group_session_ids("test-group-order") {
            seen.push(s);
            session_group_remove(s);
        }
        assert_eq!(seen, ids);
        assert!(find_session_group("test-group-order").is_none());
        // The other group never had a session: it stays until someone removes it.
        drop(remove_session_group("test-group-other"));
        assert_eq!(session_group_of(ids[0]), None);
    }

    /// A window with no panes in the table, and `n` panes (IDs 0 to n-1) in the pane table that
    /// are in no list. Gives the window and the panes.
    fn window_with_panes(id: u32, n: u32) -> (*mut window, Vec<*mut window_pane>) {
        new_window(id, 1);
        let panes = (0..n)
            .map(|i| {
                // SAFETY: all zero bytes are a valid pane, except the queue of resizes.
                let mut b = unsafe { xcalloc_box::<window_pane>() };
                // SAFETY: the field is valid for a write, and the zero bytes are not dropped.
                unsafe { std::ptr::write(&raw mut b.resize_queue, VecDeque::new()) };
                b.id = i;
                with_state(|s| s.panes.insert(PaneId(i), b, 1)).as_ptr()
            })
            .collect();
        (window_ptr(WindowId(id)), panes)
    }

    fn ptrs(it: impl Iterator<Item = NonNull<window_pane>>) -> Vec<*mut window_pane> {
        it.map(NonNull::as_ptr).collect()
    }

    #[test]
    fn the_pane_walks_keep_the_list_order_and_read_the_next_pane_first() {
        let (w, p) = window_with_panes(910, 3);
        let wid = WindowId(910);
        // SAFETY: the window and the panes are in the tables.
        unsafe {
            assert!(window_panes_empty(w));
            assert!(window_pane_first(w).is_null());
            assert!(window_pane_last(w).is_null());
            assert!(window_last_pane_first(w).is_null());
            assert!(ptrs(window_panes(w)).is_empty());

            // List order p0 p1 p2, z order p2 p0 p1, stack of last panes p1 p0.
            for &wp in &p {
                window_pane_list_insert(w, PaneList::Panes, wp, PaneListPos::Tail);
            }
            for wp in [p[2], p[0], p[1]] {
                window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Tail);
            }
            window_pane_stack_push_id(window_id_of(w), pane_id_of(p[0]));
            window_pane_stack_push_id(window_id_of(w), pane_id_of(p[1]));

            assert!(!window_panes_empty(w));
            assert_eq!(ptrs(window_panes(w)), [p[0], p[1], p[2]]);
            assert_eq!(ptrs(window_panes(w).rev()), [p[2], p[1], p[0]]);
            assert_eq!(ptrs(window_z_panes(w)), [p[2], p[0], p[1]]);
            assert_eq!(ptrs(window_z_panes(w).rev()), [p[1], p[0], p[2]]);
            assert_eq!(ptrs(window_z_panes_bottom_up(w)), [p[1], p[0], p[2]]);
            assert_eq!(ptrs(window_last_panes(w)), [p[1], p[0]]);
            assert_eq!(window_pane_first(w), p[0]);
            assert_eq!(window_pane_last(w), p[2]);
            assert_eq!(window_last_pane_first(w), p[1]);
            assert_eq!(window_pane_next(w, p[0]), p[1]);
            assert!(window_pane_next(w, p[2]).is_null());
            assert_eq!(window_pane_prev(w, p[2]), p[1]);
            assert!(window_pane_prev(w, p[0]).is_null());
            assert_eq!(window_pane_z_next(w, p[2]), p[0]);
            assert!(window_pane_z_next(w, p[1]).is_null());
            assert_eq!(window_pane_z_prev(w, p[1]), p[0]);
            assert!(window_pane_z_prev(w, p[2]).is_null());
            assert!(window_pane_next(w, null_mut()).is_null());
            assert!((*p[0]).flags.intersects(window_pane_flags::PANE_VISITED));

            // A body that removes the current pane still reaches the others.
            let mut seen = Vec::new();
            for wp in window_panes(w).map(NonNull::as_ptr) {
                seen.push(wp);
                window_pane_list_remove(w, PaneList::Panes, wp);
            }
            assert_eq!(seen, [p[0], p[1], p[2]]);
            assert!(window_panes_empty(w));

            // A body that removes the next pane: the walk goes on after the current pane.
            for &wp in &p {
                window_pane_list_insert(w, PaneList::Panes, wp, PaneListPos::Tail);
            }
            let mut seen = Vec::new();
            for wp in window_panes(w).map(NonNull::as_ptr) {
                seen.push(wp);
                window_pane_list_remove(w, PaneList::Panes, p[1]);
            }
            assert_eq!(seen, [p[0], p[2]]);

            // Take the stack apart as `window_destroy_panes` does.
            while !window_last_pane_first(w).is_null() {
                window_pane_stack_remove(w, window_last_pane_first(w));
            }
            assert!(ptrs(window_last_panes(w)).is_empty());
            assert!(!(*p[0]).flags.intersects(window_pane_flags::PANE_VISITED));
        }
        assert_eq!(
            pane_list_first(wid, PaneList::Panes).map(|i| i.id),
            Some(PaneId(0))
        );
    }

    #[test]
    fn the_insert_positions_and_the_replace_keep_the_tailq_results() {
        let (w, _) = window_with_panes(911, 10);
        let wid = WindowId(911);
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
        assert!(!w.is_null());
    }

    #[test]
    fn a_long_list_is_walked_in_order_and_a_change_in_the_body_is_seen() {
        let n = WALK_COPY as u32 + 3;
        let (w, p) = window_with_panes(914, n);
        // SAFETY: the window and the panes are in the tables.
        unsafe {
            for &wp in &p {
                window_pane_list_insert(w, PaneList::Panes, wp, PaneListPos::Tail);
            }
            assert_eq!(ptrs(window_panes(w)), p);
            let back: Vec<_> = p.iter().rev().copied().collect();
            assert_eq!(ptrs(window_panes(w).rev()), back);
            // The body takes out the next pane: the walk skips it (a long list asks at each step).
            let mut seen = Vec::new();
            for wp in window_panes(w).map(NonNull::as_ptr) {
                seen.push(wp);
                if wp == p[0] {
                    window_pane_list_remove(w, PaneList::Panes, p[1]);
                }
            }
            assert_eq!(seen.len(), p.len() - 1);
            assert!(!seen.contains(&p[1]));
            // A short list does the same after a change: take out the pane after the next one.
            window_pane_list_insert(
                w,
                PaneList::Panes,
                p[1],
                PaneListPos::After(pane_id_of(p[0])),
            );
            for &wp in &p[5..] {
                window_pane_list_remove(w, PaneList::Panes, wp);
            }
            let mut seen = Vec::new();
            for wp in window_panes(w).map(NonNull::as_ptr) {
                seen.push(wp);
                if wp == p[0] {
                    window_pane_list_remove(w, PaneList::Panes, p[2]);
                }
            }
            assert_eq!(seen, [p[0], p[1], p[3], p[4]]);
            // A pane added in the body is not in the walk, and a walk that is over stays over.
            let mut walk = window_panes(w);
            while walk.next().is_some() {}
            window_pane_list_insert(w, PaneList::Panes, p[9], PaneListPos::Tail);
            assert!(walk.next().is_none());
        }
    }

    #[test]
    fn the_pointer_of_a_list_item_is_the_table_pointer_of_its_id() {
        let (w, p) = window_with_panes(915, 2);
        // SAFETY: the window and the panes are in the tables.
        unsafe {
            window_pane_list_insert(w, PaneList::Panes, p[0], PaneListPos::Tail);
            window_pane_list_insert(w, PaneList::ZIndex, p[0], PaneListPos::Tail);
            window_pane_stack_push_id(window_id_of(w), pane_id_of(p[1]));
            assert_eq!(
                with_pane_list(WindowId(915), PaneList::Panes, |v| v[0].ptr.as_ptr()),
                Some(p[0])
            );
            #[cfg(debug_assertions)]
            {
                graph_check();
                // The mirror of an item that is not the table pointer.
                with_state(|st| {
                    st.windows.with_mut_any(WindowId(915), |w| {
                        w.panes[0].ptr = NonNull::dangling();
                    })
                });
                assert!(std::panic::catch_unwind(graph_check).is_err());
            }
        }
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
    fn the_setters_of_the_pane_links_write_the_id_and_the_mirror() {
        let (w, p) = window_with_panes(916, 2);
        let (wid, pid) = (WindowId(916), PaneId(1));
        // SAFETY: the window and the panes are in the tables.
        unsafe {
            window_pane_link_window(p[0], w);
            window_link_active(w, p[0]);
            window_link_modal_id(wid, Some(pid));
            assert_eq!((*p[0]).window_id, Some(wid));
            assert_eq!((*p[0]).window, w);
            assert_eq!(((*w).active_id, (*w).active), (Some(PaneId(0)), p[0]));
            assert_eq!(((*w).modal_id, (*w).modal), (Some(pid), p[1]));
            #[cfg(debug_assertions)]
            graph_check();

            window_link_active(w, null_mut());
            window_link_modal(w, null_mut());
            window_pane_link_window_id(PaneId(0), None);
            assert_eq!(((*w).active_id, (*w).active), (None, null_mut()));
            assert_eq!(((*w).modal_id, (*w).modal), (None, null_mut()));
            assert_eq!(((*p[0]).window_id, (*p[0]).window), (None, null_mut()));
            #[cfg(debug_assertions)]
            graph_check();

            // A mirror that is not the pointer of its ID is found.
            #[cfg(debug_assertions)]
            {
                (*w).active = p[1];
                assert!(std::panic::catch_unwind(graph_check).is_err());
                (*w).active = null_mut();
                let p1 = p[1];
                (*p1).window = w;
                assert!(std::panic::catch_unwind(graph_check).is_err());
            }
        }
    }

    #[test]
    fn the_stack_remove_takes_a_visited_pane_out_of_the_stack_that_holds_it() {
        let (a, p) = window_with_panes(912, 1);
        new_window(913, 1);
        let b = window_ptr(WindowId(913));
        // SAFETY: the windows and the pane are in the tables.
        unsafe {
            // swap-pane between windows leaves a pane in the stack of its old window, and asks
            // for the remove with the other window.
            window_pane_stack_push_id(window_id_of(a), pane_id_of(p[0]));
            window_pane_stack_remove(b, p[0]);
            assert!(window_last_pane_first(a).is_null());
            assert!(!(*p[0]).flags.intersects(window_pane_flags::PANE_VISITED));
            // A pane that is not marked is left as it is.
            window_pane_list_insert(a, PaneList::LastPanes, p[0], PaneListPos::Head);
            window_pane_stack_remove(a, p[0]);
            assert_eq!(window_last_pane_first(a), p[0]);
        }
    }
}
