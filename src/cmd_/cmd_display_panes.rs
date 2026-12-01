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
use crate::compat::queue::tailq_foreach;
use crate::*;
use crate::options_::{options_get_number_, options_get_number___, options_get_string_};

pub static CMD_DISPLAY_PANES_ENTRY: cmd_entry = cmd_entry {
    name: "display-panes",
    alias: Some("displayp"),

    args: args_parse::new("bd:Nt:", 0, 1, Some(cmd_display_panes_args_parse)),
    usage: "[-bN] [-d duration] [-t target-client] [template]",

    flags: cmd_flag::CMD_AFTERHOOK.union(cmd_flag::CMD_CLIENT_TFLAG),
    exec: cmd_display_panes_exec,
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

#[repr(C)]
pub struct cmd_display_panes_data<'a> {
    pub item: *mut cmdq_item,
    pub state: *mut args_command_state<'a>,
}

/// The part of the window on the client and the status lines above it.
struct cmd_display_panes_ctx {
    c: *mut client,
    ox: i32,
    oy: i32,
    sx: u32,
    sy: u32,
    statuslines: u32,
    statustop: i32,
}

fn cmd_display_panes_args_parse(_: *mut args, _: u32, _: *mut *mut u8) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}

/// The first `len` bytes of `buf` (at most all of it).
fn buf_bytes(buf: &[i8; 16], len: usize) -> Vec<u8> {
    buf[..len.min(buf.len())].iter().map(|&b| b as u8).collect()
}

/// Write `buf` at the tty position `cx`,`cy`, but only the cells that no floating pane in front of
/// `wp` covers. C indexes `buf` with the window position of the start of the range, so the cells
/// after a covered part show the first characters again; here each cell shows its own character.
unsafe fn cmd_display_panes_put(
    ctx: *mut cmd_display_panes_ctx,
    wp: *mut window_pane,
    cx: u32,
    cy: u32,
    buf: &[u8],
) {
    unsafe {
        let tty = &raw mut (*(*ctx).c).tty;

        // The window position of the cell: the tty position plus the offset of the window; the
        // status line at the top moves the window down in the tty.
        let top = if (*ctx).statustop != 0 {
            (*ctx).statuslines
        } else {
            0
        };
        let (Ok(wx), Ok(wy), Ok(len)) = (
            u32::try_from((*ctx).ox as i64 + cx as i64),
            u32::try_from((*ctx).oy as i64 + cy as i64 - top as i64),
            u32::try_from(buf.len()),
        ) else {
            return;
        };

        let r = window_visible_ranges(wp, wx, wy, len, None);
        for ri in r.ranges.iter().filter(|ri| ri.nx != 0) {
            for j in ri.px..ri.px + ri.nx {
                let Some(ch) = buf.get(j.wrapping_sub(wx) as usize) else {
                    continue;
                };
                tty_cursor(tty, (j as i64 - (*ctx).ox as i64) as u32, cy);
                tty_putn(tty, (ch as *const u8).cast(), 1, 1);
            }
        }
    }
}

/// Draw the text of display-panes-format on the first line of the pane (`xoff`, `yoff` and `sx`
/// are the visible part of the pane in tty cells), except where a floating pane covers it.
unsafe fn cmd_display_panes_draw_format(
    ctx: *mut cmd_display_panes_ctx,
    wp: *mut window_pane,
    xoff: u32,
    yoff: u32,
    sx: u32,
    gc: *const grid_cell,
) {
    unsafe {
        let c = (*ctx).c;
        let tty = &raw mut (*c).tty;
        let s = (*c).session;
        // The window row of the line (a status line at the top moves the window down in the tty).
        let top = if (*ctx).statustop != 0 {
            (*ctx).statuslines
        } else {
            0
        };
        let (Ok(px), Ok(py)) = (
            u32::try_from((*ctx).ox as i64 + xoff as i64),
            u32::try_from((*ctx).oy as i64 + yoff as i64 - top as i64),
        ) else {
            return;
        };

        let format = options_get_string_((*s).options, "display-panes-format");
        let expanded = format_single(null_mut(), &cstr_to_str(format), c, s, (*s).curw, wp);

        let mut screen = MaybeUninit::<screen>::uninit();
        let mut sctx = MaybeUninit::<screen_write_ctx>::uninit();
        screen_init(screen.as_mut_ptr(), sx, 1, 0);
        screen_write_start(sctx.as_mut_ptr(), screen.as_mut_ptr());
        // Keep the text of the first line of the pane under the format.
        let sc = &raw mut (*wp).base;
        screen_write_fast_copy(sctx.as_mut_ptr(), sc, 0, (*(*sc).grid).hsize, sx, 1);
        screen_write_cursormove(sctx.as_mut_ptr(), 0, 0, 0);
        format_draw(
            sctx.as_mut_ptr(),
            gc,
            sx,
            &cstr_to_str(expanded),
            null_mut(),
            0,
        );
        screen_write_stop(sctx.as_mut_ptr());
        free_(expanded);

        let r = window_visible_ranges(wp, px, py, sx, None);
        for ri in r.ranges.iter().filter(|ri| ri.nx != 0 && ri.px >= px) {
            tty_draw_line(
                tty,
                screen.as_mut_ptr(),
                ri.px - px,
                0,
                ri.nx,
                (ri.px as i64 - (*ctx).ox as i64) as u32,
                yoff,
                null(),
            );
        }
        screen_free(screen.as_mut_ptr());
    }
}

unsafe fn cmd_display_panes_draw_pane(ctx: *mut cmd_display_panes_ctx, wp: *mut window_pane) {
    unsafe {
        let c = (*ctx).c;
        let tty = &raw mut (*c).tty;
        let s = (*c).session;
        let oo = &*(*s).options;
        let w = (*wp).window;

        'out: {
            // The offsets are signed, so work in i32 (the sizes are small).
            let (pxoff, pyoff) = ((*wp).xoff, (*wp).yoff);
            let (psx, psy) = ((*wp).sx as i32, (*wp).sy as i32);
            let (ox, oy) = ((*ctx).ox, (*ctx).oy);
            let (csx, csy) = ((*ctx).sx as i32, (*ctx).sy as i32);
            if pxoff + psx <= ox || pxoff >= ox + csx || pyoff + psy <= oy || pyoff >= oy + csy {
                return;
            }

            let mut yoff: u32;
            let sy: u32;

            let xoff: u32;
            let sx: u32;
            if pxoff >= ox && pxoff + psx <= ox + csx {
                // All visible.
                xoff = (pxoff - ox) as u32;
                sx = (*wp).sx;
            } else if pxoff < ox && pxoff + psx > ox + csx {
                // Both left and right not visible.
                xoff = 0;
                sx = (*ctx).sx;
            } else if pxoff < ox {
                // Left not visible.
                xoff = 0;
                sx = (psx - (ox - pxoff)) as u32;
            } else {
                // Right not visible.
                xoff = (pxoff - ox) as u32;
                sx = (*wp).sx - xoff;
            }
            if pyoff >= oy && pyoff + psy <= oy + csy {
                // All visible.
                yoff = (pyoff - oy) as u32;
                sy = (*wp).sy;
            } else if pyoff < oy && pyoff + psy > oy + csy {
                // Both top and bottom not visible.
                yoff = 0;
                sy = (*ctx).sy;
            } else if pyoff < oy {
                // Top not visible.
                yoff = 0;
                sy = (psy - (oy - pyoff)) as u32;
            } else {
                // Bottom not visible.
                yoff = (pyoff - oy) as u32;
                sy = (*wp).sy - yoff;
            }

            if (*ctx).statustop != 0 {
                yoff += (*ctx).statuslines;
            }
            let mut px = sx / 2;
            let mut py = sy / 2;

            let mut pane = 0;
            if window_pane_index(wp, &raw mut pane) != 0 {
                fatalx("index not found");
            }
            let mut buf = [0i8; 16];
            let bufsize = 16;
            let mut len: usize = xsnprintf_!(&raw mut buf as _, bufsize, "{}", pane).unwrap();

            if (sx as usize) < len {
                return;
            }

            let colour: i32 = options_get_number___(oo, "display-panes-colour");
            let active_colour: i32 = options_get_number___(oo, "display-panes-active-colour");

            let mut fgc = GRID_DEFAULT_CELL;
            let mut bgc = GRID_DEFAULT_CELL;
            if (*w).active == wp {
                fgc.fg = active_colour;
                bgc.bg = active_colour;
            } else {
                fgc.fg = colour;
                bgc.bg = colour;
            }

            let mut lbuf = [0i8; 16];
            let llen: usize = if pane > 9 && pane < 35 {
                xsnprintf_!(
                    &raw mut lbuf as _,
                    bufsize,
                    "{}",
                    (b'a' as u32 + (pane - 10)) as u8 as char,
                )
                .unwrap()
            } else {
                0
            };

            if (sx as usize) < len * 6 || sy < 5 {
                tty_attributes(tty, &raw mut fgc, null());
                #[expect(clippy::int_plus_one)]
                if (sx as usize) >= len + llen + 1 {
                    len += llen + 1;
                    let mut cx = xoff + px - (len / 2) as u32;
                    let cy = yoff + py;
                    cmd_display_panes_put(ctx, wp, cx, cy, &buf_bytes(&buf, len));
                    cx += len as u32;
                    cmd_display_panes_put(ctx, wp, cx, cy, b" ");
                    cx += 1;
                    cmd_display_panes_put(ctx, wp, cx, cy, &buf_bytes(&lbuf, llen));
                } else {
                    let cx = xoff + px - (len / 2) as u32;
                    cmd_display_panes_put(ctx, wp, cx, yoff + py, &buf_bytes(&buf, len));
                }
                break 'out;
            }

            px -= (len * 3) as u32;
            py -= 2;

            tty_attributes(tty, &raw mut bgc, null());
            let mut ptr = &raw mut buf as *mut u8;
            while *ptr != b'\0' {
                if *ptr < b'0' || *ptr > b'9' {
                    ptr = ptr.add(1);
                    continue;
                }
                let idx = *ptr - b'0';

                for j in 0..5 {
                    for i in px..px + 5 {
                        if WINDOW_CLOCK_TABLE[idx as usize][j as usize][(i - px) as usize] == 0 {
                            continue;
                        }
                        cmd_display_panes_put(ctx, wp, xoff + i, yoff + py + j, b" ");
                    }
                }
                px += 6;
                ptr = ptr.add(1);
            }

            if sy <= 6 {
                break 'out;
            }
            cmd_display_panes_draw_format(ctx, wp, xoff, yoff, sx, &raw const fgc);
            if llen != 0 {
                tty_attributes(tty, &raw mut fgc, null());
                let cx = xoff + sx / 2 + len as u32 * 3 - llen as u32 - 1;
                cmd_display_panes_put(ctx, wp, cx, yoff + py + 5, &buf_bytes(&lbuf, llen));
            }
        }

        // out:
        tty_cursor(tty, 0, 0);
    }
}

unsafe fn cmd_display_panes_draw(c: *mut client, _data: *mut c_void) {
    unsafe {
        let s = (*c).session;
        let w: *mut window = (*(*s).curw).window;

        log_debug!(
            "{}: {} @{}",
            "cmd_display_panes_draw",
            _s((*c).name),
            (*w).id
        );

        let (mut ox, mut oy) = (0u32, 0u32);
        let mut ctx = cmd_display_panes_ctx {
            c,
            ox: 0,
            oy: 0,
            sx: 0,
            sy: 0,
            statuslines: 0,
            statustop: 0,
        };
        tty_window_offset(&raw mut (*c).tty, &raw mut ox, &raw mut oy, &raw mut ctx.sx, &raw mut ctx.sy);
        ctx.ox = ox as i32;
        ctx.oy = oy as i32;
        if options_get_number_((*s).options, "status-position") == 0 {
            let mut lines = status_line_size(c);
            if !(*c).message_string.is_null() || !(*c).prompt_string.is_null() {
                lines = if lines == 0 { 1 } else { lines };
            }
            ctx.statuslines = lines;
            ctx.statustop = 1;
        }

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if window_pane_is_visible(wp) {
                cmd_display_panes_draw_pane(&raw mut ctx, wp);
            }
        }
    }
}

unsafe fn cmd_display_panes_free(_c: *mut client, data: *mut c_void) {
    unsafe {
        let cdata = data as *mut cmd_display_panes_data;

        if !(*cdata).item.is_null() {
            cmdq_continue((*cdata).item);
        }
        args_make_commands_free((*cdata).state);
        free_(cdata);
    }
}

unsafe fn cmd_display_panes_key(c: *mut client, data: *mut c_void, event: *mut key_event) -> i32 {
    unsafe {
        let cdata = data as *mut cmd_display_panes_data;
        let item = (*cdata).item;
        let w = (*(*(*c).session).curw).window;

        let index: u32;
        let key: key_code;

        if (*event).key >= b'0' as _ && (*event).key <= b'9' as _ {
            index = ((*event).key - b'0' as u64) as u32;
        } else if ((*event).key & KEYC_MASK_MODIFIERS) == 0 {
            key = (*event).key & KEYC_MASK_KEY;
            if key >= b'a' as _ && key <= b'z' as _ {
                index = 10 + (key as u32 - b'a' as u32);
            } else {
                return -1;
            }
        } else {
            return -1;
        }

        let wp = window_pane_at_index(w, index);
        if wp.is_null() {
            return 1;
        }
        window_unzoom(w, 1);

        let mut expanded = format_nul!("%{}", (*wp).id);
        let mut error = null_mut();
        let cmdlist = args_make_commands((*cdata).state, 1, &raw mut expanded, &raw mut error);
        if cmdlist.is_null() {
            cmdq_append(c, cmdq_get_error(error).as_ptr());
            free_(error);
        } else if item.is_null() {
            let new_item = cmdq_get_command(cmdlist, null_mut());
            cmdq_append(c, new_item);
        } else {
            let new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
            cmdq_insert_after(item, new_item);
        }

        free_(expanded);
        1
    }
}

unsafe fn cmd_display_panes_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let tc = cmdq_get_target_client(item);
        let s = (*tc).session;
        let delay: u32;
        let mut cause = null_mut();
        let wait = !args_has(args, 'b');

        if (*tc).overlay_draw.is_some() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'd') {
            delay = args_strtonum(args, b'd', 0, u32::MAX as i64, &raw mut cause) as u32;
            if !cause.is_null() {
                cmdq_error!(item, "delay {}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            delay = options_get_number___(&*(*s).options, "display-panes-time");
        }

        let cdata = xcalloc_::<cmd_display_panes_data>(1).as_ptr();
        if wait {
            (*cdata).item = item;
        }
        (*cdata).state =
            args_make_commands_prepare(self_, item, 0, c!("select-pane -t \"%%%\""), wait, false);

        if args_has(args, 'N') {
            server_client_set_overlay(
                tc,
                delay,
                None,
                None,
                Some(cmd_display_panes_draw),
                None,
                Some(cmd_display_panes_free),
                None,
                cdata as _,
            );
        } else {
            server_client_set_overlay(
                tc,
                delay,
                None,
                None,
                Some(cmd_display_panes_draw),
                Some(cmd_display_panes_key),
                Some(cmd_display_panes_free),
                None,
                cdata as _,
            );
        }

        if !wait {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        cmd_retval::CMD_RETURN_WAIT
    }
}
