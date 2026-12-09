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
use crate::format_ptr::OptionsSource;
use crate::menu_::menu_style_cell;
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

    pub job: *mut job,
    pub ictx: *mut input_ctx,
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

/// The pointer of a popup, null if there is none (adapter for the callbacks of the tty and of the
/// job, which hold a pointer or draw through one). The entry is boxed, so the pointer is valid
/// until `popup_free` removes it.
fn popup_ptr(id: PopupId) -> *mut popup_data {
    with_state(|st| st.popups.find(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// The pointer of the client of a popup, null if its entry is gone (the client entry lives until
/// the client is freed, and the popup holds a reference).
fn popup_client_ptr(pd: &popup_data) -> *mut client {
    client_ptr_any(pd.c.id())
}

pub unsafe fn popup_redraw_cb(ttyctx: *const tty_ctx) {
    // SAFETY: `arg` is the popup that `popup_init_ctx_cb` set, which is in the table while its job
    // writes; the client is valid because the popup holds a reference to it.
    unsafe {
        let pd = (*ttyctx).arg.cast::<popup_data>();
        (*popup_client_ptr(&*pd)).flags |= client_flag::REDRAWOVERLAY;
    }
}

pub unsafe fn popup_set_client_cb(ttyctx: *mut tty_ctx, c: *mut client) -> i32 {
    // SAFETY: as `popup_redraw_cb`; `c` is a client of the table.
    unsafe {
        let pd = (*ttyctx).arg.cast::<popup_data>();
        let pc = popup_client_ptr(&*pd);

        if c != pc {
            return 0;
        }
        if (*pc).flags.intersects(client_flag::REDRAWOVERLAY) {
            return 0;
        }

        (*ttyctx).wox = 0;
        (*ttyctx).woy = 0;
        (*ttyctx).wsx = (*c).tty.sx;
        (*ttyctx).wsy = (*c).tty.sy;

        if (*pd).border_lines == box_lines::BOX_LINES_NONE {
            (*ttyctx).xoff = (*pd).px;
            (*ttyctx).rxoff = (*pd).px;
            (*ttyctx).yoff = (*pd).py;
            (*ttyctx).ryoff = (*pd).py;
        } else {
            (*ttyctx).xoff = (*pd).px + 1;
            (*ttyctx).rxoff = (*pd).px + 1;
            (*ttyctx).yoff = (*pd).py + 1;
            (*ttyctx).ryoff = (*pd).py + 1;
        }

        1
    }
}

pub unsafe fn popup_init_ctx_cb(ctx: *mut screen_write_ctx, ttyctx: *mut tty_ctx) {
    // SAFETY: as `popup_redraw_cb`.
    unsafe {
        let pd = (*ctx).arg.cast::<popup_data>();

        memcpy__(&raw mut (*ttyctx).defaults, &raw const (*pd).defaults);
        (*ttyctx).flags &= !tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        (*ttyctx).style_ctx.defaults = &raw const (*ttyctx).defaults;
        (*ttyctx).style_ctx.palette = &raw const (*pd).palette;
        (*ttyctx).redraw_cb = Some(popup_redraw_cb);
        (*ttyctx).set_client_cb = Some(popup_set_client_cb);
        (*ttyctx).arg = pd.cast();
    }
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
    let Some(s) = client_fields::with_client(c, client_session_id).flatten() else {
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

    let pd = popup_ptr(id);
    let c = client_ptr_any(c);
    if pd.is_null() || c.is_null() {
        return;
    }
    // SAFETY: `pd` is the popup in the table and `c` is its client. Nothing here frees either:
    // the code that draws and the writes of the screen reach no other server code, and the
    // popup is not in a scope of the table. The temporary screen is made, used and freed here.
    unsafe {
        let tty = &mut (*c).tty;
        let mut s = MaybeUninit::<screen>::uninit();
        let mut ctx = MaybeUninit::<screen_write_ctx>::uninit();
        let (px, py) = ((*pd).px, (*pd).py);
        let mut defaults = MaybeUninit::<grid_cell>::uninit();
        let defaults = defaults.as_mut_ptr();

        screen_init(s.as_mut_ptr(), (*pd).sx, (*pd).sy, 0);
        if let Some(pd_hl) = (*pd).s.hyperlinks {
            if let Some(old) = (*s.as_ptr()).hyperlinks {
                hyperlinks_free(old);
            }
            (*s.as_mut_ptr()).hyperlinks = Some(hyperlinks_copy(pd_hl));
        }
        screen_write_start(ctx.as_mut_ptr(), s.as_mut_ptr());
        screen_write_clearscreen(ctx.as_mut_ptr(), 8);

        if (*pd).border_lines == box_lines::BOX_LINES_NONE {
            screen_write_cursormove(ctx.as_mut_ptr(), 0, 0, 0);
            screen_write_fast_copy(ctx.as_mut_ptr(), &raw mut (*pd).s, 0, 0, (*pd).sx, (*pd).sy);
        } else if (*pd).sx > 2 && (*pd).sy > 2 {
            screen_write_box(
                ctx.as_mut_ptr(),
                (*pd).sx,
                (*pd).sy,
                (*pd).border_lines,
                &(*pd).border_cell,
                None,
            );
            if let Some(title) = (*pd).title.as_deref() {
                crate::format_ptr::screen_write_box_title(
                    ctx.as_mut_ptr(),
                    (*pd).sx,
                    Some(&(*pd).border_cell),
                    title,
                );
            }
            screen_write_cursormove(ctx.as_mut_ptr(), 1, 1, 0);
            screen_write_fast_copy(
                ctx.as_mut_ptr(),
                &raw mut (*pd).s,
                0,
                0,
                (*pd).sx - 2,
                (*pd).sy - 2,
            );
        }
        screen_write_stop(ctx.as_mut_ptr());

        memcpy__(defaults, &raw const (*pd).defaults);
        if (*defaults).fg == 8 {
            (*defaults).fg = (*pd).palette.fg;
        }
        if (*defaults).bg == 8 {
            (*defaults).bg = (*pd).palette.bg;
        }
        let style_ctx = tty_style_ctx {
            defaults,
            palette: &raw const (*pd).palette,
            dim: 0,
            hyperlinks: (*s.as_ptr()).hyperlinks,
        };

        // The popup draws its own cells: nothing hides them.
        (*c).overlay_clip = false;
        for i in 0..(*pd).sy {
            tty_draw_line_visible(
                tty,
                s.as_mut_ptr(),
                0,
                i,
                (*pd).sx,
                px,
                py + i,
                &raw const style_ctx,
            );
        }

        screen_free(&mut *s.as_mut_ptr());
        (*c).overlay_clip = true;
    }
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
                    if cl.session.is_null() {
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
        popup_free_data(pd);
    }
}

/// Free the data of a popup that is out of the table: the reference to the client goes first, then
/// the job and the input context, then the screen and the palette.
fn popup_free_data(pd: Box<popup_data>) {
    let popup_data {
        c,
        job,
        ictx,
        mut s,
        mut palette,
        ..
    } = *pd;
    c.release("popup_free");

    if !job.is_null() {
        job_free(job);
    }
    if !ictx.is_null() {
        // SAFETY: `ictx` is the context that `input_init` made for this popup, and nothing uses it
        // after this: the popup is out of the table and its job is gone.
        unsafe { input_free(ictx) };
    }

    screen_free(&mut s);
    colour_palette_free(Some(&mut palette));
}

fn popup_resize_cb(id: PopupId) {
    let Some(c) = popup_with(id, |pd| pd.c.id()) else {
        return;
    };
    let Some((tsx, tsy)) = client_fields::with_client(c, |cl| (cl.tty.sx, cl.tty.sy)) else {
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
            Some((pd.job, pd.sx, pd.sy))
        } else if pd.sx > 2 && pd.sy > 2 {
            screen_resize(&mut pd.s, pd.sx - 2, pd.sy - 2, false);
            Some((pd.job, pd.sx - 2, pd.sy - 2))
        } else {
            None
        }
    })
    .flatten();
    if let Some((job, sx, sy)) = job
        && !job.is_null()
    {
        job_resize(job, sx, sy);
    }
}

/// What a drag of the mouse changed in a popup: the program of the popup is told the new size, and
/// the client is redrawn.
struct DragStep {
    resize: Option<(*mut job, u32, u32)>,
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
            step.resize = Some((pd.job, pd.sx, pd.sy));
        } else {
            screen_resize(&mut pd.s, pd.sx - 2, pd.sy - 2, false);
            step.resize = Some((pd.job, pd.sx - 2, pd.sy - 2));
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
    /// The program of the popup gets the key: its job, the screen of the popup for the keys that
    /// depend on its mode, and the key.
    Key(*mut job, *mut screen, key_code),
    /// The program of the popup gets the bytes of a mouse event.
    Mouse(*mut job, Vec<u8>),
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
        || pd.job.is_null())
        && (event.key == b'\x1b' as u64 || event.key == (b'c' as u64 | KEYC_CTRL))
    {
        return PopupKey::Close;
    }
    if pd.job.is_null()
        && pd.flags.intersects(popup_flag::POPUP_CLOSEANYKEY)
        && !KEYC_IS_MOUSE(event.key)
        && !KEYC_IS_PASTE(event.key)
    {
        return PopupKey::Close;
    }
    if !pd.job.is_null() {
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
            let mut mouse = *m;
            let mut buf = null();
            let mut len = 0;
            // SAFETY: the screen and the event are valid, and `buf` and `len` are valid for
            // writes. On success `buf` points to `len` bytes of a static buffer, which are
            // copied before anything else uses it.
            let bytes = unsafe {
                (input_key_get_mouse(
                    &raw mut pd.s,
                    &raw mut mouse,
                    px,
                    py,
                    &raw mut buf,
                    &raw mut len,
                ) != 0)
                    .then(|| std::slice::from_raw_parts(buf, len).to_vec())
            };
            return bytes.map_or(PopupKey::Done, |bytes| PopupKey::Mouse(pd.job, bytes));
        }
        return PopupKey::Key(pd.job, &raw mut pd.s, event.key);
    }
    PopupKey::Done
}

/// Handle a key or a mouse event for the popup; it gives true when the popup is to be closed.
fn popup_key_cb(c: ClientId, id: PopupId, event: &key_event) -> bool {
    let Some((tsx, tsy)) = client_fields::with_client(c, |cl| (cl.tty.sx, cl.tty.sy)) else {
        return false;
    };
    let Some(step) = popup_with_mut(id, |pd| popup_key_step(pd, tsx, tsy, event)) else {
        return false;
    };
    match step {
        PopupKey::Close => return true,
        PopupKey::Done => (),
        PopupKey::Drag(drag) => {
            if let Some((job, sx, sy)) = drag.resize
                && !job.is_null()
            {
                job_resize(job, sx, sy);
            }
            if drag.redraw {
                server_redraw_client_id(c);
            }
        }
        PopupKey::Key(job, s, key) => {
            // SAFETY: `s` is the screen of the popup, which is in the table, and the event is the
            // one of its job. `input_key` reads the mode of the screen and writes to the event.
            unsafe { input_key(s, job_get_event(job), key) };
        }
        PopupKey::Mouse(job, bytes) => {
            // SAFETY: the event is the one of the job, and the bytes are valid for their length.
            unsafe { bufferevent_write(job_get_event(job), bytes.as_ptr().cast(), bytes.len()) };
        }
    }
    false
}

pub unsafe fn popup_job_update_cb(job: *mut job) {
    let id: PopupId = id_from_bits(job_get_data(job));
    let pd = popup_ptr(id);
    if pd.is_null() {
        return;
    }
    // SAFETY: `pd` is the popup in the table, and its client is valid (the popup holds a
    // reference). The event of the job is valid while the job runs. The parse reaches the tty
    // through the callbacks of the popup, and no scope of the table is open.
    unsafe {
        let evb = (*job_get_event(job)).input;
        let c = popup_client_ptr(&*pd);
        let s = &raw mut (*pd).s;
        let data = EVBUFFER_DATA(evb);
        let size = EVBUFFER_LENGTH(evb);

        if size == 0 {
            return;
        }

        (*c).overlay_clip = false;
        input_parse_screen(
            (*pd).ictx,
            s,
            Some(popup_init_ctx_cb),
            pd.cast(),
            data,
            size,
        );
        (*c).overlay_clip = true;

        evbuffer_drain(evb, size);
    }
}

pub unsafe fn popup_job_complete_cb(job: *mut job) {
    let id: PopupId = id_from_bits(job_get_data(job));
    let status = job_get_status(job);
    let closed = popup_with_mut(id, |pd| {
        if WIFEXITED(status) {
            pd.status = WEXITSTATUS(status);
        } else if WIFSIGNALED(status) {
            pd.status = WTERMSIG(status);
        } else {
            pd.status = 0;
        }
        pd.job = null_mut();

        let close = pd.flags.intersects(popup_flag::POPUP_CLOSEEXIT)
            || (pd.flags.intersects(popup_flag::POPUP_CLOSEEXITZERO) && pd.status == 0);
        close.then(|| pd.c.id())
    })
    .flatten();
    if let Some(c) = closed {
        server_client_clear_overlay(c);
    }
}

/// The ID of the popup that the client shows, if the overlay of the client is a popup.
fn popup_id_of(c: ClientId) -> Option<PopupId> {
    client_fields::with_client(c, |cl| {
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
                resize = Some((pd.job, pd.sx, pd.sy));
            } else if pd.border_lines == box_lines::BOX_LINES_NONE && pd.border_lines != lines {
                // A popup with no border can be 1 cell wide: keep the screen at 1 cell.
                let sx = pd.sx.saturating_sub(2).max(1);
                let sy = pd.sy.saturating_sub(2).max(1);
                screen_resize(&mut pd.s, sx, sy, true);
                resize = Some((pd.job, sx, sy));
            }
            pd.border_lines = lines;
        }
        if let Some(flags) = flags {
            pd.flags = flags;
        }
        resize
    });
    if let Some(Some((job, sx, sy))) = resize
        && !job.is_null()
    {
        job_resize(job, sx, sy);
    }
    if lines != box_lines::BOX_LINES_DEFAULT {
        let cp = client_ptr_any(c);
        if !cp.is_null() {
            // SAFETY: the pointer is of a client that the table holds, and `tty_resize` changes
            // the terminal of that client only.
            unsafe { tty_resize(&raw mut (*cp).tty) };
        }
    }

    server_redraw_client_id(c);
}

pub unsafe fn popup_display(
    flags: popup_flag,
    mut lines: box_lines,
    item: *mut cmdq_item,
    px: c_uint,
    py: c_uint,
    sx: c_uint,
    sy: c_uint,
    env: *mut Environ,
    shellcmd: *const u8,
    argc: c_int,
    argv: *mut *mut u8,
    cwd: *const u8,
    title: Option<&[u8]>,
    c: *mut client,
    s: *mut session,
    style: Option<&[u8]>,
    border_style: Option<&[u8]>,
    cb: Option<PopupCloseCb>,
) -> c_int {
    // SAFETY: the caller gives a client and a session of the tables (`s` can be null), and an
    // item that is null or in the table.
    let (cid, sid, item) = unsafe {
        (
            client_id_of(c),
            (!s.is_null()).then(|| session_id_of(s)),
            (!item.is_null()).then(|| cmdq_item_id_of(item)),
        )
    };
    let w = match sid {
        Some(sid) => session_curw(sid),
        None => client_fields::with_client(cid, client_session_id)
            .flatten()
            .and_then(session_curw),
    }
    .and_then(winlink_window);
    let Some(w) = w else {
        return -1;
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
            return -1;
        }
        (sx, sy)
    } else {
        if sx < 3 || sy < 3 {
            return -1;
        }
        (sx - 2, sy - 2)
    };

    match client_fields::with_client(cid, |cl| (cl.tty.sx, cl.tty.sy)) {
        Some((tsx, tsy)) if tsx >= sx && tsy >= sy => (),
        _ => return -1,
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
    // SAFETY: the global window options are set up when the server runs.
    unsafe { screen_set_default_cursor(&mut scr, GLOBAL_W_OPTIONS) };
    let mut palette = colour_palette_init();
    // SAFETY: as above.
    unsafe { colour_palette_from_option(Some(&mut palette), GLOBAL_W_OPTIONS) };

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
        job: null_mut(),
        ictx: null_mut(),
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

    // SAFETY: the C strings and `argv` come from the caller, who promises that they are valid;
    // `s` is null or a session of the table. The callbacks get the ID of the popup as `data`.
    pd.job = unsafe {
        job_run(
            shellcmd,
            argc,
            argv,
            env,
            s,
            cwd,
            Some(popup_job_update_cb),
            Some(popup_job_complete_cb),
            None,
            id_bits(id),
            job_flag::JOB_NOWAIT
                | job_flag::JOB_PTY
                | job_flag::JOB_KEEPWRITE
                | job_flag::JOB_DEFAULTSHELL,
            jx as i32,
            jy as i32,
        )
    };
    if pd.job.is_null() {
        popup_free_data(pd);
        return -1;
    }
    // SAFETY: the event is the one of the job, and the palette is in the box of the popup, which
    // stays where it is until `popup_free_data` frees the context first.
    pd.ictx = unsafe { input_init(null_mut(), job_get_event(pd.job), &raw mut pd.palette, c) };

    with_state(|st| st.popups.insert(id, pd, 0));
    server_client_set_overlay(cid, &POPUP_OVERLAY, id);
    0
}
