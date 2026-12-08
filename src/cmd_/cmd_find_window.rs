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
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

pub static CMD_FIND_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "find-window",
    alias: Some("findw"),

    args: args_parse::new("CiNrt:TZ", 1, 1, None),
    usage: "[-CiNrTZ] [-t target-pane] match-string",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_find_window_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_find_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let mut target = cmdq_get_target_id(item);
    let Some(wp) = target.wp.map(pane_ptr).filter(|wp| !wp.is_null()) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    // The text of the match string, as `_s` of the old code printed it.
    let s = _b(args.string(0).map_or(&[][..], CStr::to_bytes))
        .to_string()
        .into_bytes();
    let s = &s[..];

    let mut c = args.has(b'C');
    let mut n = args.has(b'N');
    let mut t = args.has(b'T');

    let star: &[u8] = if args.has(b'r') { b"" } else { b"*" };
    let suffix: &[u8] = match (args.has(b'r'), args.has(b'i')) {
        (true, true) => b"/ri",
        (true, false) => b"/r",
        (false, true) => b"/i",
        (false, false) => b"",
    };

    if !c && !n && !t {
        c = true;
        n = true;
        t = true;
    }

    // The filters for the content of the pane, the name of the window and the title of the pane.
    let content = [b"#{C", suffix, b":", s, b"}"].concat();
    let name = [b"#{m", suffix, b":", star, s, star, b",#{window_name}}"].concat();
    let title = [b"#{m", suffix, b":", star, s, star, b",#{pane_title}}"].concat();

    let filter = if c && n && t {
        [
            b"#{||:",
            &content[..],
            b",#{||:",
            &name,
            b",",
            &title,
            b"}}",
        ]
        .concat()
    } else if c && n {
        [b"#{||:", &content[..], b",", &name, b"}"].concat()
    } else if c && t {
        [b"#{||:", &content[..], b",", &title, b"}"].concat()
    } else if n && t {
        [b"#{||:", &name[..], b",", &title, b"}"].concat()
    } else if c {
        content
    } else if n {
        name
    } else {
        title
    };

    let mut new_args = args::default();
    if args.has(b'Z') {
        new_args.set(b'Z', None, 0);
    }
    new_args.set(b'f', Some(args_value::string(&filter)), 0);

    // SAFETY: `wp` is the pointer of a live pane that the table gave just now. The item pointer is
    // null or the pointer of an item in the table, and the mode copies the state and reads the
    // arguments in its `init` (it keeps neither), so both locals live long enough.
    unsafe {
        window_pane_set_mode(
            wp,
            null_mut(),
            &raw const WINDOW_TREE_MODE,
            cmdq_item_ptr(item),
            &raw mut target,
            &raw mut new_args,
        );
    }

    cmd_retval::CMD_RETURN_NORMAL
}
