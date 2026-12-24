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

use super::*;

pub static CMD_COPY_MODE_ENTRY: cmd_entry = cmd_entry {
    name: "copy-mode",
    alias: None,

    args: args_parse::new("dekHMqSs:t:u", 0, 0, None),
    usage: "[-dekHMqSu] [-s src-pane] [-t target-pane]",

    source: cmd_entry_flag::new(b's', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK.union(cmd_flag::CMD_READONLY),
    exec: CmdExec::Safe(cmd_copy_mode_exec),
};

pub static CMD_CLOCK_MODE_ENTRY: cmd_entry = cmd_entry {
    name: "clock-mode",
    alias: None,

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_copy_mode_exec),
};

fn cmd_copy_mode_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let Some(wp) = cmdq_get_target_id(item).wp else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    // A read-only client gives no mode the kill flag, and a mode that it ends leaves the pane.
    let read_only = cmd_send_keys::cmd_issuer_read_only(item);
    if read_only && self_.args.has(b'k') {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    window_pane_keep_through(wp, read_only, || cmd_copy_mode_run(self_, item, wp))
}

fn cmd_copy_mode_run(self_: &cmd, item: CmdqItemId, wp: PaneId) -> cmd_retval {
    let args = &self_.args;
    let event = cmdq_get_event_id(item);
    let source = cmdq_get_source_id(item);
    let c = cmdq_get_client_id(item);
    let m = event
        .as_ref()
        .map_or_else(mouse_event::default, |event| event.m);

    if args.has(b'q') {
        window_pane_reset_mode_all_id(wp);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'M') {
        // The event must point to a live pane (as `mouse_pane`).
        let mouse_pane = mouse_window(&m).and_then(|(s, wl)| {
            let wp = mouse_pane_in(wl?, &m)??;
            pane_exists(wp).then_some(s)
        });
        let Some(s) = mouse_pane else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        // The client must have the session of the mouse.
        let session = c
            .and_then(client_flags_and_session)
            .and_then(|(_, session)| session);
        if c.is_none() || session != Some(s) {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }

    if std::ptr::eq(self_.entry, &raw const CMD_CLOCK_MODE_ENTRY) {
        window_pane_set_mode_id(wp, None, &WINDOW_CLOCK_MODE, Some(item), None, None);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let swp = if args.has(b's') { source.wp } else { Some(wp) };
    let line_numbers = event.is_none_or(|event| !KEYC_IS_MOUSE(event.key));
    // The mode reads the arguments in its `init` and keeps none of them.
    let set = window_pane_set_mode_id(wp, swp, &WINDOW_COPY_MODE, Some(item), None, Some(args));
    if set == -1 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    window_copy_set_line_numbers(wp, line_numbers);
    if set == 0 && args.has(b'M') {
        window_copy_start_drag(c, &m);
    }
    if args.has(b'u') {
        window_copy_pageup(wp, false);
    }
    if args.has(b'd') {
        window_copy_pagedown(wp, false, args.has(b'e'));
    }
    if args.has(b'S') {
        // Without a client there is no slider position to follow.
        if let Some(c) = c {
            window_copy_scroll(wp, c, m.y, args.has(b'e'));
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
