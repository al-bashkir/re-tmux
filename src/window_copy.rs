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

//! The copy mode and the view mode. The data of a mode is in the table of the modes and is used by
//! the mode ID, in scopes of the table. The parse into the backing screen takes the screen out of
//! the data and puts it back, and `window_copy_with` does the same with the grid of the backing
//! screen.
#![forbid(unsafe_code)]

use std::rc::Rc;

use crate::options_::*;
use crate::*;

pub static WINDOW_COPY_MODE: window_mode = window_mode {
    name: "copy-mode",
    flags: 0,
    default_format: None,
    ops: ModeOps {
        init: window_copy_mode_init,
        free: window_copy_mode_free,
        resize: window_copy_mode_resize,
        style_changed: Some(window_copy_mode_style_changed),
        key_table: Some(window_copy_mode_key_table),
        command: Some(window_copy_mode_command),
        formats: Some(window_copy_mode_formats),
        get_screen: Some(window_copy_mode_get_screen),
        with_screen: window_copy_mode_with_screen,
        update: None,
        key: None,
    },
};

pub static WINDOW_VIEW_MODE: window_mode = window_mode {
    name: "view-mode",
    flags: 0,
    default_format: None,
    ops: ModeOps {
        init: window_copy_view_mode_init,
        free: window_copy_mode_free,
        resize: window_copy_mode_resize,
        style_changed: Some(window_copy_mode_style_changed),
        key_table: Some(window_copy_mode_key_table),
        command: Some(window_copy_mode_command),
        formats: Some(window_copy_mode_formats),
        get_screen: Some(window_copy_mode_get_screen),
        with_screen: window_copy_mode_with_screen,
        update: None,
        key: None,
    },
};

/// Is the entry of a copy mode or a view mode in the table, live or closed (the functions of the
/// mode run while it is)?
fn window_copy_entry_exists(id: ModeId) -> bool {
    with_state(|st| st.modes.contains_any(id))
}

/// Take the input parser out of the view mode `id` for a parse (see `input_take`). None if the
/// mode is not a view mode that has a parser.
pub fn window_copy_input_take(id: ModeId) -> Option<Box<input_ctx>> {
    window_copy_with_data(id, |data| data.ictx.take()).flatten()
}

/// Give the parser back to the view mode `id` after a parse. The parser comes back if the mode
/// cannot take it (the mode is gone, or has a parser).
pub fn window_copy_input_put(id: ModeId, ictx: Box<input_ctx>) -> Option<Box<input_ctx>> {
    let mut ictx = Some(ictx);
    window_copy_with_data(id, |data| {
        if data.ictx.is_none() {
            data.ictx = ictx.take();
        }
    });
    ictx
}

/// Run `f` on the data of the copy mode or view mode `id` and on the grid of its backing screen. It
/// gives none if the mode has no data or no grid yet, or is gone.
///
/// `f` runs in a scope of the table of the modes (see `Table::with_mut_any`): it must call no other
/// server code (no pane write, no redraw, no format, no other table). Copy out what it needs, leave
/// the scope, and then call on. The grid is out of the backing screen while `f` runs, so the data
/// and the grid are two separate borrows: `f` must not read the backing screen of the data (it
/// reads the grid that it gets), or it panics, as for a screen with no grid. The grid goes back to
/// the screen when `f` ends, unless `f` put a new one there.
fn window_copy_with<R>(
    id: ModeId,
    f: impl FnOnce(&mut window_copy_mode_data, &grid) -> R,
) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(id, |wme| {
            let ModeData::Copy(data) = &mut wme.mode_data else {
                return None;
            };
            let gd = data.backing.grid.take()?;
            let result = f(data, &gd);
            data.backing.grid.get_or_insert(gd);
            Some(result)
        })
    })
    .flatten()
}

/// Run `f` on the data of the copy mode or view mode `id`. It gives none if the mode has no data,
/// or is gone. `f` runs in a scope of the table of the modes: it must call no other server code.
fn window_copy_with_data<R>(
    id: ModeId,
    f: impl FnOnce(&mut window_copy_mode_data) -> R,
) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(id, |wme| match &mut wme.mode_data {
            ModeData::Copy(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// The screen of a mode that a write context goes to.
#[derive(Copy, Clone, PartialEq, Eq)]
enum ModeCtx {
    /// The screen that the pane shows while the mode is the first one. The context has no pane: a
    /// write goes to the screen only.
    Screen,
    /// The backing screen (the lines of the mode): a write goes to the screen only.
    Backing,
}

/// Start a write context for a screen of the copy mode or view mode `id`. It gives none if the
/// mode has no data. The caller stops the context before it returns, and starts no other context
/// for the screen while this one is live (but for the parse of `window_copy_parse_backing`, which
/// takes the backing screen out of its box while it writes, and does not move the box).
fn window_copy_start_ctx(id: ModeId, to: ModeCtx) -> Option<screen_write_ctx<'static>> {
    // The screens of the data are in boxes that stay at their place until the mode is freed, and
    // each has a grid (the mode makes them with `screen_new`). The callers write and stop at once,
    // and the mode is not freed meanwhile.
    let screen = with_state(|st| {
        st.modes.with_mut_any(id, |wme| match &mut wme.mode_data {
            ModeData::Copy(data) => Some(ModeScreen::new(match to {
                ModeCtx::Backing => &mut data.backing,
                ModeCtx::Screen => &mut data.screen,
            })),
            _ => None,
        })
    })
    .flatten()?;
    Some(screen_write_start_mode(screen))
}

/// Run `f` on the base screen of the source pane of the copy mode or view mode `id`, and on whether
/// the source is the pane of the mode itself. It gives none if the mode is gone. `f` writes no pane
/// (it reads the lines of the pane, and changes the data of the mode), and it runs no server code
/// that frees a pane. It runs in a scope of the table of the panes, and then in a scope of the table
/// of the modes (the data of the mode): the two tables are not the same.
fn window_copy_with_source<R>(id: ModeId, f: impl FnOnce(&screen, bool) -> R) -> Option<R> {
    let (swp, own_pane) = with_state(|st| {
        st.modes
            .with_any(id, |wme| (wme.swp, !wme.shows_other_pane()))
    })?;
    let swp = swp?;
    with_state(|st| st.panes.with_any(swp, |p| f(&p.base, own_pane)))
}

/// The pane of the mode.
fn window_copy_pane_id(id: ModeId) -> Option<PaneId> {
    with_state(|st| st.modes.with_any(id, |wme| wme.pane))
}

/// Read the options of the window of the pane of the mode. It gives none if the mode, its pane or
/// its window is gone.
fn window_copy_window_options<R>(id: ModeId, f: impl FnOnce(&options) -> R) -> Option<R> {
    let w = pane_window_id(window_copy_pane_id(id)?)?;
    options_read(&[OptionsOwner::Window(w)], |sets| {
        sets.first().map(|oo| f(oo))
    })?
}

/// The value of the option mode-keys of the window of the mode.
fn window_copy_mode_keys(id: ModeId) -> Option<modekey> {
    window_copy_window_options(id, |oo| {
        modekey::try_from(oo.number("mode-keys") as i32).ok()
    })
    .flatten()
}

/// Is the option mode-keys of the window of the mode vi? (The cursor cannot move into the extra
/// cell after the text with vi.)
fn window_copy_vi(id: ModeId) -> bool {
    window_copy_mode_keys(id) == Some(modekey::MODEKEY_VI)
}

/// Is the option mode-keys of the window of the mode emacs?
fn window_copy_emacs(id: ModeId) -> bool {
    window_copy_mode_keys(id) == Some(modekey::MODEKEY_EMACS)
}

/// The key table of the mode: the table of vi keys with the option mode-keys vi.
fn window_copy_mode_key_table(id: ModeId) -> &'static CStr {
    if window_copy_vi(id) {
        c"copy-mode-vi"
    } else {
        c"copy-mode"
    }
}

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

/// What a copy mode command works on. Only `window_copy_command` makes one (the fields are
/// private), and it lives for the one command that runs: the arguments and the mouse event are
/// valid for all that time, and the mode, the pane, the client, the session and the winlink are
/// given by their IDs. A command does not remove the mode (it gives `WINDOW_COPY_CMD_CANCEL` and
/// the caller does).
pub struct window_copy_cmd_state<'a> {
    /// The mode that the command works on.
    id: ModeId,
    /// The pane of the mode.
    pane: PaneId,
    /// How many times the command runs (the prefix of the key, 1 if it has none).
    prefix: u32,
    /// The arguments of the command as it was typed.
    args: &'a args,
    /// The arguments of the copy mode command, parsed with the arguments of its table entry.
    wargs: &'a args,
    /// The mouse event of the key, if the command comes from the mouse.
    m: Option<&'a mouse_event>,

    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
}

impl window_copy_cmd_state<'_> {
    /// Is the mouse of the client of the command dragging?
    fn dragging(&self) -> bool {
        self.c
            .and_then(|c| with_state(|st| st.clients.with_any(c, |c| c.tty.mouse_drag_flag != 0)))
            .unwrap_or(false)
    }

    /// Move the cursor as many times as the prefix of the command says.
    fn move_cursor(&self, mv: CursorMove) {
        for _ in 0..self.prefix {
            window_copy_cursor_move(self.id, mv, 0);
        }
    }

    /// The value of the option word-separators of the session of the command (the value of the
    /// global session options where the command has no session).
    fn word_separators(&self) -> Vec<u8> {
        let read = |owner| {
            options_read(&[owner], |sets| {
                sets.first().map(|oo| oo.string("word-separators"))
            })
            .flatten()
        };
        self.s
            .and_then(|s| read(OptionsOwner::Session(s)))
            .or_else(|| read(OptionsOwner::GlobalSession))
            .unwrap_or_default()
    }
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
// In either case, the full content of the copy-mode grid is held by the
// "backing" field, and is copied into "screen" as needed (that is, when
// scrolling occurs). The backing screen is a copy of the screen of the pane
// (not the screen of the pane itself), or a screen that a list of output-lines
// from a command is written to. The data owns it, and it is freed when the mode
// ends.
pub struct window_copy_mode_data {
    screen: screen,

    /// The screen with the lines of the mode. It stays at one place (the box) until the mode
    /// takes a new copy of the pane. `window_copy_mode_get_screen` runs a function of a reader
    /// on it.
    backing: Box<screen>,
    backing_written: i32, // backing display started
    ictx: Option<Box<input_ctx>>,

    /// Snapshot of the counters of the grid that the backing screen was copied from.
    sync_added: u32,
    sync_collected: u32,
    sync_generation: u32,
    sync_resize_generation: u32,

    viewmode: i32, // view mode entered

    /// The first column of the backing grid that is shown, and the width of the line numbers left
    /// of it. With line numbers the view moves sideways to keep the cursor visible.
    ox: u32,
    oy: u32, // number of lines scrolled up
    line_width: u32,

    selx: u32, // beginning of selection
    sely: u32,

    endselx: u32, // end of selection
    endsely: u32,

    cursordrag: cursordrag,

    modekeys: modekey,
    lineflag: line_sel,  // line selection mode
    rectflag: bool,      // in rectangle copy mode?
    keepflag: bool,      // keep the column on vertical movement?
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
    /// The number of the match that the last search went to (from 1), or -1.
    searchindex: i32,
    /// The position (line * width + column) of each match of the whole grid, in order. None
    /// makes the next search read the whole grid again.
    searchpos: Option<Vec<u32>>,
    searchmore: i32,
    searchall: i32,
    searchx: i32,
    searchy: i32,
    searcho: i32,
    searchgen: u8,

    /// The line of the history that the images were last drawn from the top of. None before the
    /// first draw and after the view moved sideways.
    #[cfg(feature = "images")]
    image_base: Option<u32>,
    /// Do the lines of this draw damage their images?
    #[cfg(feature = "images")]
    image_refresh: bool,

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
    /// The data of a mode with a screen of the size of the pane: the cursor is at the top left,
    /// there is no selection and no search.
    fn new(screen: screen, modekeys: modekey) -> Self {
        window_copy_mode_data {
            screen,
            backing: Box::default(),
            backing_written: 0,
            ictx: None,
            sync_added: 0,
            sync_collected: 0,
            sync_generation: 0,
            sync_resize_generation: 0,
            viewmode: 0,
            ox: 0,
            oy: 0,
            line_width: 0,
            selx: 0,
            sely: 0,
            endselx: 0,
            endsely: 0,
            cursordrag: cursordrag::CURSORDRAG_NONE,
            modekeys,
            lineflag: line_sel::LINE_SEL_NONE,
            rectflag: false,
            keepflag: false,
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
            searchtype: window_copy::WINDOW_COPY_OFF,
            searchdirection: 0,
            searchregex: 0,
            searchstr: None,
            searchmark: None,
            searchcount: -1,
            searchindex: -1,
            searchpos: None,
            searchmore: 0,
            searchall: 1,
            searchx: -1,
            searchy: -1,
            searcho: -1,
            searchgen: 0,
            #[cfg(feature = "images")]
            image_base: None,
            #[cfg(feature = "images")]
            image_refresh: false,
            timeout: 0,
            jumptype: window_copy::WINDOW_COPY_OFF,
            jumpchar: None,
            dragtimer: Timer::new(),
            refresh_timer: Timer::new(),
            refresh_active: false,
        }
    }

    /// Add the keys of the mode that its data gives to a format tree (the line numbers are
    /// `absolute` and `numbers` active, as the options say).
    fn add_formats(&mut self, ft: &mut format_tree, absolute: bool, numbers: bool) {
        let hsize = self.backing.hsize();

        let t = grid_line_time(grid_get_line(self.backing.grid_mut(), hsize - self.oy));
        format_add!(ft, "top_line_time", "{}", t as u64);

        format_add!(ft, "scroll_position", "{}", self.oy);
        let (position, limit) = if absolute {
            (hsize - self.oy + 1, hsize + self.backing.size_y())
        } else {
            (self.oy, hsize)
        };
        format_add!(ft, "copy_position", "{}", position);
        format_add!(ft, "copy_position_limit", "{}", limit);
        format_add!(ft, "copy_line_numbers", "{}", numbers as i32);
        format_add!(ft, "refresh_active", "{}", self.refresh_active as i32);
        format_add!(ft, "rectangle_toggle", "{}", self.rectflag as i32);

        format_add!(ft, "copy_cursor_x", "{}", self.cx);
        format_add!(ft, "copy_cursor_y", "{}", self.cy);

        if self.screen.sel.is_some() {
            format_add!(ft, "selection_start_x", "{}", self.selx,);
            format_add!(ft, "selection_start_y", "{}", self.sely,);
            format_add!(ft, "selection_end_x", "{}", self.endselx,);
            format_add!(ft, "selection_end_y", "{}", self.endsely,);

            if self.cursordrag != cursordrag::CURSORDRAG_NONE {
                format_add!(ft, "selection_active", "1");
            } else {
                format_add!(ft, "selection_active", "0");
            }
            if self.modekeys == modekey::MODEKEY_VI
                || self.endselx != self.selx
                || self.endsely != self.sely
            {
                format_add!(ft, "selection_present", "1");
            } else {
                format_add!(ft, "selection_present", "0");
            }
        } else {
            format_add!(ft, "selection_active", "0");
            format_add!(ft, "selection_present", "0");
        }

        match self.selflag {
            selflag::SEL_CHAR => format_add!(ft, "selection_mode", "char"),
            selflag::SEL_WORD => format_add!(ft, "selection_mode", "word"),
            selflag::SEL_LINE => format_add!(ft, "selection_mode", "line"),
        }

        format_add!(ft, "search_present", "{}", self.searchmark.is_some() as i32,);
        format_add!(ft, "search_timed_out", "{}", self.timeout);
        if self.searchcount != -1 {
            format_add!(ft, "search_count_present", "1");
            format_add!(ft, "search_count", "{}", self.searchcount,);
            format_add!(ft, "search_count_partial", "{}", self.searchmore,);
            if self.searchindex != -1 {
                format_add!(ft, "search_count_current", "{}", self.searchindex,);
            }
        }
    }

    /// Keep a copy of the bytes up to the first NUL byte as the search string.
    fn set_searchstr_bytes(&mut self, s: &[u8]) {
        let end = s.iter().position(|&b| b == b'\0').unwrap_or(s.len());
        self.searchstr = CString::new(&s[..end]).ok();
    }

    /// The word separators as bytes (none if there are none).
    fn separators_bytes(&self) -> &[u8] {
        self.separators.as_deref().map_or(b"", CStr::to_bytes)
    }

    /// Keep a copy of the bytes as the word separators (the value of an option has no NUL byte).
    fn set_separators_bytes(&mut self, s: &[u8]) {
        self.separators = CString::new(s).ok();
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

    /// The line of the backing grid where the cursor is.
    fn cursor_line(&self, gd: &grid) -> u32 {
        (gd.hsize + self.cy).wrapping_sub(self.oy)
    }

    /// Where a move takes the cursor: a position of the backing grid (the line counts from the
    /// top of the history). There is no position if a jump finds no character. `vi` is true with
    /// mode-keys vi.
    fn cursor_target(&self, gd: &grid, vi: bool, mv: CursorMove) -> Option<(u32, u32)> {
        let rect = self.screen.sel.is_some() && self.rectflag;
        let mut px = self.cx;
        match mv {
            CursorMove::Jump => px += 1,
            CursorMove::JumpTo => px += 2,
            _ => (),
        }
        let jc = self.jumpchar_first();
        let mut gr = grid_reader::new(gd, px, self.cursor_line(gd));
        match mv {
            CursorMove::StartOfLine => gr.cursor_start_of_line(1),
            CursorMove::BackToIndentation => gr.cursor_back_to_indentation(),
            CursorMove::EndOfLine => gr.cursor_end_of_line(1, rect as i32),
            CursorMove::Left => gr.cursor_left(1),
            CursorMove::Right => gr.cursor_right(1, rect as i32, !vi as i32),
            CursorMove::Jump => {
                if !gr.cursor_jump(&jc) {
                    return None;
                }
            }
            CursorMove::JumpBack => {
                gr.cursor_left(0);
                if !gr.cursor_jump_back(&jc) {
                    return None;
                }
            }
            CursorMove::JumpTo => {
                if !gr.cursor_jump(&jc) {
                    return None;
                }
                gr.cursor_left(1);
            }
            CursorMove::JumpToBack => {
                gr.cursor_left(0);
                gr.cursor_left(0);
                if !gr.cursor_jump_back(&jc) {
                    return None;
                }
                gr.cursor_right(1, 0, !vi as i32);
            }
            CursorMove::NextWord(separators) => gr.cursor_next_word(separators),
            CursorMove::NextWordEnd(separators) => {
                if vi {
                    if !gr.in_set(WHITESPACE) {
                        gr.cursor_right(1, 0, 0);
                    }
                    gr.cursor_next_word_end(separators);
                    gr.cursor_left(1);
                } else {
                    gr.cursor_next_word_end(separators);
                }
            }
            CursorMove::PreviousWord {
                separators,
                already,
            } => {
                gr.cursor_previous_word(separators, already as i32, !vi);
            }
            CursorMove::PreviousWordStart(separators) => {
                gr.cursor_previous_word(separators, 0, true);
            }
        }
        let (mut px, py) = gr.get_cursor();
        if matches!(mv, CursorMove::EndOfLine) && !rect {
            px = window_copy_line_limit(gd, py, !vi);
        }
        Some((px, py))
    }

    /// Make the other end of the selection the end that the cursor moves, and put the cursor on
    /// it (the view scrolls if the end is outside it). It gives false, and changes nothing, if
    /// there is no selection.
    fn other_end(&mut self, gd: &grid, vi: bool) -> bool {
        if self.screen.sel.is_none() && self.lineflag == line_sel::LINE_SEL_NONE {
            return false;
        }

        if self.lineflag == line_sel::LINE_SEL_LEFT_RIGHT {
            self.lineflag = line_sel::LINE_SEL_RIGHT_LEFT;
        } else if self.lineflag == line_sel::LINE_SEL_RIGHT_LEFT {
            self.lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        }

        match self.cursordrag {
            cursordrag::CURSORDRAG_NONE | cursordrag::CURSORDRAG_SEL => {
                self.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
            }
            cursordrag::CURSORDRAG_ENDSEL => self.cursordrag = cursordrag::CURSORDRAG_SEL,
        }

        let (mut selx, mut sely) = (self.endselx, self.endsely);
        if self.cursordrag == cursordrag::CURSORDRAG_SEL {
            (selx, sely) = (self.selx, self.sely);
        }

        let sy = self.screen.grid().sy;
        let cy = self.cy;
        let yy = self.cursor_line(gd);

        self.cx = selx;

        let hsize = gd.hsize;
        if sely < hsize.wrapping_sub(self.oy) {
            // above
            self.oy = hsize.wrapping_sub(sely);
            self.cy = 0;
        } else if sely > hsize.wrapping_sub(self.oy).wrapping_add(sy) {
            // below
            self.oy = hsize.wrapping_sub(sely).wrapping_add(sy).wrapping_sub(1);
            self.cy = sy.wrapping_sub(1);
        } else {
            self.cy = cy.wrapping_add(sely).wrapping_sub(yy);
        }
        let yy = self.cursor_line(gd);
        let limit = window_copy_line_limit(gd, yy, self.rectflag || !vi);
        if !self.keepflag && self.cx > limit {
            self.cx = limit;
        }
        true
    }

    /// The line where the cursor goes with previous-paragraph: it skips the blank lines above the
    /// cursor, then the lines that are not blank.
    fn previous_paragraph_line(&self, gd: &grid) -> u32 {
        let mut oy = self.cursor_line(gd);

        while oy > 0 && grid_line_length(gd, oy) == 0 {
            oy -= 1;
        }
        while oy > 0 && grid_line_length(gd, oy) > 0 {
            oy -= 1;
        }
        oy
    }

    /// The position where the cursor goes with next-paragraph.
    fn next_paragraph_pos(&self, gd: &grid) -> (u32, u32) {
        let mut oy = self.cursor_line(gd);
        let maxy = (gd.hsize + self.screen.grid().sy).wrapping_sub(1);

        while oy < maxy && grid_line_length(gd, oy) == 0 {
            oy += 1;
        }
        while oy < maxy && grid_line_length(gd, oy) > 0 {
            oy += 1;
        }
        (grid_line_length(gd, oy), oy)
    }

    /// The next line of the history that starts a prompt, or the output of a command (with
    /// `start_output`), going up (`direction` 0) or down from the cursor. None if there is none.
    fn cursor_prompt(&self, gd: &grid, direction: i32, start_output: bool) -> Option<u32> {
        let mut line = (gd.hsize - self.oy) + self.cy;

        let line_flag = if start_output {
            grid_line_flag::START_OUTPUT
        } else {
            grid_line_flag::START_PROMPT
        };

        let (add, end_line) = if direction == 0 {
            // up
            (-1, 0)
        } else {
            // down
            (1, gd.hsize + gd.sy - 1)
        };

        loop {
            if line == end_line {
                return None;
            }
            line = line.wrapping_add_signed(add);

            if grid_peek_line(gd, line).is_some_and(|gl| gl.flags.intersects(line_flag)) {
                return Some(line);
            }
        }
    }

    /// Is there a selection (or a selection of lines)?
    fn selection_active(&self) -> bool {
        self.screen.sel.is_some() || self.lineflag != line_sel::LINE_SEL_NONE
    }

    /// Start a selection at the cursor: the end that the cursor moves is the end of the selection.
    fn start_selection(&mut self, gd: &grid) {
        self.selx = self.cx;
        self.sely = self.cursor_line(gd);

        self.endselx = self.selx;
        self.endsely = self.sely;

        self.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
    }

    /// Where an end of the selection (a position of the backing grid) is on the screen of the
    /// mode: whether it is above, on or below the screen, and its column and line. An end that is
    /// not on the screen goes to the edge of the screen (to the column 0 or the last one, unless
    /// the selection is a rectangle).
    fn adjust_selection(&self, gd: &grid, selx: u32, sely: u32) -> (window_copy_rel_pos, u32, u32) {
        let (sx, sy) = (self.screen.grid().sx, self.screen.grid().sy);

        let ty = gd.hsize - self.oy;
        if sely < ty {
            let x = if self.rectflag { selx } else { 0 };
            (window_copy_rel_pos::WINDOW_COPY_REL_POS_ABOVE, x, 0)
        } else if sely > ty + sy - 1 {
            let x = if self.rectflag { selx } else { sx - 1 };
            (window_copy_rel_pos::WINDOW_COPY_REL_POS_BELOW, x, sy - 1)
        } else {
            (
                window_copy_rel_pos::WINDOW_COPY_REL_POS_ON_SCREEN,
                selx,
                sely - ty,
            )
        }
    }

    /// Move the end of the selection that the cursor drags to the cursor. A selection by words or
    /// lines goes to the edge of the word or the line (`no_reset` keeps the other end).
    /// `begin` says that the cursor drags the start of the selection. `vi` is true with mode-keys
    /// vi.
    fn synchronize_cursor_end(&mut self, gd: &grid, vi: bool, mut begin: bool, no_reset: bool) {
        let mut xx = self.cx;
        let mut yy = self.cursor_line(gd);
        match self.selflag {
            selflag::SEL_WORD => {
                if !no_reset {
                    begin = false;
                    if self.dy > yy || (self.dy == yy && self.dx > xx) {
                        // Right to left selection.
                        let to = CursorMove::PreviousWordStart(self.separators_bytes());
                        if let Some(at) = self.cursor_target(gd, vi, to) {
                            (xx, yy) = at;
                        }
                        begin = true;

                        // Reset the end.
                        self.endselx = self.endselrx;
                        self.endsely = self.endselry;
                    } else {
                        // Left to right selection.
                        if xx >= grid_line_length(gd, yy)
                            || grid_in_set(gd, xx + 1, yy, WHITESPACE) == 0
                        {
                            let to = CursorMove::NextWordEnd(self.separators_bytes());
                            if let Some(at) = self.cursor_target(gd, vi, to) {
                                (xx, yy) = at;
                            }
                        }

                        // Reset the start.
                        self.selx = self.selrx;
                        self.sely = self.selry;
                    }
                }
            }
            selflag::SEL_LINE => {
                if !no_reset {
                    begin = false;
                    if self.dy > yy {
                        // Right to left selection.
                        xx = 0;
                        begin = true;

                        // Reset the end.
                        self.endselx = self.endselrx;
                        self.endsely = self.endselry;
                    } else {
                        // Left to right selection.
                        if yy < self.endselry {
                            yy = self.endselry;
                        }
                        xx = grid_line_length(gd, yy);

                        // Reset the start.
                        self.selx = self.selrx;
                        self.sely = self.selry;
                    }
                }
            }
            selflag::SEL_CHAR => (),
        }
        if begin {
            self.selx = xx;
            self.sely = yy;
        } else {
            self.endselx = xx;
            self.endsely = yy;
        }
    }

    /// Move the end of the selection that the cursor drags to the cursor (nothing moves if the
    /// cursor drags no end).
    fn synchronize_cursor(&mut self, gd: &grid, vi: bool, no_reset: bool) {
        match self.cursordrag {
            cursordrag::CURSORDRAG_ENDSEL => self.synchronize_cursor_end(gd, vi, false, no_reset),
            cursordrag::CURSORDRAG_SEL => self.synchronize_cursor_end(gd, vi, true, no_reset),
            cursordrag::CURSORDRAG_NONE => (),
        }
    }

    /// Whether the position x,y on the screen is in the selection, and which end of the selection
    /// is the nearer: (inside, `on_start`, `on_end`).
    fn mouse_in_selection(&self, gd: &grid, x: u32, y: u32) -> (bool, bool, bool) {
        let (sx, sy) = (self.screen.grid().sx, self.screen.grid().sy);

        if self.screen.sel.is_none() {
            return (false, false, false);
        }

        let screeny = gd.hsize.wrapping_sub(self.oy);
        let mx = window_copy_unoffset(self.line_width, self.ox, x);
        // The line numbers are not part of the text.
        let text = x >= self.line_width;

        let sely = self.sely.wrapping_sub(screeny);
        if self.sely >= screeny && sely < sy && text && mx == self.selx && y == sely {
            return (true, true, false);
        }

        let endsely = self.endsely.wrapping_sub(screeny);
        if self.endsely >= screeny && endsely < sy && text && mx == self.endselx && y == endsely {
            return (true, false, true);
        }

        let cursorx = window_copy_offset(self.line_width, self.ox, self.cx, sx);
        let cursory = self.cy;
        if (x != cursorx || y != cursory) && !screen_check_selection(&self.screen, x, y) {
            return (false, false, false);
        }

        let my = screeny.wrapping_add(y);
        let mpos = i64::from(my) * (i64::from(sx) + 1) + i64::from(mx);
        let spos = i64::from(self.sely) * (i64::from(sx) + 1) + i64::from(self.selx);
        let epos = i64::from(self.endsely) * (i64::from(sx) + 1) + i64::from(self.endselx);
        let dstart = (mpos - spos).abs();
        let dend = (mpos - epos).abs();
        (true, dstart <= dend, dstart > dend)
    }

    /// Clear the selection. It gives the column where the cursor must go if it is past the end of
    /// its line now.
    fn clear_selection(&mut self, gd: &grid, vi: bool) -> Option<u32> {
        screen_clear_selection(&mut self.screen);

        self.cursordrag = cursordrag::CURSORDRAG_NONE;
        self.lineflag = line_sel::LINE_SEL_NONE;
        self.selflag = selflag::SEL_CHAR;

        let px = window_copy_line_limit(gd, self.cursor_line(gd), self.rectflag || !vi);
        (self.cx > px).then_some(px)
    }

    /// Set or clear the rectangle mode. It gives the column where the cursor must go if it is past
    /// the end of its line now.
    fn set_rectangle(&mut self, gd: &grid, vi: bool, rectflag: bool) -> Option<u32> {
        self.rectflag = rectflag;

        let px = window_copy_line_limit(gd, self.cursor_line(gd), self.rectflag || !vi);
        (self.cx > px).then_some(px)
    }

    /// The text of the selection, none if it has no text. `emacs` is true with mode-keys emacs:
    /// the selection then keeps the top left character and drops the bottom right one, in either
    /// direction of the copy (vi keeps both).
    fn selection_text(&self, gd: &grid, emacs: bool) -> Option<Vec<u8>> {
        let mut buf: Vec<u8> = Vec::new();

        // The selection extends from selx,sely to (adjusted) cx,cy on the base screen.

        // Find start and end.
        let mut xx = self.endselx;
        let yy = self.endsely;
        let (sx, sy, mut ex, ey) = if yy < self.sely || (yy == self.sely && xx < self.selx) {
            (xx, yy, self.selx, self.sely)
        } else {
            (self.selx, self.sely, xx, yy)
        };

        // Trim ex to end of line.
        let (ey_last, wrapped) = window_copy_copy_line_length(gd, ey);
        if ex > ey_last {
            ex = ey_last;
        }

        // Deal with rectangle-copy if necessary; four situations: start of first line (firstsx),
        // end of last line (lastex), start (restsx) and end (restex) of all other lines.
        xx = self.screen.grid().sx;

        let (lastex, restex, firstsx, restsx);
        if self.rectflag {
            // Need to ignore the column with the cursor in it, which for rectangular copy means
            // knowing which side the cursor is on.
            let selx = if self.cursordrag == cursordrag::CURSORDRAG_ENDSEL {
                self.selx
            } else {
                self.endselx
            };

            if selx < self.cx {
                // Selection start is on the left.
                if emacs {
                    lastex = self.cx;
                    restex = self.cx;
                } else {
                    lastex = self.cx + 1;
                    restex = self.cx + 1;
                }
                firstsx = selx;
                restsx = selx;
            } else {
                // Cursor is on the left.
                lastex = selx + 1;
                restex = selx + 1;
                firstsx = self.cx;
                restsx = self.cx;
            }
        } else {
            if emacs {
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
                gd,
                &mut buf,
                i,
                if i == sy { firstsx } else { restsx },
                if i == ey { lastex } else { restex },
            );
        }

        // Don't bother if no data.
        if buf.is_empty() {
            return None;
        }
        // Remove final \n (unless at end in vi mode).
        if (emacs || lastex <= ey_last) && (!wrapped || lastex != ey_last) {
            buf.pop();
        }
        Some(buf)
    }
}

/// Column on the screen of column `cx` of the text, when the line numbers are `width` wide (0:
/// there are none), the text starts at its column `ox` and the screen is `sx` wide.
fn window_copy_offset(width: u32, ox: u32, cx: u32, sx: u32) -> u32 {
    if width == 0 {
        return cx;
    }
    if cx < ox {
        return width;
    }
    (cx - ox).saturating_add(width).min(sx.saturating_sub(1))
}

/// Column of the text of column `vx` of the screen, as `window_copy_offset` (the other way).
fn window_copy_unoffset(width: u32, ox: u32, vx: u32) -> u32 {
    ox.saturating_add(vx.saturating_sub(width))
}

/// The column of the text that a view with line numbers starts at, for a cursor at the column
/// `cx`: what is to be seen ends before `right`. `ox` is the column that the view starts at now,
/// and `content` the number of columns for the text. The view keeps the right edge until the
/// cursor moves off the left, and moves at most `width` columns.
fn window_copy_pan(width: u32, ox: u32, cx: u32, right: u32, content: u32) -> u32 {
    let mut ox = ox.min(width);
    if cx < ox {
        ox = 0;
    }
    if right > ox.saturating_add(content) {
        ox = width.min(cx);
    }
    ox
}

/// A move of the cursor of copy mode over the cells of the backing grid.
#[derive(Copy, Clone)]
enum CursorMove<'a> {
    StartOfLine,
    BackToIndentation,
    EndOfLine,
    /// One cell left, and to the end of the line above at the start of a line.
    Left,
    /// One cell right (to the extra cell at the end of a line with a rectangle selection).
    Right,
    Jump,
    JumpBack,
    JumpTo,
    JumpToBack,
    NextWord(&'a [u8]),
    NextWordEnd(&'a [u8]),
    /// The start of the previous word; with `already` the cursor is in a word at its start.
    PreviousWord {
        separators: &'a [u8],
        already: bool,
    },
    /// The start of the previous word, stopping at the end of a line, as the selection of a word
    /// wants.
    PreviousWordStart(&'a [u8]),
}

impl CursorMove<'_> {
    /// Does the cursor go down (the view scrolls down if it leaves the screen)?
    fn goes_down(self) -> bool {
        matches!(
            self,
            CursorMove::EndOfLine
                | CursorMove::Right
                | CursorMove::Jump
                | CursorMove::JumpTo
                | CursorMove::NextWord(_)
                | CursorMove::NextWordEnd(_)
        )
    }
}

/// The timer of the scroll while the mouse drags at the border of the pane. A mode that is gone
/// does nothing.
extern "C-unwind" fn window_copy_scroll_timer(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let id = id_from_bits(arg);
    let tv = libc::timeval {
        tv_sec: 0,
        tv_usec: WINDOW_COPY_DRAG_REPEAT_TIME,
    };

    let Some((pane, cy, sy)) = window_copy_pane_id(id).and_then(|pane| {
        window_copy_with_data(id, |data| {
            data.dragtimer.del();
            (pane, data.cy, data.screen.size_y())
        })
    }) else {
        return;
    };

    if window_pane_mode_first_id(pane) != Some(id) {
        return;
    }

    if cy == 0 {
        window_copy_with_data(id, |data| data.dragtimer.add(Some(&tv)));
        window_copy_cursor_up(id, 1);
    } else if cy == sy - 1 {
        window_copy_with_data(id, |data| data.dragtimer.add(Some(&tv)));
        window_copy_cursor_down(id, 1);
    }
}

/// Copy a screen: the new screen has the lines of `src` (the history too, less the blank lines at
/// the end if `trim`) and is made to the size of `hint`. With `cursor`, it is set to the column and
/// the line of the cursor in the lines of the copy, after the copy has the new size (the value that
/// it has on the way in is not read).
pub fn window_copy_clone_screen(
    src: &screen,
    hint: &screen,
    mut cursor: Option<&mut (u32, u32)>,
    trim: bool,
) -> Box<screen> {
    let mut sy = src.hsize() + src.size_y();
    if trim {
        // Keep at least one line, as upstream master does.
        while sy > src.hsize() + 1 {
            let gl = grid_peek_line(src.grid(), sy - 1);
            if gl.is_none_or(|gl| gl.cellused != 0) {
                break;
            }
            sy -= 1;
        }
    }
    // log_debug( "%s: target screen is %ux%u, source %ux%u", __func__, screen_size_x(src), sy, screen_size_x(hint), screen_hsize(src) + screen_size_y(src),);
    let mut dst = Box::new(screen_new(src.size_x(), sy, src.hlimit()));

    // Ensure history is on for the backing grid so lines are not deleted
    // during resizing.
    dst.grid_mut().flags |= GRID_HISTORY;
    grid_duplicate_lines(dst.grid_mut(), 0, src.grid(), 0, sy);

    dst.grid_mut().sy = sy - src.hsize();
    dst.grid_mut().hsize = src.hsize();
    dst.grid_mut().hscrolled = src.grid().hscrolled;
    if src.cy > dst.grid().sy - 1 {
        dst.cx = 0;
        dst.cy = dst.grid().sy - 1;
    } else {
        dst.cx = src.cx;
        dst.cy = src.cy;
    }

    let mut wrapped = None;
    if let Some(pos) = cursor.as_deref_mut() {
        *pos = (dst.cx, dst.hsize() + dst.cy);
        if hint.size_x() != dst.size_x() {
            wrapped = Some(grid_wrap_position(dst.grid(), pos.0, pos.1));
        }
    }
    screen_resize_cursor(&mut dst, hint.size_x(), hint.size_y(), true, false, false);
    if let (Some(pos), Some((wx, wy))) = (cursor, wrapped) {
        *pos = grid_unwrap_position(dst.grid(), wx, wy);
    }

    dst
}

/// Snapshot the scroll counters of the source grid, so the next incremental sync can tell how
/// much history was added or collected since this point.
fn window_copy_sync_snapshot(data: &mut window_copy_mode_data, src: &grid) {
    data.sync_added = src.scroll_added;
    data.sync_collected = src.scroll_collected;
    data.sync_generation = src.scroll_generation;
    data.sync_resize_generation = src.resize_generation;
}

/// Reconcile the backing screen with the live pane grid in place, copying only the history that
/// scrolled in or was collected since the last snapshot rather than cloning the whole scrollback.
/// The result is identical to a fresh `window_copy_clone_screen`, so the caller repositions and
/// redraws the same way for both paths. Return false if the caller must fall back to a full clone
/// (different source pane, geometry or generation change, or counter deltas that do not add up).
///
/// `src` is the base screen of the pane that the mode copies, and `own_pane` says that this pane is
/// the pane of the mode.
fn window_copy_sync_backing(
    data: &mut window_copy_mode_data,
    src: &screen,
    own_pane: bool,
) -> bool {
    let sg = src.grid();
    let sy = sg.sy;
    let old_hsize = data.backing.hsize();
    let new_hsize = sg.hsize;

    // Only the live grid of the pane itself is tracked incrementally. A different source pane
    // (copy-mode -s) goes through clone_screen, which also trims trailing blank lines that
    // this path does not.
    if data.viewmode != 0 || !own_pane {
        return false;
    }

    // A resize can expose history for editing.
    let dg = data.backing.grid();
    if sg.sx != dg.sx
        || sg.sy != dg.sy
        || sg.scroll_generation != data.sync_generation
        || sg.resize_generation != data.sync_resize_generation
    {
        return false;
    }

    let added = sg.scroll_added.wrapping_sub(data.sync_added);
    let collected = sg.scroll_collected.wrapping_sub(data.sync_collected);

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

    let dg = data.backing.grid_mut();

    // Clearing the top row can unwrap the last history row.
    if kept != 0
        && grid_peek_line(sg, kept - 1)
            .is_some_and(|gl| !gl.flags.intersects(grid_line_flag::WRAPPED))
    {
        grid_get_line(dg, old_hsize - 1).flags &= !grid_line_flag::WRAPPED;
    }

    if added == 0 && collected == 0 {
        let (dhsize, shsize) = (dg.hsize, sg.hsize);
        grid_duplicate_lines(dg, dhsize, sg, shsize, sy);
    } else {
        // Drop the oldest lines, and make room for the new history. The hsize is set before
        // copying so grid_duplicate_lines does not clamp the count to the old, smaller grid
        // size.
        grid_sync_history(dg, collected, new_hsize);

        // Copy the newly scrolled history, then refresh the viewport.
        if added > 0 {
            grid_duplicate_lines(dg, kept, sg, kept, added);
        }
        grid_duplicate_lines(dg, new_hsize, sg, new_hsize, sy);
    }

    dg.hscrolled = sg.hscrolled;

    // Match clone_screen's backing cursor placement.
    let dsy = dg.sy;
    if src.cy > dsy.wrapping_sub(1) {
        data.backing.cx = 0;
        data.backing.cy = dsy.wrapping_sub(1);
    } else {
        data.backing.cx = src.cx;
        data.backing.cy = src.cy;
    }

    true
}

/// Make the data of the copy mode or view mode `id` (it has none yet) from the pane that it shows.
/// It gives false if the mode or its pane is gone.
fn window_copy_common_init(id: ModeId) -> bool {
    let Some((sx, sy, searchstr, searchregex)) = with_state(|st| {
        let pane = st.modes.with_any(id, |wme| wme.pane)?;
        st.panes.with_any(pane, |p| {
            (
                p.base.size_x(),
                p.base.size_y(),
                p.searchstr.clone(),
                p.searchregex,
            )
        })
    }) else {
        return false;
    };

    let mut screen = screen_new(sx, sy, 0);
    let window = with_state(|st| st.modes.with_any(id, |wme| wme.pane)).and_then(pane_window_id);
    if let Some(cursor) = window.and_then(screen_copy_cursor) {
        screen_apply_default_cursor(&mut screen, cursor);
    }
    let modekeys = window_copy_mode_keys(id).expect("invalid modekey");

    let mut data = Box::new(window_copy_mode_data::new(screen, modekeys));
    data.keepflag = window.is_some_and(|w| {
        options_read(&[OptionsOwner::Window(w)], |sets| {
            sets[0].number("copy-mode-keep-column") != 0
        }) == Some(true)
    });
    if let Some(searchstr) = searchstr {
        data.searchtype = window_copy::WINDOW_COPY_SEARCHUP;
        data.searchregex = searchregex;
        data.searchstr = Some(searchstr);
    }
    data.dragtimer.set(window_copy_scroll_timer, id_bits(id));
    data.refresh_timer
        .set(window_copy_refresh_timer, id_bits(id));

    // The data stays at one place in its box until the mode is freed.
    with_state(|st| {
        st.modes
            .with_mut_any(id, |wme| wme.mode_data = ModeData::Copy(data))
    })
    .is_some()
}

/// Start copy mode.
fn window_copy_mode_init(
    id: ModeId,
    _item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> bool {
    window_copy_start(id, args).is_some()
}

/// Start copy mode. None if the mode cannot start.
fn window_copy_start(id: ModeId, args: Option<&args>) -> Option<()> {
    let mut cursor = (0, 0);

    if !window_copy_common_init(id) {
        return None;
    }
    // The clone and the sync run no server code: they read the pane and change the data only.
    let cx = window_copy_with_source(id, |base, own_pane| {
        window_copy_with_data(id, |data| {
            data.backing =
                window_copy_clone_screen(base, &data.screen, Some(&mut cursor), !own_pane);
            window_copy_sync_snapshot(data, base.grid());

            let (cx, cy) = cursor;
            data.cx = cx;
            if cy < data.backing.hsize() {
                data.cy = 0;
                data.oy = data.backing.hsize() - cy;
            } else {
                data.cy = cy - data.backing.hsize();
                data.oy = 0;
            }

            data.scroll_exit = args.is_some_and(|args| args.has(b'e'));
            data.hide_position = args.is_some_and(|args| args.has(b'H'));

            if let Some(base_hl) = base.hyperlinks {
                if let Some(old) = data.screen.hyperlinks {
                    hyperlinks_free(old);
                }
                data.screen.hyperlinks = Some(hyperlinks_copy(base_hl));
            }
            data.cx
        })
    })??;
    // The view reads the line numbers of the mode, so it is set after the scope.
    window_copy_update_view(id);
    let offset = window_copy_cursor_offset(id, cx);
    window_copy_with_data(id, |data| {
        data.screen.cx = offset;
        data.screen.cy = data.cy;
        data.mx = data.cx;
        data.my = data.backing.hsize() + data.cy - data.oy;
        data.showmark = 0;
    })?;

    let (sy, cx, cy) = window_copy_with_data(id, |data| (data.screen.size_y(), data.cx, data.cy))?;
    #[cfg(feature = "images")]
    window_copy_update_image_refresh(id);
    if let Some(mut ctx) = window_copy_start_ctx(id, ModeCtx::Screen) {
        for i in 0..sy {
            window_copy_write_line(id, &mut ctx, i);
        }
        ctx.cursormove(window_copy_cursor_offset(id, cx) as i32, cy as i32, 0);
        ctx.stop();
    }

    window_copy_with_data(id, |data| {
        data.recentre_state = recentre_state::RECENTRE_MIDDLE;
        data.recentre_line = 0;
    })
}

/// Start view mode.
fn window_copy_view_mode_init(
    id: ModeId,
    _item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    _args: Option<&args>,
) -> bool {
    window_copy_view_start(id).is_some()
}

/// Start view mode. None if the mode cannot start.
fn window_copy_view_start(id: ModeId) -> Option<()> {
    let pane = window_copy_pane_id(id)?;
    let (sx, sy) = with_state(|st| {
        st.panes
            .with_any(pane, |p| (p.base.size_x(), p.base.size_y()))
    })?;

    if !window_copy_common_init(id) {
        return None;
    }
    // The parser has no palette: a view mode has none.
    let ictx = input_new(InputOwner::Copy(id));
    window_copy_with_data(id, |data| {
        data.viewmode = 1;
        data.line_numbers = 0;

        *data.backing = screen_new(sx, sy, u32::MAX);
        data.ictx = Some(ictx);
        data.mx = data.cx;
        data.my = data.backing.hsize() + data.cy - data.oy;
        data.showmark = 0;
    })
}

/// Free the data of copy mode or of view mode.
fn window_copy_mode_free(id: ModeId) {
    // The data leaves the entry, and is freed after the scope.
    let data = with_state(|st| {
        st.modes.with_mut_any(id, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Copy(mut data)) = data else {
        return;
    };

    data.dragtimer.del();
    data.refresh_timer.del();

    drop(data.ictx.take());
    screen_free(&mut data.backing);

    screen_free(&mut data.screen);
}

/// The text that a line of the view mode of a pane adds: bytes for the input parser, or text to
/// write as it is.
enum WindowCopyAdd<'a> {
    Parsed(Vec<u8>),
    Plain(std::fmt::Arguments<'a>),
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
    let Some(id) = window_pane_mode_first_id(pane).filter(|&id| window_mode_entry_exists(id))
    else {
        return;
    };
    // The data of a copy mode, or none.
    let Some((old_hsize, written)) = window_copy_with_data(id, |data| {
        let written = data.backing_written != 0;
        data.backing_written = 1;
        (data.backing.hsize(), written)
    }) else {
        return;
    };
    let Some(mut backing_ctx) = window_copy_start_ctx(id, ModeCtx::Backing) else {
        return;
    };

    if written {
        // On the second or later line, do a CRLF before writing
        // (so it's on a new line).
        backing_ctx.carriagereturn();
        backing_ctx.linefeed(false, 8);
    }
    let old_cy = backing_ctx.screen().cy;
    match add {
        WindowCopyAdd::Parsed(text) => window_copy_parse_backing(id, &text),
        WindowCopyAdd::Plain(args) => backing_ctx.vnputs(0, &GRID_DEFAULT_CELL, args),
    }
    backing_ctx.stop();

    let Some((hsize, cy)) = window_copy_with_data(id, |data| {
        data.oy += data.backing.hsize() - old_hsize;
        (data.backing.hsize(), data.backing.cy)
    }) else {
        return;
    };

    // The pane shows the screen of this mode, because it is the first mode of the pane.
    let Some(mut ctx) = screen_write_start_pane_id(pane) else {
        return;
    };

    // If the history has changed, draw the top line.
    // (If there's any history at all, it has changed.)
    if hsize != 0 {
        window_copy_redraw_lines(id, 0, 1);
    }

    // Write the new lines.
    window_copy_redraw_lines(id, old_cy, cy - old_cy + 1);

    ctx.stop();
}

/// Parse text into the backing screen of the copy mode or view mode `id`, as the parser of the mode
/// reads it (nothing is parsed for a mode that has no parser). The backing screen is out of the
/// data for the parse (an empty screen stays in its box, which does not move, so the write context
/// of the caller keeps its pointer), and the parser writes to it as to a screen that it owns.
fn window_copy_parse_backing(id: ModeId, text: &[u8]) {
    let Some(mut backing) = window_copy_with_data(id, |data| std::mem::take(&mut *data.backing))
    else {
        return;
    };
    input_parse_screen(InputOwner::Copy(id), &mut backing, WriteTarget::Copy, text);
    // The mode is not freed by a parse, but a screen that cannot go back is freed here.
    let put_back =
        window_copy_with_data(id, |data| std::mem::swap(&mut *data.backing, &mut backing));
    if put_back.is_none() {
        screen_free(&mut backing);
    }
}

/// How many lines a page moves on a screen of `sy` lines: the screen less 2 lines, or half of it
/// with `half`; 1 on a screen of 2 lines or less.
fn window_copy_page_lines(sy: u32, half: bool) -> u32 {
    if sy <= 2 {
        1
    } else if half {
        sy / 2
    } else {
        sy - 2
    }
}

/// How many lines a drag of the slider of the scrollbar moves the view (up if it is positive).
/// `sl_mpos` is where in the slider the mouse drags, `my` the line of the mouse on the terminal
/// (`tty_oy` is the offset of the window on it), `yoff` the first line of the pane, `sb_height` the
/// height of the scrollbar, `slider_height` the height of the slider, `offset` the lines above the
/// view and `size` the lines of history.
#[expect(
    clippy::too_many_arguments,
    reason = "the values are the inputs of the C function that this is the core of"
)]
fn window_copy_slider_delta(
    sl_mpos: i32,
    my: u32,
    tty_oy: u32,
    yoff: u32,
    sb_height: u32,
    slider_height: u32,
    offset: u32,
    size: u32,
) -> i32 {
    let sb_top = yoff;

    // sl_mpos is where in the slider the user is dragging, mouse is dragging this y point relative
    // to top of slider.
    //
    // my is a raw tty y coordinate; sb_top (= wp->yoff) is a window coordinate. Convert my to
    // window coordinates by adding tty_oy (the window pan offset). sl_mpos already has the status
    // lines adjustment baked in (see server_client_check_mouse), so no further status lines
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

    // See redraw_draw_pane_scrollbar - this is the inverse of the formula used there.
    let new_offset =
        (new_slider_y as f32 * ((size.wrapping_add(sb_height)) as f32 / sb_height as f32)) as u32;
    (offset as i32).wrapping_sub(new_offset as i32)
}

impl window_copy_mode_data {
    /// Remember the column of the cursor if the cursor is not at the end of its line, with the
    /// last column of the line (`lastcx`, `lastsx`): a move to other lines goes back to that
    /// column. `onemore` is set with emacs keys, where the end is after the text.
    fn note_column(&mut self, gd: &grid, onemore: bool) {
        let ox = window_copy_line_limit(gd, self.cursor_line(gd), onemore);

        if self.keepflag || self.cx != ox {
            self.lastcx = self.cx;
            self.lastsx = ox;
        }
    }

    /// Does a vertical move put the cursor at the end of a line of the length `px`? Not when the
    /// column is kept.
    fn follows_end_of_line(&self, px: u32) -> bool {
        !self.keepflag && self.cx != px && (self.cx >= self.lastsx || self.cx > px)
    }

    /// After a move of the view or of the cursor: is the cursor past the end of its line, or past
    /// the column that it had before (it must go to the end of the line then)? A rectangle
    /// selection may have the cursor anywhere.
    fn cursor_past_end(&self, gd: &grid, onemore: bool) -> bool {
        if self.screen.sel.is_some() && self.rectflag {
            return false;
        }
        let px = window_copy_line_limit(gd, self.cursor_line(gd), onemore);
        self.follows_end_of_line(px)
    }

    /// Scroll the view `n` lines up, to the older lines. The cursor stays with its text; at the
    /// top of the history the cursor goes up instead.
    fn view_up(&mut self, gd: &grid, n: u32) {
        if self.oy.saturating_add(n) > gd.hsize {
            self.oy = gd.hsize;
            self.cy = self.cy.saturating_sub(n);
        } else {
            self.oy += n;
        }
    }

    /// Scroll the view `n` lines down, to the newer lines, on a screen of `sy` lines. At the
    /// bottom the cursor goes down instead.
    fn view_down(&mut self, sy: u32, n: u32) {
        if self.oy < n {
            self.oy = 0;
            // The offset is 0 now: the cursor goes down by `n`, as in C.
            if self.cy.wrapping_add(n) >= sy {
                self.cy = sy.saturating_sub(1);
            } else {
                self.cy += n;
            }
        } else {
            self.oy -= n;
        }
    }

    /// Put the cursor at px,py (a position of the backing grid). If the position is not on the
    /// screen, the view scrolls: to the start or the end of the history, or to a place with a
    /// quarter of the screen above the position.
    fn goto_position(&mut self, gd: &grid, px: u32, py: u32) {
        self.cx = px;

        if py >= gd.hsize - self.oy && py < gd.hsize - self.oy + gd.sy {
            self.cy = py - (gd.hsize - self.oy);
        } else {
            // At least one row, also in a pane of fewer than four rows.
            let gap = (gd.sy / 4).max(1);
            let offset;
            if py < gd.sy {
                offset = 0;
                self.cy = py;
            } else if py > gd.hsize + gd.sy - gap {
                offset = gd.hsize;
                self.cy = py - gd.hsize;
            } else {
                offset = py + gap - gd.sy;
                self.cy = py - offset;
            }
            self.oy = gd.hsize - offset;
        }
    }

    /// Scroll the view to a line number, with `hsize` lines of history: with `absolute` it counts
    /// from the first line of the history (1), otherwise from the bottom (0).
    fn goto_line(&mut self, hsize: u32, absolute: bool, lineno: i32) {
        if absolute {
            let line = if lineno <= 0 {
                1
            } else if lineno as u32 > hsize + 1 {
                hsize + 1
            } else {
                lineno as u32
            };
            self.oy = hsize - (line - 1);
        } else if lineno < 0 || lineno as u32 > hsize {
            self.oy = hsize;
        } else {
            self.oy = lineno as u32;
        }
    }

    /// Scroll the view `ny` lines to the newer lines, no more than to the bottom. It gives the
    /// number of lines that it moved.
    fn scroll_view_up(&mut self, ny: u32) -> u32 {
        let ny = ny.min(self.oy);
        self.oy -= ny;
        ny
    }

    /// Scroll the view `ny` lines to the older lines, no more than to the top, with `hsize` lines
    /// of history. It gives the number of lines that it moved.
    fn scroll_view_down(&mut self, hsize: u32, ny: u32) -> u32 {
        if ny > hsize {
            return 0;
        }
        let ny = if self.oy > hsize - ny {
            hsize - self.oy
        } else {
            ny
        };
        self.oy += ny;
        ny
    }

    /// Does the refresh of the copy of the pane follow the output? It does if the view is at the
    /// bottom, with the cursor on the last line.
    fn refresh_follows(&self) -> bool {
        self.oy == 0 && self.cy == self.screen.grid().sy - 1
    }

    /// Is a refresh due? It is if the pane has changes that nobody saw, and no selection is being
    /// made: the refresh would move it.
    fn refresh_due(&self, unseen_changes: bool) -> bool {
        unseen_changes
            && self.screen.sel.is_none()
            && self.cursordrag == cursordrag::CURSORDRAG_NONE
    }

    /// May the copy of the pane refresh? Not a view of another pane (`other_pane`): the source may
    /// disappear and changes are not tracked on this pane.
    fn refresh_allowed(&self, other_pane: bool) -> bool {
        !(self.viewmode != 0 || other_pane)
    }
}

/// The lines of the screen that are written again after the view scrolled `ny` lines, on a screen
/// of `sy` lines (`up`: the view went to the newer lines). `selecting` says that there is a
/// selection.
fn window_copy_scrolled_lines(up: bool, sy: u32, ny: u32, selecting: bool) -> Vec<u32> {
    let mut lines = Vec::new();

    if up {
        // C counts in u_int: a count that wraps the end gives no lines.
        lines.extend(sy.wrapping_sub(ny)..sy);
        lines.push(0);
        if sy > 1 {
            lines.push(1);
        }
        if sy > 3 {
            lines.push(sy - 2);
        }
        if selecting && sy > ny {
            lines.push(sy - ny - 1);
        }
    } else {
        lines.extend(0..ny);
        if selecting && sy > ny {
            lines.push(ny);
        } else if ny == 1 {
            lines.push(1);
        } // nuke position
    }
    lines
}

/// The first mode of a pane if that is a copy mode or a view mode, and it is alive.
fn window_copy_first_mode(wp: PaneId) -> Option<ModeId> {
    if window_pane_mode_id(wp) == WINDOW_PANE_NO_MODE {
        return None;
    }
    window_pane_mode_first_id(wp).filter(|&id| window_mode_entry_exists(id))
}

/// Scroll the pane to the mouse in its scrollbar. `my` is the line of the mouse on the terminal
/// of the client `c`, which has the place of the mouse in the slider and the offset of the window
/// (the same fields that `tty_window_offset` reads).
pub fn window_copy_scroll(wp: PaneId, c: ClientId, my: u32, scroll_exit: bool) {
    let Some((sl_mpos, tty_oy)) = with_state(|st| {
        st.clients
            .with_any(c, |c| (c.tty.mouse_slider_mpos, c.tty.ooy))
    }) else {
        return;
    };
    let Some(id) = window_copy_first_mode(wp) else {
        return;
    };
    if let Some(w) = pane_window_id(wp) {
        window_redraw_active_switch_id(w, wp, true);
        window_set_active_pane_id(w, wp, false);
    }

    if window_copy_first_mode(wp).is_none() {
        return;
    }
    let Some((offset, size)) = window_copy_current_offset(wp) else {
        return;
    };
    let Some((yoff, sy, sb_slider_h)) = with_state(|st| {
        st.panes
            .with_any(wp, |p| (p.yoff as u32, p.sy, p.sb_slider_h))
    }) else {
        return;
    };
    let delta = window_copy_slider_delta(sl_mpos, my, tty_oy, yoff, sy, sb_slider_h, offset, size);

    // Move pane view around based on delta relative to the cursor, maintaining the selection.
    let onemore = !window_copy_vi(id);
    let Some(past_end) = window_copy_with(id, |data, gd| {
        data.note_column(gd, onemore);
        data.cx = data.lastcx;

        if delta >= 0 {
            data.view_up(gd, delta as u32);
        } else {
            data.view_down(gd.sy, delta.wrapping_neg() as u32);
        }

        // Don't also drag tail when dragging a scrollbar, it looks weird.
        data.cursordrag = cursordrag::CURSORDRAG_NONE;

        data.cursor_past_end(gd, onemore)
    }) else {
        return;
    };

    if past_end {
        window_copy_cursor_move(id, CursorMove::EndOfLine, 0);
    }

    if scroll_exit && window_copy_at_bottom(id) {
        window_pane_reset_mode_id(wp);
        return;
    }

    window_copy_refresh_marks(id);
    window_copy_update_selection_view(id, 1, 0);
    window_pane_scrollbar_show_id(wp, true);
    window_copy_redraw_screen(id);
}

/// Is the view at the bottom of the history, with no selection?
fn window_copy_at_bottom(id: ModeId) -> bool {
    window_copy_with(id, |data, _| data.oy == 0 && data.screen.sel.is_none()) == Some(true)
}

/// Move the view of the pane up by a page, or by half a page.
pub fn window_copy_pageup(wp: PaneId, half_page: bool) {
    let Some(id) = window_copy_first_mode(wp) else {
        return;
    };
    window_copy_pageup1(id, half_page);
}

fn window_copy_pageup1(id: ModeId, half_page: bool) {
    let onemore = !window_copy_vi(id);
    let past_end = window_copy_with(id, |data, gd| {
        data.note_column(gd, onemore);
        data.cx = data.lastcx;

        let n = window_copy_page_lines(data.screen.grid().sy, half_page);
        data.view_up(gd, n);

        data.cursor_past_end(gd, onemore)
    });

    if past_end == Some(true) {
        window_copy_cursor_move(id, CursorMove::EndOfLine, 0);
    }

    window_copy_refresh_marks(id);
    window_copy_update_selection(id, 1, 0);
    if let Some(wp) = window_copy_pane_id(id) {
        window_pane_scrollbar_show_id(wp, true);
    }
    window_copy_redraw_screen(id);
}

/// Move the view of the pane down by a page, or by half a page, and leave the mode if it gets to
/// the bottom with `scroll_exit`.
pub fn window_copy_pagedown(wp: PaneId, half_page: bool, scroll_exit: bool) {
    let Some(id) = window_copy_first_mode(wp) else {
        return;
    };
    if window_copy_pagedown1(id, half_page, scroll_exit) {
        window_pane_reset_mode_id(wp);
    }
}

/// Move the view down by a page. It gives true, and does no more, if the mode is to end (the view
/// is at the bottom with `scroll_exit`): the caller ends it.
fn window_copy_pagedown1(id: ModeId, half_page: bool, scroll_exit: bool) -> bool {
    let onemore = !window_copy_vi(id);
    let past_end = window_copy_with(id, |data, gd| {
        data.note_column(gd, onemore);
        data.cx = data.lastcx;

        let n = window_copy_page_lines(data.screen.grid().sy, half_page);
        data.view_down(gd.sy, n);

        data.cursor_past_end(gd, onemore)
    });

    if past_end == Some(true) {
        window_copy_cursor_move(id, CursorMove::EndOfLine, 0);
    }

    if scroll_exit && window_copy_at_bottom(id) {
        return true;
    }
    window_copy_refresh_marks(id);
    window_copy_update_selection(id, 1, 0);
    if let Some(wp) = window_copy_pane_id(id) {
        window_pane_scrollbar_show_id(wp, true);
    }
    window_copy_redraw_screen(id);

    false
}

/// The word at a place of the view of a copy mode or a view mode (`window_copy_get_word`): the
/// place is on the screen of the mode, and the word is read from the backing grid, which has the
/// wrapped flags (the screen of the mode does not). It gives none if the mode is gone.
pub fn window_copy_get_word(id: ModeId, x: u32, y: u32) -> Option<Vec<u8>> {
    window_copy_with(id, |data, gd| {
        // The line numbers are no part of the text.
        (x >= data.line_width).then(|| {
            let x = window_copy_unoffset(data.line_width, data.ox, x);
            format_grid_word_of(gd, x, gd.hsize.wrapping_add(y).wrapping_sub(data.oy))
        })
    })
    .flatten()
}

/// The line at a place of the view of a mode (`window_copy_get_line`), or none if the mode is gone.
pub fn window_copy_get_line(id: ModeId, y: u32) -> Option<Vec<u8>> {
    window_copy_with(id, |data, gd| {
        format_grid_line_of(gd, gd.hsize.wrapping_add(y).wrapping_sub(data.oy))
    })
}

/// The address of the hyperlink at a place of the screen of a mode (`window_copy_get_hyperlink`),
/// or none if there is none or the mode is gone.
pub fn window_copy_get_hyperlink(id: ModeId, x: u32, y: u32) -> Option<Vec<u8>> {
    window_copy_with(id, |data, _| {
        let gd = data.screen.grid();
        format_grid_hyperlink_of(gd, x, gd.hsize.wrapping_add(y), &data.screen)
    })
    .flatten()
}

/// Get the current offset into the history and the history size, if the first mode of the pane
/// has data.
pub fn window_copy_current_offset(wp: PaneId) -> Option<(u32, u32)> {
    window_copy_with(window_pane_mode_first_id(wp)?, |data, gd| {
        (gd.hsize.wrapping_sub(data.oy), gd.hsize)
    })
}

/// The first mode of the pane of a tree, which is the mode that the callbacks of copy mode read (a
/// callback runs when the key is read, so the mode can be another one than when it was added: then
/// the key has no value).
fn window_copy_tree_mode(ft: &format_tree) -> Option<ModeId> {
    window_pane_mode_first_id(ft.wp?)
}

/// Callback for `copy_cursor_hyperlink`: the address of the hyperlink under the cursor.
pub fn window_copy_cursor_hyperlink_cb(ft: &format_tree) -> format_table_type {
    let Some(id) = window_copy_tree_mode(ft) else {
        return format_table_type::None;
    };
    let v = window_copy_view(id);
    // The cursor is on the screen right of the line numbers.
    let x = window_copy_cursor_offset(id, v.cx);
    window_copy_get_hyperlink(id, x, v.cy).map_or_default(Into::into)
}

/// Callback for `copy_cursor_word`: the word under the cursor.
pub fn window_copy_cursor_word_cb(ft: &format_tree) -> format_table_type {
    let Some(id) = window_copy_tree_mode(ft) else {
        return format_table_type::None;
    };
    // The cursor is a place of the text, not of the screen.
    window_copy_with(id, |data, gd| {
        format_grid_word_of(gd, data.cx, data.cursor_line(gd))
    })
    .map_or_default(Into::into)
}

/// Callback for `copy_cursor_line`: the line of the cursor.
pub fn window_copy_cursor_line_cb(ft: &format_tree) -> format_table_type {
    let Some(id) = window_copy_tree_mode(ft) else {
        return format_table_type::None;
    };
    let v = window_copy_view(id);
    window_copy_get_line(id, v.cy).map_or_default(Into::into)
}

/// Callback for `search_match`: the text of the search match that the cursor is on.
pub fn window_copy_search_match_cb(ft: &format_tree) -> format_table_type {
    let Some(id) = window_copy_tree_mode(ft) else {
        return format_table_type::None;
    };
    window_copy_with(id, |data, gd| data.match_at_cursor(gd))
        .flatten()
        .map_or_default(Into::into)
}

/// Run `f` on the screen with the lines of the mode (the backing screen). `f` calls no server code.
fn window_copy_mode_get_screen(id: ModeId, f: &mut dyn FnMut(&mut screen)) {
    window_copy_with_data(id, |data| f(&mut data.backing));
}

/// The grid with the lines of a copy mode or view mode (none for another mode).
pub fn window_copy_backing_grid(wme: &mut window_mode_entry) -> Option<&mut grid> {
    match &mut wme.mode_data {
        ModeData::Copy(data) => Some(data.backing.grid_mut()),
        _ => None,
    }
}

/// Run `f` on the screen that the pane shows while the mode is the first one (the screen of the
/// mode, not its backing screen). `f` calls no server code.
fn window_copy_mode_with_screen(id: ModeId, f: &mut dyn FnMut(&mut screen)) {
    with_state(|st| {
        st.modes.with_mut_any(id, |wme| {
            if let ModeData::Copy(data) = &mut wme.mode_data {
                f(&mut data.screen);
            }
        })
    });
}

/// Add the format keys of the mode to a format tree.
fn window_copy_mode_formats(id: ModeId, tree: &mut format_tree) {
    // The line numbers are read first: they read the table of the modes themselves.
    let absolute = window_copy_line_number_is_absolute(id);
    let numbers = window_copy_line_numbers_active(id);
    if window_copy_with_data(id, |data| data.add_formats(tree, absolute, numbers)).is_none() {
        return;
    }

    let callbacks: [(&'static str, FormatCb); 4] = [
        ("search_match", FormatCb::Safe(window_copy_search_match_cb)),
        (
            "copy_cursor_word",
            FormatCb::Safe(window_copy_cursor_word_cb),
        ),
        (
            "copy_cursor_line",
            FormatCb::Safe(window_copy_cursor_line_cb),
        ),
        (
            "copy_cursor_hyperlink",
            FormatCb::Safe(window_copy_cursor_hyperlink_cb),
        ),
    ];
    for (key, cb) in callbacks {
        tree.set_entry(key.into(), format_entry::from_cb(cb));
    }
}

/// The mode or its copy of the pane has a new size. The caller draws the screen again: the old
/// cells stay until then, so the drawing compares them and the changes reach the terminal.
pub fn window_copy_size_changed(id: ModeId) {
    let Some((search, searchindex)) =
        window_copy_with_data(id, |data| (data.searchmark.is_some(), data.searchindex))
    else {
        return;
    };

    window_copy_clear_marks(id);
    window_copy_with_data(id, |data| data.searchindex = searchindex);
    window_copy_clear_selection(id);
    window_copy_update_view(id);

    let Some((timeout, regex)) = window_copy_with_data(id, |data| (data.timeout, data.searchregex))
    else {
        return;
    };
    if search && timeout == 0 {
        window_copy_search_marks(id, regex, 0);
    }
    window_copy_with_data(id, |data| {
        data.searchx = data.cx as i32;
        data.searchy = data.cy as i32;
        data.searcho = data.oy as i32;
    });
}

/// The pane has a new size.
fn window_copy_mode_resize(id: ModeId, sx: u32, sy: u32) {
    let same = window_copy_with_data(id, |data| {
        data.screen.size_x() == sx && data.screen.size_y() == sy
    });
    if same == Some(true) {
        return;
    }
    // The resize of the screens runs no server code: it changes only the data.
    let resized = window_copy_with_data(id, |data| {
        let mut wx = 0;
        let mut wy = 0;
        // int reflow;

        screen_resize(&mut data.screen, sx, sy, false);
        let mut cx = data.cx;
        if data.oy > data.backing.hsize() + data.cy {
            data.oy = data.backing.hsize() + data.cy;
        }
        let mut cy = data.backing.hsize() + data.cy - data.oy;
        let reflow = data.backing.size_x() != sx;
        let mut mark = (0, 0);
        if reflow {
            let gd = data.backing.grid();
            // A refresh can shorten history.
            data.my = data.my.min(gd.hsize + gd.sy - 1);
            (wx, wy) = grid_wrap_position(gd, cx, cy);
            mark = grid_wrap_position(gd, data.mx, data.my);
        }
        screen_resize_cursor(&mut data.backing, sx, sy, true, false, false);
        if reflow {
            (cx, cy) = grid_unwrap_position(data.backing.grid(), wx, wy);
            (data.mx, data.my) = grid_unwrap_position(data.backing.grid(), mark.0, mark.1);
        }

        data.cx = cx;
        if cy < data.backing.hsize() {
            data.cy = 0;
            data.oy = data.backing.hsize() - cy;
        } else {
            data.cy = cy - data.backing.hsize();
            data.oy = 0;
        }
    });
    if resized.is_none() {
        return;
    }

    window_copy_size_changed(id);
    window_copy_redraw_screen(id);
}

fn window_copy_expand_search_string(cs: &mut window_copy_cmd_state) -> bool {
    let Some(ss) = cs.wargs.string(0).filter(|ss| !ss.is_empty()) else {
        return false;
    };

    if cs.args.has(b'F') {
        let expanded = FormatTree::single(None, ss.to_bytes(), None, None, None, Some(cs.pane));
        if expanded.first().is_none_or(|&b| b == b'\0') {
            return false;
        }
        window_copy_with(cs.id, |data, _| data.set_searchstr_bytes(&expanded));
    } else {
        window_copy_with(cs.id, |data, _| data.set_searchstr_bytes(ss.to_bytes()));
    }
    true
}

fn window_copy_cmd_append_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    if cs.s.is_some() {
        window_copy_append_selection(cs.id);
    }
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_append_selection_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    if cs.s.is_some() {
        window_copy_append_selection(cs.id);
    }
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

fn window_copy_cmd_back_to_indentation(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cursor_move(cs.id, CursorMove::BackToIndentation, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_begin_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    if let Some(m) = cs.m {
        window_copy_start_drag(cs.c, m);
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }

    window_copy_with(cs.id, |data, _| {
        data.lineflag = line_sel::LINE_SEL_NONE;
        data.selflag = selflag::SEL_CHAR;
    });
    window_copy_start_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_stop_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| {
        data.cursordrag = cursordrag::CURSORDRAG_NONE;
        data.lineflag = line_sel::LINE_SEL_NONE;
        data.selflag = selflag::SEL_CHAR;
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_bottom_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| {
        data.cx = 0;
        data.cy = data.screen.grid().sy - 1;
    });

    window_copy_update_selection(cs.id, 1, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_cancel(_cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

fn window_copy_cmd_clear_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

/// Expand a format argument of a copy mode command in the context of the command.
fn window_copy_expand(cs: &window_copy_cmd_state, arg: &CStr) -> Vec<u8> {
    FormatTree::single(None, arg.to_bytes(), cs.c, cs.s, cs.wl, Some(cs.pane))
}

/// The expanded prefix and pipe command (each can be none) of copy-end-of-line and copy-line:
/// with `pipe`, argument 1 is the prefix and argument 0 the command, else argument 0 is the prefix.
fn window_copy_prefix_command(
    cs: &window_copy_cmd_state,
    pipe: bool,
) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let count = cs.wargs.count();
    let arg0 = cs.wargs.string(0);
    let arg1 = cs.wargs.string(1);

    if pipe {
        let prefix = arg1
            .filter(|_| count == 2)
            .map(|arg| window_copy_expand(cs, arg));
        let command = arg0
            .filter(|arg| cs.s.is_some() && count > 0 && !arg.is_empty())
            .map(|arg| window_copy_expand(cs, arg));
        (prefix, command)
    } else {
        let prefix = arg0
            .filter(|_| count == 1)
            .map(|arg| window_copy_expand(cs, arg));
        (prefix, None)
    }
}

/// The commands copy-end-of-line (from the cursor to the end of the line) and copy-line (the whole
/// line, `whole_line`), with their variants: pipe the text to a command (`pipe`) and leave copy mode
/// (`cancel`). The prefix argument counts lines. The cursor stays where it was, unless the mode
/// ends.
fn window_copy_do_copy(
    cs: &mut window_copy_cmd_state,
    whole_line: bool,
    pipe: bool,
    cancel: bool,
) -> window_copy_cmd_action {
    let (prefix, command) = window_copy_prefix_command(cs, pipe);
    let set_paste = !cs.wargs.has(b'P');
    let set_clip = !cs.wargs.has(b'C');
    let id = cs.id;

    let v = window_copy_view(id);
    let (ocx, ocy, ooy) = (v.cx, v.cy, v.oy);

    if whole_line {
        window_copy_with(id, |data, _| data.selflag = selflag::SEL_CHAR);
        window_copy_cursor_move(id, CursorMove::StartOfLine, 0);
    }
    window_copy_start_selection(id);
    for _ in 1..cs.prefix {
        window_copy_cursor_down(id, 0);
    }
    window_copy_cursor_move(id, CursorMove::EndOfLine, 0);

    if cs.s.is_some() {
        if pipe {
            window_copy_copy_pipe(
                id,
                cs.s,
                prefix.as_deref(),
                command.as_deref(),
                set_paste,
                set_clip,
            );
        } else {
            window_copy_copy_selection(id, prefix.as_deref(), set_paste, set_clip);
        }

        if cancel {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
    }
    window_copy_clear_selection(id);

    window_copy_with(id, |data, _| {
        data.cx = ocx;
        data.cy = ocy;
        data.oy = ooy;
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_copy_end_of_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_do_copy(cs, false, false, false)
}

fn window_copy_cmd_copy_end_of_line_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_do_copy(cs, false, false, true)
}

fn window_copy_cmd_copy_pipe_end_of_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_do_copy(cs, false, true, false)
}

fn window_copy_cmd_copy_pipe_end_of_line_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_do_copy(cs, false, true, true)
}

fn window_copy_cmd_copy_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_do_copy(cs, true, false, false)
}

fn window_copy_cmd_copy_line_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_do_copy(cs, true, false, true)
}

fn window_copy_cmd_copy_pipe_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_do_copy(cs, true, true, false)
}

fn window_copy_cmd_copy_pipe_line_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_do_copy(cs, true, true, true)
}

fn window_copy_cmd_copy_selection_no_clear(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let set_paste = !cs.wargs.has(b'P');
    let set_clip = !cs.wargs.has(b'C');
    let prefix = cs.wargs.string(0).map(|arg| window_copy_expand(cs, arg));

    if cs.s.is_some() {
        window_copy_copy_selection(cs.id, prefix.as_deref(), set_paste, set_clip);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_copy_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_copy_selection_no_clear(cs);
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_copy_selection_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_cmd_copy_selection_no_clear(cs);
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

fn window_copy_cmd_cursor_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        window_copy_cursor_down(cs.id, 0);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_cursor_down_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let cy = window_copy_view(cs.id).cy;
    for _ in 0..cs.prefix {
        window_copy_cursor_down(cs.id, 0);
    }

    let v = window_copy_view(cs.id);
    if cy == v.cy && v.oy == 0 {
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    } else {
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_cursor_left(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    cs.move_cursor(CursorMove::Left);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_cursor_right(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    cs.move_cursor(CursorMove::Right);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

// Scroll line containing the cursor to the given position.

fn window_copy_cmd_scroll_to(cs: &mut window_copy_cmd_state, to: u32) -> window_copy_cmd_action {
    let id = cs.id;
    let Some((scroll_up, delta, can_up, can_down)) = window_copy_with(id, |data, gd| {
        let scroll_up: i32 = data.cy as i32 - to as i32;
        let delta: u32 = scroll_up.unsigned_abs();
        let oy = gd.hsize - data.oy;

        /*
         * oy is the maximum scroll down amount, while data.oy is the maximum
         * scroll up amount.
         */
        (scroll_up, delta, data.oy >= delta, oy >= delta)
    }) else {
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    };

    if scroll_up > 0 && can_up {
        window_copy_scroll_up(id, delta);
        window_copy_with(id, |data, _| data.cy -= delta);
    } else if scroll_up < 0 && can_down {
        window_copy_scroll_down(id, delta);
        window_copy_with(id, |data, _| data.cy += delta);
    }

    window_copy_update_selection_view(id, 0, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

// Scroll line containing the cursor to the bottom.

fn window_copy_cmd_scroll_bottom(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let bottom = window_copy_view(cs.id).sy - 1;
    window_copy_cmd_scroll_to(cs, bottom)
}

// Scroll line containing the cursor to the middle.

fn window_copy_cmd_scroll_middle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mid_value = (window_copy_view(cs.id).sy - 1) / 2;
    window_copy_cmd_scroll_to(cs, mid_value)
}

// Scroll the pane to the mouse in the scrollbar.
fn window_copy_cmd_scroll_to_mouse(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let scroll_exit = cs.wargs.has(b'e');

    // Without a client there is no slider position to follow, and without a mouse event there
    // is no position of the mouse (C crashes in both cases).
    if let (Some(c), Some(m)) = (cs.c, cs.m) {
        window_copy_scroll(cs.pane, c, m.y, scroll_exit);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

// Scroll line containing the cursor to the top.

fn window_copy_cmd_scroll_top(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_scroll_to(cs, 0)
}

fn window_copy_cmd_cursor_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        window_copy_cursor_up(cs.id, 0);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// The columns and the lines of a pane.
fn window_copy_pane_size(pane: PaneId) -> (u32, u32) {
    with_state(|st| st.panes.with_any(pane, |p| (p.sx, p.sy))).unwrap_or_default()
}

fn window_copy_cmd_centre_vertical(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let cx = window_copy_view(cs.id).cx;
    window_copy_update_cursor(cs.id, cx, window_copy_pane_size(cs.pane).1 / 2);
    window_copy_update_selection(cs.id, 1, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_centre_horizontal(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let cy = window_copy_view(cs.id).cy;
    window_copy_update_cursor(cs.id, window_copy_pane_size(cs.pane).0 / 2, cy);
    window_copy_update_selection(cs.id, 1, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_end_of_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cursor_move(cs.id, CursorMove::EndOfLine, 0);
    // The next moves to other lines follow the ends of the lines.
    window_copy_with(cs.id, |data, _| {
        if data.screen.sel.is_none() || !data.rectflag {
            data.lastcx = data.cx;
            data.lastsx = data.cx;
        }
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// Move the view down `prefix` pages (or half pages). The command ends the mode when the view gets
/// to the bottom, if `cancel` is set, or else if the mode has `scroll_exit` (read for each page).
fn window_copy_cmd_pages_down(
    cs: &window_copy_cmd_state,
    half_page: bool,
    cancel: bool,
) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        let scroll_exit =
            cancel || window_copy_with(cs.id, |data, _| data.scroll_exit) == Some(true);
        if window_copy_pagedown1(cs.id, half_page, scroll_exit) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// Move the view up `prefix` pages (or half pages).
fn window_copy_cmd_pages_up(cs: &window_copy_cmd_state, half_page: bool) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        window_copy_pageup1(cs.id, half_page);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_halfpage_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pages_down(cs, true, false)
}

fn window_copy_cmd_halfpage_down_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_cmd_pages_down(cs, true, true)
}

fn window_copy_cmd_halfpage_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pages_up(cs, true)
}

fn window_copy_cmd_toggle_position(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.hide_position = !data.hide_position);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_history_bottom(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    let v = window_copy_view(id);
    if v.line_is(line_sel::LINE_SEL_RIGHT_LEFT) && v.line == v.endsely {
        window_copy_other_end(id);
    }

    let vi = window_copy_vi(id);
    window_copy_with(id, |data, gd| {
        data.cy = data.screen.grid().sy - 1;
        data.cx = window_copy_line_limit(gd, gd.hsize + data.cy, !vi);
        data.oy = 0;
    });

    window_copy_refresh_marks(id);
    window_copy_update_selection(id, 1, 0);
    if window_copy_view(id).oy != v.oy {
        window_pane_scrollbar_show_id(cs.pane, true);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_history_top(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    let v = window_copy_view(id);
    if v.line_is(line_sel::LINE_SEL_LEFT_RIGHT) && v.line == v.sely {
        window_copy_other_end(id);
    }

    window_copy_with(id, |data, gd| {
        data.cy = 0;
        data.cx = 0;
        data.oy = gd.hsize;
    });

    window_copy_refresh_marks(id);
    window_copy_update_selection(id, 1, 0);
    if window_copy_view(id).oy != v.oy {
        window_pane_scrollbar_show_id(cs.pane, true);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

/// Jump again to the character of the last jump: `reverse` goes the other way.
fn window_copy_jump_again(cs: &window_copy_cmd_state, reverse: bool) {
    let Some(jumptype) = window_copy_with(cs.id, |data, _| data.jumptype) else {
        return;
    };
    let mv = match (jumptype, reverse) {
        (window_copy::WINDOW_COPY_JUMPFORWARD, false)
        | (window_copy::WINDOW_COPY_JUMPBACKWARD, true) => CursorMove::Jump,
        (window_copy::WINDOW_COPY_JUMPBACKWARD, false)
        | (window_copy::WINDOW_COPY_JUMPFORWARD, true) => CursorMove::JumpBack,
        (window_copy::WINDOW_COPY_JUMPTOFORWARD, false)
        | (window_copy::WINDOW_COPY_JUMPTOBACKWARD, true) => CursorMove::JumpTo,
        (window_copy::WINDOW_COPY_JUMPTOBACKWARD, false)
        | (window_copy::WINDOW_COPY_JUMPTOFORWARD, true) => CursorMove::JumpToBack,
        _ => return,
    };
    cs.move_cursor(mv);
}

fn window_copy_cmd_jump_again(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_jump_again(cs, false);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_jump_reverse(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_jump_again(cs, true);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_middle_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| {
        data.cx = 0;
        data.cy = (data.screen.grid().sy - 1) / 2;
    });

    window_copy_update_selection(cs.id, 1, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

/// The opening brackets, and the closing ones in the same order (the NUL is at the end of each, as
/// in a C string: a cell with the byte 0 finds it).
const WINDOW_COPY_BRACKETS_OPEN: [u8; 4] = *b"{[(\0";
const WINDOW_COPY_BRACKETS_CLOSE: [u8; 4] = *b"}])\0";

/// The byte of the cell at px,py of the backing grid, if the cell holds one byte (and is no padding).
fn window_copy_cell_byte(id: ModeId, px: u32, py: u32) -> Option<u8> {
    window_copy_with(id, |_, gd| {
        let gc = grid_get_cell(gd, px, py);
        (gc.data.size == 1 && !gc.flags.intersects(grid_flag::PADDING)).then(|| gc.data.data[0])
    })
    .flatten()
}

fn window_copy_cmd_previous_matching_bracket(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let id = cs.id;
    let mut found: u8 = b'\0';

    'outer: for _ in 0..cs.prefix {
        // Get cursor position and line length.
        let v = window_copy_view(id);
        let mut px = v.cx;
        let mut py = v.line;
        let mut xx = window_copy_find_length(id, py);
        if xx == 0 {
            break;
        }

        // Get the current character. If not on a bracket, try the
        // previous. If still not, then behave like previous-word.
        let mut tried = false;
        loop {
            let cp = window_copy_cell_byte(id, px, py).and_then(|byte| {
                found = byte;
                WINDOW_COPY_BRACKETS_CLOSE.iter().position(|&b| b == byte)
            });
            let Some(cp) = cp else {
                if window_copy_with(id, |data, _| data.modekeys) == Some(modekey::MODEKEY_EMACS) {
                    if !tried && px > 0 {
                        px -= 1;
                        tried = true;
                        continue;
                    }
                    window_copy_cursor_move(
                        id,
                        CursorMove::PreviousWord {
                            separators: &WINDOW_COPY_BRACKETS_CLOSE[..3],
                            already: true,
                        },
                        0,
                    );
                }

                continue 'outer;
            };
            let start = WINDOW_COPY_BRACKETS_OPEN[cp];

            // Walk backward until the matching bracket is reached.
            let mut n: u32 = 1;
            let mut failed = false;
            loop {
                if px == 0 {
                    if py == 0 {
                        failed = true;
                        break;
                    }
                    loop {
                        py -= 1;
                        xx = window_copy_find_length(id, py);
                        if !(xx == 0 && py > 0) {
                            break;
                        }
                    }
                    if xx == 0 && py == 0 {
                        failed = true;
                        break;
                    }
                    px = xx - 1;
                } else {
                    px -= 1;
                }

                if let Some(byte) = window_copy_cell_byte(id, px, py) {
                    if byte == found {
                        n += 1;
                    } else if byte == start {
                        n -= 1;
                    }
                }
                if n == 0 {
                    break;
                }
            }

            // Move the cursor to the found location if any.
            if !failed {
                window_copy_scroll_to(id, px, py, false);
            }
            break;
        }
    }

    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_matching_bracket(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    let mut found = b'\0';

    'outer: for _ in 0..cs.prefix {
        // Get cursor position and line length.
        let v = window_copy_view(id);
        let mut px = v.cx;
        let mut py = v.line;
        let mut xx = window_copy_find_length(id, py);
        let yy = window_copy_with(id, |_, gd| gd.hsize + gd.sy - 1).unwrap_or(0);
        if xx == 0 {
            break;
        }

        // Get the current character. If not on a bracket, try the
        // next. If still not, then behave like next-word.
        let mut tried = false;
        loop {
            let mut cp = None;
            if let Some(byte) = window_copy_cell_byte(id, px, py) {
                found = byte;

                // In vi mode, attempt to move to previous bracket if a
                // closing bracket is found first. If this fails,
                // return to the original cursor position.
                cp = WINDOW_COPY_BRACKETS_CLOSE.iter().position(|&b| b == byte);
                if cp.is_some()
                    && window_copy_with(id, |data, _| data.modekeys) == Some(modekey::MODEKEY_VI)
                {
                    let sx = v.cx;
                    let sy = v.line;

                    window_copy_scroll_to(id, px, py, false);
                    window_copy_cmd_previous_matching_bracket(cs);

                    let v = window_copy_view(id);
                    px = v.cx;
                    py = v.line;
                    if window_copy_cell_byte(id, px, py)
                        .is_some_and(|byte| WINDOW_COPY_BRACKETS_CLOSE.contains(&byte))
                    {
                        window_copy_scroll_to(id, sx, sy, false);
                    }
                    break;
                }

                cp = WINDOW_COPY_BRACKETS_OPEN.iter().position(|&b| b == byte);
            }
            let Some(cp) = cp else {
                if window_copy_with(id, |data, _| data.modekeys) == Some(modekey::MODEKEY_EMACS) {
                    if !tried && px <= xx {
                        px += 1;
                        tried = true;
                        continue;
                    }
                    window_copy_cursor_move(
                        id,
                        CursorMove::NextWordEnd(&WINDOW_COPY_BRACKETS_OPEN[..3]),
                        0,
                    );
                    continue 'outer;
                }
                // For vi, continue searching for bracket until EOL.
                if px > xx {
                    if py == yy {
                        continue 'outer;
                    }
                    // The text goes on in the next line only if this line is wrapped and not
                    // longer than the grid is wide.
                    let wraps = window_copy_with(id, |_, gd| {
                        grid_peek_line(gd, py).is_some_and(|gl| {
                            gl.flags.intersects(grid_line_flag::WRAPPED)
                                && u32::from(gl.cellsize) <= gd.sx
                        })
                    });
                    if wraps != Some(true) {
                        continue 'outer;
                    }
                    px = 0;
                    py += 1;
                    xx = window_copy_find_length(id, py);
                } else {
                    px += 1;
                }
                continue;
            };
            let end = WINDOW_COPY_BRACKETS_CLOSE[cp];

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
                    xx = window_copy_find_length(id, py);
                } else {
                    px += 1;
                }

                if let Some(byte) = window_copy_cell_byte(id, px, py) {
                    if byte == found {
                        n += 1;
                    } else if byte == end {
                        n -= 1;
                    }
                }
                if n == 0 {
                    break;
                }
            }

            // Move the cursor to the found location if any.
            if !failed {
                window_copy_scroll_to(id, px, py, false);
            }
            break;
        }
    }

    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_paragraph(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        let Some((ox, oy)) = window_copy_with(cs.id, |data, gd| data.next_paragraph_pos(gd)) else {
            break;
        };
        window_copy_scroll_to(cs.id, ox, oy, false);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_space(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    cs.move_cursor(CursorMove::NextWord(b""));
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_space_end(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    cs.move_cursor(CursorMove::NextWordEnd(b""));
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_word(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let separators = cs.word_separators();
    cs.move_cursor(CursorMove::NextWord(&separators));
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_word_end(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let separators = cs.word_separators();
    cs.move_cursor(CursorMove::NextWordEnd(&separators));
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_other_end(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.selflag = selflag::SEL_CHAR);
    if !cs.prefix.is_multiple_of(2) {
        window_copy_other_end(cs.id);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_selection_mode(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    let arg = cs.wargs.string(0).map(CStr::to_bytes);
    let is = |name: &str| arg.is_some_and(|a| a.eq_ignore_ascii_case(name.as_bytes()));

    if arg.is_none() || is("char") || is("c") {
        window_copy_with(id, |data, _| data.selflag = selflag::SEL_CHAR);
    } else if is("word") || is("w") {
        let separators = cs.word_separators();
        window_copy_with(id, |data, _| {
            data.set_separators_bytes(&separators);
            data.selflag = selflag::SEL_WORD;
        });
    } else if is("line") || is("l") {
        window_copy_with(id, |data, _| data.selflag = selflag::SEL_LINE);
    } else {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }

    // Set up the reset positions that select-word and select-line set up, also when the mode of
    // an existing selection changes.
    let vi = window_copy_vi(id);
    let Some(Some((sx, sy, ex, ey, before, dragging, words))) = window_copy_with(id, |data, gd| {
        if data.selflag == selflag::SEL_CHAR {
            return None;
        }
        data.screen.sel.as_ref()?;
        let words = data.selflag == selflag::SEL_WORD;

        let (fx, fy) = if data.cursordrag == cursordrag::CURSORDRAG_SEL {
            (data.endselx, data.endsely)
        } else {
            (data.selx, data.sely)
        };

        let (mut sx, mut sy, mut ex, mut ey) = (data.selx, data.sely, data.endselx, data.endsely);
        if ey < sy || (ey == sy && ex < sx) {
            std::mem::swap(&mut sx, &mut ex);
            std::mem::swap(&mut sy, &mut ey);
        }
        let mut gr = grid_reader::new(gd, sx, sy);
        if words {
            gr.cursor_previous_word(data.separators_bytes(), 0, true);
        } else {
            gr.cursor_start_of_line(1);
        }
        (sx, sy) = gr.get_cursor();
        let mut gr = grid_reader::new(gd, ex, ey);
        if words {
            gr.cursor_next_word_end(data.separators_bytes());
            if vi {
                gr.cursor_left(1);
            }
        } else {
            gr.cursor_end_of_line(1, 0);
        }
        (ex, ey) = gr.get_cursor();

        data.rectflag = false;
        data.selx = sx;
        data.selrx = sx;
        data.sely = sy;
        data.selry = sy;
        data.endselx = ex;
        data.endselrx = ex;
        data.endsely = ey;
        data.endselry = ey;

        let x = data.cx;
        let y = gd.hsize + data.cy - data.oy;
        data.dx = fx;
        data.dy = fy;
        let dragging = data.cursordrag != cursordrag::CURSORDRAG_NONE;
        let before = dragging && (y < fy || (y == fy && x < fx));
        if before {
            data.lineflag = line_sel::LINE_SEL_RIGHT_LEFT;
            data.cursordrag = cursordrag::CURSORDRAG_SEL;
        } else {
            data.lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
            if dragging {
                data.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
            }
        }
        Some((sx, sy, ex, ey, before, dragging, words))
    }) else {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    };

    if before {
        window_copy_scroll_to(id, sx, sy, true);
    } else if dragging {
        let x = if words {
            ex
        } else {
            window_copy_cursor_limit(id, ey, false)
        };
        window_copy_scroll_to(id, x, ey, true);
    }
    let not_dragging =
        window_copy_with(id, |data, _| data.cursordrag == cursordrag::CURSORDRAG_NONE);
    if words {
        window_copy_set_selection(id, 0, 1);
    } else if not_dragging == Some(true) {
        window_copy_set_selection(id, 0, 0);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_page_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pages_down(cs, false, false)
}

fn window_copy_cmd_page_down_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pages_down(cs, false, true)
}

fn window_copy_cmd_page_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pages_up(cs, false)
}

fn window_copy_cmd_previous_paragraph(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        let Some(oy) = window_copy_with(cs.id, |data, gd| data.previous_paragraph_line(gd)) else {
            break;
        };
        window_copy_scroll_to(cs.id, 0, oy, false);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_previous_space(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    cs.move_cursor(CursorMove::PreviousWord {
        separators: b"",
        already: true,
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_previous_word(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let separators = cs.word_separators();
    cs.move_cursor(CursorMove::PreviousWord {
        separators: &separators,
        already: true,
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_rectangle_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.lineflag = line_sel::LINE_SEL_NONE);
    window_copy_rectangle_set(cs.id, true);

    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_rectangle_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.lineflag = line_sel::LINE_SEL_NONE);
    window_copy_rectangle_set(cs.id, false);

    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_rectangle_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let rectflag = window_copy_with(cs.id, |data, _| {
        data.lineflag = line_sel::LINE_SEL_NONE;
        data.rectflag
    });
    window_copy_rectangle_set(cs.id, rectflag == Some(false));

    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_scroll_exit_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.scroll_exit = true);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_scroll_exit_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.scroll_exit = false);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_scroll_exit_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| data.scroll_exit = !data.scroll_exit);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// With a selection but no active drag, a scroll command only scrolls the view: forget the drag and
/// the line selection, and give true.
fn window_copy_scroll_selection_only(cs: &window_copy_cmd_state) -> bool {
    let dragging = cs.dragging();
    window_copy_with(cs.id, |data, _| {
        let only = data.screen.sel.is_some() && !dragging;
        if only {
            data.cursordrag = cursordrag::CURSORDRAG_NONE;
            data.lineflag = line_sel::LINE_SEL_NONE;
        }
        only
    }) == Some(true)
}

fn window_copy_cmd_scroll_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;

    // If at the bottom and scroll_exit is active with no selection, cancel/exit copy-mode.
    // Otherwise nothing can change, so return WINDOW_COPY_CMD_NOTHING.
    let Some((oy, scroll_exit, no_selection)) = window_copy_with(id, |data, _| {
        (data.oy, data.scroll_exit, data.screen.sel.is_none())
    }) else {
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    };
    if oy == 0 {
        if scroll_exit && no_selection {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }

    // With a selection but no active drag, only scroll the view.
    if window_copy_scroll_selection_only(cs) {
        // Move down in the history.
        window_copy_scroll_up(id, cs.prefix);
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }

    for _ in 0..cs.prefix {
        window_copy_cursor_down(id, 1);
    }
    let exit = window_copy_with(id, |data, _| {
        data.scroll_exit && data.oy == 0 && data.screen.sel.is_none()
    });
    if exit == Some(true) {
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    } else {
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_scroll_down_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let id = cs.id;

    // With a selection but no active drag, only scroll the view.
    if window_copy_scroll_selection_only(cs) {
        // Move down in the history.
        window_copy_scroll_up(id, cs.prefix);
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }

    for _ in 0..cs.prefix {
        window_copy_cursor_down(id, 1);
    }
    if window_copy_view(id).oy == 0 {
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    } else {
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_scroll_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;

    // If at the top, nothing can change, so return WINDOW_COPY_CMD_NOTHING and do not repaint
    // anything.
    if window_copy_with(id, |data, gd| data.oy == gd.hsize) != Some(false) {
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }

    // With a selection but no active drag, only scroll the view.
    if window_copy_scroll_selection_only(cs) {
        // Move up in the history.
        window_copy_scroll_down(id, cs.prefix);
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }

    for _ in 0..cs.prefix {
        window_copy_cursor_up(id, 1);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// Search `prefix` times, up or down, with the search expression of the last search (the
/// expression is read again for each search).
fn window_copy_search_prefix(cs: &window_copy_cmd_state, up: bool) {
    for _ in 0..cs.prefix {
        let regex = window_copy_with(cs.id, |data, _| data.searchregex).unwrap_or(0);
        if up {
            window_copy_search_up(cs.id, regex);
        } else {
            window_copy_search_down(cs.id, regex);
        }
    }
}

fn window_copy_cmd_search_again(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    match window_copy_with(cs.id, |data, _| data.searchtype) {
        Some(window_copy::WINDOW_COPY_SEARCHUP) => window_copy_search_prefix(cs, true),
        Some(window_copy::WINDOW_COPY_SEARCHDOWN) => window_copy_search_prefix(cs, false),
        _ => (),
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_search_reverse(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    match window_copy_with(cs.id, |data, _| data.searchtype) {
        Some(window_copy::WINDOW_COPY_SEARCHUP) => window_copy_search_prefix(cs, false),
        Some(window_copy::WINDOW_COPY_SEARCHDOWN) => window_copy_search_prefix(cs, true),
        _ => (),
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_select_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;

    window_copy_with(id, |data, gd| {
        data.lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        data.rectflag = false;
        data.selflag = selflag::SEL_LINE;
        data.dx = data.cx;
        data.dy = gd.hsize + data.cy - data.oy;
    });

    window_copy_cursor_move(id, CursorMove::StartOfLine, 0);
    window_copy_with(id, |data, gd| {
        data.selrx = data.cx;
        data.selry = gd.hsize + data.cy - data.oy;
        data.endselry = data.selry;
    });
    window_copy_start_selection(id);
    window_copy_cursor_move(id, CursorMove::EndOfLine, 0);
    let endselry = window_copy_view(id).line;
    let endselrx = window_copy_find_length(id, endselry);
    window_copy_with(id, |data, _| {
        data.endselry = endselry;
        data.endselrx = endselrx;
    });
    for _ in 1..cs.prefix {
        window_copy_cursor_down(id, 0);
        window_copy_cursor_move(id, CursorMove::EndOfLine, 0);
    }

    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_select_word(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    let separators = cs.word_separators();

    window_copy_with(id, |data, gd| {
        data.lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        data.rectflag = false;
        data.selflag = selflag::SEL_WORD;
        data.dx = data.cx;
        data.dy = gd.hsize + data.cy - data.oy;

        data.set_separators_bytes(&separators);
    });
    window_copy_cursor_move(
        id,
        CursorMove::PreviousWord {
            separators: &separators,
            already: false,
        },
        0,
    );
    let v = window_copy_view(id);
    let (px, py) = (v.cx, v.line);
    window_copy_with(id, |data, _| {
        data.selrx = px;
        data.selry = py;
    });
    window_copy_start_selection(id);

    // Handle single character words.
    let mut nextx = px + 1;
    let mut nexty = py;
    let (wrapped, sx) = window_copy_with(id, |_, gd| (window_copy_line_wrapped(gd, nexty), gd.sx))
        .unwrap_or_default();
    if wrapped && nextx >= sx {
        nextx = 0;
        nexty += 1;
    }
    if px >= window_copy_find_length(id, py) || !window_copy_in_set(id, nextx, nexty, WHITESPACE) {
        window_copy_cursor_move(id, CursorMove::NextWordEnd(&separators), 1);
    } else {
        window_copy_update_cursor(id, px, window_copy_view(id).cy);
        if window_copy_update_selection(id, 1, 1) != 0 {
            window_copy_redraw_lines(id, window_copy_view(id).cy, 1);
        }
    }
    window_copy_with(id, |data, gd| {
        data.endselrx = data.cx;
        data.endselry = gd.hsize + data.cy - data.oy;
        if data.dy > data.endselry {
            data.dy = data.endselry;
            data.dx = data.endselrx;
        } else if data.dx > data.endselrx {
            data.dx = data.endselrx;
        }
    });

    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_set_mark(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, gd| {
        data.mx = data.cx;
        data.my = gd.hsize + data.cy - data.oy;
        data.showmark = 1;
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_start_of_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cursor_move(cs.id, CursorMove::StartOfLine, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_top_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| {
        data.cx = 0;
        data.cy = 0;
    });

    window_copy_update_selection(cs.id, 1, 0);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_copy_pipe_no_clear(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let set_paste = !cs.wargs.has(b'P');
    let set_clip = !cs.wargs.has(b'C');
    let prefix = cs.wargs.string(1).map(|arg| window_copy_expand(cs, arg));
    let command = cs
        .wargs
        .string(0)
        .filter(|arg| cs.s.is_some() && !arg.is_empty())
        .map(|arg| window_copy_expand(cs, arg));

    window_copy_copy_pipe(
        cs.id,
        cs.s,
        prefix.as_deref(),
        command.as_deref(),
        set_paste,
        set_clip,
    );
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_copy_pipe(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_copy_pipe_no_clear(cs);
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_copy_pipe_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_copy_pipe_no_clear(cs);
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

fn window_copy_cmd_pipe_no_clear(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let command = cs
        .wargs
        .string(0)
        .filter(|arg| cs.s.is_some() && !arg.is_empty())
        .map(|arg| window_copy_expand(cs, arg));

    window_copy_pipe_run(cs.id, cs.s, command.as_deref());
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_pipe(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pipe_no_clear(cs);
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_pipe_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_pipe_no_clear(cs);
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

fn window_copy_cmd_goto_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    if let Some(arg) = cs.wargs.string(0)
        && !arg.is_empty()
        && let Some(lineno) = arg
            .to_str()
            .ok()
            .and_then(|s| strtonum_(s, -1, i32::MAX).ok())
    {
        let absolute = window_copy_line_number_is_absolute(id);
        window_copy_with(id, |data, gd| data.goto_line(gd.hsize, absolute, lineno));

        window_copy_update_selection(id, 1, 0);
        window_copy_redraw_screen(id);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// The jump commands: remember the character of the argument and the kind of jump, and jump as
/// many times as the prefix says.
fn window_copy_cmd_jump(
    cs: &window_copy_cmd_state,
    jumptype: window_copy,
    mv: CursorMove,
) -> window_copy_cmd_action {
    if let Some(arg) = cs.wargs.string(0)
        && !arg.is_empty()
    {
        // The characters of the argument, and an item of size 0 at the end.
        let mut jumpchar = utf8_from_bytes(arg.to_bytes());
        jumpchar.push(utf8_data::default());
        window_copy_with(cs.id, |data, _| {
            data.jumptype = jumptype;
            data.jumpchar = Some(jumpchar);
        });
        cs.move_cursor(mv);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_jump_backward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_jump(
        cs,
        window_copy::WINDOW_COPY_JUMPBACKWARD,
        CursorMove::JumpBack,
    )
}

fn window_copy_cmd_jump_forward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_jump(cs, window_copy::WINDOW_COPY_JUMPFORWARD, CursorMove::Jump)
}

fn window_copy_cmd_jump_to_backward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_jump(
        cs,
        window_copy::WINDOW_COPY_JUMPTOBACKWARD,
        CursorMove::JumpToBack,
    )
}

fn window_copy_cmd_jump_to_forward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_jump(
        cs,
        window_copy::WINDOW_COPY_JUMPTOFORWARD,
        CursorMove::JumpTo,
    )
}

fn window_copy_cmd_jump_to_mark(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_jump_to_mark(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_next_prompt(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        window_copy_cursor_prompt(cs.id, 1, cs.wargs.has(b'o'));
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_previous_prompt(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    for _ in 0..cs.prefix {
        window_copy_cursor_prompt(cs.id, 0, cs.wargs.has(b'o'));
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// The search commands that take a search string: expand the string, and search `prefix` times
/// (up or down, with a regular expression or with text).
fn window_copy_cmd_search(
    cs: &mut window_copy_cmd_state,
    searchtype: window_copy,
    regex: i32,
) -> window_copy_cmd_action {
    if !window_copy_expand_search_string(cs) {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }

    let has_string = window_copy_with(cs.id, |data, _| {
        let has_string = data.searchstr.is_some();
        if has_string {
            data.searchtype = searchtype;
            data.searchregex = regex;
            data.timeout = 0;
        }
        has_string
    });
    if has_string == Some(true) {
        for _ in 0..cs.prefix {
            if searchtype == window_copy::WINDOW_COPY_SEARCHUP {
                window_copy_search_up(cs.id, regex);
            } else {
                window_copy_search_down(cs.id, regex);
            }
        }
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_search_backward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_search(cs, window_copy::WINDOW_COPY_SEARCHUP, 1)
}

fn window_copy_cmd_search_backward_text(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_search(cs, window_copy::WINDOW_COPY_SEARCHUP, 0)
}

fn window_copy_cmd_search_forward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_search(cs, window_copy::WINDOW_COPY_SEARCHDOWN, 1)
}

fn window_copy_cmd_search_forward_text(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_search(cs, window_copy::WINDOW_COPY_SEARCHDOWN, 0)
}

/// The incremental search commands. The argument is a prefix character and the search string:
/// `=` searches in the direction of the command (up for the backward one), `-` up and `+` down.
fn window_copy_cmd_search_incremental(
    cs: &mut window_copy_cmd_state,
    forward: bool,
    regex: i32,
) -> window_copy_cmd_action {
    let id = cs.id;
    let arg = cs.wargs.string(0).map_or(&b""[..], CStr::to_bytes);
    // C reads the byte after the end of an empty argument. It has no prefix, and it does not clear
    // the search (copy-mode-search-forms.sh pins this, as the build before this change did).
    let (prefix, rest) = arg
        .split_first()
        .map_or((b'\0', &b""[..]), |(&prefix, rest)| (prefix, rest));
    let mut action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;

    // With emacs keys a search that finds nothing leaves the cursor and the view here.
    let saved = if window_copy_emacs(id) {
        window_copy_with(id, |data, _| (data.cx, data.cy, data.oy))
    } else {
        None
    };

    let reset = window_copy_with(id, |data, _| {
        data.timeout = 0;

        if data.searchx == -1 || data.searchy == -1 {
            data.searchx = data.cx as i32;
            data.searchy = data.cy as i32;
            data.searcho = data.oy as i32;
            false
        } else if data
            .searchstr
            .as_deref()
            .is_some_and(|ss| ss.to_bytes() != rest)
        {
            data.cx = data.searchx as u32;
            data.cy = data.searchy as u32;
            data.oy = data.searcho as u32;
            true
        } else {
            false
        }
    });
    if reset == Some(true) {
        let limit = window_copy_cursor_limit(id, window_copy_view(id).line, false);
        window_copy_with(id, |data, _| data.cx = data.cx.min(limit));
        action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    if !arg.is_empty() && rest.is_empty() {
        window_copy_clear_marks(id);
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    let up = match prefix {
        b'=' => !forward,
        b'-' => true,
        b'+' => false,
        _ => return action,
    };
    window_copy_with(id, |data, _| {
        data.searchtype = if up {
            window_copy::WINDOW_COPY_SEARCHUP
        } else {
            window_copy::WINDOW_COPY_SEARCHDOWN
        };
        data.searchregex = regex;
        data.set_searchstr_bytes(rest);
    });
    let found = if up {
        window_copy_search_up(id, regex)
    } else {
        window_copy_search_down(id, regex)
    };
    if !found {
        if let Some((cx, cy, oy)) = saved {
            let moved = window_copy_with(id, |data, _| {
                let moved = data.oy != oy;
                (data.cx, data.cy, data.oy) = (cx, cy, oy);
                moved
            });
            if moved == Some(true) {
                window_copy_search_marks(id, regex, 1);
            }
        }
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    action
}

/// Forget where the last incremental search started: the next one starts at the cursor.
fn window_copy_cmd_search_reset(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_with(cs.id, |data, _| {
        data.searchx = -1;
        data.searchy = -1;
    });
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_search_backward_incremental(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_cmd_search_incremental(cs, false, 0)
}

fn window_copy_cmd_search_forward_incremental(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_cmd_search_incremental(cs, true, 0)
}

fn window_copy_cmd_search_backward_incremental_regex(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_cmd_search_incremental(cs, false, 1)
}

fn window_copy_cmd_search_forward_incremental_regex(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    window_copy_cmd_search_incremental(cs, true, 1)
}

/// Reconcile the backing screen with the live pane, incrementally if possible and otherwise by
/// recloning, then reposition the view. When following, jump to the bottom so new output stays
/// visible; otherwise keep the same lines on screen. Driven by the automatic refresh timer.
fn window_copy_do_refresh(id: ModeId, follow: bool) {
    // The scopes run no server code: they copy the lines of the pane and change the data.
    let Some(Some(oy_from_top)) = window_copy_with_source(id, |base, own_pane| {
        window_copy_with_data(id, |data| {
            if data.oy > data.backing.hsize() {
                data.oy = data.backing.hsize();
            }
            let oy_from_top = data.backing.hsize() - data.oy;

            if !window_copy_sync_backing(data, base, own_pane) {
                screen_free(&mut data.backing);
                data.backing = window_copy_clone_screen(base, &data.screen, None, !own_pane);
            }
            oy_from_top
        })
    }) else {
        return;
    };

    if follow {
        let Some(cy) = window_copy_with_data(id, |data| {
            data.cy = data.screen.size_y() - 1;
            data.cy
        }) else {
            return;
        };
        let hsize = window_copy_with_data(id, |data| data.backing.hsize()).unwrap_or(0);
        let cx = window_copy_cursor_limit(id, hsize + cy, false);
        window_copy_with_data(id, |data| {
            data.cx = cx;
            data.oy = 0;
        });
    } else {
        window_copy_with_data(id, |data| {
            if oy_from_top <= data.backing.hsize() {
                data.oy = data.backing.hsize() - oy_from_top;
            } else {
                data.cy = 0;
                data.oy = data.backing.hsize();
            }
        });
    }

    window_copy_with_source(id, |base, _| {
        window_copy_with_data(id, |data| window_copy_sync_snapshot(data, base.grid()))
    });
    window_copy_size_changed(id);
}

fn window_copy_refresh_arm(id: ModeId) {
    let tv = libc::timeval {
        tv_sec: 0,
        tv_usec: WINDOW_COPY_REFRESH_INTERVAL,
    };

    window_copy_with(id, |data, _| {
        if data.refresh_active {
            data.refresh_timer.add(Some(&tv));
        }
    });
}

/// The timer of the refresh of the copy of the pane. A mode that is gone does nothing.
extern "C-unwind" fn window_copy_refresh_timer(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let id = id_from_bits(arg);
    if !window_mode_entry_exists(id) {
        return;
    }
    let Some(pane) = window_copy_pane_id(id) else {
        return;
    };

    if window_pane_mode_first_id(pane) != Some(id) {
        return;
    }
    let unseen = with_state(|st| {
        st.panes.with_any(pane, |p| {
            p.flags.intersects(window_pane_flags::PANE_UNSEENCHANGES)
        })
    })
    .unwrap_or(false);

    // Skip the refresh while a selection is being made, otherwise it would move; only follow
    // new output if the cursor is still at the bottom.
    let due = window_copy_with_data(id, |data| {
        data.refresh_active
            .then(|| data.refresh_due(unseen).then(|| data.refresh_follows()))
    })
    .flatten();
    let Some(due) = due else {
        return;
    };
    if let Some(follow) = due {
        // The terminal gets the new lines at the redraw of the pane.
        window_pane_set_flags_id(pane, window_pane_flags::PANE_REDRAW);
        window_copy_do_refresh(id, follow);
        window_copy_redraw_screen(id);
        window_pane_clear_flags_id(pane, window_pane_flags::PANE_UNSEENCHANGES);
    }

    window_copy_refresh_arm(id);
}

/// Is the mode a view of another pane (`copy-mode -s`)? The source of such a mode may disappear
/// and its changes are not tracked on this pane, so it does not refresh.
fn window_copy_is_other_pane(id: ModeId) -> bool {
    with_state(|st| st.modes.with_any(id, window_mode_entry::shows_other_pane)) == Some(true)
}

fn window_copy_refresh_allowed(id: ModeId) -> bool {
    let other = window_copy_is_other_pane(id);
    window_copy_with(id, |data, _| data.refresh_allowed(other)) == Some(true)
}

fn window_copy_refresh_start(id: ModeId) {
    let other = window_copy_is_other_pane(id);
    let start = window_copy_with(id, |data, _| {
        if !data.refresh_allowed(other) || data.refresh_active {
            return false;
        }
        data.refresh_active = true;
        true
    });
    if start == Some(true) {
        window_copy_refresh_arm(id);
    }
}

fn window_copy_refresh_stop(id: ModeId) {
    window_copy_with(id, |data, _| {
        data.refresh_active = false;
        data.refresh_timer.del();
    });
}

fn window_copy_cmd_refresh_now(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    if !window_copy_refresh_allowed(id) {
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }

    let follow = window_copy_with(id, |data, _| data.refresh_follows()) == Some(true);
    if window_copy_entry_exists(id) {
        window_copy_do_refresh(id, follow);
    }
    window_pane_clear_flags_id(cs.pane, window_pane_flags::PANE_UNSEENCHANGES);

    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_refresh_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_refresh_start(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_refresh_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_refresh_stop(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_refresh_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    if window_copy_with(cs.id, |data, _| data.refresh_active) == Some(true) {
        window_copy_refresh_stop(cs.id);
    } else {
        window_copy_refresh_start(cs.id);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

/// Put the cursor line in the middle of the pane, then at the top, then at the bottom.
fn window_copy_cmd_recentre_top_bottom(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    #[derive(Copy, Clone)]
    enum target {
        Middle,
        Top,
        Bottom,
    }

    let id = cs.id;
    let Some((cy, sy, oy, target)) = window_copy_with(id, |data, gd| {
        let cy = data.cy;
        let sy = data.screen.grid().sy - 1;

        let backing_row = gd.hsize.wrapping_add(cy).wrapping_sub(data.oy);
        if data.recentre_line != backing_row {
            data.recentre_state = recentre_state::RECENTRE_MIDDLE;
            data.recentre_line = backing_row;
        }

        let target = match data.recentre_state {
            recentre_state::RECENTRE_MIDDLE => {
                data.recentre_state = recentre_state::RECENTRE_TOP;
                target::Middle
            }
            recentre_state::RECENTRE_TOP => {
                data.recentre_state = recentre_state::RECENTRE_BOTTOM;
                target::Top
            }
            recentre_state::RECENTRE_BOTTOM => {
                data.recentre_state = recentre_state::RECENTRE_MIDDLE;
                target::Bottom
            }
        };
        (cy, sy, data.oy, target)
    }) else {
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    };
    let sm = sy / 2;

    // The sums wrap as in C: the offset gets smaller when the window scrolls up.
    match target {
        target::Middle => {
            if cy < sm {
                window_copy_scroll_down(id, sm - cy);
            } else if cy > sm {
                window_copy_scroll_up(id, cy - sm);
            }
            window_copy_with(id, |data, _| {
                if data.oy != oy {
                    data.cy = cy.wrapping_add(data.oy.wrapping_sub(oy));
                }
            });
        }
        target::Top => {
            window_copy_scroll_up(id, cy);
            window_copy_with(id, |data, _| {
                data.cy = cy.wrapping_sub(oy.wrapping_sub(data.oy));
            });
        }
        target::Bottom => {
            window_copy_scroll_down(id, sy - cy);
            window_copy_with(id, |data, _| {
                data.cy = cy.wrapping_add(data.oy.wrapping_sub(oy));
            });
        }
    }
    window_copy_update_selection_view(id, 0, 0);

    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

#[repr(C)]
struct window_copy_cmd_table_entry {
    command: &'static str,
    args: args_parse,
    clear: window_copy_cmd_clear,
    f: fn(&mut window_copy_cmd_state) -> window_copy_cmd_action,
}

/// The commands a read-only client may not use (C 3.8 has a flag for the others in its table):
/// copying, pipes, selections, jumps, searches and the scroll exit switches.
const WINDOW_COPY_CMD_NOT_READONLY: [&str; 56] = [
    "append-selection",
    "append-selection-and-cancel",
    "copy-output",
    "copy-pipe-output",
    "open-output",
    "open-selection",
    "pipe-output",
    "pipe-selection",
    "select-output",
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
    "search-backward-incremental-regex",
    "search-forward",
    "search-forward-text",
    "search-forward-incremental",
    "search-forward-incremental-regex",
    "search-reset",
    "search-reverse",
    "select-line",
    "select-word",
    "selection-mode",
    "stop-selection",
];

static WINDOW_COPY_CMD_TABLE: [window_copy_cmd_table_entry; 112] = [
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
        command: "copy-pipe-output",
        args: args_parse::new("aCP", 0, 2, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_pipe_output,
    },
    window_copy_cmd_table_entry {
        command: "copy-output",
        args: args_parse::new("aCP", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_copy_output,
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
        command: "keep-column-on",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_keep_column_on,
    },
    window_copy_cmd_table_entry {
        command: "keep-column-off",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_keep_column_off,
    },
    window_copy_cmd_table_entry {
        command: "keep-column-toggle",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_keep_column_toggle,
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
        command: "open-output",
        args: args_parse::new("a", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_open_output,
    },
    window_copy_cmd_table_entry {
        command: "open-selection",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_open_selection,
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
        command: "pipe-output",
        args: args_parse::new("a", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_pipe_output,
    },
    window_copy_cmd_table_entry {
        command: "pipe-selection",
        args: args_parse::new("", 0, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_pipe,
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
        command: "search-backward-incremental-regex",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_backward_incremental_regex,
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
        command: "search-forward-incremental-regex",
        args: args_parse::new("", 1, 1, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_forward_incremental_regex,
    },
    window_copy_cmd_table_entry {
        command: "search-reset",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: window_copy_cmd_search_reset,
    },
    window_copy_cmd_table_entry {
        command: "search-reverse",
        args: args_parse::new("", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_search_reverse,
    },
    window_copy_cmd_table_entry {
        command: "select-output",
        args: args_parse::new("a", 0, 0, None),
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: window_copy_cmd_select_output,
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

/// Run a command of copy mode or of view mode (`send-keys -X`).
fn window_copy_mode_command(
    id: ModeId,
    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    args: &args,
    m: Option<&mouse_event>,
) {
    if !window_mode_entry_exists(id) {
        return;
    }
    let Some(command) = args.string(0) else {
        return;
    };
    let Some(pane) = window_copy_pane_id(id) else {
        return;
    };
    let mut clear = window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER;

    if let Some(m) = m
        && m.valid
        && !MOUSE_WHEEL(m.b)
    {
        window_copy_move_mouse(m);
    }

    let mut action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    for window_copy_cmd_table_i in &WINDOW_COPY_CMD_TABLE {
        if command.to_bytes() == window_copy_cmd_table_i.command.as_bytes() {
            let readonly = c.is_some_and(|c| {
                with_state(|st| {
                    st.clients
                        .with_any(c, |cl| cl.flags.intersects(client_flag::READONLY))
                })
                .unwrap_or(false)
            });
            if readonly && WINDOW_COPY_CMD_NOT_READONLY.contains(&window_copy_cmd_table_i.command) {
                status_message_set_id(c, -1, 1, false, false, b"client is read-only");
                return;
            }

            let Ok(wargs) = args_parse(&window_copy_cmd_table_i.args, args.values()) else {
                break;
            };
            let mut cs = window_copy_cmd_state {
                id,
                pane,
                prefix: with_state(|st| st.modes.with_any(id, |wme| wme.prefix)).unwrap_or(1),
                args,
                wargs: &wargs,
                m,
                c,
                s,
                wl,
            };

            clear = window_copy_cmd_table_i.clear;
            action = (window_copy_cmd_table_i.f)(&mut cs);
            break;
        }
    }

    if !command.to_bytes().starts_with(b"search-")
        && window_copy_with_data(id, |data| data.searchmark.is_some()) == Some(true)
    {
        if clear == window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY && window_copy_vi(id) {
            clear = window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER;
        }
        if clear != window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER {
            window_copy_clear_marks(id);
            window_copy_with_data(id, |data| {
                data.searchx = -1;
                data.searchy = -1;
            });
        }
        if action == window_copy_cmd_action::WINDOW_COPY_CMD_MOVE {
            action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
    }
    with_state(|st| st.modes.with_mut_any(id, |wme| wme.prefix = 1));

    if action == window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL {
        window_pane_reset_mode_id(pane);
    } else if action == window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW {
        window_copy_redraw_screen(id);
    } else if action == window_copy_cmd_action::WINDOW_COPY_CMD_MOVE {
        // If the cursor moves or a similar trivial change is made, only redraw the first line
        // to update the indicator.
        window_copy_redraw_lines(id, 0, 1);
    }
}

pub fn window_copy_scroll_to(id: ModeId, px: u32, py: u32, no_redraw: bool) {
    let Some(wp) = window_copy_pane_id(id) else {
        return;
    };
    let Some(old_oy) = window_copy_with(id, |data, gd| {
        let old_oy = data.oy;
        data.goto_position(gd, px, py);
        old_oy
    }) else {
        return;
    };

    if !no_redraw {
        window_copy_refresh_marks(id);
    }
    window_copy_update_selection(id, 1, 0);
    if window_copy_view(id).oy != old_oy {
        window_pane_scrollbar_show_id(wp, true);
    }
    if !no_redraw {
        window_copy_redraw_screen(id);
    }
}

/// Does the cell `gc` of the grid match the cell at spx of the first line of the grid of the
/// search string? A tab of the string matches a tab cell; with `cis` an ASCII letter of the grid
/// is compared in lower case.
#[inline(always)]
fn window_copy_search_compare(gc: &grid_cell, sgd: &grid, spx: u32, cis: bool) -> bool {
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

            let matched = window_copy_search_compare(&gc, sgd, bx, cis);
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

            let matched = window_copy_search_compare(&gc, sgd, bx, cis);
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

/// Search the line py (and the lines that it wraps into) for a match of the regular expression
/// that starts at a position from first up to last. The result is the position of the match and
/// its width in cells.
fn window_copy_search_lr_regex(
    gd: &grid,
    py: u32,
    first: u32,
    last: u32,
    reg: &Regex,
) -> Option<(u32, u32)> {
    // This can happen during search if the last match was the last
    // character on a line.
    if first >= last {
        return None;
    }

    // Set flags for regex search.
    let eflags = if first != 0 { libc::REG_NOTBOL } else { 0 };

    // Need to look at the entire string.
    let (buf, mut len) = window_copy_line_text(gd, py, first);

    let m = reg.exec_flags(&buf, eflags)?[0];
    if m.rm_so == m.rm_eo {
        return None;
    }
    let (mut foundx, mut foundy) =
        window_copy_cstrtocellpos(gd, len, first, py, window_copy_text_from(&buf, m.rm_so));
    if foundy != py || foundx >= last {
        return None;
    }
    let ppx = foundx;
    len -= foundx - first;
    (foundx, foundy) = window_copy_cstrtocellpos(
        gd,
        len,
        foundx,
        foundy,
        window_copy_text_from(&buf, m.rm_eo),
    );
    let mut psx = foundx;
    while foundy > py {
        psx += gd.sx;
        foundy -= 1;
    }
    psx -= ppx;
    Some((ppx, psx))
}

/// As `window_copy_search_lr_regex`, with the last match that starts from first up to last.
fn window_copy_search_rl_regex(
    gd: &grid,
    py: u32,
    first: u32,
    last: u32,
    reg: &Regex,
) -> Option<(u32, u32)> {
    // Set flags for regex search.
    let eflags = if first != 0 { libc::REG_NOTBOL } else { 0 };

    // Need to look at the entire string.
    let (buf, len) = window_copy_line_text(gd, py, first);

    window_copy_last_regex(gd, py, first, last, len, &buf, reg, eflags)
}

/// The text of the line py from the cell first, and of the lines that it wraps into (as a C string
/// in a Vec, that ends with a NUL), with the number of cells in it.
fn window_copy_line_text(gd: &grid, py: u32, first: u32) -> (Vec<u8>, u32) {
    let mut buf = vec![0];
    window_copy_stringify(gd, py, first, gd.sx, &mut buf);
    let mut len = gd.sx - first;
    let endline = gd.hsize + gd.sy - 1;
    let mut pywrap = py;
    while pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE {
        if !window_copy_line_wrapped(gd, pywrap) {
            break;
        }
        pywrap += 1;
        window_copy_stringify(gd, pywrap, 0, gd.sx, &mut buf);
        len += gd.sx;
    }
    (buf, len)
}

/// The text of a C string in a Vec from an offset that the regular expression gave (empty if the
/// offset is outside the text).
fn window_copy_text_from(buf: &[u8], offset: libc::regoff_t) -> &[u8] {
    usize::try_from(offset)
        .ok()
        .and_then(|o| buf.get(o..))
        .unwrap_or_default()
}

/// The bytes of the text of one cell (at most one character).
struct CellBytes {
    buf: [u8; UTF8_SIZE],
    len: usize,
}

impl CellBytes {
    fn new(bytes: &[u8]) -> Self {
        let len = bytes.len().min(UTF8_SIZE);
        let mut buf = [0; UTF8_SIZE];
        buf[..len].copy_from_slice(&bytes[..len]);
        Self { buf, len }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

/// The text of the cell at px of a line: a space for a cell that is not in use, nothing for the
/// padding after a wide character.
fn window_copy_cellstring(gl: &grid_line, px: u32) -> CellBytes {
    let Some(gce) = gl.cell_entry(px) else {
        return CellBytes::new(b" ");
    };
    let flags = gce.flags();
    if flags.intersects(grid_flag::PADDING) {
        return CellBytes::new(b"");
    }
    if !flags.intersects(grid_flag::EXTENDED) {
        return CellBytes::new(&[gce.data()]);
    }
    if flags.intersects(grid_flag::TAB) {
        return CellBytes::new(b"\t");
    }

    let ud = match gl.extd_data(gce.offset()) {
        Some(uc) => utf8_to_data(uc),
        // C reads outside the extended data here.
        None => utf8_data::default(),
    };
    CellBytes::new(ud.initialized_slice())
}

/// Find last match in given range. The text `buf` is the C string of the cells from first, `len`
/// cells long. The result is the position of the match and its width in cells.
fn window_copy_last_regex(
    gd: &grid,
    py: u32,
    first: u32,
    last: u32,
    mut len: u32,
    buf: &[u8],
    reg: &Regex,
    eflags: i32,
) -> Option<(u32, u32)> {
    let mut px = 0usize;
    let mut savepx = 0;
    let mut savesx = 0;

    let mut foundx = first;
    let mut foundy = py;
    let mut oldx = first;
    while let Some(rest) = buf.get(px..)
        && let Some(m) = reg.exec_flags(rest, eflags)
    {
        let m = m[0];
        if m.rm_so == m.rm_eo {
            break;
        }
        (foundx, foundy) = window_copy_cstrtocellpos(
            gd,
            len,
            foundx,
            foundy,
            window_copy_text_from(rest, m.rm_so),
        );
        if foundy > py || foundx >= last {
            break;
        }
        len -= foundx - oldx;
        savepx = foundx;
        (foundx, foundy) = window_copy_cstrtocellpos(
            gd,
            len,
            foundx,
            foundy,
            window_copy_text_from(rest, m.rm_eo),
        );
        if foundy > py || foundx >= last {
            let mut psx = foundx;
            while foundy > py {
                psx += gd.sx;
                foundy -= 1;
            }
            psx -= savepx;
            return Some((savepx, psx));
        } else {
            savesx = foundx - savepx;
            len -= savesx;
            oldx = foundx;
        }
        px += usize::try_from(m.rm_eo).unwrap_or(0);
    }

    (savesx > 0).then_some((savepx, savesx))
}

/// Stringify line and append to input buffer: `buf` is a C string in a Vec (it ends with a NUL),
/// and the text of the cells first up to last of the line goes in the place of the NUL.
fn window_copy_stringify(gd: &grid, py: u32, first: u32, last: u32, buf: &mut Vec<u8>) {
    let Some(gl) = grid_peek_line(gd, py) else {
        return;
    };
    buf.pop();
    for ax in first..last {
        buf.extend_from_slice(window_copy_cellstring(gl, ax).as_bytes());
    }
    buf.push(0);
}

/// Map start of C string containing UTF-8 data to grid cell position: the text `text` is the end of
/// the text of `ncells` cells from px,py, and the result is the position of its first cell (one
/// past the end if it is not found).
fn window_copy_cstrtocellpos(gd: &grid, ncells: u32, px: u32, py: u32, text: &[u8]) -> (u32, u32) {
    let text = until_nul(text);

    // Populate the array of cell data.
    let mut cells: Vec<CellBytes> = Vec::new();
    let mut cx = px;
    let mut pywrap = py;
    let Some(mut gl) = grid_peek_line(gd, pywrap) else {
        return (px, py);
    };
    for _ in 0..ncells {
        cells.push(window_copy_cellstring(gl, cx));
        cx += 1;
        if cx == gd.sx {
            cx = 0;
            pywrap += 1;
            match grid_peek_line(gd, pywrap) {
                Some(next) => gl = next,
                None => break,
            }
        }
    }
    // Only the cells read are searched.
    let ncells = cells.len();

    // Locate starting cell.
    let mut cell = 0;
    while cell < ncells {
        let mut ccell = cell;
        let mut pos = 0;
        let mut matched = true;
        while ccell < ncells {
            let Some(&first) = text.get(pos) else {
                matched = false;
                break;
            };
            let d = cells[ccell].as_bytes();
            if d.len() == 1 {
                if first != d[0] {
                    matched = false;
                    break;
                }
                pos += 1;
            } else {
                let dlen = d.len().min(text.len() - pos);
                if text[pos..pos + dlen] != d[..dlen] {
                    matched = false;
                    break;
                }
                pos += dlen;
            }
            ccell += 1;
        }
        if matched {
            break;
        }
        cell += 1;
    }

    // If not found this will be one past the end.
    let mut nx = px + cell as u32;
    let mut ny = py;
    while nx >= gd.sx {
        nx -= gd.sx;
        ny += 1;
    }
    (nx, ny)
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

/// True if the text has no upper case ASCII letter and no byte of 0x80 or more (a search then
/// ignores the case). tmux 3.8 compares a `char` with `tolower` of the byte as `unsigned char`.
/// With a signed `char` (the binary on x86 64 bit) a byte of 0x80 or more is never equal, so the
/// text is not lower case, in every locale; retmux follows that binary.
fn window_copy_is_lowercase(text: &[u8]) -> bool {
    text.iter().all(|c| c.is_ascii() && !c.is_ascii_uppercase())
}

// Handle backward wrapped regex searches with overlapping matches. In this case
// find the longest overlapping match from previous wrapped lines.

fn window_copy_search_back_overlap(
    gd: &grid,
    preg: &Regex,
    ppx: &mut u32,
    psx: u32,
    ppy: &mut u32,
    endline: u32,
) {
    let mut oldendx = *ppx + psx;
    let mut oldendy = *ppy - 1;
    while oldendx > gd.sx - 1 {
        oldendx -= gd.sx;
        oldendy += 1;
    }
    let mut endx = oldendx;
    let mut endy = oldendy;
    let mut px = *ppx;
    let mut py = *ppy;
    while px == 0
        && py - 1 > endline
        && window_copy_line_wrapped(gd, py - 2)
        && endx == oldendx
        && endy == oldendy
    {
        py -= 1;
        let Some((x, sx)) = window_copy_search_rl_regex(gd, py - 1, 0, gd.sx, preg) else {
            break;
        };
        px = x;
        endx = px + sx;
        endy = py - 1;
        while endx > gd.sx - 1 {
            endx -= gd.sx;
            endy += 1;
        }
        if endx == oldendx && endy == oldendy {
            *ppx = px;
            *ppy = py;
        }
    }
}

/// Compile the text of the search grid as an extended regular expression (None if it is not a
/// valid one).
fn window_copy_search_regex(sgd: &grid, cis: bool) -> Option<Regex> {
    let mut sbuf = vec![0];
    window_copy_stringify(sgd, 0, 0, sgd.sx, &mut sbuf);
    let cflags = if cis {
        libc::REG_EXTENDED | REG_ICASE
    } else {
        libc::REG_EXTENDED
    };
    Regex::new(CStr::from_bytes_until_nul(&sbuf).ok()?, cflags)
}

/// What a search looks for and how: the text in the cells of `sgd`, and the rules.
#[derive(Copy, Clone)]
struct SearchFor<'a> {
    /// The cells of the search string.
    sgd: &'a grid,
    /// Ignore the case.
    cis: bool,
    /// Search down (up if false).
    down: bool,
    /// The search string is a regular expression.
    regex: bool,
}

// Search for text stored in sgd starting from position fx,fy up to endline. It gives the position
// of the match (the column, and the line of the grid) if there is one. If wrap then go to
// begin/end of grid and try again if not found. A regular expression that is not valid finds
// nothing.
fn window_copy_search_find(
    gd: &grid,
    what: SearchFor,
    mut fx: u32,
    fy: u32,
    endline: u32,
    wrap: bool,
) -> Option<(u32, u32)> {
    let sgd = what.sgd;
    let reg = if what.regex {
        Some(window_copy_search_regex(sgd, what.cis)?)
    } else {
        None
    };

    let mut px = 0;
    let mut found = false;
    let mut i = 0;
    if what.down {
        for i_ in fy..=endline {
            i = i_;

            if let Some(reg) = &reg {
                let at = window_copy_search_lr_regex(gd, i, fx, gd.sx, reg);
                found = at.is_some();
                px = at.map_or(px, |(x, _)| x);
            } else {
                let at = window_copy_search_lr(gd, sgd, i, fx, gd.sx, what.cis);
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
            if let Some(reg) = &reg {
                let at = window_copy_search_rl_regex(gd, i - 1, 0, fx + 1, reg);
                found = at.is_some();
                let (x, sx) = at.unwrap_or((0, 0));
                px = x;
                if found {
                    window_copy_search_back_overlap(gd, reg, &mut px, sx, &mut i, endline);
                }
            } else {
                let at = window_copy_search_rl(gd, sgd, i - 1, 0, fx + 1, what.cis);
                found = at.is_some();
                px = at.unwrap_or(px);
            }
            if found {
                i -= 1;
                break;
            }
            fx = gd.sx - 1;
            i -= 1;
        }
    }
    if found {
        return Some((px, i));
    }
    if wrap {
        let (wx, wy) = if what.down {
            (0, 0)
        } else {
            (gd.sx - 1, gd.hsize + gd.sy - 1)
        };
        return window_copy_search_find(gd, what, wx, wy, fy, false);
    }
    None
}

// Search for text stored in sgd starting from position fx,fy up to endline. If found, jump to it.
// If wrap then go to begin/end of grid and try again if not found.
fn window_copy_search_jump(
    id: ModeId,
    what: SearchFor,
    fx: u32,
    fy: u32,
    endline: u32,
    wrap: bool,
) -> bool {
    let Some(Some((px, py))) = window_copy_with(id, |_, gd| {
        window_copy_search_find(gd, what, fx, fy, endline, wrap)
    }) else {
        return false;
    };
    window_copy_scroll_to(id, px, py, true);
    true
}

/// How a run of the search marks ended.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum MarksEnd {
    /// The regular expression is not valid: there are no marks.
    BadRegex,
    /// The search took more than `WINDOW_COPY_SEARCH_TIMEOUT`: the marks are cleared.
    Timeout,
    /// The marks are set.
    Done,
}

impl window_copy_mode_data {
    /// The index in the marks of a position of the backing grid; none if the line is not on the
    /// screen of the mode (the marks are of the lines on the screen).
    fn search_mark_at(&self, gd: &grid, px: u32, py: u32) -> Option<u32> {
        if px >= gd.sx || py < gd.hsize - self.oy {
            return None;
        }
        if py > gd.hsize - self.oy + gd.sy - 1 {
            return None;
        }
        Some(((py - (gd.hsize - self.oy)) * gd.sx) + px)
    }

    /// The index in the marks of the cursor, and whether the cursor is after the last column: it
    /// takes the last cell then.
    fn search_mark_at_cursor(&self, gd: &grid) -> Option<(u32, bool)> {
        let cy = gd.hsize - self.oy + self.cy;
        let after = self.cx >= gd.sx;
        let cx = if after { gd.sx - 1 } else { self.cx };
        Some((self.search_mark_at(gd, cx, cy)?, after))
    }

    /// Go right, after the match that has the mark of the cell at fx,fy (nothing moves if the
    /// cell has no mark). A match does not go on past the end of the grid: from there the move
    /// stops, or goes to the start of the grid with `wrapflag`.
    fn move_after_search_mark(&self, gd: &grid, fx: &mut u32, fy: &mut u32, wrapflag: bool) {
        if let Some(start) = self.search_mark_at(gd, *fx, *fy)
            && self.mark_at(start as usize) != 0
        {
            while let Some(at) = self.search_mark_at(gd, *fx, *fy) {
                if self.mark_at(at as usize) != self.mark_at(start as usize) {
                    break;
                }
                // Without this stop a match that covers the whole grid has no end.
                if *fx == gd.sx - 1 && *fy == gd.hsize + gd.sy - 1 {
                    window_copy_move_right(gd, fx, fy, wrapflag);
                    break;
                }

                window_copy_move_right(gd, fx, fy, wrapflag);
            }
        }
    }

    /// The first and the last line of the lines on the screen (the first one is the line where
    /// the wrapped line that the screen starts in starts; the last one is after the screen).
    fn visible_lines(&self, gd: &grid) -> (u32, u32) {
        let mut start = gd.hsize - self.oy;

        while start > 0 {
            let gl = grid_peek_line(gd, start - 1);
            if gl.is_none_or(|gl| !gl.flags.intersects(grid_line_flag::WRAPPED)) {
                break;
            }
            start -= 1;
        }
        (start, gd.hsize - self.oy + gd.sy)
    }

    /// Mark the cells of a match at px,py that is `width` wide (a regular expression has the
    /// width of the cells, otherwise a tab takes the cells that it covers). It gives the width of
    /// the match on the screen (the cells it covers, to the end of the marks).
    fn mark_match(&mut self, gd: &grid, px: u32, py: u32, mut width: u32, regex: bool) -> u32 {
        let (sx, sy) = (gd.sx, gd.sy);
        let mut w = width;

        if let Some(b) = self.search_mark_at(gd, px, py) {
            width = window_copy_clip_width(width, b, sx, sy);
            w = width;
            let mut i = b;
            while i < b + w {
                if !regex {
                    let gc = grid_get_cell(gd, px + (i - b), py);
                    if gc.flags.intersects(grid_flag::TAB) {
                        w += u32::from(gc.data.width).saturating_sub(1);
                    }
                    w = window_copy_clip_width(w, b, sx, sy);
                }
                if self.mark_at(i as usize) == 0 {
                    self.set_mark(i as usize, self.searchgen);
                }
                i += 1;
            }
            if self.searchgen == u8::MAX {
                self.searchgen = 1;
            } else {
                self.searchgen += 1;
            }
        }

        w
    }

    /// Forget the marks and the count of the search.
    fn clear_marks(&mut self) {
        self.searchcount = -1;
        self.searchindex = -1;
        self.searchmore = 0;
        self.searchpos = None;

        self.searchmark = None;
    }

    /// Set the number of the match that starts at (px, py) of a grid of width `sx`.
    fn set_search_index(&mut self, sx: u32, px: u32, py: u32) {
        let position = py.checked_mul(sx).and_then(|at| at.checked_add(px));
        self.searchindex = position
            .and_then(|at| self.searchpos.as_deref()?.binary_search(&at).ok())
            .map_or(-1, |i| i as i32 + 1);
    }

    /// Mark the matches of the search (`what`) on the screen (`visible_only`) or in the whole
    /// grid, and count them. A search of the whole grid that takes more than
    /// `WINDOW_COPY_SEARCH_ALL_TIMEOUT` goes on with the screen only; one that takes more than
    /// `WINDOW_COPY_SEARCH_TIMEOUT` stops, and sets `timeout`. `now` gives the time in
    /// milliseconds.
    fn search_marks(
        &mut self,
        gd: &grid,
        what: SearchFor,
        visible_only: bool,
        now: &mut dyn FnMut() -> u64,
    ) -> MarksEnd {
        let mut nfound: u32 = 0;
        let mut stopped = false;

        let reg = if what.regex {
            let Some(compiled) = window_copy_search_regex(what.sgd, what.cis) else {
                self.searchmark = None;
                return MarksEnd::BadRegex;
            };
            Some(compiled)
        } else {
            None
        };
        let tstart = now();

        let (mut start, mut end);
        let mut stop = 0;
        let mut oldindex = -1;
        if visible_only {
            (start, end) = self.visible_lines(gd);
        } else {
            start = 0;
            end = gd.hsize + gd.sy;
            stop = now() + WINDOW_COPY_SEARCH_ALL_TIMEOUT;
            oldindex = self.searchindex;
            self.searchindex = -1;
            self.searchpos = Some(Vec::new());
        }

        loop {
            self.searchmark = Some(vec![0; gd.sx as usize * gd.sy as usize]);
            self.searchgen = 1;

            for py in start..end {
                let mut px = 0;
                loop {
                    let width;
                    if let Some(reg) = &reg {
                        let Some((x, mut w)) = window_copy_search_lr_regex(gd, py, px, gd.sx, reg)
                        else {
                            break;
                        };
                        px = x;
                        // A tab at the end of the match is part of it.
                        let gc = grid_get_cell(gd, px.wrapping_add(w).wrapping_sub(1), py);
                        if gc.data.width > 2 {
                            w += u32::from(gc.data.width) - 1;
                        }
                        width = w;
                    } else {
                        let Some(at) = window_copy_search_lr(gd, what.sgd, py, px, gd.sx, what.cis)
                        else {
                            break;
                        };
                        px = at;
                        width = what.sgd.sx;
                    }
                    nfound += 1;
                    if !visible_only && let Some(positions) = &mut self.searchpos {
                        match py.checked_mul(gd.sx).and_then(|at| at.checked_add(px)) {
                            Some(at) => positions.push(at),
                            None => self.searchpos = None,
                        }
                    }

                    px += self.mark_match(gd, px, py, width, what.regex);
                }

                let t = now();
                if t - tstart > WINDOW_COPY_SEARCH_TIMEOUT {
                    self.timeout = 1;
                    break;
                }
                if stop != 0 && t > stop {
                    stopped = true;
                    break;
                }
            }
            if self.timeout != 0 {
                self.clear_marks();
                return MarksEnd::Timeout;
            }

            if stopped && stop != 0 {
                // Try again but just the visible context.
                (start, end) = self.visible_lines(gd);
                stop = 0;
                continue;
            }

            if !visible_only {
                if stopped {
                    self.searchindex = -1;
                    // Keep it Some, so that the next search does not read the whole grid.
                    if let Some(positions) = &mut self.searchpos {
                        *positions = Vec::new();
                    }
                    self.searchcount = match nfound {
                        1001.. => 1000,
                        101.. => 100,
                        11.. => 10,
                        _ => -1,
                    };
                    self.searchmore = 1;
                } else {
                    self.searchcount = nfound as i32;
                    self.searchmore = 0;
                    if self.searchindex == -1 && oldindex > 0 && oldindex <= self.searchcount {
                        self.searchindex = oldindex;
                    }
                }
            }

            return MarksEnd::Done;
        }
    }

    /// The first and the last cell (an index in the marks) of the match that has the mark of the
    /// cell `at`.
    fn match_start_end(&self, gd: &grid, at: u32) -> (u32, u32) {
        let last = (gd.sy * gd.sx) - 1;
        let mark = self.mark_at(at as usize);

        let (mut start, mut end) = (at, at);
        while start != 0 && self.mark_at(start as usize) == mark {
            start -= 1;
        }
        if self.mark_at(start as usize) != mark {
            start += 1;
        }
        while end != last && self.mark_at(end as usize) == mark {
            end += 1;
        }
        if self.mark_at(end as usize) != mark {
            end -= 1;
        }
        (start, end)
    }

    /// The text of the match that the cursor is on, or just after: none if there are no marks, or
    /// no match there.
    fn match_at_cursor(&self, gd: &grid) -> Option<Vec<u8>> {
        self.searchmark.as_ref()?;

        let (mut at, after) = self.search_mark_at_cursor(gd)?;

        if self.mark_at(at as usize) == 0
            && (after
                || at == 0
                || ({
                    at -= 1;
                    self.mark_at(at as usize) == 0
                }))
        {
            return None;
        } // Allow one position after the match.
        let (start, end) = self.match_start_end(gd, at);

        let mut buf: Vec<u8> = Vec::new();
        // Cells will not be set in the marked array unless they are valid text and wrapping will
        // be taken care of, so we can just copy.
        for at in start..=end {
            let py = at / gd.sx;
            let px = at - (py * gd.sx);

            let gc = grid_get_cell(gd, px, gd.hsize + py - self.oy);
            if gc.flags.intersects(grid_flag::TAB) {
                buf.push(b'\t');
            } else if gc.flags.intersects(grid_flag::PADDING) {
                // nothing to do
            } else {
                buf.extend(gc.data.initialized_slice());
            }
        }
        Some(buf)
    }
}

/// A part of the text of a search that the cells of the search screen are made of.
enum SearchPart {
    /// Text that is valid UTF-8: ASCII bytes and characters.
    Text(String),
    /// A character that tmux 3.8 takes (its bytes are complete and have a width) but that is not
    /// valid UTF-8, for example the bytes of a code point above U+10FFFF.
    Char(utf8_data),
}

/// The parts of the text of a search, as tmux 3.8 reads a string for a screen. The text ends at
/// the first NUL byte, as a C string does. A byte that is not part of a character, and a sequence
/// that is not a character, are left out; a character that the end cuts ends the text.
fn window_copy_search_parts(text: &[u8]) -> Vec<SearchPart> {
    let msg = text.split(|&b| b == 0).next().unwrap_or_default();
    let mut parts = Vec::new();
    let mut run = String::new();
    let mut i = 0;

    while let Some(&ch) = msg.get(i) {
        if ch <= 0x7f {
            run.push(char::from(ch));
            i += 1;
            continue;
        }
        let mut ud = utf8_data::default();
        if utf8_open(&mut ud, ch) != utf8_state::UTF8_MORE {
            // A byte that begins no character.
            i += 1;
            continue;
        }
        i += 1;
        if msg.len() - i < ud.size as usize - 1 {
            break;
        }
        let mut more;
        while {
            more = utf8_append(&mut ud, msg.get(i).copied().unwrap_or(0));
            more == utf8_state::UTF8_MORE
        } {
            i += 1;
        }
        i += 1;
        if more != utf8_state::UTF8_DONE {
            continue;
        }
        match std::str::from_utf8(ud.initialized_slice()) {
            Ok(c) => run.push_str(c),
            Err(_) => {
                if !run.is_empty() {
                    parts.push(SearchPart::Text(std::mem::take(&mut run)));
                }
                parts.push(SearchPart::Char(ud));
            }
        }
    }
    if !run.is_empty() {
        parts.push(SearchPart::Text(run));
    }
    parts
}

/// A screen with the cells of the text of a search: one line, as wide as the text. None if the
/// text takes no cell. A byte that is not part of a character is not in the cells, as tmux 3.8
/// leaves it out.
fn window_copy_search_screen(text: &[u8]) -> Option<screen> {
    let parts = window_copy_search_parts(text);
    let width = parts
        .iter()
        .map(|part| match part {
            SearchPart::Text(text) => screen_write_strlen!("{}", text),
            SearchPart::Char(ud) => ud.width as usize,
        })
        .sum::<usize>() as u32;
    if width == 0 {
        return None;
    }
    let mut ss = screen_new(width, 1, 0);
    let mut writer = ScreenWriter::start(&mut ss);
    for part in &parts {
        match part {
            SearchPart::Text(text) => writer.puts(&GRID_DEFAULT_CELL, text),
            SearchPart::Char(ud) => {
                let mut gc = GRID_DEFAULT_CELL;
                gc.data = *ud;
                writer.cell(&gc);
            }
        }
    }
    drop(writer);
    Some(ss)
}

fn window_copy_clip_width(width: u32, b: u32, sx: u32, sy: u32) -> u32 {
    if b + width > sx * sy {
        (sx * sy) - b
    } else {
        width
    }
}

impl window_copy_mode_data {
    /// Where a search starts, and its last line: (column, line, last line). `vi` is true with
    /// mode-keys vi.
    fn search_start(&self, gd: &grid, down: bool, vi: bool, wrapflag: bool) -> (u32, u32, u32) {
        let mut fx = self.cx;
        let mut fy = gd.hsize - self.oy + self.cy;

        let endline = if down {
            // Behave according to mode-keys. If it is emacs, search forward leaves the cursor
            // after the match. If it is vi, the cursor remains at the beginning of the match,
            // regardless of direction, which means that we need to start the next search after
            // the term the cursor is currently on when searching forward.
            if vi {
                if self.searchmark.is_some() {
                    self.move_after_search_mark(gd, &mut fx, &mut fy, wrapflag);
                } else {
                    // When there are no search marks, start the search after the current cursor
                    // position.
                    window_copy_move_right(gd, &mut fx, &mut fy, wrapflag);
                }
            }
            gd.hsize + gd.sy - 1
        } else {
            window_copy_move_left(gd, &mut fx, &mut fy, wrapflag);
            0
        };
        (fx, fy, endline)
    }

    /// When searching forward, if the cursor is not at the beginning of the mark, search again:
    /// where the search starts then (none if the cursor is at the beginning).
    fn search_again_from(&self, gd: &grid, wrapflag: bool) -> Option<(u32, u32)> {
        let mut fx = self.cx;
        let mut fy = gd.hsize - self.oy + self.cy;

        let at = self.search_mark_at(gd, fx, fy)?;
        if at > 0
            && self.searchmark.is_some()
            && self.mark_at(at as usize) == self.mark_at(at as usize - 1)
        {
            self.move_after_search_mark(gd, &mut fx, &mut fy, wrapflag);
            return Some((fx, fy));
        }
        None
    }

    /// Place the cursor after a search found a match (the cursor is on it): with emacs keys the
    /// search down puts it just after the mark; the search up puts it at the beginning of the
    /// mark. It gives true if the place after the mark is the line below the view: the cursor is
    /// on the last row then, and the caller moves the view down by one line.
    fn search_place_cursor(&mut self, gd: &grid, down: bool, emacs: bool, wrapflag: bool) -> bool {
        let mut fx = self.cx;
        let mut fy = gd.hsize - self.oy + self.cy;
        let mut below = false;

        if down {
            self.set_search_index(gd.sx, fx, fy);
            // When in Emacs mode, position the cursor just after the mark.
            if emacs {
                self.move_after_search_mark(gd, &mut fx, &mut fy, wrapflag);
                // The wrap went from the last cell of the grid to the first one. If the view does
                // not show that one, the cursor is after the last column.
                if fy < gd.hsize - self.oy {
                    (fx, fy) = (gd.sx, gd.hsize + gd.sy - 1);
                }
                self.cx = fx;
                self.cy = fy + self.oy - gd.hsize;
                below = self.cy == gd.sy;
                if below {
                    self.cy -= 1;
                }
            }
        } else {
            // When searching backward, position the cursor at the beginning of the mark.
            if let Some(start) = self.search_mark_at(gd, fx, fy) {
                while let Some(at) = self.search_mark_at(gd, fx, fy)
                    && self.searchmark.is_some()
                    && self.mark_at(at as usize) == self.mark_at(start as usize)
                {
                    self.cx = fx;
                    self.cy = fy + self.oy - gd.hsize;
                    if at == 0 {
                        break;
                    }

                    window_copy_move_left(gd, &mut fx, &mut fy, false);
                }
            }
            self.set_search_index(gd.sx, self.cx, gd.hsize - self.oy + self.cy);
        }
        below
    }
}

/// Search in for text searchstr.
///
/// If direction is 0 then search up, otherwise down.
pub fn window_copy_search(id: ModeId, direction: i32, mut regex: i32) -> bool {
    let Some(wp) = window_copy_pane_id(id) else {
        return false;
    };
    let Some((text, timed_out)) = window_copy_with(id, |data, _| {
        data.searchdirection = direction;
        (
            data.searchstr
                .as_deref()
                .map_or_default(|s| s.to_bytes().to_vec()),
            data.timeout != 0,
        )
    }) else {
        return false;
    };

    if regex != 0 && !text.iter().any(|c| b"^$*+()?[].\\".contains(c)) {
        regex = 0;
    }

    if timed_out {
        return false;
    }

    let (pane_text, pane_regex) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            (
                p.searchstr.as_deref().map(|s| s.to_bytes().to_vec()),
                p.searchregex,
            )
        })
    })
    .unwrap_or_default();
    let Some(visible_only) = window_copy_with(id, |data, _| {
        let visible_only = if data.searchall != 0
            || pane_text.is_none()
            || data.searchpos.is_none()
            || pane_regex != regex
        {
            data.searchall = 0;
            false
        } else {
            pane_text.as_deref() == Some(text.as_slice())
        };
        if !visible_only && data.searchmark.is_some() {
            data.clear_marks();
        }
        visible_only
    }) else {
        return false;
    };
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.set_searchstr(&text);
            p.searchregex = regex;
        })
    });

    let Some(mut ss) = window_copy_search_screen(&text) else {
        return false;
    };

    let wrapflag =
        window_copy_window_options(id, |oo| oo.number("wrap-search") != 0).unwrap_or(false);
    let cis = window_copy_is_lowercase(&text);
    let vi = window_copy_vi(id);
    let emacs = window_copy_emacs(id);
    let down = direction != 0;

    let what = SearchFor {
        sgd: ss.grid(),
        cis,
        down,
        regex: regex != 0,
    };
    let Some((fx, fy, endline)) =
        window_copy_with(id, |data, gd| data.search_start(gd, down, vi, wrapflag))
    else {
        screen_free(&mut ss);
        return false;
    };

    let found = window_copy_search_jump(id, what, fx, fy, endline, wrapflag);
    if found {
        window_copy_search_marks_for(id, what, visible_only);

        if down
            && let Some(Some((fx, fy))) =
                window_copy_with(id, |data, gd| data.search_again_from(gd, wrapflag))
        {
            window_copy_search_jump(id, what, fx, fy, endline, wrapflag);
        }

        let below = window_copy_with(id, |data, gd| {
            data.search_place_cursor(gd, down, emacs, wrapflag)
        });
        if below == Some(true) {
            window_copy_scroll_up(id, 1);
        }
    } else if !visible_only {
        window_copy_search_marks_for(id, what, false);
    }
    window_copy_redraw_screen(id);

    screen_free(&mut ss);
    found
}

/// Mark the matches of a search on the data of the mode (see `search_marks`). It is false if the
/// regular expression is not valid.
fn window_copy_search_marks_for(id: ModeId, what: SearchFor, visible_only: bool) -> bool {
    window_copy_with(id, |data, gd| {
        let mut now = monotonic_ms;
        data.search_marks(gd, what, visible_only, &mut now) != MarksEnd::BadRegex
    })
    .unwrap_or(false)
}

/// Mark the matches of the search string of the mode.
pub fn window_copy_search_marks(id: ModeId, regex: i32, visible_only: i32) -> bool {
    let Some(text) = window_copy_with(id, |data, _| {
        data.searchstr
            .as_deref()
            .map_or_default(|s| s.to_bytes().to_vec())
    }) else {
        return false;
    };

    let Some(mut ss) = window_copy_search_screen(&text) else {
        return false;
    };
    let what = SearchFor {
        sgd: ss.grid(),
        cis: window_copy_is_lowercase(&text),
        down: true,
        regex: regex != 0,
    };
    let ok = window_copy_search_marks_for(id, what, visible_only != 0);
    screen_free(&mut ss);
    ok
}

pub fn window_copy_clear_marks(id: ModeId) {
    window_copy_with(id, |data, _| data.clear_marks());
}

pub fn window_copy_search_up(id: ModeId, regex: i32) -> bool {
    window_copy_search(id, 0, regex)
}

pub fn window_copy_search_down(id: ModeId, regex: i32) -> bool {
    window_copy_search(id, 1, regex)
}

/// The styles that copy mode draws with (the options copy-mode-*-style).
struct CopyStyles {
    /// The position at the top right.
    position: grid_cell,
    /// A match of a search.
    matched: grid_cell,
    /// The match that the cursor is on.
    current: grid_cell,
    /// The mark.
    mark: grid_cell,
    /// The line of the cursor.
    line: grid_cell,
    /// The line numbers.
    number: grid_cell,
    /// The line number of the line of the cursor.
    current_number: grid_cell,
}

impl CopyStyles {
    /// Read the styles of the options of the window `w`, with the formats of `ft`; the styles of
    /// the line numbers only if `numbers`.
    fn new(w: WindowId, ft: &mut FormatTree, numbers: bool) -> Self {
        let mut st = Self {
            position: GRID_DEFAULT_CELL,
            matched: GRID_DEFAULT_CELL,
            current: GRID_DEFAULT_CELL,
            mark: GRID_DEFAULT_CELL,
            line: GRID_DEFAULT_CELL,
            number: GRID_DEFAULT_CELL,
            current_number: GRID_DEFAULT_CELL,
        };
        let oo = OptionsSource::Window(w);
        oo.style_apply(&mut st.position, c"copy-mode-position-style", ft);
        oo.style_apply(&mut st.matched, c"copy-mode-match-style", ft);
        oo.style_apply(&mut st.current, c"copy-mode-current-match-style", ft);
        oo.style_apply(&mut st.mark, c"copy-mode-mark-style", ft);
        oo.style_apply(&mut st.line, c"copy-mode-current-line-style", ft);
        if numbers {
            oo.style_apply(&mut st.number, c"copy-mode-line-number-style", ft);
            oo.style_apply(
                &mut st.current_number,
                c"copy-mode-current-line-number-style",
                ft,
            );
        }
        for gc in [
            &mut st.position,
            &mut st.matched,
            &mut st.current,
            &mut st.mark,
            &mut st.line,
        ] {
            gc.flags |= grid_flag::NOPALETTE;
        }
        if numbers {
            st.number.flags |= grid_flag::NOPALETTE;
            st.current_number.flags |= grid_flag::NOPALETTE;
        }
        st
    }
}

/// Take the colours of a style for a cell, swapped if `inv`.
fn window_copy_style_colours(gc: &mut grid_cell, style: &grid_cell, inv: bool) {
    gc.attr = style.attr;
    if inv {
        gc.fg = style.bg;
        gc.bg = style.fg;
    } else {
        gc.fg = style.fg;
        gc.bg = style.bg;
    }
}

impl window_copy_mode_data {
    /// Set the style of the cell fx,fy of the backing grid: the line of the cursor, the mark, a
    /// match of the search and the match that the cursor is on. `emacs` is true with mode-keys
    /// emacs.
    fn update_style(
        &self,
        gd: &grid,
        fx: u32,
        fy: u32,
        gc: &mut grid_cell,
        st: &CopyStyles,
        emacs: bool,
    ) {
        let mut inv = false;
        let mut found = false;

        let cy = gd.hsize - self.oy + self.cy;
        if fy == cy {
            if st.line.fg != 8 {
                gc.fg = st.line.fg;
            }
            if st.line.bg != 8 {
                gc.bg = st.line.bg;
            }
            gc.attr |= st.line.attr;
        }

        if self.showmark != 0 && fy == self.my {
            if fx == self.mx {
                inv = true;
            }
            window_copy_style_colours(gc, &st.mark, inv);
        }

        if self.searchmark.is_none() {
            return;
        }

        let Some(current) = self.search_mark_at(gd, fx, fy) else {
            return;
        };

        let mark = u32::from(self.mark_at(current as usize));
        if mark == 0 {
            return;
        }

        if let Some((mut cursor, after)) = self.search_mark_at_cursor(gd) {
            if (after || cursor != 0) && emacs && self.searchdirection != 0 {
                if !after {
                    cursor -= 1;
                }
                found = u32::from(self.mark_at(cursor as usize)) == mark;
            } else if !after && u32::from(self.mark_at(cursor as usize)) == mark {
                found = true;
            }
            if found {
                let (start, end) = self.match_start_end(gd, cursor);
                if current >= start && current <= end {
                    window_copy_style_colours(gc, &st.current, inv);
                    return;
                }
            }
        }

        window_copy_style_colours(gc, &st.matched, inv);
    }
}

/// How copy mode draws a cell of the grid, on a line that is `nx` columns wide.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum CellDraw {
    /// The cell does not fit: a space, so no text of an old line stays.
    Blank,
    /// The padding of a wide character: a space, if the character before it did not move the
    /// cursor past it.
    Padding,
    /// A tab: as many spaces as it is wide.
    Tab(u8),
    /// The cell.
    Cell,
    /// The cell of an image: it goes to the screen as it is.
    #[cfg(feature = "images")]
    Image,
}

/// How to draw the cell `gc` that is at the column `fx` of a line that is `nx` columns wide.
fn window_copy_cell_draw(gc: &grid_cell, fx: u32, nx: u32) -> CellDraw {
    if fx + u32::from(gc.data.width) > nx {
        CellDraw::Blank
    } else if gc.flags.intersects(grid_flag::PADDING) {
        CellDraw::Padding
    } else if gc.flags.intersects(grid_flag::TAB) {
        CellDraw::Tab(gc.data.width)
    } else {
        CellDraw::Cell
    }
}

/// Draw the line `fy` of the backing grid, `nx` columns of it, at the column `px` of the line `py`
/// of the context.
fn window_copy_write_one(
    id: ModeId,
    ctx: &mut screen_write_ctx<'_>,
    px: u32,
    py: u32,
    fy: u32,
    nx: u32,
    st: &CopyStyles,
) {
    let emacs = window_copy_emacs(id);

    // The cells are read in one scope of the table, and written after it: a write runs server
    // code. The writes change the screen of the mode, which the styles of the cells do not read.
    // The columns ox to ox + nx of the line.
    let Some(cells) = window_copy_with(id, |data, gd| {
        let end = data.ox.saturating_add(nx);
        (data.ox..end)
            .map(|fx| {
                let mut gc = grid_get_cell(gd, fx, fy);
                let draw = window_copy_cell_draw(&gc, fx, end);
                #[cfg(feature = "images")]
                if draw != CellDraw::Blank
                    && crate::image_grid::image_grid_area_has_images(
                        gd,
                        fx,
                        fy,
                        gc.data.width.into(),
                        1,
                    )
                {
                    return (CellDraw::Image, gc);
                }
                if draw != CellDraw::Blank {
                    data.update_style(gd, fx, fy, &mut gc, st, emacs);
                }
                (draw, gc)
            })
            .collect::<Vec<_>>()
    }) else {
        return;
    };

    ctx.cursormove(px as i32, py as i32, 0);
    for (at, (draw, mut gc)) in (px..).zip(cells) {
        match draw {
            CellDraw::Blank => ctx.putc(&GRID_DEFAULT_CELL, b' '),
            CellDraw::Padding => {
                // The padding cell is drawn as a space only if the character before it did
                // not move the cursor past it.
                let (cx, cy) = (ctx.screen().cx, ctx.screen().cy);
                if cy == py && cx <= at {
                    gc.flags &= !grid_flag::PADDING;
                    ctx.cursormove(at as i32, py as i32, 0);
                    ctx.putc(&gc, b' ');
                }
            }
            CellDraw::Tab(width) => {
                gc.flags &= !grid_flag::TAB;
                for _ in 0..width {
                    ctx.putc(&gc, b' ');
                }
            }
            CellDraw::Cell => ctx.cell(&gc),
            #[cfg(feature = "images")]
            CellDraw::Image => {
                grid_view_set_cell(ctx.screen_mut().grid_mut(), at, py, &gc);
                ctx.cursormove((at + u32::from(gc.data.width)) as i32, py as i32, 0);
            }
        }
    }
}

impl window_copy_line_numbers {
    /// The mode of the line numbers for the state of the data (0: off, 1: as the option says, 2:
    /// on even if the option is off) and the value of the option copy-mode-line-numbers.
    fn of_state(state: i32, option: i64) -> Self {
        use window_copy_line_numbers::*;

        if state == 0 {
            return WINDOW_COPY_LINE_NUMBERS_OFF;
        }
        let mode = match option {
            1 => WINDOW_COPY_LINE_NUMBERS_DEFAULT,
            2 => WINDOW_COPY_LINE_NUMBERS_ABSOLUTE,
            3 => WINDOW_COPY_LINE_NUMBERS_RELATIVE,
            4 => WINDOW_COPY_LINE_NUMBERS_HYBRID,
            _ => WINDOW_COPY_LINE_NUMBERS_OFF,
        };
        if state == 2 && mode == WINDOW_COPY_LINE_NUMBERS_OFF {
            return WINDOW_COPY_LINE_NUMBERS_DEFAULT;
        }
        mode
    }

    /// Do the line numbers start at the first line of history?
    fn is_absolute(self) -> bool {
        use window_copy_line_numbers::*;

        matches!(
            self,
            WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
                | WINDOW_COPY_LINE_NUMBERS_RELATIVE
                | WINDOW_COPY_LINE_NUMBERS_HYBRID
        )
    }

    fn is_active(self) -> bool {
        self != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF
    }

    /// Width of the line numbers and the space after them for a backing grid with `hsize` lines
    /// of history and `sy` lines on the screen, 0 if there are none.
    fn width(self, hsize: u32, sy: u32) -> u32 {
        if !self.is_active() {
            return 0;
        }

        let mut lines = hsize.saturating_add(sy).saturating_add(1);
        let mut digits = 1;
        while lines >= 10 {
            lines /= 10;
            digits += 1;
        }
        digits.max(3) + 1
    }

    /// The number that line `py` of the screen shows. `cy` is the line of the cursor, `oy` the
    /// offset of the view and `hsize` the lines of history.
    fn number(self, py: u32, cy: u32, oy: u32, hsize: u32) -> u32 {
        use window_copy_line_numbers::*;

        let current = py == cy;
        let absolute = hsize - oy + py + 1;
        if self == WINDOW_COPY_LINE_NUMBERS_DEFAULT {
            py.abs_diff(oy)
        } else if self == WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
            || (self == WINDOW_COPY_LINE_NUMBERS_HYBRID && current)
        {
            absolute
        } else {
            py.abs_diff(cy)
        }
    }
}

/// The mode of the line numbers, off if they are turned off for this copy mode.
fn window_copy_line_number_mode(id: ModeId) -> window_copy_line_numbers {
    let Some(option) = window_copy_window_options(id, |oo| oo.number("copy-mode-line-numbers"))
    else {
        return window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF;
    };
    with_state(|st| {
        st.modes.with_any(id, |wme| match &wme.mode_data {
            ModeData::Copy(data) => Some(window_copy_line_numbers::of_state(
                data.line_numbers,
                option,
            )),
            _ => None,
        })
    })
    .flatten()
    .unwrap_or(window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF)
}

/// Do the line numbers start at the first line of history?
fn window_copy_line_number_is_absolute(id: ModeId) -> bool {
    window_copy_line_number_mode(id).is_absolute()
}

fn window_copy_line_numbers_active(id: ModeId) -> bool {
    window_copy_line_number_mode(id).is_active()
}

/// Does copy mode style the line with the cursor?
fn window_copy_cursor_line_active(id: ModeId) -> bool {
    window_copy_window_options(id, |oo| {
        oo.with_string("copy-mode-current-line-style", |style| style != b"default")
    })
    .unwrap_or(false)
}

/// Width of the line numbers and the space after them, 0 if there are none or if the screen would
/// have fewer than 2 columns left for the text.
fn window_copy_line_number_width(id: ModeId) -> u32 {
    let mode = window_copy_line_number_mode(id);
    window_copy_with(id, |data, gd| {
        let width = mode.width(gd.hsize, gd.sy);
        if data.screen.grid().sx < width.saturating_add(2) {
            0
        } else {
            width
        }
    })
    .unwrap_or(0)
}

/// Move the view of a mode with line numbers sideways, so that the cursor and the search match at
/// it are seen. It gives true if the view or the width of the line numbers changed.
fn window_copy_update_view(id: ModeId) -> bool {
    let width = window_copy_line_number_width(id);
    window_copy_with(id, |data, gd| {
        let mut ox = 0;
        if width != 0 {
            let mut cx = data.cx;
            let py = data.cursor_line(gd);
            let mut gc = grid_get_cell(gd, cx, py);
            while cx > 0 && gc.flags.intersects(grid_flag::PADDING) {
                cx -= 1;
                gc = grid_get_cell(gd, cx, py);
            }
            let mut right = cx + u32::from(gc.data.width).max(1);
            if data.searchmark.is_some()
                && let Some(at) = data.search_mark_at(gd, data.cx, py)
                && data.mark_at(at as usize) != 0
            {
                let (_, last) = data.match_start_end(gd, at);
                right = right.max((data.cx + last - at + 1).min(gd.sx));
            }
            let content = data.screen.grid().sx.saturating_sub(width);
            ox = window_copy_pan(width, data.ox, cx, right, content);
        }
        if ox == data.ox && width == data.line_width {
            return false;
        }
        data.ox = ox;
        data.line_width = width;
        screen_set_selection_offset(&mut data.screen, width, ox);
        #[cfg(feature = "images")]
        {
            data.image_base = None;
        }
        true
    }) == Some(true)
}

/// Column on the screen of column cx of the text.
fn window_copy_cursor_offset(id: ModeId, cx: u32) -> u32 {
    window_copy_with_data(id, |data| {
        window_copy_offset(data.line_width, data.ox, cx, data.screen.size_x())
    })
    .unwrap_or(cx)
}

/// Column of the text of column vx of the screen.
fn window_copy_cursor_unoffset(id: ModeId, vx: u32) -> u32 {
    window_copy_with_data(id, |data| {
        window_copy_unoffset(data.line_width, data.ox, vx)
    })
    .unwrap_or(vx)
}

/// Turn the line numbers of the copy mode of a pane on or off (nothing happens if the first mode
/// is not a copy mode).
pub fn window_copy_set_line_numbers(wp: PaneId, enabled: bool) {
    if window_pane_mode_id(wp) != WINDOW_PANE_COPY_MODE {
        return;
    }
    let Some(id) = window_pane_mode_first_id(wp).filter(|&id| window_mode_entry_exists(id)) else {
        return;
    };
    window_copy_set_line_numbers1(id, enabled, false);
}

/// Turn the line numbers of a copy mode on or off. `force` makes them show even if the option is
/// off (the mode is then 2, the default numbering).
fn window_copy_set_line_numbers1(id: ModeId, enabled: bool, force: bool) {
    let Some(option) = window_copy_window_options(id, |oo| oo.number("copy-mode-line-numbers"))
    else {
        return;
    };
    let active = window_copy_line_numbers_active(id);
    let line_numbers = if !enabled {
        0
    } else if force && option == window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF as i64 {
        2
    } else {
        1
    };
    let changed = window_copy_with(id, |data, _| {
        if data.line_numbers == line_numbers && active == enabled {
            return false;
        }
        data.line_numbers = line_numbers;
        true
    });
    if changed == Some(true) {
        window_copy_redraw_screen(id);
    }
}

fn window_copy_cmd_line_numbers_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_set_line_numbers1(cs.id, true, true);
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_line_numbers_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_set_line_numbers1(cs.id, false, false);
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

/// Set or clear the kept column. The column of the cursor now is the one to keep.
fn window_copy_keep_column_set(id: ModeId, keepflag: bool) {
    let onemore = !window_copy_vi(id);
    window_copy_with(id, |data, gd| {
        if data.keepflag != keepflag {
            data.keepflag = keepflag;
            data.lastcx = data.cx;
            data.lastsx = window_copy_line_limit(gd, data.cursor_line(gd), onemore);
        }
    });
}

fn window_copy_cmd_keep_column_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_keep_column_set(cs.id, true);
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_keep_column_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_keep_column_set(cs.id, false);
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_keep_column_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let keepflag = window_copy_with(cs.id, |data, _| data.keepflag) == Some(true);
    window_copy_keep_column_set(cs.id, !keepflag);
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_line_numbers_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_set_line_numbers1(cs.id, !window_copy_line_numbers_active(cs.id), true);
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

/// Write the line `py` of the screen of the mode to a context.
pub fn window_copy_write_line(id: ModeId, ctx: &mut screen_write_ctx<'_>, py: u32) {
    let Some(pane) = window_copy_pane_id(id) else {
        return;
    };
    let Some(w) = pane_window_id(pane) else {
        return;
    };
    let Some((sx, hsize, width, cy, oy)) = window_copy_with_data(id, |data| {
        (
            data.screen.size_x(),
            data.backing.hsize(),
            data.line_width,
            data.cy,
            data.oy,
        )
    }) else {
        return;
    };

    let mode = window_copy_line_number_mode(id);
    let content_sx = sx.saturating_sub(width);

    let mut ft = FormatTree::defaulted(None, None, None, None, Some(pane));
    let st = CopyStyles::new(w, &mut ft, width != 0);

    if width != 0 {
        let current = py == cy;
        let line_number = mode.number(py, cy, oy, hsize);
        ctx.cursormove(0, py as i32, 0);
        screen_write_nputs!(
            ctx,
            width as isize,
            if current {
                &st.current_number
            } else {
                &st.number
            },
            "{:>1$} ",
            line_number,
            width as usize - 1,
        );
    }

    window_copy_write_one(id, ctx, width, py, hsize - oy + py, content_sx, &st);

    // The images of the line go with its cells. The text that follows removes the images that it
    // covers, as the output of a program does.
    #[cfg(feature = "images")]
    let flags = ctx.flags;
    #[cfg(feature = "images")]
    {
        window_copy_write_images(id, ctx, py, (width, content_sx), hsize - oy + py);
        ctx.flags |= SCREEN_WRITE_INPUT;
    }

    let Some((region, hide_position, cx)) = window_copy_with_data(id, |data| {
        (
            data.screen.rupper < data.screen.rlower,
            data.hide_position,
            data.cx,
        )
    }) else {
        return;
    };
    if py == 0 && region && !hide_position {
        let value = window_copy_window_options(id, |oo| oo.string("copy-mode-position-format"))
            .unwrap_or_default();
        if !value.is_empty() {
            // The text is a C string: it ends at its first NUL byte.
            let expanded = ft.expand(&value);
            let expanded = until_nul(&expanded);
            if !expanded.is_empty() {
                ctx.cursormove(width as i32, 0, 0);
                format_draw(ctx, &st.position, content_sx, expanded, None, false);
            }
        }
    }

    // With line numbers the view moves to the cursor instead.
    if width == 0 && py == cy && cx >= sx {
        ctx.cursormove(sx.saturating_sub(1) as i32, py as i32, 0);
        ctx.putc(&GRID_DEFAULT_CELL, b'$');
    }

    #[cfg(feature = "images")]
    {
        ctx.flags = flags;
    }
}

/// Put the images of the line `fy` of the backing grid on the line `py` of the screen of the mode,
/// from the column `px` on, `nx` columns of them.
#[cfg(feature = "images")]
fn window_copy_write_images(
    id: ModeId,
    ctx: &screen_write_ctx<'_>,
    py: u32,
    (px, nx): (u32, u32),
    fy: u32,
) {
    let refresh = window_copy_with_data(id, |data| {
        let gd = data.screen.grid_mut();
        let dy = gd.hsize + py;
        crate::image_grid::image_grid_free_line(gd, dy);
        crate::image_grid::image_grid_copy_area(
            gd,
            px,
            dy,
            data.backing.grid(),
            data.ox,
            fy,
            nx,
            1,
        );
        data.image_refresh
    });
    if refresh == Some(true) {
        crate::image_grid::image_redraw_area(ctx, px, py, nx, 1);
    }
}

/// Damage the images with the next draw of the lines if the view shows other lines of the history.
#[cfg(feature = "images")]
fn window_copy_update_image_refresh(id: ModeId) {
    window_copy_with_data(id, |data| {
        let base = data.backing.hsize() - data.oy;
        data.image_refresh = data.image_base != Some(base);
        data.image_base = Some(base);
    });
}

/// Do the lines of the history that the view shows have images?
#[cfg(feature = "images")]
fn window_copy_visible_has_images(id: ModeId) -> bool {
    window_copy_with(id, |data, gd| {
        let (sx, sy) = (data.screen.size_x(), data.screen.size_y());
        crate::image_grid::image_grid_area_has_images(gd, 0, gd.hsize - data.oy, sx, sy)
    }) == Some(true)
}

/// The first line and the number of lines to draw again when the cursor goes from the line `old_y`
/// to the line `new_y` of the screen, with a selection of the kind `sel` on a screen of `sy` lines
/// that the view moved by `oy` lines.
pub fn window_copy_redraw_selection(id: ModeId, old_y: u32) {
    let Some(new_y) = window_copy_with(id, |data, _| data.cy) else {
        return;
    };
    let start = old_y.min(new_y);
    window_copy_redraw_lines(id, start, old_y.max(new_y) - start + 1);
}

/// Write the lines `py` to `py + ny` of the screen of the mode to a context, and put the cursor of
/// the context where the cursor of the mode is.
fn window_copy_write_lines_and_cursor(
    id: ModeId,
    ctx: &mut screen_write_ctx<'_>,
    py: u32,
    ny: u32,
) {
    for i in py..(py + ny) {
        window_copy_write_line(id, ctx, i);
    }
    let Some((cx, cy)) = window_copy_with_data(id, |data| (data.cx, data.cy)) else {
        return;
    };
    ctx.cursormove(window_copy_cursor_offset(id, cx) as i32, cy as i32, 0);
}

pub fn window_copy_redraw_lines(id: ModeId, mut py: u32, mut ny: u32) {
    let Some(pane) = window_copy_pane_id(id) else {
        return;
    };

    // A view that moved sideways changes all the lines.
    if window_copy_update_view(id) {
        (py, ny) = (0, window_copy_view(id).sy);
    }
    #[cfg(feature = "images")]
    window_copy_update_image_refresh(id);
    let numbers = window_copy_with_data(id, |data| data.line_width != 0) == Some(true);

    // With line numbers, and under an overlay scrollbar, the pane is redrawn by the scene, not
    // written to the tty.
    let ctx = if numbers || window_pane_scrollbar_overlay_visible_id(pane) {
        window_copy_start_ctx(id, ModeCtx::Screen)
    } else {
        screen_write_start_pane_id(pane)
    };
    let Some(mut ctx) = ctx else {
        return;
    };
    window_copy_write_lines_and_cursor(id, &mut ctx, py, ny);
    ctx.stop();

    if numbers {
        window_pane_set_flags_id(
            pane,
            window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR,
        );
    } else {
        window_pane_scrollbar_redraw_id(pane);
    }
}

pub fn window_copy_redraw_screen(id: ModeId) {
    if let Some(sy) = window_copy_with(id, |data, _| data.screen.grid().sy) {
        window_copy_redraw_lines(id, 0, sy);
    }
}

/// The styles of the pane changed.
fn window_copy_mode_style_changed(id: ModeId) {
    let Some(selecting) = window_copy_with(id, |data, _| data.screen.sel.is_some()) else {
        return;
    };
    if selecting {
        window_copy_set_selection(id, 0, 1);
    }
    window_copy_redraw_screen(id);
}

/// A step of what to draw again after the cursor moved.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum CursorRedraw {
    /// All the lines.
    Screen,
    /// The line `y` of the screen.
    Line(u32),
    /// No line: only the cursor of the pane moves.
    CursorOnly,
}

/// What to draw again after the cursor moved from `old_cx`,`old_cy` to `cx`,`cy` on a screen that
/// is `sx` wide. `numbers` is the width of the line numbers (0: there are none), `selecting` says
/// that there is a selection, and `cursor_line` that the line of the cursor has a style.
fn window_copy_cursor_redraw(
    numbers: u32,
    selecting: bool,
    cursor_line: bool,
    old: (u32, u32),
    new: (u32, u32),
    sx: u32,
) -> [Option<CursorRedraw>; 2] {
    let ((old_cx, old_cy), (cx, cy)) = (old, new);

    if numbers != 0 {
        if selecting || old_cy != cy {
            return [Some(CursorRedraw::Screen), None];
        }
        return [Some(CursorRedraw::CursorOnly), None];
    }
    if old_cy != cy && cursor_line {
        return [
            Some(CursorRedraw::Line(old_cy)),
            Some(CursorRedraw::Line(cy)),
        ];
    }
    let first = (old_cx == sx).then_some(CursorRedraw::Line(old_cy));
    if cx == sx {
        // The first one is the old line, if there is one; it is the only line then.
        if first.is_none() {
            return [Some(CursorRedraw::Line(cy)), None];
        }
        return [first, Some(CursorRedraw::Line(cy))];
    }
    [first, Some(CursorRedraw::CursorOnly)]
}

impl window_copy_mode_data {
    /// Put the cursor at cx,cy. The column is cut to the line, unless a rectangle selection is on:
    /// it may go past the end of the line then, as in vi with virtualedit=block set. `vi` is true
    /// with mode-keys vi. It gives the old position of the cursor.
    fn set_cursor(
        &mut self,
        gd: &grid,
        vi: bool,
        mut cx: u32,
        cy: u32,
        keep_column: bool,
    ) -> (u32, u32) {
        if !keep_column && !self.rectflag && cy < self.screen.grid().sy {
            let py = (gd.hsize + cy).wrapping_sub(self.oy);
            // C 3.7 still sets allow_onemore from "a rectangle with a selection" here, which is
            // never true: the rectangle case is excluded above.
            let maxx = window_copy_line_limit(gd, py, !vi);
            if cx > maxx {
                cx = maxx;
            }
        }

        let old = (self.cx, self.cy);
        self.cx = cx;
        self.cy = cy;
        old
    }
}

/// Put the cursor of the pane at the cursor of the mode, with no other change.
fn window_copy_move_pane_cursor(id: ModeId) {
    let Some(wp) = window_copy_pane_id(id) else {
        return;
    };
    let Some((cx, cy)) = window_copy_with(id, |data, _| (data.cx, data.cy)) else {
        return;
    };
    screen_write_pane_cursormove(wp, window_copy_cursor_offset(id, cx) as i32, cy as i32);
}

pub fn window_copy_update_cursor(id: ModeId, cx: u32, cy: u32) {
    window_copy_update_cursor_keeping(id, cx, cy, false);
}

/// Move the cursor of the mode and draw it: with `keep_column` it may be after the end of the line.
fn window_copy_update_cursor_keeping(id: ModeId, cx: u32, cy: u32, keep_column: bool) {
    let vi = window_copy_vi(id);
    let Some((old, new, selecting, sx)) = window_copy_with(id, |data, gd| {
        let old = data.set_cursor(gd, vi, cx, cy, keep_column);
        (
            old,
            (data.cx, data.cy),
            data.selection_active(),
            data.screen.grid().sx,
        )
    }) else {
        return;
    };
    // A view that moved sideways changes all the lines.
    if window_copy_update_view(id) {
        window_copy_redraw_screen(id);
        return;
    }
    let steps = window_copy_cursor_redraw(
        window_copy_with_data(id, |data| data.line_width).unwrap_or(0),
        selecting,
        window_copy_cursor_line_active(id),
        old,
        new,
        sx,
    );
    for step in steps.into_iter().flatten() {
        match step {
            CursorRedraw::Screen => window_copy_redraw_screen(id),
            CursorRedraw::Line(y) => window_copy_redraw_lines(id, y, 1),
            CursorRedraw::CursorOnly => window_copy_move_pane_cursor(id),
        }
    }
}

pub fn window_copy_start_selection(id: ModeId) {
    window_copy_with(id, window_copy_mode_data::start_selection);

    window_copy_set_selection(id, 1, 0);
}

pub fn window_copy_update_selection(id: ModeId, may_redraw: i32, no_reset: i32) -> i32 {
    let Some((true, words)) = window_copy_with(id, |data, _| {
        (data.selection_active(), data.selflag == selflag::SEL_WORD)
    }) else {
        return 0;
    };
    let changed = window_copy_set_selection(id, may_redraw, no_reset);
    // A word can end below or above the lines that the cursor moved over.
    if words && may_redraw != 0 {
        window_copy_redraw_screen(id);
    }
    changed
}

/// Update the visible selection after the view has changed. If the mouse is not dragging, keep
/// the selection endpoints anchored to the same text.
fn window_copy_update_selection_view(id: ModeId, may_redraw: i32, no_reset: i32) -> i32 {
    let Some((dragging, ends)) = window_copy_with(id, |data, _| {
        (
            data.cursordrag != cursordrag::CURSORDRAG_NONE,
            (data.selx, data.sely, data.endselx, data.endsely),
        )
    }) else {
        return 0;
    };
    if dragging {
        return window_copy_update_selection(id, may_redraw, no_reset);
    }

    let changed = window_copy_update_selection(id, may_redraw, 1);

    window_copy_with(id, |data, _| {
        (data.selx, data.sely, data.endselx, data.endsely) = ends;
    });
    changed
}

/// Whether x,y (a position on the screen) is inside the selection, and which end of the selection
/// is the nearer: (inside, `on_start`, `on_end`).
fn window_copy_mouse_in_selection(id: ModeId, x: u32, y: u32) -> (bool, bool, bool) {
    window_copy_with(id, |data, gd| data.mouse_in_selection(gd, x, y)).unwrap_or_default()
}

pub fn window_copy_set_selection(id: ModeId, may_redraw: i32, no_reset: i32) -> i32 {
    let vi = window_copy_vi(id);
    let Some(Some((sx, sy, endsx, endsy))) = window_copy_with(id, |data, gd| {
        data.synchronize_cursor(gd, vi, no_reset != 0);

        // Adjust the selection.
        let (startrelpos, sx, sy) = data.adjust_selection(gd, data.selx, data.sely);

        // Adjust the end of selection.
        let (endrelpos, endsx, endsy) = data.adjust_selection(gd, data.endselx, data.endsely);

        // Selection is outside of the current screen
        if startrelpos == endrelpos
            && startrelpos != window_copy_rel_pos::WINDOW_COPY_REL_POS_ON_SCREEN
        {
            screen_hide_selection(&mut data.screen);
            return None;
        }
        Some((sx, sy, endsx, endsy))
    }) else {
        return 0;
    };

    // Set colours and selection.
    let Some(wp) = window_copy_pane_id(id) else {
        return 0;
    };
    let Some(w) = pane_window_id(wp) else {
        return 0;
    };
    let mut gc = GRID_DEFAULT_CELL;
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, None, None, Some(wp));
    if !OptionsSource::Window(w).style_apply(&mut gc, c"copy-mode-selection-style", &mut ft) {
        return 0;
    }
    drop(ft);
    gc.flags |= grid_flag::NOPALETTE;
    let Some(redraw) = window_copy_with(id, |data, _| {
        // The selection has the columns of the text; the screen shows them from its offset.
        screen_set_selection(
            &mut data.screen,
            sx,
            sy,
            endsx,
            endsy,
            data.rectflag as u32,
            data.modekeys,
            &gc,
        );
        screen_set_selection_offset(&mut data.screen, data.line_width, data.ox);
        (data.rectflag, data.cy, data.cursordrag)
    }) else {
        return 0;
    };

    let (rectflag, cy, drag) = redraw;
    if rectflag && may_redraw != 0 {
        // Can't rely on the caller to redraw the right lines for
        // rectangle selection - find the highest line and the number
        // of lines, and redraw just past that in both directions
        if drag == cursordrag::CURSORDRAG_ENDSEL {
            if sy < cy {
                window_copy_redraw_lines(id, sy, cy - sy + 1);
            } else {
                window_copy_redraw_lines(id, cy, sy - cy + 1);
            }
        } else if endsy < cy {
            window_copy_redraw_lines(id, endsy, cy - endsy + 1);
        } else {
            window_copy_redraw_lines(id, cy, endsy - cy + 1);
        }
    }

    1
}

/// The text that a copy takes: the text of the selection, or the search match at the cursor if
/// there is no selection. It is none if there is neither. Behave according to mode-keys. If it is
/// emacs, copy like emacs, keeping the top-left-most character, and dropping the bottom-right-most,
/// regardless of copy direction. If it is vi, also keep bottom-right-most character.
///
/// The text of a selection can be empty: a copy then still runs its command and sets the clipboard.
pub fn window_copy_get_selection(id: ModeId) -> Option<Vec<u8>> {
    let emacs = window_copy_emacs(id);
    window_copy_with(id, |data, gd| {
        if !data.selection_active() {
            return data.match_at_cursor(gd).filter(|t| !t.is_empty());
        }
        data.selection_text(gd, emacs)
    })
    .flatten()
}

/// Copy text to the clipboard of the terminal (if `set_clip` and the option set-clipboard allow it)
/// and to a new automatic paste buffer (if `set_paste`); the name of the buffer starts with the
/// prefix, or with "buffer" if there is none.
pub fn window_copy_copy_buffer(
    id: ModeId,
    prefix: Option<&[u8]>,
    buf: &[u8],
    set_paste: bool,
    set_clip: bool,
) {
    if let Some(wp) = window_copy_pane_id(id)
        && set_clip
        && options_global_number("set-clipboard") != 0
    {
        let mut redraw = window_pane_flags::empty();
        let flags = with_state(|st| st.panes.with_any(wp, |p| p.flags))
            .unwrap_or(window_pane_flags::empty());
        if window_copy_line_numbers_active(id) && flags.intersects(window_pane_flags::PANE_REDRAW) {
            // Clear PANE_REDRAW so the clipboard write is not skipped.
            redraw = window_pane_flags::PANE_REDRAW;
            window_pane_clear_flags_id(wp, window_pane_flags::PANE_REDRAW);
        }
        screen_write_pane_setselection(wp, buf);
        window_pane_set_flags_id(wp, redraw);
        events_fire_pane("pane-set-clipboard", wp);
    }

    if set_paste {
        paste_add_bytes(prefix.unwrap_or(b"buffer"), buf);
    }
}

/// The handler of the job of a pipe: the job has no input but the selection, and nothing reads its
/// output.
struct CopyPipeJob;

impl JobHandler for CopyPipeJob {}

/// Write the selection to the input of a command (the option copy-command if there is no command,
/// or it is empty), and give the selection (none if there is no text).
pub fn window_copy_pipe_run(
    id: ModeId,
    s: Option<SessionId>,
    cmd: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let buf = window_copy_get_selection(id);
    if let Some(buf) = &buf {
        window_copy_pipe_buffer(s, cmd, buf);
    }
    buf
}

/// Write `buf` to the input of a command (the option copy-command if there is no command, or it is
/// empty).
fn window_copy_pipe_buffer(s: Option<SessionId>, cmd: Option<&[u8]>, buf: &[u8]) {
    let global = options_global_string("copy-command");
    let cmd = cmd
        .filter(|cmd| !cmd.is_empty())
        .or(Some(&global))
        .filter(|cmd| !cmd.is_empty());
    if let Some(cmd) = cmd {
        let spec = JobSpec {
            cmd: Some(cmd),
            argv: &[],
            env: None,
            session: s,
            cwd: None,
            flags: job_flag::JOB_NOWAIT,
            sx: -1,
            sy: -1,
        };
        if let Some(job) = job_start(&spec, Rc::new(CopyPipeJob)) {
            job_write_id(job, buf);
        }
    }
}

/// The range of the current command output as (sx, sy, ex, ey), or of the whole grid with `all`.
fn window_copy_get_output_range(id: ModeId, all: bool) -> Option<(u32, u32, u32, u32)> {
    window_copy_with(id, |data, gd| {
        if !all {
            let cy = data.cursor_line(gd);
            return grid_reader::new(gd, data.cx, cy).output_range();
        }
        let ey = gd.hsize + gd.sy - 1;
        let ex = grid_peek_line(gd, ey).map_or(0, |gl| u32::from(gl.cellused));
        Some((0, 0, ex, ey))
    })
    .flatten()
}

/// The text from sx,sy up to ex,ey, or none if there is none.
fn window_copy_get_grid_range(
    id: ModeId,
    (sx, sy, ex, ey): (u32, u32, u32, u32),
) -> Option<Vec<u8>> {
    let mut buf = window_copy_with(id, |_, gd| {
        let mut buf = Vec::new();
        for i in sy..=ey {
            let first = if i == sy { sx } else { 0 };
            let last = if i == ey { ex } else { gd.sx };
            window_copy_copy_line(gd, &mut buf, i, first, last);
        }
        buf
    })?;
    if buf.last() == Some(&b'\n') {
        buf.pop();
    }
    Some(buf).filter(|buf| !buf.is_empty())
}

/// The text of the current command output (see `window_copy_get_output_range`).
fn window_copy_get_output(id: ModeId, all: bool) -> Option<Vec<u8>> {
    window_copy_get_grid_range(id, window_copy_get_output_range(id, all)?)
}

fn window_copy_cmd_select_output(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let id = cs.id;
    // An empty output selects nothing.
    let Some(range) = window_copy_get_output_range(id, cs.wargs.has(b'a'))
        .filter(|&range| window_copy_get_grid_range(id, range).is_some())
    else {
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    };
    let (sx, sy, mut ex, mut ey) = range;

    window_copy_clear_selection(id);
    window_copy_with(id, |data, _| {
        data.lineflag = line_sel::LINE_SEL_NONE;
        data.rectflag = false;
        data.selflag = selflag::SEL_CHAR;
    });
    window_copy_scroll_to(id, sx, sy, true);
    window_copy_start_selection(id);

    // The end is inclusive in vi mode, so step back onto the last cell.
    if window_copy_vi(id) {
        window_copy_with(id, |_, gd| {
            ex = ex.min(window_copy_copy_line_length(gd, ey).0);
            if ex == 0 && ey > 0 {
                ey -= 1;
                let (length, wrapped) = window_copy_copy_line_length(gd, ey);
                ex = length - u32::from(wrapped && length > 0);
            } else {
                let mut gr = grid_reader::new(gd, ex, ey);
                gr.cursor_left(1);
                (ex, ey) = gr.get_cursor();
            }
        });
    }
    window_copy_scroll_to(id, ex, ey, true);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_copy_output(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let set_paste = !cs.wargs.has(b'P');
    let set_clip = !cs.wargs.has(b'C');
    let prefix = cs.wargs.string(0).map(|arg| window_copy_expand(cs, arg));

    if cs.s.is_some()
        && let Some(buf) = window_copy_get_output(cs.id, cs.wargs.has(b'a'))
    {
        window_copy_copy_buffer(cs.id, prefix.as_deref(), &buf, set_paste, set_clip);
    }
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_copy_pipe_output(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let set_paste = !cs.wargs.has(b'P');
    let set_clip = !cs.wargs.has(b'C');
    let prefix = cs.wargs.string(1).map(|arg| window_copy_expand(cs, arg));
    let command = cs
        .wargs
        .string(0)
        .filter(|arg| cs.s.is_some() && !arg.is_empty())
        .map(|arg| window_copy_expand(cs, arg));

    if cs.s.is_some()
        && let Some(buf) = window_copy_get_output(cs.id, cs.wargs.has(b'a'))
    {
        window_copy_pipe_buffer(cs.s, command.as_deref(), &buf);
        window_copy_copy_buffer(cs.id, prefix.as_deref(), &buf, set_paste, set_clip);
    }
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

fn window_copy_cmd_pipe_output(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let command = cs
        .wargs
        .string(0)
        .filter(|arg| cs.s.is_some() && !arg.is_empty())
        .map(|arg| window_copy_expand(cs, arg));

    if cs.s.is_some()
        && let Some(buf) = window_copy_get_output(cs.id, cs.wargs.has(b'a'))
    {
        window_copy_pipe_buffer(cs.s, command.as_deref(), &buf);
    }
    window_copy_clear_selection(cs.id);
    window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
}

/// Open the text in an editor: the command of the argument, or the option editor. The new text of
/// the editor is not used.
fn window_copy_open_buffer(cs: &window_copy_cmd_state, c: ClientId, buf: &[u8]) {
    let editor = cs
        .wargs
        .string(0)
        .filter(|arg| !arg.is_empty())
        .map(|arg| window_copy_expand(cs, arg));
    spawn_editor(c, buf, editor.as_deref(), Box::new(|_| {}));
}

fn window_copy_cmd_open_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    if let Some(c) = cs.c
        && window_copy_with(cs.id, |data, _| data.selection_active()) == Some(true)
        && let Some(buf) = window_copy_get_selection(cs.id)
    {
        window_copy_open_buffer(cs, c, &buf);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_open_output(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    if let Some(c) = cs.c
        && let Some(buf) = window_copy_get_output(cs.id, cs.wargs.has(b'a'))
    {
        window_copy_open_buffer(cs, c, &buf);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

/// Write the selection to the input of a command, and copy it as `window_copy_copy_buffer` does.
pub fn window_copy_copy_pipe(
    id: ModeId,
    s: Option<SessionId>,
    prefix: Option<&[u8]>,
    cmd: Option<&[u8]>,
    set_paste: bool,
    set_clip: bool,
) {
    if let Some(buf) = window_copy_pipe_run(id, s, cmd) {
        window_copy_copy_buffer(id, prefix, &buf, set_paste, set_clip);
    }
}

/// Copy the selection as `window_copy_copy_buffer` does.
pub fn window_copy_copy_selection(
    id: ModeId,
    prefix: Option<&[u8]>,
    set_paste: bool,
    set_clip: bool,
) {
    if let Some(buf) = window_copy_get_selection(id) {
        window_copy_copy_buffer(id, prefix, &buf, set_paste, set_clip);
    }
}

pub fn window_copy_append_selection(id: ModeId) {
    let Some(mut buf) = window_copy_get_selection(id) else {
        return;
    };

    if options_global_number("set-clipboard") != 0
        && let Some(wp) = window_copy_pane_id(id)
    {
        screen_write_pane_setselection(wp, &buf);
        events_fire_pane("pane-set-clipboard", wp);
    }

    // The buffer may be replaced by paste_set_bytes below, so the name is a copy. The text of
    // the newest automatic buffer goes before the selection.
    let bufname = paste_top_name();
    if let Some(old) = bufname.as_deref().and_then(paste_data_by_name) {
        buf.splice(0..0, old);
    }
    // An error leaves the buffers as they are.
    let _ = paste_set_bytes(&buf, bufname.as_deref());
}

/// The text of a charset cell: the string that the terminal draws for the character (none if the
/// character has none or its string is too long).
fn window_copy_acs_text(ch: u8) -> Option<&'static [u8]> {
    // With no tty the character is looked up in the static table only.
    let s = until_nul(tty_acs_get(ch)?);
    (s.len() <= UTF8_SIZE).then_some(s)
}

/// The length of a line for a copy, and if the line was wrapped at the screen edge and all of it
/// is on the screen: such a line keeps its spaces (its full length).
fn window_copy_copy_line_length(gd: &grid, sy: u32) -> (u32, bool) {
    match grid_peek_line(gd, sy) {
        Some(gl)
            if gl.flags.intersects(grid_line_flag::WRAPPED) && u32::from(gl.cellsize) <= gd.sx =>
        {
            (u32::from(gl.cellsize), true)
        }
        _ => (grid_line_length(gd, sy), false),
    }
}

/// Append the text of the cells from `sx` up to `ex` (not included) of a line of the grid to `buf`,
/// and a new line if the line was not wrapped.
fn window_copy_copy_line(gd: &grid, buf: &mut Vec<u8>, sy: u32, mut sx: u32, mut ex: u32) {
    if sx > ex || grid_peek_line(gd, sy).is_none() {
        return;
    }
    let (xx, wrapped) = window_copy_copy_line_length(gd, sy);

    if ex > xx {
        ex = xx;
    }
    if sx > xx {
        sx = xx;
    }

    for i in sx..ex {
        let gc = grid_get_cell(gd, i, sy);
        if gc.flags.intersects(grid_flag::PADDING) {
            continue;
        }
        if gc.flags.intersects(grid_flag::TAB) {
            buf.push(b'\t');
            continue;
        }
        let ud = &gc.data;
        if ud.size == 1
            && gc.attr.intersects(grid_attr::GRID_ATTR_CHARSET)
            && let Some(s) = window_copy_acs_text(ud.data[0])
        {
            buf.extend_from_slice(s);
        } else {
            buf.extend_from_slice(&ud.data[..ud.size as usize]);
        }
    }

    // Only add a newline if the line wasn't wrapped.
    if !wrapped || ex != xx {
        buf.push(b'\n');
    }
}

pub fn window_copy_clear_selection(id: ModeId) {
    let vi = window_copy_vi(id);
    if let Some(Some((px, cy))) = window_copy_with(id, |data, gd| {
        data.clear_selection(gd, vi).map(|px| (px, data.cy))
    }) {
        window_copy_update_cursor(id, px, cy);
    }
}

pub fn window_copy_in_set(id: ModeId, px: u32, py: u32, set: &[u8]) -> bool {
    window_copy_with(id, |_, gd| grid_in_set(gd, px, py, set) != 0).unwrap_or(false)
}

pub fn window_copy_find_length(id: ModeId, py: u32) -> u32 {
    window_copy_with(id, |_, gd| grid_line_length(gd, py)).unwrap_or(0)
}

/// The last x position the cursor may have on a line: the length of the line if the cursor can
/// move into the extra cell after the text (`onemore`), else the position of its last cell.
fn window_copy_line_limit(gd: &grid, py: u32, onemore: bool) -> u32 {
    if onemore {
        grid_line_length(gd, py)
    } else {
        grid_line_limit(gd, py)
    }
}

/// The last x position the cursor may have on a line: with mode-keys vi it cannot be in the extra
/// cell after the text, unless `allow_onemore` is set (a rectangle selection).
pub fn window_copy_cursor_limit(id: ModeId, py: u32, allow_onemore: bool) -> u32 {
    let vi = window_copy_vi(id);
    window_copy_with(id, |_, gd| {
        window_copy_line_limit(gd, py, allow_onemore || !vi)
    })
    .unwrap_or(0)
}

/// Where a move would take the cursor, a position of the backing grid. The cursor does not move.
fn window_copy_cursor_peek(id: ModeId, mv: CursorMove) -> (u32, u32) {
    let vi = window_copy_vi(id);
    window_copy_with(id, |data, gd| {
        data.cursor_target(gd, vi, mv)
            .unwrap_or((data.cx, data.cursor_line(gd)))
    })
    .unwrap_or_default()
}

/// Move the cursor, and scroll the view if the cursor leaves the screen (`no_reset` is for the
/// selection of a word with the mouse).
fn window_copy_cursor_move(id: ModeId, mv: CursorMove, no_reset: i32) {
    let vi = window_copy_vi(id);
    let Some(Some((hsize, sy, oy, oldy, px, py))) = window_copy_with(id, |data, gd| {
        let (px, py) = data.cursor_target(gd, vi, mv)?;
        Some((gd.hsize, gd.sy, data.oy, data.cy, px, py))
    }) else {
        return;
    };
    if mv.goes_down() {
        window_copy_acquire_cursor_down(id, hsize, sy, oy, oldy, px, py, no_reset);
    } else {
        window_copy_acquire_cursor_up(id, hsize, oy, oldy, px, py);
    }
}

pub fn window_copy_other_end(id: ModeId) {
    let vi = window_copy_vi(id);
    if window_copy_with(id, |data, gd| data.other_end(gd, vi)) != Some(true) {
        return;
    }

    window_copy_update_selection(id, 1, 1);
    window_copy_redraw_screen(id);
}

/// The place of the view and of the cursor, and the sizes of the screens, copied out of the data.
#[derive(Copy, Clone, Default)]
struct CopyView {
    cx: u32,
    cy: u32,
    oy: u32,
    lastcx: u32,
    sely: u32,
    endsely: u32,
    /// The line that the cursor is on in the backing grid.
    line: u32,
    lineflag: Option<line_sel>,
    rectflag: bool,
    keepflag: bool,
    /// There is no selection, or it is not a rectangle.
    norectsel: bool,
    /// The lines of the screen of the mode.
    sy: u32,
    /// The columns of the backing grid.
    bsx: u32,
}

impl CopyView {
    /// Is the line mode `mode` on?
    fn line_is(&self, mode: line_sel) -> bool {
        self.lineflag == Some(mode)
    }
}

/// Copy the place of the view and of the cursor out of the data (the default if the mode is gone).
fn window_copy_view(id: ModeId) -> CopyView {
    window_copy_with(id, |data, gd| CopyView {
        cx: data.cx,
        cy: data.cy,
        oy: data.oy,
        lastcx: data.lastcx,
        sely: data.sely,
        endsely: data.endsely,
        line: gd.hsize + data.cy - data.oy,
        lineflag: Some(data.lineflag),
        rectflag: data.rectflag,
        keepflag: data.keepflag,
        norectsel: data.screen.sel.is_none() || !data.rectflag,
        sy: data.screen.grid().sy,
        bsx: gd.sx,
    })
    .unwrap_or_default()
}

/// Draw the line of the cursor again, and the line after it unless the cursor is on the last line
/// of the screen (`sy` lines).
fn window_copy_redraw_cursor_line(id: ModeId, sy: u32) {
    let cy = window_copy_view(id).cy;
    if cy == sy - 1 {
        window_copy_redraw_lines(id, cy, 1);
    } else {
        window_copy_redraw_lines(id, cy, 2);
    }
}

/// The steps that the cursor functions share after the cursor moved up or down: keep the column in
/// the line that the cursor is on, and put the cursor at the end or the start of the line with a
/// line selection.
fn window_copy_cursor_fix(id: ModeId, norectsel: bool) {
    if norectsel {
        let v = window_copy_view(id);
        let px = window_copy_cursor_limit(id, v.line, false);
        if window_copy_with(id, |data, _| data.follows_end_of_line(px)) == Some(true) {
            window_copy_update_cursor(id, px, v.cy);
            if window_copy_update_selection(id, 1, 0) != 0 {
                window_copy_redraw_lines(id, window_copy_view(id).cy, 1);
            }
        }
    }

    let v = window_copy_view(id);
    if v.line_is(line_sel::LINE_SEL_LEFT_RIGHT) {
        let px = if v.rectflag {
            v.bsx
        } else {
            window_copy_find_length(id, v.line)
        };
        window_copy_update_cursor(id, px, v.cy);
        if window_copy_update_selection(id, 1, 0) != 0 {
            window_copy_redraw_lines(id, window_copy_view(id).cy, 1);
        }
    } else if v.line_is(line_sel::LINE_SEL_RIGHT_LEFT) {
        window_copy_update_cursor(id, 0, v.cy);
        if window_copy_update_selection(id, 1, 0) != 0 {
            window_copy_redraw_lines(id, window_copy_view(id).cy, 1);
        }
    }
}

/// Remember the column of the cursor before it moves to another line: if the cursor is not at the
/// end of its line, the column and the length of the line are the last ones. It gives the view.
fn window_copy_cursor_note(id: ModeId) -> CopyView {
    let v = window_copy_view(id);
    let ox = window_copy_cursor_limit(id, v.line, false);
    window_copy_with(id, |data, _| {
        if v.norectsel && (data.keepflag || data.cx != ox) {
            data.lastcx = data.cx;
            data.lastsx = ox;
        }
    });
    v
}

/// Is the mouse dragging an end of the selection?
fn window_copy_dragging(id: ModeId) -> bool {
    window_copy_with(id, |data, _| data.cursordrag != cursordrag::CURSORDRAG_NONE) == Some(true)
}

pub fn window_copy_cursor_up(id: ModeId, scroll_only: i32) {
    let v = window_copy_cursor_note(id);
    let norectsel = v.norectsel;

    if v.line_is(line_sel::LINE_SEL_LEFT_RIGHT) && v.line == v.sely {
        window_copy_other_end(id);
    }

    // With vi keys the cursor stays on the same text when the view scrolls, unless dragging.
    if scroll_only != 0 && !window_copy_dragging(id) && window_copy_vi(id) {
        let v = window_copy_view(id);
        if v.cy < v.sy - 1 {
            window_copy_update_cursor_keeping(id, v.cx, v.cy + 1, v.keepflag);
        }
    }

    let v = window_copy_view(id);
    if scroll_only != 0 || v.cy == 0 {
        if norectsel {
            window_copy_with(id, |data, _| data.cx = data.lastcx);
        }
        window_copy_scroll_down(id, 1);
        if scroll_only != 0 {
            window_copy_redraw_cursor_line(id, v.sy);
        }
    } else {
        if norectsel {
            window_copy_update_cursor_keeping(id, v.lastcx, v.cy - 1, v.keepflag);
        } else {
            window_copy_update_cursor(id, v.cx, v.cy - 1);
        }
        if window_copy_update_selection(id, 1, 0) != 0 {
            window_copy_redraw_cursor_line(id, v.sy);
        }
    }

    window_copy_cursor_fix(id, norectsel);
}

pub fn window_copy_cursor_down(id: ModeId, scroll_only: i32) {
    let v = window_copy_cursor_note(id);
    let norectsel = v.norectsel;

    if v.line_is(line_sel::LINE_SEL_RIGHT_LEFT) && v.line == v.endsely {
        window_copy_other_end(id);
    }

    // With vi keys the cursor stays on the same text when the view scrolls, unless dragging.
    if scroll_only != 0 && !window_copy_dragging(id) && window_copy_vi(id) {
        let v = window_copy_view(id);
        if v.cy > 0 {
            window_copy_update_cursor_keeping(id, v.cx, v.cy - 1, v.keepflag);
        }
    }

    let v = window_copy_view(id);
    if scroll_only != 0 || v.cy == v.sy - 1 {
        if norectsel {
            window_copy_with(id, |data, _| data.cx = data.lastcx);
        }
        window_copy_scroll_up(id, 1);
        let cy = window_copy_view(id).cy;
        if scroll_only != 0 && cy > 0 {
            window_copy_redraw_lines(id, cy - 1, 2);
        }
    } else {
        if norectsel {
            window_copy_update_cursor_keeping(id, v.lastcx, v.cy + 1, v.keepflag);
        } else {
            window_copy_update_cursor(id, v.cx, v.cy + 1);
        }
        if window_copy_update_selection(id, 1, 0) != 0 {
            window_copy_redraw_lines(id, window_copy_view(id).cy - 1, 2);
        }
    }

    window_copy_cursor_fix(id, norectsel);
}

pub fn window_copy_cursor_prompt(id: ModeId, direction: i32, start_output: bool) {
    let Some(Some(line)) = window_copy_with(id, |data, gd| {
        data.cursor_prompt(gd, direction, start_output)
    }) else {
        return;
    };
    window_copy_scroll_to(id, 0, line, false);
}

/// Draw the screen again after the view scrolled `ny` lines (`up`: to the newer lines): the lines
/// of the screen move, and only the lines that changed are written. A style for the line of the
/// cursor, and line numbers that are not absolute, change the lines that did not move: all of them
/// are drawn again then.
fn window_copy_scrolled_redraw(id: ModeId, up: bool, ny: u32) {
    let Some(wp) = window_copy_pane_id(id) else {
        return;
    };

    if window_copy_update_view(id) || window_copy_cursor_line_active(id) {
        window_copy_redraw_screen(id);
        return;
    }
    // Images do not move with the lines: all lines are drawn again.
    #[cfg(feature = "images")]
    {
        if window_copy_visible_has_images(id) {
            window_copy_redraw_screen(id);
            return;
        }
        window_copy_update_image_refresh(id);
    }
    let numbers = window_copy_with_data(id, |data| data.line_width != 0) == Some(true);
    if numbers
        && window_copy_line_number_mode(id)
            != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
    {
        window_copy_redraw_screen(id);
        return;
    }
    // The writes of the lines change neither the size, nor the selection, nor the cursor of the
    // mode.
    let Some((sy, selecting, cx, cy)) = window_copy_with_data(id, |data| {
        (
            data.screen.size_y(),
            data.screen.sel.is_some(),
            data.cx,
            data.cy,
        )
    }) else {
        return;
    };
    let ctx = if numbers || window_pane_scrollbar_overlay_visible_id(wp) {
        window_copy_start_ctx(id, ModeCtx::Screen)
    } else {
        screen_write_start_pane_id(wp)
    };
    let Some(mut ctx) = ctx else {
        return;
    };
    ctx.cursormove(0, 0, 0);
    if up {
        ctx.deleteline(ny, 8);
    } else {
        ctx.insertline(ny, 8);
    }
    for line in window_copy_scrolled_lines(up, sy, ny, selecting) {
        window_copy_write_line(id, &mut ctx, line);
    }
    ctx.cursormove(window_copy_cursor_offset(id, cx) as i32, cy as i32, 0);
    ctx.stop();
    if numbers {
        window_pane_set_flags_id(
            wp,
            window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR,
        );
    } else {
        window_pane_scrollbar_redraw_id(wp);
    }
}

/// Mark the matches of the search again if the search left marks and did not time out.
fn window_copy_refresh_marks(id: ModeId) {
    if let Some(Some(regex)) = window_copy_with(id, |data, _| {
        (data.searchmark.is_some() && data.timeout == 0).then_some(data.searchregex)
    }) {
        window_copy_search_marks(id, regex, 1);
    }
}

pub fn window_copy_scroll_up(id: ModeId, ny: u32) {
    let Some(wp) = window_copy_pane_id(id) else {
        return;
    };
    let Some(ny) = window_copy_with(id, |data, _| data.scroll_view_up(ny)) else {
        return;
    };
    if ny == 0 {
        return;
    }
    window_pane_scrollbar_show_id(wp, true);

    window_copy_refresh_marks(id);
    window_copy_update_selection_view(id, 0, 0);
    window_copy_scrolled_redraw(id, true, ny);
}

pub fn window_copy_scroll_down(id: ModeId, ny: u32) {
    let Some(wp) = window_copy_pane_id(id) else {
        return;
    };
    let Some(ny) = window_copy_with(id, |data, gd| data.scroll_view_down(gd.hsize, ny)) else {
        return;
    };
    if ny == 0 {
        return;
    }
    window_pane_scrollbar_show_id(wp, true);

    window_copy_refresh_marks(id);
    window_copy_update_selection_view(id, 0, 0);
    window_copy_scrolled_redraw(id, false, ny);
}

pub fn window_copy_rectangle_set(id: ModeId, rectflag: bool) {
    let vi = window_copy_vi(id);
    if let Some(Some((px, cy))) = window_copy_with(id, |data, gd| {
        data.set_rectangle(gd, vi, rectflag).map(|px| (px, data.cy))
    }) {
        window_copy_update_cursor(id, px, cy);
    }

    window_copy_update_selection(id, 1, 0);
    window_copy_redraw_screen(id);
}

/// The pane of a mouse event and the ID of the mode that it shows, or none if the event has no
/// pane, or the pane has no mode. The first mode of the pane is the copy mode or the view mode:
/// only their key tables start the functions that call this.
fn window_copy_mouse_mode(m: &mouse_event) -> Option<(PaneId, ModeId)> {
    let (_, wl) = mouse_window(m)?;
    let wp = mouse_pane_in(wl?, m)??;
    pane_exists(wp).then_some(())?;
    if window_pane_mode_id(wp) == WINDOW_PANE_NO_MODE {
        return None;
    }
    let id = window_pane_mode_first_id(wp).filter(|&id| window_mode_entry_exists(id))?;
    Some((wp, id))
}

/// Move the cursor to the place of the mouse.
fn window_copy_move_mouse(m: &mouse_event) {
    let Some((wp, id)) = window_copy_mouse_mode(m) else {
        return;
    };
    let Some((x, y)) = mouse_at(wp, m, false) else {
        return;
    };

    let x = window_copy_cursor_unoffset(id, x);
    window_copy_update_cursor(id, x, y);
}

/// Start a drag of the mouse in the mode of the pane of the event (the place of the last event is
/// where the drag begins), and make the client call the drag functions of copy mode.
pub fn window_copy_start_drag(c: Option<ClientId>, m: &mouse_event) {
    let Some(c) = c else {
        return;
    };
    let Some((wp, id)) = window_copy_mouse_mode(m) else {
        return;
    };
    let Some((mut x, mut y)) = mouse_at(wp, m, true) else {
        return;
    };

    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.tty.mouse_drag_update = MouseDragUpdate::CopyMode;
            c.tty.mouse_drag_release = MouseDragRelease::CopyMode;
        })
    });

    let (inside_selection, on_start, on_end) = window_copy_mouse_in_selection(id, x, y);
    x = window_copy_cursor_unoffset(id, x);
    let Some(sel) = window_copy_with(id, |data, gd| {
        let yg = gd.hsize + y - data.oy;
        // A drag from the first word or line of a word or line selection keeps its kind.
        if data.selflag == selflag::SEL_CHAR
            || !inside_selection
            || x < data.selrx
            || x > data.endselrx
            || yg != data.selry
        {
            data.lineflag = line_sel::LINE_SEL_NONE;
            data.selflag = selflag::SEL_CHAR;
        } else if data.cursordrag == cursordrag::CURSORDRAG_NONE {
            data.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
        }
        data.selflag
    }) else {
        return;
    };
    match sel {
        selflag::SEL_WORD => {
            let separators = window_copy_with(id, |data, _| {
                data.separators.as_deref().map(|s| s.to_bytes().to_vec())
            })
            .flatten();
            if let Some(separators) = separators {
                window_copy_update_cursor(id, x, y);
                (x, y) = window_copy_cursor_peek(id, CursorMove::PreviousWordStart(&separators));
                if let Some(top) = window_copy_with(id, |data, gd| gd.hsize - data.oy) {
                    // The word can start above the view: the cursor goes to the first row.
                    y = y.saturating_sub(top);
                }
            }
            window_copy_update_cursor(id, x, y);
        }
        selflag::SEL_LINE => window_copy_update_cursor(id, 0, y),
        selflag::SEL_CHAR => {
            window_copy_update_cursor(id, x, y);
            if !inside_selection {
                window_copy_start_selection(id);
            } else {
                if on_start {
                    window_copy_with(id, |data, _| data.cursordrag = cursordrag::CURSORDRAG_SEL);
                } else if on_end {
                    window_copy_with(id, |data, _| {
                        data.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
                    });
                }
                window_copy_update_selection(id, 1, 0);
            }
        }
    }

    window_copy_redraw_screen(id);
    window_copy_drag_update(Some(c), m);
}

/// The mouse moves while it drags: move the cursor and the end of the selection to it, and scroll
/// if it is at the top or at the bottom of the pane.
pub fn window_copy_drag_update(c: Option<ClientId>, m: &mouse_event) {
    let tv: libc::timeval = libc::timeval {
        tv_sec: 0,
        tv_usec: WINDOW_COPY_DRAG_REPEAT_TIME,
    };

    if c.is_none() {
        return;
    }
    let Some((wp, id)) = window_copy_mouse_mode(m) else {
        return;
    };

    let Some((x, y)) = mouse_at(wp, m, false) else {
        window_copy_with(id, |data, _| data.dragtimer.del());
        return;
    };
    let v = window_copy_view(id);
    let x = window_copy_cursor_unoffset(id, x);
    let (old_cx, old_cy) = (v.cx, v.cy);

    window_copy_update_cursor(id, x, y);
    if window_copy_update_selection(id, 1, 0) != 0 {
        window_copy_redraw_selection(id, old_cy);
    }
    let v = window_copy_view(id);
    // A move along an edge line leaves the scroll timer running.
    if old_cy == v.cy && old_cx != v.cx && (y == 0 || y == v.sy - 1) {
        return;
    }
    window_copy_with(id, |data, _| data.dragtimer.del());
    if old_cy != v.cy || old_cx == v.cx {
        if y == 0 {
            window_copy_with(id, |data, _| data.dragtimer.add(Some(&tv)));
            window_copy_cursor_up(id, 1);
        } else if y == v.sy - 1 {
            window_copy_with(id, |data, _| data.dragtimer.add(Some(&tv)));
            window_copy_cursor_down(id, 1);
        }
    }
}

/// The drag of the mouse ends: stop the drag of the selection and the scroll at the border.
pub fn window_copy_drag_release(c: Option<ClientId>, m: &mouse_event) {
    if c.is_none() {
        return;
    }
    let Some((_, id)) = window_copy_mouse_mode(m) else {
        return;
    };

    if window_copy_line_numbers_active(id) {
        window_copy_drag_update(c, m);
    }
    window_copy_with(id, |data, _| {
        data.cursordrag = cursordrag::CURSORDRAG_NONE;
        data.dragtimer.del();
    });
}

pub fn window_copy_jump_to_mark(id: ModeId) {
    let Some((mx, my)) = window_copy_with(id, |data, gd| {
        let mark = (data.mx, data.my);
        data.mx = data.cx;
        data.my = gd.hsize + data.cy - data.oy;
        data.showmark = 1;
        mark
    }) else {
        return;
    };
    window_copy_scroll_to(id, mx, my, false);
}

/// Scroll up if the cursor went off the visible screen.
pub fn window_copy_acquire_cursor_up(id: ModeId, hsize: u32, oy: u32, oldy: u32, px: u32, py: u32) {
    let yy = hsize - oy;
    let mut ny;
    let nd;
    let cy;
    if py < yy {
        ny = yy - py;
        cy = 0;
        // Every line that the old end of the selection has moved over.
        nd = (oldy + ny + 1).min(window_copy_view(id).sy);
    } else {
        ny = 0;
        cy = py - yy;
        nd = oldy - cy + 1;
    }
    while ny > 0 {
        window_copy_cursor_up(id, 1);
        ny -= 1;
    }
    window_copy_update_cursor(id, px, cy);
    if window_copy_update_selection(id, 1, 0) != 0 {
        window_copy_redraw_lines(id, cy, nd);
    }
}

/// Scroll down if the cursor went off the visible screen.
fn window_copy_acquire_cursor_down(
    id: ModeId,
    hsize: u32,
    sy: u32,
    oy: u32,
    mut oldy: u32,
    px: u32,
    py: u32,
    no_reset: i32,
) {
    let cy = oy + py - hsize;
    let yy = sy - 1;
    let mut ny;
    let nd;
    if cy > yy {
        ny = cy - yy;
        oldy = oldy.saturating_sub(ny);
        nd = sy - oldy;
    } else {
        ny = 0;
        nd = cy - oldy + 1;
    }
    while ny > 0 {
        window_copy_cursor_down(id, 1);
        ny -= 1;
    }
    if cy > yy {
        window_copy_update_cursor(id, px, yy);
    } else {
        window_copy_update_cursor(id, px, cy);
    }
    if window_copy_update_selection(id, 1, no_reset) != 0 {
        window_copy_redraw_lines(id, oldy, nd);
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
            grid_set_cells(&mut gd, 0, y as u32, &GRID_DEFAULT_CELL, row, false);
        }
        gd
    }

    /// The case of a letter counts, unless `cis` is set; a tab of the string matches a tab cell.
    #[test]
    fn search_compare_follows_the_case_and_the_tab_rules() {
        let mut gd = text_grid(4, &[b"aBc "]);
        let sgd = text_grid(1, &[b"b"]);
        let compare = |gd: &grid, px, sgd: &grid, cis| {
            window_copy_search_compare(&grid_get_cell(gd, px, 0), sgd, 0, cis)
        };
        assert!(!compare(&gd, 1, &sgd, false));
        assert!(compare(&gd, 1, &sgd, true));
        assert!(!compare(&gd, 0, &sgd, true));
        let sgd = text_grid(1, &[b"\t"]);
        assert!(!compare(&gd, 0, &sgd, false));
        let mut tab = GRID_DEFAULT_CELL;
        tab.flags = grid_flag::TAB;
        grid_set_cell(&mut gd, 0, 0, &tab);
        assert!(compare(&gd, 0, &sgd, false));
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

    fn regex(pattern: &CStr) -> Regex {
        Regex::new(pattern, libc::REG_EXTENDED).unwrap()
    }

    /// The text of a line is the text of its cells, a space for a cell that is not in use.
    #[test]
    fn stringify_appends_the_cells_and_keeps_the_final_nul() {
        let gd = text_grid(5, &[b"ab"]);
        let mut buf = vec![b'<', 0];
        window_copy_stringify(&gd, 0, 0, 5, &mut buf);
        assert_eq!(buf, b"<ab   \0");
        // A line outside the grid leaves the text as it is.
        window_copy_stringify(&gd, 9, 0, 5, &mut buf);
        assert_eq!(buf, b"<ab   \0");
    }

    /// The position of a text in the cells is the first cell where the text starts; the text
    /// is cut at a NUL, and one past the last cell is the result if it is not found.
    #[test]
    fn cstrtocellpos_finds_the_cell_where_a_text_starts() {
        let gd = text_grid(4, &[b"abcd", b"efgh"]);
        assert_eq!(window_copy_cstrtocellpos(&gd, 4, 0, 0, b"cd\0ef"), (2, 0));
        // The text must cover the cells up to the end of the count, here the cells e, f and g.
        assert_eq!(window_copy_cstrtocellpos(&gd, 3, 0, 1, b"gh"), (2, 1));
        assert_eq!(window_copy_cstrtocellpos(&gd, 8, 0, 0, b"fg"), (0, 2));
        assert_eq!(window_copy_cstrtocellpos(&gd, 4, 0, 0, b"z"), (0, 1));
        assert_eq!(window_copy_cstrtocellpos(&gd, 4, 1, 9, b"b"), (1, 9));
    }

    /// The regular expression search from the left gives the first match of the range with its
    /// width, and none for an empty match or a match that starts after the range.
    #[test]
    fn regex_search_from_the_left_gives_the_first_match() {
        let gd = text_grid(8, &[b"abcabc  "]);
        let reg = regex(c"b+c");
        assert_eq!(
            window_copy_search_lr_regex(&gd, 0, 0, 8, &reg),
            Some((1, 2))
        );
        assert_eq!(
            window_copy_search_lr_regex(&gd, 0, 2, 8, &reg),
            Some((4, 2))
        );
        assert_eq!(window_copy_search_lr_regex(&gd, 0, 5, 8, &reg), None);
        assert_eq!(window_copy_search_lr_regex(&gd, 0, 8, 8, &reg), None);
        assert_eq!(
            window_copy_search_lr_regex(&gd, 0, 0, 8, &regex(c"x*")),
            None
        );
        // The start of the text is not the start of a line when the search starts at a cell.
        assert_eq!(
            window_copy_search_lr_regex(&gd, 0, 1, 8, &regex(c"^b")),
            None
        );
    }

    /// The search from the right gives the last match that starts before `last`.
    #[test]
    fn regex_search_from_the_right_gives_the_last_match() {
        let gd = text_grid(8, &[b"abcabc  "]);
        let reg = regex(c"b+c");
        assert_eq!(
            window_copy_search_rl_regex(&gd, 0, 0, 8, &reg),
            Some((4, 2))
        );
        assert_eq!(
            window_copy_search_rl_regex(&gd, 0, 0, 4, &reg),
            Some((1, 2))
        );
        assert_eq!(window_copy_search_rl_regex(&gd, 0, 0, 1, &reg), None);
    }

    /// A match goes over the end of a line that wraps.
    #[test]
    fn regex_search_goes_over_a_wrapped_line() {
        let mut gd = text_grid(4, &[b"xxab", b"cdxx"]);
        let reg = regex(c"abcd");
        assert_eq!(window_copy_search_lr_regex(&gd, 0, 0, 4, &reg), None);
        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        assert_eq!(
            window_copy_search_lr_regex(&gd, 0, 0, 4, &reg),
            Some((2, 4))
        );
    }

    #[test]
    fn a_text_is_lower_case_if_it_has_no_upper_case_letter_and_no_byte_of_0x80_or_more() {
        assert!(window_copy_is_lowercase(b"abc 12"));
        assert!(window_copy_is_lowercase(b""));
        assert!(!window_copy_is_lowercase(b"abC"));
        // As the tmux 3.8 binary on x86_64: a byte of 0x80 or more is never lower case.
        assert!(!window_copy_is_lowercase(b"abc 12 \xc3\x84"));
        assert!(!window_copy_is_lowercase(b"ab\x80"));
    }

    /// The data of a mode with the screen of a grid (the cursor is at the top left).
    fn copy_data(gd: &grid) -> window_copy_mode_data {
        // (`screen_new` reads the global options, which a test has not.)
        let s = screen {
            grid: Some(grid_create(gd.sx, gd.sy, 0)),
            ..Default::default()
        };
        window_copy_mode_data::new(s, modekey::MODEKEY_VI)
    }

    #[test]
    fn cursor_target_gives_the_cell_that_a_move_reaches() {
        let gd = text_grid(20, &[b"hello world-foo", b"", b"bar"]);
        let mut d = copy_data(&gd);
        d.cx = 6;
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::StartOfLine),
            Some((0, 0))
        );
        // The extra cell after the text is for the keys of emacs only.
        assert_eq!(
            d.cursor_target(&gd, false, CursorMove::EndOfLine),
            Some((15, 0))
        );
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::EndOfLine),
            Some((14, 0))
        );
        assert_eq!(d.cursor_target(&gd, true, CursorMove::Left), Some((5, 0)));
        assert_eq!(d.cursor_target(&gd, true, CursorMove::Right), Some((7, 0)));
        // The end of the text: the move goes to the next line, or on the extra cell.
        d.cx = 14;
        assert_eq!(d.cursor_target(&gd, true, CursorMove::Right), Some((0, 1)));
        assert_eq!(
            d.cursor_target(&gd, false, CursorMove::Right),
            Some((15, 0))
        );
        // Words: the separators of the option, then the white space.
        d.cx = 6;
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::NextWord(b"-")),
            Some((11, 0))
        );
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::NextWord(b"")),
            Some((0, 2))
        );
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::NextWordEnd(b"-")),
            Some((10, 0))
        );
        assert_eq!(
            d.cursor_target(&gd, false, CursorMove::NextWordEnd(b"-")),
            Some((11, 0))
        );
        d.cx = 8;
        let back = CursorMove::PreviousWord {
            separators: b"-",
            already: false,
        };
        assert_eq!(d.cursor_target(&gd, true, back), Some((6, 0)));
        // In a word, the start of the word; at its start, the cursor stays.
        d.cx = 13;
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::PreviousWordStart(b"-")),
            Some((12, 0))
        );
        d.cx = 12;
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::PreviousWordStart(b"-")),
            Some((12, 0))
        );
        let again = CursorMove::PreviousWord {
            separators: b"-",
            already: true,
        };
        assert_eq!(d.cursor_target(&gd, true, again), Some((11, 0)));
    }

    #[test]
    fn cursor_target_jumps_to_the_character_of_the_last_jump() {
        let gd = text_grid(20, &[b"a.b.c.d"]);
        let mut d = copy_data(&gd);
        d.jumpchar = Some(utf8_from_bytes(b"."));
        d.cx = 1;
        // The jump looks right of the cursor.
        assert_eq!(d.cursor_target(&gd, true, CursorMove::Jump), Some((3, 0)));
        assert_eq!(d.cursor_target(&gd, true, CursorMove::JumpTo), Some((2, 0)));
        d.cx = 4;
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::JumpBack),
            Some((3, 0))
        );
        assert_eq!(
            d.cursor_target(&gd, true, CursorMove::JumpToBack),
            Some((2, 0))
        );
        // No such character: the cursor does not move.
        d.jumpchar = Some(utf8_from_bytes(b"z"));
        assert_eq!(d.cursor_target(&gd, true, CursorMove::Jump), None);
        assert_eq!(d.cursor_target(&gd, true, CursorMove::JumpBack), None);
    }

    #[test]
    fn other_end_goes_to_the_other_end_of_the_selection() {
        let gd = text_grid(20, &[b"one", b"two", b"three", b"four"]);
        let mut d = copy_data(&gd);
        // No selection: nothing happens.
        assert!(!d.other_end(&gd, true));
        assert!(d.cursordrag == cursordrag::CURSORDRAG_NONE);

        screen_set_selection(
            &mut d.screen,
            1,
            0,
            2,
            2,
            0,
            modekey::MODEKEY_VI,
            &GRID_DEFAULT_CELL,
        );
        d.selx = 1;
        d.sely = 0;
        d.endselx = 2;
        d.endsely = 2;
        d.cx = 2;
        d.cy = 2;
        assert!(d.other_end(&gd, true));
        assert!(d.cursordrag == cursordrag::CURSORDRAG_ENDSEL);
        assert_eq!((d.cx, d.cy), (2, 2));
        // The next one goes to the start.
        assert!(d.other_end(&gd, true));
        assert!(d.cursordrag == cursordrag::CURSORDRAG_SEL);
        assert_eq!((d.cx, d.cy, d.oy), (1, 0, 0));
    }

    #[test]
    fn paragraph_moves_skip_the_blank_lines_and_then_the_text() {
        let gd = text_grid(10, &[b"a", b"", b"", b"b", b"c", b"", b"d"]);
        let mut d = copy_data(&gd);
        assert_eq!(d.next_paragraph_pos(&gd), (0, 1));
        d.cy = 1;
        assert_eq!(d.next_paragraph_pos(&gd), (0, 5));
        d.cy = 5;
        assert_eq!(d.next_paragraph_pos(&gd), (1, 6));
        d.cy = 6;
        assert_eq!(d.previous_paragraph_line(&gd), 5);
        d.cy = 3;
        assert_eq!(d.previous_paragraph_line(&gd), 2);
        d.cy = 0;
        assert_eq!(d.previous_paragraph_line(&gd), 0);
    }

    #[test]
    fn cursor_prompt_goes_to_the_next_line_that_starts_a_prompt() {
        let mut gd = text_grid(10, &[b"a", b"b", b"c", b"d", b"e"]);
        gd.linedata[1].flags |= grid_line_flag::START_PROMPT;
        gd.linedata[3].flags |= grid_line_flag::START_OUTPUT;
        let mut d = copy_data(&gd);
        d.cx = 4;
        assert_eq!(d.cursor_prompt(&gd, 1, false), Some(1));
        d.cy = 1;
        // Down again: there is no other prompt.
        assert_eq!(d.cursor_prompt(&gd, 1, false), None);
        assert_eq!(d.cursor_prompt(&gd, 1, true), Some(3));
        d.cy = 3;
        assert_eq!(d.cursor_prompt(&gd, 0, false), Some(1));
        d.cy = 1;
        assert_eq!(d.cursor_prompt(&gd, 0, false), None);
    }

    /// Select the cells from (sx, sy) to (ex, ey): the selection of the screen of the mode and
    /// the ends in the data.
    fn select(d: &mut window_copy_mode_data, sx: u32, sy: u32, ex: u32, ey: u32) {
        screen_set_selection(
            &mut d.screen,
            sx,
            sy,
            ex,
            ey,
            0,
            modekey::MODEKEY_VI,
            &GRID_DEFAULT_CELL,
        );
        (d.selx, d.sely, d.endselx, d.endsely) = (sx, sy, ex, ey);
    }

    #[test]
    fn selection_ends_are_put_on_the_screen_of_the_mode() {
        let mut gd = text_grid(10, &[b"a", b"b", b"c"]);
        // Four lines of history above the three lines of the screen.
        gd.hsize = 4;
        let mut d = copy_data(&gd);
        d.oy = 1;
        // The screen shows the lines 3 to 5.
        let above = window_copy_rel_pos::WINDOW_COPY_REL_POS_ABOVE;
        let on = window_copy_rel_pos::WINDOW_COPY_REL_POS_ON_SCREEN;
        let below = window_copy_rel_pos::WINDOW_COPY_REL_POS_BELOW;
        assert!(d.adjust_selection(&gd, 4, 2) == (above, 0, 0));
        assert!(d.adjust_selection(&gd, 4, 4) == (on, 4, 1));
        assert!(d.adjust_selection(&gd, 4, 6) == (below, 9, 2));
        // A rectangle keeps the column.
        d.rectflag = true;
        assert!(d.adjust_selection(&gd, 4, 2) == (above, 4, 0));
        assert!(d.adjust_selection(&gd, 4, 6) == (below, 4, 2));
    }

    #[test]
    fn selection_text_keeps_the_last_character_with_vi_keys_only() {
        let gd = text_grid(10, &[b"hello", b"world"]);
        let mut d = copy_data(&gd);
        select(&mut d, 1, 0, 3, 1);
        assert_eq!(
            d.selection_text(&gd, false).as_deref(),
            Some(&b"ello\nworl"[..])
        );
        assert_eq!(
            d.selection_text(&gd, true).as_deref(),
            Some(&b"ello\nwor"[..])
        );
        // The end before the start is the same selection.
        select(&mut d, 3, 1, 1, 0);
        assert_eq!(
            d.selection_text(&gd, false).as_deref(),
            Some(&b"ello\nworl"[..])
        );
        // A rectangle: the columns of the start and of the cursor.
        d.rectflag = true;
        d.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
        (d.selx, d.sely, d.endselx, d.endsely) = (1, 0, 3, 1);
        d.cx = 3;
        assert_eq!(
            d.selection_text(&gd, false).as_deref(),
            Some(&b"ell\norl"[..])
        );
        assert_eq!(d.selection_text(&gd, true).as_deref(), Some(&b"el\nor"[..]));
    }

    #[test]
    fn selection_text_does_not_cut_a_wrapped_line() {
        let mut gd = text_grid(4, &[b"abcd", b"ef"]);
        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        let mut d = copy_data(&gd);
        select(&mut d, 0, 0, 1, 1);
        // No new line where the line wraps.
        assert_eq!(
            d.selection_text(&gd, false).as_deref(),
            Some(&b"abcdef"[..])
        );
        // Blank cells have only the new line of vi keys.
        let blank = text_grid(4, &[b"", b""]);
        select(&mut d, 0, 0, 0, 0);
        assert_eq!(d.selection_text(&blank, false).as_deref(), Some(&b"\n"[..]));
        assert_eq!(d.selection_text(&blank, true).as_deref(), Some(&b""[..]));
    }

    #[test]
    fn copy_line_gives_the_cells_and_a_new_line() {
        let mut gd = text_grid(10, &[b"ab cd  ", b"x"]);
        let mut buf = Vec::new();
        window_copy_copy_line(&gd, &mut buf, 0, 1, 9);
        // The spaces at the end of the line are not part of it.
        assert_eq!(buf, b"b cd\n");
        buf.clear();
        window_copy_copy_line(&gd, &mut buf, 1, 5, 9);
        assert_eq!(buf, b"\n");
        // The start after the end: nothing.
        buf.clear();
        window_copy_copy_line(&gd, &mut buf, 0, 4, 3);
        assert!(buf.is_empty());
        // A line that wraps and fits the screen is whole, with no new line.
        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        // (The cells are the whole width of the screen, spaces included: 10 of them.)
        window_copy_copy_line(&gd, &mut buf, 0, 0, 10);
        assert_eq!(buf, b"ab cd     ");
    }

    #[test]
    fn word_and_line_selections_follow_the_cursor() {
        let gd = text_grid(20, &[b"one two three", b"four"]);
        let mut d = copy_data(&gd);
        // A word, dragged to the right: the end is the last cell of the word, the start is kept.
        d.cursordrag = cursordrag::CURSORDRAG_ENDSEL;
        d.selflag = selflag::SEL_WORD;
        (d.dx, d.dy) = (4, 0);
        (d.selrx, d.selry, d.selx, d.sely) = (4, 0, 9, 9);
        d.cx = 5;
        d.synchronize_cursor(&gd, true, false);
        assert_eq!((d.endselx, d.endsely), (6, 0));
        assert_eq!((d.selx, d.sely), (4, 0));
        // A word, dragged to the left of where the drag began: the start is the start of the word.
        (d.dx, d.dy) = (10, 0);
        (d.endselrx, d.endselry) = (12, 0);
        d.synchronize_cursor(&gd, true, false);
        assert_eq!((d.selx, d.sely), (4, 0));
        assert_eq!((d.endselx, d.endsely), (12, 0));
        // Lines, dragged down: the end is the end of the line of the cursor.
        d.selflag = selflag::SEL_LINE;
        (d.selrx, d.selry, d.endselry) = (0, 0, 0);
        (d.dx, d.dy) = (0, 0);
        d.cy = 1;
        d.cx = 2;
        d.synchronize_cursor(&gd, true, false);
        assert_eq!((d.endselx, d.endsely), (4, 1));
        // Lines, dragged up: the start is the start of the line of the cursor.
        d.cy = 0;
        d.dy = 1;
        (d.endselrx, d.endselry) = (4, 1);
        d.synchronize_cursor(&gd, true, false);
        assert_eq!((d.selx, d.sely), (0, 0));
        assert_eq!((d.endselx, d.endsely), (4, 1));
        // The cursor that drags nothing changes nothing.
        d.cursordrag = cursordrag::CURSORDRAG_NONE;
        (d.endselx, d.endsely) = (7, 7);
        d.synchronize_cursor(&gd, true, false);
        assert_eq!((d.endselx, d.endsely), (7, 7));
    }

    #[test]
    fn the_mouse_is_in_the_selection_or_on_one_of_its_ends() {
        let gd = text_grid(10, &[b"hello wor", b"abc", b"def"]);
        let mut d = copy_data(&gd);
        // No selection.
        assert_eq!(d.mouse_in_selection(&gd, 1, 0), (false, false, false));
        select(&mut d, 2, 0, 5, 0);
        d.cx = 5;
        // On the start, on the end, nearer the start, nearer the end, and outside.
        assert_eq!(d.mouse_in_selection(&gd, 2, 0), (true, true, false));
        assert_eq!(d.mouse_in_selection(&gd, 5, 0), (true, false, true));
        assert_eq!(d.mouse_in_selection(&gd, 3, 0), (true, true, false));
        assert_eq!(d.mouse_in_selection(&gd, 4, 0), (true, false, true));
        assert_eq!(d.mouse_in_selection(&gd, 8, 0), (false, false, false));
        assert_eq!(d.mouse_in_selection(&gd, 3, 2), (false, false, false));
        // The line numbers move the columns: the start is at 3 + 2 on the screen, or at 3 + 1
        // when the view starts at column 1.
        d.line_width = 3;
        assert_eq!(d.mouse_in_selection(&gd, 5, 0), (true, true, false));
        d.ox = 1;
        assert_eq!(d.mouse_in_selection(&gd, 4, 0), (true, true, false));
    }

    #[test]
    fn the_columns_of_the_text_and_of_the_screen_follow_the_line_numbers() {
        // With no line numbers: the same column.
        assert_eq!(window_copy_offset(0, 0, 7, 10), 7);
        assert_eq!(window_copy_unoffset(0, 0, 7), 7);
        // The line numbers are 4 wide, the text has 6 columns.
        assert_eq!(window_copy_offset(4, 0, 0, 10), 4);
        assert_eq!(window_copy_offset(4, 0, 5, 10), 9);
        assert_eq!(window_copy_offset(4, 0, 6, 10), 9);
        assert_eq!(window_copy_unoffset(4, 0, 3), 0);
        assert_eq!(window_copy_unoffset(4, 0, 6), 2);
        // The view starts at column 3.
        assert_eq!(window_copy_offset(4, 3, 2, 10), 4);
        assert_eq!(window_copy_offset(4, 3, 5, 10), 6);
        assert_eq!(window_copy_unoffset(4, 3, 3), 3);
        assert_eq!(window_copy_unoffset(4, 3, 6), 5);
    }

    #[test]
    fn the_view_moves_to_keep_the_cursor_and_the_right_edge() {
        // 6 columns of text, line numbers 4 wide. Arguments: ox, cx, right.
        let pan = |ox, cx, right| window_copy_pan(4, ox, cx, right, 6);
        assert_eq!(pan(0, 0, 1), 0);
        assert_eq!(pan(0, 5, 6), 0);
        // Past the right edge: the view moves by the width of the line numbers, not past cx.
        assert_eq!(pan(0, 6, 7), 4);
        assert_eq!(pan(0, 2, 8), 2);
        // It stays until the cursor moves off the left.
        assert_eq!(pan(4, 4, 5), 4);
        assert_eq!(pan(4, 3, 4), 0);
        // Never more than the width.
        assert_eq!(pan(9, 30, 31), 4);
    }

    #[test]
    fn clearing_the_selection_brings_the_cursor_back_to_its_line() {
        let gd = text_grid(10, &[b"abc"]);
        let mut d = copy_data(&gd);
        select(&mut d, 0, 0, 2, 0);
        d.cursordrag = cursordrag::CURSORDRAG_SEL;
        d.lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        d.selflag = selflag::SEL_LINE;
        d.cx = 3;
        // With vi keys the cursor cannot be on the cell after the text.
        assert_eq!(d.clear_selection(&gd, true), Some(2));
        assert!(d.screen.sel.is_none());
        assert!(d.cursordrag == cursordrag::CURSORDRAG_NONE);
        assert!(d.lineflag == line_sel::LINE_SEL_NONE);
        assert!(d.selflag == selflag::SEL_CHAR);
        // With emacs keys it can.
        assert_eq!(d.clear_selection(&gd, false), None);
        // The rectangle mode lets the cursor stay too.
        assert_eq!(d.set_rectangle(&gd, true, true), None);
        assert!(d.rectflag);
        assert_eq!(d.set_rectangle(&gd, true, false), Some(2));
        assert!(!d.rectflag);
    }

    #[test]
    fn a_selection_starts_at_the_cursor() {
        let gd = text_grid(10, &[b"abc", b"def"]);
        let mut d = copy_data(&gd);
        assert!(!d.selection_active());
        d.cx = 2;
        d.cy = 1;
        d.start_selection(&gd);
        assert_eq!((d.selx, d.sely, d.endselx, d.endsely), (2, 1, 2, 1));
        assert!(d.cursordrag == cursordrag::CURSORDRAG_ENDSEL);
        // The screen of the mode has the selection, or the selection is by lines.
        assert!(!d.selection_active());
        d.lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        assert!(d.selection_active());
    }

    fn search_for(sgd: &grid, down: bool, regex: bool) -> SearchFor<'_> {
        SearchFor {
            sgd,
            cis: false,
            down,
            regex,
        }
    }

    #[test]
    fn search_find_goes_down_and_up_and_wraps() {
        let gd = text_grid(10, &[b"ab ab", b"xx", b"ab"]);
        let sgd = text_grid(2, &[b"ab"]);
        let down = search_for(&sgd, true, false);
        assert_eq!(
            window_copy_search_find(&gd, down, 1, 0, 2, false),
            Some((3, 0))
        );
        assert_eq!(
            window_copy_search_find(&gd, down, 4, 0, 2, false),
            Some((0, 2))
        );
        // At the end of the grid: nothing, or the match at the start with the wrap.
        assert_eq!(window_copy_search_find(&gd, down, 1, 2, 2, false), None);
        assert_eq!(
            window_copy_search_find(&gd, down, 1, 2, 2, true),
            Some((0, 0))
        );
        // Up: the last match before the position.
        let up = search_for(&sgd, false, false);
        assert_eq!(
            window_copy_search_find(&gd, up, 9, 2, 0, false),
            Some((0, 2))
        );
        assert_eq!(
            window_copy_search_find(&gd, up, 2, 0, 0, false),
            Some((0, 0))
        );
        let xx = text_grid(2, &[b"xx"]);
        let up = search_for(&xx, false, false);
        assert_eq!(window_copy_search_find(&gd, up, 2, 0, 0, false), None);
        assert_eq!(
            window_copy_search_find(&gd, up, 2, 0, 0, true),
            Some((0, 1))
        );
    }

    #[test]
    fn search_find_by_regular_expression() {
        let gd = text_grid(10, &[b"xaab", b"ab"]);
        let re = text_grid(3, &[b"a+b"]);
        assert_eq!(
            window_copy_search_find(&gd, search_for(&re, true, true), 0, 0, 1, false),
            Some((1, 0))
        );
        assert_eq!(
            window_copy_search_find(&gd, search_for(&re, true, true), 3, 0, 1, false),
            Some((0, 1))
        );
        // A regular expression that is not valid finds nothing.
        let bad = text_grid(1, &[b"("]);
        assert_eq!(
            window_copy_search_find(&gd, search_for(&bad, true, true), 0, 0, 1, true),
            None
        );
    }

    /// The data with the marks of the matches of "ab" in three lines.
    fn marked_data(gd: &grid, sgd: &grid) -> window_copy_mode_data {
        let mut d = copy_data(gd);
        let what = search_for(sgd, true, false);
        assert_eq!(d.search_marks(gd, what, false, &mut || 0), MarksEnd::Done);
        d
    }

    #[test]
    fn search_marks_mark_each_match_and_count_them() {
        let gd = text_grid(10, &[b"ab ab", b"xx", b"ab"]);
        let sgd = text_grid(2, &[b"ab"]);
        let d = marked_data(&gd, &sgd);
        let marks: Vec<u8> = (0..30).map(|i| d.mark_at(i)).collect();
        let mut want = vec![0u8; 30];
        (want[0], want[1], want[3], want[4], want[20], want[21]) = (1, 1, 2, 2, 3, 3);
        assert_eq!(marks, want);
        assert_eq!((d.searchcount, d.searchmore), (3, 0));
        assert_eq!(d.match_start_end(&gd, 4), (3, 4));
        assert_eq!(d.match_start_end(&gd, 20), (20, 21));
    }

    #[test]
    fn search_marks_of_a_bad_regular_expression_are_none() {
        let gd = text_grid(10, &[b"ab"]);
        let bad = text_grid(1, &[b"("]);
        let mut d = copy_data(&gd);
        d.searchmark = Some(vec![1; 10]);
        let end = d.search_marks(&gd, search_for(&bad, true, true), false, &mut || 0);
        assert_eq!(end, MarksEnd::BadRegex);
        assert!(d.searchmark.is_none());
    }

    #[test]
    fn search_marks_stop_when_the_time_is_over() {
        let gd = text_grid(10, &[b"ab ab", b"xx", b"ab"]);
        let sgd = text_grid(2, &[b"ab"]);
        // 100 ms for each look at the clock: after the limit of the search of all lines, the
        // search goes on with the lines of the screen, and it says that there are more matches.
        let mut d = copy_data(&gd);
        let mut t = 0;
        let end = d.search_marks(&gd, search_for(&sgd, true, false), false, &mut || {
            t += 100;
            t
        });
        assert_eq!(end, MarksEnd::Done);
        assert!(d.searchmark.is_some());
        assert_eq!((d.searchcount, d.searchmore), (-1, 1));
        // Over the limit of the whole search: the marks are gone.
        let mut d = copy_data(&gd);
        let mut t = 0;
        let end = d.search_marks(&gd, search_for(&sgd, true, false), false, &mut || {
            t += 20_000;
            t
        });
        assert_eq!(end, MarksEnd::Timeout);
        assert!(d.searchmark.is_none());
        assert_eq!((d.timeout, d.searchcount, d.searchmore), (1, -1, 0));
    }

    #[test]
    fn a_match_is_marked_to_the_end_of_the_marks_at_most() {
        let gd = text_grid(10, &[b"abcdefghij"]);
        let mut d = copy_data(&gd);
        d.searchmark = Some(vec![0; 10]);
        d.searchgen = 1;
        assert_eq!(window_copy_clip_width(5, 8, 10, 1), 2);
        assert_eq!(window_copy_clip_width(5, 2, 10, 1), 5);
        assert_eq!(d.mark_match(&gd, 8, 0, 5, true), 2);
        assert_eq!((d.mark_at(7), d.mark_at(8), d.mark_at(9)), (0, 1, 1));
        assert_eq!(d.searchgen, 2);
        // The generation goes round and never gets to 0.
        d.searchgen = u8::MAX;
        d.mark_match(&gd, 0, 0, 1, true);
        assert_eq!((d.mark_at(0), d.searchgen), (u8::MAX, 1));
        // A cell with a mark keeps it.
        d.mark_match(&gd, 0, 0, 1, true);
        assert_eq!(d.mark_at(0), u8::MAX);
    }

    #[test]
    fn the_cursor_after_the_last_column_takes_no_mark_of_the_next_line() {
        let gd = text_grid(4, &[b"xxab", b"cdxx"]);
        let sgd = text_grid(2, &[b"cd"]);
        let mut d = marked_data(&gd, &sgd);
        assert_eq!(d.search_mark_at(&gd, 4, 0), None);
        // The cursor is after the last column of the first line: the match of the next line is
        // not at the cursor.
        d.cx = 4;
        assert_eq!(d.match_at_cursor(&gd), None);
    }

    #[test]
    fn the_match_at_the_cursor_is_its_text() {
        let gd = text_grid(10, &[b"ab ab", b"xx", b"ab"]);
        let sgd = text_grid(2, &[b"ab"]);
        let mut d = marked_data(&gd, &sgd);
        d.cx = 3;
        assert_eq!(d.match_at_cursor(&gd).as_deref(), Some(&b"ab"[..]));
        // One cell after the match is part of it, two are not.
        d.cx = 5;
        assert_eq!(d.match_at_cursor(&gd).as_deref(), Some(&b"ab"[..]));
        d.cx = 6;
        assert_eq!(d.match_at_cursor(&gd), None);
        // One cell after the first match.
        d.cx = 2;
        assert_eq!(d.match_at_cursor(&gd).as_deref(), Some(&b"ab"[..]));
        d.cy = 1;
        d.cx = 0;
        assert_eq!(d.match_at_cursor(&gd), None);
        // No marks: no match.
        d.searchmark = None;
        d.cy = 0;
        d.cx = 3;
        assert_eq!(d.match_at_cursor(&gd), None);
        // A line that is not on the screen has no mark.
        assert_eq!(d.search_mark_at(&gd, 0, 3), None);
        assert_eq!(d.search_mark_at(&gd, 4, 2), Some(24));
    }

    #[test]
    fn the_cursor_goes_after_a_match_to_the_end_of_the_grid_at_most() {
        let gd = text_grid(4, &[b"abab"]);
        let sgd = text_grid(2, &[b"ab"]);
        let d = marked_data(&gd, &sgd);
        let (mut fx, mut fy) = (2, 0);
        d.move_after_search_mark(&gd, &mut fx, &mut fy, false);
        assert_eq!((fx, fy), (3, 0));
        // With the wrap it goes on, to the first cell.
        let (mut fx, mut fy) = (2, 0);
        d.move_after_search_mark(&gd, &mut fx, &mut fy, true);
        assert_eq!((fx, fy), (0, 0));
        // A cell with no mark does not move.
        let gd = text_grid(10, &[b"ab ab"]);
        let d = marked_data(&gd, &text_grid(2, &[b"ab"]));
        let (mut fx, mut fy) = (2, 0);
        d.move_after_search_mark(&gd, &mut fx, &mut fy, false);
        assert_eq!((fx, fy), (2, 0));
        let (mut fx, mut fy) = (3, 0);
        d.move_after_search_mark(&gd, &mut fx, &mut fy, false);
        assert_eq!((fx, fy), (5, 0));
    }

    #[test]
    fn a_search_starts_after_the_cursor_or_before_it() {
        let gd = text_grid(10, &[b"ab ab", b"xx", b"ab"]);
        let mut d = copy_data(&gd);
        d.cx = 2;
        // Down with vi keys: after the cell of the cursor; with emacs keys: on it.
        assert_eq!(d.search_start(&gd, true, true, false), (3, 0, 2));
        assert_eq!(d.search_start(&gd, true, false, false), (2, 0, 2));
        // Up: before it.
        assert_eq!(d.search_start(&gd, false, true, false), (1, 0, 0));
        // At the start of the grid: it stays, or goes to the end with the wrap.
        d.cx = 0;
        assert_eq!(d.search_start(&gd, false, true, false), (0, 0, 0));
        assert_eq!(d.search_start(&gd, false, true, true), (9, 2, 0));
        // With marks (vi keys): after the match that the cursor is on.
        let sgd = text_grid(2, &[b"ab"]);
        let mut d = marked_data(&gd, &sgd);
        d.cx = 3;
        assert_eq!(d.search_start(&gd, true, true, false), (5, 0, 2));
    }

    #[test]
    fn the_cursor_is_put_at_the_start_or_after_the_match_that_a_search_found() {
        let gd = text_grid(10, &[b"ab ab", b"xx", b"ab"]);
        let sgd = text_grid(2, &[b"ab"]);
        let mut d = marked_data(&gd, &sgd);
        // In the middle of a match: a search down looks again from after it.
        d.cx = 4;
        assert_eq!(d.search_again_from(&gd, false), Some((5, 0)));
        // At the start of it: no.
        d.cx = 3;
        assert_eq!(d.search_again_from(&gd, false), None);
        // Down with emacs keys: just after the mark. With vi keys: it stays.
        assert!(!d.search_place_cursor(&gd, true, false, false));
        assert_eq!((d.cx, d.cy), (3, 0));
        assert!(!d.search_place_cursor(&gd, true, true, false));
        assert_eq!((d.cx, d.cy), (5, 0));
        // Up: the start of the mark.
        d.cx = 4;
        assert!(!d.search_place_cursor(&gd, false, true, false));
        assert_eq!((d.cx, d.cy), (3, 0));
        d.cx = 1;
        assert!(!d.search_place_cursor(&gd, false, false, false));
        assert_eq!((d.cx, d.cy), (0, 0));
    }

    #[test]
    fn the_visible_lines_start_at_the_first_line_of_a_wrapped_one() {
        let mut gd = text_grid(4, &[b"abcd", b"efgh", b"ij"]);
        let mut d = copy_data(&gd);
        gd.hsize = 0;
        assert_eq!(d.visible_lines(&gd), (0, 3));
        // The screen starts in the middle of a wrapped line: the lines before it count.
        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        grid_get_line(&mut gd, 1).flags |= grid_line_flag::WRAPPED;
        gd.hsize = 2;
        d.oy = 0;
        assert_eq!(d.visible_lines(&gd), (0, 5));
        d.oy = 1;
        assert_eq!(d.visible_lines(&gd), (0, 4));
    }

    #[test]
    fn the_text_of_a_search_leaves_out_the_bytes_that_are_not_characters() {
        // The bytes of all the parts, one after the other.
        fn bytes(text: &[u8]) -> Vec<u8> {
            window_copy_search_parts(text)
                .iter()
                .flat_map(|part| match part {
                    SearchPart::Text(text) => text.as_bytes().to_vec(),
                    SearchPart::Char(ud) => ud.initialized_slice().to_vec(),
                })
                .collect()
        }

        assert_eq!(bytes(b"xy"), b"xy");
        // A byte above 0x7f that begins no character, or that does not end one, is not there.
        assert_eq!(bytes(b"x\x80y"), b"xy");
        assert_eq!(bytes(b"x\xffy"), b"xy");
        // A character that the end cuts ends the text (as in tmux 3.8).
        assert_eq!(bytes(b"x\xe9y"), b"x");
        // The text is a C string.
        assert_eq!(bytes(b"ab\0cd"), b"ab");
        assert_eq!(bytes(b"a\tb"), b"a\tb");
    }

    // mbrtowc of glibc reads the bytes of a code point above U+10FFFF as one character; the C
    // library of macOS refuses them.
    #[cfg(target_env = "gnu")]
    #[test]
    fn the_text_of_a_search_keeps_a_character_that_is_not_valid_utf8() {
        crate::libc::set_utf8_locale();
        // The bytes of a code point above U+10FFFF are one character of tmux 3.8.
        let parts = window_copy_search_parts(b"a\xf4\x90\x80\x80b");
        assert_eq!(parts.len(), 3);
        assert!(matches!(&parts[0], SearchPart::Text(text) if text == "a"));
        assert!(
            matches!(&parts[1], SearchPart::Char(ud) if ud.initialized_slice() == b"\xf4\x90\x80\x80")
        );
        assert!(matches!(&parts[2], SearchPart::Text(text) if text == "b"));
    }

    #[test]
    fn the_mode_of_the_line_numbers_follows_the_state_and_the_option() {
        use window_copy_line_numbers::*;

        let off = WINDOW_COPY_LINE_NUMBERS_OFF;
        let default = WINDOW_COPY_LINE_NUMBERS_DEFAULT;
        // The state 0 is off, whatever the option says.
        assert!(window_copy_line_numbers::of_state(0, 3) == off);
        assert!(window_copy_line_numbers::of_state(1, 0) == off);
        assert!(window_copy_line_numbers::of_state(1, 1) == default);
        assert!(window_copy_line_numbers::of_state(1, 2) == WINDOW_COPY_LINE_NUMBERS_ABSOLUTE);
        assert!(window_copy_line_numbers::of_state(1, 3) == WINDOW_COPY_LINE_NUMBERS_RELATIVE);
        assert!(window_copy_line_numbers::of_state(1, 4) == WINDOW_COPY_LINE_NUMBERS_HYBRID);
        assert!(window_copy_line_numbers::of_state(1, 9) == off);
        // The state 2 turns them on with the default numbering if the option is off.
        assert!(window_copy_line_numbers::of_state(2, 0) == default);
        assert!(window_copy_line_numbers::of_state(2, 3) == WINDOW_COPY_LINE_NUMBERS_RELATIVE);
        assert!(!off.is_active() && default.is_active());
        assert!(!default.is_absolute() && !off.is_absolute());
        assert!(WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.is_absolute());
        assert!(WINDOW_COPY_LINE_NUMBERS_RELATIVE.is_absolute());
        assert!(WINDOW_COPY_LINE_NUMBERS_HYBRID.is_absolute());
    }

    #[test]
    fn the_line_numbers_are_as_wide_as_the_biggest_number_and_a_space() {
        use window_copy_line_numbers::*;

        assert_eq!(WINDOW_COPY_LINE_NUMBERS_OFF.width(100, 24), 0);
        // At least 3 digits.
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_DEFAULT.width(0, 24), 4);
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_DEFAULT.width(975, 24), 5);
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.width(9998, 1), 6);
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.width(u32::MAX, 24), 11);
    }

    #[test]
    fn a_line_number_is_the_distance_or_the_line() {
        use window_copy_line_numbers::*;

        // The cursor is on the line 5 of the screen, the view is 10 lines up, 100 lines of history.
        let (cy, oy, hsize) = (5, 10, 100);
        assert_eq!(
            WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.number(3, cy, oy, hsize),
            94
        );
        assert_eq!(
            WINDOW_COPY_LINE_NUMBERS_RELATIVE.number(3, cy, oy, hsize),
            2
        );
        assert_eq!(
            WINDOW_COPY_LINE_NUMBERS_RELATIVE.number(5, cy, oy, hsize),
            0
        );
        // Hybrid: the line of the cursor has its line number, the others the distance.
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_HYBRID.number(5, cy, oy, hsize), 96);
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_HYBRID.number(8, cy, oy, hsize), 3);
        // The default numbering counts from the view.
        assert_eq!(WINDOW_COPY_LINE_NUMBERS_DEFAULT.number(3, cy, oy, hsize), 7);
    }

    #[test]
    fn a_cell_is_drawn_blank_padded_as_a_tab_or_as_it_is() {
        let mut gc = GRID_DEFAULT_CELL;
        gc.data.width = 1;
        assert_eq!(window_copy_cell_draw(&gc, 9, 10), CellDraw::Cell);
        gc.data.width = 2;
        assert_eq!(window_copy_cell_draw(&gc, 8, 10), CellDraw::Cell);
        // A wide character that does not fit is blank.
        assert_eq!(window_copy_cell_draw(&gc, 9, 10), CellDraw::Blank);
        gc.data.width = 0;
        gc.flags = grid_flag::PADDING;
        assert_eq!(window_copy_cell_draw(&gc, 9, 10), CellDraw::Padding);
        gc.data.width = 4;
        gc.flags = grid_flag::TAB;
        assert_eq!(window_copy_cell_draw(&gc, 6, 10), CellDraw::Tab(4));
        assert_eq!(window_copy_cell_draw(&gc, 7, 10), CellDraw::Blank);
    }

    /// The styles of the tests: each one has colours of its own, and the line of the cursor has
    /// colours that are not the default ones (8).
    fn test_styles() -> CopyStyles {
        let style = |fg, bg, attr| {
            let mut gc = GRID_DEFAULT_CELL;
            (gc.fg, gc.bg, gc.attr) = (fg, bg, attr);
            gc
        };
        let none = grid_attr::empty();
        CopyStyles {
            position: style(1, 1, none),
            matched: style(3, 4, grid_attr::GRID_ATTR_BRIGHT),
            current: style(5, 6, grid_attr::GRID_ATTR_ITALICS),
            mark: style(7, 8, grid_attr::GRID_ATTR_UNDERSCORE),
            line: style(9, 10, none),
            number: style(1, 1, none),
            current_number: style(1, 1, none),
        }
    }

    #[test]
    fn the_style_of_a_cell_follows_the_line_the_mark_and_the_matches() {
        let gd = text_grid(10, &[b"ab ab"]);
        let sgd = text_grid(2, &[b"ab"]);
        let st = test_styles();
        let mut d = marked_data(&gd, &sgd);
        let style_of = |d: &window_copy_mode_data, fx: u32, emacs: bool| {
            let mut gc = GRID_DEFAULT_CELL;
            d.update_style(&gd, fx, 0, &mut gc, &st, emacs);
            (gc.fg, gc.bg, gc.attr.bits())
        };
        let (line, matched, current) = ((9, 10), (3, 4), (5, 6));
        let none = grid_attr::empty().bits();
        let (italics, bright, underscore) = (
            grid_attr::GRID_ATTR_ITALICS.bits(),
            grid_attr::GRID_ATTR_BRIGHT.bits(),
            grid_attr::GRID_ATTR_UNDERSCORE.bits(),
        );
        // The line of the cursor, and a cell that is not in a match.
        d.cx = 3;
        assert_eq!(style_of(&d, 2, false), (line.0, line.1, none));
        // The match that has the cursor, and another match.
        assert_eq!(style_of(&d, 3, false), (current.0, current.1, italics));
        assert_eq!(style_of(&d, 0, false), (matched.0, matched.1, bright));
        // After a search down with emacs keys the cursor is just after the match: that one has the
        // current style. With the cursor on its first cell it is not the current one.
        d.searchdirection = 1;
        assert_eq!(style_of(&d, 3, true).0, matched.0);
        d.cx = 5;
        assert_eq!(style_of(&d, 3, true).0, current.0);
        assert_eq!(style_of(&d, 3, false).0, matched.0);
        // No marks: the line only.
        d.searchmark = None;
        assert_eq!(style_of(&d, 3, false), (line.0, line.1, none));
        // The mark: its colours, swapped on the cell of the mark.
        d.showmark = 1;
        d.my = 0;
        d.mx = 1;
        assert_eq!(style_of(&d, 0, false), (7, 8, underscore));
        assert_eq!(style_of(&d, 1, false), (8, 7, underscore));
    }

    #[test]
    fn what_to_draw_again_after_the_cursor_moves() {
        use CursorRedraw::*;

        let plan = |numbers, selecting, cursor_line, old, new| {
            window_copy_cursor_redraw(numbers, selecting, cursor_line, old, new, 80)
        };
        // With line numbers: the cursor only, if it stays on its line (the view does not move).
        assert_eq!(
            plan(4, false, false, (2, 3), (5, 3)),
            [Some(CursorOnly), None]
        );
        assert_eq!(plan(4, true, false, (2, 3), (5, 3)), [Some(Screen), None]);
        assert_eq!(plan(4, false, false, (2, 3), (2, 4)), [Some(Screen), None]);
        // With no line numbers: the lines with a style for the cursor line.
        assert_eq!(
            plan(0, false, true, (2, 3), (2, 4)),
            [Some(Line(3)), Some(Line(4))]
        );
        assert_eq!(
            plan(0, false, false, (2, 3), (2, 4)),
            [None, Some(CursorOnly)]
        );
        // The extra column after the end of the line is a column of the line.
        assert_eq!(
            plan(0, false, false, (80, 3), (2, 3)),
            [Some(Line(3)), Some(CursorOnly)]
        );
        assert_eq!(
            plan(0, false, false, (2, 3), (80, 4)),
            [Some(Line(4)), None]
        );
        assert_eq!(
            plan(0, false, false, (80, 3), (80, 4)),
            [Some(Line(3)), Some(Line(4))]
        );
    }

    #[test]
    fn the_cursor_is_cut_to_the_line_unless_a_rectangle_is_selected() {
        let gd = text_grid(10, &[b"abc", b"de"]);
        let mut d = copy_data(&gd);
        d.cx = 1;
        d.cy = 1;
        // With vi keys the cursor stays on the last character, with emacs keys it may be after it.
        assert_eq!(d.set_cursor(&gd, true, 9, 0, false), (1, 1));
        assert_eq!((d.cx, d.cy), (2, 0));
        d.set_cursor(&gd, false, 9, 0, false);
        assert_eq!((d.cx, d.cy), (3, 0));
        // A line that is not on the screen is not cut.
        d.set_cursor(&gd, true, 9, 5, false);
        assert_eq!((d.cx, d.cy), (9, 5));
        // A move that keeps the column is not cut.
        d.set_cursor(&gd, true, 9, 0, true);
        assert_eq!((d.cx, d.cy), (9, 0));
        // A rectangle may go past the end of the line.
        d.rectflag = true;
        d.set_cursor(&gd, true, 9, 0, false);
        assert_eq!((d.cx, d.cy), (9, 0));
    }

    #[test]
    fn a_page_is_the_screen_less_two_lines_or_half_of_it() {
        assert_eq!(window_copy_page_lines(24, false), 22);
        assert_eq!(window_copy_page_lines(24, true), 12);
        assert_eq!(window_copy_page_lines(4, false), 2);
        // A small screen moves one line.
        assert_eq!(window_copy_page_lines(3, true), 1);
        assert_eq!(window_copy_page_lines(2, false), 1);
        assert_eq!(window_copy_page_lines(1, true), 1);
    }

    #[test]
    fn a_drag_of_the_slider_gives_the_lines_to_move() {
        // A scrollbar of 20 lines with a slider of 4 lines, 100 lines of history, and the view
        // 100 lines from the top (at the bottom of the history).
        let delta =
            |sl_mpos, my, tty_oy| window_copy_slider_delta(sl_mpos, my, tty_oy, 0, 20, 4, 100, 100);
        // In the middle: the slider is at the line 10, which is 60 lines from the top.
        assert_eq!(delta(1, 11, 0), 40);
        // The terminal is panned: the same.
        assert_eq!(delta(1, 5, 6), 40);
        // At the top of the scrollbar: the view goes to the top.
        assert_eq!(delta(1, 0, 0), 100);
        // At the bottom of it: the slider is at the line 16, which is 96 lines from the top.
        assert_eq!(delta(1, 30, 0), 4);
    }

    /// A grid of five lines on the screen, with 10 lines of history (the history has no cells in
    /// the tests: only its size counts).
    fn history_grid() -> Box<grid> {
        let mut gd = text_grid(10, &[b"a", b"b", b"c", b"d", b"e"]);
        gd.hsize = 10;
        gd
    }

    #[test]
    fn the_view_scrolls_up_and_down_with_the_cursor_at_the_ends() {
        let gd = history_grid();
        let mut d = copy_data(&gd);
        d.cy = 3;
        d.view_up(&gd, 4);
        assert_eq!((d.oy, d.cy), (4, 3));
        d.view_up(&gd, 4);
        assert_eq!((d.oy, d.cy), (8, 3));
        // The top of the history: the cursor goes up.
        d.view_up(&gd, 4);
        assert_eq!((d.oy, d.cy), (10, 0));
        d.oy = 3;
        d.cy = 1;
        d.view_down(5, 2);
        assert_eq!((d.oy, d.cy), (1, 1));
        // The bottom of the history: the cursor goes down, and stops on the last line.
        d.view_down(5, 2);
        assert_eq!((d.oy, d.cy), (0, 3));
        d.view_down(5, 4);
        assert_eq!((d.oy, d.cy), (0, 4));
    }

    #[test]
    fn a_position_that_is_not_on_the_screen_scrolls_the_view() {
        let rows: [&[u8]; 10] = [b"a"; 10];
        let mut gd = text_grid(10, &rows);
        gd.hsize = 100;
        let mut d = copy_data(&gd);
        // On the screen (the lines 100 to 109): the cursor goes there.
        d.goto_position(&gd, 3, 105);
        assert_eq!((d.cx, d.cy, d.oy), (3, 5, 0));
        // In the first screen of the history: the view goes to the top.
        d.goto_position(&gd, 0, 4);
        assert_eq!((d.cx, d.cy, d.oy), (0, 4, 100));
        // Near the end: the view goes to the bottom.
        d.goto_position(&gd, 0, 109);
        assert_eq!((d.cx, d.cy, d.oy), (0, 9, 0));
        // Elsewhere: the position is a quarter of the screen below the top of the view.
        d.goto_position(&gd, 0, 50);
        assert_eq!((d.cx, d.cy, d.oy), (0, 8, 58));
    }

    #[test]
    fn a_line_number_gives_the_offset_of_the_view() {
        let gd = history_grid();
        let mut d = copy_data(&gd);
        let mut at = |absolute, lineno| {
            d.goto_line(100, absolute, lineno);
            d.oy
        };
        // Absolute numbers count from the first line of the history, and stop at both ends.
        assert_eq!(at(true, 1), 100);
        assert_eq!(at(true, 0), 100);
        assert_eq!(at(true, 50), 51);
        assert_eq!(at(true, 101), 0);
        assert_eq!(at(true, 500), 0);
        // The others count the lines from the bottom.
        assert_eq!(at(false, 0), 0);
        assert_eq!(at(false, 30), 30);
        assert_eq!(at(false, 500), 100);
        assert_eq!(at(false, -1), 100);
    }

    #[test]
    fn the_view_scrolls_by_lines_to_the_ends_of_the_history() {
        let gd = history_grid();
        let mut d = copy_data(&gd);
        d.oy = 3;
        assert_eq!(d.scroll_view_up(5), 3);
        assert_eq!(d.oy, 0);
        assert_eq!(d.scroll_view_up(1), 0);
        d.oy = 8;
        assert_eq!(d.scroll_view_down(10, 5), 2);
        assert_eq!(d.oy, 10);
        // More lines than the history has: nothing moves.
        d.oy = 4;
        assert_eq!(d.scroll_view_down(10, 20), 0);
        assert_eq!(d.oy, 4);
        assert_eq!(d.scroll_view_down(10, 3), 3);
        assert_eq!(d.oy, 7);
    }

    #[test]
    fn the_lines_to_write_after_a_scroll() {
        // The lines that scrolled in, the first lines (the position is there), the one before the
        // last (an effect of the position), and the line next to the old selection.
        assert_eq!(window_copy_scrolled_lines(true, 10, 1, false), [9, 0, 1, 8]);
        assert_eq!(
            window_copy_scrolled_lines(true, 10, 2, true),
            [8, 9, 0, 1, 8, 7]
        );
        assert_eq!(window_copy_scrolled_lines(true, 3, 1, false), [2, 0, 1]);
        // More lines than the screen has: none scrolled in.
        assert_eq!(window_copy_scrolled_lines(true, 10, 20, false), [0, 1, 8]);
        assert_eq!(window_copy_scrolled_lines(false, 10, 1, false), [0, 1]);
        assert_eq!(window_copy_scrolled_lines(false, 10, 3, false), [0, 1, 2]);
        assert_eq!(window_copy_scrolled_lines(false, 10, 3, true), [0, 1, 2, 3]);
    }

    #[test]
    fn the_column_of_the_cursor_is_kept_over_lines_that_are_shorter() {
        let gd = text_grid(10, &[b"abcdef", b"ab"]);
        let mut d = copy_data(&gd);
        // Not at the end of the line: its column and the length are remembered.
        d.cx = 3;
        d.note_column(&gd, true);
        assert_eq!((d.lastcx, d.lastsx), (3, 6));
        // At the end of the line: the old column stays.
        d.cx = 6;
        d.note_column(&gd, true);
        assert_eq!((d.lastcx, d.lastsx), (3, 6));
        // On the short line: past its end, or at the column after the end of the line before.
        d.cy = 1;
        d.cx = 5;
        assert!(d.cursor_past_end(&gd, true));
        d.cx = 1;
        assert!(!d.cursor_past_end(&gd, true));
        d.cx = 6;
        assert!(d.cursor_past_end(&gd, true));
        // A rectangle selection lets the cursor stay.
        d.rectflag = true;
        select(&mut d, 0, 0, 1, 1);
        assert!(!d.cursor_past_end(&gd, true));
    }

    #[test]
    fn the_refresh_follows_the_output_at_the_bottom() {
        let gd = history_grid();
        let mut d = copy_data(&gd);
        d.cy = 4;
        assert!(d.refresh_follows());
        d.cy = 3;
        assert!(!d.refresh_follows());
        d.cy = 4;
        d.oy = 1;
        assert!(!d.refresh_follows());
        // Due with changes that nobody saw, and no selection; not while the cursor drags.
        assert!(d.refresh_due(true));
        assert!(!d.refresh_due(false));
        d.cursordrag = cursordrag::CURSORDRAG_SEL;
        assert!(!d.refresh_due(true));
        d.cursordrag = cursordrag::CURSORDRAG_NONE;
        select(&mut d, 0, 0, 1, 1);
        assert!(!d.refresh_due(true));
        // A view of another pane, or the view mode, has no refresh.
        assert!(d.refresh_allowed(false));
        assert!(!d.refresh_allowed(true));
        d.viewmode = 1;
        assert!(!d.refresh_allowed(false));
    }

    /// Put the data of a copy mode in the table of the modes, with a backing screen of `sx` by `sy`.
    fn insert_copy_mode(id: ModeId, sx: u32, sy: u32) {
        let gd = text_grid(sx, &[]);
        let mut data = copy_data(&gd);
        data.backing.grid = Some(grid_create(sx, sy, 0));
        let wme = window_mode_entry {
            id,
            pane: PaneId(0),
            swp: None,
            mode: &WINDOW_COPY_MODE,
            mode_data: ModeData::Copy(Box::new(data)),
            prefix: 1,
            kill: false,
        };
        with_state(|st| st.modes.insert(id, Box::new(wme), 0));
    }

    #[test]
    fn the_grid_is_out_of_the_backing_screen_in_the_scope_and_back_after_it() {
        let id = ModeId(1);
        insert_copy_mode(id, 20, 5);
        // The scope gives the data and the grid as two borrows: it writes the data and reads the
        // grid, and the backing screen has no grid in it while the scope runs.
        let seen = window_copy_with(id, |data, gd| {
            data.cx = gd.sx;
            (gd.sx, gd.sy, data.backing.grid.is_none())
        });
        assert_eq!(seen, Some((20, 5, true)));
        // The grid is back, and the write to the data is kept.
        let after = window_copy_with_data(id, |data| {
            (data.cx, data.backing.size_x(), data.backing.size_y())
        });
        assert_eq!(after, Some((20, 20, 5)));
        // The scope can be run again, and it runs in a scope of the table of modes only.
        assert_eq!(window_copy_with(id, |_, gd| gd.hsize), Some(0));
    }

    #[test]
    fn the_backing_screen_of_a_mode_is_read_in_the_scope_of_its_pane() {
        let id = ModeId(3);
        insert_copy_mode(id, 20, 5);
        // A pane with a base screen of another size, whose first mode is the copy mode. The scope
        // of the table of modes runs inside the scope of the table of panes.
        let mut wp = window_pane::new(0, None, None, 10, 2);
        wp.base = screen {
            grid: Some(grid_create(10, 2, 0)),
            ..Default::default()
        };
        wp.modes = vec![id];
        with_state(|st| st.panes.insert(PaneId(0), Box::new(wp), 1));
        let seen = window_pane_with_screen_id(PaneId(0), PaneScreen::Mode, |s, gd, sx| {
            (s.size_x(), gd.sy, sx)
        });
        assert_eq!(seen, Some((20, 5, 10)));
        // The base screen is read when the pane has no mode.
        with_state(|st| st.panes.with_mut_any(PaneId(0), |p| p.modes.clear()));
        let seen = window_pane_with_screen_id(PaneId(0), PaneScreen::Mode, |s, gd, sx| {
            (s.size_x(), gd.sy, sx)
        });
        assert_eq!(seen, Some((10, 2, 10)));
    }

    #[test]
    fn an_idle_pass_reaches_the_grids_of_panes_and_of_copy_modes() {
        let id = ModeId(4);
        insert_copy_mode(id, 20, 5);
        let mut wp = window_pane::new(0, None, None, 20, 5);
        wp.base.grid = Some(grid_create(20, 5, 0));
        with_state(|st| st.panes.insert(PaneId(0), Box::new(wp), 1));

        let scroll = |gd: &mut grid| {
            grid_set_cells(gd, 0, 0, &GRID_DEFAULT_CELL, b"abcdefgh", false);
            grid_scroll_history(gd, 8);
        };
        let sizes = || {
            let mode = window_copy_with_data(id, |data| data.backing.grid().linedata[0].cellsize);
            let pane = with_state(|st| {
                let size = |wp: &window_pane| wp.base.grid().linedata[0].cellsize;
                st.panes.with_any(PaneId(0), size)
            });
            (pane, mode)
        };
        window_copy_with_data(id, |data| scroll(data.backing.grid_mut()));
        with_state(|st| {
            st.panes
                .with_mut_any(PaneId(0), |wp| scroll(wp.base.grid_mut()))
        });
        assert_eq!(sizes(), (Some(10), Some(10)));
        assert!(grid_needs_compact());
        server_compact_grids();
        assert_eq!(sizes(), (Some(8), Some(8)));
        assert!(!grid_needs_compact());
    }

    #[test]
    fn a_mode_that_is_gone_or_has_no_grid_gives_no_scope() {
        let id = ModeId(2);
        assert_eq!(window_copy_with(id, |_, gd| gd.sx), None);
        insert_copy_mode(id, 10, 3);
        window_copy_with_data(id, |data| data.backing.grid = None);
        assert_eq!(window_copy_with(id, |_, gd| gd.sx), None);
    }
}
