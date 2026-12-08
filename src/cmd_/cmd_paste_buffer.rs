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

use crate::*;

pub static CMD_PASTE_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "paste-buffer",
    alias: Some("pasteb"),

    args: args_parse::new("db:prSs:t:", 0, 0, None),
    usage: "[-dprS] [-s separator] [-b buffer-name] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_paste_buffer_exec),
    source: cmd_entry_flag::zeroed(),
};

/// Add bytes to the text for the pane with control characters encoded, so a buffer cannot contain
/// for example the bracket end sequence. With `raw` they are added as they are.
fn cmd_paste_buffer_paste(out: &mut Vec<u8>, data: &[u8], raw: bool) {
    if raw {
        out.extend_from_slice(data);
    } else {
        out.extend(utf8_stravis(
            data,
            vis_flags::VIS_SAFE | vis_flags::VIS_NOSLASH,
        ));
    }
}

fn cmd_paste_buffer_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let Some(wp) = cmdq_get_target_id(item).wp else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let bracket = args.has(b'p');

    if window_pane_exited_id(wp) {
        cmdq_error_id!(item, "target pane has exited");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // The lookup uses a lossy copy of the name.
    let name = if args.has(b'b') {
        let bufname = args
            .flag_values(b'b')
            .last()
            .and_then(args_value::as_bytes)
            .map_or_else(String::new, |name| {
                String::from_utf8_lossy(name).into_owned()
            });
        if !paste_has_name(&bufname) {
            cmdq_error_id!(item, "no buffer {}", bufname);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        Some(bufname)
    } else {
        paste_top_name()
    };

    let input_off = with_state(|st| {
        st.panes
            .with_any(wp, |p| p.flags.intersects(window_pane_flags::PANE_INPUTOFF))
    })
    .unwrap_or(false);
    if let Some(name) = &name
        && !input_off
    {
        let data = paste_data_by_name(name).unwrap_or_default();
        let sepstr = args
            .flag_values(b's')
            .last()
            .and_then(args_value::as_bytes)
            .unwrap_or(if args.has(b'r') { b"\n" } else { b"\r" });
        let raw = args.has(b'S');
        let bracket = bracket && window_pane_bracket_paste_id(wp);

        let mut out: Vec<u8> = Vec::new();
        if bracket {
            out.extend_from_slice(b"\x1b[200~");
        }
        let mut rest = data.as_slice();
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            cmd_paste_buffer_paste(&mut out, &rest[..end], raw);
            out.extend_from_slice(sepstr);
            rest = &rest[end + 1..];
        }
        if !rest.is_empty() {
            cmd_paste_buffer_paste(&mut out, rest, raw);
        }
        if bracket {
            out.extend_from_slice(b"\x1b[201~");
        }
        window_pane_write_id(wp, &out);
    }

    if let Some(name) = name
        && args.has(b'd')
    {
        paste_free_name(&name);
    }

    cmd_retval::CMD_RETURN_NORMAL
}
