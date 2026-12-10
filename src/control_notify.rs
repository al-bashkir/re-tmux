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
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

/// Should this client be sent events? A control client that is not leaving and has its control
/// state does. The answer is the session of the client, which is none for a client that has no
/// session: the outer `Option` is the answer, the inner one is the session.
fn control_client_session(id: ClientId) -> Option<Option<SessionId>> {
    with_state(|st| {
        st.clients.with(id, |c| {
            (c.flags.intersects(client_flag::CONTROL)
                && !c.flags.intersects(client_flag::EXIT)
                && !c.control_state.is_null())
            .then(|| client_session_id(c))
        })
    })
    .flatten()
}

/// The name of a client as text, or "(null)" for a client with no name. It is the text that a
/// `%s` of C gives for the name. The name of a client stays the same while the client lives, so
/// the walk of the clients reads it once.
fn control_client_name(id: ClientId) -> Vec<u8> {
    with_state(|st| {
        st.clients.with_any(id, |c| {
            if c.name.is_null() {
                b"(null)".to_vec()
            } else {
                // SAFETY: the name of a client is a C string that server_client.rs makes when it
                // makes the client and frees when it frees the client. The entry is in the table,
                // so the client is not freed, and nothing writes the name while this runs.
                unsafe { CStr::from_ptr(c.name.cast()) }.to_bytes().to_vec()
            }
        })
    })
    .unwrap_or_else(|| b"(null)".to_vec())
}

/// Write a notification line to a control client, or defer it while a command of the client is
/// running (adapter for control.rs, which writes through the client and its control state).
fn control_notify_client(id: ClientId, args: std::fmt::Arguments) {
    control_notify_client_bytes(id, args.to_string().as_bytes());
}

/// `control_notify_client` for a line of bytes (the line is not changed when it is not valid UTF-8).
fn control_notify_client_bytes(id: ClientId, line: &[u8]) {
    let Some(c) = with_state(|st| st.clients.find(id)) else {
        return;
    };
    // SAFETY: the table holds the client, and nothing frees it before this call ends. The control
    // state is a raw field that control.rs makes and frees; the write checks it for null.
    unsafe { control_notify_write_bytes(c.as_ptr(), line) };
}

/// Write a notification line to a control client.
macro_rules! notify {
    ($c:expr, $($arg:tt)*) => {
        control_notify_client($c, format_args!($($arg)*))
    };
}

/// Notify control clients that pane mode changed.
fn control_pane_mode_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(wp) = event_payload_get_pane(ep, "pane") else {
        return;
    };
    for c in all_client_ids() {
        if control_client_session(c).is_none() {
            continue;
        }
        notify!(c, "%pane-mode-changed %{}", wp.0);
    }
}

/// Write the layout of a window to a control client: the line `%layout-change` with the format
/// values of the window in the winlink (adapter for format.rs and control.rs, which take pointers).
fn control_write_layout(c: ClientId, s: SessionId, wl: WinlinkId) {
    let template = c!(
        "%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}"
    );

    let Some(c) = with_state(|st| st.clients.find(c)) else {
        return;
    };
    let s = NonNull::new(session_ptr_any(s));
    let wl = NonNull::new(winlink_ptr(wl));
    // SAFETY: the table holds the client, the session and the winlink (the pointers are of live
    // or closed entries, and nothing frees them before this call ends). The format tree is made,
    // used and freed here.
    unsafe {
        let ft = format_create(c.as_ptr(), null_mut(), FORMAT_NONE, format_flags::empty());
        format_defaults(ft, c.as_ptr(), s, wl, None);
        let cp = format_expand(ft, template);
        format_free(ft);

        control_notify_write_(c.as_ptr(), format_args!("{}", _s(cp)));
        free_(cp);
    }
}

/// Notify control clients that window layout changed.
fn control_window_layout_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(w) = event_payload_get_window(ep, "window") else {
        return;
    };

    // When the last pane in a window is closed it won't have a layout root and we don't need to
    // inform the client about the layout change because the whole window will go away soon.
    let gone = with_state(|st| {
        st.windows
            .with_any(w, |w| w.winlinks.is_empty() || w.layout.root().is_none())
    });
    if gone != Some(false) {
        return;
    }

    for c in all_client_ids() {
        let Some(Some(s)) = control_client_session(c) else {
            continue;
        };
        let Some(wl) = session_winlink_for_window(s, w) else {
            continue;
        };
        control_write_layout(c, s, wl);
    }
}

/// Notify control clients that window pane changed.
fn control_window_pane_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(w) = event_payload_get_window(ep, "window") else {
        return;
    };
    let Some(Some(active)) = with_state(|st| st.windows.with_any(w, |w| w.active_id)) else {
        return;
    };
    for c in all_client_ids() {
        if control_client_session(c).is_none() {
            continue;
        }

        notify!(c, "%window-pane-changed @{} %{}", w.0, active.0);
    }
}

/// Notify control clients about a window: with the first message if it is in the session of the
/// client and with the second if it is not.
fn control_window_cb(ep: &event_payload, linked: &str, unlinked: &str) {
    let Some(w) = event_payload_get_window(ep, "window") else {
        return;
    };
    for c in all_client_ids() {
        let Some(Some(cs)) = control_client_session(c) else {
            continue;
        };

        if session_winlink_for_window(cs, w).is_some() {
            notify!(c, "%{} @{}", linked, w.0);
        } else {
            notify!(c, "%{} @{}", unlinked, w.0);
        }
    }
}

/// Notify control clients that a window was unlinked.
fn control_window_unlinked_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    control_window_cb(ep, "window-close", "unlinked-window-close");
}

/// Notify control clients that a window was linked.
fn control_window_linked_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    control_window_cb(ep, "window-add", "unlinked-window-add");
}

/// Notify control clients that a window was renamed.
fn control_window_renamed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(w) = event_payload_get_window(ep, "window") else {
        return;
    };
    let Some(name) = with_state(|st| st.windows.with_any(w, |w| w.name_bytes().to_vec())) else {
        return;
    };
    for c in all_client_ids() {
        let Some(Some(cs)) = control_client_session(c) else {
            continue;
        };

        if session_winlink_for_window(cs, w).is_some() {
            notify!(c, "%window-renamed @{} {}", w.0, _b(&name));
        } else {
            notify!(c, "%unlinked-window-renamed @{} {}", w.0, _b(&name));
        }
    }
}

/// Notify control clients that a client changed session.
fn control_client_session_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(cc) = event_payload_get_client(ep, "client") else {
        return;
    };
    let Some(Some(s)) = with_state(|st| st.clients.with_any(cc, client_session_id)) else {
        return;
    };
    let Some(sname) = with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())) else {
        return;
    };
    let cname = control_client_name(cc);

    for c in all_client_ids() {
        let Some(Some(_)) = control_client_session(c) else {
            continue;
        };

        if cc == c {
            notify!(c, "%session-changed ${} {}", s.0, sname);
        } else {
            notify!(
                c,
                "%client-session-changed {} ${} {}",
                _b(&cname),
                s.0,
                sname,
            );
        }
    }
}

/// Notify control clients that a client detached.
fn control_client_detached_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(cc) = event_payload_get_client(ep, "client") else {
        return;
    };
    let cname = control_client_name(cc);
    for c in all_client_ids() {
        if control_client_session(c).is_some() {
            notify!(c, "%client-detached {}", _b(&cname));
        }
    }
}

/// Notify control clients that a session was renamed.
fn control_session_renamed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(s) = event_payload_get_session(ep, "session") else {
        return;
    };
    let Some(sname) = with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())) else {
        return;
    };
    for c in all_client_ids() {
        if control_client_session(c).is_none() {
            continue;
        }

        notify!(c, "%session-renamed ${} {}", s.0, sname);
    }
}

/// Notify control clients that sessions changed.
fn control_sessions_changed_cb(_name: &str, _ep: &event_payload, _sink_data: *mut c_void) {
    for c in all_client_ids() {
        if control_client_session(c).is_none() {
            continue;
        }

        notify!(c, "%sessions-changed");
    }
}

/// Notify control clients that the current window changed.
fn control_session_window_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    // A deferred session-window-changed notification can fire after the session has been
    // destroyed (which sets curw to NULL) but is kept alive by the notification's reference.
    // Skip the notification.
    let Some(s) = event_payload_get_session(ep, "session") else {
        return;
    };
    let Some(Some(curw)) = with_state(|st| st.sessions.with_any(s, |s| s.curw_id)) else {
        return;
    };
    let Some(w) = winlink_window(curw) else {
        return;
    };

    for c in all_client_ids() {
        if control_client_session(c).is_none() {
            continue;
        }

        notify!(c, "%session-window-changed ${} @{}", s.0, w.0);
    }
}

/// Notify control clients that a paste buffer changed or was deleted: the message has the name of
/// the event.
fn control_paste_buffer_cb(name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    let Some(pbname) = event_payload_get_string(ep, "paste_buffer") else {
        return;
    };
    let line = [b"%", name.as_bytes(), b" ", pbname.to_bytes()].concat();
    for c in all_client_ids() {
        if control_client_session(c).is_none() {
            continue;
        }

        control_notify_client_bytes(c, &line);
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
        events_add_sink(name, cb, null_mut());
    }
}
