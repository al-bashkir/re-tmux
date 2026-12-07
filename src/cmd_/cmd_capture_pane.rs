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
    exec: CmdExec::Raw(cmd_capture_pane_exec),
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
    exec: CmdExec::Raw(cmd_capture_pane_exec),
};

unsafe fn cmd_capture_pane_append(
    mut buf: *mut u8,
    len: *mut usize,
    line: *const u8,
    linelen: usize,
) -> *mut u8 {
    unsafe {
        buf = xrealloc_(buf, *len + linelen + 1).as_ptr();
        memcpy_(buf.add(*len), line, linelen);
        *len += linelen;
        buf
    }
}

/// One cell of the raw grid output.
unsafe fn cmd_capture_pane_cell(s: *mut screen, xx: u32, yy: u32) -> Vec<u8> {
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

unsafe fn cmd_capture_pane_pending(
    args: *mut args,
    wp: *const window_pane,
    len: *mut usize,
) -> *mut u8 {
    let mut tmp: [u8; 5] = [0; 5];

    unsafe {
        let pending = input_pending((*wp).ictx);
        if pending.is_null() {
            return xstrdup(c!("")).as_ptr();
        }

        let mut line = EVBUFFER_DATA(pending);
        let linelen = EVBUFFER_LENGTH(pending);

        let mut buf = xstrdup(c!("")).as_ptr();
        if args_has(args, 'C') {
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
            buf = cmd_capture_pane_append(buf, len, &raw mut line as _, linelen);
        }
        buf
    }
}

/// The distinct hyperlinks of the cells of a line, as text separated by blanks. `links` has the ones
/// found on the lines before, so that each is shown once.
unsafe fn cmd_capture_pane_hyperlinks(
    gd: *mut grid,
    s: *mut screen,
    py: u32,
    links: &mut Vec<u32>,
    len: *mut usize,
) -> *mut u8 {
    unsafe {
        let mut line = xstrdup(c!("")).as_ptr();

        *len = 0;

        let Some(hl) = (*s).hyperlinks else {
            return line;
        };
        // There is always a line here: the caller gives a line of the grid.
        let Some(gl) = grid_peek_line(&*gd, py) else {
            return line;
        };
        if !gl.flags.intersects(grid_line_flag::HYPERLINK) {
            return line;
        }

        for i in 0..gl.cellused as u32 {
            let gc = grid_get_cell(&*gd, i, py);
            if gc.link == 0 || links.contains(&gc.link) {
                continue;
            }
            let Some(link) = hyperlinks_get(hl, gc.link) else {
                continue;
            };

            if links.len() as u32 == (*gd).sx {
                break;
            }
            links.push(gc.link);

            if *len != 0 {
                line = cmd_capture_pane_append(line, len, c!(" "), 1);
            }
            let uri = link.uri.to_bytes();
            line = cmd_capture_pane_append(line, len, link.uri.as_ptr().cast(), uri.len());
        }
        line
    }
}

unsafe fn cmd_capture_pane_history(
    args: *mut args,
    item: *mut cmdq_item,
    wp: *mut window_pane,
    len: *mut usize,
) -> *mut u8 {
    unsafe {
        let gd: *mut grid;
        let s: *mut screen;
        let mut gc: Option<grid_cell> = None;
        let mut n;
        let mut flags = grid_string_flags::empty();

        let tmp: u32;
        let mut bottom: u32;
        let mut cause: *mut u8 = null_mut();
        let mut line: *mut u8;

        let mut linelen: usize = 0;

        let sx = screen_size_x(&raw mut (*wp).base);
        if args_has(args, 'a') {
            gd = (*wp)
                .base
                .saved_grid
                .as_deref_mut()
                .map_or(null_mut(), |saved| saved as *mut grid);
            if gd.is_null() {
                if !args_has(args, 'q') {
                    cmdq_error!(item, "no alternate screen");
                    return null_mut();
                }
                return xstrdup(c!("")).as_ptr();
            }
            s = &raw mut (*wp).base;
        } else if args_has(args, 'M') {
            let wme = tailq_first(&raw mut (*wp).modes);
            if !wme.is_null()
                && let Some(get_screen) = (*(*wme).mode).get_screen
            {
                s = get_screen(wme);
                gd = screen_grid(s);
            } else {
                s = &raw mut (*wp).base;
                gd = screen_grid(&raw mut (*wp).base);
            }
        } else {
            s = &raw mut (*wp).base;
            gd = screen_grid(&raw mut (*wp).base);
        }

        let sflag: *const u8 = args_get(args, b'S');
        let mut top;
        if !sflag.is_null() && streq_(sflag, "-") {
            top = 0;
        } else {
            n = args_strtonum_and_expand(
                args,
                b'S',
                i32::MIN as i64,
                i16::MAX as i64,
                item,
                &raw mut cause,
            );
            if !cause.is_null() {
                top = (*gd).hsize;
                free_(cause);
            } else if n < 0 && (-n) as u32 > (*gd).hsize {
                top = 0;
            } else {
                // Signed, as C: n may be negative down to -hsize.
                top = ((*gd).hsize as i64 + n) as u32;
            }
            if top > (*gd).hsize + (*gd).sy - 1 {
                top = (*gd).hsize + (*gd).sy - 1;
            }
        }

        let eflag: *const u8 = args_get(args, b'E');
        if !eflag.is_null() && streq_(eflag, "-") {
            bottom = (*gd).hsize + (*gd).sy - 1;
        } else {
            n = args_strtonum_and_expand(
                args,
                b'E',
                i32::MIN as i64,
                i16::MAX as i64,
                item,
                &raw mut cause,
            );
            if !cause.is_null() {
                bottom = (*gd).hsize + (*gd).sy - 1;
                free_(cause);
            } else if n < 0 && (-n) as u32 > (*gd).hsize {
                bottom = 0;
            } else {
                bottom = ((*gd).hsize as i64 + n) as u32;
            }
            if bottom > (*gd).hsize + (*gd).sy - 1 {
                bottom = (*gd).hsize + (*gd).sy - 1;
            }
        }

        if bottom < top {
            tmp = bottom;
            bottom = top;
            top = tmp;
        }

        let join_lines = args_has(args, 'J');
        if args_has(args, 'e') {
            flags |= grid_string_flags::GRID_STRING_WITH_SEQUENCES;
        }
        if args_has(args, 'C') {
            flags |= grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES;
        }
        if !join_lines && !args_has(args, 'T') {
            flags |= grid_string_flags::GRID_STRING_EMPTY_CELLS;
        }
        if !join_lines && !args_has(args, 'N') {
            flags |= grid_string_flags::GRID_STRING_TRIM_SPACES;
        }

        let number_lines = args_has(args, 'L');
        let show_flags = args_has(args, 'F');
        let show_time = args_has(args, 'I');
        let hyperlinks = args_has(args, 'H');
        let mut links: Vec<u32> = Vec::new();

        let mut buf = null_mut();
        for i in top..=bottom {
            if hyperlinks {
                line = cmd_capture_pane_hyperlinks(gd, s, i, &mut links, &raw mut linelen);
            } else {
                let cells = grid_string_cells(&*gd, 0, i, sx, &mut gc, flags, (*s).hyperlinks);
                // The line is a C string: it ends at its first NUL byte.
                linelen = cells.iter().position(|&c| c == 0).unwrap_or(cells.len());
                line = xstrdup_bytes(&cells[..linelen]).as_ptr();
            }
            if hyperlinks && linelen == 0 {
                free_(line);
                continue;
            }

            // Every line from top to bottom is a line of the grid.
            let Some(gl) = grid_peek_line(&*gd, i) else {
                free_(line);
                continue;
            };

            if number_lines {
                // Lines of the history are negative.
                let n = i as i32 - (*gd).hsize as i32;
                let b = format!("{n} ");
                buf = cmd_capture_pane_append(buf, len, b.as_bytes().as_ptr(), b.len());
            }
            if show_time {
                let b = format!("{} ", grid_line_time(gl) as u64);
                buf = cmd_capture_pane_append(buf, len, b.as_bytes().as_ptr(), b.len());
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
                buf = cmd_capture_pane_append(buf, len, b.as_bytes().as_ptr(), b.len());
            }
            buf = cmd_capture_pane_append(buf, len, line, linelen);

            if !join_lines || !gl.flags.intersects(grid_line_flag::WRAPPED) {
                *buf.add(*len) = b'\n' as _;
                (*len) += 1;
            }

            free_(line);
        }
        if buf.is_null() {
            buf = xstrdup(c!("")).as_ptr();
        }
        buf
    }
}

unsafe fn cmd_capture_pane_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let c = cmdq_get_client(item);
        let wp = (*cmdq_get_target(item)).wp_ptr();

        if std::ptr::eq(cmd_get_entry(self_), &CMD_CLEAR_HISTORY_ENTRY) {
            window_pane_reset_mode_all(wp);
            grid_clear_history(&mut *screen_grid(&raw mut (*wp).base));
            if args_has(args, 'H') {
                screen_reset_hyperlinks(&mut *(*wp).screen);
            }
            server_redraw_window((*wp).window);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        let mut len = 0;
        let buf = if args_has(args, 'R') {
            cmd_capture_pane_grid(wp, &raw mut len)
        } else if args_has(args, 'P') && !args_has(args, 'H') {
            cmd_capture_pane_pending(args, wp, &raw mut len)
        } else {
            cmd_capture_pane_history(args, item, wp, &raw mut len)
        };
        if buf.is_null() {
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if args_has(args, 'p') {
            if len > 0 && *buf.add(len - 1) == b'\n' {
                len -= 1;
            }
            if (*c).flags.intersects(client_flag::CONTROL) {
                control_write!(c, "{1:0$}", len, _s(buf));
            } else {
                if !file_can_print(c) {
                    cmdq_error!(item, "can't write to client");
                    free_(buf);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
                file_print_buffer(c, buf as _, len);
                file_print!(c, "\n");
            }
            free_(buf);
        } else {
            let mut bufname = None;
            let mut cause = null_mut();
            if args_has(args, 'b') {
                bufname = cstr_bytes(args_get(args, b'b'));
            }

            if paste_set(buf, len, bufname, &raw mut cause) != 0 {
                cmdq_error_bytes(item, cstr_bytes(cause).unwrap_or_default());
                free_(cause);
                free_(buf);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }

        cmd_retval::CMD_RETURN_NORMAL
    }
}
