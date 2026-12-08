// Copyright (c) 2009 Tiago Cunha <me@tiagocunha.org>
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

const DISPLAY_MESSAGE_TEMPLATE: &[u8] =
    b"[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)";

pub static CMD_DISPLAY_MESSAGE_ENTRY: cmd_entry = cmd_entry {
    name: "display-message",
    alias: Some("display"),

    args: args_parse::new("aCc:d:jlINpt:F:v", 0, 1, None),
    usage: "[-aCIjlNpv] [-c target-client] [-d delay] [-F format] [-t target-pane] [message]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK
        .union(cmd_flag::CMD_CLIENT_CFLAG)
        .union(cmd_flag::CMD_CLIENT_CANFAIL),
    exec: CmdExec::Safe(cmd_display_message_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_display_message_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let (s, wl, wp) = (target.s, target.wl, target.wp);
    let mut delay = -1;
    let nflag = args.has(b'N');
    let cflag = args.has(b'C');
    let count = args.count();
    let jflag = args.has(b'j');

    if args.has(b'I') && !jflag {
        let Some(wp) = wp else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let mut cause: *mut u8 = null_mut();
        // SAFETY: the pane is the pane of the target and the item is the item that runs, both in
        // their tables; `cause` points to a pointer to write.
        let started = unsafe {
            window_pane_start_input(pane_ptr_any(wp), cmdq_item_ptr(item), &raw mut cause)
        };
        match started {
            -1 => {
                // SAFETY: the call gave a cause (a string from `xstrdup`) with -1, and nothing
                // uses it after this.
                unsafe {
                    cmdq_error_id!(item, "{}", _s(cause));
                    free_(cause);
                }
                return cmd_retval::CMD_RETURN_ERROR;
            }
            1 => {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            0 => {
                return cmd_retval::CMD_RETURN_WAIT;
            }
            _ => (),
        }
    }

    if args.has(b'F') && count != 0 {
        cmdq_error_id!(item, "only one of -F or argument must be given");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'd') {
        match args.strtonum(b'd', 0, u32::MAX as i64) {
            Ok(value) => delay = value,
            Err(cause) => {
                cmdq_error_id!(item, "delay {}", _b(cause.to_bytes()));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    let template = if count != 0 {
        args.string(0).map(CStr::to_bytes)
    } else {
        args.flag_values(b'F').last().and_then(args_value::as_bytes)
    };
    let template = template.unwrap_or(if jflag {
        &b""[..]
    } else {
        DISPLAY_MESSAGE_TEMPLATE
    });

    // -c is intended to be the client where the message should be
    // displayed if -p is not given. But it makes sense to use it for the
    // formats too, assuming it matches the session. If it doesn't, use the
    // best client for the session.
    let c = if let Some(tc) = tc
        && client_flags_and_session(tc).is_some_and(|(_, session)| session == s)
    {
        Some(tc)
    } else if s.is_some() {
        cmd_find_best_client_id(s)
    } else {
        None
    };

    let flags = if args.has(b'v') {
        format_flags::FORMAT_VERBOSE
    } else {
        format_flags::empty()
    };
    let mut ft = FormatTree::new(cmdq_get_client_id(item), Some(item), FORMAT_NONE, flags);
    ft.defaults(c, s, wl, wp);

    if args.has(b'a') && !jflag {
        let mut lines = Vec::new();
        ft.each(|key, value| lines.push([key, b"=", value].concat()));
        for line in lines {
            cmdq_print_bytes_id(item, &line);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let mut msg = if args.has(b'l') {
        until_nul(template).to_vec()
    } else {
        ft.expand_time(template)
    };
    if jflag {
        match json_parse(&msg) {
            Ok(jn) => msg = json_to_string(&jn),
            Err(cause) => {
                cmdq_error_id!(item, "{}", cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    let control = tc
        .and_then(client_flags_and_session)
        .is_some_and(|(flags, _)| flags.intersects(client_flag::CONTROL));
    if cmdq_get_client_id(item).is_none() {
        cmdq_error_bytes_id(item, &msg);
    } else if args.has(b'p') {
        cmdq_print_bytes_id(item, &msg);
    } else if let Some(tc) = tc
        && control
    {
        // SAFETY: the buffer is made and freed here, and the client is in the table.
        unsafe {
            let evb = evbuffer_new();
            if evb.is_null() {
                fatalx("out of memory");
            }
            let line = [b"%message ", msg.as_slice()].concat();
            evbuffer_add(evb, line.as_ptr().cast(), line.len());
            server_client_print(client_ptr_any(tc), 0, evb);
            evbuffer_free(evb);
        }
    } else if let Some(tc) = tc {
        // SAFETY: the client is in the table.
        unsafe {
            status_message_set_bytes(client_ptr_any(tc), delay as i32, 0, nflag, cflag, &msg);
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
