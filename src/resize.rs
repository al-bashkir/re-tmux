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

use crate::libc::sscanf_size;
use crate::options_::*;
use crate::*;

/// A size in cells, and the size of a cell in pixels (0: not known).
#[derive(Clone, Copy)]
pub struct WindowSize {
    pub sx: u32,
    pub sy: u32,
    pub xpixel: u32,
    pub ypixel: u32,
}

/// Tells if a client does not count for the size of a window: the client, the window size
/// option, the aggressive-resize option, and the session and window that the size is for.
pub type SkipClient =
    fn(ClientId, window_size_option, bool, Option<SessionId>, Option<WindowId>) -> bool;

/// The name of a client for a log line. The name is looked up when the line is written, so
/// there is no lookup while the log is off. Write no log line with it inside a scope of the
/// client table.
struct ClientName(ClientId);

impl std::fmt::Display for ClientName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = with_state(|st| st.clients.with_any(self.0, |c| c.name)).unwrap_or(null());
        // SAFETY: `name` is the name field of the client with this ID, read just now: a C
        // string that the client code writes when it makes the client (before the client is in
        // the table) and frees with the client. The client is in the table, and the formatting
        // that follows runs no code that frees it.
        let name = unsafe { _s(name) };
        std::fmt::Display::fmt(&name, f)
    }
}

/// The flags and the session of a client, or none if the client is not in the table.
fn client_state(c: ClientId) -> Option<(client_flag, Option<SessionId>)> {
    with_state(|st| st.clients.with_any(c, |c| (c.flags, client_session_id(c))))
}

/// What the size of a window needs from a client: the size of its terminal (less the columns of
/// the sidebar), the lines of its status line, and the size of a cell in pixels.
struct ClientSize {
    sx: u32,
    sy: u32,
    xpixel: u32,
    ypixel: u32,
    lines: u32,
}

/// The size of the terminal of a client, or none if the client is not in the table.
fn client_size(c: ClientId) -> Option<ClientSize> {
    with_state(|st| {
        st.clients.with_any(c, |c| ClientSize {
            sx: c.tty.sx - sidebar_width(c),
            sy: c.tty.sy,
            xpixel: c.tty.xpixel,
            ypixel: c.tty.ypixel,
            lines: status_line_size_in(st, c),
        })
    })
}

/// The size that a control client has for a window (`refresh-client -C @window:WxH`), or none.
///
/// (adapter for control.rs; known gap: the control state of a client is a raw field)
fn control_window_size(c: ClientId, w: WindowId) -> Option<(u32, u32)> {
    let cp = client_ptr_any(c);
    if cp.is_null() {
        return None;
    }
    let (mut cx, mut cy) = (0, 0);
    // SAFETY: `cp` is the pointer of the client with this ID, from the table just now, and the
    // call runs no other server code, so the client stays valid. The call reads the field
    // `control_state` of the client and the tree of control windows that it points to. The
    // control client code (control.rs) is the only writer of them, and it does not run here.
    let found = unsafe { control_get_window_size(cp, w.0, &raw mut cx, &raw mut cy) };
    found.then_some((cx, cy))
}

/// The pane that a window is zoomed on, or none if it is not zoomed.
///
/// (adapter for the zoom code of window_.rs, which takes pointers)
fn zoomed_pane(w: WindowId) -> Option<PaneId> {
    let wp = window_ptr(w);
    if wp.is_null() {
        return None;
    }
    // SAFETY: `wp` is the pointer of a live window, from the table just now, and the call runs no
    // other server code. The pane that the call gives is a pane of the window.
    unsafe {
        let zwp = window_zoomed_pane(wp);
        (!zwp.is_null()).then(|| pane_id_of(zwp))
    }
}

/// Unzoom a window and fire the events of it.
///
/// (adapter for the zoom code of window_.rs, which takes pointers)
fn unzoom_window(w: WindowId) {
    let wp = window_ptr(w);
    if !wp.is_null() {
        // SAFETY: `wp` is the pointer of a live window, from the table just now. The caller
        // holds no scope of a table, as the events of the unzoom fire.
        unsafe { window_unzoom(wp, 1) };
    }
}

/// Zoom a window on a pane.
///
/// (adapter for the zoom code of window_.rs, which takes pointers)
fn zoom_pane(wp: PaneId) {
    let p = pane_ptr(wp);
    if !p.is_null() {
        // SAFETY: `p` is the pointer of a live pane, from the table just now. The caller holds
        // no scope of a table, as the zoom sets the active pane and fires its events.
        unsafe { window_zoom(p) };
    }
}

/// Update the offsets of the clients that show a window, and redraw them if they changed.
///
/// (adapter for tty_.rs; known gap: it follows the session pointer of each client)
fn update_window_offset(w: WindowId) {
    let wp = window_ptr(w);
    if !wp.is_null() {
        // SAFETY: `wp` is the pointer of a live window, from the table just now. The call
        // reads the mirror pointers `session` of the clients, and `curw` of their sessions;
        // `client_store_session` and `session_set_curw_id` write each of them together with its
        // ID, and no scope of a table is open, so no reference to a client or a session lives.
        unsafe { tty_update_window_offset(wp) };
    }
}

/// Fire the event for a resized window, with the size before and after.
fn resize_fire_window_resized(w: WindowId, old_sx: u32, old_sy: u32) {
    let Some((sx, sy)) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))) else {
        return;
    };
    let mut ep = event_payload_create();

    events_set_target_window(&mut ep, w);
    event_payload_set_window_id(&mut ep, "window", w);
    event_payload_set_uint(&mut ep, "width", sx);
    event_payload_set_uint(&mut ep, "height", sy);
    event_payload_set_uint(&mut ep, "old_width", old_sx);
    event_payload_set_uint(&mut ep, "old_height", old_sy);
    events_fire("window-resized", ep);
}

/// Resize a window: the layout first, and the window is no smaller than the layout. A zoomed
/// window is unzoomed and zoomed again.
pub fn resize_window(w: WindowId, mut sx: u32, mut sy: u32, xpixel: i32, ypixel: i32) {
    let Some((old_sx, old_sy)) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy)))
    else {
        return;
    };

    // Check size limits.
    sx = sx.clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
    sy = sy.clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);

    // If the window is zoomed, unzoom.
    let zwp = zoomed_pane(w);
    if zwp.is_some() {
        unzoom_window(w);
    }

    // Resize the layout first.
    layout_resize(w, sx, sy);

    // Resize the window, it can be no smaller than the layout.
    // A window always has a layout; the size 0 only keeps this code sound without one.
    let root = layout_root(w)
        .and_then(|root| layout_cell_geometry(w, root))
        .unwrap_or(layout_geometry {
            sx: 0,
            sy: 0,
            xoff: 0,
            yoff: 0,
        });
    if sx < root.sx {
        sx = root.sx;
    }
    if sy < root.sy {
        sy = root.sy;
    }
    window_resize_id(w, sx, sy, xpixel, ypixel);
    log_debug!(
        "{}: @{} resized to {}x{}; layout {}x{}",
        "resize_window",
        w.0,
        sx,
        sy,
        root.sx,
        root.sy,
    );

    // Restore the window zoom state.
    if let Some(zwp) = zwp
        && window_has_pane_id(w, zwp)
    {
        zoom_pane(zwp);
    }

    update_window_offset(w);
    server_redraw_window_id(w);
    events_fire_window("window-layout-changed", w);
    resize_fire_window_resized(w, old_sx, old_sy);
    with_state(|st| {
        st.windows
            .with_mut_any(w, |win| win.flags &= !window_flag::RESIZE)
    });
}

/// Is the size of a client left out of the size of a window?
pub fn ignore_client_size(c: ClientId) -> bool {
    let Some((flags, session)) = client_state(c) else {
        return true;
    };
    if session.is_none() {
        return true;
    }
    if flags.intersects(CLIENT_NOSIZEFLAGS) {
        return true;
    }
    if flags.intersects(client_flag::IGNORESIZE) {
        // Ignore flagged clients if there are any attached clients
        // that aren't flagged.
        for loop_ in all_client_ids() {
            let Some((loop_flags, loop_session)) = client_state(loop_) else {
                continue;
            };
            if loop_session.is_none() {
                continue;
            }
            if loop_flags.intersects(CLIENT_NOSIZEFLAGS) {
                continue;
            }
            if !loop_flags.intersects(client_flag::IGNORESIZE) {
                return true;
            }
        }
    }
    flags.intersects(client_flag::CONTROL)
        && !flags.intersects(client_flag::SIZECHANGED)
        && !flags.intersects(client_flag::WINDOWSIZECHANGED)
}

/// Does the session of a client have a window?
fn client_has_window(c: ClientId, w: WindowId) -> bool {
    client_state(c)
        .and_then(|(_, session)| session)
        .is_some_and(|s| session_has_window(s, w))
}

/// The number of clients that have a window, counted up to 2: the caller cares only if there
/// is more than one.
pub fn clients_with_window(w: WindowId) -> u32 {
    let mut n = 0u32;
    for loop_ in all_client_ids() {
        if ignore_client_size(loop_) || !client_has_window(loop_, w) {
            continue;
        }
        n += 1;
        if n > 1 {
            break;
        }
    }
    n
}

/// What the size of a window needs from the window.
struct WindowInfo {
    id: WindowId,
    manual_sx: u32,
    manual_sy: u32,
    /// The pointer of the latest client (only compared, never read).
    latest: *mut std::ffi::c_void,
}

/// Work out the size of a window or of a new window from the sizes of the clients. The result
/// says if a suitable size was found. `skip_client` tells which clients to leave out; `c` is
/// never left out.
pub fn clients_calculate_size(
    type_: window_size_option,
    current: bool,
    c: Option<ClientId>,
    s: Option<SessionId>,
    w: Option<WindowId>,
    skip_client: SkipClient,
) -> (bool, WindowSize) {
    let __func__ = "clients_calculate_size";
    let win = w.and_then(|w| {
        with_state(|st| {
            st.windows.with_any(w, |win| WindowInfo {
                id: w,
                manual_sx: win.manual_sx,
                manual_sy: win.manual_sy,
                latest: win.latest,
            })
        })
    });
    let w = win.as_ref().map(|win| win.id);
    let mut n = 0;

    // Start comparing with 0 for largest and UINT_MAX for smallest or
    // latest.
    let (mut sx, mut sy) = if type_ == window_size_option::WINDOW_SIZE_LARGEST {
        (0, 0)
    } else if let Some(win) = win
        .as_ref()
        .filter(|_| type_ == window_size_option::WINDOW_SIZE_MANUAL)
    {
        log_debug!(
            "{}: manual size {}x{}",
            __func__,
            win.manual_sx,
            win.manual_sy
        );
        (win.manual_sx, win.manual_sy)
    } else {
        (u32::MAX, u32::MAX)
    };
    let mut xpixel = 0;
    let mut ypixel = 0;

    // For latest, count the number of clients with this window. We only
    // care if there is more than one.
    if type_ == window_size_option::WINDOW_SIZE_LATEST
        && let Some(w) = w
    {
        n = clients_with_window(w);
    }

    // Skip setting the size if manual
    if type_ != window_size_option::WINDOW_SIZE_MANUAL {
        // loop_ over the clients and work out the size.
        for loop_ in all_client_ids() {
            let is_c = Some(loop_) == c;
            if !is_c && ignore_client_size(loop_) {
                log_debug!("{}: ignoring {} (1)", __func__, ClientName(loop_));
                continue;
            }
            if !is_c && skip_client(loop_, type_, current, s, w) {
                log_debug!("{}: skipping {} (1)", __func__, ClientName(loop_));
                continue;
            }

            // If there are multiple clients attached, only accept the
            // latest client; otherwise let the only client be chosen as
            // for smallest.
            if type_ == window_size_option::WINDOW_SIZE_LATEST
                && n > 1
                && let Some(win) = &win
                && client_ptr_any(loop_).cast::<std::ffi::c_void>() != win.latest
            {
                log_debug!("{}: {} is not latest", __func__, ClientName(loop_));
                continue;
            }
            let Some(size) = client_size(loop_) else {
                continue;
            };

            // Work out this client's size.
            let (cx, cy) = win
                .as_ref()
                .and_then(|win| control_window_size(loop_, win.id))
                .filter(|&(cx, cy)| cx != 0 && cy != 0)
                .unwrap_or((size.sx, size.sy.wrapping_sub(size.lines)));

            // If it is larger or smaller than the best so far, update the
            // new size.
            if type_ == window_size_option::WINDOW_SIZE_LARGEST {
                if cx > sx {
                    sx = cx;
                }
                if cy > sy {
                    sy = cy;
                }
            } else {
                if cx < sx {
                    sx = cx;
                }
                if cy < sy {
                    sy = cy;
                }
            }
            if size.xpixel > xpixel && size.ypixel > ypixel {
                xpixel = size.xpixel;
                ypixel = size.ypixel;
            }
            log_debug!(
                "{}: after {} ({}x{}), size is {}x{}",
                __func__,
                ClientName(loop_),
                cx,
                cy,
                sx,
                sy,
            );
        }
        if sx != u32::MAX && sy != u32::MAX {
            log_debug!("{}: calculated size {}x{}", __func__, sx, sy);
        } else {
            log_debug!("{}: no calculated size", __func__);
        }
    }

    // skip:
    // Do not allow any size to be larger than the per-client window size
    // if one exists.
    if let Some(win) = &win {
        for loop_ in all_client_ids() {
            // Look up per-window size if any. The checks have no effect, so the one that is
            // false for most clients goes first.
            let Some((flags, _)) = client_state(loop_) else {
                continue;
            };
            if !flags.intersects(client_flag::WINDOWSIZECHANGED) {
                continue;
            }
            let is_c = Some(loop_) == c;
            if !is_c && ignore_client_size(loop_) {
                continue;
            }
            if !is_c && skip_client(loop_, type_, current, s, w) {
                continue;
            }
            let Some((cx, cy)) = control_window_size(loop_, win.id) else {
                continue;
            };

            // Clamp the size.
            log_debug!(
                "{}: {} size for @{} is {}x{}",
                __func__,
                ClientName(loop_),
                win.id.0,
                cx,
                cy,
            );
            if cx != 0 && sx > cx {
                sx = cx;
            }
            if cy != 0 && sy > cy {
                sy = cy;
            }
        }
    }
    if sx != u32::MAX && sy != u32::MAX {
        log_debug!("{}: calculated size {}x{}", __func__, sx, sy);
    } else {
        log_debug!("{}: no calculated size", __func__);
    }

    let size = WindowSize {
        sx,
        sy,
        xpixel,
        ypixel,
    };

    // Return whether a suitable size was found.
    if type_ == window_size_option::WINDOW_SIZE_MANUAL {
        log_debug!("{}: type_ is manual", __func__);
        return (w.is_some(), size);
    }
    if type_ == window_size_option::WINDOW_SIZE_LARGEST {
        log_debug!("{}: type_ is largest", __func__);
        return (sx != 0 && sy != 0, size);
    }
    if type_ == window_size_option::WINDOW_SIZE_LATEST {
        log_debug!("{}: type_ is latest", __func__);
    } else {
        log_debug!("{}: type_ is smallest", __func__);
    }
    (sx != u32::MAX && sy != u32::MAX, size)
}

/// Is a client left out of the size of a new window, or of a window of a session? A client
/// counts if its session has the window; for a new window (no window), if its session is the
/// session of the new window.
pub fn default_window_size_skip_client(
    loop_: ClientId,
    _type: window_size_option,
    _current: bool,
    s: Option<SessionId>,
    w: Option<WindowId>,
) -> bool {
    let session = client_state(loop_).and_then(|(_, session)| session);
    match w {
        Some(w) => !session.is_some_and(|session| session_has_window(session, w)),
        None => session != s,
    }
}

/// The size of a new window, or of a window that resize-window sizes with the clients of a
/// session. `c` is the client that makes the window, if any.
pub fn default_window_size(
    c: Option<ClientId>,
    s: SessionId,
    w: Option<WindowId>,
    type_: Option<window_size_option>,
) -> WindowSize {
    let __func__ = "default_window_size";

    // Get type_ if not provided.
    let type_ = type_.unwrap_or_else(|| {
        window_size_option::try_from(options_global_w_number("window-size") as i32).unwrap()
    });

    let mut size = default_window_size_of_clients(type_, c, s, w);

    // Make sure the limits are enforced.
    size.sx = size.sx.clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
    size.sy = size.sy.clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
    log_debug!("{}: resulting size is {}x{}", __func__, size.sx, size.sy);
    size
}

/// The size of `default_window_size` before the limits: the size of the client, of the clients,
/// or the option default-size of the session.
fn default_window_size_of_clients(
    type_: window_size_option,
    c: Option<ClientId>,
    s: SessionId,
    w: Option<WindowId>,
) -> WindowSize {
    let __func__ = "default_window_size";

    // Latest clients can use the given client if suitable. If there is no
    // client and no window, use the default size as for manual type_.
    if type_ == window_size_option::WINDOW_SIZE_LATEST
        && let Some(c) = c
        && !ignore_client_size(c)
        && let Some(size) = client_size(c)
    {
        let size = WindowSize {
            sx: size.sx,
            sy: size.sy.wrapping_sub(size.lines),
            xpixel: size.xpixel,
            ypixel: size.ypixel,
        };
        log_debug!(
            "{}: using {}x{} from {}",
            __func__,
            size.sx,
            size.sy,
            ClientName(c)
        );
        return size;
    }

    // Ignore the given client if it is a control client - the creating
    // client should only affect the size if it is not a control client.
    let c = c.filter(|&c| {
        !client_state(c).is_some_and(|(flags, _)| flags.intersects(client_flag::CONTROL))
    });

    // Look for a client to base the size on. If none exists (or the type_
    // is manual), use the default-size option.
    let (found, mut size) =
        clients_calculate_size(type_, false, c, Some(s), w, default_window_size_skip_client);
    if !found {
        let value = with_state(|st| {
            st.sessions.with_any(s, |s| {
                s.options
                    .as_ref()
                    .map(|o| o.get().string("default-size").to_vec())
            })
        })
        .flatten()
        .unwrap_or_default();
        let scanned = CString::new(value)
            .ok()
            .and_then(|value| sscanf_size(&value));
        let [sx, sy] = scanned.unwrap_or([80, 24]);
        size.sx = sx;
        size.sy = sy;
        log_debug!(
            "{}: using {}x{} from default-size",
            __func__,
            size.sx,
            size.sy
        );
    }
    size
}

/// Is a client left out of the size of a window? With aggressive-resize (`current`), only the
/// clients that have the window as the current window of their session count; otherwise, the
/// clients whose session has the window.
pub fn recalculate_size_skip_client(
    loop_: ClientId,
    _type_: window_size_option,
    current: bool,
    _s: Option<SessionId>,
    w: Option<WindowId>,
) -> bool {
    // If the current flag is set, then skip any client where this window
    // is not the current window - this is used for aggressive-resize.
    // Otherwise skip any session that doesn't contain the window.
    let Some(session) = client_state(loop_).and_then(|(_, session)| session) else {
        return true;
    };
    let Some(curw) = session_curw(session) else {
        return true;
    };
    if current {
        return winlink_window(curw) != w;
    }

    !w.is_some_and(|w| session_has_window(session, w))
}

/// Work out the size of a window from its clients, and resize it now (`now`, or a manual
/// window) or at the next pass of the loop. A window with no pane is on the way to its end: it
/// is not resized.
pub fn recalculate_size(w: WindowId, now: bool) {
    let __func__ = "recalculate_size";

    // Do not attempt to resize windows which have no pane, they must be on
    // the way to destruction.
    let Some((no_pane, sx, sy, flags, new_sx, new_sy, options)) = with_state(|st| {
        st.windows.with_any(w, |win| {
            (
                win.active_id.is_none(),
                win.sx,
                win.sy,
                win.flags,
                win.new_sx,
                win.new_sy,
                win.options.as_ref().map(|o| {
                    (
                        o.get().number("window-size"),
                        o.get().number("aggressive-resize"),
                    )
                }),
            )
        })
    }) else {
        return;
    };
    if no_pane {
        return;
    }
    log_debug!("{}: @{} is {}x{}", __func__, w.0, sx, sy);
    let Some((type_, current)) = options else {
        return;
    };

    // type_ is manual, smallest, largest, latest. Current is the
    // aggressive-resize option (do not resize based on clients where the
    // window is not the current window).
    let type_ = window_size_option::try_from(type_ as i32).unwrap();
    let current = current != 0;

    // Look for a suitable client and get the new size.
    let (mut changed, size) = clients_calculate_size(
        type_,
        current,
        None,
        None,
        Some(w),
        recalculate_size_skip_client,
    );

    // Make sure the size has actually changed. If the window has already
    // got a resize scheduled, then use the new size; otherwise the old.
    if flags.intersects(window_flag::RESIZE) {
        if !now && changed && new_sx == size.sx && new_sy == size.sy {
            changed = false;
        }
    } else if !now && changed && sx == size.sx && sy == size.sy {
        changed = false;
    }

    // If the size hasn't changed, update the window offset but not the
    // size.
    if !changed {
        log_debug!("{}: @{} no size change", __func__, w.0);
        update_window_offset(w);
        return;
    }

    // If the now flag is set or if the window is sized manually, change
    // the size immediately. Otherwise set the flag and it will be done
    // later.
    log_debug!("{}: @{} new size {}x{}", __func__, w.0, size.sx, size.sy);
    if now || type_ == window_size_option::WINDOW_SIZE_MANUAL {
        resize_window(w, size.sx, size.sy, size.xpixel as i32, size.ypixel as i32);
    } else {
        with_state(|st| {
            st.windows.with_mut_any(w, |win| {
                win.new_sx = size.sx;
                win.new_sy = size.sy;
                win.new_xpixel = size.xpixel;
                win.new_ypixel = size.ypixel;

                win.flags |= window_flag::RESIZE;
            })
        });
        update_window_offset(w);
    }
}

/// Recalculate the sizes of all windows, with a resize at the next pass of the loop.
pub fn recalculate_sizes() {
    recalculate_sizes_now(false);
}

/// Recalculate the sizes of all windows, and resize them now if `now` is set.
pub fn recalculate_sizes_now(now: bool) {
    // Clear attached count and update saved status line information for
    // each session.
    for s in all_session_ids() {
        with_state(|st| {
            st.sessions.with_mut(s, |s| {
                s.attached = 0;
                status_update_cache_of(s);
            })
        });
    }

    // Increment attached count and check the status line size for each
    // client.
    for c in all_client_ids() {
        // The check reads the other clients: it runs before the scope of this client.
        let ignored = ignore_client_size(c);
        with_state(|st| {
            st.clients.with_mut(c, |cl| {
                let s = client_session_id(cl);
                if let Some(s) = s
                    && !cl.flags.intersects(CLIENT_UNATTACHEDFLAGS)
                {
                    st.sessions
                        .with_mut(s, |s| s.attached = s.attached.wrapping_add(1));
                }
                if ignored {
                    return;
                }
                // A client that counts has a session.
                let statuslines = s.and_then(|s| st.sessions.with(s, |s| s.statuslines));
                if statuslines.is_some_and(|lines| cl.tty.sy <= lines)
                    || cl.flags.intersects(client_flag::CONTROL)
                {
                    cl.flags |= client_flag::STATUSOFF;
                } else {
                    cl.flags &= !client_flag::STATUSOFF;
                }
            })
        });
    }

    // Walk each window and adjust the size.
    for w in all_window_ids() {
        recalculate_size(w, now);
    }
}
