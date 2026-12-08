// Copyright (c) 2009 Jonathan Alvarado <radobobo@users.u8forge.net>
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

use std::io::Write;

use crate::*;

pub static CMD_CAPTURE_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "capture-pane",
    alias: Some("capturep"),

    args: args_parse::new("ab:CeE:FHIJLMNpPqRS:Tt:", 0, 0, None),
    usage: "[-aCeFHIJLMNpPqRT] [-b buffer-name] [-E end-line] [-S start-line] [-t target-pane]",

    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_capture_pane_exec),
};

pub static CMD_CLEAR_HISTORY_ENTRY: cmd_entry = cmd_entry {
    name: "clear-history",
    alias: Some("clearhist"),

    args: args_parse::new("Ht:", 0, 0, None),
    usage: "[-H] [-t target-pane]",

    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag {
        flag: b't' as _,
        type_: cmd_find_type::CMD_FIND_PANE,
        flags: cmd_find_flags::empty(),
    },

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_capture_pane_exec),
};

unsafe fn cmd_capture_pane_append(
    mut buf: *mut u8,
    len: *mut usize,
    line: *const u8,
    linelen: usize,
) -> *mut u8 {
    // SAFETY: the caller gives a buffer from `xrealloc_` (or `xstrdup`) with `*len` bytes in use,
    // and `line` valid for `linelen` bytes.
    unsafe {
        buf = xrealloc_(buf, *len + linelen + 1).as_ptr();
        memcpy_(buf.add(*len), line, linelen);
        *len += linelen;
        buf
    }
}

/// The bytes of a buffer that the old functions made, and free it (adapter for them).
///
/// # Safety
/// `buf` is memory from `xrealloc_` or `xstrdup` with `len` bytes in use.
unsafe fn cmd_capture_pane_take(buf: *mut u8, len: usize) -> Vec<u8> {
    // SAFETY: as the caller says.
    unsafe {
        let bytes = std::slice::from_raw_parts(buf, len).to_vec();
        free_(buf);
        bytes
    }
}

/// One cell of the raw grid output.
unsafe fn cmd_capture_pane_cell(s: *mut screen, xx: u32, yy: u32) -> Vec<u8> {
    // SAFETY: the caller gives a valid screen with a grid, and `xx` and `yy` are in the grid.
    unsafe {
        let gd = screen_grid(s);
        let gc = grid_get_cell(&*gd, xx, yy);

        // The data stops at a NUL byte, as a C string would.
        let data = gc.data.initialized_slice();
        let data = &data[..data.iter().position(|&b| b == 0).unwrap_or(data.len())];
        let mut vis = Vec::new();
        utf8_strvis(
            &mut vis,
            data,
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL,
        );

        let found = (*s)
            .hyperlinks
            .filter(|_| gc.link != 0)
            .and_then(|hl| hyperlinks_get(hl, gc.link));
        let (link, linkid) = if let Some(found) = found {
            let linkid = if !found.internal_id.is_empty() {
                found.internal_id.to_bytes().to_vec()
            } else {
                b"NONE".to_vec()
            };
            (found.uri.to_bytes().to_vec(), linkid)
        } else {
            (b"NONE".to_vec(), b"NONE".to_vec())
        };

        let mut flags = gc.flags;
        if gc.fg & COLOUR_FLAG_256 != 0 {
            flags |= grid_flag::FG256;
        }
        if gc.bg & COLOUR_FLAG_256 != 0 {
            flags |= grid_flag::BG256;
        }

        let mut line =
            format!("\t\tC {yy},{xx} data=({},{},", gc.data.width, gc.data.size).into_bytes();
        line.extend_from_slice(&vis);
        line.extend_from_slice(
            format!(
                ") flags={}[{:x}] attr={}[{:x}] fg={}[{:x}] bg={}[{:x}] us={}[{:x}] link=",
                grid_cell_flags_string(flags),
                flags.bits(),
                grid_cell_attr_string(gc.attr),
                gc.attr.bits(),
                colour_tostring(gc.fg),
                gc.fg,
                colour_tostring(gc.bg),
                gc.bg,
                colour_tostring(gc.us),
                gc.us,
            )
            .as_bytes(),
        );
        line.extend_from_slice(&link);
        line.extend_from_slice(b" linkid=");
        line.extend_from_slice(&linkid);
        line.push(b'\n');
        line
    }
}

/// The raw grid of a pane, for debugging and regression tests.
unsafe fn cmd_capture_pane_grid(wp: *mut window_pane, len: *mut usize) -> *mut u8 {
    // SAFETY: the caller gives a valid pane and `len` valid for a write.
    unsafe {
        let s = &raw mut (*wp).base;
        let gd = screen_grid(s);
        let mut buf = xstrdup(c!("")).as_ptr();

        let line = format!(
            "G {}x{} ({}/{})\n",
            (*gd).sx,
            (*gd).sy,
            (*gd).hsize,
            (*gd).hlimit
        );
        buf = cmd_capture_pane_append(buf, len, line.as_bytes().as_ptr(), line.len());

        for yy in 0..(*gd).hsize + (*gd).sy {
            let gl = grid_get_line(&mut *gd, yy);
            let p = if yy < (*gd).hsize {
                "-".to_string()
            } else {
                (yy - (*gd).hsize).to_string()
            };
            let od = gl.osc133_data;
            let mut line = format!(
                "\tL {yy} ({p}) flags={}[{:x}] {}/{}",
                grid_line_flags_string(gl.flags),
                gl.flags.bits(),
                gl.cellused,
                gl.cellsize,
            );
            if gl.flags.intersects(grid_line_flag::OSC133_FLAGS) {
                line.push_str(&format!(
                    " osc133={},{},{},{},{}",
                    od.prompt_col, od.cmd_col, od.out_start_col, od.out_end_col, od.exit_status
                ));
            }
            line.push('\n');
            buf = cmd_capture_pane_append(buf, len, line.as_bytes().as_ptr(), line.len());

            for xx in 0..(*gd).sx {
                let line = cmd_capture_pane_cell(s, xx, yy);
                buf = cmd_capture_pane_append(buf, len, line.as_ptr(), line.len());
            }
        }
        buf
    }
}

/// The bytes of the escape sequence that the parser of the pane has not finished (capture-pane -P).
/// With `escape` the bytes that are not printable, and the backslash, are shown as `\NNN`.
unsafe fn cmd_capture_pane_pending(
    escape: bool,
    wp: *const window_pane,
    len: *mut usize,
) -> *mut u8 {
    let mut tmp: [u8; 5] = [0; 5];

    // SAFETY: the caller gives a valid pane and `len` valid for a write. The input buffer of the
    // pane has `EVBUFFER_LENGTH` bytes at `EVBUFFER_DATA`.
    unsafe {
        let pending = input_pending((*wp).ictx);
        if pending.is_null() {
            return xstrdup(c!("")).as_ptr();
        }

        let line = EVBUFFER_DATA(pending);
        let linelen = EVBUFFER_LENGTH(pending);

        let mut buf = xstrdup(c!("")).as_ptr();
        if escape {
            for i in 0usize..linelen {
                if *line.add(i) >= b' ' && *line.add(i) != b'\\' {
                    tmp[0] = *line.add(i) as _;
                    tmp[1] = b'\0' as _;
                } else {
                    _ = write!(tmp.as_mut_slice(), "\\{:03o}\0", *line.add(i));
                }
                buf =
                    cmd_capture_pane_append(buf, len, &raw mut tmp as _, strlen(&raw mut tmp as _));
            }
        } else {
            buf = cmd_capture_pane_append(buf, len, line, linelen);
        }
        buf
    }
}

/// The distinct hyperlinks of the cells of a line, as text separated by blanks. `links` has the ones
/// found on the lines before, so that each is shown once.
fn cmd_capture_pane_hyperlinks(
    gd: &grid,
    hyperlinks: Option<HyperlinksId>,
    py: u32,
    links: &mut Vec<u32>,
) -> Vec<u8> {
    let mut line = Vec::new();

    let Some(hl) = hyperlinks else {
        return line;
    };
    // There is always a line here: the caller gives a line of the grid.
    let Some(gl) = grid_peek_line(gd, py) else {
        return line;
    };
    if !gl.flags.intersects(grid_line_flag::HYPERLINK) {
        return line;
    }

    for i in 0..gl.cellused as u32 {
        let gc = grid_get_cell(gd, i, py);
        if gc.link == 0 || links.contains(&gc.link) {
            continue;
        }
        let Some(link) = hyperlinks_get(hl, gc.link) else {
            continue;
        };

        if links.len() as u32 == gd.sx {
            break;
        }
        links.push(gc.link);

        if !line.is_empty() {
            line.push(b' ');
        }
        line.extend_from_slice(link.uri.to_bytes());
    }
    line
}

/// The first or the last line to capture, from the value of -S or -E after the formats in it are
/// expanded: `None` is "-" (the end of the grid that the flag stands for), `Some(None)` is a value
/// that is not a number.
type CaptureLine = Option<Option<i64>>;

/// The line of the grid that a value of -S or -E names: counted from the first line of the
/// screen, so a negative number is a line of the history, and a line that is outside the grid is
/// the nearest line of it. `dash` is the line for "-", and `invalid` the line for a value that is
/// not a number.
fn cmd_capture_pane_line(gd: &grid, line: CaptureLine, dash: u32, invalid: u32) -> u32 {
    match line {
        None => dash,
        Some(None) => invalid,
        Some(Some(n)) => {
            let line = if n < 0 && (-n) as u32 > gd.hsize {
                0
            } else {
                // Signed, as C: n may be negative down to -hsize.
                (gd.hsize as i64 + n) as u32
            };
            line.min(gd.hsize + gd.sy - 1)
        }
    }
}

/// The text of the lines of a pane, for capture-pane. None if there is an error (it is reported).
fn cmd_capture_pane_history(args: &args, item: CmdqItemId, wp: PaneId) -> Option<Vec<u8>> {
    let which = if args.has(b'a') {
        PaneScreen::Alternate
    } else if args.has(b'M') {
        PaneScreen::Mode
    } else {
        PaneScreen::Base
    };
    if which == PaneScreen::Alternate
        && window_pane_with_screen_id(wp, which, |_, _, _| ()).is_none()
    {
        if !args.has(b'q') {
            cmdq_error_id!(item, "no alternate screen");
            return None;
        }
        return Some(Vec::new());
    }

    // The formats in -S and -E are expanded before the grid is read: the expansion runs server
    // code.
    let range = |flag: u8| -> CaptureLine {
        match args.flag_values(flag).last().and_then(args_value::as_bytes) {
            Some(b"-") => None,
            _ => Some(
                args.strtonum_expand(item, flag, i64::from(i32::MIN), i64::from(i16::MAX))
                    .ok(),
            ),
        }
    };
    let (top_line, bottom_line) = (range(b'S'), range(b'E'));

    let mut flags = grid_string_flags::empty();
    let join_lines = args.has(b'J');
    if args.has(b'e') {
        flags |= grid_string_flags::GRID_STRING_WITH_SEQUENCES;
    }
    if args.has(b'C') {
        flags |= grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES;
    }
    if !join_lines && !args.has(b'T') {
        flags |= grid_string_flags::GRID_STRING_EMPTY_CELLS;
    }
    if !join_lines && !args.has(b'N') {
        flags |= grid_string_flags::GRID_STRING_TRIM_SPACES;
    }

    let number_lines = args.has(b'L');
    let show_flags = args.has(b'F');
    let show_time = args.has(b'I');
    let hyperlinks = args.has(b'H');

    window_pane_with_screen_id(wp, which, |s, gd, sx| {
        // "-" is the first line for -S, and the last line for -E. A value that is not a number
        // is the first line of the screen for -S, and the last line for -E.
        let mut top = cmd_capture_pane_line(gd, top_line, 0, gd.hsize);
        let last = gd.hsize + gd.sy - 1;
        let mut bottom = cmd_capture_pane_line(gd, bottom_line, last, last);
        if bottom < top {
            std::mem::swap(&mut top, &mut bottom);
        }

        let mut gc: Option<grid_cell> = None;
        let mut links: Vec<u32> = Vec::new();
        let mut buf = Vec::new();
        for i in top..=bottom {
            let line = if hyperlinks {
                cmd_capture_pane_hyperlinks(gd, s.hyperlinks, i, &mut links)
            } else {
                let mut cells = grid_string_cells(gd, 0, i, sx, &mut gc, flags, s.hyperlinks);
                // The line is a C string: it ends at its first NUL byte.
                cells.truncate(cells.iter().position(|&c| c == 0).unwrap_or(cells.len()));
                cells
            };
            if hyperlinks && line.is_empty() {
                continue;
            }

            // Every line from top to bottom is a line of the grid.
            let Some(gl) = grid_peek_line(gd, i) else {
                continue;
            };

            if number_lines {
                // Lines of the history are negative.
                let n = i as i32 - gd.hsize as i32;
                buf.extend_from_slice(format!("{n} ").as_bytes());
            }
            if show_time {
                buf.extend_from_slice(format!("{} ", grid_line_time(gl) as u64).as_bytes());
            }
            if show_flags {
                let mut b = String::new();
                for (flag, c) in [
                    (grid_line_flag::DEAD, 'D'),
                    (grid_line_flag::HYPERLINK, 'H'),
                    (grid_line_flag::START_OUTPUT, 'O'),
                    (grid_line_flag::START_PROMPT, 'P'),
                    (grid_line_flag::WRAPPED, 'W'),
                    (grid_line_flag::EXTENDED, 'X'),
                ] {
                    if gl.flags.intersects(flag) {
                        b.push(c);
                    }
                }
                if b.is_empty() {
                    b.push('-');
                }
                b.push(' ');
                buf.extend_from_slice(b.as_bytes());
            }
            buf.extend_from_slice(&line);

            if !join_lines || !gl.flags.intersects(grid_line_flag::WRAPPED) {
                buf.push(b'\n');
            }
        }
        buf
    })
}

fn cmd_capture_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let c = cmdq_get_client_id(item);
    let Some(wp) = cmdq_get_target_id(item).wp else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if std::ptr::eq(self_.entry, &CMD_CLEAR_HISTORY_ENTRY) {
        window_pane_reset_mode_all_id(wp);
        let hyperlinks = args.has(b'H');
        with_state(|st| {
            st.panes.with_mut_any(wp, |p| {
                grid_clear_history(p.base.grid_mut());
                if hyperlinks {
                    // The screen of the pane is its base screen: the modes have left.
                    screen_reset_hyperlinks(&mut p.base);
                }
            })
        });
        if let Some(w) = pane_window_id(wp) {
            server_redraw_window_id(w);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let buf = if args.has(b'R') || (args.has(b'P') && !args.has(b'H')) {
        let wp_ptr = pane_ptr_any(wp);
        let mut len = 0;
        // SAFETY: the table gave the pointer of a live or closed pane just now, and `len` is a
        // local that the functions write.
        unsafe {
            if wp_ptr.is_null() {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            let buf = if args.has(b'R') {
                cmd_capture_pane_grid(wp_ptr, &raw mut len)
            } else {
                cmd_capture_pane_pending(args.has(b'C'), wp_ptr, &raw mut len)
            };
            Some(cmd_capture_pane_take(buf, len))
        }
    } else {
        cmd_capture_pane_history(args, item, wp)
    };
    let Some(mut buf) = buf else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    if args.has(b'p') {
        if buf.last() == Some(&b'\n') {
            buf.pop();
        }
        // C reads the flags of the client that is not there (a hook or a command with no client
        // has none) and the server stops: keep that.
        let c = c.expect("capture-pane -p: no client (tmux 3.8 reads the flags of a null client)");
        let control = with_state(|st| st.clients.with_any(c, |c| c.flags))
            .is_some_and(|flags| flags.intersects(client_flag::CONTROL));
        if control {
            control_write_bytes_id(c, format!("{}", _b(&buf)).as_bytes());
        } else {
            if !file_can_print_id(c) {
                cmdq_error_id!(item, "can't write to client");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            file_print_bytes(c, &buf);
            file_print_bytes(c, b"\n");
        }
    } else {
        let bufname = args.flag_values(b'b').last().and_then(args_value::as_bytes);
        if let Err(cause) = paste_set_bytes(&buf, bufname) {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
