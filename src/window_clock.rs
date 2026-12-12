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

use crate::options_::*;
use crate::*;

pub static WINDOW_CLOCK_MODE: window_mode = window_mode {
    name: "clock-mode",
    flags: 0,
    default_format: None,

    ops: ModeOps {
        init: window_clock_init,
        free: window_clock_free,
        resize: window_clock_resize,
        key: Some(window_clock_key),
        update: None,
        style_changed: None,
        key_table: None,
        command: None,
        formats: None,
        get_screen: None,
        with_screen: window_clock_with_screen,
    },
};

/// What the clock mode keeps for a pane (`ModeData::Clock`).
pub struct ClockMode {
    pane: PaneId,
    /// The screen of the mode. It is in a box, so the pointer that the pane keeps stays valid.
    screen: Box<screen>,
    /// The time of the last second that was drawn.
    tim: time_t,
    /// Fires at the start of the next second (the argument has the ID of the mode in its bits).
    timer: Timer,
}

/// Run a function on the data of a clock mode. It gets no call if the mode is gone. The scope of
/// the table lasts for the function only: it calls no server code.
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut ClockMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Clock(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// Run `f` on the screen of a clock mode (the screen that its pane shows). It gets no call if the
/// mode is gone.
fn window_clock_with_screen(mode: ModeId, f: &mut dyn FnMut(&mut screen)) {
    with_data(mode, |data| f(&mut data.screen));
}

#[rustfmt::skip]
pub static WINDOW_CLOCK_TABLE: [[[u8; 5]; 5]; 14] = [
    [
        [1, 1, 1, 1, 1], /* 0 */
        [1, 0, 0, 0, 1],
        [1, 0, 0, 0, 1],
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [0, 0, 0, 0, 1], /* 1 */
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 2 */
        [0, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [1, 0, 0, 0, 0],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 3 */
        [0, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [0, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 0, 0, 0, 1], /* 4 */
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 5 */
        [1, 0, 0, 0, 0],
        [1, 1, 1, 1, 1],
        [0, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 6 */
        [1, 0, 0, 0, 0],
        [1, 1, 1, 1, 1],
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 7 */
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
        [0, 0, 0, 0, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 8 */
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* 9 */
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [0, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
    ],
    [
        [0, 0, 0, 0, 0], /* : */
        [0, 0, 1, 0, 0],
        [0, 0, 0, 0, 0],
        [0, 0, 1, 0, 0],
        [0, 0, 0, 0, 0],
    ],
    [
        [1, 1, 1, 1, 1], /* A */
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [1, 0, 0, 0, 1],
        [1, 0, 0, 0, 1],
    ],
    [
        [1, 1, 1, 1, 1], /* P */
        [1, 0, 0, 0, 1],
        [1, 1, 1, 1, 1],
        [1, 0, 0, 0, 0],
        [1, 0, 0, 0, 0],
    ],
    [
        [1, 0, 0, 0, 1], /* M */
        [1, 1, 0, 1, 1],
        [1, 0, 1, 0, 1],
        [1, 0, 0, 0, 1],
        [1, 0, 0, 0, 1],
    ],
];

/// Start the timer for the next second.
fn window_clock_start_timer(mode: ModeId) {
    // The microseconds of the time of day: the delay is 1 to 1000000 of them.
    let usec = crate::event_::now().map_or(0, |tv| tv.tv_usec);
    let delay = 1_000_000 - usec;

    let tv = timeval {
        tv_sec: delay / 1_000_000,
        tv_usec: (delay % 1_000_000) as libc::suseconds_t,
    };
    with_data(mode, |data| data.timer.add(Some(&tv)));
}

/// The timer of the clock (`arg` has the ID of the mode in the bits, see `id_bits`). A mode that is
/// gone does nothing.
extern "C-unwind" fn window_clock_timer_callback(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let mode: ModeId = id_from_bits(arg);
    let t = crate::libc::time(null_mut());

    let Some((pane, changed)) = with_data(mode, |data| {
        data.timer.del();
        // The seconds of the time as `gmtime` gives them: the time of the system has no leap
        // seconds, so they are the rest of a division by 60.
        let changed = t.rem_euclid(60) != data.tim.rem_euclid(60);
        if changed {
            data.tim = t;
        }
        (data.pane, changed)
    }) else {
        return;
    };

    if changed {
        window_clock_draw_screen(mode);
        mode_tree_redraw_pane(pane);
    }

    window_clock_start_timer(mode);
}

fn window_clock_init(
    mode: ModeId,
    _item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    _args: Option<&args>,
) -> Option<NonNull<screen>> {
    let pane = with_state(|st| st.modes.with_any(mode, |wme| wme.pane))?;
    let (sx, sy) = with_state(|st| {
        st.panes.with_any(pane, |wp| {
            let grid = wp.base.grid();
            (grid.sx, grid.sy)
        })
    })?;

    let mut timer = Timer::new();
    timer.set(window_clock_timer_callback, id_bits(mode));
    let mut s = Box::new(screen_new(sx, sy, 0));
    s.mode &= !mode_flag::MODE_CURSOR;
    let data = ClockMode {
        pane,
        screen: s,
        tim: crate::libc::time(null_mut()),
        timer,
    };
    // The pointer is taken after the data is in the table: the screen stays at its place in its
    // box until the mode is freed.
    let s = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            let mut data = Box::new(data);
            let s = NonNull::from(&mut *data.screen);
            wme.mode_data = ModeData::Clock(data);
            s
        })
    })?;

    window_clock_start_timer(mode);
    window_clock_draw_screen(mode);

    Some(s)
}

fn window_clock_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Clock(mut data)) = data else {
        return;
    };

    data.timer.del();
    screen_free(&mut data.screen);
}

fn window_clock_resize(mode: ModeId, sx: u32, sy: u32) {
    with_data(mode, |data| screen_resize(&mut data.screen, sx, sy, false));
    window_clock_draw_screen(mode);
}

fn window_clock_key(
    mode: ModeId,
    _c: Option<ClientId>,
    _s: Option<SessionId>,
    _wl: Option<WinlinkId>,
    _key: key_code,
    _m: Option<&mouse_event>,
) {
    if let Some(pane) = with_data(mode, |data| data.pane) {
        window_pane_reset_mode_id(pane);
    }
}

/// The text of the clock for a style of the option `clock-mode-style` (0 and 2 have the hours of
/// 12 and the text AM or PM, 2 and 3 have the seconds).
fn window_clock_text(style: i32, t: time_t) -> Vec<u8> {
    let Some(tm) = crate::libc::local_time(t) else {
        return Vec::new();
    };
    if style == 0 || style == 2 {
        let format: &[u8] = if style == 2 { b"%l:%M:%S " } else { b"%l:%M " };
        let mut tim = crate::libc::strftime_bytes(format, &tm, 64).unwrap_or_default();
        tim.extend_from_slice(if tm.tm_hour >= 12 { b"PM" } else { b"AM" });
        tim
    } else {
        let format: &[u8] = if style == 3 { b"%H:%M:%S" } else { b"%H:%M" };
        crate::libc::strftime_bytes(format, &tm, 64).unwrap_or_default()
    }
}

/// Draw the text of the clock on its screen: in big digits if the screen is big enough, else as
/// text in the middle.
fn window_clock_paint(s: &mut screen, tim: &[u8], colour: i32) {
    let mut w = ScreenWriter::start(s);
    w.clearscreen(8);

    let (sx, sy) = (w.screen().grid().sx, w.screen().grid().sy);
    let tim_len = tim.len() as u32;
    let mut gc = GRID_DEFAULT_CELL;
    gc.flags |= grid_flag::NOPALETTE;

    if sx < 6 * tim_len || sy < 6 {
        if sx >= tim_len && sy != 0 {
            let x = (sx / 2) - (tim_len / 2);
            let y = sy / 2;
            w.cursormove(x as i32, y as i32);

            gc.fg = colour;
            w.puts(&gc, &String::from_utf8_lossy(tim));
        }
        return;
    }

    let mut x = (sx / 2) - 3 * tim_len;
    let y = (sy / 2) - 3;

    gc.bg = colour;
    gc.fg = colour;
    for &ch in tim {
        let idx = match ch {
            b'0'..=b'9' => Some(usize::from(ch - b'0')),
            b':' => Some(10),
            b'A' => Some(11),
            b'P' => Some(12),
            b'M' => Some(13),
            _ => None,
        };
        let Some(glyph) = idx.and_then(|idx| WINDOW_CLOCK_TABLE.get(idx)) else {
            x += 6;
            continue;
        };

        for (j, row) in glyph.iter().enumerate() {
            for (i, &cell) in row.iter().enumerate() {
                w.cursormove((x + i as u32) as i32, (y + j as u32) as i32);
                if cell != 0 {
                    w.putc(&gc, b'#');
                }
            }
        }
        x += 6;
    }
}

fn window_clock_draw_screen(mode: ModeId) {
    let Some(pane) = with_data(mode, |data| data.pane) else {
        return;
    };
    let Some(w) = with_state(|st| st.panes.with_any(pane, |wp| wp.window_id)).flatten() else {
        return;
    };

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, None, None, Some(pane));
    let colour = tree_style_cell_of(StyleOwner::Window(w), "clock-mode-colour", Some(&mut ft)).fg;
    drop(ft);
    let Some(style) = options_read(&[OptionsOwner::Window(w)], |oo| {
        oo.first().map_or(0, |oo| oo.number("clock-mode-style")) as i32
    }) else {
        return;
    };

    let tim = window_clock_text(style, crate::libc::time(null_mut()));

    // The writer calls no server code (see `ScreenWriter`), so it can write inside the scope.
    with_data(mode, |data| {
        window_clock_paint(&mut data.screen, &tim, colour);
    });
}
