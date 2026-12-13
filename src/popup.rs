// Copyright (c) 2020 Nicholas Marriott <nicholas.marriott@gmail.com>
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

//! The popup. A popup is in the table of popups and is used by its ID. The unsafe code that is left
//! is in two items that carry `#[expect(unsafe_code)]` and the reason: the parse of the output of
//! the job and the input parser, which take pointers of the screen and of the palette of the popup.
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::rc::Rc;

use crate::menu_::menu_style_cell;
use crate::options_::{OptionsOwner, options_read};
use crate::*;

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    pub struct popup_flag : i32 {
        const POPUP_CLOSEEXIT = 0x1;
        const POPUP_CLOSEEXITZERO = 0x2;
        const POPUP_CLOSEANYKEY = 0x4;
    }
}

/// What runs when a popup closes, with the status of its job. It runs once.
pub type PopupCloseCb = Box<dyn FnOnce(i32)>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum dragging_state {
    Off,
    Move,
    Size,
}

/// The popup of a client. The overlay of the client holds the ID of the entry in
/// `ServerState.popups`. The entry is boxed, so the screen and the palette stay where they are:
/// the input context and the callbacks of the tty hold pointers to them until the popup is freed.
pub struct popup_data {
    /// The client holds a reference to the popup, and the popup holds one to the client.
    pub c: Held<ClientId>,
    pub item: Option<CmdqItemId>,
    pub flags: popup_flag,
    pub title: Option<Vec<u8>>,

    pub style: Option<Vec<u8>>,
    pub border_style: Option<Vec<u8>>,
    pub border_cell: grid_cell,
    pub border_lines: box_lines,

    pub s: screen,
    pub defaults: grid_cell,
    pub palette: colour_palette,

    /// The program of the popup; none when it has ended (or did not start).
    pub job: Option<JobId>,
    pub ictx: Option<Box<input_ctx>>,
    pub status: i32,
    pub cb: Option<PopupCloseCb>,

    // Current position and size
    pub px: u32,
    pub py: u32,
    pub sx: u32,
    pub sy: u32,

    // Preferred position and size
    pub ppx: u32,
    pub ppy: u32,
    pub psx: u32,
    pub psy: u32,

    pub dragging: dragging_state,
    pub dx: u32,
    pub dy: u32,
}

/// What a popup does as the overlay of a client.
pub static POPUP_OVERLAY: overlay_ops = overlay_ops {
    check: popup_check_cb,
    mode: popup_mode_cb,
    draw: popup_draw_cb,
    key: popup_key_cb,
    free: popup_free_cb,
    resize: popup_resize_cb,
};

fn popup_with<R>(id: PopupId, f: impl FnOnce(&popup_data) -> R) -> Option<R> {
    with_state(|st| st.popups.with(id, f))
}

fn popup_with_mut<R>(id: PopupId, f: impl FnOnce(&mut popup_data) -> R) -> Option<R> {
    with_state(|st| st.popups.with_mut(id, f))
}

/// Redraw the overlay of the client of a popup. A popup that is gone is not redrawn. No client is
/// in a scope of the table when this runs: a command of the tty, which has its client, calls
/// `popup_redraw_in`.
pub fn popup_redraw(id: PopupId) {
    let Some(c) = popup_with(id, |pd| pd.c.id()) else {
        return;
    };
    with_state(|st| {
        st.clients
            .with_mut_any(c, |c| c.flags |= client_flag::REDRAWOVERLAY)
    });
}

/// Redraw the overlay of a client that a command of the tty draws to, if the client is the one of
/// the popup (`popup_set_client` found that it is).
pub fn popup_redraw_in(id: PopupId, c: &mut client) {
    if popup_with(id, |pd| pd.c.id()) == Some(ClientId(c.id)) {
        c.flags |= client_flag::REDRAWOVERLAY;
    }
}

/// Fit the context to the client if the client is the one of the popup: 1 if it is, 0 if it is
/// not (or the popup is gone).
pub fn popup_set_client(id: PopupId, ttyctx: &mut tty_ctx, c: &client) -> i32 {
    let Some((pc, px, py, border_lines)) =
        popup_with(id, |pd| (pd.c.id(), pd.px, pd.py, pd.border_lines))
    else {
        return 0;
    };

    if pc != ClientId(c.id) {
        return 0;
    }
    if c.flags.intersects(client_flag::REDRAWOVERLAY) {
        return 0;
    }

    ttyctx.wox = 0;
    ttyctx.woy = 0;
    ttyctx.wsx = c.tty.sx;
    ttyctx.wsy = c.tty.sy;

    if border_lines == box_lines::BOX_LINES_NONE {
        ttyctx.xoff = px;
        ttyctx.rxoff = px;
        ttyctx.yoff = py;
        ttyctx.ryoff = py;
    } else {
        ttyctx.xoff = px + 1;
        ttyctx.rxoff = px + 1;
        ttyctx.yoff = py + 1;
        ttyctx.ryoff = py + 1;
    }

    1
}

/// Set up the `tty_ctx` of a write to the popup `id` (the target of the context). A popup that is
/// gone changes nothing.
pub fn popup_init_ttyctx(id: PopupId, ttyctx: &mut tty_ctx) {
    // The palette stays in the box of the popup while the job of the popup writes.
    let Some((defaults, palette)) = popup_with(id, |pd| (pd.defaults, &raw const pd.palette))
    else {
        return;
    };

    ttyctx.defaults = defaults;
    ttyctx.flags &= !tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
    ttyctx.style_ctx.defaults = &raw const ttyctx.defaults;
    ttyctx.style_ctx.palette = palette;
    ttyctx.target = TtyTarget::Popup(id);
}

/// The screen of a popup and the place of its cursor on the terminal.
fn popup_mode_cb(id: PopupId) -> Option<(*mut screen, u32, u32)> {
    popup_with_mut(id, |pd| {
        let border = u32::from(pd.border_lines != box_lines::BOX_LINES_NONE);
        (
            &raw mut pd.s,
            pd.px + border + pd.s.cx,
            pd.py + border + pd.s.cy,
        )
    })
}

/// Return parts of the input range which are not obstructed by the popup.
fn popup_check_cb(id: PopupId, px: u32, py: u32, nx: u32, r: &mut visible_ranges) {
    let found = popup_with(id, |pd| {
        server_client_overlay_range(pd.px, pd.py, pd.sx, pd.sy, px, py, nx, r);
    });
    if found.is_none() {
        // No popup: nothing is hidden.
        r.ranges.clear();
        r.ranges.push(visible_range { px, nx });
    }
}

/// Evaluate the styles of the popup again, so they follow the options.
fn popup_reapply_styles(id: PopupId) {
    let Some((c, style, border_style)) = popup_with(id, |pd| {
        (pd.c.id(), pd.style.clone(), pd.border_style.clone())
    }) else {
        return;
    };
    let Some(s) = with_client(c, client_session_id).flatten() else {
        return;
    };
    let wl = session_curw(s);
    let Some(w) = wl.and_then(winlink_window) else {
        return;
    };

    let mut ft = FormatTree::new(Some(c), None, FORMAT_NONE, format_flags::empty());
    ft.defaults(Some(c), Some(s), wl, None);
    let source = OptionsSource::Window(w);
    let defaults = menu_style_cell(source, &mut ft, style.as_deref(), c"popup-style");
    let border_cell = menu_style_cell(
        source,
        &mut ft,
        border_style.as_deref(),
        c"popup-border-style",
    );
    drop(ft);
    popup_with_mut(id, |pd| {
        if let Some(gc) = defaults {
            pd.defaults = gc;
        }
        pd.defaults.attr = grid_attr::empty();
        if let Some(gc) = border_cell {
            pd.border_cell = gc;
        }
        pd.border_cell.attr = grid_attr::empty();
    });
}

fn popup_draw_cb(c: ClientId, id: PopupId) {
    popup_reapply_styles(id);

    // Compose the popup (its border, its title and its screen) on a temporary screen, with the
    // popup in a scope of the table. The drawing to the tty is after the scope, because it asks
    // the overlay of the client for the ranges that are visible.
    let composed = popup_with_mut(id, |pd| {
        let mut s = screen_new(pd.sx, pd.sy, 0);
        if let Some(pd_hl) = pd.s.hyperlinks {
            if let Some(old) = s.hyperlinks {
                hyperlinks_free(old);
            }
            s.hyperlinks = Some(hyperlinks_copy(pd_hl));
        }
        {
            let mut writer = ScreenWriter::start(&mut s);
            let mut out = writer.draw();
            out.clearscreen(8);

            if pd.border_lines == box_lines::BOX_LINES_NONE {
                out.cursormove(0, 0);
                out.fast_copy(&mut pd.s, 0, 0, pd.sx, pd.sy);
            } else if pd.sx > 2 && pd.sy > 2 {
                out.box_(
                    pd.sx,
                    pd.sy,
                    pd.border_lines,
                    Some(&pd.border_cell),
                    pd.title.as_deref(),
                );
                out.cursormove(1, 1);
                out.fast_copy(&mut pd.s, 0, 0, pd.sx - 2, pd.sy - 2);
            }
        }

        let mut defaults = pd.defaults;
        if defaults.fg == 8 {
            defaults.fg = pd.palette.fg;
        }
        if defaults.bg == 8 {
            defaults.bg = pd.palette.bg;
        }
        (s, defaults, pd.px, pd.py, pd.sx, pd.sy)
    });
    let Some((mut s, defaults, px, py, sx, sy)) = composed else {
        return;
    };

    let palette = popup_with(id, |pd| &raw const pd.palette);
    let client_in_table = with_client(c, |_| ()).is_some();
    let Some(palette) = palette.filter(|_| client_in_table) else {
        screen_free(&mut s);
        return;
    };
    let style_ctx = tty_style_ctx {
        defaults: &raw const defaults,
        palette,
        dim: 0,
        hyperlinks: s.hyperlinks,
    };

    // The popup draws its own cells: nothing hides them.
    popup_set_overlay_clip(c, false);
    // The tty is drawn in a scope of the table of clients, as the draw of the scene does: the tty
    // code reaches no other server code than the overlay check of the popup, which finds the popup
    // by its ID (the table of popups, not of clients). The palette is in the box of the popup,
    // which stays while it draws.
    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            for i in 0..sy {
                tty_draw_line_visible(&mut cl.tty, &s, 0, i, sx, px, py + i, Some(&style_ctx));
            }
        })
    });
    popup_set_overlay_clip(c, true);
    screen_free(&mut s);
}

/// Turn the clip of the overlay of a client on or off: the popup turns it off while it draws its
/// own cells and while it parses the output of its job. A client that is gone is not changed.
fn popup_set_overlay_clip(c: ClientId, clip: bool) {
    with_state(|st| st.clients.with_mut_any(c, |c| c.overlay_clip = clip));
}

fn popup_free_cb(_c: ClientId, id: PopupId) {
    let Some((cb, status, item)) = popup_with_mut(id, |pd| (pd.cb.take(), pd.status, pd.item))
    else {
        return;
    };

    if let Some(cb) = cb {
        cb(status);
    }

    if let Some(item) = item {
        if let Some(client) = cmdq_get_client_id(item) {
            with_state(|st| {
                st.clients.with_mut_any(client, |cl| {
                    if cl.session.is_none() {
                        cl.retval = status;
                    }
                })
            });
        }
        cmdq_continue_id(item);
    }

    popup_free(id);
}

/// Free a popup that is not (or no longer) the overlay of a client.
fn popup_free(id: PopupId) {
    if let Some(pd) = with_state(|st| st.popups.remove(id)) {
        popup_free_data(std::cell::RefCell::into_inner(*pd));
    }
}

/// Free the data of a popup that is out of the table: the reference to the client goes first, then
/// the job and the input context, then the screen and the palette.
fn popup_free_data(pd: popup_data) {
    let popup_data {
        c,
        job,
        ictx,
        mut s,
        mut palette,
        ..
    } = pd;
    c.release("popup_free");

    if let Some(job) = job {
        job_free_id(job);
    }
    drop(ictx);

    screen_free(&mut s);
    colour_palette_free(Some(&mut palette));
}

fn popup_resize_cb(id: PopupId) {
    let Some(c) = popup_with(id, |pd| pd.c.id()) else {
        return;
    };
    let Some((tsx, tsy)) = with_client(c, |cl| (cl.tty.sx, cl.tty.sy)) else {
        return;
    };
    let job = popup_with_mut(id, |pd| {
        // Adjust position and size
        pd.sy = pd.psy.min(tsy);
        pd.sx = pd.psx.min(tsx);

        pd.py = if pd.ppy + pd.sy > tsy {
            tsy - pd.sy
        } else {
            pd.ppy
        };

        pd.px = if pd.ppx + pd.sx > tsx {
            tsx - pd.sx
        } else {
            pd.ppx
        };

        // Avoid zero size screens
        if pd.border_lines == box_lines::BOX_LINES_NONE {
            screen_resize(&mut pd.s, pd.sx, pd.sy, false);
            pd.job.map(|job| (job, pd.sx, pd.sy))
        } else if pd.sx > 2 && pd.sy > 2 {
            screen_resize(&mut pd.s, pd.sx - 2, pd.sy - 2, false);
            pd.job.map(|job| (job, pd.sx - 2, pd.sy - 2))
        } else {
            None
        }
    })
    .flatten();
    if let Some((job, sx, sy)) = job {
        job_resize_id(job, sx, sy);
    }
}

/// What a drag of the mouse changed in a popup: the program of the popup is told the new size, and
/// the client is redrawn.
struct DragStep {
    resize: Option<(JobId, u32, u32)>,
    redraw: bool,
}

fn popup_handle_drag(pd: &mut popup_data, tsx: u32, tsy: u32, m: &mouse_event) -> DragStep {
    let mut step = DragStep {
        resize: None,
        redraw: false,
    };
    let px: u32;
    let py: u32;

    if !MOUSE_DRAG(m.b) {
        pd.dragging = dragging_state::Off;
    } else if pd.dragging == dragging_state::Move {
        if m.x < pd.dx {
            px = 0;
        } else if m.x - pd.dx + pd.sx > tsx {
            px = tsx - pd.sx;
        } else {
            px = m.x - pd.dx;
        }
        if m.y < pd.dy {
            py = 0;
        } else if m.y - pd.dy + pd.sy > tsy {
            py = tsy - pd.sy;
        } else {
            py = m.y - pd.dy;
        }
        pd.px = px;
        pd.py = py;
        pd.dx = m.x - pd.px;
        pd.dy = m.y - pd.py;
        pd.ppx = px;
        pd.ppy = py;
        step.redraw = true;
    } else if pd.dragging == dragging_state::Size {
        if pd.border_lines == box_lines::BOX_LINES_NONE {
            if m.x < pd.px + 1 {
                return step;
            }
            if m.y < pd.py + 1 {
                return step;
            }
        } else {
            if m.x < pd.px + 3 {
                return step;
            }
            if m.y < pd.py + 3 {
                return step;
            }
        }
        pd.sx = m.x - pd.px;
        pd.sy = m.y - pd.py;
        pd.psx = pd.sx;
        pd.psy = pd.sy;

        if pd.border_lines == box_lines::BOX_LINES_NONE {
            screen_resize(&mut pd.s, pd.sx, pd.sy, false);
            step.resize = pd.job.map(|job| (job, pd.sx, pd.sy));
        } else {
            screen_resize(&mut pd.s, pd.sx - 2, pd.sy - 2, false);
            step.resize = pd.job.map(|job| (job, pd.sx - 2, pd.sy - 2));
        }
        step.redraw = true;
    }
    step
}

/// What a key or a mouse event does to a popup.
enum PopupKey {
    /// The popup closes.
    Close,
    /// The popup used the event, or it is not for the popup.
    Done,
    /// A drag moved or resized the popup.
    Drag(DragStep),
    /// The program of the popup gets the bytes of a mouse event.
    Mouse(JobId, Vec<u8>),
}

fn popup_key_step(pd: &mut popup_data, tsx: u32, tsy: u32, event: &key_event) -> PopupKey {
    #[derive(Copy, Clone, Eq, PartialEq)]
    enum Border {
        None,
        Left,
        Right,
        Top,
        Bottom,
    }
    let m = &event.m;
    let mut border = Border::None;

    if KEYC_IS_MOUSE(event.key) {
        if pd.dragging != dragging_state::Off {
            return PopupKey::Drag(popup_handle_drag(pd, tsx, tsy, m));
        }
        if m.x < pd.px || m.x > pd.px + pd.sx - 1 || m.y < pd.py || m.y > pd.py + pd.sy - 1 {
            return PopupKey::Done;
        }
        if pd.border_lines != box_lines::BOX_LINES_NONE {
            if m.x == pd.px {
                border = Border::Left;
            } else if m.x == pd.px + pd.sx - 1 {
                border = Border::Right;
            } else if m.y == pd.py {
                border = Border::Top;
            } else if m.y == pd.py + pd.sy - 1 {
                border = Border::Bottom;
            }
        }
        if (m.b & MOUSE_MASK_MODIFIERS) == 0
            && MOUSE_BUTTONS(m.b) == MOUSE_BUTTON_3
            && (border == Border::Left || border == Border::Top)
        {
            return PopupKey::Done;
        }
        if ((m.b & MOUSE_MASK_MODIFIERS) == MOUSE_MASK_META)
            || (border != Border::None && !MOUSE_DRAG(m.lb))
        {
            if !MOUSE_DRAG(m.b) {
                return PopupKey::Done;
            }
            if MOUSE_BUTTONS(m.lb) == MOUSE_BUTTON_1 {
                pd.dragging = dragging_state::Move;
            } else if MOUSE_BUTTONS(m.lb) == MOUSE_BUTTON_3 {
                pd.dragging = dragging_state::Size;
            }
            pd.dx = m.lx - pd.px;
            pd.dy = m.ly - pd.py;
            return PopupKey::Done;
        }
    }
    if (!pd
        .flags
        .intersects(popup_flag::POPUP_CLOSEEXIT | popup_flag::POPUP_CLOSEEXITZERO)
        || pd.job.is_none())
        && (event.key == b'\x1b' as u64 || event.key == (b'c' as u64 | KEYC_CTRL))
    {
        return PopupKey::Close;
    }
    if pd.job.is_none()
        && pd.flags.intersects(popup_flag::POPUP_CLOSEANYKEY)
        && !KEYC_IS_MOUSE(event.key)
        && !KEYC_IS_PASTE(event.key)
    {
        return PopupKey::Close;
    }
    if let Some(job) = pd.job {
        if KEYC_IS_MOUSE(event.key) {
            // Inside the popup, checked already, but on the border when a drag
            // that started inside goes over it: C wraps the coordinates then.
            let (px, py) = if pd.border_lines == box_lines::BOX_LINES_NONE {
                (m.x.wrapping_sub(pd.px), m.y.wrapping_sub(pd.py))
            } else {
                (
                    m.x.wrapping_sub(pd.px).wrapping_sub(1),
                    m.y.wrapping_sub(pd.py).wrapping_sub(1),
                )
            };
            return input_key_get_mouse(pd.s.mode, m, px, py)
                .map_or(PopupKey::Done, |bytes| PopupKey::Mouse(job, bytes));
        }
        // The bytes of the key depend on the mode of the screen of the popup.
        job_send_key(job, &pd.s, event.key);
    }
    PopupKey::Done
}

/// Handle a key or a mouse event for the popup; it gives true when the popup is to be closed.
fn popup_key_cb(c: ClientId, id: PopupId, event: &key_event) -> bool {
    let Some((tsx, tsy)) = with_client(c, |cl| (cl.tty.sx, cl.tty.sy)) else {
        return false;
    };
    let Some(step) = popup_with_mut(id, |pd| popup_key_step(pd, tsx, tsy, event)) else {
        return false;
    };
    match step {
        PopupKey::Close => return true,
        PopupKey::Done => (),
        PopupKey::Drag(drag) => {
            if let Some((job, sx, sy)) = drag.resize {
                job_resize_id(job, sx, sy);
            }
            if drag.redraw {
                server_redraw_client_id(c);
            }
        }
        PopupKey::Mouse(job, bytes) => job_write_id(job, &bytes),
    }
    false
}

/// What the job of a popup does: its output is parsed to the screen of the popup, and its end
/// sets the status of the popup and closes it if the flags say so.
struct PopupJobHandler {
    popup: PopupId,
}

impl JobHandler for PopupJobHandler {
    #[expect(
        unsafe_code,
        reason = "input_parse_screen takes the screen of the popup as a pointer"
    )]
    fn update(&self, job: JobId) {
        let data = job_take_output_id(job);
        if data.is_empty() {
            return;
        }
        let Some((c, s)) = popup_with_mut(self.popup, |pd| (pd.c.id(), &raw mut pd.s)) else {
            return;
        };
        popup_set_overlay_clip(c, false);
        // SAFETY: `s` is the screen of the popup in the table, which stays where it is until the
        // popup is freed. The parse reaches the tty through the callbacks of the popup and the
        // screen of the popup, and no scope of the table is open here. The context finds the
        // popup by its ID.
        unsafe {
            input_parse_screen(
                InputOwner::Popup(self.popup),
                s,
                WriteTarget::Popup(self.popup),
                &data,
            );
        }
        popup_set_overlay_clip(c, true);
    }

    fn complete(&self, job: JobId) {
        let status = job_status_id(job);
        let closed = popup_with_mut(self.popup, |pd| {
            if WIFEXITED(status) {
                pd.status = WEXITSTATUS(status);
            } else if WIFSIGNALED(status) {
                pd.status = WTERMSIG(status);
            } else {
                pd.status = 0;
            }
            pd.job = None;

            let close = pd.flags.intersects(popup_flag::POPUP_CLOSEEXIT)
                || (pd.flags.intersects(popup_flag::POPUP_CLOSEEXITZERO) && pd.status == 0);
            close.then(|| pd.c.id())
        })
        .flatten();
        if let Some(c) = closed {
            server_client_clear_overlay(c);
        }
    }
}

/// The ID of the popup that the client shows, if the overlay of the client is a popup.
fn popup_id_of(c: ClientId) -> Option<PopupId> {
    with_client(c, |cl| {
        cl.overlay
            .filter(|(ops, _)| std::ptr::eq(*ops, &POPUP_OVERLAY))
            .map(|(_, id)| id)
    })
    .flatten()
}

/// Does the client have a popup?
pub fn popup_present(c: ClientId) -> bool {
    popup_id_of(c).is_some()
}

/// Change the popup of the client. A `None` title or style is not changed, nor is a default line
/// type or `None` flags.
pub fn popup_modify(
    c: ClientId,
    title: Option<&[u8]>,
    style: Option<&[u8]>,
    border_style: Option<&[u8]>,
    lines: box_lines,
    flags: Option<popup_flag>,
) {
    let Some(id) = popup_id_of(c) else {
        return;
    };
    let resize = popup_with_mut(id, |pd| {
        let mut sytmp = STYLE_DEFAULT;
        let mut resize = None;

        if let Some(title) = title {
            pd.title = Some(title.to_vec());
        }
        if let Some(border_style) = border_style {
            pd.border_style = Some(border_style.to_vec());
            style_set(&mut sytmp, &pd.border_cell);
            if style_parse(&mut sytmp, &pd.border_cell, border_style).is_ok() {
                pd.border_cell.fg = sytmp.gc.fg;
                pd.border_cell.bg = sytmp.gc.bg;
            }
        }
        if let Some(style) = style {
            pd.style = Some(style.to_vec());
            style_set(&mut sytmp, &pd.defaults);
            if style_parse(&mut sytmp, &pd.defaults, style).is_ok() {
                pd.defaults.fg = sytmp.gc.fg;
                pd.defaults.bg = sytmp.gc.bg;
            }
        }
        if lines != box_lines::BOX_LINES_DEFAULT {
            if lines == box_lines::BOX_LINES_NONE && pd.border_lines != lines {
                screen_resize(&mut pd.s, pd.sx, pd.sy, true);
                resize = pd.job.map(|job| (job, pd.sx, pd.sy));
            } else if pd.border_lines == box_lines::BOX_LINES_NONE && pd.border_lines != lines {
                // A popup with no border can be 1 cell wide: keep the screen at 1 cell.
                let sx = pd.sx.saturating_sub(2).max(1);
                let sy = pd.sy.saturating_sub(2).max(1);
                screen_resize(&mut pd.s, sx, sy, true);
                resize = pd.job.map(|job| (job, sx, sy));
            }
            pd.border_lines = lines;
        }
        if let Some(flags) = flags {
            pd.flags = flags;
        }
        resize
    });
    if let Some(Some((job, sx, sy))) = resize {
        job_resize_id(job, sx, sy);
    }
    if lines != box_lines::BOX_LINES_DEFAULT {
        // `tty_resize` changes the terminal of that client only.
        with_state(|st| st.clients.with_mut_any(c, |cl| tty_resize(&mut cl.tty)));
    }

    server_redraw_client_id(c);
}

/// What a new popup runs: the command for the shell (or none: then it runs `argv`), the
/// variables to add to the environment, and the directory.
pub struct PopupLaunch {
    pub env: Option<Environ>,
    pub cmd: Option<Vec<u8>>,
    pub argv: Vec<Vec<u8>>,
    pub cwd: Vec<u8>,
}

/// Show a popup on a client that runs a program in it. It gives false, and shows nothing, if the
/// popup does not fit on the client or the program does not start. `item` waits for the popup to
/// close, and `cb` runs with the status of the program when it does.
#[expect(
    unsafe_code,
    reason = "input_init takes the palette of the popup as a pointer"
)]
pub fn popup_display(
    flags: popup_flag,
    mut lines: box_lines,
    item: Option<CmdqItemId>,
    px: c_uint,
    py: c_uint,
    sx: c_uint,
    sy: c_uint,
    launch: &PopupLaunch,
    title: Option<&[u8]>,
    cid: ClientId,
    sid: Option<SessionId>,
    style: Option<&[u8]>,
    border_style: Option<&[u8]>,
    cb: Option<PopupCloseCb>,
) -> bool {
    let w = match sid {
        Some(sid) => session_curw(sid),
        None => with_client(cid, client_session_id)
            .flatten()
            .and_then(session_curw),
    }
    .and_then(winlink_window);
    let Some(w) = w else {
        return false;
    };
    let source = OptionsSource::Window(w);

    lines = if lines == box_lines::BOX_LINES_DEFAULT {
        source
            .number("popup-border-lines")
            .and_then(|n| box_lines::try_from(n as i32).ok())
            .unwrap_or(box_lines::BOX_LINES_ROUNDED) // TODO
    } else {
        lines
    };

    let (jx, jy) = if lines == box_lines::BOX_LINES_NONE {
        if sx < 1 || sy < 1 {
            return false;
        }
        (sx, sy)
    } else {
        if sx < 3 || sy < 3 {
            return false;
        }
        (sx - 2, sy - 2)
    };

    match with_client(cid, |cl| (cl.tty.sx, cl.tty.sy)) {
        Some((tsx, tsy)) if tsx >= sx && tsy >= sy => (),
        _ => return false,
    }

    // The styles are not expanded: there is no format tree for the target.
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
    let mut border_cell = menu_style_cell(source, &mut ft, border_style, c"popup-border-style")
        .unwrap_or(GRID_DEFAULT_CELL);
    border_cell.attr = grid_attr::empty();
    let mut defaults =
        menu_style_cell(source, &mut ft, style, c"popup-style").unwrap_or(GRID_DEFAULT_CELL);
    defaults.attr = grid_attr::empty();
    drop(ft);

    let mut scr = screen_new(jx, jy, 0);
    let mut palette = colour_palette_init();
    screen_set_default_cursor(&mut scr, OptionsOwner::GlobalWindow);
    options_read(&[OptionsOwner::GlobalWindow], |sets| {
        colour_palette_from_option(Some(&mut palette), sets[0]);
    });

    let id = take_next_popup_id();
    let mut pd = Box::new(popup_data {
        c: Held::new(cid, "popup_display"),
        item,
        flags,
        title: title.map(<[u8]>::to_vec),
        style: style.map(<[u8]>::to_vec),
        border_style: border_style.map(<[u8]>::to_vec),
        border_cell,
        border_lines: lines,
        s: scr,
        defaults,
        palette,
        job: None,
        ictx: None,
        status: 128 + SIGHUP,
        cb,
        px,
        py,
        sx,
        sy,
        ppx: px,
        ppy: py,
        psx: sx,
        psy: sy,
        dragging: dragging_state::Off,
        dx: 0,
        dy: 0,
    });

    let spec = JobSpec {
        cmd: launch.cmd.as_deref(),
        argv: &launch.argv,
        env: launch.env.as_ref(),
        session: sid,
        cwd: Some(&launch.cwd),
        flags: job_flag::JOB_NOWAIT
            | job_flag::JOB_PTY
            | job_flag::JOB_KEEPWRITE
            | job_flag::JOB_DEFAULTSHELL,
        sx: jx as i32,
        sy: jy as i32,
    };
    let Some(job) = job_start(&spec, Rc::new(PopupJobHandler { popup: id })) else {
        popup_free_data(*pd);
        return false;
    };
    pd.job = Some(job);
    // The popup moves into the box of the table here: the pointer to the palette is made after
    // that, and the box stays where it is until `popup_free_data` frees the context first.
    with_state(|st| st.popups.insert(id, pd, 0));
    let palette = with_state(|st| st.popups.with_mut(id, |pd| &raw mut pd.palette));
    if let Some(palette) = palette {
        // SAFETY: the palette is in the box of the popup, which stays where it is until
        // `popup_free_data` frees the context first.
        let ictx = unsafe { input_init(palette, InputOwner::Popup(id)) };
        with_state(|st| st.popups.with_mut(id, |pd| pd.ictx = Some(ictx)));
    }
    server_client_set_overlay(cid, &POPUP_OVERLAY, id);
    true
}
