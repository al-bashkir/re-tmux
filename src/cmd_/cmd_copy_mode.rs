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
    let args = &self_.args;
    let event = cmdq_get_event_id(item);
    let source = cmdq_get_source_id(item);
    let target = cmdq_get_target_id(item);
    let c = cmdq_get_client_id(item);
    let Some(wp) = target.wp else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let mut m = event.map_or_else(mouse_event::default, |event| event.m);

    if args.has(b'q') {
        window_pane_reset_mode_all_id(wp);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'M') {
        let mut s: *mut session = null_mut();
        // SAFETY: `m` is the local copy of the mouse event, and `s` is an out pointer.
        let mouse_wp = unsafe { cmd_mouse_pane(&raw mut m, &raw mut s, null_mut()) };
        if mouse_wp.is_none() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        // The client must have the session of the mouse (a pointer compare, as C does).
        let session = c
            .and_then(client_flags_and_session)
            .and_then(|(_, session)| session)
            .map_or(null_mut(), session_ptr_any);
        if c.is_none() || session != s {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }

    // The pointers that the mode code takes: the pointers of a pane and of a client that the
    // tables hold now, which nothing here frees.
    let wp_ptr = pane_ptr_any(wp);
    let c_ptr = c.map_or(null_mut(), client_ptr_any);

    if std::ptr::eq(self_.entry, &CMD_CLOCK_MODE_ENTRY) {
        // SAFETY: `wp_ptr` is the pointer of a live pane that the table gave just now. The item
        // pointer is the one of the item that runs, and the mode does not keep it.
        unsafe {
            window_pane_set_mode(
                wp_ptr,
                null_mut(),
                &raw const WINDOW_CLOCK_MODE,
                cmdq_item_ptr(item),
                null_mut(),
                null_mut(),
            );
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let swp = if args.has(b's') {
        source.wp.map_or(null_mut(), pane_ptr_any)
    } else {
        wp_ptr
    };
    let line_numbers = event.is_none_or(|event| !KEYC_IS_MOUSE(event.key));
    // SAFETY: the pane pointers are the ones that the table gave just now, and the pointers of
    // the item and of the arguments (which only the mode reads) live for this call. The mode
    // functions that follow take the pane and the client pointers and the local copy of the mouse
    // event, and use them for the call only.
    unsafe {
        if window_pane_set_mode(
            wp_ptr,
            swp,
            &raw const WINDOW_COPY_MODE,
            cmdq_item_ptr(item),
            null_mut(),
            std::ptr::from_ref(args).cast_mut(),
        ) == 0
        {
            window_copy_set_line_numbers(wp_ptr, line_numbers);
            if args.has(b'M') {
                window_copy_start_drag(c_ptr, &raw mut m);
            }
        } else {
            window_copy_set_line_numbers(wp_ptr, line_numbers);
        }
        if args.has(b'u') {
            window_copy_pageup(wp_ptr, 0);
        }
        if args.has(b'd') {
            window_copy_pagedown(wp_ptr, 0, args.has(b'e'));
        }
        if args.has(b'S') {
            // Without a client there is no slider position to follow.
            if !c_ptr.is_null() {
                let (mut tty_ox, mut tty_oy, mut tty_sx, mut tty_sy) = (0, 0, 0, 0);
                tty_window_offset(
                    &raw mut (*c_ptr).tty,
                    &mut tty_ox,
                    &mut tty_oy,
                    &mut tty_sx,
                    &mut tty_sy,
                );
                window_copy_scroll(
                    wp_ptr,
                    (*c_ptr).tty.mouse_slider_mpos,
                    m.y,
                    tty_oy,
                    args.has(b'e'),
                );
            }
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
