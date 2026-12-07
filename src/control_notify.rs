// Copyright (c) 2012 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2012 George Nachman <tmux@georgester.com>
// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::*;

/// Should this client be sent events?
macro_rules! CONTROL_SHOULD_NOTIFY_CLIENT {
    ($c:expr) => {
        !$c.is_null()
            && (*$c).flags.intersects(client_flag::CONTROL)
            && !(*$c).flags.intersects(client_flag::EXIT)
            && !(*$c).control_state.is_null()
    };
}

/// Notify control clients that pane mode changed.
unsafe fn control_pane_mode_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        let Some(wp) = event_payload_get_pane_ptr(ep, "pane") else {
            return;
        };
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                continue;
            }
            control_notify_write!(c, "%pane-mode-changed %{}", (*wp.as_ptr()).id);
        }
    }
}

/// Notify control clients that window layout changed.
unsafe fn control_window_layout_changed_cb(
    _name: &str,
    ep: &event_payload,
    _sink_data: *mut c_void,
) {
    let template = c!(
        "%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}"
    );

    unsafe {
        let Some(w) = event_payload_get_window_ptr(ep, "window") else {
            return;
        };
        let w = w.as_ptr();

        // When the last pane in a window is closed it won't have a layout root and we don't need
        // to inform the client about the layout change because the whole window will go away soon.
        if (*w).winlinks.is_empty() || (*w).layout.root().is_none() {
            return;
        }

        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) || (*c).session.is_null() {
                continue;
            }
            let s = (*c).session;
            let wl = winlink_find_by_window_id(&raw mut (*s).windows, (*w).id);
            if wl.is_null() {
                continue;
            }

            let ft = format_create(c, null_mut(), FORMAT_NONE, format_flags::empty());
            format_defaults(ft, c, NonNull::new(s), NonNull::new(wl), None);
            let cp = format_expand(ft, template);
            format_free(ft);

            control_notify_write!(c, "{}", _s(cp));
            free_(cp);
        }
    }
}

/// Notify control clients that window pane changed.
unsafe fn control_window_pane_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        let Some(w) = event_payload_get_window_ptr(ep, "window") else {
            return;
        };
        let w = w.as_ptr();
        if (*w).active.is_null() {
            return;
        }
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                continue;
            }

            control_notify_write!(
                c,
                "%window-pane-changed @{} %{}",
                (*w).id,
                (*(*w).active).id
            );
        }
    }
}

/// Notify control clients about a window: with the first message if it is in the session of the
/// client and with the second if it is not.
unsafe fn control_window_cb(ep: &event_payload, linked: &str, unlinked: &str) {
    unsafe {
        let Some(w) = event_payload_get_window_ptr(ep, "window") else {
            return;
        };
        let w = w.as_ptr();
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) || (*c).session.is_null() {
                continue;
            }
            let cs = (*c).session;

            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_write!(c, "%{} @{}", linked, (*w).id);
            } else {
                control_notify_write!(c, "%{} @{}", unlinked, (*w).id);
            }
        }
    }
}

/// Notify control clients that a window was unlinked.
unsafe fn control_window_unlinked_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe { control_window_cb(ep, "window-close", "unlinked-window-close") };
}

/// Notify control clients that a window was linked.
unsafe fn control_window_linked_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe { control_window_cb(ep, "window-add", "unlinked-window-add") };
}

/// Notify control clients that a window was renamed.
unsafe fn control_window_renamed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        let Some(w) = event_payload_get_window_ptr(ep, "window") else {
            return;
        };
        let w = w.as_ptr();
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) || (*c).session.is_null() {
                continue;
            }
            let cs = (*c).session;

            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_write!(c, "%window-renamed @{} {}", (*w).id, _s((*w).name_ptr()));
            } else {
                control_notify_write!(
                    c,
                    "%unlinked-window-renamed @{} {}",
                    (*w).id,
                    _s((*w).name_ptr())
                );
            }
        }
    }
}

/// Notify control clients that a client changed session.
unsafe fn control_client_session_changed_cb(
    _name: &str,
    ep: &event_payload,
    _sink_data: *mut c_void,
) {
    unsafe {
        let Some(cc) = event_payload_get_client_ptr(ep, "client") else {
            return;
        };
        let cc = cc.as_ptr();
        if (*cc).session.is_null() {
            return;
        }
        let s = (*cc).session;

        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) || (*c).session.is_null() {
                continue;
            }

            if cc == c {
                control_notify_write!(c, "%session-changed ${} {}", (*s).id, (*s).name);
            } else {
                control_notify_write!(
                    c,
                    "%client-session-changed {} ${} {}",
                    _s((*cc).name),
                    (*s).id,
                    (*s).name,
                );
            }
        }
    }
}

/// Notify control clients that a client detached.
unsafe fn control_client_detached_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        let Some(cc) = event_payload_get_client_ptr(ep, "client") else {
            return;
        };
        for c in all_clients().map(NonNull::as_ptr) {
            if CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                control_notify_write!(c, "%client-detached {}", _s((*cc.as_ptr()).name));
            }
        }
    }
}

/// Notify control clients that a session was renamed.
unsafe fn control_session_renamed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        let Some(s) = event_payload_get_session_ptr(ep, "session") else {
            return;
        };
        let s = s.as_ptr();
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                continue;
            }

            control_notify_write!(c, "%session-renamed ${} {}", (*s).id, (*s).name);
        }
    }
}

/// Notify control clients that sessions changed.
unsafe fn control_sessions_changed_cb(_name: &str, _ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                continue;
            }

            control_notify_write!(c, "%sessions-changed");
        }
    }
}

/// Notify control clients that the current window changed.
unsafe fn control_session_window_changed_cb(
    _name: &str,
    ep: &event_payload,
    _sink_data: *mut c_void,
) {
    unsafe {
        // A deferred session-window-changed notification can fire after the session has been
        // destroyed (which sets curw to NULL) but is kept alive by the notification's reference.
        // Skip the notification.
        let Some(s) = event_payload_get_session_ptr(ep, "session") else {
            return;
        };
        let s = s.as_ptr();
        if (*s).curw.is_null() {
            return;
        }

        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                continue;
            }

            control_notify_write!(
                c,
                "%session-window-changed ${} @{}",
                (*s).id,
                (*(*(*s).curw).window).id
            );
        }
    }
}

/// Notify control clients that a paste buffer changed or was deleted: the message has the name of
/// the event.
unsafe fn control_paste_buffer_cb(name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        let Some(pbname) = event_payload_get_string(ep, "paste_buffer") else {
            return;
        };
        for c in all_clients().map(NonNull::as_ptr) {
            if !CONTROL_SHOULD_NOTIFY_CLIENT!(c) {
                continue;
            }

            control_notify_write!(c, "%{} {}", name, pbname.to_string_lossy());
        }
    }
}

/// Build control event sinks.
pub fn control_build_events() {
    // Control event sink callbacks.
    const EVENTS: [(&str, events_cb); 14] = [
        ("pane-mode-changed", control_pane_mode_changed_cb),
        ("window-layout-changed", control_window_layout_changed_cb),
        ("window-pane-changed", control_window_pane_changed_cb),
        ("window-unlinked", control_window_unlinked_cb),
        ("window-linked", control_window_linked_cb),
        ("window-renamed", control_window_renamed_cb),
        ("client-session-changed", control_client_session_changed_cb),
        ("client-detached", control_client_detached_cb),
        ("session-renamed", control_session_renamed_cb),
        ("session-created", control_sessions_changed_cb),
        ("session-closed", control_sessions_changed_cb),
        ("session-window-changed", control_session_window_changed_cb),
        ("paste-buffer-changed", control_paste_buffer_cb),
        ("paste-buffer-deleted", control_paste_buffer_cb),
    ];

    for (name, cb) in EVENTS {
        // SAFETY: the callbacks do not read their data, which is null.
        unsafe { events_add_sink(name, cb, null_mut()) };
    }
}
