// Copyright (c) 2018 Nicholas Marriott <nicholas.marriott@gmail.com>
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

pub static CMD_RESIZE_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "resize-window",
    alias: Some("resizew"),

    args: args_parse::new("aADLRt:Ux:y:", 0, 1, None),
    usage: "[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_resize_window_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_resize_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(w), Some(s)) = (target.wl.and_then(winlink_window), target.s) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let adjust = match args.string(0) {
        None => 1,
        Some(text) => {
            match std::str::from_utf8(text.to_bytes())
                .map_err(|_| c"invalid")
                .and_then(|text| strtonum_(text, 1i32, i32::MAX))
            {
                Ok(n) => n as u32,
                Err(errstr) => {
                    cmdq_error_id!(item, "adjustment {}", errstr.to_string_lossy());
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }
    };

    let (mut sx, mut sy) =
        with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))).unwrap_or_default();

    if args.has(b'x') {
        match args.strtonum(b'x', WINDOW_MINIMUM as _, WINDOW_MAXIMUM as _) {
            Ok(n) => sx = n as u32,
            Err(cause) => {
                cmdq_error_id!(item, "width {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }
    if args.has(b'y') {
        match args.strtonum(b'y', WINDOW_MINIMUM as _, WINDOW_MAXIMUM as _) {
            Ok(n) => sy = n as u32,
            Err(cause) => {
                cmdq_error_id!(item, "height {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    if args.has(b'L') {
        if sx >= adjust {
            sx -= adjust;
        }
    } else if args.has(b'R') {
        sx += adjust;
    } else if args.has(b'U') {
        if sy >= adjust {
            sy -= adjust;
        }
    } else if args.has(b'D') {
        sy += adjust;
    }

    let default_size = |type_| default_window_size(None, s, Some(w), Some(type_));
    if args.has(b'A') {
        let size = default_size(window_size_option::WINDOW_SIZE_LARGEST);
        sx = size.sx;
        sy = size.sy;
    } else if args.has(b'a') {
        let size = default_size(window_size_option::WINDOW_SIZE_SMALLEST);
        sx = size.sx;
        sy = size.sy;
    }

    window_set_number_option_id(
        w,
        "window-size",
        window_size_option::WINDOW_SIZE_MANUAL as i64,
    );
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            win.manual_sx = sx;
            win.manual_sy = sy;
        })
    });
    recalculate_size(w, true);

    cmd_retval::CMD_RETURN_NORMAL
}
