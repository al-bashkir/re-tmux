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
use crate::options_::*;
use crate::*;

pub static WINDOW_COPY_MODE: window_mode = window_mode {
    name: "copy-mode",
    flags: 0,
    default_format: None,
    ops: ModeOps::Raw(RawModeOps {
        init: window_copy_init,
        free: window_copy_free,
        resize: window_copy_resize,
        style_changed: Some(window_copy_style_changed),
        key_table: Some(window_copy_key_table),
        command: Some(window_copy_command),
        formats: Some(window_copy_formats),
        get_screen: Some(window_copy_get_screen),
        update: None,
        key: None,
    }),
};

pub static WINDOW_VIEW_MODE: window_mode = window_mode {
    name: "view-mode",
    flags: 0,
    default_format: None,
    ops: ModeOps::Raw(RawModeOps {
        init: window_copy_view_init,
        free: window_copy_free,
        resize: window_copy_resize,
        style_changed: Some(window_copy_style_changed),
        key_table: Some(window_copy_key_table),
        command: Some(window_copy_command),
        formats: Some(window_copy_formats),
        get_screen: Some(window_copy_get_screen),
        update: None,
        key: None,
    }),
};

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum window_copy {
    WINDOW_COPY_OFF,
    WINDOW_COPY_SEARCHUP,
    WINDOW_COPY_SEARCHDOWN,
    WINDOW_COPY_JUMPFORWARD,
    WINDOW_COPY_JUMPBACKWARD,
    WINDOW_COPY_JUMPTOFORWARD,
    WINDOW_COPY_JUMPTOBACKWARD,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum window_copy_rel_pos {
    WINDOW_COPY_REL_POS_ABOVE,
    WINDOW_COPY_REL_POS_ON_SCREEN,
    WINDOW_COPY_REL_POS_BELOW,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum window_copy_cmd_action {
    WINDOW_COPY_CMD_NOTHING,
    WINDOW_COPY_CMD_MOVE,
    WINDOW_COPY_CMD_REDRAW,
    WINDOW_COPY_CMD_CANCEL,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum window_copy_cmd_clear {
    WINDOW_COPY_CMD_CLEAR_ALWAYS,
    WINDOW_COPY_CMD_CLEAR_NEVER,
    WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
}

/// Values of the option copy-mode-line-numbers.
#[derive(Copy, Clone, Eq, PartialEq)]
enum window_copy_line_numbers {
    WINDOW_COPY_LINE_NUMBERS_OFF,
    WINDOW_COPY_LINE_NUMBERS_DEFAULT,
    WINDOW_COPY_LINE_NUMBERS_ABSOLUTE,
    WINDOW_COPY_LINE_NUMBERS_RELATIVE,
    WINDOW_COPY_LINE_NUMBERS_HYBRID,
}

#[repr(C)]
pub struct window_copy_cmd_state {
    wme: *mut window_mode_entry,
    args: *mut args,
    wargs: *mut args,
    m: *mut mouse_event,

    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
}

/// Where recentre-top-bottom puts the cursor line next (zero is valid for a zeroed mode data).
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum recentre_state {
    RECENTRE_TOP,
    RECENTRE_MIDDLE,
    RECENTRE_BOTTOM,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum selflag {
    /// select one char at a time
    SEL_CHAR,
    /// select one word at a time
    SEL_WORD,
    /// select one line at a time
    SEL_LINE,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum cursordrag {
    /// selection is independent of cursor
    CURSORDRAG_NONE,
    /// end is synchronized with cursor
    CURSORDRAG_ENDSEL,
    /// start is synchronized with cursor
    CURSORDRAG_SEL,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum line_sel {
    LINE_SEL_NONE,
    LINE_SEL_LEFT_RIGHT,
    LINE_SEL_RIGHT_LEFT,
}

const WINDOW_COPY_SEARCH_TIMEOUT: u64 = 10000;
const WINDOW_COPY_SEARCH_ALL_TIMEOUT: u64 = 200;
const WINDOW_COPY_SEARCH_MAX_LINE: u32 = 2000;

const WINDOW_COPY_DRAG_REPEAT_TIME: libc::suseconds_t = 50000;
const WINDOW_COPY_REFRESH_INTERVAL: libc::suseconds_t = 50000;

// Copy mode's visible screen (the "screen" field) is filled from one of two
// sources: the original contents of the pane (used when we actually enter via
// the "copy-mode" command, to copy the contents of the current pane), or else
// a series of lines containing the output from an output-writing tmux command
// (such as any of the "show-*" or "list-*" commands).
//
// In either case, the full content of the copy-mode grid is pointed at by the
// "backing" field, and is copied into "screen" as needed (that is, when
// scrolling occurs). When copy-mode is backed by a pane, backing points
// directly at that pane's screen structure (&wp->base); when backed by a list
// of output-lines from a command, it points at a newly-allocated screen
// structure (which is deallocated when the mode ends).
pub struct window_copy_mode_data {
    screen: screen,

    backing: *mut screen,
    backing_written: i32, // backing display started
    ictx: *mut input_ctx,

    /// Snapshot of the counters of the grid that the backing screen was copied from.
    sync_added: u32,
    sync_collected: u32,
    sync_generation: u32,

    viewmode: i32, // view mode entered

    oy: u32, // number of lines scrolled up

    selx: u32, // beginning of selection
    sely: u32,

    endselx: u32, // end of selection
    endsely: u32,

    cursordrag: cursordrag,

    modekeys: modekey,
    lineflag: line_sel,  // line selection mode
    rectflag: bool,      // in rectangle copy mode?
    scroll_exit: bool,   // exit on scroll to end?
    hide_position: bool, // hide position marker
    line_numbers: i32,   // 0 off, 1 from option, 2 default

    selflag: selflag,

    recentre_state: recentre_state,
    recentre_line: u32,

    /// word separators (a copy of the value of the option word-separators)
    separators: Option<CString>,

    /// drag start position x
    dx: u32,
    /// drag start position y
    dy: u32,

    // selection reset positions
    selrx: u32,
    selry: u32,
    endselrx: u32,
    endselry: u32,

    cx: u32,
    cy: u32,

    // position in last line w/ content
    lastcx: u32,
    // size of last line w/ content
    lastsx: u32,

    // mark position
    mx: u32,
    my: u32,
    showmark: i32,

    searchtype: window_copy,
    searchdirection: i32,
    searchregex: i32,
    /// The search string (a C string: it has no NUL inside).
    searchstr: Option<CString>,
    /// One byte for each cell of the backing grid: 0, or the number of the match that has the cell.
    searchmark: Option<Vec<u8>>,
    searchcount: i32,
    searchmore: i32,
    searchall: i32,
    searchx: i32,
    searchy: i32,
    searcho: i32,
    searchgen: u8,

    /// search has timed out
    timeout: i32,

    jumptype: window_copy,
    /// The characters of the argument of the last jump, and an item of size 0 at the end (the
    /// first one is the character to jump to).
    jumpchar: Option<Vec<utf8_data>>,

    /// The timer of the scroll while the mouse drags at the border (the ID of the mode is in the
    /// bits of its argument).
    dragtimer: Timer,

    refresh_timer: Timer,
    refresh_active: bool,
}

impl window_copy_mode_data {
    /// The search string as a C string, null if there is none.
    fn searchstr_ptr(&self) -> *const u8 {
        self.searchstr
            .as_deref()
            .map_or(null(), |s| s.as_ptr().cast())
    }

    /// Keep a copy of a C string as the search string (none if `s` is null).
    ///
    /// # Safety
    /// `s` is null or a NUL-terminated string.
    unsafe fn set_searchstr(&mut self, s: *const u8) {
        // SAFETY: as the caller says.
        self.searchstr = (!s.is_null()).then(|| unsafe { CStr::from_ptr(s.cast()) }.to_owned());
    }

    /// The word separators as a C string, null if there are none.
    fn separators_ptr(&self) -> *const u8 {
        self.separators
            .as_deref()
            .map_or(null(), |s| s.as_ptr().cast())
    }

    /// Keep a copy of a C string as the word separators.
    ///
    /// # Safety
    /// `s` is null or a NUL-terminated string.
    unsafe fn set_separators(&mut self, s: *const u8) {
        // SAFETY: as the caller says.
        self.separators = (!s.is_null()).then(|| unsafe { CStr::from_ptr(s.cast()) }.to_owned());
    }

    /// The character of the last jump (no character if there was none).
    fn jumpchar_first(&self) -> utf8_data {
        self.jumpchar
            .as_deref()
            .and_then(|j| j.first())
            .copied()
            .unwrap_or_default()
    }

    /// Set the mark of a cell (nothing happens if there are no marks, or no cell).
    fn set_mark(&mut self, i: usize, mark: u8) {
        if let Some(m) = self.searchmark.as_deref_mut().and_then(|m| m.get_mut(i)) {
            *m = mark;
        }
    }

    /// The mark of a cell (0 if there are no marks, or no cell).
    fn mark_at(&self, i: usize) -> u8 {
        self.searchmark
            .as_deref()
            .and_then(|m| m.get(i))
            .copied()
            .unwrap_or(0)
    }
}

/// The timer of the scroll while the mouse drags at the border of the pane. A mode that is gone
/// does nothing.
extern "C-unwind" fn window_copy_scroll_timer(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let Some(wme) = window_mode_entry_find(id_from_bits(arg)) else {
        return;
    };
    // SAFETY: the entry is in the table and its mode is a copy mode, so `wp` and `data` are valid
    // (the timer is deleted when the mode is freed).
    unsafe {
        let wp: *mut window_pane = (*wme.as_ptr()).wp;
        let data: *mut window_copy_mode_data = (*wme.as_ptr()).data.cast();
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: WINDOW_COPY_DRAG_REPEAT_TIME,
        };

        (*data).dragtimer.del();

        if window_pane_mode_first(wp) != wme.as_ptr() {
            return;
        }

        if (*data).cy == 0 {
            (*data).dragtimer.add(Some(&tv));
            window_copy_cursor_up(wme.as_ptr(), 1);
        } else if (*data).cy == screen_size_y(&raw mut (*data).screen) - 1 {
            (*data).dragtimer.add(Some(&tv));
            window_copy_cursor_down(wme.as_ptr(), 1);
        }
    }
}

pub unsafe fn window_copy_clone_screen(
    src: *mut screen,
    hint: *mut screen,
    cx: *mut u32,
    cy: *mut u32,
    trim: i32,
) -> *mut screen {
    unsafe {
        let mut wx: u32 = 0;
        let mut wy: u32 = 0;

        let dst: *mut screen = xcalloc1();

        let mut sy = screen_hsize(src) + screen_size_y(src);
        if trim != 0 {
            // Keep at least one line, as upstream master does.
            while sy > screen_hsize(src) + 1 {
                let gl = grid_peek_line(&*screen_grid(src), sy - 1);
                if gl.is_none_or(|gl| gl.cellused != 0) {
                    break;
                }
                sy -= 1;
            }
        }
        // log_debug( "%s: target screen is %ux%u, source %ux%u", __func__, screen_size_x(src), sy, screen_size_x(hint), screen_hsize(src) + screen_size_y(src),);
        screen_init(dst, screen_size_x(src), sy, screen_hlimit(src));

        // Ensure history is on for the backing grid so lines are not deleted
        // during resizing.
        (*screen_grid(dst)).flags |= GRID_HISTORY;
        grid_duplicate_lines(&mut *screen_grid(dst), 0, &*screen_grid(src), 0, sy);

        (*screen_grid(dst)).sy = sy - screen_hsize(src);
        (*screen_grid(dst)).hsize = screen_hsize(src);
        (*screen_grid(dst)).hscrolled = (*screen_grid(src)).hscrolled;
        if (*src).cy > (*screen_grid(dst)).sy - 1 {
            (*dst).cx = 0;
            (*dst).cy = (*screen_grid(dst)).sy - 1;
        } else {
            (*dst).cx = (*src).cx;
            (*dst).cy = (*src).cy;
        }

        let reflow = if !cx.is_null() && !cy.is_null() {
            *cx = (*dst).cx;
            *cy = screen_hsize(dst) + (*dst).cy;
            screen_size_x(hint) != screen_size_x(dst)
        } else {
            false
        };
        if reflow {
            (wx, wy) = grid_wrap_position(&*screen_grid(dst), *cx, *cy);
        }
        screen_resize_cursor(
            &mut *dst,
            screen_size_x(hint),
            screen_size_y(hint),
            true,
            false,
            false,
        );
        if reflow {
            (*cx, *cy) = grid_unwrap_position(&*screen_grid(dst), wx, wy);
        }

        dst
    }
}

/// Snapshot the scroll counters of the source grid, so the next incremental sync can tell how
/// much history was added or collected since this point.
unsafe fn window_copy_sync_snapshot(data: *mut window_copy_mode_data, src: *mut grid) {
    unsafe {
        (*data).sync_added = (*src).scroll_added;
        (*data).sync_collected = (*src).scroll_collected;
        (*data).sync_generation = (*src).scroll_generation;
    }
}

/// Reconcile the backing screen with the live pane grid in place, copying only the history that
/// scrolled in or was collected since the last snapshot rather than cloning the whole scrollback.
/// The result is identical to a fresh `window_copy_clone_screen`, so the caller repositions and
/// redraws the same way for both paths. Return false if the caller must fall back to a full clone
/// (different source pane, geometry or generation change, or counter deltas that do not add up).
unsafe fn window_copy_sync_backing(wme: *mut window_mode_entry) -> bool {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let wp = (*wme).swp;
        let src = &raw mut (*wp).base;
        let dst = (*data).backing;
        let sg = screen_grid(src);
        let dg = screen_grid(dst);
        let sy = (*sg).sy;
        let old_hsize = (*dg).hsize;
        let new_hsize = (*sg).hsize;

        // Only the live grid of the pane itself is tracked incrementally. A different source pane
        // (copy-mode -s) goes through clone_screen, which also trims trailing blank lines that
        // this path does not.
        if (*data).viewmode != 0 || (*wme).swp != (*wme).wp {
            return false;
        }

        // Indices only line up at the same size and generation.
        if (*sg).sx != (*dg).sx
            || (*sg).sy != (*dg).sy
            || (*sg).scroll_generation != (*data).sync_generation
        {
            return false;
        }

        let added = (*sg).scroll_added.wrapping_sub((*data).sync_added);
        let collected = (*sg).scroll_collected.wrapping_sub((*data).sync_collected);

        // Reject anything that does not balance: counter wrap, a history-limit change that
        // collected past the snapshot, or arithmetic that does not reproduce the new history size.
        if added > i32::MAX as u32
            || collected > i32::MAX as u32
            || collected > old_hsize
            || old_hsize.wrapping_add(added) < collected
            || old_hsize.wrapping_add(added).wrapping_sub(collected) != new_hsize
        {
            return false;
        }

        let kept = old_hsize - collected;

        if added == 0 && collected == 0 {
            // History is unchanged; only the viewport can have mutated.
            let (dhsize, shsize) = ((*dg).hsize, (*sg).hsize);
            grid_duplicate_lines(&mut *dg, dhsize, &*sg, shsize, sy);
        } else {
            // Drop the oldest lines, and make room for the new history. The hsize is set before
            // copying so grid_duplicate_lines does not clamp the count to the old, smaller grid
            // size.
            grid_sync_history(&mut *dg, collected, new_hsize);

            // Copy the newly scrolled history, then refresh the viewport.
            if added > 0 {
                grid_duplicate_lines(&mut *dg, kept, &*sg, kept, added);
            }
            grid_duplicate_lines(&mut *dg, new_hsize, &*sg, new_hsize, sy);
        }

        (*dg).hscrolled = (*sg).hscrolled;

        // Match clone_screen's backing cursor placement.
        if (*src).cy > (*dg).sy.wrapping_sub(1) {
            (*dst).cx = 0;
            (*dst).cy = (*dg).sy.wrapping_sub(1);
        } else {
            (*dst).cx = (*src).cx;
            (*dst).cy = (*src).cy;
        }

        true
    }
}

pub unsafe fn window_copy_common_init(wme: *mut window_mode_entry) -> *mut window_copy_mode_data {
    unsafe {
        let wp = (*wme).wp;
        let base = &raw mut (*wp).base;

        let (searchtype, searchregex, searchstr) = if !(*wp).searchstr_ptr().is_null() {
            (
                window_copy::WINDOW_COPY_SEARCHUP,
                (*wp).searchregex,
                Some(CStr::from_ptr((*wp).searchstr_ptr().cast()).to_owned()),
            )
        } else {
            (window_copy::WINDOW_COPY_OFF, 0, None)
        };

        let mut screen = screen_new(screen_size_x(base), screen_size_y(base), 0);
        screen_set_default_cursor(&mut screen, GLOBAL_W_OPTIONS);
        let modekeys = modekey::try_from(options_get_number_(
            (*(*wp).window).options_ptr(),
            "mode-keys",
        ) as i32)
        .expect("invalid modekey");

        let mut data = Box::new(window_copy_mode_data {
            screen,
            backing: null_mut(),
            backing_written: 0,
            ictx: null_mut(),
            sync_added: 0,
            sync_collected: 0,
            sync_generation: 0,
            viewmode: 0,
            oy: 0,
            selx: 0,
            sely: 0,
            endselx: 0,
            endsely: 0,
            cursordrag: cursordrag::CURSORDRAG_NONE,
            modekeys,
            lineflag: line_sel::LINE_SEL_NONE,
            rectflag: false,
            scroll_exit: false,
            hide_position: false,
            line_numbers: 1,
            selflag: selflag::SEL_CHAR,
            recentre_state: recentre_state::RECENTRE_TOP,
            recentre_line: 0,
            separators: None,
            dx: 0,
            dy: 0,
            selrx: 0,
            selry: 0,
            endselrx: 0,
            endselry: 0,
            cx: 0,
            cy: 0,
            lastcx: 0,
            lastsx: 0,
            mx: 0,
            my: 0,
            showmark: 0,
            searchtype,
            searchdirection: 0,
            searchregex,
            searchstr,
            searchmark: None,
            searchcount: 0,
            searchmore: 0,
            searchall: 1,
            searchx: -1,
            searchy: -1,
            searcho: -1,
            searchgen: 0,
            timeout: 0,
            jumptype: window_copy::WINDOW_COPY_OFF,
            jumpchar: None,
            dragtimer: Timer::new(),
            refresh_timer: Timer::new(),
            refresh_active: false,
        });
        data.dragtimer
            .set(window_copy_scroll_timer, id_bits((*wme).id));
        data.refresh_timer
            .set(window_copy_refresh_timer, id_bits((*wme).id));

        // The data stays at one place in its box until the mode is freed.
        let data_ptr: *mut window_copy_mode_data = &raw mut *data;
        (*wme).mode_data = ModeData::Copy(data);
        (*wme).data = data_ptr.cast();
        data_ptr
    }
}

pub unsafe fn window_copy_init(
    wme: NonNull<window_mode_entry>,
    _item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    let wme = wme.as_ptr();
    unsafe {
        let wp = (*wme).swp;
        let base = &raw mut (*wp).base;
        let mut ctx: screen_write_ctx = zeroed();
        let mut cx = 0;
        let mut cy = 0;

        let data = window_copy_common_init(wme);
        (*data).backing = window_copy_clone_screen(
            base,
            &raw mut (*data).screen,
            &raw mut cx,
            &raw mut cy,
            ((*wme).swp != (*wme).wp) as i32,
        );
        window_copy_sync_snapshot(data, screen_grid(base));

        (*data).cx = cx;
        if cy < screen_hsize((*data).backing) {
            (*data).cy = 0;
            (*data).oy = screen_hsize((*data).backing) - cy;
        } else {
            (*data).cy = cy - screen_hsize((*data).backing);
            (*data).oy = 0;
        }

        (*data).scroll_exit = args_has(args, 'e');
        (*data).hide_position = args_has(args, 'H');

        if let Some(base_hl) = (*base).hyperlinks {
            if let Some(old) = (*data).screen.hyperlinks {
                hyperlinks_free(old);
            }
            (*data).screen.hyperlinks = Some(hyperlinks_copy(base_hl));
        }
        (*data).screen.cx =
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(&raw mut (*data).screen));
        (*data).screen.cy = (*data).cy;
        (*data).mx = (*data).cx;
        (*data).my = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).showmark = 0;

        screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        for i in 0..screen_size_y(&raw mut (*data).screen) {
            window_copy_write_line(wme, &raw mut ctx, i);
        }
        screen_write_cursormove(
            &raw mut ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(&raw mut (*data).screen))
                as i32,
            (*data).cy as i32,
            0,
        );
        screen_write_stop(&raw mut ctx);

        (*data).recentre_state = recentre_state::RECENTRE_MIDDLE;
        (*data).recentre_line = 0;

        &raw mut (*data).screen
    }
}

pub unsafe fn window_copy_view_init(
    wme: NonNull<window_mode_entry>,
    _item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    _args: *mut args,
) -> *mut screen {
    let wme = wme.as_ptr();
    unsafe {
        let wp = (*wme).wp;
        // struct window_copy_mode_data *data;
        let base: *mut screen = &raw mut (*wp).base;
        let sx = screen_size_x(base);

        let data = window_copy_common_init(wme);
        (*data).viewmode = 1;
        (*data).line_numbers = 0;

        (*data).backing = Box::leak(Box::new(zeroed())) as *mut screen;
        screen_init((*data).backing, sx, screen_size_y(base), u32::MAX);
        (*data).ictx = input_init(null_mut(), null_mut(), null_mut(), null_mut());
        (*data).mx = (*data).cx;
        (*data).my = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).showmark = 0;

        &raw mut (*data).screen
    }
}

pub unsafe fn window_copy_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        let wme = wme.as_ptr();
        let ModeData::Copy(mut data) = std::mem::replace(&mut (*wme).mode_data, ModeData::None)
        else {
            return;
        };
        (*wme).data = null_mut();

        data.dragtimer.del();
        data.refresh_timer.del();

        if !data.ictx.is_null() {
            input_free(data.ictx);
        }
        screen_free(&mut *data.backing);
        free_(data.backing);

        screen_free(&mut data.screen);
    }
}

macro_rules! window_copy_add {
   ($wp:expr, $parse:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::window_copy::window_copy_vadd($wp, $parse, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use window_copy_add;

pub unsafe fn window_copy_init_ctx_cb(_ctx: *mut screen_write_ctx, _ttyctx: *mut tty_ctx) {}

/// The text that a line of the view mode of a pane adds: bytes for the input parser, or text to
/// write as it is.
enum WindowCopyAdd<'a> {
    Parsed(Vec<u8>),
    Plain(std::fmt::Arguments<'a>),
}

/// Add a line to the view mode of a pane (adapter for `server_client`, which has a pointer).
///
/// # Safety
/// `wp` is a valid pane.
pub unsafe fn window_copy_vadd(wp: *mut window_pane, parse: i32, args: std::fmt::Arguments) {
    // SAFETY: as the caller says.
    window_copy_add_args(unsafe { pane_id_of(wp) }, parse != 0, args);
}

/// Add a line to the view mode of a pane: with `parse` the text goes through the input parser,
/// else it is written as it is. Nothing happens if the first mode of the pane is not the view
/// mode.
pub fn window_copy_add_args(pane: PaneId, parse: bool, args: std::fmt::Arguments) {
    let add = if parse {
        WindowCopyAdd::Parsed(args.to_string().into_bytes())
    } else {
        WindowCopyAdd::Plain(args)
    };
    window_copy_add_text(pane, add);
}

/// Add a line of bytes to the view mode of a pane, through the input parser: the bytes that are
/// not valid UTF-8 are not changed before the parser reads them. Nothing happens if the first
/// mode of the pane is not the view mode.
pub fn window_copy_add_bytes(pane: PaneId, text: &[u8]) {
    window_copy_add_text(pane, WindowCopyAdd::Parsed(text.to_vec()));
}

fn window_copy_add_text(pane: PaneId, add: WindowCopyAdd) {
    let Some(wme) = window_pane_mode_first_id(pane).and_then(window_mode_entry_find) else {
        return;
    };
    let wme: *mut window_mode_entry = wme.as_ptr();
    // SAFETY: the entry is in the table, so its pane pointer is valid. The data is the data of a
    // copy mode (the check is below), which stays at one place until the mode is freed.
    unsafe {
        if !matches!((*wme).mode_data, ModeData::Copy(_)) {
            return;
        }
        let wp = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let backing: *mut screen = (*data).backing;

        let mut backing_ctx: screen_write_ctx = zeroed();
        let mut ctx: screen_write_ctx = zeroed();

        let mut gc: grid_cell = zeroed();

        let old_hsize = screen_hsize((*data).backing);
        screen_write_start(&raw mut backing_ctx, backing);
        if (*data).backing_written != 0 {
            // On the second or later line, do a CRLF before writing
            // (so it's on a new line).
            screen_write_carriagereturn(&raw mut backing_ctx);
            screen_write_linefeed(&raw mut backing_ctx, false, 8);
        } else {
            (*data).backing_written = 1;
        }
        let old_cy = (*backing).cy;
        match add {
            WindowCopyAdd::Parsed(mut text) => input_parse_screen(
                (*data).ictx,
                backing,
                Some(window_copy_init_ctx_cb),
                data.cast(),
                text.as_mut_ptr(),
                text.len(),
            ),
            WindowCopyAdd::Plain(args) => {
                memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
                screen_write_vnputs_(&raw mut backing_ctx, 0, &raw const gc, args);
            }
        }
        screen_write_stop(&raw mut backing_ctx);

        (*data).oy += screen_hsize((*data).backing) - old_hsize;

        screen_write_start_pane(&raw mut ctx, wp, &raw mut (*data).screen);

        // If the history has changed, draw the top line.
        // (If there's any history at all, it has changed.)
        if screen_hsize((*data).backing) != 0 {
            window_copy_redraw_lines(wme, 0, 1);
        }

        // Write the new lines.
        window_copy_redraw_lines(wme, old_cy, (*backing).cy - old_cy + 1);

        screen_write_stop(&raw mut ctx);
    }
}

pub unsafe fn window_copy_scroll(
    wp: *mut window_pane,
    sl_mpos: i32,
    my: u32,
    tty_oy: u32,
    scroll_exit: bool,
) {
    unsafe {
        let wme = window_pane_mode_first(wp);

        if !wme.is_null() {
            window_set_active_pane((*wp).window, wp, 0);
            window_copy_scroll1(wme, wp, sl_mpos, my, tty_oy, scroll_exit);
        }
    }
}

unsafe fn window_copy_scroll1(
    wme: *mut window_mode_entry,
    wp: *mut window_pane,
    sl_mpos: i32,
    my: u32,
    tty_oy: u32,
    scroll_exit: bool,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let slider_height = (*wp).sb_slider_h;
        let sb_height = (*wp).sy;
        let yoff = (*wp).yoff as u32;
        let sb_top = yoff;
        let sy = screen_size_y((*data).backing);

        // sl_mpos is where in the slider the user is dragging, mouse is dragging
        // this y point relative to top of slider.
        //
        // my is a raw tty y coordinate; sb_top (= wp->yoff) is a window
        // coordinate. Convert my to window coordinates by adding tty_oy (the
        // window pan offset). sl_mpos already has the status lines adjustment
        // baked in (see server_client_check_mouse), so no further status lines
        // correction is needed here.
        let my_w = my.wrapping_add(tty_oy);
        let new_slider_y: i32 = if my_w <= sb_top.wrapping_add(sl_mpos as u32) {
            // Slider banged into top.
            sb_top.wrapping_sub(yoff) as i32
        } else if my_w.wrapping_sub(sl_mpos as u32)
            > sb_top.wrapping_add(sb_height).wrapping_sub(slider_height)
        {
            // Slider banged into bottom.
            sb_top
                .wrapping_sub(yoff)
                .wrapping_add(sb_height.wrapping_sub(slider_height)) as i32
        } else {
            // Slider is somewhere in the middle.
            my_w.wrapping_sub(yoff).wrapping_sub(sl_mpos as u32) as i32
        };

        if window_pane_mode_first(wp).is_null() {
            return;
        }
        let Some((offset, size)) = window_copy_get_current_offset(wp) else {
            return;
        };

        // See redraw_draw_pane_scrollbar - this is the inverse of the
        // formula used there.
        let new_offset = (new_slider_y as f32
            * ((size.wrapping_add(sb_height)) as f32 / sb_height as f32))
            as u32;
        let delta = (offset as i32).wrapping_sub(new_offset as i32);

        // Move pane view around based on delta relative to the cursor,
        // maintaining the selection.
        let oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let ox = window_copy_find_length(wme, oy);

        if (*data).cx != ox {
            (*data).lastcx = (*data).cx;
            (*data).lastsx = ox;
        }
        (*data).cx = (*data).lastcx;

        if delta >= 0 {
            let n = delta as u32;
            if (*data).oy + n > screen_hsize((*data).backing) {
                (*data).oy = screen_hsize((*data).backing);
                if (*data).cy < n {
                    (*data).cy = 0;
                } else {
                    (*data).cy -= n;
                }
            } else {
                (*data).oy += n;
            }
        } else {
            let n = delta.wrapping_neg() as u32;
            if (*data).oy < n {
                (*data).oy = 0;
                if (*data).cy.wrapping_add(n - (*data).oy) >= sy {
                    (*data).cy = sy.saturating_sub(1);
                } else {
                    (*data).cy += n - (*data).oy;
                }
            } else {
                (*data).oy -= n;
            }
        }

        // Don't also drag tail when dragging a scrollbar, it looks weird.
        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;

        if (*data).screen.sel.is_none() || !(*data).rectflag {
            let py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            let px = window_copy_find_length(wme, py);
            if ((*data).cx >= (*data).lastsx && (*data).cx != px) || (*data).cx > px {
                window_copy_cursor_end_of_line(wme);
            }
        }

        if scroll_exit && (*data).oy == 0 && (*data).screen.sel.is_none() {
            window_pane_reset_mode(wp);
            return;
        }

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection_view(wme, 1, 0);
        window_pane_scrollbar_show(wp, true);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_pageup(wp: *mut window_pane, half_page: i32) {
    unsafe {
        window_copy_pageup1(window_pane_mode_first(wp), half_page);
    }
}

pub unsafe fn window_copy_pageup1(wme: *mut window_mode_entry, half_page: i32) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        // u_int n, ox, oy, px, py;

        let oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let ox = window_copy_find_length(wme, oy);

        if (*data).cx != ox {
            (*data).lastcx = (*data).cx;
            (*data).lastsx = ox;
        }
        (*data).cx = (*data).lastcx;

        let mut n = 1;
        if screen_size_y(s) > 2 {
            if half_page != 0 {
                n = screen_size_y(s) / 2;
            } else {
                n = screen_size_y(s) - 2;
            }
        }

        if (*data).oy + n > screen_hsize((*data).backing) {
            (*data).oy = screen_hsize((*data).backing);
            if (*data).cy < n {
                (*data).cy = 0;
            } else {
                (*data).cy -= n;
            }
        } else {
            (*data).oy += n;
        }

        if (*data).screen.sel.is_none() || !(*data).rectflag {
            let py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            let px = window_copy_find_length(wme, py);
            if ((*data).cx >= (*data).lastsx && (*data).cx != px) || (*data).cx > px {
                window_copy_cursor_end_of_line(wme);
            }
        }

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection(wme, 1, 0);
        window_pane_scrollbar_show((*wme).wp, true);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_pagedown(wp: *mut window_pane, half_page: i32, scroll_exit: bool) {
    unsafe {
        if window_copy_pagedown1(window_pane_mode_first(wp), half_page, scroll_exit) {
            window_pane_reset_mode(wp);
        }
    }
}

pub unsafe fn window_copy_pagedown1(
    wme: *mut window_mode_entry,
    half_page: i32,
    scroll_exit: bool,
) -> bool {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        let oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let ox = window_copy_find_length(wme, oy);

        if (*data).cx != ox {
            (*data).lastcx = (*data).cx;
            (*data).lastsx = ox;
        }
        (*data).cx = (*data).lastcx;

        let mut n = 1;
        if screen_size_y(s) > 2 {
            if half_page != 0 {
                n = screen_size_y(s) / 2;
            } else {
                n = screen_size_y(s) - 2;
            }
        }

        if (*data).oy < n {
            (*data).oy = 0;
            if (*data).cy + (n - (*data).oy) >= screen_size_y((*data).backing) {
                (*data).cy = screen_size_y((*data).backing) - 1;
            } else {
                (*data).cy += n - (*data).oy;
            }
        } else {
            (*data).oy -= n;
        }

        if (*data).screen.sel.is_none() || !(*data).rectflag {
            let py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            let px = window_copy_find_length(wme, py);
            if ((*data).cx >= (*data).lastsx && (*data).cx != px) || (*data).cx > px {
                window_copy_cursor_end_of_line(wme);
            }
        }

        if scroll_exit && (*data).oy == 0 && (*data).screen.sel.is_none() {
            return true;
        }
        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection(wme, 1, 0);
        window_pane_scrollbar_show((*wme).wp, true);
        window_copy_redraw_screen(wme);

        false
    }
}

pub unsafe fn window_copy_previous_paragraph(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        let mut oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        while oy > 0 && window_copy_find_length(wme, oy) == 0 {
            oy -= 1;
        }

        while oy > 0 && window_copy_find_length(wme, oy) > 0 {
            oy -= 1;
        }

        window_copy_scroll_to(wme, 0, oy, false);
    }
}

pub unsafe fn window_copy_next_paragraph(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        let mut oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let maxy = screen_hsize((*data).backing) + screen_size_y(s) - 1;

        while oy < maxy && window_copy_find_length(wme, oy) == 0 {
            oy += 1;
        }

        while oy < maxy && window_copy_find_length(wme, oy) > 0 {
            oy += 1;
        }

        let ox = window_copy_find_length(wme, oy);
        window_copy_scroll_to(wme, ox, oy, false);
    }
}

pub unsafe fn window_copy_get_word(wp: *mut window_pane, x: u32, y: u32) -> Vec<u8> {
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        // The backing grid has the wrapped flags, the screen of the mode does not.
        let gd = screen_grid((*data).backing);

        format_grid_word(gd, x, (*gd).hsize.wrapping_add(y).wrapping_sub((*data).oy))
    }
}

pub unsafe fn window_copy_get_line(wp: *mut window_pane, y: u32) -> Vec<u8> {
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd = screen_grid((*data).backing);

        format_grid_line(gd, (*gd).hsize.wrapping_add(y).wrapping_sub((*data).oy))
    }
}

pub unsafe fn window_copy_get_hyperlink(wp: *mut window_pane, x: u32, y: u32) -> Option<String> {
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd = screen_grid(&raw mut (*data).screen);

        format_grid_hyperlink(gd, x, (*gd).hsize + y, (*wp).screen)
    }
}

/// Get the current offset into the history and the history size, if the mode has data.
pub unsafe fn window_copy_get_current_offset(wp: *mut window_pane) -> Option<(u32, u32)> {
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        if wme.is_null() || (*wme).data.is_null() {
            return None;
        }
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        let hsize = screen_hsize((*data).backing);
        Some((hsize.wrapping_sub((*data).oy), hsize))
    }
}

pub unsafe fn window_copy_cursor_hyperlink_cb(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp = format_get_pane(ft);
        let wme = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd = screen_grid(&raw mut (*data).screen);

        format_grid_hyperlink(
            gd,
            (*data).cx,
            (*gd).hsize + (*data).cy,
            &raw mut (*data).screen,
        )
        .map_or_default(Into::into)
    }
}

pub unsafe fn window_copy_cursor_word_cb(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp: *mut window_pane = format_get_pane(ft);
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        window_copy_get_word(wp, (*data).cx, (*data).cy).into()
    }
}

pub unsafe fn window_copy_cursor_line_cb(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp: *mut window_pane = format_get_pane(ft);
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        window_copy_get_line(wp, (*data).cy).into()
    }
}

pub unsafe fn window_copy_search_match_cb(ft: *mut format_tree) -> format_table_type {
    unsafe {
        let wp: *mut window_pane = format_get_pane(ft);
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        window_copy_match_at_cursor(data).map_or_default(Into::into)
    }
}

pub unsafe fn window_copy_get_screen(wme: *mut window_mode_entry) -> *mut screen {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).backing
    }
}

pub unsafe fn window_copy_formats(wme: *mut window_mode_entry, ft: *mut format_tree) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let hsize = screen_hsize((*data).backing);

        let t = grid_line_time(grid_get_line(
            &mut *screen_grid((*data).backing),
            hsize - (*data).oy,
        ));
        format_add!(ft, "top_line_time", "{}", t as u64);

        format_add!(ft, "scroll_position", "{}", (*data).oy);
        let (position, limit) = if window_copy_line_number_is_absolute(wme) {
            (
                hsize - (*data).oy + 1,
                hsize + screen_size_y((*data).backing),
            )
        } else {
            ((*data).oy, hsize)
        };
        format_add!(ft, "copy_position", "{}", position);
        format_add!(ft, "copy_position_limit", "{}", limit);
        format_add!(
            ft,
            "copy_line_numbers",
            "{}",
            window_copy_line_numbers_active(wme) as i32
        );
        format_add!(ft, "refresh_active", "{}", (*data).refresh_active as i32);
        format_add!(ft, "rectangle_toggle", "{}", (*data).rectflag as i32);

        format_add!(ft, "copy_cursor_x", "{}", (*data).cx);
        format_add!(ft, "copy_cursor_y", "{}", (*data).cy);

        if (*data).screen.sel.is_some() {
            format_add!(ft, "selection_start_x", "{}", (*data).selx,);
            format_add!(ft, "selection_start_y", "{}", (*data).sely,);
            format_add!(ft, "selection_end_x", "{}", (*data).endselx,);
            format_add!(ft, "selection_end_y", "{}", (*data).endsely,);

            if (*data).cursordrag != cursordrag::CURSORDRAG_NONE {
                format_add!(ft, "selection_active", "1");
            } else {
                format_add!(ft, "selection_active", "0");
            }
            if (*data).endselx != (*data).selx || (*data).endsely != (*data).sely {
                format_add!(ft, "selection_present", "1");
            } else {
                format_add!(ft, "selection_present", "0");
            }
        } else {
            format_add!(ft, "selection_active", "0");
            format_add!(ft, "selection_present", "0");
        }

        match (*data).selflag {
            selflag::SEL_CHAR => format_add!(ft, "selection_mode", "char"),
            selflag::SEL_WORD => format_add!(ft, "selection_mode", "word"),
            selflag::SEL_LINE => format_add!(ft, "selection_mode", "line"),
        }

        format_add!(
            ft,
            "search_present",
            "{}",
            (*data).searchmark.is_some() as i32,
        );
        format_add!(ft, "search_timed_out", "{}", (*data).timeout);
        if (*data).searchcount != -1 {
            format_add!(ft, "search_count", "{}", (*data).searchcount,);
            format_add!(ft, "search_count_partial", "{}", (*data).searchmore,);
        }
        format_add_cb(ft, c!("search_match"), window_copy_search_match_cb);

        format_add_cb(ft, c!("copy_cursor_word"), window_copy_cursor_word_cb);
        format_add_cb(ft, c!("copy_cursor_line"), window_copy_cursor_line_cb);
        format_add_cb(
            ft,
            c!("copy_cursor_hyperlink"),
            window_copy_cursor_hyperlink_cb,
        );
    }
}

pub unsafe fn window_copy_size_changed(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let mut ctx: screen_write_ctx = zeroed();
        let search = (*data).searchmark.is_some();

        window_copy_clear_selection(wme);
        window_copy_clear_marks(wme);

        screen_write_start(&raw mut ctx, s);
        window_copy_write_lines(wme, &raw mut ctx, 0, screen_size_y(s));
        screen_write_stop(&raw mut ctx);

        if search && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 0);
        }
        (*data).searchx = (*data).cx as i32;
        (*data).searchy = (*data).cy as i32;
        (*data).searcho = (*data).oy as i32;
    }
}

pub unsafe fn window_copy_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let wme = wme.as_ptr();
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let gd: *mut grid = screen_grid((*data).backing);
        let mut wx = 0;
        let mut wy = 0;
        // int reflow;

        screen_resize(&mut *s, sx, sy, false);
        let mut cx = (*data).cx;
        if (*data).oy > (*gd).hsize + (*data).cy {
            (*data).oy = (*gd).hsize + (*data).cy;
        }
        let mut cy = (*gd).hsize + (*data).cy - (*data).oy;
        let reflow = (*gd).sx != sx;
        if reflow {
            (wx, wy) = grid_wrap_position(&*gd, cx, cy);
        }
        screen_resize_cursor(&mut *(*data).backing, sx, sy, true, false, false);
        if reflow {
            (cx, cy) = grid_unwrap_position(&*gd, wx, wy);
        }

        (*data).cx = cx;
        if cy < (*gd).hsize {
            (*data).cy = 0;
            (*data).oy = (*gd).hsize - cy;
        } else {
            (*data).cy = cy - (*gd).hsize;
            (*data).oy = 0;
        }

        window_copy_size_changed(wme);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_key_table(wme: *mut window_mode_entry) -> *const u8 {
    unsafe {
        if matches!(
            modekey::try_from(
                options_get_number_((*(*(*wme).wp).window).options_ptr(), "mode-keys") as i32
            ),
            Ok(modekey::MODEKEY_VI)
        ) {
            c!("copy-mode-vi")
        } else {
            c!("copy-mode")
        }
    }
}

pub unsafe fn window_copy_expand_search_string(cs: *mut window_copy_cmd_state) -> bool {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let ss = args_string((*cs).wargs, 0);

        if ss.is_null() || *ss == b'\0' {
            return false;
        }

        if args_has((*cs).args, 'F') {
            let expanded = format_single(
                null_mut(),
                &cstr_to_str(ss),
                null_mut(),
                null_mut(),
                null_mut(),
                (*wme).wp,
            );
            if *expanded == b'\0' {
                free_(expanded);
                return false;
            }
            (*data).set_searchstr(expanded);
            free_(expanded);
        } else {
            (*data).set_searchstr(ss);
        }
        true
    }
}

pub unsafe fn window_copy_cmd_append_selection(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let s = (*cs).s;

        if !s.is_null() {
            window_copy_append_selection(wme);
        }
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_append_selection_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let s = (*cs).s;

        if !s.is_null() {
            window_copy_append_selection(wme);
        }
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

pub unsafe fn window_copy_cmd_back_to_indentation(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        window_copy_cursor_back_to_indentation((*cs).wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_begin_selection(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme.cast();
        let c: *mut client = (*cs).c;
        let m = (*cs).m;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if !m.is_null() {
            window_copy_start_drag(c, m);
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        (*data).selflag = selflag::SEL_CHAR;
        window_copy_start_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_stop_selection(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
        (*data).lineflag = line_sel::LINE_SEL_NONE;
        (*data).selflag = selflag::SEL_CHAR;
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_bottom_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).cx = 0;
        (*data).cy = screen_size_y(&raw mut (*data).screen) - 1;

        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_cancel(_cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

pub unsafe fn window_copy_cmd_clear_selection(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

/// Expand a format argument of a copy mode command in the context of the command.
unsafe fn window_copy_expand(cs: *mut window_copy_cmd_state, arg: *const u8) -> *mut u8 {
    // SAFETY: `cs` is the live state of the running command and `arg` is a C string.
    unsafe {
        let (c, s, wl, wp) = ((*cs).c, (*cs).s, (*cs).wl, (*(*cs).wme).wp);
        format_single_cstr(null_mut(), arg, c, s, wl, wp)
    }
}

/// The expanded prefix and pipe command (each can be null) of copy-end-of-line and copy-line:
/// with `pipe`, argument 1 is the prefix and argument 0 the command, else argument 0 is the prefix.
unsafe fn window_copy_prefix_command(
    cs: *mut window_copy_cmd_state,
    pipe: bool,
) -> (*mut u8, *mut u8) {
    // SAFETY: `cs` is the live state of the running command; arguments exist for `count`.
    unsafe {
        let count = args_count((*cs).wargs);
        let arg0 = args_string((*cs).wargs, 0);
        let arg1 = args_string((*cs).wargs, 1);
        let mut prefix = null_mut();
        let mut command = null_mut();

        if pipe {
            if count == 2 {
                prefix = window_copy_expand(cs, arg1);
            }
            if !(*cs).s.is_null() && count > 0 && *arg0 != b'\0' {
                command = window_copy_expand(cs, arg0);
            }
        } else if count == 1 {
            prefix = window_copy_expand(cs, arg0);
        }
        (prefix, command)
    }
}

pub unsafe fn window_copy_do_copy_end_of_line(
    cs: *mut window_copy_cmd_state,
    pipe: i32,
    cancel: i32,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let s = (*cs).s;
        let mut np = (*wme).prefix;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let set_paste = !args_has((*cs).wargs, 'P');
        let set_clip = !args_has((*cs).wargs, 'C');
        let (prefix, command) = window_copy_prefix_command(cs, pipe != 0);

        let ocx = (*data).cx;
        let ocy = (*data).cy;
        let ooy = (*data).oy;

        window_copy_start_selection(wme);
        while np > 1 {
            window_copy_cursor_down(wme, 0);
            np -= 1;
        }
        window_copy_cursor_end_of_line(wme);

        if !s.is_null() {
            if pipe != 0 {
                window_copy_copy_pipe(wme, s, prefix, command, set_paste, set_clip);
            } else {
                window_copy_copy_selection(wme, prefix, set_paste, set_clip);
            }

            if cancel != 0 {
                free_(prefix);
                free_(command);
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
        }
        window_copy_clear_selection(wme);

        (*data).cx = ocx;
        (*data).cy = ocy;
        (*data).oy = ooy;

        free_(prefix);
        free_(command);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_copy_end_of_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_end_of_line(cs, 0, 0) }
}

pub unsafe fn window_copy_cmd_copy_end_of_line_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_end_of_line(cs, 0, 1) }
}

pub unsafe fn window_copy_cmd_copy_pipe_end_of_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_end_of_line(cs, 1, 0) }
}

pub unsafe fn window_copy_cmd_copy_pipe_end_of_line_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_end_of_line(cs, 1, 1) }
}

pub unsafe fn window_copy_do_copy_line(
    cs: *mut window_copy_cmd_state,
    pipe: i32,
    cancel: i32,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let s = (*cs).s;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;
        // ocx, ocy, ooy;
        let set_paste = !args_has((*cs).wargs, 'P');
        let set_clip = !args_has((*cs).wargs, 'C');
        let (prefix, command) = window_copy_prefix_command(cs, pipe != 0);

        let ocx = (*data).cx;
        let ocy = (*data).cy;
        let ooy = (*data).oy;

        (*data).selflag = selflag::SEL_CHAR;
        window_copy_cursor_start_of_line(wme);
        window_copy_start_selection(wme);
        while np > 1 {
            window_copy_cursor_down(wme, 0);
            np -= 1;
        }
        window_copy_cursor_end_of_line(wme);

        if !s.is_null() {
            if pipe != 0 {
                window_copy_copy_pipe(wme, s, prefix, command, set_paste, set_clip);
            } else {
                window_copy_copy_selection(wme, prefix, set_paste, set_clip);
            }

            if cancel != 0 {
                free_(prefix);
                free_(command);
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
        }
        window_copy_clear_selection(wme);

        (*data).cx = ocx;
        (*data).cy = ocy;
        (*data).oy = ooy;

        free_(prefix);
        free_(command);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_copy_line(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_line(cs, 0, 0) }
}

pub unsafe fn window_copy_cmd_copy_line_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_line(cs, 0, 1) }
}

pub unsafe fn window_copy_cmd_copy_pipe_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_line(cs, 1, 0) }
}

pub unsafe fn window_copy_cmd_copy_pipe_line_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe { window_copy_do_copy_line(cs, 1, 1) }
}

pub unsafe fn window_copy_cmd_copy_selection_no_clear(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let s: *mut session = (*cs).s;
        let mut prefix = null_mut();
        let arg0 = args_string((*cs).wargs, 0);
        let set_paste = !args_has((*cs).wargs, 'P');
        let set_clip = !args_has((*cs).wargs, 'C');

        if !arg0.is_null() {
            prefix = window_copy_expand(cs, arg0);
        }

        if !s.is_null() {
            window_copy_copy_selection(wme, prefix, set_paste, set_clip);
        }

        free_(prefix);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

pub unsafe fn window_copy_cmd_copy_selection(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;

        window_copy_cmd_copy_selection_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_copy_selection_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;

        window_copy_cmd_copy_selection_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

pub unsafe fn window_copy_cmd_cursor_down(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_down(wme, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_cursor_down_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        let cy = (*data).cy;
        while np != 0 {
            window_copy_cursor_down(wme, 0);
            np -= 1;
        }

        if cy == (*data).cy && (*data).oy == 0 {
            window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
        } else {
            window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
        }
    }
}

pub unsafe fn window_copy_cmd_cursor_left(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_left(wme);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_cursor_right(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_right(
                wme,
                ((*data).screen.sel.is_some() && (*data).rectflag) as i32,
            );
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

// Scroll line containing the cursor to the given position.

pub unsafe fn window_copy_cmd_scroll_to(
    cs: *mut window_copy_cmd_state,
    to: u32,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let scroll_up: i32 = (*data).cy as i32 - to as i32;
        let delta: u32 = scroll_up.unsigned_abs();
        let oy = screen_hsize((*data).backing) - (*data).oy;

        /*
         * oy is the maximum scroll down amount, while (*data).oy is the maximum
         * scroll up amount.
         */
        if scroll_up > 0 && (*data).oy >= delta {
            window_copy_scroll_up(wme, delta);
            (*data).cy -= delta;
        } else if scroll_up < 0 && oy >= delta {
            window_copy_scroll_down(wme, delta);
            (*data).cy += delta;
        }

        window_copy_update_selection_view(wme, 0, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

// Scroll line containing the cursor to the bottom.

pub unsafe fn window_copy_cmd_scroll_bottom(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();

        let bottom = screen_size_y(&raw mut (*data).screen) - 1;
        window_copy_cmd_scroll_to(cs, bottom)
    }
}

// Scroll line containing the cursor to the middle.

pub unsafe fn window_copy_cmd_scroll_middle(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();
        let mid_value = (screen_size_y(&raw mut (*data).screen) - 1) / 2;
        window_copy_cmd_scroll_to(cs, mid_value)
    }
}

// Scroll the pane to the mouse in the scrollbar.
pub unsafe fn window_copy_cmd_scroll_to_mouse(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wp = (*(*cs).wme).wp;
        let c = (*cs).c;
        let m = (*cs).m;
        let scroll_exit = args_has((*cs).wargs, 'e');

        // Without a client there is no slider position to follow (C crashes).
        if !c.is_null() {
            let (mut tty_ox, mut tty_oy, mut tty_sx, mut tty_sy) = (0, 0, 0, 0);
            tty_window_offset(
                &raw mut (*c).tty,
                &mut tty_ox,
                &mut tty_oy,
                &mut tty_sx,
                &mut tty_sy,
            );
            window_copy_scroll(wp, (*c).tty.mouse_slider_mpos, (*m).y, tty_oy, scroll_exit);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

// Scroll line containing the cursor to the top.

pub unsafe fn window_copy_cmd_scroll_top(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe { window_copy_cmd_scroll_to(cs, 0) }
}

pub unsafe fn window_copy_cmd_cursor_up(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_up(wme, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_centre_vertical(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        window_copy_update_cursor(wme, (*data).cx, (*(*wme).wp).sy / 2);
        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_centre_horizontal(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        window_copy_update_cursor(wme, (*(*wme).wp).sx / 2, (*data).cy);
        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_end_of_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;

        window_copy_cursor_end_of_line(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_halfpage_down(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        while np != 0 {
            if window_copy_pagedown1(wme, 1, (*data).scroll_exit) {
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_halfpage_down_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            if window_copy_pagedown1(wme, 1, true) {
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_halfpage_up(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_pageup1(wme, 1);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_toggle_position(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).hide_position = !(*data).hide_position;
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_history_bottom(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = (*data).backing;
        let old_oy = (*data).oy;

        let oy = screen_hsize(s) + (*data).cy - (*data).oy;
        if (*data).lineflag == line_sel::LINE_SEL_RIGHT_LEFT && oy == (*data).endsely {
            window_copy_other_end(wme);
        }

        (*data).cy = screen_size_y(&(*data).screen) - 1;
        (*data).cx = window_copy_cursor_limit(wme, screen_hsize(s) + (*data).cy, false);
        (*data).oy = 0;

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection(wme, 1, 0);
        if (*data).oy != old_oy {
            window_pane_scrollbar_show((*wme).wp, true);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_history_top(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let old_oy = (*data).oy;

        let oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        if (*data).lineflag == line_sel::LINE_SEL_LEFT_RIGHT && oy == (*data).sely {
            window_copy_other_end(wme);
        }

        (*data).cy = 0;
        (*data).cx = 0;
        (*data).oy = screen_hsize((*data).backing);

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection(wme, 1, 0);
        if (*data).oy != old_oy {
            window_pane_scrollbar_show((*wme).wp, true);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_jump_again(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        match (*data).jumptype {
            window_copy::WINDOW_COPY_JUMPFORWARD => {
                while np != 0 {
                    window_copy_cursor_jump(wme);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPBACKWARD => {
                while np != 0 {
                    window_copy_cursor_jump_back(wme);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOFORWARD => {
                while np != 0 {
                    window_copy_cursor_jump_to(wme);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOBACKWARD => {
                while np != 0 {
                    window_copy_cursor_jump_to_back(wme);
                    np -= 1;
                }
            }
            _ => (),
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_jump_reverse(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        match (*data).jumptype {
            window_copy::WINDOW_COPY_JUMPFORWARD => {
                while np != 0 {
                    window_copy_cursor_jump_back(wme);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPBACKWARD => {
                while np != 0 {
                    window_copy_cursor_jump(wme);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOFORWARD => {
                while np != 0 {
                    window_copy_cursor_jump_to_back(wme);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOBACKWARD => {
                while np != 0 {
                    window_copy_cursor_jump_to(wme);
                    np -= 1;
                }
            }
            _ => (),
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_middle_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).cx = 0;
        (*data).cy = (screen_size_y(&raw mut (*data).screen) - 1) / 2;

        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_previous_matching_bracket(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = (*data).backing;
        let open: [u8; 4] = *b"{[(\0";
        let close: [u8; 4] = *b"}])\0";

        let mut found: u8 = b'\0';
        let mut cp: *mut u8;
        let mut gc: grid_cell;

        'outer: while np != 0 {
            // Get cursor position and line length.
            let mut px = (*data).cx;
            let mut py = screen_hsize(s) + (*data).cy - (*data).oy;
            let mut xx = window_copy_find_length(wme, py);
            if xx == 0 {
                break;
            }

            // Get the current character. If not on a bracket, try the
            // previous. If still not, then behave like previous-word.
            let mut tried = false;
            'retry: loop {
                gc = grid_get_cell(&*screen_grid(s), px, py);
                if gc.data.size != 1 || gc.flags.intersects(grid_flag::PADDING) {
                    cp = null_mut();
                } else {
                    found = gc.data.data[0];
                    cp = libc::strchr((&raw const close).cast(), found as i32);
                }
                if cp.is_null() {
                    if (*data).modekeys == modekey::MODEKEY_EMACS {
                        if !tried && px > 0 {
                            px -= 1;
                            tried = true;
                            continue 'retry;
                        }
                        window_copy_cursor_previous_word(wme, (&raw const close).cast(), 1);
                    }

                    np -= 1;
                    continue 'outer;
                }
                let start = open[cp.offset_from_unsigned((&raw const close).cast())];

                // Walk backward until the matching bracket is reached.
                let mut n: u32 = 1;
                let mut failed = 0;
                loop {
                    if px == 0 {
                        if py == 0 {
                            failed = 1;
                            break;
                        }
                        loop {
                            py -= 1;
                            xx = window_copy_find_length(wme, py);
                            if !(xx == 0 && py > 0) {
                                break;
                            }
                        }
                        if xx == 0 && py == 0 {
                            failed = 1;
                            break;
                        }
                        px = xx - 1;
                    } else {
                        px -= 1;
                    }

                    gc = grid_get_cell(&*screen_grid(s), px, py);
                    if gc.data.size == 1 && !gc.flags.intersects(grid_flag::PADDING) {
                        if gc.data.data[0] == found {
                            n += 1;
                        } else if gc.data.data[0] == start {
                            n -= 1;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }

                // Move the cursor to the found location if any.
                if failed == 0 {
                    window_copy_scroll_to(wme, px, py, false);
                }
                break;
            } // retry
            np -= 1;
        }

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_matching_bracket(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = (*data).backing;
        let open: [u8; 4] = *b"{[(\0";
        let close: [u8; 4] = *b"}])\0";

        let mut found = b'\0';
        let mut gc: grid_cell;
        let mut cp;

        'outer: while np != 0 {
            // Get cursor position and line length.
            let mut px = (*data).cx;
            let mut py = screen_hsize(s) + (*data).cy - (*data).oy;
            let mut xx = window_copy_find_length(wme, py);
            let yy = screen_hsize(s) + screen_size_y(s) - 1;
            if xx == 0 {
                break;
            }

            // Get the current character. If not on a bracket, try the
            // next. If still not, then behave like next-word.
            let mut tried = false;
            'retry: loop {
                gc = grid_get_cell(&*screen_grid(s), px, py);
                if gc.data.size != 1 || gc.flags.intersects(grid_flag::PADDING) {
                    cp = null_mut();
                } else {
                    found = gc.data.data[0];

                    // In vi mode, attempt to move to previous bracket if a
                    // closing bracket is found first. If this fails,
                    // return to the original cursor position.
                    cp = libc::strchr((&raw const close).cast(), found as i32);
                    if !cp.is_null() && (*data).modekeys == modekey::MODEKEY_VI {
                        let sx = (*data).cx;
                        let sy = screen_hsize(s) + (*data).cy - (*data).oy;

                        window_copy_scroll_to(wme, px, py, false);
                        window_copy_cmd_previous_matching_bracket(cs);

                        px = (*data).cx;
                        py = screen_hsize(s) + (*data).cy - (*data).oy;
                        gc = grid_get_cell(&*screen_grid(s), px, py);
                        if gc.data.size == 1
                            && !gc.flags.intersects(grid_flag::PADDING)
                            && !libc::strchr((&raw const close).cast(), gc.data.data[0] as i32)
                                .is_null()
                        {
                            window_copy_scroll_to(wme, sx, sy, false);
                        }
                        break;
                    }

                    cp = libc::strchr((&raw const open).cast(), found as i32);
                }
                if cp.is_null() {
                    if (*data).modekeys == modekey::MODEKEY_EMACS {
                        if !tried && px <= xx {
                            px += 1;
                            tried = true;
                            continue 'retry;
                        }
                        window_copy_cursor_next_word_end(wme, (&raw const open).cast(), 0);
                        np -= 1;
                        continue 'outer;
                    }
                    // For vi, continue searching for bracket until EOL.
                    if px > xx {
                        if py == yy {
                            np -= 1;
                            continue 'outer;
                        }
                        let gl: *mut grid_line = grid_get_line(&mut *screen_grid(s), py);
                        if !(*gl).flags.intersects(grid_line_flag::WRAPPED) {
                            np -= 1;
                            continue 'outer;
                        }
                        if (*gl).cellsize as u32 > (*screen_grid(s)).sx {
                            np -= 1;
                            continue 'outer;
                        }
                        px = 0;
                        py += 1;
                        xx = window_copy_find_length(wme, py);
                    } else {
                        px += 1;
                    }
                    continue 'retry;
                }
                let end = close[cp.offset_from_unsigned((&raw const open).cast())];

                // Walk forward until the matching bracket is reached.
                let mut n = 1;
                let mut failed = false;
                loop {
                    if px > xx {
                        if py == yy {
                            failed = true;
                            break;
                        }
                        px = 0;
                        py += 1;
                        xx = window_copy_find_length(wme, py);
                    } else {
                        px += 1;
                    }

                    gc = grid_get_cell(&*screen_grid(s), px, py);
                    if gc.data.size == 1 && !gc.flags.intersects(grid_flag::PADDING) {
                        if gc.data.data[0] == found {
                            n += 1;
                        } else if gc.data.data[0] == end {
                            n -= 1;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }

                // Move the cursor to the found location if any.
                if !failed {
                    window_copy_scroll_to(wme, px, py, false);
                }
                break;
            }
            np -= 1;
        }

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_paragraph(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_next_paragraph(wme);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_space(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_next_word(wme, c!(""));
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_space_end(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np: u32 = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_next_word_end(wme, c!(""), 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_word(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        let separators = options_get_string_((*(*cs).s).options_ptr(), "word-separators");

        while np != 0 {
            window_copy_cursor_next_word(wme, separators);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_word_end(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        let separators = options_get_string_((*(*cs).s).options_ptr(), "word-separators");

        while np != 0 {
            window_copy_cursor_next_word_end(wme, separators, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_other_end(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let np = (*wme).prefix;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).selflag = selflag::SEL_CHAR;
        if !np.is_multiple_of(2) {
            window_copy_other_end(wme);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_selection_mode(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let so: *mut options = (*(*cs).s).options_ptr();
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s = args_string((*cs).wargs, 0);

        if s.is_null() || strcaseeq_(s, "char") || strcaseeq_(s, "c") {
            (*data).selflag = selflag::SEL_CHAR;
        } else if strcaseeq_(s, "word") || strcaseeq_(s, "w") {
            (*data).set_separators(options_get_string_(so, "word-separators"));
            (*data).selflag = selflag::SEL_WORD;
        } else if strcaseeq_(s, "line") || strcaseeq_(s, "l") {
            (*data).selflag = selflag::SEL_LINE;
            if (*data).screen.sel.is_none() {
                return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
            }

            // Line selection normally starts with select-line, which sets up the reset positions
            // used when the cursor changes direction. Do the same when changing an existing
            // selection to line mode.
            let (fx, fy) = if (*data).cursordrag == cursordrag::CURSORDRAG_SEL {
                ((*data).endselx, (*data).endsely)
            } else {
                ((*data).selx, (*data).sely)
            };

            let mut sx = (*data).selx;
            let mut sy = (*data).sely;
            let mut ex = (*data).endselx;
            let mut ey = (*data).endsely;
            if ey < sy || (ey == sy && ex < sx) {
                std::mem::swap(&mut sx, &mut ex);
                std::mem::swap(&mut sy, &mut ey);
            }
            // SAFETY: nothing changes the backing grid while the readers live.
            let mut gr = grid_reader::new(&*screen_grid((*data).backing), sx, sy);
            gr.cursor_start_of_line(1);
            (sx, sy) = gr.get_cursor();
            let mut gr = grid_reader::new(&*screen_grid((*data).backing), ex, ey);
            gr.cursor_end_of_line(1, 0);
            (ex, ey) = gr.get_cursor();

            (*data).rectflag = false;
            (*data).selx = sx;
            (*data).selrx = sx;
            (*data).sely = sy;
            (*data).selry = sy;
            (*data).endselx = ex;
            (*data).endselrx = ex;
            (*data).endsely = ey;
            (*data).endselry = ey;

            let x = (*data).cx;
            let y = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            (*data).dx = fx;
            (*data).dy = fy;
            if (*data).cursordrag != cursordrag::CURSORDRAG_NONE && (y < fy || (y == fy && x < fx))
            {
                (*data).lineflag = line_sel::LINE_SEL_RIGHT_LEFT;
                (*data).cursordrag = cursordrag::CURSORDRAG_SEL;
                window_copy_scroll_to(wme, sx, sy, true);
            } else {
                (*data).lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
                if (*data).cursordrag != cursordrag::CURSORDRAG_NONE {
                    (*data).cursordrag = cursordrag::CURSORDRAG_ENDSEL;
                    let x = window_copy_cursor_limit(wme, ey, false);
                    window_copy_scroll_to(wme, x, ey, true);
                }
            }
            if (*data).cursordrag == cursordrag::CURSORDRAG_NONE {
                window_copy_set_selection(wme, 0, 0);
            }
            return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_page_down(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        while np != 0 {
            if window_copy_pagedown1(wme, 0, (*data).scroll_exit) {
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_page_down_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            if window_copy_pagedown1(wme, 0, true) {
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_page_up(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_pageup1(wme, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_previous_paragraph(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_previous_paragraph(wme);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_previous_space(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_previous_word(wme, c!(""), 1);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_previous_word(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let mut np = (*wme).prefix;

        let separators = options_get_string_((*(*cs).s).options_ptr(), "word-separators");

        while np != 0 {
            window_copy_cursor_previous_word(wme, separators, 1);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_rectangle_on(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        window_copy_rectangle_set(wme, true);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_rectangle_off(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        window_copy_rectangle_set(wme, false);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_rectangle_toggle(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        window_copy_rectangle_set(wme, !(*data).rectflag);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_scroll_exit_on(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();

        (*data).scroll_exit = true;

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_scroll_exit_off(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();

        (*data).scroll_exit = false;

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_scroll_exit_toggle(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();

        (*data).scroll_exit = !(*data).scroll_exit;

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_scroll_down(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        // If at the bottom and scroll_exit is active with no selection, cancel/exit copy-mode.
        // Otherwise nothing can change, so return WINDOW_COPY_CMD_NOTHING.
        if (*data).oy == 0 {
            if (*data).scroll_exit && (*data).screen.sel.is_none() {
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        // With a selection but no active drag, only scroll the view.
        let dragging = !(*cs).c.is_null() && (*(*cs).c).tty.mouse_drag_flag != 0;
        if (*data).screen.sel.is_some() && !dragging {
            (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
            (*data).lineflag = line_sel::LINE_SEL_NONE;
            // Move down in the history.
            window_copy_scroll_up(wme, np);
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        while np != 0 {
            window_copy_cursor_down(wme, 1);
            np -= 1;
        }
        if (*data).scroll_exit && (*data).oy == 0 && (*data).screen.sel.is_none() {
            window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
        } else {
            window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
        }
    }
}

pub unsafe fn window_copy_cmd_scroll_down_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        // With a selection but no active drag, only scroll the view.
        let dragging = !(*cs).c.is_null() && (*(*cs).c).tty.mouse_drag_flag != 0;
        if (*data).screen.sel.is_some() && !dragging {
            (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
            (*data).lineflag = line_sel::LINE_SEL_NONE;
            // Move down in the history.
            window_copy_scroll_up(wme, np);
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        while np != 0 {
            window_copy_cursor_down(wme, 1);
            np -= 1;
        }
        if (*data).oy == 0 {
            window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
        } else {
            window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
        }
    }
}

pub unsafe fn window_copy_cmd_scroll_up(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        // If at the top, nothing can change, so return WINDOW_COPY_CMD_NOTHING and do not repaint
        // anything.
        if (*data).oy == screen_hsize((*data).backing) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        // With a selection but no active drag, only scroll the view.
        let dragging = !(*cs).c.is_null() && (*(*cs).c).tty.mouse_drag_flag != 0;
        if (*data).screen.sel.is_some() && !dragging {
            (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
            (*data).lineflag = line_sel::LINE_SEL_NONE;
            // Move up in the history.
            window_copy_scroll_down(wme, np);
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        while np != 0 {
            window_copy_cursor_up(wme, 1);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_again(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        if (*data).searchtype == window_copy::WINDOW_COPY_SEARCHUP {
            while np != 0 {
                window_copy_search_up(wme, (*data).searchregex);
                np -= 1;
            }
        } else if (*data).searchtype == window_copy::WINDOW_COPY_SEARCHDOWN {
            while np != 0 {
                window_copy_search_down(wme, (*data).searchregex);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_reverse(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        if (*data).searchtype == window_copy::WINDOW_COPY_SEARCHUP {
            while np != 0 {
                window_copy_search_down(wme, (*data).searchregex);
                np -= 1;
            }
        } else if (*data).searchtype == window_copy::WINDOW_COPY_SEARCHDOWN {
            while np != 0 {
                window_copy_search_up(wme, (*data).searchregex);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_select_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        (*data).lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        (*data).rectflag = false;
        (*data).selflag = selflag::SEL_LINE;
        (*data).dx = (*data).cx;
        (*data).dy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        window_copy_cursor_start_of_line(wme);
        (*data).selrx = (*data).cx;
        (*data).selry = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).endselry = (*data).selry;
        window_copy_start_selection(wme);
        window_copy_cursor_end_of_line(wme);
        (*data).endselry = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).endselrx = window_copy_find_length(wme, (*data).endselry);
        while np > 1 {
            window_copy_cursor_down(wme, 0);
            window_copy_cursor_end_of_line(wme);
            np -= 1;
        }

        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_select_word(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let session_options: *mut options = (*(*cs).s).options_ptr();
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        // u_int px, py, nextx, nexty;

        (*data).lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        (*data).rectflag = false;
        (*data).selflag = selflag::SEL_WORD;
        (*data).dx = (*data).cx;
        (*data).dy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        (*data).set_separators(options_get_string_(session_options, "word-separators"));
        window_copy_cursor_previous_word(wme, (*data).separators_ptr(), 0);
        let px = (*data).cx;
        let py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).selrx = px;
        (*data).selry = py;
        window_copy_start_selection(wme);

        // Handle single character words.
        let mut nextx = px + 1;
        let mut nexty = py;
        if grid_get_line(&mut *screen_grid((*data).backing), nexty)
            .flags
            .intersects(grid_line_flag::WRAPPED)
            && nextx > screen_size_x((*data).backing) - 1
        {
            nextx = 0;
            nexty += 1;
        }
        if px >= window_copy_find_length(wme, py)
            || !window_copy_in_set(wme, nextx, nexty, WHITESPACE)
        {
            window_copy_cursor_next_word_end(wme, (*data).separators_ptr(), 1);
        } else {
            window_copy_update_cursor(wme, px, (*data).cy);
            if window_copy_update_selection(wme, 1, 1) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        }
        (*data).endselrx = (*data).cx;
        (*data).endselry = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        if (*data).dy > (*data).endselry {
            (*data).dy = (*data).endselry;
            (*data).dx = (*data).endselrx;
        } else if (*data).dx > (*data).endselrx {
            (*data).dx = (*data).endselrx;
        }

        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_set_mark(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();

        (*data).mx = (*data).cx;
        (*data).my = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).showmark = 1;
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_start_of_line(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        window_copy_cursor_start_of_line((*cs).wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_top_line(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).cx = 0;
        (*data).cy = 0;

        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_copy_pipe_no_clear(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let s: *mut session = (*cs).s;
        let mut command = null_mut();
        let mut prefix = null_mut();
        let arg0 = args_string((*cs).wargs, 0);
        let arg1 = args_string((*cs).wargs, 1);
        let set_paste = !args_has((*cs).wargs, 'P');
        let set_clip = !args_has((*cs).wargs, 'C');

        if !arg1.is_null() {
            prefix = window_copy_expand(cs, arg1);
        }

        if !s.is_null() && !arg0.is_null() && *arg0 != b'\0' {
            command = window_copy_expand(cs, arg0);
        }
        window_copy_copy_pipe(wme, s, prefix, command, set_paste, set_clip);
        free_(command);

        free_(prefix);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

pub unsafe fn window_copy_cmd_copy_pipe(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_cmd_copy_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_copy_pipe_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_cmd_copy_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

pub unsafe fn window_copy_cmd_pipe_no_clear(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let s: *mut session = (*cs).s;
        let mut command = null_mut();
        let arg0 = args_string((*cs).wargs, 0);

        if !s.is_null() && !arg0.is_null() && *arg0 != b'\0' {
            command = window_copy_expand(cs, arg0);
        }
        window_copy_pipe(wme, s, command);
        free_(command);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_pipe(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_cmd_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_pipe_and_cancel(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_cmd_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

pub unsafe fn window_copy_cmd_goto_line(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let arg0 = args_string((*cs).wargs, 0);

        if *arg0 != b'\0' {
            window_copy_goto_line(wme, arg0);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

/// The characters of a string, and an item of size 0 at the end (the value of `jumpchar`).
///
/// # Safety
/// `arg` is a NUL-terminated string.
unsafe fn window_copy_jumpchar(arg: *const u8) -> Option<Vec<utf8_data>> {
    // SAFETY: arg is a NUL-terminated string.
    let mut chars = utf8_from_bytes(unsafe { CStr::from_ptr(arg.cast()) }.to_bytes());
    chars.push(utf8_data::default());
    Some(chars)
}

pub unsafe fn window_copy_cmd_jump_backward(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;
        let arg0 = args_string((*cs).wargs, 0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPBACKWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_jump_back(wme);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_jump_forward(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;
        let arg0 = args_string((*cs).wargs, 0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPFORWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_jump(wme);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_jump_to_backward(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;
        let arg0 = args_string((*cs).wargs, 0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPTOBACKWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_jump_to_back(wme);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_jump_to_forward(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;
        let arg0 = args_string((*cs).wargs, 0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPTOFORWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_jump_to(wme);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_jump_to_mark(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_jump_to_mark(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_next_prompt(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_cursor_prompt(wme, 1, args_has((*cs).wargs, 'o'));
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_previous_prompt(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;

        window_copy_cursor_prompt(wme, 0, args_has((*cs).wargs, 'o'));
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_backward(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        if !window_copy_expand_search_string(cs) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }

        if (*data).searchstr.is_some() {
            (*data).searchtype = window_copy::WINDOW_COPY_SEARCHUP;
            (*data).searchregex = 1;
            (*data).timeout = 0;
            while np != 0 {
                window_copy_search_up(wme, 1);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_backward_text(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        if !window_copy_expand_search_string(cs) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }

        if (*data).searchstr.is_some() {
            (*data).searchtype = window_copy::WINDOW_COPY_SEARCHUP;
            (*data).searchregex = 0;
            (*data).timeout = 0;
            while np != 0 {
                window_copy_search_up(wme, 0);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_forward(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        if !window_copy_expand_search_string(cs) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }

        if (*data).searchstr.is_some() {
            (*data).searchtype = window_copy::WINDOW_COPY_SEARCHDOWN;
            (*data).searchregex = 1;
            (*data).timeout = 0;
            while np != 0 {
                window_copy_search_down(wme, 1);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_forward_text(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut np = (*wme).prefix;

        if !window_copy_expand_search_string(cs) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }

        if (*data).searchstr.is_some() {
            (*data).searchtype = window_copy::WINDOW_COPY_SEARCHDOWN;
            (*data).searchregex = 0;
            (*data).timeout = 0;
            while np != 0 {
                window_copy_search_down(wme, 0);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_search_backward_incremental(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut arg1 = args_string((*cs).wargs, 0);
        let ss = (*data).searchstr_ptr();
        let mut action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;

        (*data).timeout = 0;

        // log_debug("%s: %s", __func__, arg1);

        let prefix = *arg1;
        arg1 = arg1.add(1);
        if (*data).searchx == -1 || (*data).searchy == -1 {
            (*data).searchx = (*data).cx as i32;
            (*data).searchy = (*data).cy as i32;
            (*data).searcho = (*data).oy as i32;
        } else if !ss.is_null() && libc::strcmp(arg1, ss) != 0 {
            (*data).cx = (*data).searchx as u32;
            (*data).cy = (*data).searchy as u32;
            (*data).oy = (*data).searcho as u32;
            // As in C 3.8 this replaces the x position by the limit of the line.
            (*data).cx = window_copy_cursor_limit(
                wme,
                screen_hsize((*data).backing) + (*data).cy - (*data).oy,
                false,
            );
            action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
        if *arg1 == b'\0' {
            window_copy_clear_marks(wme);
            return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
        match prefix {
            b'=' | b'-' => {
                (*data).searchtype = window_copy::WINDOW_COPY_SEARCHUP;
                (*data).searchregex = 0;
                (*data).set_searchstr(arg1);
                if !window_copy_search_up(wme, 0) {
                    window_copy_clear_marks(wme);
                    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
                }
            }
            b'+' => {
                (*data).searchtype = window_copy::WINDOW_COPY_SEARCHDOWN;
                (*data).searchregex = 0;
                (*data).set_searchstr(arg1);
                if !window_copy_search_down(wme, 0) {
                    window_copy_clear_marks(wme);
                    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
                }
            }
            _ => (),
        }
        action
    }
}

pub unsafe fn window_copy_cmd_search_forward_incremental(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut arg1 = args_string((*cs).wargs, 0);
        let ss = (*data).searchstr_ptr();
        let mut action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;

        (*data).timeout = 0;

        // log_debug("%s: %s", __func__, arg1);

        let prefix = *arg1;
        arg1 = arg1.add(1);
        if (*data).searchx == -1 || (*data).searchy == -1 {
            (*data).searchx = (*data).cx as i32;
            (*data).searchy = (*data).cy as i32;
            (*data).searcho = (*data).oy as i32;
        } else if !ss.is_null() && libc::strcmp(arg1, ss) != 0 {
            (*data).cx = (*data).searchx as u32;
            (*data).cy = (*data).searchy as u32;
            (*data).oy = (*data).searcho as u32;
            // As in C 3.8 this replaces the x position by the limit of the line.
            (*data).cx = window_copy_cursor_limit(
                wme,
                screen_hsize((*data).backing) + (*data).cy - (*data).oy,
                false,
            );
            action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
        if *arg1 == b'\0' {
            window_copy_clear_marks(wme);
            return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
        match prefix {
            b'=' | b'+' => {
                (*data).searchtype = window_copy::WINDOW_COPY_SEARCHDOWN;
                (*data).searchregex = 0;
                (*data).set_searchstr(arg1);
                if !window_copy_search_down(wme, 0) {
                    window_copy_clear_marks(wme);
                    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
                }
            }
            b'-' => {
                (*data).searchtype = window_copy::WINDOW_COPY_SEARCHUP;
                (*data).searchregex = 0;
                (*data).set_searchstr(arg1);
                if !window_copy_search_up(wme, 0) {
                    window_copy_clear_marks(wme);
                    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
                }
            }
            _ => (),
        }
        action
    }
}

/// Reconcile the backing screen with the live pane, incrementally if possible and otherwise by
/// recloning, then reposition the view. When following, jump to the bottom so new output stays
/// visible; otherwise keep the same lines on screen. Driven by the automatic refresh timer.
unsafe fn window_copy_do_refresh(wme: *mut window_mode_entry, follow: bool) {
    unsafe {
        let wp: *mut window_pane = (*wme).swp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if (*data).oy > screen_hsize((*data).backing) {
            (*data).oy = screen_hsize((*data).backing);
        }
        let oy_from_top = screen_hsize((*data).backing) - (*data).oy;

        if !window_copy_sync_backing(wme) {
            screen_free(&mut *(*data).backing);
            free_((*data).backing);
            (*data).backing = window_copy_clone_screen(
                &raw mut (*wp).base,
                &raw mut (*data).screen,
                null_mut(),
                null_mut(),
                ((*wme).swp != (*wme).wp) as i32,
            );
        }

        if follow {
            (*data).cy = screen_size_y(&raw mut (*data).screen) - 1;
            (*data).cx =
                window_copy_cursor_limit(wme, screen_hsize((*data).backing) + (*data).cy, false);
            (*data).oy = 0;
        } else if oy_from_top <= screen_hsize((*data).backing) {
            (*data).oy = screen_hsize((*data).backing) - oy_from_top;
        } else {
            (*data).cy = 0;
            (*data).oy = screen_hsize((*data).backing);
        }

        window_copy_sync_snapshot(data, screen_grid(&raw mut (*wp).base));
        window_copy_size_changed(wme);
    }
}

unsafe fn window_copy_refresh_arm(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: WINDOW_COPY_REFRESH_INTERVAL,
        };

        if (*data).refresh_active {
            (*data).refresh_timer.add(Some(&tv));
        }
    }
}

/// The timer of the refresh of the copy of the pane. A mode that is gone does nothing.
extern "C-unwind" fn window_copy_refresh_timer(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let Some(wme) = window_mode_entry_find(id_from_bits(arg)) else {
        return;
    };
    // SAFETY: the entry is in the table and its mode is a copy mode, so `wp` and `data` are valid
    // (the timer is deleted when the mode is freed).
    unsafe {
        let wme = wme.as_ptr();
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if window_pane_mode_first(wp) != wme || !(*data).refresh_active {
            return;
        }

        // Skip the refresh while a selection is being made, otherwise it would move; only follow
        // new output if the cursor is still at the bottom.
        if (*wp)
            .flags
            .intersects(window_pane_flags::PANE_UNSEENCHANGES)
            && (*data).screen.sel.is_none()
            && (*data).cursordrag == cursordrag::CURSORDRAG_NONE
        {
            let follow =
                (*data).oy == 0 && (*data).cy == screen_size_y(&raw mut (*data).screen) - 1;
            window_copy_do_refresh(wme, follow);
            window_copy_redraw_screen(wme);
            // The timer runs outside key handling, so force a repaint.
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
            (*wp).flags &= !window_pane_flags::PANE_UNSEENCHANGES;
        }

        window_copy_refresh_arm(wme);
    }
}

unsafe fn window_copy_refresh_allowed(wme: *mut window_mode_entry) -> bool {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        // Do not refresh a view of another pane (copy-mode -s): the source may disappear and
        // changes are not tracked on this pane.
        !((*data).viewmode != 0 || (*wme).swp != (*wme).wp)
    }
}

unsafe fn window_copy_refresh_start(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if !window_copy_refresh_allowed(wme) || (*data).refresh_active {
            return;
        }
        (*data).refresh_active = true;
        window_copy_refresh_arm(wme);
    }
}

unsafe fn window_copy_refresh_stop(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).refresh_active = false;
        (*data).refresh_timer.del();
    }
}

pub unsafe fn window_copy_cmd_refresh_now(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let wme = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let wp = (*wme).wp;

        if !window_copy_refresh_allowed(wme) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        let follow = (*data).oy == 0 && (*data).cy == screen_size_y(&raw mut (*data).screen) - 1;
        window_copy_do_refresh(wme, follow);
        (*wp).flags &= !window_pane_flags::PANE_UNSEENCHANGES;

        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

pub unsafe fn window_copy_cmd_refresh_on(cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    unsafe {
        window_copy_refresh_start((*cs).wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_refresh_off(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        window_copy_refresh_stop((*cs).wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

pub unsafe fn window_copy_cmd_refresh_toggle(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        let data: *mut window_copy_mode_data = (*(*cs).wme).data.cast();

        if (*data).refresh_active {
            window_copy_refresh_stop((*cs).wme);
        } else {
            window_copy_refresh_start((*cs).wme);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

/// Put the cursor line in the middle of the pane, then at the top, then at the bottom.
pub unsafe fn window_copy_cmd_recentre_top_bottom(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    #[derive(Copy, Clone)]
    enum target {
        Middle,
        Top,
        Bottom,
    }

    unsafe {
        let wme: *mut window_mode_entry = (*cs).wme;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let cy = (*data).cy;
        let sy = screen_size_y(&raw mut (*data).screen) - 1;
        let sm = sy / 2;

        let backing_row = screen_hsize((*data).backing)
            .wrapping_add(cy)
            .wrapping_sub((*data).oy);
        if (*data).recentre_line != backing_row {
            (*data).recentre_state = recentre_state::RECENTRE_MIDDLE;
            (*data).recentre_line = backing_row;
        }

        let target = match (*data).recentre_state {
            recentre_state::RECENTRE_MIDDLE => {
                (*data).recentre_state = recentre_state::RECENTRE_TOP;
                target::Middle
            }
            recentre_state::RECENTRE_TOP => {
                (*data).recentre_state = recentre_state::RECENTRE_BOTTOM;
                target::Top
            }
            recentre_state::RECENTRE_BOTTOM => {
                (*data).recentre_state = recentre_state::RECENTRE_MIDDLE;
                target::Bottom
            }
        };

        // The sums wrap as in C: the offset gets smaller when the window scrolls up.
        let oy = (*data).oy;
        match target {
            target::Middle => {
                if cy < sm {
                    window_copy_scroll_down(wme, sm - cy);
                } else if cy > sm {
                    window_copy_scroll_up(wme, cy - sm);
                }
                if (*data).oy != oy {
                    (*data).cy = cy.wrapping_add((*data).oy.wrapping_sub(oy));
                }
            }
            target::Top => {
                window_copy_scroll_up(wme, cy);
                (*data).cy = cy.wrapping_sub(oy.wrapping_sub((*data).oy));
            }
            target::Bottom => {
                window_copy_scroll_down(wme, sy - cy);
                (*data).cy = cy.wrapping_add((*data).oy.wrapping_sub(oy));
            }
        }
        window_copy_update_selection_view(wme, 0, 0);

        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

#[repr(C)]
struct window_copy_cmd_table_entry {
    command: &'static str,
    args: args_parse,
    clear: window_copy_cmd_clear,
    f: unsafe fn(*mut window_copy_cmd_state) -> window_copy_cmd_action,
}

/// The commands a read-only client may not use (C 3.8 has a flag for the others in its table):
/// copying, pipes, selections, jumps, searches and the scroll exit switches.
const WINDOW_COPY_CMD_NOT_READONLY: [&str; 46] = [
    "append-selection",
    "append-selection-and-cancel",
    "begin-selection",
    "clear-selection",
    "copy-end-of-line",
    "copy-end-of-line-and-cancel",
    "copy-pipe-end-of-line",
    "copy-pipe-end-of-line-and-cancel",
    "copy-line",
    "copy-line-and-cancel",
    "copy-pipe-line",
    "copy-pipe-line-and-cancel",
    "copy-pipe-no-clear",
    "copy-pipe",
    "copy-pipe-and-cancel",
    "copy-selection-no-clear",
    "copy-selection",
    "copy-selection-and-cancel",
    "jump-again",
    "jump-backward",
    "jump-forward",
    "jump-reverse",
    "jump-to-backward",
    "jump-to-forward",
    "other-end",
    "pipe-no-clear",
    "pipe",
    "pipe-and-cancel",
    "rectangle-on",
    "rectangle-off",
    "rectangle-toggle",
    "scroll-exit-on",
    "scroll-exit-off",
    "scroll-exit-toggle",
    "search-again",
    "search-backward",
    "search-backward-text",
    "search-backward-incremental",
    "search-forward",
    "search-forward-text",
    "search-forward-incremental",
    "search-reverse",
    "select-line",
    "select-word",
    "selection-mode",
    "stop-selection",
];

static WINDOW_COPY_CMD_TABLE: [window_copy_cmd_table_entry; 99] = [
    window_copy_cmd_table_entry {
        command: "append-selection",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_append_selection,
    },
    window_copy_cmd_table_entry {
        command: "append-selection-and-cancel",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_append_selection_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "back-to-indentation",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_back_to_indentation,
    },
    window_copy_cmd_table_entry {
        command: "begin-selection",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_begin_selection,
    },
    window_copy_cmd_table_entry {
        command: "bottom-line",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_bottom_line,
    },
    window_copy_cmd_table_entry {
        command: "cancel",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_cancel,
    },
    window_copy_cmd_table_entry {
        command: "clear-selection",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_clear_selection,
    },
    window_copy_cmd_table_entry {
        command: "copy-end-of-line",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_end_of_line,
    },
    window_copy_cmd_table_entry {
        command: "copy-end-of-line-and-cancel",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_end_of_line_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe-end-of-line",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe_end_of_line,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe-end-of-line-and-cancel",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe_end_of_line_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "copy-line",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_line,
    },
    window_copy_cmd_table_entry {
        command: "copy-line-and-cancel",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_line_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe-line",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe_line,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe-line-and-cancel",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe_line_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe-no-clear",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_copy_pipe_no_clear,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe,
    },
    window_copy_cmd_table_entry {
        command: "copy-pipe-and-cancel",
        args: args_parse::new("CP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "copy-selection-no-clear",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_copy_selection_no_clear,
    },
    window_copy_cmd_table_entry {
        command: "copy-selection",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_selection,
    },
    window_copy_cmd_table_entry {
        command: "copy-selection-and-cancel",
        args: args_parse::new("CP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_selection_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "cursor-down",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_cursor_down,
    },
    window_copy_cmd_table_entry {
        command: "cursor-down-and-cancel",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_cursor_down_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "cursor-left",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_cursor_left,
    },
    window_copy_cmd_table_entry {
        command: "cursor-right",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_cursor_right,
    },
    window_copy_cmd_table_entry {
        command: "cursor-up",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_cursor_up,
    },
    window_copy_cmd_table_entry {
        command: "cursor-centre-vertical",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_centre_vertical,
    },
    window_copy_cmd_table_entry {
        command: "cursor-centre-horizontal",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_centre_horizontal,
    },
    window_copy_cmd_table_entry {
        command: "end-of-line",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_end_of_line,
    },
    window_copy_cmd_table_entry {
        command: "goto-line",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_goto_line,
    },
    window_copy_cmd_table_entry {
        command: "halfpage-down",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_halfpage_down,
    },
    window_copy_cmd_table_entry {
        command: "halfpage-down-and-cancel",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_halfpage_down_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "halfpage-up",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_halfpage_up,
    },
    window_copy_cmd_table_entry {
        command: "history-bottom",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_history_bottom,
    },
    window_copy_cmd_table_entry {
        command: "history-top",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_history_top,
    },
    window_copy_cmd_table_entry {
        command: "jump-again",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_jump_again,
    },
    window_copy_cmd_table_entry {
        command: "jump-backward",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_jump_backward,
    },
    window_copy_cmd_table_entry {
        command: "jump-forward",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_jump_forward,
    },
    window_copy_cmd_table_entry {
        command: "jump-reverse",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_jump_reverse,
    },
    window_copy_cmd_table_entry {
        command: "jump-to-backward",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_jump_to_backward,
    },
    window_copy_cmd_table_entry {
        command: "jump-to-forward",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_jump_to_forward,
    },
    window_copy_cmd_table_entry {
        command: "jump-to-mark",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_jump_to_mark,
    },
    window_copy_cmd_table_entry {
        command: "line-numbers-on",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_line_numbers_on,
    },
    window_copy_cmd_table_entry {
        command: "line-numbers-off",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_line_numbers_off,
    },
    window_copy_cmd_table_entry {
        command: "line-numbers-toggle",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_line_numbers_toggle,
    },
    window_copy_cmd_table_entry {
        command: "next-prompt",
        args: args_parse::new("o", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_next_prompt,
    },
    window_copy_cmd_table_entry {
        command: "previous-prompt",
        args: args_parse::new("o", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_previous_prompt,
    },
    window_copy_cmd_table_entry {
        command: "middle-line",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_middle_line,
    },
    window_copy_cmd_table_entry {
        command: "next-matching-bracket",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_next_matching_bracket,
    },
    window_copy_cmd_table_entry {
        command: "next-paragraph",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_next_paragraph,
    },
    window_copy_cmd_table_entry {
        command: "next-space",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_next_space,
    },
    window_copy_cmd_table_entry {
        command: "next-space-end",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_next_space_end,
    },
    window_copy_cmd_table_entry {
        command: "next-word",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_next_word,
    },
    window_copy_cmd_table_entry {
        command: "next-word-end",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_next_word_end,
    },
    window_copy_cmd_table_entry {
        command: "other-end",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_other_end,
    },
    window_copy_cmd_table_entry {
        command: "page-down",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_page_down,
    },
    window_copy_cmd_table_entry {
        command: "page-down-and-cancel",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_page_down_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "page-up",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_page_up,
    },
    window_copy_cmd_table_entry {
        command: "pipe-no-clear",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_pipe_no_clear,
    },
    window_copy_cmd_table_entry {
        command: "pipe",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_pipe,
    },
    window_copy_cmd_table_entry {
        command: "pipe-and-cancel",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_pipe_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "previous-matching-bracket",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_previous_matching_bracket,
    },
    window_copy_cmd_table_entry {
        command: "previous-paragraph",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_previous_paragraph,
    },
    window_copy_cmd_table_entry {
        command: "previous-space",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_previous_space,
    },
    window_copy_cmd_table_entry {
        command: "previous-word",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_previous_word,
    },
    window_copy_cmd_table_entry {
        command: "recentre-top-bottom",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_recentre_top_bottom,
    },
    window_copy_cmd_table_entry {
        command: "rectangle-on",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_rectangle_on,
    },
    window_copy_cmd_table_entry {
        command: "rectangle-off",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_rectangle_off,
    },
    window_copy_cmd_table_entry {
        command: "rectangle-toggle",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_rectangle_toggle,
    },
    window_copy_cmd_table_entry {
        command: "refresh-on",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_refresh_on,
    },
    window_copy_cmd_table_entry {
        command: "refresh-off",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_refresh_off,
    },
    window_copy_cmd_table_entry {
        command: "refresh-now",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_refresh_now,
    },
    window_copy_cmd_table_entry {
        command: "refresh-toggle",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_refresh_toggle,
    },
    window_copy_cmd_table_entry {
        command: "scroll-bottom",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_bottom,
    },
    window_copy_cmd_table_entry {
        command: "scroll-down",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_scroll_down,
    },
    window_copy_cmd_table_entry {
        command: "scroll-down-and-cancel",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_down_and_cancel,
    },
    window_copy_cmd_table_entry {
        command: "scroll-exit-on",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_exit_on,
    },
    window_copy_cmd_table_entry {
        command: "scroll-exit-off",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_exit_off,
    },
    window_copy_cmd_table_entry {
        command: "scroll-exit-toggle",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_exit_toggle,
    },
    window_copy_cmd_table_entry {
        command: "scroll-middle",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_middle,
    },
    window_copy_cmd_table_entry {
        command: "scroll-to-mouse",
        args: args_parse::new("e", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_scroll_to_mouse,
    },
    window_copy_cmd_table_entry {
        command: "scroll-top",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_scroll_top,
    },
    window_copy_cmd_table_entry {
        command: "scroll-up",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_scroll_up,
    },
    window_copy_cmd_table_entry {
        command: "search-again",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_again,
    },
    window_copy_cmd_table_entry {
        command: "search-backward",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_backward,
    },
    window_copy_cmd_table_entry {
        command: "search-backward-text",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_backward_text,
    },
    window_copy_cmd_table_entry {
        command: "search-backward-incremental",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_backward_incremental,
    },
    window_copy_cmd_table_entry {
        command: "search-forward",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_forward,
    },
    window_copy_cmd_table_entry {
        command: "search-forward-text",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_forward_text,
    },
    window_copy_cmd_table_entry {
        command: "search-forward-incremental",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_forward_incremental,
    },
    window_copy_cmd_table_entry {
        command: "search-reverse",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_reverse,
    },
    window_copy_cmd_table_entry {
        command: "select-line",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_select_line,
    },
    window_copy_cmd_table_entry {
        command: "select-word",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_select_word,
    },
    window_copy_cmd_table_entry {
        command: "selection-mode",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_selection_mode,
    },
    window_copy_cmd_table_entry {
        command: "set-mark",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_set_mark,
    },
    window_copy_cmd_table_entry {
        command: "start-of-line",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_start_of_line,
    },
    window_copy_cmd_table_entry {
        command: "stop-selection",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_stop_selection,
    },
    window_copy_cmd_table_entry {
        command: "toggle-position",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_toggle_position,
    },
    window_copy_cmd_table_entry {
        command: "top-line",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: window_copy_cmd_top_line,
    },
];

pub unsafe fn window_copy_command(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    args: *mut args,
    m: *mut mouse_event,
) {
    unsafe {
        let wme = wme.as_ptr();
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let wp = (*wme).wp;
        let mut cs: window_copy_cmd_state = zeroed();
        let mut clear = window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER;
        let count = args_count(args);

        if count == 0 {
            return;
        }
        let command = args_string(args, 0);

        if !m.is_null() && (*m).valid && !MOUSE_WHEEL((*m).b) {
            window_copy_move_mouse(m);
        }

        cs.wme = wme;
        cs.args = args;
        cs.wargs = null_mut();
        cs.m = m;

        cs.c = c;
        cs.s = s;
        cs.wl = wl;

        let mut action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        for window_copy_cmd_table_i in &WINDOW_COPY_CMD_TABLE {
            if libc::streq_(command, window_copy_cmd_table_i.command) {
                if !c.is_null()
                    && (*c).flags.intersects(client_flag::READONLY)
                    && WINDOW_COPY_CMD_NOT_READONLY.contains(&window_copy_cmd_table_i.command)
                {
                    status_message_set!(c, -1, 1, false, false, "client is read-only");
                    return;
                }

                let Ok(wargs) = args_parse(&window_copy_cmd_table_i.args, (*args).values()) else {
                    break;
                };
                cs.wargs = args_into_raw(wargs);

                clear = window_copy_cmd_table_i.clear;
                action = (window_copy_cmd_table_i.f)(&raw mut cs);
                args_free(cs.wargs);
                break;
            }
        }

        if libc::strncmp(command, c!("search-"), 7) != 0 && (*data).searchmark.is_some() {
            let keys = modekey::try_from(options_get_number_(
                (*(*wp).window).options_ptr(),
                "mode-keys",
            ) as i32);
            if clear == window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY
                && keys == Ok(modekey::MODEKEY_VI)
            {
                clear = window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER;
            }
            if clear != window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER {
                window_copy_clear_marks(wme);
                (*data).searchx = -1;
                (*data).searchy = -1;
            }
            if action == window_copy_cmd_action::WINDOW_COPY_CMD_MOVE {
                action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
            }
        }
        (*wme).prefix = 1;

        if action == window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL {
            window_pane_reset_mode(wp);
        } else if action == window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW {
            window_copy_redraw_screen(wme);
        } else if action == window_copy_cmd_action::WINDOW_COPY_CMD_MOVE {
            // If the cursor moves or a similar trivial change is made, only redraw the first line
            // to update the indicator.
            window_copy_redraw_lines(wme, 0, 1);
        }
    }
}

pub unsafe fn window_copy_scroll_to(
    wme: *mut window_mode_entry,
    px: u32,
    py: u32,
    no_redraw: bool,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd: *mut grid = screen_grid((*data).backing);
        let old_oy = (*data).oy;

        (*data).cx = px;

        if py >= (*gd).hsize - (*data).oy && py < (*gd).hsize - (*data).oy + (*gd).sy {
            (*data).cy = py - ((*gd).hsize - (*data).oy);
        } else {
            let gap = (*gd).sy / 4;
            let offset;
            if py < (*gd).sy {
                offset = 0;
                (*data).cy = py;
            } else if py > (*gd).hsize + (*gd).sy - gap {
                offset = (*gd).hsize;
                (*data).cy = py - (*gd).hsize;
            } else {
                offset = py + gap - (*gd).sy;
                (*data).cy = py - offset;
            }
            (*data).oy = (*gd).hsize - offset;
        }

        if !no_redraw && (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection(wme, 1, 0);
        if (*data).oy != old_oy {
            window_pane_scrollbar_show((*wme).wp, true);
        }
        if !no_redraw {
            window_copy_redraw_screen(wme);
        }
    }
}

/// Does the cell at px,py of the grid match the cell at spx of the first line of the grid of the
/// search string? A tab of the string matches a tab cell; with `cis` an ASCII letter of the grid
/// is compared in lower case.
fn window_copy_search_compare(
    gd: &grid,
    px: u32,
    py: u32,
    sgd: &grid,
    spx: u32,
    cis: bool,
) -> bool {
    let gc = grid_get_cell(gd, px, py);
    let ud = &gc.data;
    let sgc = grid_get_cell(sgd, spx, 0);
    let sud = &sgc.data;

    if sud.data[0] == b'\t' && sud.size == 1 && gc.flags.intersects(grid_flag::TAB) {
        return true;
    }

    if ud.size != sud.size || ud.width != sud.width {
        return false;
    }

    if cis && ud.size == 1 {
        return ud.data[0].to_ascii_lowercase() == sud.data[0];
    }

    ud.initialized_slice() == sud.initialized_slice()
}

/// Is the line `pywrap` of the grid wrapped (the text goes on in the next line)?
fn window_copy_line_wrapped(gd: &grid, pywrap: u32) -> bool {
    grid_peek_line(gd, pywrap).is_some_and(|gl| gl.flags.intersects(grid_line_flag::WRAPPED))
}

/// Search the line py (and the lines that it wraps into) from left to right for the string of the
/// grid `sgd`, at the positions first up to last. The result is the first position of a match.
fn window_copy_search_lr(
    gd: &grid,
    sgd: &grid,
    py: u32,
    first: u32,
    last: u32,
    cis: bool,
) -> Option<u32> {
    let endline = gd.hsize + gd.sy - 1;
    for ax in first..last {
        let mut bx = 0;
        let mut padding: u32 = 0;
        while bx < sgd.sx {
            let mut px = ax + bx + padding;
            let mut pywrap = py;
            // Wrap line.
            while px >= gd.sx && pywrap < endline {
                if !window_copy_line_wrapped(gd, pywrap) {
                    break;
                }
                px -= gd.sx;
                pywrap += 1;
            }
            // We have run off the end of the grid.
            if px.wrapping_sub(padding) >= gd.sx {
                break;
            }

            let gc = grid_get_cell(gd, px, pywrap);
            if gc.flags.intersects(grid_flag::TAB) {
                padding += (gc.data.width as u32).saturating_sub(1);
            }

            let matched = window_copy_search_compare(gd, px, pywrap, sgd, bx, cis);
            if !matched {
                break;
            }
            bx += 1;
        }
        if bx == sgd.sx {
            return Some(ax);
        }
    }
    None
}

/// As `window_copy_search_lr`, from right to left: the first position that is found from last
/// down to first.
fn window_copy_search_rl(
    gd: &grid,
    sgd: &grid,
    py: u32,
    first: u32,
    last: u32,
    cis: bool,
) -> Option<u32> {
    let endline = gd.hsize + gd.sy - 1;

    let mut ax = last;
    while ax > first {
        let mut bx = 0;
        let mut padding: u32 = 0;
        while bx < sgd.sx {
            let mut px = ax - 1 + bx + padding;
            let mut pywrap = py;
            // Wrap line.
            while px >= gd.sx && pywrap < endline {
                if !window_copy_line_wrapped(gd, pywrap) {
                    break;
                }
                px -= gd.sx;
                pywrap += 1;
            }
            // We have run off the end of the grid.
            if px.wrapping_sub(padding) >= gd.sx {
                break;
            }

            let gc = grid_get_cell(gd, px, pywrap);
            if gc.flags.intersects(grid_flag::TAB) {
                padding += (gc.data.width as u32).saturating_sub(1);
            }

            let matched = window_copy_search_compare(gd, px, pywrap, sgd, bx, cis);
            if !matched {
                break;
            }
            bx += 1;
        }
        if bx == sgd.sx {
            return Some(ax - 1);
        }
        ax -= 1;
    }
    None
}

pub unsafe fn window_copy_search_lr_regex(
    gd: *mut grid,
    ppx: *mut u32,
    psx: *mut u32,
    py: u32,
    first: u32,
    last: u32,
    reg: *mut libc::regex_t,
) -> bool {
    unsafe {
        let mut eflags = 0;
        let mut size: u32 = 1;
        // u_int endline, foundx, foundy, len, pywrap, size = 1;
        // char *buf;
        // regmatch_t regmatch;
        let mut regmatch: libc::regmatch_t = zeroed();
        // struct grid_line *gl;

        // This can happen during search if the last match was the last
        // character on a line.
        if first >= last {
            return false;
        }

        // Set flags for regex search.
        if first != 0 {
            eflags |= libc::REG_NOTBOL;
        }

        // Need to look at the entire string.
        let mut buf = xmalloc(size as usize).cast::<u8>().as_ptr();
        *buf = b'\0';
        buf = window_copy_stringify(gd, py, first, (*gd).sx, buf, &raw mut size);
        let mut len = (*gd).sx - first;
        let endline = (*gd).hsize + (*gd).sy - 1;
        let mut pywrap = py;
        while !buf.is_null() && pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE {
            let gl = grid_get_line(&mut *gd, pywrap);
            if !gl.flags.intersects(grid_line_flag::WRAPPED) {
                break;
            }
            pywrap += 1;
            buf = window_copy_stringify(gd, pywrap, 0, (*gd).sx, buf, &raw mut size);
            len += (*gd).sx;
        }

        if libc::regexec(reg, buf, 1, &raw mut regmatch, eflags) == 0
            && regmatch.rm_so != regmatch.rm_eo
        {
            let mut foundx = first;
            let mut foundy = py;
            window_copy_cstrtocellpos(
                gd,
                len,
                &raw mut foundx,
                &raw mut foundy,
                buf.add(regmatch.rm_so as usize),
            );
            if foundy == py && foundx < last {
                *ppx = foundx;
                len -= foundx - first;
                window_copy_cstrtocellpos(
                    gd,
                    len,
                    &raw mut foundx,
                    &raw mut foundy,
                    buf.add(regmatch.rm_eo as usize),
                );
                *psx = foundx;
                while foundy > py {
                    *psx += (*gd).sx;
                    foundy -= 1;
                }
                *psx -= *ppx;
                free_(buf);
                return true;
            }
        }

        free_(buf);
        *ppx = 0;
        *psx = 0;
        false
    }
}

pub unsafe fn window_copy_search_rl_regex(
    gd: *mut grid,
    ppx: *mut u32,
    psx: *mut u32,
    py: u32,
    first: u32,
    last: u32,
    reg: *mut libc::regex_t,
) -> bool {
    unsafe {
        let mut eflags = 0;
        let mut size: u32 = 1;

        // Set flags for regex search.
        if first != 0 {
            eflags |= libc::REG_NOTBOL;
        }

        // Need to look at the entire string.
        let mut buf = xmalloc(size as usize).cast::<u8>().as_ptr();
        *buf = b'\0';
        buf = window_copy_stringify(gd, py, first, (*gd).sx, buf, &raw mut size);
        let mut len = (*gd).sx - first;
        let endline = (*gd).hsize + (*gd).sy - 1;
        let mut pywrap = py;
        while !buf.is_null() && pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE {
            let gl = grid_get_line(&mut *gd, pywrap);
            if !gl.flags.intersects(grid_line_flag::WRAPPED) {
                break;
            }
            pywrap += 1;
            buf = window_copy_stringify(gd, pywrap, 0, (*gd).sx, buf, &raw mut size);
            len += (*gd).sx;
        }

        if window_copy_last_regex(gd, py, first, last, len, ppx, psx, buf, reg, eflags) {
            free_(buf);
            return true;
        }

        free_(buf);
        *ppx = 0;
        *psx = 0;
        false
    }
}

pub unsafe fn window_copy_cellstring(
    gl: &grid_line,
    px: u32,
    size: *mut usize,
    allocated: *mut i32,
) -> *mut u8 {
    unsafe {
        let Some(gce) = gl.cell_entry(px) else {
            *size = 1;
            *allocated = 0;
            return c!(" ") as *mut u8; // TODO think of a better type-safe way to represent returning a MaybeAllocated type
        };
        if gce.flags.intersects(grid_flag::PADDING) {
            *size = 0;
            *allocated = 0;
            return null_mut();
        }
        if !gce.flags.intersects(grid_flag::EXTENDED) {
            *size = 1;
            *allocated = 0;
            return gce.data_ptr() as *mut u8;
        }
        if gce.flags.intersects(grid_flag::TAB) {
            *size = 1;
            *allocated = 0;
            return c!("\t") as *mut u8;
        }

        let offset = gce.offset();
        let ud = match gl.extd_data(offset) {
            Some(uc) => utf8_to_data(uc),
            // C reads outside the extended data here.
            None => utf8_data::default(),
        };
        if ud.size == 0 {
            *size = 0;
            *allocated = 0;
            return null_mut();
        }
        *size = ud.size as usize;
        *allocated = 1;

        let copy: *mut u8 = xmalloc(ud.size as usize).as_ptr().cast();
        libc::memcpy(copy.cast(), (&raw const ud.data).cast(), ud.size as usize);
        copy
    }
}

/// Find last match in given range.
pub unsafe fn window_copy_last_regex(
    gd: *mut grid,
    py: u32,
    first: u32,
    last: u32,
    mut len: u32,
    ppx: *mut u32,
    psx: *mut u32,
    buf: *const u8,
    preg: *const libc::regex_t,
    eflags: i32,
) -> bool {
    unsafe {
        let mut px = 0;
        let mut savepx = 0;
        let mut savesx = 0;
        let mut regmatch: libc::regmatch_t = zeroed();

        let mut foundx = first;
        let mut foundy = py;
        let mut oldx = first;
        while libc::regexec(preg, buf.add(px), 1, &raw mut regmatch, eflags) == 0 {
            if regmatch.rm_so == regmatch.rm_eo {
                break;
            }
            window_copy_cstrtocellpos(
                gd,
                len,
                &raw mut foundx,
                &raw mut foundy,
                buf.add(px + regmatch.rm_so as usize),
            );
            if foundy > py || foundx >= last {
                break;
            }
            len -= foundx - oldx;
            savepx = foundx;
            window_copy_cstrtocellpos(
                gd,
                len,
                &raw mut foundx,
                &raw mut foundy,
                buf.add(px + regmatch.rm_eo as usize),
            );
            if foundy > py || foundx >= last {
                *ppx = savepx;
                *psx = foundx;
                while foundy > py {
                    *psx += (*gd).sx;
                    foundy -= 1;
                }
                *psx -= *ppx;
                return true;
            } else {
                savesx = foundx - savepx;
                len -= savesx;
                oldx = foundx;
            }
            px += regmatch.rm_eo as usize;
        }

        if savesx > 0 {
            *ppx = savepx;
            *psx = savesx;
            true
        } else {
            *ppx = 0;
            *psx = 0;
            false
        }
    }
}

/// Stringify line and append to input buffer. Caller frees.
pub unsafe fn window_copy_stringify(
    gd: *mut grid,
    py: u32,
    first: u32,
    last: u32,
    mut buf: *mut u8,
    size: *mut u32,
) -> *mut u8 {
    unsafe {
        let mut newsize = *size;

        let mut bufsize: usize = 1024;
        let mut dlen: usize = 0;
        let mut allocated = 0;

        while bufsize < newsize as usize {
            bufsize *= 2;
        }
        buf = xrealloc(buf.cast(), bufsize).as_ptr().cast();

        let Some(gl) = grid_peek_line(&*gd, py) else {
            *buf.add(*size as usize - 1) = b'\0';
            return buf;
        };
        let mut bx = *size - 1;
        for ax in first..last {
            let d = window_copy_cellstring(gl, ax, &raw mut dlen, &raw mut allocated);
            newsize += dlen as u32;
            while bufsize < newsize as usize {
                bufsize *= 2;
                buf = xrealloc(buf.cast(), bufsize).as_ptr().cast();
            }
            if dlen == 1 {
                *buf.add(bx as usize) = *d;
                bx += 1;
            } else if dlen != 0 {
                libc::memcpy(buf.add(bx as usize).cast(), d.cast(), dlen);
                bx += dlen as u32;
            }
            if allocated != 0 {
                free_(d);
            }
        }
        *buf.add(newsize as usize - 1) = b'\0';

        *size = newsize;
        buf
    }
}

/// Map start of C string containing UTF-8 data to grid cell position.
pub unsafe fn window_copy_cstrtocellpos(
    gd: *mut grid,
    ncells: u32,
    ppx: *mut u32,
    ppy: *mut u32,
    str: *const u8,
) {
    unsafe {
        let mut match_: i32;

        struct Cell {
            d: *const u8,
            dlen: usize,
            allocated: i32,
        }

        // Populate the array of cell data.
        let mut cells: Vec<Cell> = Vec::with_capacity(ncells as usize);
        let mut px = *ppx;
        let mut pywrap = *ppy;
        let Some(mut gl) = grid_peek_line(&*gd, pywrap) else {
            return;
        };
        for _ in 0..ncells {
            let mut dlen: usize = 0;
            let mut allocated: i32 = 0;
            let d = window_copy_cellstring(gl, px, &raw mut dlen, &raw mut allocated);
            cells.push(Cell { d, dlen, allocated });
            px += 1;
            if px == (*gd).sx {
                px = 0;
                pywrap += 1;
                match grid_peek_line(&*gd, pywrap) {
                    Some(next) => gl = next,
                    None => break,
                }
            }
        }
        // Only the cells read are searched.
        let ncells = cells.len() as u32;

        // Locate starting cell.
        let mut cell = 0u32;
        let len = strlen(str) as u32;
        while cell < ncells {
            let mut ccell = cell;
            let mut pos = 0;
            match_ = 1;
            while ccell < ncells {
                if *str.add(pos) == b'\0' {
                    match_ = 0;
                    break;
                }
                let d = cells[ccell as usize].d;
                let mut dlen = cells[ccell as usize].dlen;
                if dlen == 1 {
                    if *str.add(pos) != *d {
                        match_ = 0;
                        break;
                    }
                    pos += 1;
                } else {
                    if dlen > len as usize - pos {
                        dlen = len as usize - pos;
                    }
                    if memcmp(str.add(pos).cast(), d.cast(), dlen) != 0 {
                        match_ = 0;
                        break;
                    }
                    pos += dlen;
                }
                ccell += 1;
            }
            if match_ != 0 {
                break;
            }
            cell += 1;
        }

        // If not found this will be one past the end.
        px = *ppx + cell;
        pywrap = *ppy;
        while px >= (*gd).sx {
            px -= (*gd).sx;
            pywrap += 1;
        }

        *ppx = px;
        *ppy = pywrap;

        // Free cell data.
        for cell in &cells {
            if cell.allocated != 0 {
                free_(cell.d as *mut c_void);
            } // TODO cast away const
        }
        // Vec automatically deallocates when dropped
    }
}

/// Move a position of the grid one cell to the left, to the end of the line above at the start of a
/// line. At the top the position stays, or with `wrapflag` it goes to the last cell.
fn window_copy_move_left(gd: &grid, fx: &mut u32, fy: &mut u32, wrapflag: bool) {
    if *fx == 0 {
        // left
        if *fy == 0 {
            // top
            if wrapflag {
                *fx = gd.sx - 1;
                *fy = gd.hsize + gd.sy - 1;
            }
            return;
        }
        *fx = gd.sx - 1;
        *fy -= 1;
    } else {
        *fx -= 1;
    }
}

/// As `window_copy_move_left`, to the right and down. At the bottom the position stays, or with
/// `wrapflag` it goes to the first cell.
fn window_copy_move_right(gd: &grid, fx: &mut u32, fy: &mut u32, wrapflag: bool) {
    if *fx == gd.sx - 1 {
        // right
        if *fy == gd.hsize + gd.sy - 1 {
            // bottom
            if wrapflag {
                *fx = 0;
                *fy = 0;
            }
            return;
        }
        *fx = 0;
        *fy += 1;
    } else {
        *fx += 1;
    }
}

/// True if the text has no upper case ASCII letter (a search then ignores the case).
fn window_copy_is_lowercase(text: &[u8]) -> bool {
    text.iter().all(|c| *c == c.to_ascii_lowercase())
}

// Handle backward wrapped regex searches with overlapping matches. In this case
// find the longest overlapping match from previous wrapped lines.

pub unsafe fn window_copy_search_back_overlap(
    gd: *mut grid,
    preg: *mut libc::regex_t,
    ppx: *mut u32,
    psx: *mut u32,
    ppy: *mut u32,
    endline: u32,
) {
    unsafe {
        let mut sx = 0;

        let mut found = true;

        let mut oldendx = *ppx + *psx;
        let mut oldendy = *ppy - 1;
        while oldendx > (*gd).sx - 1 {
            oldendx -= (*gd).sx;
            oldendy += 1;
        }
        let mut endx = oldendx;
        let mut endy = oldendy;
        let mut px = *ppx;
        let mut py = *ppy;
        while found
            && px == 0
            && py - 1 > endline
            && grid_get_line(&mut *gd, py - 2)
                .flags
                .intersects(grid_line_flag::WRAPPED)
            && endx == oldendx
            && endy == oldendy
        {
            py -= 1;
            found = window_copy_search_rl_regex(
                gd,
                &raw mut px,
                &raw mut sx,
                py - 1,
                0,
                (*gd).sx,
                preg,
            );
            if found {
                endx = px + sx;
                endy = py - 1;
                while endx > (*gd).sx - 1 {
                    endx -= (*gd).sx;
                    endy += 1;
                }
                if endx == oldendx && endy == oldendy {
                    *ppx = px;
                    *ppy = py;
                }
            }
        }
    }
}

// Search for text stored in sgd starting from position fx,fy up to endline. If
// found, jump to it. If cis then ignore case. The direction is 0 for searching
// up, down otherwise. If wrap then go to begin/end of grid and try again if
// not found.
pub unsafe fn window_copy_search_jump(
    wme: *mut window_mode_entry,
    gd: *mut grid,
    sgd: *mut grid,
    mut fx: u32,
    fy: u32,
    endline: u32,
    cis: i32,
    wrap: i32,
    direction: i32,
    regex: i32,
) -> bool {
    unsafe {
        let mut px = 0;
        let mut sx = 0;
        let mut ssize: u32 = 1;
        let mut found = false;
        let mut cflags = libc::REG_EXTENDED;
        let mut reg: libc::regex_t = zeroed();

        if regex != 0 {
            let mut sbuf: *mut u8 = xmalloc(ssize as usize).as_ptr().cast();
            *sbuf = b'\0';
            sbuf = window_copy_stringify(sgd, 0, 0, (*sgd).sx, sbuf, &raw mut ssize);
            if cis != 0 {
                cflags |= REG_ICASE;
            }
            if libc::regcomp(&raw mut reg, sbuf, cflags) != 0 {
                free_(sbuf);
                return false;
            }
            free_(sbuf);
        }

        let mut i = 0;
        if direction != 0 {
            for i_ in fy..=endline {
                i = i_;

                if regex != 0 {
                    found = window_copy_search_lr_regex(
                        gd,
                        &raw mut px,
                        &raw mut sx,
                        i,
                        fx,
                        (*gd).sx,
                        &raw mut reg,
                    );
                } else {
                    let at = window_copy_search_lr(&*gd, &*sgd, i, fx, (*gd).sx, cis != 0);
                    found = at.is_some();
                    px = at.unwrap_or(px);
                }
                if found {
                    break;
                }
                fx = 0;
            }
        } else {
            i = fy + 1;
            while endline < i {
                if regex != 0 {
                    found = window_copy_search_rl_regex(
                        gd,
                        &raw mut px,
                        &raw mut sx,
                        i - 1,
                        0,
                        fx + 1,
                        &raw mut reg,
                    );
                    if found {
                        window_copy_search_back_overlap(
                            gd,
                            &raw mut reg,
                            &raw mut px,
                            &raw mut sx,
                            &raw mut i,
                            endline,
                        );
                    }
                } else {
                    let at = window_copy_search_rl(&*gd, &*sgd, i - 1, 0, fx + 1, cis != 0);
                    found = at.is_some();
                    px = at.unwrap_or(px);
                }
                if found {
                    i -= 1;
                    break;
                }
                fx = (*gd).sx - 1;
                i -= 1;
            }
        }
        if regex != 0 {
            libc::regfree(&raw mut reg);
        }

        if found {
            window_copy_scroll_to(wme, px, i, true);
            return true;
        }
        if wrap != 0 {
            return window_copy_search_jump(
                wme,
                gd,
                sgd,
                if direction != 0 { 0 } else { (*gd).sx - 1 },
                if direction != 0 {
                    0
                } else {
                    (*gd).hsize + (*gd).sy - 1
                },
                fy,
                cis,
                0,
                direction,
                regex,
            );
        }
        false
    }
}

pub unsafe fn window_copy_move_after_search_mark(
    data: *mut window_copy_mode_data,
    fx: *mut u32,
    fy: *mut u32,
    wrapflag: i32,
) {
    unsafe {
        let s = (*data).backing;

        if let Ok(start) = window_copy_search_mark_at(data, *fx, *fy)
            && (*data).mark_at(start as usize) != 0
        {
            while let Ok(at) = window_copy_search_mark_at(data, *fx, *fy) {
                if (*data).mark_at(at as usize) != (*data).mark_at(start as usize) {
                    break;
                }
                // Stop if not wrapping and at the end of the grid.
                if wrapflag == 0
                    && *fx == screen_size_x(s) - 1
                    && *fy == screen_hsize(s) + screen_size_y(s) - 1
                {
                    break;
                }

                window_copy_move_right(&*screen_grid(s), &mut *fx, &mut *fy, wrapflag != 0);
            }
        }
    }
}

/// Search in for text searchstr.
///
/// If direction is 0 then search up, otherwise down.
pub unsafe fn window_copy_search(
    wme: *mut window_mode_entry,
    direction: i32,
    mut regex: i32,
) -> bool {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = (*data).backing;
        let mut ss: screen = zeroed();
        let mut ctx: screen_write_ctx = zeroed();
        let gd: *mut grid = screen_grid(s);
        let str: *const u8 = (*data).searchstr_ptr();
        let visible_only: i32;

        if regex != 0 && *str.add(libc::strcspn(str, c!("^$*+()?[].\\"))) == b'\0' {
            regex = 0;
        }

        (*data).searchdirection = direction;

        if (*data).timeout != 0 {
            return false;
        }

        if (*data).searchall != 0 || (*wp).searchstr_ptr().is_null() || (*wp).searchregex != regex {
            visible_only = 0;
            (*data).searchall = 0;
        } else {
            visible_only = (libc::strcmp((*wp).searchstr_ptr(), str) == 0) as i32;
        }
        if visible_only == 0 && (*data).searchmark.is_some() {
            window_copy_clear_marks(wme);
        }
        (*wp).set_searchstr(CStr::from_ptr(str.cast()).to_bytes());
        (*wp).searchregex = regex;

        let mut fx = (*data).cx;
        let mut fy = screen_hsize((*data).backing) - (*data).oy + (*data).cy;

        let ssx = screen_write_strlen!("{}", _s(str)) as u32;
        if ssx == 0 {
            return false;
        }
        screen_init(&raw mut ss, ssx, 1, 0);
        screen_write_start(&raw mut ctx, &raw mut ss);
        screen_write_nputs!(
            &raw mut ctx,
            -1,
            &raw const GRID_DEFAULT_CELL,
            "{}",
            _s(str),
        );
        screen_write_stop(&raw mut ctx);

        let wrapflag = options_get_number_((*(*wp).window).options_ptr(), "wrap-search") as i32;
        let cis = window_copy_is_lowercase(CStr::from_ptr(str.cast()).to_bytes()) as i32;

        let keys = modekey::try_from(
            options_get_number_((*(*wp).window).options_ptr(), "mode-keys") as i32,
        );

        let endline = if direction != 0 {
            // Behave according to mode-keys. If it is emacs, search forward
            // leaves the cursor after the match. If it is vi, the cursor
            // remains at the beginning of the match, regardless of
            // direction, which means that we need to start the next search
            // after the term the cursor is currently on when searching
            // forward.
            if keys == Ok(modekey::MODEKEY_VI) {
                if (*data).searchmark.is_some() {
                    window_copy_move_after_search_mark(data, &raw mut fx, &raw mut fy, wrapflag);
                } else {
                    // When there are no search marks, start the
                    // search after the current cursor position.
                    window_copy_move_right(&*gd, &mut fx, &mut fy, wrapflag != 0);
                }
            }
            (*gd).hsize + (*gd).sy - 1
        } else {
            window_copy_move_left(&*gd, &mut fx, &mut fy, wrapflag != 0);
            0
        };

        let found = window_copy_search_jump(
            wme,
            gd,
            screen_grid(&raw const ss),
            fx,
            fy,
            endline,
            cis,
            wrapflag,
            direction,
            regex,
        );
        if found {
            window_copy_search_marks(wme, &raw mut ss, regex, visible_only);
            fx = (*data).cx;
            fy = screen_hsize((*data).backing) - (*data).oy + (*data).cy;

            // When searching forward, if the cursor is not at the beginning
            // of the mark, search again.
            if direction != 0
                && let Ok(at) = window_copy_search_mark_at(data, fx, fy)
                && at > 0
                && (*data).searchmark.is_some()
                && (*data).mark_at(at as usize) == (*data).mark_at(at as usize - 1)
            {
                window_copy_move_after_search_mark(data, &raw mut fx, &raw mut fy, wrapflag);
                window_copy_search_jump(
                    wme,
                    gd,
                    screen_grid(&raw const ss),
                    fx,
                    fy,
                    endline,
                    cis,
                    wrapflag,
                    direction,
                    regex,
                );
                fx = (*data).cx;
                fy = screen_hsize((*data).backing) - (*data).oy + (*data).cy;
            }

            if direction != 0 {
                // When in Emacs mode, position the cursor just after the mark.
                if keys == Ok(modekey::MODEKEY_EMACS) {
                    window_copy_move_after_search_mark(data, &raw mut fx, &raw mut fy, wrapflag);
                    (*data).cx = fx;
                    (*data).cy = fy + (*data).oy - screen_hsize((*data).backing);
                }
            } else {
                // When searching backward, position the cursor at the
                // beginning of the mark.
                if let Ok(start) = window_copy_search_mark_at(data, fx, fy) {
                    while let Ok(at) = window_copy_search_mark_at(data, fx, fy)
                        && (*data).searchmark.is_some()
                        && (*data).mark_at(at as usize) == (*data).mark_at(start as usize)
                    {
                        (*data).cx = fx;
                        (*data).cy = fy + (*data).oy - screen_hsize((*data).backing);
                        if at == 0 {
                            break;
                        }

                        window_copy_move_left(&*gd, &mut fx, &mut fy, false);
                    }
                }
            }
        }
        window_copy_redraw_screen(wme);

        screen_free(&mut ss);
        found
    }
}

pub unsafe fn window_copy_visible_lines(
    data: *mut window_copy_mode_data,
    start: *mut u32,
    end: *mut u32,
) {
    unsafe {
        let gd = screen_grid((*data).backing);

        *start = (*gd).hsize - (*data).oy;

        while *start > 0 {
            let gl = grid_peek_line(&*gd, (*start) - 1);
            if gl.is_none_or(|gl| !gl.flags.intersects(grid_line_flag::WRAPPED)) {
                break;
            }
            (*start) -= 1;
        }
        *end = (*gd).hsize - (*data).oy + (*gd).sy;
    }
}

pub unsafe fn window_copy_search_mark_at(
    data: *mut window_copy_mode_data,
    px: u32,
    py: u32,
) -> Result<u32, ()> {
    unsafe {
        let s: *mut screen = (*data).backing;
        let gd: *mut grid = screen_grid(s);

        if py < (*gd).hsize - (*data).oy {
            return Err(());
        }
        if py > (*gd).hsize - (*data).oy + (*gd).sy - 1 {
            return Err(());
        }
        Ok(((py - ((*gd).hsize - (*data).oy)) * (*gd).sx) + px)
    }
}

fn window_copy_clip_width(width: u32, b: u32, sx: u32, sy: u32) -> u32 {
    if b + width > sx * sy {
        (sx * sy) - b
    } else {
        width
    }
}

unsafe fn window_copy_search_mark_match(
    data: *mut window_copy_mode_data,
    px: u32,
    py: u32,
    mut width: u32,
    regex: bool,
) -> u32 {
    unsafe {
        let gd = screen_grid((*data).backing);
        let sx = (*gd).sx;
        let sy = (*gd).sy;
        let mut w = width;

        if let Ok(b) = window_copy_search_mark_at(data, px, py) {
            width = window_copy_clip_width(width, b, sx, sy);
            w = width;
            let mut i = b;
            while i < b + w {
                if !regex {
                    let gc = grid_get_cell(&*gd, px + (i - b), py);
                    if gc.flags.intersects(grid_flag::TAB) {
                        w += (gc.data.width as u32).saturating_sub(1);
                    }
                    w = window_copy_clip_width(w, b, sx, sy);
                }
                if (*data).mark_at(i as usize) == 0 {
                    (*data).set_mark(i as usize, (*data).searchgen);
                }
                i += 1;
            }
            if (*data).searchgen == u8::MAX {
                (*data).searchgen = 1;
            } else {
                (*data).searchgen += 1;
            }
        }

        w
    }
}

pub unsafe fn window_copy_search_marks(
    wme: *mut window_mode_entry,
    mut ssp: *mut screen,
    regex: i32,
    visible_only: i32,
) -> bool {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = (*data).backing;
        let mut ss: screen = zeroed();
        let mut ctx: screen_write_ctx = zeroed();
        let gd: *mut grid = screen_grid(s);
        let mut found: bool;
        let mut stopped: i32 = 0;

        let mut cflags = libc::REG_EXTENDED;
        let mut px: u32;
        let mut nfound: u32 = 0;
        let mut width: u32;

        let mut ssize: u32 = 1;
        let mut start: u32 = 0;
        let mut end: u32 = 0;

        let mut reg: libc::regex_t = zeroed();
        let mut stop: u64 = 0;
        'out: {
            if ssp.is_null() {
                width = screen_write_strlen!("{}", _s((*data).searchstr_ptr())) as u32;
                screen_init(&raw mut ss, width, 1, 0);
                screen_write_start(&raw mut ctx, &raw mut ss);
                screen_write_nputs!(
                    &raw mut ctx,
                    -1,
                    &raw const GRID_DEFAULT_CELL,
                    "{}",
                    _s((*data).searchstr_ptr()),
                );
                screen_write_stop(&raw mut ctx);
                ssp = &raw mut ss;
            } else {
                width = screen_size_x(ssp);
            }

            let cis =
                window_copy_is_lowercase(CStr::from_ptr((*data).searchstr_ptr().cast()).to_bytes())
                    as i32;

            if regex != 0 {
                let mut sbuf = xmalloc(ssize as usize).as_ptr().cast();
                *sbuf = b'\0';
                sbuf = window_copy_stringify(
                    screen_grid(ssp),
                    0,
                    0,
                    (*screen_grid(ssp)).sx,
                    sbuf,
                    &raw mut ssize,
                );
                if cis != 0 {
                    cflags |= REG_ICASE;
                }
                if libc::regcomp(&raw mut reg, sbuf, cflags) != 0 {
                    free_(sbuf);
                    (*data).searchmark = None;
                    return false;
                }
                free_(sbuf);
            }
            let tstart = get_timer();

            if visible_only != 0 {
                window_copy_visible_lines(data, &raw mut start, &raw mut end);
            } else {
                start = 0;
                end = (*gd).hsize + (*gd).sy;
                stop = get_timer() + WINDOW_COPY_SEARCH_ALL_TIMEOUT;
            }

            'again: loop {
                (*data).searchmark = Some(vec![0; (*gd).sx as usize * (*gd).sy as usize]);
                (*data).searchgen = 1;

                for py in start..end {
                    px = 0;
                    loop {
                        if regex != 0 {
                            found = window_copy_search_lr_regex(
                                gd,
                                &raw mut px,
                                &raw mut width,
                                py,
                                px,
                                (*gd).sx,
                                &raw mut reg,
                            );
                            // A tab at the end of the match is part of it.
                            let gc =
                                grid_get_cell(&*gd, px.wrapping_add(width).wrapping_sub(1), py);
                            if gc.data.width > 2 {
                                width += gc.data.width as u32 - 1;
                            }
                            if !found {
                                break;
                            }
                        } else {
                            let Some(at) = window_copy_search_lr(
                                &*gd,
                                &*screen_grid(ssp),
                                py,
                                px,
                                (*gd).sx,
                                cis != 0,
                            ) else {
                                break;
                            };
                            px = at;
                        }
                        nfound += 1;

                        px += window_copy_search_mark_match(data, px, py, width, regex != 0);
                    }

                    let t = get_timer();
                    if t - tstart > WINDOW_COPY_SEARCH_TIMEOUT {
                        (*data).timeout = 1;
                        break;
                    }
                    if stop != 0 && t > stop {
                        stopped = 1;
                        break;
                    }
                }
                if (*data).timeout != 0 {
                    window_copy_clear_marks(wme);
                    break 'out;
                }

                if stopped != 0 && stop != 0 {
                    // Try again but just the visible context.
                    window_copy_visible_lines(data, &raw mut start, &raw mut end);
                    stop = 0;
                    continue 'again;
                }

                if visible_only == 0 {
                    if stopped != 0 {
                        if nfound > 1000 {
                            (*data).searchcount = 1000;
                        } else if nfound > 100 {
                            (*data).searchcount = 100;
                        } else if nfound > 10 {
                            (*data).searchcount = 10;
                        } else {
                            (*data).searchcount = -1;
                        }
                        (*data).searchmore = 1;
                    } else {
                        (*data).searchcount = nfound as i32;
                        (*data).searchmore = 0;
                    }
                }

                break;
            }
        } // out:
        if ssp == &raw mut ss {
            screen_free(&mut ss);
        }
        if regex != 0 {
            libc::regfree(&raw mut reg);
        }
        true
    }
}

pub unsafe fn window_copy_clear_marks(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).searchcount = -1;
        (*data).searchmore = 0;

        (*data).searchmark = None;
    }
}

pub unsafe fn window_copy_search_up(wme: *mut window_mode_entry, regex: i32) -> bool {
    unsafe { window_copy_search(wme, 0, regex) }
}

pub unsafe fn window_copy_search_down(wme: *mut window_mode_entry, regex: i32) -> bool {
    unsafe { window_copy_search(wme, 1, regex) }
}

pub unsafe fn window_copy_goto_line(wme: *mut window_mode_entry, linestr: *const u8) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        let Ok(mut lineno) = strtonum(linestr, -1, i32::MAX) else {
            return;
        };
        let hsize = screen_hsize((*data).backing);

        if window_copy_line_number_is_absolute(wme) {
            let line = if lineno <= 0 {
                1
            } else if lineno as u32 > hsize + 1 {
                hsize + 1
            } else {
                lineno as u32
            };
            (*data).oy = hsize - (line - 1);
        } else {
            if lineno < 0 || lineno as u32 > hsize {
                lineno = hsize as i32;
            }
            (*data).oy = lineno as u32;
        }

        window_copy_update_selection(wme, 1, 0);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_match_start_end(
    data: *mut window_copy_mode_data,
    at: u32,
    start: *mut u32,
    end: *mut u32,
) {
    unsafe {
        let gd: *mut grid = screen_grid((*data).backing);
        let last = ((*gd).sy * (*gd).sx) - 1;
        let mark = (*data).mark_at(at as usize);

        *start = at;
        *end = at;
        while *start != 0 && (*data).mark_at(*start as usize) == mark {
            (*start) -= 1;
        }
        if (*data).mark_at(*start as usize) != mark {
            (*start) += 1;
        }
        while *end != last && (*data).mark_at(*end as usize) == mark {
            (*end) += 1;
        }
        if (*data).mark_at(*end as usize) != mark {
            (*end) -= 1;
        }
    }
}

pub unsafe fn window_copy_match_at_cursor(data: *mut window_copy_mode_data) -> Option<String> {
    unsafe {
        let gd: *mut grid = screen_grid((*data).backing);
        let mut gc: grid_cell;
        let mut start: u32 = 0;
        let mut end: u32 = 0;
        let sx = screen_size_x((*data).backing);

        (*data).searchmark.as_ref()?;

        let cy = screen_hsize((*data).backing) - (*data).oy + (*data).cy;

        let Ok(mut at) = window_copy_search_mark_at(data, (*data).cx, cy) else {
            return None;
        };

        if (*data).mark_at(at as usize) == 0
            && (at == 0
                || ({
                    at -= 1;
                    (*data).mark_at(at as usize) == 0
                }))
        {
            return None;
        } // Allow one position after the match.
        window_copy_match_start_end(data, at, &raw mut start, &raw mut end);

        let mut buf: Vec<u8> = Vec::new();
        // Cells will not be set in the marked array unless they are valid text
        // and wrapping will be taken care of, so we can just copy.
        for at in start..=end {
            let py = at / sx;
            let px = at - (py * sx);

            gc = grid_get_cell(&*gd, px, (*gd).hsize + py - (*data).oy);
            if gc.flags.intersects(grid_flag::TAB) {
                buf.push(b'\t');
            } else if gc.flags.intersects(grid_flag::PADDING) {
                // nothing to do
            } else {
                buf.extend(gc.data.initialized_slice());
            }
        }
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

pub unsafe fn window_copy_update_style(
    wme: *mut window_mode_entry,
    fx: u32,
    fy: u32,
    gc: *mut grid_cell,
    mgc: *const grid_cell,
    cgc: *const grid_cell,
    mkgc: *const grid_cell,
    clgc: *const grid_cell,
) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let mut start: u32 = 0;
        let mut end: u32 = 0;
        let mut inv = 0;
        let mut found = 0;

        let cy = screen_hsize((*data).backing) - (*data).oy + (*data).cy;
        if fy == cy {
            if (*clgc).fg != 8 {
                (*gc).fg = (*clgc).fg;
            }
            if (*clgc).bg != 8 {
                (*gc).bg = (*clgc).bg;
            }
            (*gc).attr |= (*clgc).attr;
        }

        if (*data).showmark != 0 && fy == (*data).my {
            (*gc).attr = (*mkgc).attr;
            if fx == (*data).mx {
                inv = 1;
            }
            if inv != 0 {
                (*gc).fg = (*mkgc).bg;
                (*gc).bg = (*mkgc).fg;
            } else {
                (*gc).fg = (*mkgc).fg;
                (*gc).bg = (*mkgc).bg;
            }
        }

        if (*data).searchmark.is_none() {
            return;
        }

        let Ok(current) = window_copy_search_mark_at(data, fx, fy) else {
            return;
        };

        let mark = (*data).mark_at(current as usize) as u32;
        if mark == 0 {
            return;
        }

        if let Ok(mut cursor) = window_copy_search_mark_at(data, (*data).cx, cy) {
            let keys = modekey::try_from(options_get_number_(
                (*(*wp).window).options_ptr(),
                "mode-keys",
            ) as i32);
            if cursor != 0 && keys == Ok(modekey::MODEKEY_EMACS) && (*data).searchdirection != 0 {
                if (*data).mark_at(cursor as usize - 1) as u32 == mark {
                    cursor -= 1;
                    found = 1;
                }
            } else if (*data).mark_at(cursor as usize) as u32 == mark {
                found = 1;
            }
            if found != 0 {
                window_copy_match_start_end(data, cursor, &raw mut start, &raw mut end);
                if current >= start && current <= end {
                    (*gc).attr = (*cgc).attr;
                    if inv != 0 {
                        (*gc).fg = (*cgc).bg;
                        (*gc).bg = (*cgc).fg;
                    } else {
                        (*gc).fg = (*cgc).fg;
                        (*gc).bg = (*cgc).bg;
                    }
                    return;
                }
            }
        }

        (*gc).attr = (*mgc).attr;
        if inv != 0 {
            (*gc).fg = (*mgc).bg;
            (*gc).bg = (*mgc).fg;
        } else {
            (*gc).fg = (*mgc).fg;
            (*gc).bg = (*mgc).bg;
        }
    }
}

pub unsafe fn window_copy_write_one(
    wme: *mut window_mode_entry,
    ctx: *mut screen_write_ctx,
    px: u32,
    py: u32,
    fy: u32,
    nx: u32,
    mgc: *const grid_cell,
    cgc: *const grid_cell,
    mkgc: *const grid_cell,
    clgc: *const grid_cell,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd: *mut grid = screen_grid((*data).backing);
        let mut gc: grid_cell;

        screen_write_cursormove(ctx, px as i32, py as i32, 0);
        for fx in 0..nx {
            gc = grid_get_cell(&*gd, fx, fy);
            if fx + gc.data.width as u32 <= nx {
                window_copy_update_style(wme, fx, fy, &raw mut gc, mgc, cgc, mkgc, clgc);
                if gc.flags.intersects(grid_flag::PADDING) {
                    // The padding cell is drawn as a space only if the character before it did
                    // not move the cursor past it.
                    if (*(*ctx).s).cy == py && (*(*ctx).s).cx <= px + fx {
                        gc.flags &= !grid_flag::PADDING;
                        screen_write_cursormove(ctx, (px + fx) as i32, py as i32, 0);
                        screen_write_putc(ctx, &raw const gc, b' ');
                    }
                } else if gc.flags.intersects(grid_flag::TAB) {
                    let width = gc.data.width;
                    gc.flags &= !grid_flag::TAB;
                    for _ in 0..width {
                        screen_write_putc(ctx, &raw const gc, b' ');
                    }
                } else {
                    screen_write_cell(ctx, &raw mut gc);
                }
            } else {
                // A character that does not fit is a space, so no text of an old line stays.
                screen_write_putc(ctx, &GRID_DEFAULT_CELL, b' ');
            }
        }
    }
}

/// The mode of the line numbers, off if they are turned off for this copy mode.
unsafe fn window_copy_line_number_mode(wme: *mut window_mode_entry) -> window_copy_line_numbers {
    use window_copy_line_numbers::*;

    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let oo: *mut options = (*(*wp).window).options_ptr();

        if (*data).line_numbers == 0 {
            return WINDOW_COPY_LINE_NUMBERS_OFF;
        }
        let mode = match options_get_number_(oo, "copy-mode-line-numbers") {
            1 => WINDOW_COPY_LINE_NUMBERS_DEFAULT,
            2 => WINDOW_COPY_LINE_NUMBERS_ABSOLUTE,
            3 => WINDOW_COPY_LINE_NUMBERS_RELATIVE,
            4 => WINDOW_COPY_LINE_NUMBERS_HYBRID,
            _ => WINDOW_COPY_LINE_NUMBERS_OFF,
        };
        if (*data).line_numbers == 2 && mode == WINDOW_COPY_LINE_NUMBERS_OFF {
            return WINDOW_COPY_LINE_NUMBERS_DEFAULT;
        }
        mode
    }
}

/// Do the line numbers start at the first line of history?
unsafe fn window_copy_line_number_is_absolute(wme: *mut window_mode_entry) -> bool {
    use window_copy_line_numbers::*;

    unsafe {
        matches!(
            window_copy_line_number_mode(wme),
            WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
                | WINDOW_COPY_LINE_NUMBERS_RELATIVE
                | WINDOW_COPY_LINE_NUMBERS_HYBRID
        )
    }
}

unsafe fn window_copy_line_numbers_active(wme: *mut window_mode_entry) -> bool {
    unsafe {
        window_copy_line_number_mode(wme) != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF
    }
}

/// Does copy mode style the line with the cursor?
unsafe fn window_copy_cursor_line_active(wme: *mut window_mode_entry) -> bool {
    unsafe {
        let oo: *mut options = (*(*(*wme).wp).window).options_ptr();

        cstr_to_str(options_get_string_(oo, "copy-mode-current-line-style")) != "default"
    }
}

/// Width of the line numbers and the space after them, 0 if there are none.
unsafe fn window_copy_line_number_width(wme: *mut window_mode_entry) -> u32 {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if !window_copy_line_numbers_active(wme) {
            return 0;
        }

        let mut lines = screen_hsize((*data).backing)
            .saturating_add(screen_size_y((*data).backing))
            .saturating_add(1);
        let mut digits = 1;
        while lines >= 10 {
            lines /= 10;
            digits += 1;
        }
        digits.max(3) + 1
    }
}

/// Column on the screen of column cx of the text (sx is the width of the screen).
unsafe fn window_copy_cursor_offset(wme: *mut window_mode_entry, cx: u32, sx: u32) -> u32 {
    unsafe {
        let width = window_copy_line_number_width(wme);

        if width == 0 {
            return cx;
        }
        let content = if width >= sx { 1 } else { sx - width };
        if cx >= content {
            return sx.saturating_sub(1);
        }
        width + cx
    }
}

/// Column of the text of column vx of the screen (sx is the width of the screen).
unsafe fn window_copy_cursor_unoffset(wme: *mut window_mode_entry, mut vx: u32, sx: u32) -> u32 {
    unsafe {
        let width = window_copy_line_number_width(wme);

        if width == 0 {
            return vx;
        }
        let content = if width >= sx { 1 } else { sx - width };
        if vx < width {
            return 0;
        }
        vx -= width;
        if vx >= content {
            return content - 1;
        }
        vx
    }
}

/// Turn the line numbers of a pane in copy mode on or off.
pub unsafe fn window_copy_set_line_numbers(wp: *mut window_pane, enabled: bool) {
    unsafe {
        let wme = window_pane_mode_first_of(wp, &raw const WINDOW_COPY_MODE);

        if wme.is_null() {
            return;
        }
        window_copy_set_line_numbers1(wme, enabled, false);
    }
}

/// Turn the line numbers of a copy mode on or off. `force` makes them show even if the option is
/// off (the mode is then 2, the default numbering).
unsafe fn window_copy_set_line_numbers1(wme: *mut window_mode_entry, enabled: bool, force: bool) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let oo: *mut options = (*(*(*wme).wp).window).options_ptr();

        if data.is_null() {
            return;
        }
        let active = window_copy_line_numbers_active(wme);
        let line_numbers = if !enabled {
            0
        } else if force
            && options_get_number_(oo, "copy-mode-line-numbers")
                == window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF as i64
        {
            2
        } else {
            1
        };
        if (*data).line_numbers == line_numbers && active == enabled {
            return;
        }
        (*data).line_numbers = line_numbers;
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_cmd_line_numbers_on(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        window_copy_set_line_numbers1((*cs).wme, true, true);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

pub unsafe fn window_copy_cmd_line_numbers_off(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        window_copy_set_line_numbers1((*cs).wme, false, false);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

pub unsafe fn window_copy_cmd_line_numbers_toggle(
    cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    unsafe {
        window_copy_set_line_numbers1((*cs).wme, !window_copy_line_numbers_active((*cs).wme), true);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

pub unsafe fn window_copy_write_line(
    wme: *mut window_mode_entry,
    ctx: *mut screen_write_ctx,
    py: u32,
) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let oo: *mut options = (*(*wp).window).options_ptr();
        let mut gc: grid_cell = zeroed();
        let mut mgc: grid_cell = zeroed();
        let mut cgc: grid_cell = zeroed();
        let mut mkgc: grid_cell = zeroed();
        let mut clgc: grid_cell = zeroed();
        let mut ln_gc: grid_cell = zeroed();
        let mut cur_ln_gc: grid_cell = zeroed();
        let sx = screen_size_x(s);
        let hsize = screen_hsize((*data).backing);

        let width = window_copy_line_number_width(wme);
        let content_sx = if width >= sx {
            1
        } else if width != 0 {
            sx - width
        } else {
            sx
        };

        let ft = format_create_defaults(null_mut(), null_mut(), null_mut(), null_mut(), wp);

        style_apply(&raw mut gc, oo, c!("copy-mode-position-style"), ft);
        gc.flags |= grid_flag::NOPALETTE;
        style_apply(&raw mut mgc, oo, c!("copy-mode-match-style"), ft);
        mgc.flags |= grid_flag::NOPALETTE;
        style_apply(&raw mut cgc, oo, c!("copy-mode-current-match-style"), ft);
        cgc.flags |= grid_flag::NOPALETTE;
        style_apply(&raw mut mkgc, oo, c!("copy-mode-mark-style"), ft);
        mkgc.flags |= grid_flag::NOPALETTE;
        style_apply(&raw mut clgc, oo, c!("copy-mode-current-line-style"), ft);
        clgc.flags |= grid_flag::NOPALETTE;
        if width != 0 {
            use window_copy_line_numbers::*;

            style_apply(&raw mut ln_gc, oo, c!("copy-mode-line-number-style"), ft);
            ln_gc.flags |= grid_flag::NOPALETTE;
            style_apply(
                &raw mut cur_ln_gc,
                oo,
                c!("copy-mode-current-line-number-style"),
                ft,
            );
            cur_ln_gc.flags |= grid_flag::NOPALETTE;
            let current = py == (*data).cy;
            let absolute = hsize - (*data).oy + py + 1;
            let mode = window_copy_line_number_mode(wme);
            let line_number = if mode == WINDOW_COPY_LINE_NUMBERS_DEFAULT {
                py.abs_diff((*data).oy)
            } else if mode == WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
                || (mode == WINDOW_COPY_LINE_NUMBERS_HYBRID && current)
            {
                absolute
            } else {
                py.abs_diff((*data).cy)
            };
            screen_write_cursormove(ctx, 0, py as i32, 0);
            screen_write_nputs!(
                ctx,
                width as isize,
                if current {
                    &raw const cur_ln_gc
                } else {
                    &raw const ln_gc
                },
                "{:>1$} ",
                line_number,
                width as usize - 1,
            );
        }

        window_copy_write_one(
            wme,
            ctx,
            width,
            py,
            hsize - (*data).oy + py,
            content_sx,
            &raw mut mgc,
            &raw mut cgc,
            &raw mut mkgc,
            &raw mut clgc,
        );

        if py == 0 && (*s).rupper < (*s).rlower && !(*data).hide_position {
            let value = options_get_string_(oo, "copy-mode-position-format");
            if *value != b'\0' {
                let expanded = format_expand(ft, value);
                if *expanded != b'\0' {
                    screen_write_cursormove(ctx, width as i32, 0, 0);
                    format_draw(
                        ctx,
                        &raw const gc,
                        content_sx,
                        cstr_to_str(expanded).as_bytes(),
                        null_mut(),
                        0,
                    );
                }
                free_(expanded);
            }
        }

        if py == (*data).cy && (*data).cx >= content_sx {
            screen_write_cursormove(
                ctx,
                window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
                py as i32,
                0,
            );
            screen_write_putc(ctx, &raw const GRID_DEFAULT_CELL, b'$');
        }

        format_free(ft);
    }
}

pub unsafe fn window_copy_write_lines(
    wme: *mut window_mode_entry,
    ctx: *mut screen_write_ctx,
    py: u32,
    ny: u32,
) {
    unsafe {
        // C counts in u_int: a count that wraps the end gives no lines.
        for yy in py..py.wrapping_add(ny) {
            window_copy_write_line(wme, ctx, yy);
        }
    }
}

pub unsafe fn window_copy_redraw_selection(wme: *mut window_mode_entry, old_y: u32) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd: *mut grid = screen_grid((*data).backing);

        let new_y = (*data).cy;
        let (start, mut end) = if old_y <= new_y {
            (old_y, new_y)
        } else {
            (new_y, old_y)
        };

        // In word selection mode the first word on the line below the cursor
        // might be selected, so add this line to the redraw area.
        if (*data).selflag == selflag::SEL_WORD && end < (*gd).sy + (*data).oy - 1 {
            end += 1;
        } // Last grid line in data coordinates.
        window_copy_redraw_lines(wme, start, end - start + 1);
    }
}

pub unsafe fn window_copy_redraw_lines(wme: *mut window_mode_entry, py: u32, ny: u32) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let mut ctx: screen_write_ctx = zeroed();

        if window_copy_line_number_width(wme) != 0 {
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
            for i in py..(py + ny) {
                window_copy_write_line(wme, &raw mut ctx, i);
            }
            screen_write_cursormove(
                &raw mut ctx,
                window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
                (*data).cy as i32,
                0,
            );
            screen_write_stop(&raw mut ctx);
            (*wp).flags |= window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR;
            return;
        }

        // Under an overlay scrollbar the pane is redrawn by the scene, not written to the tty.
        if window_pane_scrollbar_overlay_visible(wp) {
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        } else {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
        }
        for i in py..(py + ny) {
            window_copy_write_line(wme, &raw mut ctx, i);
        }
        screen_write_cursormove(
            &raw mut ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
            (*data).cy as i32,
            0,
        );
        screen_write_stop(&raw mut ctx);

        window_pane_scrollbar_redraw(wp);
    }
}

pub unsafe fn window_copy_redraw_screen(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        window_copy_redraw_lines(wme, 0, screen_size_y(&raw mut (*data).screen));
    }
}

unsafe fn window_copy_style_changed(wme: NonNull<window_mode_entry>) {
    unsafe {
        let wme = wme.as_ptr();
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if (*data).screen.sel.is_some() {
            window_copy_set_selection(wme, 0, 1);
        }
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_synchronize_cursor_end(
    wme: *mut window_mode_entry,
    mut begin: i32,
    no_reset: i32,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        let mut xx = (*data).cx;
        let mut yy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        match (*data).selflag {
            selflag::SEL_WORD => {
                if no_reset == 0 {
                    begin = 0;
                    if (*data).dy > yy || ((*data).dy == yy && (*data).dx > xx) {
                        // Right to left selection.
                        window_copy_cursor_previous_word_pos(
                            wme,
                            (*data).separators_ptr(),
                            &raw mut xx,
                            &raw mut yy,
                        );
                        begin = 1;

                        // Reset the end.
                        (*data).endselx = (*data).endselrx;
                        (*data).endsely = (*data).endselry;
                    } else {
                        // Left to right selection.
                        if xx >= window_copy_find_length(wme, yy)
                            || !window_copy_in_set(wme, xx + 1, yy, WHITESPACE)
                        {
                            window_copy_cursor_next_word_end_pos(
                                wme,
                                (*data).separators_ptr(),
                                &raw mut xx,
                                &raw mut yy,
                            );
                        }

                        // Reset the start.
                        (*data).selx = (*data).selrx;
                        (*data).sely = (*data).selry;
                    }
                }
            }
            selflag::SEL_LINE => {
                if no_reset == 0 {
                    begin = 0;
                    if (*data).dy > yy {
                        // Right to left selection.
                        xx = 0;
                        begin = 1;

                        // Reset the end.
                        (*data).endselx = (*data).endselrx;
                        (*data).endsely = (*data).endselry;
                    } else {
                        // Left to right selection.
                        if yy < (*data).endselry {
                            yy = (*data).endselry;
                        }
                        xx = window_copy_find_length(wme, yy);

                        // Reset the start.
                        (*data).selx = (*data).selrx;
                        (*data).sely = (*data).selry;
                    }
                }
            }
            selflag::SEL_CHAR => (),
        }
        if begin != 0 {
            (*data).selx = xx;
            (*data).sely = yy;
        } else {
            (*data).endselx = xx;
            (*data).endsely = yy;
        }
    }
}

pub unsafe fn window_copy_synchronize_cursor(wme: *mut window_mode_entry, no_reset: i32) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        match (*data).cursordrag {
            cursordrag::CURSORDRAG_ENDSEL => window_copy_synchronize_cursor_end(wme, 0, no_reset),
            cursordrag::CURSORDRAG_SEL => window_copy_synchronize_cursor_end(wme, 1, no_reset),
            cursordrag::CURSORDRAG_NONE => (),
        }
    }
}

pub unsafe fn window_copy_update_cursor(wme: *mut window_mode_entry, mut cx: u32, cy: u32) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let mut ctx: screen_write_ctx = zeroed();

        // Allow rectangle selection to extend past end of current line to behave the same as vi
        // with virtualedit=block set: the cursor is not limited to the line then.
        if !(*data).rectflag && cy < screen_size_y(s) {
            let py = (screen_hsize((*data).backing) + cy).wrapping_sub((*data).oy);
            // C 3.7 still sets allow_onemore from "a rectangle with a selection" here, which is
            // never true: the rectangle case is excluded above.
            let maxx = window_copy_cursor_limit(wme, py, false);
            if cx > maxx {
                cx = maxx;
            }
        }

        let old_cx = (*data).cx;
        let old_cy = (*data).cy;
        (*data).cx = cx;
        (*data).cy = cy;
        if window_copy_line_numbers_active(wme) {
            let width = window_copy_line_number_width(wme);

            if (*s).sel.is_some() || (*data).lineflag != line_sel::LINE_SEL_NONE || old_cy != cy {
                window_copy_redraw_screen(wme);
                return;
            }
            let content_sx = if width >= screen_size_x(s) {
                1
            } else {
                screen_size_x(s) - width
            };
            if old_cx >= content_sx || cx >= content_sx {
                window_copy_redraw_screen(wme);
                return;
            }
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
            screen_write_cursormove(
                &raw mut ctx,
                window_copy_cursor_offset(wme, cx, screen_size_x(s)) as i32,
                cy as i32,
                0,
            );
            screen_write_stop(&raw mut ctx);
            return;
        }
        if old_cy != (*data).cy && window_copy_cursor_line_active(wme) {
            window_copy_redraw_lines(wme, old_cy, 1);
            window_copy_redraw_lines(wme, (*data).cy, 1);
            return;
        }
        if old_cx == screen_size_x(s) {
            window_copy_redraw_lines(wme, old_cy, 1);
        }
        if (*data).cx == screen_size_x(s) {
            window_copy_redraw_lines(wme, (*data).cy, 1);
        } else {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
            screen_write_cursormove(
                &raw mut ctx,
                window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
                (*data).cy as i32,
                0,
            );
            screen_write_stop(&raw mut ctx);
        }
    }
}

pub unsafe fn window_copy_start_selection(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).selx = (*data).cx;
        (*data).sely = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        (*data).endselx = (*data).selx;
        (*data).endsely = (*data).sely;

        (*data).cursordrag = cursordrag::CURSORDRAG_ENDSEL;

        window_copy_set_selection(wme, 1, 0);
    }
}

unsafe fn window_copy_adjust_selection(
    wme: *mut window_mode_entry,
    selx: &mut u32,
    sely: &mut u32,
) -> window_copy_rel_pos {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        let mut sx = *selx;
        let mut sy = *sely;
        let relpos;

        let ty = screen_hsize((*data).backing) - (*data).oy;
        if sy < ty {
            relpos = window_copy_rel_pos::WINDOW_COPY_REL_POS_ABOVE;
            if !(*data).rectflag {
                sx = 0;
            }
            sy = 0;
        } else if sy > ty + screen_size_y(s) - 1 {
            relpos = window_copy_rel_pos::WINDOW_COPY_REL_POS_BELOW;
            if !(*data).rectflag {
                sx = screen_size_x(s) - 1;
            }
            sy = screen_size_y(s) - 1;
        } else {
            relpos = window_copy_rel_pos::WINDOW_COPY_REL_POS_ON_SCREEN;
            sy -= ty;
        }

        *selx = sx;
        *sely = sy;
        relpos
    }
}

pub unsafe fn window_copy_update_selection(
    wme: *mut window_mode_entry,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        if (*s).sel.is_none() && (*data).lineflag == line_sel::LINE_SEL_NONE {
            return 0;
        }
        window_copy_set_selection(wme, may_redraw, no_reset)
    }
}

/// Update the visible selection after the view has changed. If the mouse is not dragging, keep
/// the selection endpoints anchored to the same text.
unsafe fn window_copy_update_selection_view(
    wme: *mut window_mode_entry,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        if (*data).cursordrag != cursordrag::CURSORDRAG_NONE {
            return window_copy_update_selection(wme, may_redraw, no_reset);
        }

        let selx = (*data).selx;
        let sely = (*data).sely;
        let endselx = (*data).endselx;
        let endsely = (*data).endsely;

        let changed = window_copy_update_selection(wme, may_redraw, 1);

        (*data).selx = selx;
        (*data).sely = sely;
        (*data).endselx = endselx;
        (*data).endsely = endsely;
        changed
    }
}

/// Whether x,y (a position on the screen) is inside the selection, and which end of the selection
/// is the nearer: (inside, `on_start`, `on_end`).
unsafe fn window_copy_mouse_in_selection(
    wme: *mut window_mode_entry,
    x: u32,
    y: u32,
) -> (bool, bool, bool) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let sx = screen_size_x(&raw mut (*data).screen);
        let sy = screen_size_y(&raw mut (*data).screen);

        if (*data).screen.sel.is_none() {
            return (false, false, false);
        }

        let hsize = screen_hsize((*data).backing);
        let screeny = hsize.wrapping_sub((*data).oy);

        let selx = window_copy_cursor_offset(wme, (*data).selx, sx);
        let sely = (*data).sely.wrapping_sub(screeny);
        if (*data).sely >= screeny && sely < sy && x == selx && y == sely {
            return (true, true, false);
        }

        let endselx = window_copy_cursor_offset(wme, (*data).endselx, sx);
        let endsely = (*data).endsely.wrapping_sub(screeny);
        if (*data).endsely >= screeny && endsely < sy && x == endselx && y == endsely {
            return (true, false, true);
        }

        let cursorx = window_copy_cursor_offset(wme, (*data).cx, sx);
        let cursory = (*data).cy;
        if (x != cursorx || y != cursory) && !screen_check_selection(&(*data).screen, x, y) {
            return (false, false, false);
        }

        let mx = window_copy_cursor_unoffset(wme, x, sx);
        let my = screeny.wrapping_add(y);
        let mpos = i64::from(my) * (i64::from(sx) + 1) + i64::from(mx);
        let spos = i64::from((*data).sely) * (i64::from(sx) + 1) + i64::from((*data).selx);
        let epos = i64::from((*data).endsely) * (i64::from(sx) + 1) + i64::from((*data).endselx);
        let dstart = (mpos - spos).abs();
        let dend = (mpos - epos).abs();
        (true, dstart <= dend, dstart > dend)
    }
}

pub unsafe fn window_copy_set_selection(
    wme: *mut window_mode_entry,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let oo: *mut options = (*(*wp).window).options_ptr();
        let mut gc: grid_cell = zeroed();

        window_copy_synchronize_cursor(wme, no_reset);

        // Adjust the selection.
        let mut sx = (*data).selx;
        let mut sy = (*data).sely;
        let startrelpos = window_copy_adjust_selection(wme, &mut sx, &mut sy);

        // Adjust the end of selection.
        let mut endsx = (*data).endselx;
        let mut endsy = (*data).endsely;
        let endrelpos = window_copy_adjust_selection(wme, &mut endsx, &mut endsy);

        // Selection is outside of the current screen
        if startrelpos == endrelpos
            && startrelpos != window_copy_rel_pos::WINDOW_COPY_REL_POS_ON_SCREEN
        {
            screen_hide_selection(&mut *s);
            return 0;
        }

        // Set colours and selection.
        let ft = format_create_defaults(null_mut(), null_mut(), null_mut(), null_mut(), wp);
        style_apply(&raw mut gc, oo, c!("copy-mode-selection-style"), ft);
        gc.flags |= grid_flag::NOPALETTE;
        format_free(ft);
        let mut clipx = window_copy_line_number_width(wme);
        if clipx >= screen_size_x(s) {
            clipx = screen_size_x(s) - 1;
        }
        if window_copy_line_numbers_active(wme) {
            sx = window_copy_cursor_offset(wme, sx, screen_size_x(s));
            endsx = window_copy_cursor_offset(wme, endsx, screen_size_x(s));
        }
        screen_set_selection(
            &mut *s,
            sx,
            sy,
            endsx,
            endsy,
            (*data).rectflag as u32,
            clipx,
            (*data).modekeys,
            &gc,
        );

        if (*data).rectflag && may_redraw != 0 {
            // Can't rely on the caller to redraw the right lines for
            // rectangle selection - find the highest line and the number
            // of lines, and redraw just past that in both directions
            let cy = (*data).cy;
            if (*data).cursordrag == cursordrag::CURSORDRAG_ENDSEL {
                if sy < cy {
                    window_copy_redraw_lines(wme, sy, cy - sy + 1);
                } else {
                    window_copy_redraw_lines(wme, cy, sy - cy + 1);
                }
            } else if endsy < cy {
                window_copy_redraw_lines(wme, endsy, cy - endsy + 1);
            } else {
                window_copy_redraw_lines(wme, cy, endsy - cy + 1);
            }
        }

        1
    }
}

pub unsafe fn window_copy_get_selection(wme: *mut window_mode_entry, len: *mut usize) -> *mut u8 {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        let mut buf: *mut u8;
        let mut off: usize;
        let lastex;
        let restex;
        let firstsx;
        let restsx;

        if (*data).screen.sel.is_none() && (*data).lineflag == line_sel::LINE_SEL_NONE {
            buf =
                window_copy_match_at_cursor(data).map_or_default(|s| String::leak(s).as_mut_ptr());
            if !buf.is_null() {
                *len = strlen(buf);
            } else {
                *len = 0;
            }
            return buf;
        }

        buf = xmalloc(1).as_ptr().cast();
        off = 0;

        *buf = b'\0';

        // The selection extends from selx,sely to (adjusted) cx,cy on
        // the base screen.

        // Find start and end.
        let mut xx = (*data).endselx;
        let yy = (*data).endsely;
        let (sx, sy, mut ex, ey) = if yy < (*data).sely || (yy == (*data).sely && xx < (*data).selx)
        {
            (xx, yy, (*data).selx, (*data).sely)
        } else {
            ((*data).selx, (*data).sely, xx, yy)
        };

        // Trim ex to end of line.
        let ey_last = window_copy_find_length(wme, ey);
        if ex > ey_last {
            ex = ey_last;
        }

        // Deal with rectangle-copy if necessary; four situations: start of
        // first line (firstsx), end of last line (lastex), start (restsx) and
        // end (restex) of all other lines.
        xx = screen_size_x(s);

        // Behave according to mode-keys. If it is emacs, copy like emacs,
        // keeping the top-left-most character, and dropping the
        // bottom-right-most, regardless of copy direction. If it is vi, also
        // keep bottom-right-most character.
        let keys = modekey::try_from(
            options_get_number_((*(*wp).window).options_ptr(), "mode-keys") as i32,
        );
        if (*data).rectflag {
            // Need to ignore the column with the cursor in it, which for
            // rectangular copy means knowing which side the cursor is on.
            let selx = if (*data).cursordrag == cursordrag::CURSORDRAG_ENDSEL {
                (*data).selx
            } else {
                (*data).endselx
            };

            if selx < (*data).cx {
                // Selection start is on the left.
                if keys == Ok(modekey::MODEKEY_EMACS) {
                    lastex = (*data).cx;
                    restex = (*data).cx;
                } else {
                    lastex = (*data).cx + 1;
                    restex = (*data).cx + 1;
                }
                firstsx = selx;
                restsx = selx;
            } else {
                // Cursor is on the left.
                lastex = selx + 1;
                restex = selx + 1;
                firstsx = (*data).cx;
                restsx = (*data).cx;
            }
        } else {
            if keys == Ok(modekey::MODEKEY_EMACS) {
                lastex = ex;
            } else {
                lastex = ex + 1;
            }
            restex = xx;
            firstsx = sx;
            restsx = 0;
        }

        // Copy the lines.
        for i in sy..=ey {
            window_copy_copy_line(
                wme,
                &raw mut buf,
                &raw mut off,
                i,
                if i == sy { firstsx } else { restsx },
                if i == ey { lastex } else { restex },
            );
        }

        // Don't bother if no data.
        if off == 0 {
            free_(buf);
            *len = 0;
            return null_mut();
        }
        // Remove final \n (unless at end in vi mode).
        if (keys == Ok(modekey::MODEKEY_EMACS) || lastex <= ey_last)
            && (!grid_get_line(&mut *screen_grid((*data).backing), ey)
                .flags
                .intersects(grid_line_flag::WRAPPED)
                || lastex != ey_last)
        {
            off -= 1;
        }
        *len = off;
        buf
    }
}

pub unsafe fn window_copy_copy_buffer(
    wme: *mut window_mode_entry,
    prefix: *const u8,
    buf: *mut c_void,
    len: usize,
    set_paste: bool,
    set_clip: bool,
) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let mut ctx: screen_write_ctx = zeroed();

        if set_clip && options_get_number_(GLOBAL_OPTIONS, "set-clipboard") != 0 {
            let mut redraw = window_pane_flags::empty();
            if window_copy_line_numbers_active(wme)
                && (*wp).flags.intersects(window_pane_flags::PANE_REDRAW)
            {
                // Clear PANE_REDRAW so the clipboard write is not skipped.
                redraw = window_pane_flags::PANE_REDRAW;
                (*wp).flags &= !window_pane_flags::PANE_REDRAW;
            }
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
            screen_write_setselection(&raw mut ctx, c!(""), buf.cast(), len as u32);
            screen_write_stop(&raw mut ctx);
            (*wp).flags |= redraw;
            events_fire_pane("pane-set-clipboard", pane_id_of(wp));
        }

        if set_paste {
            paste_add(prefix, buf.cast(), len);
        } else {
            free_(buf);
        }
    }
}

pub unsafe fn window_copy_pipe_run(
    wme: *mut window_mode_entry,
    s: *mut session,
    mut cmd: *const u8,
    len: *mut usize,
) -> *mut c_void {
    unsafe {
        let buf = window_copy_get_selection(wme, len);
        if cmd.is_null() || *cmd == b'\0' {
            cmd = options_get_string_(GLOBAL_OPTIONS, "copy-command");
        }
        if !cmd.is_null() && *cmd != b'\0' {
            let job = job_run(
                cmd,
                0,
                null_mut(),
                null_mut(),
                s,
                null_mut(),
                None,
                None,
                None,
                null_mut(),
                job_flag::JOB_NOWAIT,
                -1,
                -1,
            );
            if !job.is_null() {
                bufferevent_write(job_get_event(job), buf.cast(), *len);
            }
        }
        buf.cast()
    }
}

pub unsafe fn window_copy_pipe(wme: *mut window_mode_entry, s: *mut session, cmd: *const u8) {
    unsafe {
        let mut len: usize = 0;

        let buf = window_copy_pipe_run(wme, s, cmd, &raw mut len);
        free_(buf);
    }
}

pub unsafe fn window_copy_copy_pipe(
    wme: *mut window_mode_entry,
    s: *mut session,
    prefix: *const u8,
    cmd: *const u8,
    set_paste: bool,
    set_clip: bool,
) {
    unsafe {
        let mut len: usize = 0;
        let buf = window_copy_pipe_run(wme, s, cmd, &raw mut len);
        if !buf.is_null() {
            window_copy_copy_buffer(wme, prefix, buf, len, set_paste, set_clip);
        }
    }
}

pub unsafe fn window_copy_copy_selection(
    wme: *mut window_mode_entry,
    prefix: *const u8,
    set_paste: bool,
    set_clip: bool,
) {
    unsafe {
        let mut len: usize = 0;
        let buf = window_copy_get_selection(wme, &raw mut len);
        if !buf.is_null() {
            window_copy_copy_buffer(wme, prefix, buf.cast(), len, set_paste, set_clip);
        }
    }
}

pub unsafe fn window_copy_append_selection(wme: *mut window_mode_entry) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let mut ctx: screen_write_ctx = zeroed();
        let mut bufsize = 0;
        let mut len: usize = 0;
        let mut buf = window_copy_get_selection(wme, &raw mut len);
        if buf.is_null() {
            return;
        }

        if options_get_number_(GLOBAL_OPTIONS, "set-clipboard") != 0 {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
            screen_write_setselection(&raw mut ctx, c!(""), buf.cast(), len as u32);
            screen_write_stop(&raw mut ctx);
            events_fire_pane("pane-set-clipboard", pane_id_of(wp));
        }

        let mut bufname = None;
        let pb = paste_get_top(&raw mut bufname);
        // The buffer may be replaced by paste_set below, so bufname is a copy.
        if !pb.is_null() {
            let bufdata = paste_buffer_data(pb, &raw mut bufsize);
            buf = xrealloc(buf.cast(), len + bufsize).as_ptr().cast();
            libc::memmove(buf.add(bufsize).cast(), buf.cast(), len);
            libc::memcpy(buf.cast(), bufdata.cast(), bufsize);
            len += bufsize;
        }
        if paste_set(buf, len, bufname.as_deref().map(str::as_bytes), null_mut()) != 0 {
            free_(buf);
        }
    }
}

pub unsafe fn window_copy_copy_line(
    wme: *mut window_mode_entry,
    buf: *mut *mut u8,
    off: *mut usize,
    sy: u32,
    mut sx: u32,
    mut ex: u32,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let gd: *mut grid = screen_grid((*data).backing);
        let mut gc: grid_cell;
        let mut ud: utf8_data = zeroed();
        let mut wrapped = false;

        if sx > ex {
            return;
        }

        // Work out if the line was wrapped at the screen edge and all of it is on screen.
        let gl: *mut grid_line = grid_get_line(&mut *gd, sy);
        if (*gl).flags.intersects(grid_line_flag::WRAPPED) && (*gl).cellsize as u32 <= (*gd).sx {
            wrapped = true;
        }

        // If the line was wrapped, don't strip spaces (use the full length).
        let xx = if wrapped {
            (*gl).cellsize as u32
        } else {
            window_copy_find_length(wme, sy)
        };

        if ex > xx {
            ex = xx;
        }
        if sx > xx {
            sx = xx;
        }

        if sx < ex {
            for i in sx..ex {
                gc = grid_get_cell(&*gd, i, sy);
                if gc.flags.intersects(grid_flag::PADDING) {
                    continue;
                }
                if gc.flags.intersects(grid_flag::TAB) {
                    utf8_set(&mut ud, b'\t');
                } else {
                    utf8_copy(&mut ud, &gc.data);
                }
                if ud.size == 1 && gc.attr.intersects(grid_attr::GRID_ATTR_CHARSET) {
                    let s = tty_acs_get(null_mut(), ud.data[0]);
                    if !s.is_null() && strlen(s) <= UTF8_SIZE {
                        ud.size = strlen(s) as u8;
                        libc::memcpy((&raw mut ud.data).cast(), s.cast(), ud.size as usize);
                    }
                }

                *buf = xrealloc((*buf).cast(), (*off) + ud.size as usize)
                    .as_ptr()
                    .cast();
                libc::memcpy(
                    (*buf).add(*off).cast(),
                    (&raw const ud.data).cast(),
                    ud.size as usize,
                );
                *off += ud.size as usize;
            }
        }

        // Only add a newline if the line wasn't wrapped.
        if !wrapped || ex != xx {
            *buf = xrealloc((*buf).cast(), (*off) + 1).as_ptr().cast();
            *(*buf).add(*off) = b'\n';
            (*off) += 1;
        }
    }
}

pub unsafe fn window_copy_clear_selection(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        screen_clear_selection(&mut (*data).screen);

        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
        (*data).lineflag = line_sel::LINE_SEL_NONE;
        (*data).selflag = selflag::SEL_CHAR;

        let py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let px = window_copy_cursor_limit(wme, py, (*data).rectflag);
        if (*data).cx > px {
            window_copy_update_cursor(wme, px, (*data).cy);
        }
    }
}

pub unsafe fn window_copy_in_set(
    wme: *mut window_mode_entry,
    px: u32,
    py: u32,
    set: &[u8],
) -> bool {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        grid_in_set(&*screen_grid((*data).backing), px, py, set) != 0
    }
}

pub unsafe fn window_copy_find_length(wme: *mut window_mode_entry, py: u32) -> u32 {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        grid_line_length(&*screen_grid((*data).backing), py)
    }
}

/// Can the cursor move into the extra cell after the text? Not with mode-keys vi.
unsafe fn window_copy_onemore(oo: *mut options) -> i32 {
    unsafe {
        let keys = modekey::try_from(options_get_number_(oo, "mode-keys") as i32);
        (keys != Ok(modekey::MODEKEY_VI)) as i32
    }
}

/// The last x position the cursor may have on a line: with mode-keys vi it cannot be in the extra
/// cell after the text, unless `allow_onemore` is set (a rectangle selection).
pub unsafe fn window_copy_cursor_limit(
    wme: *mut window_mode_entry,
    py: u32,
    allow_onemore: bool,
) -> u32 {
    unsafe {
        let oo = (*(*(*wme).wp).window).options_ptr();

        if allow_onemore || window_copy_onemore(oo) != 0 {
            return window_copy_find_length(wme, py);
        }
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        grid_line_limit(&*screen_grid((*data).backing), py)
    }
}

pub unsafe fn window_copy_cursor_start_of_line(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_start_of_line(1);
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
    }
}

pub unsafe fn window_copy_cursor_back_to_indentation(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_back_to_indentation();
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
    }
}

pub unsafe fn window_copy_cursor_end_of_line(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        if (*data).screen.sel.is_some() && (*data).rectflag {
            gr.cursor_end_of_line(1, 1);
        } else {
            gr.cursor_end_of_line(1, 0);
        }
        (px, py) = gr.get_cursor();
        if (*data).screen.sel.is_none() || !(*data).rectflag {
            px = window_copy_cursor_limit(wme, py, false);
        }
        window_copy_acquire_cursor_down(
            wme,
            hsize,
            screen_size_y(back_s),
            (*data).oy,
            oldy,
            px,
            py,
            0,
        );
    }
}

pub unsafe fn window_copy_other_end(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        // u_int selx, sely, cy, yy, hsize;

        if (*s).sel.is_none() && (*data).lineflag == line_sel::LINE_SEL_NONE {
            return;
        }

        if (*data).lineflag == line_sel::LINE_SEL_LEFT_RIGHT {
            (*data).lineflag = line_sel::LINE_SEL_RIGHT_LEFT;
        } else if (*data).lineflag == line_sel::LINE_SEL_RIGHT_LEFT {
            (*data).lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        }

        match (*data).cursordrag {
            cursordrag::CURSORDRAG_NONE | cursordrag::CURSORDRAG_SEL => {
                (*data).cursordrag = cursordrag::CURSORDRAG_ENDSEL;
            }
            cursordrag::CURSORDRAG_ENDSEL => (*data).cursordrag = cursordrag::CURSORDRAG_SEL,
        }

        let mut selx = (*data).endselx;
        let mut sely = (*data).endsely;
        if (*data).cursordrag == cursordrag::CURSORDRAG_SEL {
            selx = (*data).selx;
            sely = (*data).sely;
        }

        let cy = (*data).cy;
        let yy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        (*data).cx = selx;

        let hsize = screen_hsize((*data).backing);
        if sely < hsize - (*data).oy {
            // above
            (*data).oy = hsize - sely;
            (*data).cy = 0;
        } else if sely > hsize - (*data).oy + screen_size_y(s) {
            // below
            (*data).oy = hsize - sely + screen_size_y(s) - 1;
            (*data).cy = screen_size_y(s) - 1;
        } else {
            (*data).cy = cy + sely - yy;
        }
        let yy = (screen_hsize((*data).backing) + (*data).cy).wrapping_sub((*data).oy);
        let limit = window_copy_cursor_limit(wme, yy, (*data).rectflag);
        if (*data).cx > limit {
            (*data).cx = limit;
        }

        window_copy_update_selection(wme, 1, 1);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_cursor_left(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_left(1);
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
    }
}

pub unsafe fn window_copy_cursor_right(wme: *mut window_mode_entry, all: i32) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let oo: *mut options = (*(*wp).window).options_ptr();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;
        let onemore = window_copy_onemore(oo);

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_right(1, all, onemore);
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_down(
            wme,
            hsize,
            screen_size_y(back_s),
            (*data).oy,
            oldy,
            px,
            py,
            0,
        );
    }
}

pub unsafe fn window_copy_cursor_up(wme: *mut window_mode_entry, scroll_only: i32) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        let norectsel = (*data).screen.sel.is_none() || !(*data).rectflag;
        let oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let ox = window_copy_find_length(wme, oy);
        if norectsel && (*data).cx != ox {
            (*data).lastcx = (*data).cx;
            (*data).lastsx = ox;
        }

        if (*data).lineflag == line_sel::LINE_SEL_LEFT_RIGHT && oy == (*data).sely {
            window_copy_other_end(wme);
        }

        // With vi keys the cursor stays on the same text when the view scrolls.
        if scroll_only != 0
            && options_get_number_((*(*(*wme).wp).window).options_ptr(), "mode-keys")
                == modekey::MODEKEY_VI as i64
            && (*data).cy < screen_size_y(s) - 1
        {
            window_copy_update_cursor(wme, (*data).cx, (*data).cy + 1);
        }

        if scroll_only != 0 || (*data).cy == 0 {
            if norectsel {
                (*data).cx = (*data).lastcx;
            }
            window_copy_scroll_down(wme, 1);
            if scroll_only != 0 {
                if (*data).cy == screen_size_y(s) - 1 {
                    window_copy_redraw_lines(wme, (*data).cy, 1);
                } else {
                    window_copy_redraw_lines(wme, (*data).cy, 2);
                }
            }
        } else {
            if norectsel {
                window_copy_update_cursor(wme, (*data).lastcx, (*data).cy - 1);
            } else {
                window_copy_update_cursor(wme, (*data).cx, (*data).cy - 1);
            }
            if window_copy_update_selection(wme, 1, 0) != 0 {
                if (*data).cy == screen_size_y(s) - 1 {
                    window_copy_redraw_lines(wme, (*data).cy, 1);
                } else {
                    window_copy_redraw_lines(wme, (*data).cy, 2);
                }
            }
        }

        let mut px;
        let mut py;
        if norectsel {
            py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            px = window_copy_find_length(wme, py);
            if ((*data).cx >= (*data).lastsx && (*data).cx != px) || (*data).cx > px {
                window_copy_update_cursor(wme, px, (*data).cy);
                if window_copy_update_selection(wme, 1, 0) != 0 {
                    window_copy_redraw_lines(wme, (*data).cy, 1);
                }
            }
        }

        if (*data).lineflag == line_sel::LINE_SEL_LEFT_RIGHT {
            py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            if (*data).rectflag {
                px = screen_size_x((*data).backing);
            } else {
                px = window_copy_find_length(wme, py);
            }
            window_copy_update_cursor(wme, px, (*data).cy);
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        } else if (*data).lineflag == line_sel::LINE_SEL_RIGHT_LEFT {
            window_copy_update_cursor(wme, 0, (*data).cy);
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        }
    }
}

pub unsafe fn window_copy_cursor_down(wme: *mut window_mode_entry, scroll_only: i32) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;

        let norectsel = (*data).screen.sel.is_none() || !(*data).rectflag;
        let oy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let ox = window_copy_find_length(wme, oy);
        if norectsel && (*data).cx != ox {
            (*data).lastcx = (*data).cx;
            (*data).lastsx = ox;
        }

        if (*data).lineflag == line_sel::LINE_SEL_RIGHT_LEFT && oy == (*data).endsely {
            window_copy_other_end(wme);
        }

        // With vi keys the cursor stays on the same text when the view scrolls.
        if scroll_only != 0
            && options_get_number_((*(*(*wme).wp).window).options_ptr(), "mode-keys")
                == modekey::MODEKEY_VI as i64
            && (*data).cy > 0
        {
            window_copy_update_cursor(wme, (*data).cx, (*data).cy - 1);
        }

        if scroll_only != 0 || (*data).cy == screen_size_y(s) - 1 {
            if norectsel {
                (*data).cx = (*data).lastcx;
            }
            window_copy_scroll_up(wme, 1);
            if scroll_only != 0 && (*data).cy > 0 {
                window_copy_redraw_lines(wme, (*data).cy - 1, 2);
            }
        } else {
            if norectsel {
                window_copy_update_cursor(wme, (*data).lastcx, (*data).cy + 1);
            } else {
                window_copy_update_cursor(wme, (*data).cx, (*data).cy + 1);
            }
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy - 1, 2);
            }
        }

        let mut px;
        let mut py;
        if norectsel {
            py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            px = window_copy_find_length(wme, py);
            if ((*data).cx >= (*data).lastsx && (*data).cx != px) || (*data).cx > px {
                window_copy_update_cursor(wme, px, (*data).cy);
                if window_copy_update_selection(wme, 1, 0) != 0 {
                    window_copy_redraw_lines(wme, (*data).cy, 1);
                }
            }
        }

        if (*data).lineflag == line_sel::LINE_SEL_LEFT_RIGHT {
            py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
            if (*data).rectflag {
                px = screen_size_x((*data).backing);
            } else {
                px = window_copy_find_length(wme, py);
            }
            window_copy_update_cursor(wme, px, (*data).cy);
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        } else if (*data).lineflag == line_sel::LINE_SEL_RIGHT_LEFT {
            window_copy_update_cursor(wme, 0, (*data).cy);
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        }
    }
}

pub unsafe fn window_copy_cursor_jump(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx + 1;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        if gr.cursor_jump(&(*data).jumpchar_first()) {
            (px, py) = gr.get_cursor();
            window_copy_acquire_cursor_down(
                wme,
                hsize,
                screen_size_y(back_s),
                (*data).oy,
                oldy,
                px,
                py,
                0,
            );
        }
    }
}

pub unsafe fn window_copy_cursor_jump_back(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_left(0);
        if gr.cursor_jump_back(&(*data).jumpchar_first()) {
            (px, py) = gr.get_cursor();
            window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
        }
    }
}

pub unsafe fn window_copy_cursor_jump_to(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx + 2;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        if gr.cursor_jump(&(*data).jumpchar_first()) {
            gr.cursor_left(1);
            (px, py) = gr.get_cursor();
            window_copy_acquire_cursor_down(
                wme,
                hsize,
                screen_size_y(back_s),
                (*data).oy,
                oldy,
                px,
                py,
                0,
            );
        }
    }
}

pub unsafe fn window_copy_cursor_jump_to_back(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let oo: *mut options = (*(*(*wme).wp).window).options_ptr();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;
        let onemore = window_copy_onemore(oo);

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_left(0);
        gr.cursor_left(0);
        if gr.cursor_jump_back(&(*data).jumpchar_first()) {
            gr.cursor_right(1, 0, onemore);
            (px, py) = gr.get_cursor();
            window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
        }
    }
}

pub unsafe fn window_copy_cursor_next_word(wme: *mut window_mode_entry, separators: *const u8) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_next_word(CStr::from_ptr(separators.cast()).to_bytes());
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_down(
            wme,
            hsize,
            screen_size_y(back_s),
            (*data).oy,
            oldy,
            px,
            py,
            0,
        );
    }
}

/// Compute the next place where a word ends.
pub unsafe fn window_copy_cursor_next_word_end_pos(
    wme: *mut window_mode_entry,
    separators: *const u8,
    ppx: *mut u32,
    ppy: *mut u32,
) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let oo: *mut options = (*(*wp).window).options_ptr();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        if modekey::try_from(options_get_number_(oo, "mode-keys") as i32) == Ok(modekey::MODEKEY_VI)
        {
            if !gr.in_set(WHITESPACE) {
                gr.cursor_right(0, 0, 0);
            }
            gr.cursor_next_word_end(CStr::from_ptr(separators.cast()).to_bytes());
            gr.cursor_left(1);
        } else {
            gr.cursor_next_word_end(CStr::from_ptr(separators.cast()).to_bytes());
        }
        (px, py) = gr.get_cursor();
        *ppx = px;
        *ppy = py;
    }
}

/// Move to the next place where a word ends.
pub unsafe fn window_copy_cursor_next_word_end(
    wme: *mut window_mode_entry,
    separators: *const u8,
    no_reset: i32,
) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let oo: *mut options = (*(*wp).window).options_ptr();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        if modekey::try_from(options_get_number_(oo, "mode-keys") as i32) == Ok(modekey::MODEKEY_VI)
        {
            if !gr.in_set(WHITESPACE) {
                gr.cursor_right(0, 0, 0);
            }
            gr.cursor_next_word_end(CStr::from_ptr(separators.cast()).to_bytes());
            gr.cursor_left(1);
        } else {
            gr.cursor_next_word_end(CStr::from_ptr(separators.cast()).to_bytes());
        }
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_down(
            wme,
            hsize,
            screen_size_y(back_s),
            (*data).oy,
            oldy,
            px,
            py,
            no_reset,
        );
    }
}

/// Compute the previous place where a word begins.
pub unsafe fn window_copy_cursor_previous_word_pos(
    wme: *mut window_mode_entry,
    separators: *const u8,
    ppx: *mut u32,
    ppy: *mut u32,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let back_s: *mut screen = (*data).backing;

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_previous_word(
            CStr::from_ptr(separators.cast()).to_bytes(),
            // already=
            0,
            // stop_at_eol=
            true,
        );
        (px, py) = gr.get_cursor();
        *ppx = px;
        *ppy = py;
    }
}

/// Move to the previous place where a word begins.
pub unsafe fn window_copy_cursor_previous_word(
    wme: *mut window_mode_entry,
    separators: *const u8,
    already: i32,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let w: *mut window = (*(*wme).wp).window;
        let back_s: *mut screen = (*data).backing;

        let stop_at_eol = matches!(
            modekey::try_from(options_get_number_((*w).options_ptr(), "mode-keys") as i32),
            Ok(modekey::MODEKEY_EMACS)
        );

        let mut px = (*data).cx;
        let hsize = screen_hsize(back_s);
        let mut py = hsize + (*data).cy - (*data).oy;
        let oldy = (*data).cy;

        // SAFETY: nothing changes the backing grid while the reader lives.
        let mut gr = grid_reader::new(&*screen_grid(back_s), px, py);
        gr.cursor_previous_word(
            CStr::from_ptr(separators.cast()).to_bytes(),
            already,
            stop_at_eol,
        );
        (px, py) = gr.get_cursor();
        window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
    }
}

pub unsafe fn window_copy_cursor_prompt(
    wme: *mut window_mode_entry,
    direction: i32,
    start_output: bool,
) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = (*data).backing;
        let gd: *mut grid = screen_grid(s);
        let mut line = (*gd).hsize - (*data).oy + (*data).cy;

        let line_flag = if start_output {
            grid_line_flag::START_OUTPUT
        } else {
            grid_line_flag::START_PROMPT
        };

        let end_line: u32;
        let add: i32;
        if direction == 0 {
            // up
            add = -1;
            end_line = 0;
        } else {
            // down
            add = 1;
            end_line = (*gd).hsize + (*gd).sy - 1;
        }

        if line == end_line {
            return;
        }
        loop {
            if line == end_line {
                return;
            }
            line = line.wrapping_add_signed(add);

            if grid_get_line(&mut *gd, line).flags.intersects(line_flag) {
                break;
            }
        }

        (*data).cx = 0;
        if line > (*gd).hsize {
            (*data).cy = line - (*gd).hsize;
            (*data).oy = 0;
        } else {
            (*data).cy = 0;
            (*data).oy = (*gd).hsize - line;
        }

        window_copy_update_selection(wme, 1, 0);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_scroll_up(wme: *mut window_mode_entry, mut ny: u32) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let mut ctx: screen_write_ctx = zeroed();

        if (*data).oy < ny {
            ny = (*data).oy;
        }
        if ny == 0 {
            return;
        }
        (*data).oy -= ny;
        window_pane_scrollbar_show(wp, true);

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection_view(wme, 0, 0);
        if window_copy_cursor_line_active(wme) {
            window_copy_redraw_screen(wme);
            return;
        }
        if window_copy_line_numbers_active(wme) {
            if window_copy_line_number_mode(wme)
                != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
            {
                window_copy_redraw_screen(wme);
                return;
            }
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
            screen_write_cursormove(&raw mut ctx, 0, 0, 0);
            screen_write_deleteline(&raw mut ctx, ny, 8);
            window_copy_write_lines(wme, &raw mut ctx, screen_size_y(s).wrapping_sub(ny), ny);
            window_copy_write_line(wme, &raw mut ctx, 0);
            if screen_size_y(s) > 1 {
                window_copy_write_line(wme, &raw mut ctx, 1);
            }
            if screen_size_y(s) > 3 {
                window_copy_write_line(wme, &raw mut ctx, screen_size_y(s) - 2);
            }
            if (*s).sel.is_some() && screen_size_y(s) > ny {
                window_copy_write_line(wme, &raw mut ctx, screen_size_y(s) - ny - 1);
            }
            screen_write_cursormove(
                &raw mut ctx,
                window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
                (*data).cy as i32,
                0,
            );
            screen_write_stop(&raw mut ctx);
            (*wp).flags |= window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR;
            return;
        }

        if window_pane_scrollbar_overlay_visible(wp) {
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        } else {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
        }
        screen_write_cursormove(&raw mut ctx, 0, 0, 0);
        screen_write_deleteline(&raw mut ctx, ny, 8);
        window_copy_write_lines(wme, &raw mut ctx, screen_size_y(s).wrapping_sub(ny), ny);
        window_copy_write_line(wme, &raw mut ctx, 0);
        if screen_size_y(s) > 1 {
            window_copy_write_line(wme, &raw mut ctx, 1);
        }
        if screen_size_y(s) > 3 {
            window_copy_write_line(wme, &raw mut ctx, screen_size_y(s) - 2);
        }
        if (*s).sel.is_some() && screen_size_y(s) > ny {
            window_copy_write_line(wme, &raw mut ctx, screen_size_y(s) - ny - 1);
        }
        screen_write_cursormove(
            &raw mut ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
            (*data).cy as i32,
            0,
        );
        screen_write_stop(&raw mut ctx);
        window_pane_scrollbar_redraw(wp);
    }
}

pub unsafe fn window_copy_scroll_down(wme: *mut window_mode_entry, mut ny: u32) {
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let s: *mut screen = &raw mut (*data).screen;
        let mut ctx: screen_write_ctx = zeroed();

        if ny > screen_hsize((*data).backing) {
            return;
        }

        if (*data).oy > screen_hsize((*data).backing) - ny {
            ny = screen_hsize((*data).backing) - (*data).oy;
        }
        if ny == 0 {
            return;
        }
        (*data).oy += ny;
        window_pane_scrollbar_show(wp, true);

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection_view(wme, 0, 0);
        if window_copy_cursor_line_active(wme) {
            window_copy_redraw_screen(wme);
            return;
        }
        if window_copy_line_numbers_active(wme) {
            if window_copy_line_number_mode(wme)
                != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
            {
                window_copy_redraw_screen(wme);
                return;
            }
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
            screen_write_cursormove(&raw mut ctx, 0, 0, 0);
            screen_write_insertline(&raw mut ctx, ny, 8);
            window_copy_write_lines(wme, &raw mut ctx, 0, ny);
            if (*s).sel.is_some() && screen_size_y(s) > ny {
                window_copy_write_line(wme, &raw mut ctx, ny);
            } else if ny == 1 {
                window_copy_write_line(wme, &raw mut ctx, 1);
            }
            screen_write_cursormove(
                &raw mut ctx,
                window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
                (*data).cy as i32,
                0,
            );
            screen_write_stop(&raw mut ctx);
            (*wp).flags |= window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR;
            return;
        }

        if window_pane_scrollbar_overlay_visible(wp) {
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        } else {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
        }
        screen_write_cursormove(&raw mut ctx, 0, 0, 0);
        screen_write_insertline(&raw mut ctx, ny, 8);
        window_copy_write_lines(wme, &raw mut ctx, 0, ny);
        if (*s).sel.is_some() && screen_size_y(s) > ny {
            window_copy_write_line(wme, &raw mut ctx, ny);
        } else if ny == 1 {
            window_copy_write_line(wme, &raw mut ctx, 1);
        } // nuke position
        screen_write_cursormove(
            &raw mut ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
            (*data).cy as i32,
            0,
        );
        screen_write_stop(&raw mut ctx);
        window_pane_scrollbar_redraw(wp);
    }
}

pub unsafe fn window_copy_rectangle_set(wme: *mut window_mode_entry, rectflag: bool) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        (*data).rectflag = rectflag;

        let py = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        let px = window_copy_cursor_limit(wme, py, (*data).rectflag);
        if (*data).cx > px {
            window_copy_update_cursor(wme, px, (*data).cy);
        }

        window_copy_update_selection(wme, 1, 0);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_move_mouse(m: *mut mouse_event) {
    unsafe {
        let Some(wp) = cmd_mouse_pane(m, null_mut(), null_mut()) else {
            return;
        };
        // The first mode is the copy mode or the view mode.
        if window_pane_mode(wp.as_ptr()) == WINDOW_PANE_NO_MODE {
            return;
        }
        let wme = window_pane_mode_first(wp.as_ptr());

        let mut x = 0;
        let mut y = 0;
        if cmd_mouse_at(wp.as_ptr(), m, &raw mut x, &raw mut y, 0) != 0 {
            return;
        }

        let data: *mut window_copy_mode_data = (*wme).data.cast();
        x = window_copy_cursor_unoffset(wme, x, screen_size_x(&raw mut (*data).screen));
        window_copy_update_cursor(wme, x, y);
    }
}

pub unsafe fn window_copy_start_drag(c: *mut client, m: *mut mouse_event) {
    unsafe {
        if c.is_null() {
            return;
        }

        let Some(wp) = cmd_mouse_pane(m, null_mut(), null_mut()) else {
            return;
        };
        // The first mode is the copy mode or the view mode.
        if window_pane_mode(wp.as_ptr()) == WINDOW_PANE_NO_MODE {
            return;
        }
        let wme = window_pane_mode_first(wp.as_ptr());

        let mut x = 0;
        let mut y = 0;
        if cmd_mouse_at(wp.as_ptr(), m, &raw mut x, &raw mut y, 1) != 0 {
            return;
        }

        (*c).tty.mouse_drag_update = Some(window_copy_drag_update);
        (*c).tty.mouse_drag_release = Some(window_copy_drag_release);

        let data: *mut window_copy_mode_data = (*wme).data.cast();
        let (inside_selection, on_start, on_end) = window_copy_mouse_in_selection(wme, x, y);
        x = window_copy_cursor_unoffset(wme, x, screen_size_x(&raw mut (*data).screen));
        let yg = screen_hsize((*data).backing) + y - (*data).oy;
        if on_start
            || on_end
            || !inside_selection
            || x < (*data).selrx
            || x > (*data).endselrx
            || yg != (*data).selry
        {
            (*data).lineflag = line_sel::LINE_SEL_NONE;
            (*data).selflag = selflag::SEL_CHAR;
        }
        match (*data).selflag {
            selflag::SEL_WORD => {
                if !(*data).separators_ptr().is_null() {
                    window_copy_update_cursor(wme, x, y);
                    window_copy_cursor_previous_word_pos(
                        wme,
                        (*data).separators_ptr(),
                        &raw mut x,
                        &raw mut y,
                    );
                    y -= screen_hsize((*data).backing) - (*data).oy;
                }
                window_copy_update_cursor(wme, x, y);
            }
            selflag::SEL_LINE => window_copy_update_cursor(wme, 0, y),
            selflag::SEL_CHAR => {
                window_copy_update_cursor(wme, x, y);
                if !inside_selection {
                    window_copy_start_selection(wme);
                } else {
                    if on_start {
                        (*data).cursordrag = cursordrag::CURSORDRAG_SEL;
                    } else if on_end {
                        (*data).cursordrag = cursordrag::CURSORDRAG_ENDSEL;
                    }
                    window_copy_update_selection(wme, 1, 0);
                }
            }
        }

        window_copy_redraw_screen(wme);
        window_copy_drag_update(c, m);
    }
}

pub unsafe fn window_copy_drag_update(c: *mut client, m: *mut mouse_event) {
    unsafe {
        let mut x: u32 = 0;
        let mut y: u32 = 0;

        let tv: libc::timeval = libc::timeval {
            tv_sec: 0,
            tv_usec: WINDOW_COPY_DRAG_REPEAT_TIME,
        };

        if c.is_null() {
            return;
        }

        let Some(wp) = cmd_mouse_pane(m, null_mut(), null_mut()) else {
            return;
        };
        // The first mode is the copy mode or the view mode.
        if window_pane_mode(wp.as_ptr()) == WINDOW_PANE_NO_MODE {
            return;
        }
        let wme: *mut window_mode_entry = window_pane_mode_first(wp.as_ptr());

        let data: *mut window_copy_mode_data = (*wme).data.cast();
        (*data).dragtimer.del();

        if cmd_mouse_at(wp.as_ptr(), m, &raw mut x, &raw mut y, 0) != 0 {
            return;
        }
        x = window_copy_cursor_unoffset(wme, x, screen_size_x(&raw mut (*data).screen));
        let old_cx = (*data).cx;
        let old_cy = (*data).cy;

        window_copy_update_cursor(wme, x, y);
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_selection(wme, old_cy);
        }
        if old_cy != (*data).cy || old_cx == (*data).cx {
            if y == 0 {
                (*data).dragtimer.add(Some(&tv));
                window_copy_cursor_up(wme, 1);
            } else if y == screen_size_y(&(*data).screen) - 1 {
                (*data).dragtimer.add(Some(&tv));
                window_copy_cursor_down(wme, 1);
            }
        }
    }
}

pub unsafe fn window_copy_drag_release(c: *mut client, m: *mut mouse_event) {
    unsafe {
        if c.is_null() {
            return;
        }

        let Some(wp) = cmd_mouse_pane(m, null_mut(), null_mut()) else {
            return;
        };
        // The first mode is the copy mode or the view mode.
        if window_pane_mode(wp.as_ptr()) == WINDOW_PANE_NO_MODE {
            return;
        }
        let wme = window_pane_mode_first(wp.as_ptr());

        let data: *mut window_copy_mode_data = (*wme).data.cast();
        if window_copy_line_numbers_active(wme) {
            window_copy_drag_update(c, m);
        }
        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
        (*data).dragtimer.del();
    }
}

pub unsafe fn window_copy_jump_to_mark(wme: *mut window_mode_entry) {
    unsafe {
        let data: *mut window_copy_mode_data = (*wme).data.cast();

        let tmx = (*data).cx;
        let tmy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).cx = (*data).mx;
        if (*data).my < screen_hsize((*data).backing) {
            (*data).cy = 0;
            (*data).oy = screen_hsize((*data).backing) - (*data).my;
        } else {
            (*data).cy = (*data).my - screen_hsize((*data).backing);
            (*data).oy = 0;
        }
        (*data).mx = tmx;
        (*data).my = tmy;
        (*data).showmark = 1;
        window_copy_update_selection(wme, 0, 0);
        window_copy_redraw_screen(wme);
    }
}

/// Scroll up if the cursor went off the visible screen.
pub unsafe fn window_copy_acquire_cursor_up(
    wme: *mut window_mode_entry,
    hsize: u32,
    oy: u32,
    oldy: u32,
    px: u32,
    py: u32,
) {
    unsafe {
        let yy = hsize - oy;
        let mut ny;
        let nd;
        let cy;
        if py < yy {
            ny = yy - py;
            cy = 0;
            nd = 1;
        } else {
            ny = 0;
            cy = py - yy;
            nd = oldy - cy + 1;
        }
        while ny > 0 {
            window_copy_cursor_up(wme, 1);
            ny -= 1;
        }
        window_copy_update_cursor(wme, px, cy);
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_lines(wme, cy, nd);
        }
    }
}

/// Scroll down if the cursor went off the visible screen.
unsafe fn window_copy_acquire_cursor_down(
    wme: *mut window_mode_entry,
    hsize: u32,
    sy: u32,
    oy: u32,
    mut oldy: u32,
    px: u32,
    py: u32,
    no_reset: i32,
) {
    unsafe {
        let cy = oy + py - hsize;
        let yy = sy - 1;
        let mut ny;
        let nd;
        if cy > yy {
            ny = cy - yy;
            oldy = yy;
            nd = 1;
        } else {
            ny = 0;
            nd = cy - oldy + 1;
        }
        while ny > 0 {
            window_copy_cursor_down(wme, 1);
            ny -= 1;
        }
        if cy > yy {
            window_copy_update_cursor(wme, px, yy);
        } else {
            window_copy_update_cursor(wme, px, cy);
        }
        if window_copy_update_selection(wme, 1, no_reset) != 0 {
            window_copy_redraw_lines(wme, oldy, nd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_readonly_commands_are_in_the_table() {
        for name in WINDOW_COPY_CMD_NOT_READONLY {
            assert!(
                WINDOW_COPY_CMD_TABLE.iter().any(|e| e.command == name),
                "{name}"
            );
        }
    }

    /// A grid of `sx` columns with one row for each text (the cells that the text does not fill
    /// are empty).
    fn text_grid(sx: u32, rows: &[&[u8]]) -> Box<grid> {
        let mut gd = grid_create(sx, rows.len() as u32, 0);
        for (y, row) in rows.iter().enumerate() {
            grid_set_cells(&mut gd, 0, y as u32, &GRID_DEFAULT_CELL, row);
        }
        gd
    }

    /// The case of a letter counts, unless `cis` is set; a tab of the string matches a tab cell.
    #[test]
    fn search_compare_follows_the_case_and_the_tab_rules() {
        let mut gd = text_grid(4, &[b"aBc "]);
        let sgd = text_grid(1, &[b"b"]);
        assert!(!window_copy_search_compare(&gd, 1, 0, &sgd, 0, false));
        assert!(window_copy_search_compare(&gd, 1, 0, &sgd, 0, true));
        assert!(!window_copy_search_compare(&gd, 0, 0, &sgd, 0, true));
        let sgd = text_grid(1, &[b"\t"]);
        assert!(!window_copy_search_compare(&gd, 0, 0, &sgd, 0, false));
        let mut tab = GRID_DEFAULT_CELL;
        tab.flags = grid_flag::TAB;
        grid_set_cell(&mut gd, 0, 0, &tab);
        assert!(window_copy_search_compare(&gd, 0, 0, &sgd, 0, false));
    }

    /// The search from the left finds the first match in a range of positions, the search from
    /// the right the last one; a match goes on in the next line only if the line wraps.
    #[test]
    fn search_lr_and_rl_find_the_ends_of_a_range() {
        let gd = text_grid(8, &[b"abcabc  "]);
        let sgd = text_grid(2, &[b"bc"]);
        assert_eq!(window_copy_search_lr(&gd, &sgd, 0, 0, 8, false), Some(1));
        assert_eq!(window_copy_search_lr(&gd, &sgd, 0, 2, 8, false), Some(4));
        assert_eq!(window_copy_search_lr(&gd, &sgd, 0, 5, 8, false), None);
        assert_eq!(window_copy_search_rl(&gd, &sgd, 0, 0, 8, false), Some(4));
        assert_eq!(window_copy_search_rl(&gd, &sgd, 0, 0, 4, false), Some(1));
        assert_eq!(window_copy_search_rl(&gd, &sgd, 0, 5, 8, false), None);

        let mut gd = text_grid(4, &[b"xxab", b"cdxx"]);
        let sgd = text_grid(4, &[b"abcd"]);
        assert_eq!(window_copy_search_lr(&gd, &sgd, 0, 0, 4, false), None);
        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        assert_eq!(window_copy_search_lr(&gd, &sgd, 0, 0, 4, false), Some(2));
        assert_eq!(window_copy_search_rl(&gd, &sgd, 0, 0, 4, false), Some(2));
    }

    /// A move goes over the ends of the lines, and over the ends of the grid only with `wrapflag`.
    #[test]
    fn moves_go_over_lines_and_wrap_at_the_ends_of_the_grid() {
        let gd = text_grid(3, &[b"abc", b"def"]);
        let (mut x, mut y) = (0, 0);
        window_copy_move_left(&gd, &mut x, &mut y, false);
        assert_eq!((x, y), (0, 0));
        window_copy_move_left(&gd, &mut x, &mut y, true);
        assert_eq!((x, y), (2, 1));
        (x, y) = (0, 1);
        window_copy_move_left(&gd, &mut x, &mut y, false);
        assert_eq!((x, y), (2, 0));
        window_copy_move_right(&gd, &mut x, &mut y, false);
        assert_eq!((x, y), (0, 1));
        (x, y) = (2, 1);
        window_copy_move_right(&gd, &mut x, &mut y, false);
        assert_eq!((x, y), (2, 1));
        window_copy_move_right(&gd, &mut x, &mut y, true);
        assert_eq!((x, y), (0, 0));
    }

    #[test]
    fn a_text_is_lower_case_if_it_has_no_upper_case_letter() {
        assert!(window_copy_is_lowercase(b"abc 12 \xc3\x84"));
        assert!(window_copy_is_lowercase(b""));
        assert!(!window_copy_is_lowercase(b"abC"));
    }
}
