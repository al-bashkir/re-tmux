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

use crate::libc::{sscanf_pane, sscanf_size, sscanf_size_comma, sscanf_window, sscanf_window_size};
use crate::*;

pub static CMD_REFRESH_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "refresh-client",
    alias: Some("refresh"),

    args: args_parse::new("A:B:cC:Df:r:F:lLqRSt:U", 0, 1, None),
    usage: "[-cDlLqRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]",

    flags: cmd_flag::CMD_AFTERHOOK.union(cmd_flag::CMD_CLIENT_TFLAG),
    exec: CmdExec::Safe(cmd_refresh_client_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_refresh_client_update_subscription(tc: ClientId, value: &CStr) {
    let Some((name, type_, id, format)) = monitor_parse_bytes(value.to_bytes()) else {
        control_remove_sub(tc, value);
        return;
    };
    // A name or a format has no NUL: it came from a C string.
    let (Ok(name), Ok(format)) = (CString::new(name), CString::new(format)) else {
        return;
    };
    control_add_sub(tc, &name, type_, id, &format);
}

/// The name of a client as text for the log.
fn client_name_lossy(tc: ClientId) -> String {
    String::from_utf8_lossy(&client_name_bytes(tc)).into_owned()
}

fn cmd_refresh_client_control_client_size(
    args: &args,
    item: CmdqItemId,
    tc: ClientId,
) -> cmd_retval {
    let __func__ = "cmd_refresh_client_control_client_size";
    let size = args
        .flag_values(b'C')
        .last()
        .and_then(args_value::as_c_str)
        .unwrap_or_default();

    if let Some([w, x, y]) = sscanf_window_size(size) {
        if !(WINDOW_MINIMUM..=WINDOW_MAXIMUM).contains(&x)
            || !(WINDOW_MINIMUM..=WINDOW_MAXIMUM).contains(&y)
        {
            cmdq_error_id!(item, "size too small or too big");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        log_debug!(
            "{}: client {} window @{}: size {}x{}",
            __func__,
            client_name_lossy(tc),
            w,
            x,
            y
        );
        control_set_window_size(tc, w, x, y);
        server_set_client_flags(tc, client_flag::WINDOWSIZECHANGED);
        recalculate_sizes_now(true);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if let Some(w) = sscanf_window(size) {
        log_debug!(
            "{}: client {} window @{}: no size",
            __func__,
            client_name_lossy(tc),
            w
        );
        control_clear_window_size(tc, w);
        recalculate_sizes_now(true);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let Some([x, y]) = sscanf_size_comma(size).or_else(|| sscanf_size(size)) else {
        cmdq_error_id!(item, "bad size argument");
        return cmd_retval::CMD_RETURN_ERROR;
    };
    if !(WINDOW_MINIMUM..=WINDOW_MAXIMUM).contains(&x)
        || !(WINDOW_MINIMUM..=WINDOW_MAXIMUM).contains(&y)
    {
        cmdq_error_id!(item, "size too small or too big");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    tty_set_size_id(tc, x, y, 0, 0);
    server_set_client_flags(tc, client_flag::SIZECHANGED);
    recalculate_sizes_now(true);
    cmd_retval::CMD_RETURN_NORMAL
}

/// The live pane and the text after the colon in a value of the form `%N:text` (a pane is the
/// number after the percent sign), or none.
fn cmd_refresh_client_pane_value(value: &[u8]) -> Option<(PaneId, &[u8])> {
    if value.first() != Some(&b'%') {
        return None;
    }
    let colon = value.iter().position(|&b| b == b':')?;
    let pane = CString::new(&value[..colon]).ok()?;
    let wp = PaneId(sscanf_pane(&pane)?);
    pane_exists(wp).then_some(())?;
    Some((wp, &value[colon + 1..]))
}

fn cmd_refresh_client_update_offset(tc: ClientId, value: &[u8]) {
    let Some((wp, state)) = cmd_refresh_client_pane_value(value) else {
        return;
    };
    match state {
        b"on" => control_set_pane_state(tc, wp, ControlPaneState::On),
        b"off" => control_set_pane_state(tc, wp, ControlPaneState::Off),
        b"continue" => control_set_pane_state(tc, wp, ControlPaneState::Continue),
        b"pause" => control_set_pane_state(tc, wp, ControlPaneState::Pause),
        _ => (),
    }
}

fn cmd_refresh_report(tc: ClientId, value: &[u8]) {
    let Some((wp, report)) = cmd_refresh_client_pane_value(value) else {
        return;
    };
    let Some((mut fg, mut bg)) =
        with_state(|st| st.panes.with(wp, |wp| (wp.control_fg, wp.control_bg)))
    else {
        return;
    };
    if tty_keys_colours_id(tc, report, &mut fg, &mut bg) == 0 {
        with_state(|st| {
            st.panes.with_mut(wp, |wp| {
                if bg != wp.control_bg {
                    wp.flags |= window_pane_flags::PANE_THEMECHANGED;
                }
                wp.control_fg = fg;
                wp.control_bg = bg;
            })
        });
    }
}

/// The current window of the session of a client and its size, or none for a client that has no
/// session (C reads through the null pointer: a client with no session is not found as a target).
fn cmd_refresh_client_window(tc: ClientId) -> Option<(WindowId, u32, u32)> {
    with_state(|st| {
        let s = st.clients.with_any(tc, client_session_id).flatten()?;
        let wl = st.sessions.with_any(s, |s| s.curw_id).flatten()?;
        let w = st
            .winlinks
            .with(wl, |wl| wl.window_ref.as_ref().map(Held::id))
            .flatten()?;
        let (sx, sy) = st.windows.with(w, |w| (w.sx, w.sy))?;
        Some((w, sx, sy))
    })
}

fn cmd_refresh_client_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let is_control = || {
        client_flags_and_session(tc)
            .is_some_and(|(flags, _)| flags.intersects(client_flag::CONTROL))
    };

    'not_control_client: {
        if args.has(b'c') || args.has(b'L') || args.has(b'R') || args.has(b'U') || args.has(b'D') {
            let adjust = if args.count() == 0 {
                1
            } else {
                let text = args.string(0).map_or(&[][..], CStr::to_bytes);
                match std::str::from_utf8(text)
                    .map_err(|_| c"invalid")
                    .and_then(|text| strtonum_(text, 1, i32::MAX))
                {
                    Ok(n) => n as u32,
                    Err(errstr) => {
                        cmdq_error_id!(item, "adjustment {}", errstr.to_string_lossy());
                        return cmd_retval::CMD_RETURN_ERROR;
                    }
                }
            };

            if args.has(b'c') {
                with_state(|st| st.clients.with_mut(tc, |c| c.pan_window = None));
            } else {
                let Some((w, wsx, wsy)) = cmd_refresh_client_window(tc) else {
                    return cmd_retval::CMD_RETURN_NORMAL;
                };
                with_state(|st| {
                    st.clients.with_mut(tc, |c| {
                        if c.pan_window != Some(w) {
                            c.pan_window = Some(w);
                            c.pan_ox = c.tty.oox;
                            c.pan_oy = c.tty.ooy;
                        }
                        if args.has(b'L') {
                            c.pan_ox = c.pan_ox.saturating_sub(adjust);
                        } else if args.has(b'R') {
                            c.pan_ox = c.pan_ox.wrapping_add(adjust);
                            if c.pan_ox > wsx.wrapping_sub(c.tty.osx) {
                                c.pan_ox = wsx.wrapping_sub(c.tty.osx);
                            }
                        } else if args.has(b'U') {
                            c.pan_oy = c.pan_oy.saturating_sub(adjust);
                        } else if args.has(b'D') {
                            c.pan_oy = c.pan_oy.wrapping_add(adjust);
                            if c.pan_oy > wsy.wrapping_sub(c.tty.osy) {
                                c.pan_oy = wsy.wrapping_sub(c.tty.osy);
                            }
                        }
                    })
                });
            }
            tty_update_client_offset(tc);
            server_redraw_client_id(tc);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args.has(b'l') {
            tty_clipboard_query_id(tc);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args.has(b'q') {
            // The query calls no server code.
            with_state(|st| st.clients.with_mut_any(tc, tty_size_query));
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if let Some(flags) = args.flag_values(b'F').last().and_then(args_value::as_c_str) {
            server_client_set_flags_id(tc, flags);
        } // -F is an alias for -f
        if let Some(flags) = args.flag_values(b'f').last().and_then(args_value::as_c_str) {
            server_client_set_flags_id(tc, flags);
        }
        if let Some(report) = args.flag_values(b'r').last().and_then(args_value::as_bytes) {
            cmd_refresh_report(tc, report);
        }

        if args.has(b'A') {
            if !is_control() {
                break 'not_control_client;
            }
            for av in args.flag_values(b'A') {
                if let Some(value) = av.as_bytes() {
                    cmd_refresh_client_update_offset(tc, value);
                }
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if args.has(b'B') {
            if !is_control() {
                break 'not_control_client;
            }
            for av in args.flag_values(b'B') {
                if let Some(value) = av.as_c_str() {
                    cmd_refresh_client_update_subscription(tc, value);
                }
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if args.has(b'C') {
            if !is_control() {
                break 'not_control_client;
            }
            return cmd_refresh_client_control_client_size(args, item, tc);
        }

        if args.has(b'S') {
            server_set_client_flags(tc, client_flag::STATUSFORCE);
            server_status_client_id(tc);
        } else {
            server_set_client_flags(tc, client_flag::STATUSFORCE);
            server_redraw_client_id(tc);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    // not_control_client:
    cmdq_error_id!(item, "not a control client");
    cmd_retval::CMD_RETURN_ERROR
}
