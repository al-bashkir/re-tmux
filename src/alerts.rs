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
#![forbid(unsafe_code)]

use crate::*;

/// Alert option values
#[repr(i32)]
#[derive(Copy, Clone, num_enum::TryFromPrimitive)]
pub(crate) enum alert_option {
    ALERT_NONE,
    ALERT_ANY,
    ALERT_CURRENT,
    ALERT_OTHER,
}

/// The timer of the option `monitor-silence` (`arg` has the ID of the window in the bits, see
/// `id_bits`). A window that is gone does nothing.
extern "C-unwind" fn alerts_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: WindowId = id_from_bits(arg);
    if !window_exists(id) {
        return;
    }
    log_debug!("@{} alerts timer expired", id.0);
    alerts_queue_id(id, window_flag::SILENCE);
}

/// The check of the queued windows. It does what the C loop `TAILQ_FOREACH_SAFE` does: the window
/// at the front is checked while it is still in the queue, and it leaves the queue after the
/// check. The loop goes on only if the queue had a next window before the check. A window that
/// the check queues after the last one waits for the next `alerts_queue` that starts the check.
extern "C-unwind" fn alerts_callback(_fd: c_int, _events: c_short, _arg: *mut c_void) {
    loop {
        let front = with_state(|st| {
            let queue = st.alerts.borrow();
            queue.front().map(|w| (w.id(), queue.len() > 1))
        });
        let Some((w, more)) = front else {
            break;
        };

        let alerts = alerts_check_all(w);
        log_debug!("@{} alerts check, alerts {:#x}", w.0, alerts);

        with_state(|st| st.windows.with_mut_any(w, |win| win.alerts_queued = 0));
        let held = with_state(|st| st.alerts.borrow_mut().pop_front());
        with_state(|st| {
            st.windows
                .with_mut_any(w, |win| win.flags &= !WINDOW_ALERTFLAGS)
        });
        // The queue gives its reference back here, as C does: the last reference destroys the
        // window.
        drop(held);

        if !more {
            break;
        }
    }
    with_state(|st| st.alerts_fired.set(false));
}

/// A number option of a session, or none if the session or its options are gone.
fn session_number_option(s: SessionId, name: &str) -> Option<i64> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.options.as_deref().map(|o| o.number(name)))
    })
    .flatten()
}

/// The session of a winlink.
pub fn winlink_session(wl: WinlinkId) -> Option<SessionId> {
    with_state(|st| st.winlinks.with(wl, |x| x.session_id)).flatten()
}

/// True if the winlink is the current winlink of its session.
fn winlink_is_current(wl: WinlinkId, s: SessionId) -> bool {
    with_state(|st| st.sessions.with_any(s, |s| s.curw_id)).flatten() == Some(wl)
}

/// True if the action option of the session (`bell-action` and the like) applies to the winlink.
fn alerts_action_applies(wl: WinlinkId, s: SessionId, name: &str) -> bool {
    let action = session_number_option(s, name)
        .and_then(|n| i32::try_from(n).ok())
        .map(alert_option::try_from);
    match action {
        Some(Ok(alert_option::ALERT_ANY)) => true,
        Some(Ok(alert_option::ALERT_CURRENT)) => winlink_is_current(wl, s),
        Some(Ok(alert_option::ALERT_OTHER)) => !winlink_is_current(wl, s),
        _ => false,
    }
}

/// What differs between the bell, the activity and the silence alert.
struct AlertKind {
    /// The flag of the window.
    window: window_flag,
    /// The option of the window that turns the alert on.
    monitor: &'static str,
    /// The flag of the winlink.
    winlink: winlink_flags,
    /// True if a winlink that has the flag is left out. A bell is allowed again for a winlink that
    /// has one.
    skip_flagged: bool,
    /// The option of the session that says which winlinks get the hook and the message.
    action: &'static str,
    /// The name of the hook.
    hook: &'static str,
    /// The text of the message ("Bell in window 3") and the option that says how to show it.
    message: &'static str,
    visual: &'static str,
}

const ALERT_BELL: AlertKind = AlertKind {
    window: window_flag::BELL,
    monitor: "monitor-bell",
    winlink: winlink_flags::WINLINK_BELL,
    skip_flagged: false,
    action: "bell-action",
    hook: "alert-bell",
    message: "Bell",
    visual: "visual-bell",
};

const ALERT_ACTIVITY: AlertKind = AlertKind {
    window: window_flag::ACTIVITY,
    monitor: "monitor-activity",
    winlink: winlink_flags::WINLINK_ACTIVITY,
    skip_flagged: true,
    action: "activity-action",
    hook: "alert-activity",
    message: "Activity",
    visual: "visual-activity",
};

const ALERT_SILENCE: AlertKind = AlertKind {
    window: window_flag::SILENCE,
    monitor: "monitor-silence",
    winlink: winlink_flags::WINLINK_SILENCE,
    skip_flagged: true,
    action: "silence-action",
    hook: "alert-silence",
    message: "Silence",
    visual: "visual-silence",
};

fn alerts_check_all(w: WindowId) -> window_flag {
    alerts_check(w, &ALERT_BELL)
        | alerts_check(w, &ALERT_ACTIVITY)
        | alerts_check(w, &ALERT_SILENCE)
}

/// Check the alerts of all windows of a session.
pub(crate) fn alerts_check_session(s: SessionId) {
    for wl in session_winlink_ids(s) {
        if let Some(w) = winlink_window(wl) {
            alerts_check_all(w);
        }
    }
}

/// True if one of the alerts in `flags` is turned on by an option of the window.
fn alerts_enabled(win: &window, flags: window_flag) -> bool {
    let Some(oo) = win.options.as_deref() else {
        return false;
    };
    (flags.intersects(window_flag::BELL) && oo.number("monitor-bell") != 0)
        || (flags.intersects(window_flag::ACTIVITY) && oo.number("monitor-activity") != 0)
        || (flags.intersects(window_flag::SILENCE) && oo.number("monitor-silence") != 0)
}

/// Start the silence timer of a live window again.
pub(crate) fn alerts_reset_id(w: WindowId) {
    let secs = with_state(|st| st.windows.with_mut(w, alerts_reset));
    if let Some(secs) = secs {
        log_debug!("@{} alerts timer reset {}", w.0, secs);
    }
}

/// Clear the silence flag of a window and start its silence timer again. Gives the seconds of
/// the option `monitor-silence` (0 if the timer is off).
fn alerts_reset(win: &mut window) -> i64 {
    if !win.alerts_timer.initialized() {
        win.alerts_timer
            .set(alerts_timer, id_bits(WindowId(win.id)));
    }

    win.flags &= !window_flag::SILENCE;
    win.alerts_timer.del();

    let tv = timeval {
        tv_sec: win
            .options
            .as_ref()
            .map_or(0, |o| o.number("monitor-silence")),
        tv_usec: 0,
    };

    if tv.tv_sec != 0 {
        win.alerts_timer.add(Some(&tv));
    }
    tv.tv_sec
}

/// Set alert flags on a window, and queue the window for the check if an option turns one of them
/// on. The check runs when the loop is idle.
pub(crate) fn alerts_queue_id(w: WindowId, flags: window_flag) {
    // One scope for the timer, the flags and the queue mark: no server code runs in it.
    let step = with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let secs = alerts_reset(win);
            let added = (win.flags & flags) != flags;
            if added {
                win.flags |= flags;
            }
            let enabled = alerts_enabled(win, flags);
            let queue = enabled && win.alerts_queued == 0;
            if queue {
                win.alerts_queued = 1;
            }
            (secs, added, enabled, queue)
        })
    });
    let Some((secs, added, enabled, queue)) = step else {
        return;
    };
    log_debug!("@{} alerts timer reset {}", w.0, secs);
    if added {
        log_debug!("@{} alerts flags added {:#x}", w.0, flags);
    }

    if enabled {
        if queue {
            // The queue holds a reference to the window until the check removes it.
            let held = Held::with_drop_from(w, "alerts_queue", "alerts_callback");
            with_state(|st| st.alerts.borrow_mut().push_back(held));
        }

        if !with_state(|st| st.alerts_fired.get()) {
            log_debug!("alerts check queued (by @{})", w.0);
            // The argument is not read: the check goes through the queue.
            event_once_id(alerts_callback, w);
            with_state(|st| st.alerts_fired.set(true));
        }
    }
}

/// Check the alert of one kind of a window: set the flag of each winlink that shows the window
/// (unless the winlink is the current one of an attached session), fire the hook, and show the
/// message once for each session. Gives the flag of the window if the alert is on, else empty.
fn alerts_check(w: WindowId, kind: &AlertKind) -> window_flag {
    let on = with_state(|st| {
        st.windows.with_any(w, |win| {
            win.flags.intersects(kind.window)
                && win
                    .options
                    .as_ref()
                    .is_some_and(|o| o.number(kind.monitor) != 0)
        })
    });
    if on != Some(true) {
        return window_flag::empty();
    }

    for wl in window_winlink_ids(w) {
        if let Some(s) = winlink_session(wl) {
            with_state(|st| st.sessions.with_mut_any(s, |s| s.flags &= !SESSION_ALERTED));
        }
    }

    for wl in window_winlink_ids(w) {
        if kind.skip_flagged && winlink_flags_of(wl).intersects(kind.winlink) {
            continue;
        }
        let Some(s) = winlink_session(wl) else {
            continue;
        };
        let Some(attached) = with_state(|st| st.sessions.with_any(s, |s| s.attached)) else {
            continue;
        };
        if !winlink_is_current(wl, s) || attached == 0 {
            winlink_update_flags(wl, |f| *f |= kind.winlink);
            server_status_session_id(s);
        }
        if !alerts_action_applies(wl, s, kind.action) {
            continue;
        }
        events_fire_winlink_id(kind.hook, wl);

        let shown = with_state(|st| {
            st.sessions.with_mut_any(s, |s| {
                let shown = s.flags & SESSION_ALERTED != 0;
                s.flags |= SESSION_ALERTED;
                shown
            })
        });
        if shown != Some(false) {
            continue;
        }

        alerts_set_message(wl, kind.message, kind.visual);
    }
    kind.window
}

/// Show an alert to the clients of the session of a winlink: the bell of the terminal, and the
/// message in the status line, as the option `visual-bell` (or the like) says. Control clients get
/// nothing.
fn alerts_set_message(wl: WinlinkId, type_: &str, option: &str) {
    let Some((s, idx)) = with_state(|st| {
        st.winlinks
            .with(wl, |x| x.session_id.map(|s| (s, x.idx)))
            .flatten()
    }) else {
        return;
    };
    let visual = session_number_option(s, option)
        .and_then(|n| i32::try_from(n).ok())
        .map(visual_option::try_from);

    for id in all_client_ids() {
        let shown = with_state(|st| {
            st.clients.with(id, |c| {
                client_session_id(c) == Some(s) && !c.flags.intersects(client_flag::CONTROL)
            })
        });
        if shown != Some(true) {
            continue;
        }
        if matches!(
            visual,
            Some(Ok(visual_option::VISUAL_OFF)) | Some(Ok(visual_option::VISUAL_BOTH))
        ) {
            with_state(|st| {
                st.clients
                    .with_mut_any(id, |c| tty_putcode(&mut c.tty, tty_code_code::TTYC_BEL))
            });
        }
        if matches!(visual, Some(Ok(visual_option::VISUAL_OFF))) {
            continue;
        }
        let text = if winlink_is_current(wl, s) {
            format!("{type_} in current window")
        } else {
            format!("{type_} in window {idx}")
        };
        status_message_set_id(Some(id), -1, 1, false, false, text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window with no options, no panes and no layout cell.
    fn bare_window(id: u32) -> Box<window> {
        let zero_time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        Box::new(window {
            id,
            latest: None,
            name: CString::default(),
            name_event: Timer::new(),
            name_time: zero_time,
            alerts_timer: Timer::new(),
            offset_timer: Timer::new(),
            activity_time: zero_time,
            creation_time: zero_time,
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
            sx: 80,
            sy: 24,
            manual_sx: 80,
            manual_sy: 24,
            xpixel: 0,
            ypixel: 0,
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
            options: None,
            winlinks: Vec::new(),
        })
    }

    /// The state goes when the thread ends. The queue must not drop its references then: a drop
    /// would ask a table that is gone, and stop the process.
    #[test]
    fn queue_is_forgotten_when_the_state_goes() {
        crate::sys::spawn_thread(None, || {
            with_state(|st| st.windows.insert(WindowId(7), bare_window(7), 0));
            let held = Held::new(WindowId(7), "test");
            with_state(|st| st.alerts.borrow_mut().push_back(held));
        })
        .expect("failed to spawn thread")
        .join()
        .unwrap();
    }
}
