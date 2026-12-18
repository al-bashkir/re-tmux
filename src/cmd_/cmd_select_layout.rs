// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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

pub static CMD_SELECT_LAYOUT_ENTRY: cmd_entry = cmd_entry {
    name: "select-layout",
    alias: Some("selectl"),

    args: args_parse::new("Enopt:", 0, 1, None),
    usage: "[-Enop] [-t target-pane] [layout-name]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_select_layout_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_NEXT_LAYOUT_ENTRY: cmd_entry = cmd_entry {
    name: "next-layout",
    alias: Some("nextl"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_select_layout_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_PREVIOUS_LAYOUT_ENTRY: cmd_entry = cmd_entry {
    name: "previous-layout",
    alias: Some("prevl"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_select_layout_exec),
    source: cmd_entry_flag::zeroed(),
};

/// Take the layout string that the window had before the last select-layout.
fn take_old_layout(w: WindowId) -> Option<CString> {
    with_state(|st| st.windows.with_mut_any(w, |win| win.old_layout.take())).flatten()
}

/// Keep a layout string in the window for select-layout -o.
fn set_old_layout(w: WindowId, layout: Option<CString>) {
    // The old string drops after the scope.
    let old = with_state(|st| {
        st.windows
            .with_mut_any(w, |win| std::mem::replace(&mut win.old_layout, layout))
    });
    drop(old);
}

fn cmd_select_layout_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let c = cmdq_get_target_client_id(item);
    let Some(w) = target.wl.and_then(winlink_window) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let wp = target.wp;

    server_unzoom_window_id(w);

    let next = std::ptr::eq(self_.entry, &raw const CMD_NEXT_LAYOUT_ENTRY) || args.has(b'n');
    let previous =
        std::ptr::eq(self_.entry, &raw const CMD_PREVIOUS_LAYOUT_ENTRY) || args.has(b'p');

    let oldlayout = take_old_layout(w);
    set_old_layout(
        w,
        layout_dump(w, true, layout_client_flags_id(c)).and_then(|s| CString::new(s).ok()),
    );

    'error: {
        'changed: {
            if next || previous {
                if next {
                    layout_set_next(w);
                } else {
                    layout_set_previous(w);
                }
                break 'changed;
            }

            if args.has(b'E') {
                if let Some(wp) = wp {
                    layout_spread_out(wp);
                }
                break 'changed;
            }

            let layoutname: Option<&[u8]> = if args.count() != 0 {
                args.string(0).map(CStr::to_bytes)
            } else if args.has(b'o') {
                oldlayout.as_deref().map(CStr::to_bytes)
            } else {
                None
            };

            if !args.has(b'o') {
                let layout = match layoutname {
                    None => {
                        with_state(|st| st.windows.with_any(w, |win| win.lastlayout)).unwrap_or(-1)
                    }
                    Some(name) => layout_set_lookup(name),
                };
                if layout != -1 {
                    layout_set_select(w, layout as u32);
                    break 'changed;
                }
            }

            if let Some(input) = layoutname {
                if let Err(cause) = layout_parse(w, input) {
                    // The layout string goes out with its bytes as they are.
                    let mut text = format!("{cause}: ").into_bytes();
                    text.extend_from_slice(input);
                    cmdq_error_bytes_id(item, &text);
                    break 'error;
                }
                break 'changed;
            }

            return cmd_retval::CMD_RETURN_NORMAL;
        }

        // changed:
        drop(oldlayout);
        recalculate_sizes();
        server_redraw_window_id(w);
        events_fire_window("window-layout-changed", w);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // error:
    set_old_layout(w, oldlayout);
    cmd_retval::CMD_RETURN_ERROR
}
