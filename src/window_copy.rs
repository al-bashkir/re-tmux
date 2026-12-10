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

#![deny(clippy::undocumented_unsafe_blocks)]

use std::rc::Rc;

use crate::options_::*;
use crate::*;

pub static WINDOW_COPY_MODE: window_mode = window_mode {
    name: "copy-mode",
    flags: 0,
    default_format: None,
    ops: ModeOps::Safe(SafeModeOps {
        init: window_copy_mode_init,
        free: window_copy_mode_free,
        resize: window_copy_mode_resize,
        style_changed: Some(window_copy_mode_style_changed),
        key_table: Some(window_copy_mode_key_table),
        command: Some(window_copy_mode_command),
        formats: Some(window_copy_mode_formats),
        get_screen: Some(window_copy_mode_get_screen),
        update: None,
        key: None,
    }),
};

pub static WINDOW_VIEW_MODE: window_mode = window_mode {
    name: "view-mode",
    flags: 0,
    default_format: None,
    ops: ModeOps::Safe(SafeModeOps {
        init: window_copy_view_mode_init,
        free: window_copy_mode_free,
        resize: window_copy_mode_resize,
        style_changed: Some(window_copy_mode_style_changed),
        key_table: Some(window_copy_mode_key_table),
        command: Some(window_copy_mode_command),
        formats: Some(window_copy_mode_formats),
        get_screen: Some(window_copy_mode_get_screen),
        update: None,
        key: None,
    }),
};

/// The data of a copy mode or a view mode, or null if the entry has none (another mode, or the
/// data is freed). The data stays at its place in its box until the mode is freed.
///
/// # Safety
/// `wme` is a valid entry of the table.
unsafe fn window_copy_data(wme: *mut window_mode_entry) -> *mut window_copy_mode_data {
    // SAFETY: the caller gives a valid entry.
    match unsafe { &mut (*wme).mode_data } {
        ModeData::Copy(data) => &raw mut **data,
        _ => null_mut(),
    }
}

/// The entry of a copy mode or a view mode (the functions of the mode run while it is in the
/// table, live or closed).
fn window_copy_entry(id: ModeId) -> Option<NonNull<window_mode_entry>> {
    with_state(|st| st.modes.get(id))
}

/// The key table of the mode: the table of vi keys with the option mode-keys vi.
fn window_copy_mode_key_table(id: ModeId) -> &'static CStr {
    let Some(wme) = window_copy_entry(id) else {
        return c"copy-mode";
    };
    // SAFETY: the entry is in the table, and the window of its pane is alive.
    if unsafe { window_copy_vi(wme.as_ptr()) } {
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
/// private), and it lives for the one command that runs: the mode entry, the arguments, the mouse
/// event, the client, the session and the winlink are valid for all that time. A command does not
/// remove the mode (it gives `WINDOW_COPY_CMD_CANCEL` and the caller does).
pub struct window_copy_cmd_state<'a> {
    wme: *mut window_mode_entry,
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
    /// Argument `idx` of the copy mode command as a C string, null if there is none.
    fn arg_ptr(&self, idx: u32) -> *const u8 {
        self.wargs.string(idx).map_or(null(), |s| s.as_ptr().cast())
    }

    /// The client of the command, null if there is none (adapter for the functions that take a
    /// pointer).
    fn c_ptr(&self) -> *mut client {
        self.c.map_or(null_mut(), client_ptr_any)
    }

    /// The session of the command, null if there is none (adapter for the functions that take a
    /// pointer).
    fn s_ptr(&self) -> *mut session {
        self.s.map_or(null_mut(), session_ptr_any)
    }

    /// The winlink of the command, null if there is none (adapter for the functions that take a
    /// pointer).
    fn wl_ptr(&self) -> *mut winlink {
        self.wl.map_or(null_mut(), winlink_ptr)
    }

    /// Is the mouse of the client of the command dragging?
    fn dragging(&self) -> bool {
        let c = self.c_ptr();
        // SAFETY: the client of a running command is alive.
        !c.is_null() && unsafe { (*c).tty.mouse_drag_flag } != 0
    }

    /// The options of the session of the command (the options of every session where the command
    /// has none).
    fn session_options(&self) -> *mut options {
        let s = self.s_ptr();
        // SAFETY: the session of a running command is alive, and the global options are read in
        // the thread of the server.
        unsafe {
            if s.is_null() {
                GLOBAL_S_OPTIONS
            } else {
                (*s).options_ptr()
            }
        }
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
    /// The data of a mode with a screen of the size of the pane: the cursor is at the top left,
    /// there is no selection and no search.
    fn new(screen: screen, modekeys: modekey) -> Self {
        window_copy_mode_data {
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
            searchtype: window_copy::WINDOW_COPY_OFF,
            searchdirection: 0,
            searchregex: 0,
            searchstr: None,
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
        }
    }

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

    /// The word separators as bytes (none if there are none).
    fn separators_bytes(&self) -> &[u8] {
        self.separators.as_deref().map_or(b"", CStr::to_bytes)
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
                        gr.cursor_right(0, 0, 0);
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
        if self.cx > limit {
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

    /// Put the cursor on the next line of the history that starts a prompt, or the start of the
    /// output of a command (with `start_output`), going up (`direction` 0) or down. It gives false
    /// if there is none.
    fn cursor_prompt(&mut self, gd: &grid, direction: i32, start_output: bool) -> bool {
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
                return false;
            }
            line = line.wrapping_add_signed(add);

            if grid_peek_line(gd, line).is_some_and(|gl| gl.flags.intersects(line_flag)) {
                break;
            }
        }

        self.cx = 0;
        if line > gd.hsize {
            self.cy = line - gd.hsize;
            self.oy = 0;
        } else {
            self.cy = 0;
            self.oy = gd.hsize - line;
        }
        true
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
    /// is the nearer: (inside, `on_start`, `on_end`). `width` is the width of the line numbers.
    fn mouse_in_selection(&self, gd: &grid, width: u32, x: u32, y: u32) -> (bool, bool, bool) {
        let (sx, sy) = (self.screen.grid().sx, self.screen.grid().sy);

        if self.screen.sel.is_none() {
            return (false, false, false);
        }

        let screeny = gd.hsize.wrapping_sub(self.oy);

        let selx = window_copy_offset(width, self.selx, sx);
        let sely = self.sely.wrapping_sub(screeny);
        if self.sely >= screeny && sely < sy && x == selx && y == sely {
            return (true, true, false);
        }

        let endselx = window_copy_offset(width, self.endselx, sx);
        let endsely = self.endsely.wrapping_sub(screeny);
        if self.endsely >= screeny && endsely < sy && x == endselx && y == endsely {
            return (true, false, true);
        }

        let cursorx = window_copy_offset(width, self.cx, sx);
        let cursory = self.cy;
        if (x != cursorx || y != cursory) && !screen_check_selection(&self.screen, x, y) {
            return (false, false, false);
        }

        let mx = window_copy_unoffset(width, x, sx);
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
        let ey_last = grid_line_length(gd, ey);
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
        let wrapped =
            grid_peek_line(gd, ey).is_some_and(|gl| gl.flags.intersects(grid_line_flag::WRAPPED));
        if (emacs || lastex <= ey_last) && (!wrapped || lastex != ey_last) {
            buf.pop();
        }
        Some(buf)
    }
}

/// Column on the screen of column `cx` of the text, when the line numbers are `width` wide (0:
/// there are none) and the screen is `sx` wide.
fn window_copy_offset(width: u32, cx: u32, sx: u32) -> u32 {
    if width == 0 {
        return cx;
    }
    let content = window_copy_content_sx(width, sx);
    if cx >= content {
        return sx.saturating_sub(1);
    }
    width + cx
}

/// Column of the text of column `vx` of the screen, as `window_copy_offset` (the other way).
fn window_copy_unoffset(width: u32, mut vx: u32, sx: u32) -> u32 {
    if width == 0 {
        return vx;
    }
    let content = window_copy_content_sx(width, sx);
    if vx < width {
        return 0;
    }
    vx -= width;
    if vx >= content {
        return content - 1;
    }
    vx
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
    let Some(wme) = window_mode_entry_find(id_from_bits(arg)) else {
        return;
    };
    // SAFETY: the entry is in the table and its mode is a copy mode, so `wp` and `data` are valid
    // (the timer is deleted when the mode is freed).
    unsafe {
        let wp: *mut window_pane = (*wme.as_ptr()).wp;
        let data = window_copy_data(wme.as_ptr());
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
    // SAFETY: the caller gives valid screens in `src` and `hint`, and `cx` and `cy` point to
    // values that this function may write. The new screen is made here and handed to the caller.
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
    // SAFETY: the caller gives the data of a copy mode and the grid of the pane that it copies.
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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
    // SAFETY: the caller gives a valid entry that has no mode data yet, and its pane is valid. The
    // data is stored in the entry, where it stays at one place until the mode is freed.
    unsafe {
        let wp = (*wme).wp;
        let base = &raw mut (*wp).base;

        let mut screen = screen_new(screen_size_x(base), screen_size_y(base), 0);
        screen_set_default_cursor(&mut screen, GLOBAL_W_OPTIONS);
        let modekeys = modekey::try_from(options_get_number_(
            (*(*wp).window).options_ptr(),
            "mode-keys",
        ) as i32)
        .expect("invalid modekey");

        let mut data = Box::new(window_copy_mode_data::new(screen, modekeys));
        if !(*wp).searchstr_ptr().is_null() {
            data.searchtype = window_copy::WINDOW_COPY_SEARCHUP;
            data.searchregex = (*wp).searchregex;
            data.searchstr = Some(CStr::from_ptr((*wp).searchstr_ptr().cast()).to_owned());
        }
        data.dragtimer
            .set(window_copy_scroll_timer, id_bits((*wme).id));
        data.refresh_timer
            .set(window_copy_refresh_timer, id_bits((*wme).id));

        // The data stays at one place in its box until the mode is freed.
        let data_ptr: *mut window_copy_mode_data = &raw mut *data;
        (*wme).mode_data = ModeData::Copy(data);
        data_ptr
    }
}

/// Start copy mode.
fn window_copy_mode_init(
    id: ModeId,
    _item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> Option<NonNull<screen>> {
    let wme = window_copy_entry(id)?.as_ptr();
    // SAFETY: the entry is in the table, and the pane that it shows is alive.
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

        (*data).scroll_exit = args.is_some_and(|args| args.has(b'e'));
        (*data).hide_position = args.is_some_and(|args| args.has(b'H'));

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

        NonNull::new(&raw mut (*data).screen)
    }
}

/// Start view mode.
fn window_copy_view_mode_init(
    id: ModeId,
    _item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    _args: Option<&args>,
) -> Option<NonNull<screen>> {
    let wme = window_copy_entry(id)?.as_ptr();
    // SAFETY: the entry is in the table, and the pane that it shows is alive.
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

        NonNull::new(&raw mut (*data).screen)
    }
}

/// Free the data of copy mode or of view mode.
fn window_copy_mode_free(id: ModeId) {
    let Some(wme) = window_copy_entry(id) else {
        return;
    };
    let wme = wme.as_ptr();
    // SAFETY: the entry is in the table, and it has left the list of the modes of its pane.
    unsafe {
        let ModeData::Copy(mut data) = std::mem::replace(&mut (*wme).mode_data, ModeData::None)
        else {
            return;
        };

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
        let data = window_copy_data(wme);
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
    /// length of the line (`lastcx`, `lastsx`): a move to other lines goes back to that column.
    fn note_column(&mut self, gd: &grid) {
        let ox = grid_line_length(gd, self.cursor_line(gd));

        if self.cx != ox {
            self.lastcx = self.cx;
            self.lastsx = ox;
        }
    }

    /// After a move of the view or of the cursor: is the cursor past the end of its line, or past
    /// the column that it had before (it must go to the end of the line then)? A rectangle
    /// selection may have the cursor anywhere.
    fn cursor_past_end(&self, gd: &grid) -> bool {
        if self.screen.sel.is_some() && self.rectflag {
            return false;
        }
        let px = grid_line_length(gd, self.cursor_line(gd));
        (self.cx >= self.lastsx && self.cx != px) || self.cx > px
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
            let gap = gd.sy / 4;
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

/// The entry of the first mode of a pane if that is a copy mode or a view mode.
fn window_copy_first_mode(wp: PaneId) -> Option<NonNull<window_mode_entry>> {
    if window_pane_mode_id(wp) == WINDOW_PANE_NO_MODE {
        return None;
    }
    window_mode_entry_find(window_pane_mode_first_id(wp)?)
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
    let Some(wme) = window_copy_first_mode(wp) else {
        return;
    };
    if let Some(w) = pane_window_id(wp) {
        window_set_active_pane_id(w, wp, false);
    }
    let wme = wme.as_ptr();
    // SAFETY: the entry is the first mode of the pane, which is alive. No call below removes the
    // mode, except `window_pane_reset_mode_id`, after which the function returns.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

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
        let delta =
            window_copy_slider_delta(sl_mpos, my, tty_oy, yoff, sy, sb_slider_h, offset, size);

        // Move pane view around based on delta relative to the cursor, maintaining the selection.
        (*data).note_column(gd);
        (*data).cx = (*data).lastcx;

        if delta >= 0 {
            (*data).view_up(gd, delta as u32);
        } else {
            (*data).view_down(gd.sy, delta.wrapping_neg() as u32);
        }

        // Don't also drag tail when dragging a scrollbar, it looks weird.
        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;

        if (*data).cursor_past_end(gd) {
            window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);
        }

        if scroll_exit && (*data).oy == 0 && (*data).screen.sel.is_none() {
            window_pane_reset_mode_id(wp);
            return;
        }

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection_view(wme, 1, 0);
        window_pane_scrollbar_show_id(wp, true);
        window_copy_redraw_screen(wme);
    }
}

/// Move the view of the pane up by a page, or by half a page.
pub fn window_copy_pageup(wp: PaneId, half_page: bool) {
    let Some(wme) = window_copy_first_mode(wp) else {
        return;
    };
    // SAFETY: the entry is the first mode of the pane, which is alive.
    unsafe { window_copy_pageup1(wme.as_ptr(), i32::from(half_page)) };
}

pub unsafe fn window_copy_pageup1(wme: *mut window_mode_entry, half_page: i32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

        (*data).note_column(gd);
        (*data).cx = (*data).lastcx;

        let n = window_copy_page_lines(screen_size_y(&raw mut (*data).screen), half_page != 0);
        (*data).view_up(gd, n);

        if (*data).cursor_past_end(gd) {
            window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);
        }

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection(wme, 1, 0);
        window_pane_scrollbar_show((*wme).wp, true);
        window_copy_redraw_screen(wme);
    }
}

/// Move the view of the pane down by a page, or by half a page, and leave the mode if it gets to
/// the bottom with `scroll_exit`.
pub fn window_copy_pagedown(wp: PaneId, half_page: bool, scroll_exit: bool) {
    let Some(wme) = window_copy_first_mode(wp) else {
        return;
    };
    // SAFETY: the entry is the first mode of the pane, which is alive.
    if unsafe { window_copy_pagedown1(wme.as_ptr(), i32::from(half_page), scroll_exit) } {
        window_pane_reset_mode_id(wp);
    }
}

pub unsafe fn window_copy_pagedown1(
    wme: *mut window_mode_entry,
    half_page: i32,
    scroll_exit: bool,
) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode (the result tells the
    // caller to do it).
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

        (*data).note_column(gd);
        (*data).cx = (*data).lastcx;

        let n = window_copy_page_lines(screen_size_y(&raw mut (*data).screen), half_page != 0);
        (*data).view_down(gd.sy, n);

        if (*data).cursor_past_end(gd) {
            window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        let oy = (*data).previous_paragraph_line(&*screen_grid((*data).backing));

        window_copy_scroll_to(wme, 0, oy, false);
    }
}

pub unsafe fn window_copy_next_paragraph(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        let (ox, oy) = (*data).next_paragraph_pos(&*screen_grid((*data).backing));

        window_copy_scroll_to(wme, ox, oy, false);
    }
}

pub unsafe fn window_copy_get_word(wp: *mut window_pane, x: u32, y: u32) -> Vec<u8> {
    // SAFETY: the caller gives a valid pane whose first mode is a copy mode or a view mode, so
    // the mode data and the screens of its data are valid.
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data = window_copy_data(wme);
        // The backing grid has the wrapped flags, the screen of the mode does not.
        let gd = screen_grid((*data).backing);

        format_grid_word(gd, x, (*gd).hsize.wrapping_add(y).wrapping_sub((*data).oy))
    }
}

pub unsafe fn window_copy_get_line(wp: *mut window_pane, y: u32) -> Vec<u8> {
    // SAFETY: the caller gives a valid pane whose first mode is a copy mode or a view mode, so
    // the mode data and the screens of its data are valid.
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data = window_copy_data(wme);
        let gd = screen_grid((*data).backing);

        format_grid_line(gd, (*gd).hsize.wrapping_add(y).wrapping_sub((*data).oy))
    }
}

pub unsafe fn window_copy_get_hyperlink(wp: *mut window_pane, x: u32, y: u32) -> Option<String> {
    // SAFETY: the caller gives a valid pane whose first mode is a copy mode or a view mode, so
    // the mode data and the screens of its data are valid.
    unsafe {
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data = window_copy_data(wme);
        let gd = screen_grid(&raw mut (*data).screen);

        format_grid_hyperlink(gd, x, (*gd).hsize + y, (*wp).screen)
    }
}

/// Get the current offset into the history and the history size, if the first mode of the pane
/// has data.
pub fn window_copy_current_offset(wp: PaneId) -> Option<(u32, u32)> {
    let wme = window_mode_entry_find(window_pane_mode_first_id(wp)?)?.as_ptr();
    // SAFETY: the entry is in the table, so its mode data is valid when there is some. The backing
    // screen of a copy mode is alive for as long as the mode.
    unsafe {
        let data = window_copy_data(wme);
        if data.is_null() {
            return None;
        }

        let hsize = screen_hsize((*data).backing);
        Some((hsize.wrapping_sub((*data).oy), hsize))
    }
}

/// `window_copy_current_offset` of a pane pointer (adapter for the callers that have a pointer).
///
/// # Safety
/// `wp` is a valid pane.
pub unsafe fn window_copy_get_current_offset(wp: *mut window_pane) -> Option<(u32, u32)> {
    // SAFETY: the caller gives a valid pane.
    window_copy_current_offset(unsafe { pane_id_of(wp) })
}

pub unsafe fn window_copy_cursor_hyperlink_cb(ft: *mut format_tree) -> format_table_type {
    // SAFETY: the format tree is valid while the callback runs, its pane is a pane that shows a
    // copy mode or a view mode (the callbacks are added only for such a mode), and so the mode
    // data and the screens of its data are valid.
    unsafe {
        let wp = format_get_pane(ft);
        let wme = window_pane_mode_first(wp);
        let data = window_copy_data(wme);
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
    // SAFETY: the format tree is valid while the callback runs, its pane is a pane that shows a
    // copy mode or a view mode (the callbacks are added only for such a mode), and so the mode
    // data and the screens of its data are valid.
    unsafe {
        let wp: *mut window_pane = format_get_pane(ft);
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data = window_copy_data(wme);

        window_copy_get_word(wp, (*data).cx, (*data).cy).into()
    }
}

pub unsafe fn window_copy_cursor_line_cb(ft: *mut format_tree) -> format_table_type {
    // SAFETY: the format tree is valid while the callback runs, its pane is a pane that shows a
    // copy mode or a view mode (the callbacks are added only for such a mode), and so the mode
    // data and the screens of its data are valid.
    unsafe {
        let wp: *mut window_pane = format_get_pane(ft);
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data = window_copy_data(wme);

        window_copy_get_line(wp, (*data).cy).into()
    }
}

pub unsafe fn window_copy_search_match_cb(ft: *mut format_tree) -> format_table_type {
    // SAFETY: the format tree is valid while the callback runs, its pane is a pane that shows a
    // copy mode or a view mode (the callbacks are added only for such a mode), and so the mode
    // data is valid.
    unsafe {
        let wp: *mut window_pane = format_get_pane(ft);
        let wme: *mut window_mode_entry = window_pane_mode_first(wp);
        let data = window_copy_data(wme);

        window_copy_match_at_cursor(&*data).map_or_default(Into::into)
    }
}

/// The screen with the lines of the mode (the backing screen).
fn window_copy_mode_get_screen(id: ModeId) -> Option<NonNull<screen>> {
    let wme = window_copy_entry(id)?.as_ptr();
    // SAFETY: the entry is in the table, so its data is alive.
    NonNull::new(unsafe { (*window_copy_data(wme)).backing })
}

/// Add the format keys of the mode to a format tree.
fn window_copy_mode_formats(id: ModeId, tree: &mut format_tree) {
    let Some(wme) = window_copy_entry(id) else {
        return;
    };
    let wme = wme.as_ptr();
    let ft: *mut format_tree = &raw mut *tree;
    // SAFETY: the entry is in the table, and the tree is valid while it is borrowed.
    unsafe {
        let data = window_copy_data(wme);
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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

/// The pane has a new size.
fn window_copy_mode_resize(id: ModeId, sx: u32, sy: u32) {
    let Some(wme) = window_copy_entry(id) else {
        return;
    };
    let wme = wme.as_ptr();
    // SAFETY: the entry is in the table, and the pane that it shows is alive.
    unsafe {
        let data = window_copy_data(wme);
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

fn window_copy_expand_search_string(cs: &mut window_copy_cmd_state) -> bool {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let ss: *const u8 = cs.wargs.string(0).map_or(null(), |s| s.as_ptr().cast());

        if ss.is_null() || *ss == b'\0' {
            return false;
        }

        if cs.args.has(b'F') {
            let expanded = format_single_cstr(
                null_mut(),
                ss,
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

fn window_copy_cmd_append_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        if cs.s.is_some() {
            window_copy_append_selection(wme);
        }
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_append_selection_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;

        if cs.s.is_some() {
            window_copy_append_selection(wme);
        }
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

fn window_copy_cmd_back_to_indentation(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_cursor_move(cs.wme, CursorMove::BackToIndentation, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_begin_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme.cast();
        let data = window_copy_data(wme);

        if let Some(m) = cs.m {
            window_copy_start_drag(cs.c, m);
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        (*data).selflag = selflag::SEL_CHAR;
        window_copy_start_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_stop_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let data = window_copy_data(wme);

        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
        (*data).lineflag = line_sel::LINE_SEL_NONE;
        (*data).selflag = selflag::SEL_CHAR;
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_bottom_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let data = window_copy_data(wme);

        (*data).cx = 0;
        (*data).cy = screen_size_y(&raw mut (*data).screen) - 1;

        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_cancel(_cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
}

fn window_copy_cmd_clear_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

/// Expand a format argument of a copy mode command in the context of the command.
fn window_copy_expand(cs: &window_copy_cmd_state, arg: &CStr) -> Vec<u8> {
    // SAFETY: `cs` is the live state of the running command, so its pane, client, session and
    // winlink are alive, and `arg` is a C string. The result is a new C string that is copied and
    // freed here.
    unsafe {
        let (c, s, wl, wp) = (cs.c_ptr(), cs.s_ptr(), cs.wl_ptr(), (*cs.wme).wp);
        let expanded = format_single_cstr(null_mut(), arg.as_ptr().cast(), c, s, wl, wp);
        let bytes = CStr::from_ptr(expanded.cast()).to_bytes().to_vec();
        free_(expanded);
        bytes
    }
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
    let wme = cs.wme;

    // SAFETY: `wme` is the live entry of the running command.
    unsafe {
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;

        let ocx = (*data).cx;
        let ocy = (*data).cy;
        let ooy = (*data).oy;

        if whole_line {
            (*data).selflag = selflag::SEL_CHAR;
            window_copy_cursor_move(wme, CursorMove::StartOfLine, 0);
        }
        window_copy_start_selection(wme);
        while np > 1 {
            window_copy_cursor_down(wme, 0);
            np -= 1;
        }
        window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);

        if cs.s.is_some() {
            if pipe {
                window_copy_copy_pipe(
                    wme,
                    cs.s,
                    prefix.as_deref(),
                    command.as_deref(),
                    set_paste,
                    set_clip,
                );
            } else {
                window_copy_copy_selection(wme, prefix.as_deref(), set_paste, set_clip);
            }

            if cancel {
                return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
            }
        }
        window_copy_clear_selection(wme);

        (*data).cx = ocx;
        (*data).cy = ocy;
        (*data).oy = ooy;
    }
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
        // SAFETY: `cs.wme` is the live entry of the running command.
        unsafe { window_copy_copy_selection(cs.wme, prefix.as_deref(), set_paste, set_clip) };
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_copy_selection(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;

        window_copy_cmd_copy_selection_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_copy_selection_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;

        window_copy_cmd_copy_selection_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

fn window_copy_cmd_cursor_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_down(wme, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_cursor_down_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_cursor_left(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_move(wme, CursorMove::Left, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_cursor_right(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_move(wme, CursorMove::Right, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

// Scroll line containing the cursor to the given position.

fn window_copy_cmd_scroll_to(cs: &mut window_copy_cmd_state, to: u32) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_scroll_bottom(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);

        let bottom = screen_size_y(&raw mut (*data).screen) - 1;
        window_copy_cmd_scroll_to(cs, bottom)
    }
}

// Scroll line containing the cursor to the middle.

fn window_copy_cmd_scroll_middle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);
        let mid_value = (screen_size_y(&raw mut (*data).screen) - 1) / 2;
        window_copy_cmd_scroll_to(cs, mid_value)
    }
}

// Scroll the pane to the mouse in the scrollbar.
fn window_copy_cmd_scroll_to_mouse(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs.
    let wp = unsafe { pane_id_of((*cs.wme).wp) };
    let scroll_exit = cs.wargs.has(b'e');

    // Without a client there is no slider position to follow, and without a mouse event there
    // is no position of the mouse (C crashes in both cases).
    if let (Some(c), Some(m)) = (cs.c, cs.m) {
        window_copy_scroll(wp, c, m.y, scroll_exit);
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

// Scroll line containing the cursor to the top.

fn window_copy_cmd_scroll_top(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_cmd_scroll_to(cs, 0)
}

fn window_copy_cmd_cursor_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_up(wme, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_centre_vertical(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        window_copy_update_cursor(wme, (*data).cx, (*(*wme).wp).sy / 2);
        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_centre_horizontal(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        window_copy_update_cursor(wme, (*(*wme).wp).sx / 2, (*data).cy);
        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_end_of_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;

        window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_halfpage_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_halfpage_down_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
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

fn window_copy_cmd_halfpage_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_pageup1(wme, 1);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_toggle_position(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        (*data).hide_position = !(*data).hide_position;
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_history_bottom(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_history_top(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_jump_again(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;

        match (*data).jumptype {
            window_copy::WINDOW_COPY_JUMPFORWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::Jump, 0);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPBACKWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::JumpBack, 0);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOFORWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::JumpTo, 0);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOBACKWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::JumpToBack, 0);
                    np -= 1;
                }
            }
            _ => (),
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_jump_reverse(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;

        match (*data).jumptype {
            window_copy::WINDOW_COPY_JUMPFORWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::JumpBack, 0);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPBACKWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::Jump, 0);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOFORWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::JumpToBack, 0);
                    np -= 1;
                }
            }
            window_copy::WINDOW_COPY_JUMPTOBACKWARD => {
                while np != 0 {
                    window_copy_cursor_move(wme, CursorMove::JumpTo, 0);
                    np -= 1;
                }
            }
            _ => (),
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_middle_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        (*data).cx = 0;
        (*data).cy = (screen_size_y(&raw mut (*data).screen) - 1) / 2;

        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_previous_matching_bracket(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;
        let data = window_copy_data(wme);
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
                        window_copy_cursor_move(
                            wme,
                            CursorMove::PreviousWord {
                                separators: &close[..3],
                                already: true,
                            },
                            0,
                        );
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

fn window_copy_cmd_next_matching_bracket(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;
        let data = window_copy_data(wme);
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
                        window_copy_cursor_move(wme, CursorMove::NextWordEnd(&open[..3]), 0);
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

fn window_copy_cmd_next_paragraph(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_next_paragraph(wme);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_next_space(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_move(wme, CursorMove::NextWord(b""), 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_next_space_end(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np: u32 = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_move(wme, CursorMove::NextWordEnd(b""), 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_next_word(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        let separators = options_get_string_(cs.session_options(), "word-separators");
        let separators = CStr::from_ptr(separators.cast()).to_bytes();

        while np != 0 {
            window_copy_cursor_move(wme, CursorMove::NextWord(separators), 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_next_word_end(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        let separators = options_get_string_(cs.session_options(), "word-separators");
        let separators = CStr::from_ptr(separators.cast()).to_bytes();

        while np != 0 {
            window_copy_cursor_move(wme, CursorMove::NextWordEnd(separators), 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_other_end(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let np = (*wme).prefix;
        let data = window_copy_data(wme);

        (*data).selflag = selflag::SEL_CHAR;
        if !np.is_multiple_of(2) {
            window_copy_other_end(wme);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_selection_mode(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let so: *mut options = cs.session_options();
        let data = window_copy_data(wme);
        let s = cs.arg_ptr(0);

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

fn window_copy_cmd_page_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_page_down_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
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

fn window_copy_cmd_page_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_pageup1(wme, 0);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_previous_paragraph(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_previous_paragraph(wme);
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_previous_space(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        while np != 0 {
            window_copy_cursor_move(
                wme,
                CursorMove::PreviousWord {
                    separators: b"",
                    already: true,
                },
                0,
            );
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_previous_word(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let mut np = (*wme).prefix;

        let separators = options_get_string_(cs.session_options(), "word-separators");
        let separators = CStr::from_ptr(separators.cast()).to_bytes();

        while np != 0 {
            window_copy_cursor_move(
                wme,
                CursorMove::PreviousWord {
                    separators,
                    already: true,
                },
                0,
            );
            np -= 1;
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_rectangle_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        window_copy_rectangle_set(wme, true);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_rectangle_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        window_copy_rectangle_set(wme, false);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_rectangle_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        (*data).lineflag = line_sel::LINE_SEL_NONE;
        window_copy_rectangle_set(wme, !(*data).rectflag);

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_scroll_exit_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);

        (*data).scroll_exit = true;

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_scroll_exit_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);

        (*data).scroll_exit = false;

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_scroll_exit_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);

        (*data).scroll_exit = !(*data).scroll_exit;

        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_scroll_down(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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
        let dragging = cs.dragging();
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

fn window_copy_cmd_scroll_down_and_cancel(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;

        // With a selection but no active drag, only scroll the view.
        let dragging = cs.dragging();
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

fn window_copy_cmd_scroll_up(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;

        // If at the top, nothing can change, so return WINDOW_COPY_CMD_NOTHING and do not repaint
        // anything.
        if (*data).oy == screen_hsize((*data).backing) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        // With a selection but no active drag, only scroll the view.
        let dragging = cs.dragging();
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

fn window_copy_cmd_search_again(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_search_reverse(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_select_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;

        (*data).lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        (*data).rectflag = false;
        (*data).selflag = selflag::SEL_LINE;
        (*data).dx = (*data).cx;
        (*data).dy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        window_copy_cursor_move(wme, CursorMove::StartOfLine, 0);
        (*data).selrx = (*data).cx;
        (*data).selry = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).endselry = (*data).selry;
        window_copy_start_selection(wme);
        window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);
        (*data).endselry = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).endselrx = window_copy_find_length(wme, (*data).endselry);
        while np > 1 {
            window_copy_cursor_down(wme, 0);
            window_copy_cursor_move(wme, CursorMove::EndOfLine, 0);
            np -= 1;
        }

        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_select_word(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let session_options: *mut options = cs.session_options();
        let data = window_copy_data(wme);
        // u_int px, py, nextx, nexty;

        (*data).lineflag = line_sel::LINE_SEL_LEFT_RIGHT;
        (*data).rectflag = false;
        (*data).selflag = selflag::SEL_WORD;
        (*data).dx = (*data).cx;
        (*data).dy = screen_hsize((*data).backing) + (*data).cy - (*data).oy;

        (*data).set_separators(options_get_string_(session_options, "word-separators"));
        window_copy_cursor_move(
            wme,
            CursorMove::PreviousWord {
                separators: (*data).separators_bytes(),
                already: false,
            },
            0,
        );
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
            window_copy_cursor_move(wme, CursorMove::NextWordEnd((*data).separators_bytes()), 1);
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

fn window_copy_cmd_set_mark(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);

        (*data).mx = (*data).cx;
        (*data).my = screen_hsize((*data).backing) + (*data).cy - (*data).oy;
        (*data).showmark = 1;
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_start_of_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_cursor_move(cs.wme, CursorMove::StartOfLine, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_top_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);

        (*data).cx = 0;
        (*data).cy = 0;

        window_copy_update_selection(wme, 1, 0);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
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

    // SAFETY: `cs.wme` is the live entry of the running command.
    unsafe {
        window_copy_copy_pipe(
            cs.wme,
            cs.s,
            prefix.as_deref(),
            command.as_deref(),
            set_paste,
            set_clip,
        );
    }
    window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
}

fn window_copy_cmd_copy_pipe(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_cmd_copy_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_copy_pipe_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_cmd_copy_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

fn window_copy_cmd_pipe_no_clear(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    let command = cs
        .wargs
        .string(0)
        .filter(|arg| cs.s.is_some() && !arg.is_empty())
        .map(|arg| window_copy_expand(cs, arg));

    // SAFETY: `cs.wme` is the live entry of the running command.
    unsafe { window_copy_pipe(cs.wme, cs.s, command.as_deref()) };
    window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
}

fn window_copy_cmd_pipe(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_cmd_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_pipe_and_cancel(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_cmd_pipe_no_clear(cs);
        window_copy_clear_selection(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL
    }
}

fn window_copy_cmd_goto_line(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let arg0 = cs.arg_ptr(0);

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

fn window_copy_cmd_jump_backward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;
        let arg0 = cs.arg_ptr(0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPBACKWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_move(wme, CursorMove::JumpBack, 0);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_jump_forward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;
        let arg0 = cs.arg_ptr(0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPFORWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_move(wme, CursorMove::Jump, 0);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_jump_to_backward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;
        let arg0 = cs.arg_ptr(0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPTOBACKWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_move(wme, CursorMove::JumpToBack, 0);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_jump_to_forward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut np = (*wme).prefix;
        let arg0 = cs.arg_ptr(0);

        if *arg0 != b'\0' {
            (*data).jumptype = window_copy::WINDOW_COPY_JUMPTOFORWARD;
            (*data).jumpchar = window_copy_jumpchar(arg0);
            while np != 0 {
                window_copy_cursor_move(wme, CursorMove::JumpTo, 0);
                np -= 1;
            }
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_jump_to_mark(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_jump_to_mark(wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_next_prompt(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_cursor_prompt(wme, 1, cs.wargs.has(b'o'));
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_previous_prompt(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;

        window_copy_cursor_prompt(wme, 0, cs.wargs.has(b'o'));
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_search_backward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_search_backward_text(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_search_forward(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_search_forward_text(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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

fn window_copy_cmd_search_backward_incremental(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut arg1 = cs.arg_ptr(0);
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

fn window_copy_cmd_search_forward_incremental(
    cs: &mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
        let mut arg1 = cs.arg_ptr(0);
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).swp;
        let data = window_copy_data(wme);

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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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
        let data = window_copy_data(wme);

        if window_pane_mode_first(wp) != wme || !(*data).refresh_active {
            return;
        }

        // Skip the refresh while a selection is being made, otherwise it would move; only follow
        // new output if the cursor is still at the bottom.
        if (*data).refresh_due(
            (*wp)
                .flags
                .intersects(window_pane_flags::PANE_UNSEENCHANGES),
        ) {
            window_copy_do_refresh(wme, (*data).refresh_follows());
            window_copy_redraw_screen(wme);
            // The timer runs outside key handling, so force a repaint.
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
            (*wp).flags &= !window_pane_flags::PANE_UNSEENCHANGES;
        }

        window_copy_refresh_arm(wme);
    }
}

unsafe fn window_copy_refresh_allowed(wme: *mut window_mode_entry) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        // Do not refresh a view of another pane (copy-mode -s): the source may disappear and
        // changes are not tracked on this pane.
        (*data).refresh_allowed((*wme).swp != (*wme).wp)
    }
}

unsafe fn window_copy_refresh_start(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        if !window_copy_refresh_allowed(wme) || (*data).refresh_active {
            return;
        }
        (*data).refresh_active = true;
        window_copy_refresh_arm(wme);
    }
}

unsafe fn window_copy_refresh_stop(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        (*data).refresh_active = false;
        (*data).refresh_timer.del();
    }
}

fn window_copy_cmd_refresh_now(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme = cs.wme;
        let data = window_copy_data(wme);
        let wp = (*wme).wp;

        if !window_copy_refresh_allowed(wme) {
            return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
        }

        window_copy_do_refresh(wme, (*data).refresh_follows());
        (*wp).flags &= !window_pane_flags::PANE_UNSEENCHANGES;

        window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW
    }
}

fn window_copy_cmd_refresh_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_refresh_start(cs.wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_refresh_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_refresh_stop(cs.wme);
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

fn window_copy_cmd_refresh_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let data = window_copy_data(cs.wme);

        if (*data).refresh_active {
            window_copy_refresh_stop(cs.wme);
        } else {
            window_copy_refresh_start(cs.wme);
        }
        window_copy_cmd_action::WINDOW_COPY_CMD_MOVE
    }
}

/// Put the cursor line in the middle of the pane, then at the top, then at the bottom.
fn window_copy_cmd_recentre_top_bottom(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    #[derive(Copy, Clone)]
    enum target {
        Middle,
        Top,
        Bottom,
    }

    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        let wme: *mut window_mode_entry = cs.wme;
        let data = window_copy_data(wme);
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
    f: fn(&mut window_copy_cmd_state) -> window_copy_cmd_action,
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

/// Run a command of copy mode or of view mode (`send-keys -X`).
fn window_copy_mode_command(
    id: ModeId,
    c: Option<ClientId>,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    args: &args,
    m: Option<&mouse_event>,
) {
    let Some(wme) = window_mode_entry_find(id) else {
        return;
    };
    let Some(command) = args.string(0) else {
        return;
    };
    let wme = wme.as_ptr();
    // SAFETY: the entry is in the table, so its pane and its data are alive. The state of the
    // command lives for this one call, as `window_copy_cmd_state` needs.
    unsafe {
        let data = window_copy_data(wme);
        let wp = (*wme).wp;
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
                let cp = c.map_or(null_mut(), client_ptr_any);
                if !cp.is_null()
                    && (*cp).flags.intersects(client_flag::READONLY)
                    && WINDOW_COPY_CMD_NOT_READONLY.contains(&window_copy_cmd_table_i.command)
                {
                    status_message_set!(cp, -1, 1, false, false, "client is read-only");
                    return;
                }

                let Ok(wargs) = args_parse(&window_copy_cmd_table_i.args, args.values()) else {
                    break;
                };
                let mut cs = window_copy_cmd_state {
                    wme,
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

        if !command.to_bytes().starts_with(b"search-") && (*data).searchmark.is_some() {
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let old_oy = (*data).oy;

        (*data).goto_position(&*screen_grid((*data).backing), px, py);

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
    if gce.flags.intersects(grid_flag::PADDING) {
        return CellBytes::new(b"");
    }
    if !gce.flags.intersects(grid_flag::EXTENDED) {
        return CellBytes::new(&[gce.data()]);
    }
    if gce.flags.intersects(grid_flag::TAB) {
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

/// True if the text has no upper case ASCII letter (a search then ignores the case).
fn window_copy_is_lowercase(text: &[u8]) -> bool {
    text.iter().all(|c| *c == c.to_ascii_lowercase())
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
    wme: *mut window_mode_entry,
    what: SearchFor,
    fx: u32,
    fy: u32,
    endline: u32,
    wrap: bool,
) -> bool {
    // SAFETY: the entry is a copy mode entry that is alive (the callers hold it), so its data and
    // its backing screen are valid. The grid is borrowed for the search only; the jump comes after.
    let found = unsafe {
        let data = window_copy_data(wme);
        window_copy_search_find(&*screen_grid((*data).backing), what, fx, fy, endline, wrap)
    };
    let Some((px, py)) = found else {
        return false;
    };
    // SAFETY: as above.
    unsafe { window_copy_scroll_to(wme, px, py, true) };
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
        if py < gd.hsize - self.oy {
            return None;
        }
        if py > gd.hsize - self.oy + gd.sy - 1 {
            return None;
        }
        Some(((py - (gd.hsize - self.oy)) * gd.sx) + px)
    }

    /// Go right, after the match that has the mark of the cell at fx,fy (nothing moves if the
    /// cell has no mark). The move stops at the end of the grid, or goes to the start of it with
    /// `wrapflag`.
    fn move_after_search_mark(&self, gd: &grid, fx: &mut u32, fy: &mut u32, wrapflag: bool) {
        if let Some(start) = self.search_mark_at(gd, *fx, *fy)
            && self.mark_at(start as usize) != 0
        {
            while let Some(at) = self.search_mark_at(gd, *fx, *fy) {
                if self.mark_at(at as usize) != self.mark_at(start as usize) {
                    break;
                }
                // Stop if not wrapping and at the end of the grid.
                if !wrapflag && *fx == gd.sx - 1 && *fy == gd.hsize + gd.sy - 1 {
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
        self.searchmore = 0;

        self.searchmark = None;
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
        if visible_only {
            (start, end) = self.visible_lines(gd);
        } else {
            start = 0;
            end = gd.hsize + gd.sy;
            stop = now() + WINDOW_COPY_SEARCH_ALL_TIMEOUT;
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

        let cy = gd.hsize - self.oy + self.cy;

        let mut at = self.search_mark_at(gd, self.cx, cy)?;

        if self.mark_at(at as usize) == 0
            && (at == 0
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

/// A screen with the cells of the text of a search: one line, as wide as the text. None if the
/// text takes no cell. A byte that is not part of a character is not in the cells, as tmux 3.8
/// leaves it out.
fn window_copy_search_screen(text: &[u8]) -> Option<screen> {
    let text = screen_write_valid_text(text);
    let width = screen_write_strlen!("{}", text) as u32;
    if width == 0 {
        return None;
    }
    let mut ss = screen_new(width, 1, 0);
    ScreenWriter::start(&mut ss).puts(&GRID_DEFAULT_CELL, &text);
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
    /// mark.
    fn search_place_cursor(&mut self, gd: &grid, down: bool, emacs: bool, wrapflag: bool) {
        let mut fx = self.cx;
        let mut fy = gd.hsize - self.oy + self.cy;

        if down {
            // When in Emacs mode, position the cursor just after the mark.
            if emacs {
                self.move_after_search_mark(gd, &mut fx, &mut fy, wrapflag);
                self.cx = fx;
                self.cy = fy + self.oy - gd.hsize;
            }
        } else if let Some(start) = self.search_mark_at(gd, fx, fy) {
            // When searching backward, position the cursor at the beginning of the mark.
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let gd: &grid = &*screen_grid((*data).backing);
        let text: Vec<u8> = (*data)
            .searchstr
            .as_deref()
            .map_or_default(|s| s.to_bytes().to_vec());

        if regex != 0 && !text.iter().any(|c| b"^$*+()?[].\\".contains(c)) {
            regex = 0;
        }

        (*data).searchdirection = direction;

        if (*data).timeout != 0 {
            return false;
        }

        let visible_only;
        if (*data).searchall != 0 || (*wp).searchstr_ptr().is_null() || (*wp).searchregex != regex {
            visible_only = false;
            (*data).searchall = 0;
        } else {
            visible_only = CStr::from_ptr((*wp).searchstr_ptr().cast()).to_bytes() == text;
        }
        if !visible_only && (*data).searchmark.is_some() {
            (*data).clear_marks();
        }
        (*wp).set_searchstr(&text);
        (*wp).searchregex = regex;

        let Some(mut ss) = window_copy_search_screen(&text) else {
            return false;
        };

        let wrapflag = options_get_number_((*(*wp).window).options_ptr(), "wrap-search") != 0;
        let cis = window_copy_is_lowercase(&text);
        let keys = modekey::try_from(
            options_get_number_((*(*wp).window).options_ptr(), "mode-keys") as i32,
        );
        let down = direction != 0;

        let what = SearchFor {
            sgd: ss.grid(),
            cis,
            down,
            regex: regex != 0,
        };
        let (fx, fy, endline) =
            (*data).search_start(gd, down, keys == Ok(modekey::MODEKEY_VI), wrapflag);

        let found = window_copy_search_jump(wme, what, fx, fy, endline, wrapflag);
        if found {
            window_copy_search_marks_for(wme, what, visible_only);

            if down && let Some((fx, fy)) = (*data).search_again_from(gd, wrapflag) {
                window_copy_search_jump(wme, what, fx, fy, endline, wrapflag);
            }

            (*data).search_place_cursor(gd, down, keys == Ok(modekey::MODEKEY_EMACS), wrapflag);
        }
        window_copy_redraw_screen(wme);

        screen_free(&mut ss);
        found
    }
}

/// Mark the matches of a search on the data of the entry (see `search_marks`). It is false if the
/// regular expression is not valid.
fn window_copy_search_marks_for(
    wme: *mut window_mode_entry,
    what: SearchFor,
    visible_only: bool,
) -> bool {
    // SAFETY: the entry is a copy mode entry that is alive (the callers hold it), so its data and
    // its backing screen are valid. The grid and the data are different objects.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);
        // SAFETY: `get_timer` reads the clock into a local.
        let mut now = || get_timer();
        (*data).search_marks(gd, what, visible_only, &mut now) != MarksEnd::BadRegex
    }
}

/// Mark the matches of the search string of the entry. `ssp` is the screen with the cells of the
/// string, or null (it is made then).
pub unsafe fn window_copy_search_marks(
    wme: *mut window_mode_entry,
    ssp: *mut screen,
    regex: i32,
    visible_only: i32,
) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid, and `ssp` is null or a valid screen. Nothing here
    // removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let text: Vec<u8> = (*data)
            .searchstr
            .as_deref()
            .map_or_default(|s| s.to_bytes().to_vec());

        let mut owned: Option<screen> = None;
        let sgd: &grid = if ssp.is_null() {
            let Some(ss) = window_copy_search_screen(&text) else {
                return false;
            };
            owned.insert(ss).grid()
        } else {
            &*screen_grid(ssp)
        };
        let what = SearchFor {
            sgd,
            cis: window_copy_is_lowercase(&text),
            down: true,
            regex: regex != 0,
        };
        let ok = window_copy_search_marks_for(wme, what, visible_only != 0);
        if let Some(mut ss) = owned {
            screen_free(&mut ss);
        }
        ok
    }
}

pub unsafe fn window_copy_clear_marks(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        (*data).clear_marks();
    }
}

pub unsafe fn window_copy_search_up(wme: *mut window_mode_entry, regex: i32) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode.
    unsafe { window_copy_search(wme, 0, regex) }
}

pub unsafe fn window_copy_search_down(wme: *mut window_mode_entry, regex: i32) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode.
    unsafe { window_copy_search(wme, 1, regex) }
}

pub unsafe fn window_copy_goto_line(wme: *mut window_mode_entry, linestr: *const u8) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid, and `linestr` is a C string. Nothing here removes the
    // mode.
    unsafe {
        let data = window_copy_data(wme);

        let Ok(lineno) = strtonum(linestr, -1, i32::MAX) else {
            return;
        };

        (*data).goto_line(
            screen_hsize((*data).backing),
            window_copy_line_number_is_absolute(wme),
            lineno,
        );

        window_copy_update_selection(wme, 1, 0);
        window_copy_redraw_screen(wme);
    }
}

/// The text of the match that the cursor is on, or just after: none if there are no marks, or no
/// match there. A byte that is not valid UTF-8 is replaced.
/// The text of the search match that the cursor is on (none if it is on none).
fn window_copy_match_at_cursor(data: &window_copy_mode_data) -> Option<Vec<u8>> {
    // SAFETY: the backing screen of a mode lives as long as its data, and nothing changes it while
    // the grid is read.
    let gd = unsafe { &*screen_grid(data.backing) };
    data.match_at_cursor(gd)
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
    /// Read the styles of the options of `oo`, with the formats of `ft`; the styles of the line
    /// numbers only if `numbers`.
    ///
    /// # Safety
    /// `oo` and `ft` are valid.
    unsafe fn new(oo: *mut options, ft: *mut format_tree, numbers: bool) -> Self {
        let mut st = Self {
            position: GRID_DEFAULT_CELL,
            matched: GRID_DEFAULT_CELL,
            current: GRID_DEFAULT_CELL,
            mark: GRID_DEFAULT_CELL,
            line: GRID_DEFAULT_CELL,
            number: GRID_DEFAULT_CELL,
            current_number: GRID_DEFAULT_CELL,
        };
        // SAFETY: as the caller says; each cell is valid for writes.
        unsafe {
            style_apply(&raw mut st.position, oo, c!("copy-mode-position-style"), ft);
            style_apply(&raw mut st.matched, oo, c!("copy-mode-match-style"), ft);
            style_apply(
                &raw mut st.current,
                oo,
                c!("copy-mode-current-match-style"),
                ft,
            );
            style_apply(&raw mut st.mark, oo, c!("copy-mode-mark-style"), ft);
            style_apply(&raw mut st.line, oo, c!("copy-mode-current-line-style"), ft);
            if numbers {
                style_apply(
                    &raw mut st.number,
                    oo,
                    c!("copy-mode-line-number-style"),
                    ft,
                );
                style_apply(
                    &raw mut st.current_number,
                    oo,
                    c!("copy-mode-current-line-number-style"),
                    ft,
                );
            }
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

        if let Some(mut cursor) = self.search_mark_at(gd, self.cx, cy) {
            if cursor != 0 && emacs && self.searchdirection != 0 {
                if u32::from(self.mark_at(cursor as usize - 1)) == mark {
                    cursor -= 1;
                    found = true;
                }
            } else if u32::from(self.mark_at(cursor as usize)) == mark {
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

/// Is the option mode-keys of the window of the mode emacs?
unsafe fn window_copy_emacs(wme: *mut window_mode_entry) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let oo = (*(*(*wme).wp).window).options_ptr();
        modekey::try_from(options_get_number_(oo, "mode-keys") as i32) == Ok(modekey::MODEKEY_EMACS)
    }
}

/// Draw the line `fy` of the backing grid, `nx` columns of it, at the column `px` of the line `py`
/// of the context.
unsafe fn window_copy_write_one(
    wme: *mut window_mode_entry,
    ctx: *mut screen_write_ctx,
    px: u32,
    py: u32,
    fy: u32,
    nx: u32,
    st: &CopyStyles,
) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid, and `ctx` is a valid context that writes to a screen
    // of the mode or to its pane. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);
        let emacs = window_copy_emacs(wme);

        screen_write_cursormove(ctx, px as i32, py as i32, 0);
        for fx in 0..nx {
            let mut gc = grid_get_cell(gd, fx, fy);
            let draw = window_copy_cell_draw(&gc, fx, nx);
            if draw == CellDraw::Blank {
                screen_write_putc(ctx, &GRID_DEFAULT_CELL, b' ');
                continue;
            }
            (*data).update_style(gd, fx, fy, &mut gc, st, emacs);
            match draw {
                CellDraw::Blank => (),
                CellDraw::Padding => {
                    // The padding cell is drawn as a space only if the character before it did
                    // not move the cursor past it.
                    let (cx, cy) = ((*(*ctx).s).cx, (*(*ctx).s).cy);
                    if cy == py && cx <= px + fx {
                        gc.flags &= !grid_flag::PADDING;
                        screen_write_cursormove(ctx, (px + fx) as i32, py as i32, 0);
                        screen_write_putc(ctx, &raw const gc, b' ');
                    }
                }
                CellDraw::Tab(width) => {
                    gc.flags &= !grid_flag::TAB;
                    for _ in 0..width {
                        screen_write_putc(ctx, &raw const gc, b' ');
                    }
                }
                CellDraw::Cell => screen_write_cell(ctx, &raw mut gc),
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
unsafe fn window_copy_line_number_mode(wme: *mut window_mode_entry) -> window_copy_line_numbers {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let oo: *mut options = (*(*wp).window).options_ptr();

        window_copy_line_numbers::of_state(
            (*data).line_numbers,
            options_get_number_(oo, "copy-mode-line-numbers"),
        )
    }
}

/// Do the line numbers start at the first line of history?
unsafe fn window_copy_line_number_is_absolute(wme: *mut window_mode_entry) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode.
    unsafe { window_copy_line_number_mode(wme).is_absolute() }
}

unsafe fn window_copy_line_numbers_active(wme: *mut window_mode_entry) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode.
    unsafe { window_copy_line_number_mode(wme).is_active() }
}

/// Does copy mode style the line with the cursor?
unsafe fn window_copy_cursor_line_active(wme: *mut window_mode_entry) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let oo: *mut options = (*(*(*wme).wp).window).options_ptr();

        cstr_to_str(options_get_string_(oo, "copy-mode-current-line-style")) != "default"
    }
}

/// Width of the line numbers and the space after them, 0 if there are none.
unsafe fn window_copy_line_number_width(wme: *mut window_mode_entry) -> u32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

        window_copy_line_number_mode(wme).width(gd.hsize, gd.sy)
    }
}

/// The columns of the text on a screen that is `sx` wide, with line numbers that are `width` wide
/// (0: there are none).
fn window_copy_content_sx(width: u32, sx: u32) -> u32 {
    if width >= sx {
        1
    } else if width != 0 {
        sx - width
    } else {
        sx
    }
}

/// Column on the screen of column cx of the text (sx is the width of the screen).
unsafe fn window_copy_cursor_offset(wme: *mut window_mode_entry, cx: u32, sx: u32) -> u32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode.
    unsafe { window_copy_offset(window_copy_line_number_width(wme), cx, sx) }
}

/// Column of the text of column vx of the screen (sx is the width of the screen).
unsafe fn window_copy_cursor_unoffset(wme: *mut window_mode_entry, vx: u32, sx: u32) -> u32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode.
    unsafe { window_copy_unoffset(window_copy_line_number_width(wme), vx, sx) }
}

/// Turn the line numbers of the copy mode of a pane on or off (nothing happens if the first mode
/// is not a copy mode).
pub fn window_copy_set_line_numbers(wp: PaneId, enabled: bool) {
    if window_pane_mode_id(wp) != WINDOW_PANE_COPY_MODE {
        return;
    }
    let Some(wme) = window_pane_mode_first_id(wp).and_then(window_mode_entry_find) else {
        return;
    };
    // SAFETY: the entry is the first mode of the pane, which is alive.
    unsafe { window_copy_set_line_numbers1(wme.as_ptr(), enabled, false) };
}

/// Turn the line numbers of a copy mode on or off. `force` makes them show even if the option is
/// off (the mode is then 2, the default numbering).
unsafe fn window_copy_set_line_numbers1(wme: *mut window_mode_entry, enabled: bool, force: bool) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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

fn window_copy_cmd_line_numbers_on(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_set_line_numbers1(cs.wme, true, true);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

fn window_copy_cmd_line_numbers_off(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_set_line_numbers1(cs.wme, false, false);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

fn window_copy_cmd_line_numbers_toggle(cs: &mut window_copy_cmd_state) -> window_copy_cmd_action {
    // SAFETY: the entry of the state is valid while the command runs (see
    // `window_copy_cmd_state`), so its pane, its data and the screens of its data are valid. A
    // command does not remove the mode.
    unsafe {
        window_copy_set_line_numbers1(cs.wme, !window_copy_line_numbers_active(cs.wme), true);
        window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING
    }
}

pub unsafe fn window_copy_write_line(
    wme: *mut window_mode_entry,
    ctx: *mut screen_write_ctx,
    py: u32,
) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid, and `ctx` is a valid context that writes to a screen
    // of the mode or to its pane. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let s: *mut screen = &raw mut (*data).screen;
        let oo: *mut options = (*(*wp).window).options_ptr();
        let sx = screen_size_x(s);
        let hsize = screen_hsize((*data).backing);

        let mode = window_copy_line_number_mode(wme);
        let width = mode.width(hsize, screen_size_y((*data).backing));
        let content_sx = window_copy_content_sx(width, sx);

        let ft = format_create_defaults(null_mut(), null_mut(), null_mut(), null_mut(), wp);
        let st = CopyStyles::new(oo, ft, width != 0);

        if width != 0 {
            let current = py == (*data).cy;
            let line_number = mode.number(py, (*data).cy, (*data).oy, hsize);
            screen_write_cursormove(ctx, 0, py as i32, 0);
            screen_write_nputs!(
                ctx,
                width as isize,
                if current {
                    &raw const st.current_number
                } else {
                    &raw const st.number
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
            &st,
        );

        if py == 0 && (*s).rupper < (*s).rlower && !(*data).hide_position {
            let value = options_get_string_(oo, "copy-mode-position-format");
            if *value != b'\0' {
                let expanded = format_expand(ft, value);
                if *expanded != b'\0' {
                    screen_write_cursormove(ctx, width as i32, 0, 0);
                    format_draw(
                        ctx,
                        &raw const st.position,
                        content_sx,
                        CStr::from_ptr(expanded.cast()).to_bytes(),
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid, and `ctx` is a valid context that writes to a screen
    // of the mode or to its pane. Nothing here removes the mode.
    unsafe {
        // C counts in u_int: a count that wraps the end gives no lines.
        for yy in py..py.wrapping_add(ny) {
            window_copy_write_line(wme, ctx, yy);
        }
    }
}

/// The first line and the number of lines to draw again when the cursor goes from the line `old_y`
/// to the line `new_y` of the screen, with a selection of the kind `sel` on a screen of `sy` lines
/// that the view moved by `oy` lines.
fn window_copy_redraw_selection_lines(
    old_y: u32,
    new_y: u32,
    sel: selflag,
    sy: u32,
    oy: u32,
) -> (u32, u32) {
    let (start, mut end) = if old_y <= new_y {
        (old_y, new_y)
    } else {
        (new_y, old_y)
    };

    // In word selection mode the first word on the line below the cursor might be selected, so
    // add this line to the redraw area.
    if sel == selflag::SEL_WORD && end < sy + oy - 1 {
        end += 1;
    } // Last grid line in data coordinates.
    (start, end - start + 1)
}

pub unsafe fn window_copy_redraw_selection(wme: *mut window_mode_entry, old_y: u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

        let (start, n) = window_copy_redraw_selection_lines(
            old_y,
            (*data).cy,
            (*data).selflag,
            gd.sy,
            (*data).oy,
        );
        window_copy_redraw_lines(wme, start, n);
    }
}

/// Write the lines `py` to `py + ny` of the screen of the mode to a context, and put the cursor of
/// the context where the cursor of the mode is.
unsafe fn window_copy_write_lines_and_cursor(
    wme: *mut window_mode_entry,
    ctx: *mut screen_write_ctx,
    py: u32,
    ny: u32,
) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid, and `ctx` is a valid context that writes to a screen
    // of the mode or to its pane. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        for i in py..(py + ny) {
            window_copy_write_line(wme, ctx, i);
        }
        screen_write_cursormove(
            ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(&raw mut (*data).screen))
                as i32,
            (*data).cy as i32,
            0,
        );
    }
}

pub unsafe fn window_copy_redraw_lines(wme: *mut window_mode_entry, py: u32, ny: u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let mut ctx: screen_write_ctx = zeroed();

        if window_copy_line_number_width(wme) != 0 {
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
            window_copy_write_lines_and_cursor(wme, &raw mut ctx, py, ny);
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
        window_copy_write_lines_and_cursor(wme, &raw mut ctx, py, ny);
        screen_write_stop(&raw mut ctx);

        window_pane_scrollbar_redraw(wp);
    }
}

pub unsafe fn window_copy_redraw_screen(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        window_copy_redraw_lines(wme, 0, screen_size_y(&raw mut (*data).screen));
    }
}

/// The styles of the pane changed.
fn window_copy_mode_style_changed(id: ModeId) {
    let Some(wme) = window_copy_entry(id) else {
        return;
    };
    let wme = wme.as_ptr();
    // SAFETY: the entry is in the table, and the pane that it shows is alive.
    unsafe {
        let data = window_copy_data(wme);

        if (*data).screen.sel.is_some() {
            window_copy_set_selection(wme, 0, 1);
        }
        window_copy_redraw_screen(wme);
    }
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
        let content_sx = window_copy_content_sx(numbers, sx);
        if old_cx >= content_sx || cx >= content_sx {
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
    fn set_cursor(&mut self, gd: &grid, vi: bool, mut cx: u32, cy: u32) -> (u32, u32) {
        if !self.rectflag && cy < self.screen.grid().sy {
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
unsafe fn window_copy_move_pane_cursor(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let mut ctx: screen_write_ctx = zeroed();

        screen_write_start_pane(&raw mut ctx, wp, null_mut());
        screen_write_cursormove(
            &raw mut ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(&raw mut (*data).screen))
                as i32,
            (*data).cy as i32,
            0,
        );
        screen_write_stop(&raw mut ctx);
    }
}

pub unsafe fn window_copy_update_cursor(wme: *mut window_mode_entry, cx: u32, cy: u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

        let old = (*data).set_cursor(gd, window_copy_vi(wme), cx, cy);
        let steps = window_copy_cursor_redraw(
            window_copy_line_number_width(wme),
            (*data).selection_active(),
            window_copy_cursor_line_active(wme),
            old,
            ((*data).cx, (*data).cy),
            screen_size_x(&raw mut (*data).screen),
        );
        for step in steps.into_iter().flatten() {
            match step {
                CursorRedraw::Screen => window_copy_redraw_screen(wme),
                CursorRedraw::Line(y) => window_copy_redraw_lines(wme, y, 1),
                CursorRedraw::CursorOnly => window_copy_move_pane_cursor(wme),
            }
        }
    }
}

pub unsafe fn window_copy_start_selection(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        (*data).start_selection(&*screen_grid((*data).backing));

        window_copy_set_selection(wme, 1, 0);
    }
}

pub unsafe fn window_copy_update_selection(
    wme: *mut window_mode_entry,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        if !(*data).selection_active() {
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        (*data).mouse_in_selection(
            &*screen_grid((*data).backing),
            window_copy_line_number_width(wme),
            x,
            y,
        )
    }
}

pub unsafe fn window_copy_set_selection(
    wme: *mut window_mode_entry,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let s: *mut screen = &raw mut (*data).screen;
        let oo: *mut options = (*(*wp).window).options_ptr();
        let mut gc: grid_cell = zeroed();

        let gd = &*screen_grid((*data).backing);
        (*data).synchronize_cursor(gd, window_copy_vi(wme), no_reset != 0);

        // Adjust the selection.
        let (startrelpos, mut sx, sy) = (*data).adjust_selection(gd, (*data).selx, (*data).sely);

        // Adjust the end of selection.
        let (endrelpos, mut endsx, endsy) =
            (*data).adjust_selection(gd, (*data).endselx, (*data).endsely);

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

/// The text that a copy takes: the text of the selection, or the search match at the cursor if
/// there is no selection. It is none if there is no text. Behave according to mode-keys. If it is
/// emacs, copy like emacs, keeping the top-left-most character, and dropping the bottom-right-most,
/// regardless of copy direction. If it is vi, also keep bottom-right-most character.
unsafe fn window_copy_selection_bytes(wme: *mut window_mode_entry) -> Option<Vec<u8>> {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);

        if !(*data).selection_active() {
            return (*data).match_at_cursor(&*screen_grid((*data).backing));
        }

        let keys = modekey::try_from(
            options_get_number_((*(*wp).window).options_ptr(), "mode-keys") as i32,
        );
        (*data).selection_text(
            &*screen_grid((*data).backing),
            keys == Ok(modekey::MODEKEY_EMACS),
        )
    }
}

/// The text that a copy takes (the selection, or the search match at the cursor if there is none),
/// none if there is no text.
///
/// # Safety
/// `wme` is a live copy mode entry.
pub unsafe fn window_copy_get_selection(wme: *mut window_mode_entry) -> Option<Vec<u8>> {
    // SAFETY: as the caller says.
    unsafe { window_copy_selection_bytes(wme) }.filter(|t| !t.is_empty())
}

/// Copy text to the clipboard of the terminal (if `set_clip` and the option set-clipboard allow it)
/// and to a new automatic paste buffer (if `set_paste`); the name of the buffer starts with the
/// prefix, or with "buffer" if there is none.
///
/// # Safety
/// `wme` is a live copy mode entry.
pub unsafe fn window_copy_copy_buffer(
    wme: *mut window_mode_entry,
    prefix: Option<&[u8]>,
    buf: &[u8],
    set_paste: bool,
    set_clip: bool,
) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane is valid.
    // Nothing here removes the mode.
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
            screen_write_setselection(
                &raw mut ctx,
                c!(""),
                buf.as_ptr().cast_mut(),
                buf.len() as u32,
            );
            screen_write_stop(&raw mut ctx);
            (*wp).flags |= redraw;
            events_fire_pane("pane-set-clipboard", pane_id_of(wp));
        }

        if set_paste {
            paste_add_bytes(prefix.unwrap_or(b"buffer"), buf);
        }
    }
}

/// The handler of the job of a pipe: the job has no input but the selection, and nothing reads its
/// output.
struct CopyPipeJob;

impl JobHandler for CopyPipeJob {}

/// Write the selection to the input of a command (the option copy-command if there is no command,
/// or it is empty), and give the selection (none if there is no text).
///
/// # Safety
/// `wme` is a live copy mode entry.
pub unsafe fn window_copy_pipe_run(
    wme: *mut window_mode_entry,
    s: Option<SessionId>,
    cmd: Option<&[u8]>,
) -> Option<Vec<u8>> {
    // SAFETY: as the caller says.
    let buf = unsafe { window_copy_get_selection(wme) };
    // SAFETY: the global options are read in the thread of the server, and their value is a C
    // string that nothing changes here.
    let cmd = cmd
        .filter(|cmd| !cmd.is_empty())
        .or_else(|| unsafe { cstr_bytes(options_get_string_(GLOBAL_OPTIONS, "copy-command")) })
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
            job_write_id(job, buf.as_deref().unwrap_or_default());
        }
    }
    buf
}

/// Write the selection to the input of a command.
///
/// # Safety
/// `wme` is a live copy mode entry.
pub unsafe fn window_copy_pipe(
    wme: *mut window_mode_entry,
    s: Option<SessionId>,
    cmd: Option<&[u8]>,
) {
    // SAFETY: as the caller says.
    unsafe { window_copy_pipe_run(wme, s, cmd) };
}

/// Write the selection to the input of a command, and copy it as `window_copy_copy_buffer` does.
///
/// # Safety
/// `wme` is a live copy mode entry.
pub unsafe fn window_copy_copy_pipe(
    wme: *mut window_mode_entry,
    s: Option<SessionId>,
    prefix: Option<&[u8]>,
    cmd: Option<&[u8]>,
    set_paste: bool,
    set_clip: bool,
) {
    // SAFETY: as the caller says.
    unsafe {
        if let Some(buf) = window_copy_pipe_run(wme, s, cmd) {
            window_copy_copy_buffer(wme, prefix, &buf, set_paste, set_clip);
        }
    }
}

/// Copy the selection as `window_copy_copy_buffer` does.
///
/// # Safety
/// `wme` is a live copy mode entry.
pub unsafe fn window_copy_copy_selection(
    wme: *mut window_mode_entry,
    prefix: Option<&[u8]>,
    set_paste: bool,
    set_clip: bool,
) {
    // SAFETY: as the caller says.
    unsafe {
        if let Some(buf) = window_copy_get_selection(wme) {
            window_copy_copy_buffer(wme, prefix, &buf, set_paste, set_clip);
        }
    }
}

pub unsafe fn window_copy_append_selection(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let mut ctx: screen_write_ctx = zeroed();
        let Some(mut buf) = window_copy_get_selection(wme) else {
            return;
        };

        if options_get_number_(GLOBAL_OPTIONS, "set-clipboard") != 0 {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
            screen_write_setselection(
                &raw mut ctx,
                c!(""),
                buf.as_ptr().cast_mut(),
                buf.len() as u32,
            );
            screen_write_stop(&raw mut ctx);
            events_fire_pane("pane-set-clipboard", pane_id_of(wp));
        }

        // The buffer may be replaced by paste_set_bytes below, so the name is a copy. The text of
        // the newest automatic buffer goes before the selection.
        let bufname = paste_top_name();
        if let Some(old) = bufname
            .as_deref()
            .and_then(|name| paste_data_by_name(name.as_bytes()))
        {
            buf.splice(0..0, old);
        }
        // An error leaves the buffers as they are.
        let _ = paste_set_bytes(&buf, bufname.as_deref().map(str::as_bytes));
    }
}

/// The text of a charset cell: the string that the terminal draws for the character (none if the
/// character has none or its string is too long).
fn window_copy_acs_text(ch: u8) -> Option<&'static [u8]> {
    // SAFETY: with no tty `tty_acs_get` reads nothing of a terminal: it looks the character up in
    // the static table, and the result is a NUL-terminated string of the table (or null).
    let s = unsafe { tty_acs_get(null_mut(), ch) };
    if s.is_null() {
        return None;
    }
    // SAFETY: `s` is not null, so it is a NUL-terminated string of the static table.
    let s = unsafe { CStr::from_ptr(s.cast()) }.to_bytes();
    (s.len() <= UTF8_SIZE).then_some(s)
}

/// Append the text of the cells from `sx` up to `ex` (not included) of a line of the grid to `buf`,
/// and a new line if the line was not wrapped.
fn window_copy_copy_line(gd: &grid, buf: &mut Vec<u8>, sy: u32, mut sx: u32, mut ex: u32) {
    if sx > ex {
        return;
    }

    // Work out if the line was wrapped at the screen edge and all of it is on screen.
    let Some(gl) = grid_peek_line(gd, sy) else {
        return;
    };
    let wrapped = gl.flags.intersects(grid_line_flag::WRAPPED) && gl.cellsize as u32 <= gd.sx;

    // If the line was wrapped, don't strip spaces (use the full length).
    let xx = if wrapped {
        gl.cellsize as u32
    } else {
        grid_line_length(gd, sy)
    };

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

pub unsafe fn window_copy_clear_selection(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        if let Some(px) =
            (*data).clear_selection(&*screen_grid((*data).backing), window_copy_vi(wme))
        {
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its data and the
    // screens of its data are valid.
    unsafe {
        let data = window_copy_data(wme);

        grid_in_set(&*screen_grid((*data).backing), px, py, set) != 0
    }
}

pub unsafe fn window_copy_find_length(wme: *mut window_mode_entry, py: u32) -> u32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        grid_line_length(&*screen_grid((*data).backing), py)
    }
}

/// Is the option mode-keys of the window of the mode vi? (The cursor cannot move into the extra
/// cell after the text with vi.)
unsafe fn window_copy_vi(wme: *mut window_mode_entry) -> bool {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let oo = (*(*(*wme).wp).window).options_ptr();
        modekey::try_from(options_get_number_(oo, "mode-keys") as i32) == Ok(modekey::MODEKEY_VI)
    }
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
pub unsafe fn window_copy_cursor_limit(
    wme: *mut window_mode_entry,
    py: u32,
    allow_onemore: bool,
) -> u32 {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its data and the
    // screens of its data are valid.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);
        window_copy_line_limit(gd, py, allow_onemore || !window_copy_vi(wme))
    }
}

/// Where a move would take the cursor, a position of the backing grid. The cursor does not move.
unsafe fn window_copy_cursor_peek(wme: *mut window_mode_entry, mv: CursorMove) -> (u32, u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let gd = &*screen_grid((*data).backing);

        (*data)
            .cursor_target(gd, window_copy_vi(wme), mv)
            .unwrap_or(((*data).cx, (*data).cursor_line(gd)))
    }
}

/// Move the cursor, and scroll the view if the cursor leaves the screen (`no_reset` is for the
/// selection of a word with the mouse).
unsafe fn window_copy_cursor_move(wme: *mut window_mode_entry, mv: CursorMove, no_reset: i32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        let back_s: *mut screen = (*data).backing;
        let hsize = screen_hsize(back_s);
        let oldy = (*data).cy;

        let Some((px, py)) = (*data).cursor_target(&*screen_grid(back_s), window_copy_vi(wme), mv)
        else {
            return;
        };
        if mv.goes_down() {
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
        } else {
            window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
        }
    }
}

pub unsafe fn window_copy_other_end(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        if !(*data).other_end(&*screen_grid((*data).backing), window_copy_vi(wme)) {
            return;
        }

        window_copy_update_selection(wme, 1, 1);
        window_copy_redraw_screen(wme);
    }
}

pub unsafe fn window_copy_cursor_up(wme: *mut window_mode_entry, scroll_only: i32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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

pub unsafe fn window_copy_cursor_prompt(
    wme: *mut window_mode_entry,
    direction: i32,
    start_output: bool,
) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        if !(*data).cursor_prompt(&*screen_grid((*data).backing), direction, start_output) {
            return;
        }

        window_copy_update_selection(wme, 1, 0);
        window_copy_redraw_screen(wme);
    }
}

/// Draw the screen again after the view scrolled `ny` lines (`up`: to the newer lines): the lines
/// of the screen move, and only the lines that changed are written. A style for the line of the
/// cursor, and line numbers that are not absolute, change the lines that did not move: all of them
/// are drawn again then.
unsafe fn window_copy_scrolled_redraw(wme: *mut window_mode_entry, up: bool, ny: u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);
        let s: *mut screen = &raw mut (*data).screen;
        let mut ctx: screen_write_ctx = zeroed();

        if window_copy_cursor_line_active(wme) {
            window_copy_redraw_screen(wme);
            return;
        }
        let numbers = window_copy_line_numbers_active(wme);
        if numbers {
            if window_copy_line_number_mode(wme)
                != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE
            {
                window_copy_redraw_screen(wme);
                return;
            }
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        } else if window_pane_scrollbar_overlay_visible(wp) {
            screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        } else {
            screen_write_start_pane(&raw mut ctx, wp, null_mut());
        }
        screen_write_cursormove(&raw mut ctx, 0, 0, 0);
        if up {
            screen_write_deleteline(&raw mut ctx, ny, 8);
        } else {
            screen_write_insertline(&raw mut ctx, ny, 8);
        }
        for line in window_copy_scrolled_lines(up, screen_size_y(s), ny, (*s).sel.is_some()) {
            window_copy_write_line(wme, &raw mut ctx, line);
        }
        screen_write_cursormove(
            &raw mut ctx,
            window_copy_cursor_offset(wme, (*data).cx, screen_size_x(s)) as i32,
            (*data).cy as i32,
            0,
        );
        screen_write_stop(&raw mut ctx);
        if numbers {
            (*wp).flags |= window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR;
        } else {
            window_pane_scrollbar_redraw(wp);
        }
    }
}

pub unsafe fn window_copy_scroll_up(wme: *mut window_mode_entry, ny: u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);

        let ny = (*data).scroll_view_up(ny);
        if ny == 0 {
            return;
        }
        window_pane_scrollbar_show(wp, true);

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection_view(wme, 0, 0);
        window_copy_scrolled_redraw(wme, true, ny);
    }
}

pub unsafe fn window_copy_scroll_down(wme: *mut window_mode_entry, ny: u32) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let wp: *mut window_pane = (*wme).wp;
        let data = window_copy_data(wme);

        let ny = (*data).scroll_view_down(screen_hsize((*data).backing), ny);
        if ny == 0 {
            return;
        }
        window_pane_scrollbar_show(wp, true);

        if (*data).searchmark.is_some() && (*data).timeout == 0 {
            window_copy_search_marks(wme, null_mut(), (*data).searchregex, 1);
        }
        window_copy_update_selection_view(wme, 0, 0);
        window_copy_scrolled_redraw(wme, false, ny);
    }
}

pub unsafe fn window_copy_rectangle_set(wme: *mut window_mode_entry, rectflag: bool) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

        if let Some(px) = (*data).set_rectangle(
            &*screen_grid((*data).backing),
            window_copy_vi(wme),
            rectflag,
        ) {
            window_copy_update_cursor(wme, px, (*data).cy);
        }

        window_copy_update_selection(wme, 1, 0);
        window_copy_redraw_screen(wme);
    }
}

/// The pane of a mouse event and the entry of the mode that it shows, or none if the event has no
/// pane, or the pane has no mode. The first mode of the pane is the copy mode or the view mode:
/// only their key tables start the functions that call this.
fn window_copy_mouse_mode(m: &mouse_event) -> Option<(PaneId, NonNull<window_mode_entry>)> {
    let (_, wl) = mouse_window(m)?;
    let wp = mouse_pane_in(wl?, m)??;
    with_state(|st| st.panes.find(wp))?;
    if window_pane_mode_id(wp) == WINDOW_PANE_NO_MODE {
        return None;
    }
    let wme = window_mode_entry_find(window_pane_mode_first_id(wp)?)?;
    Some((wp, wme))
}

/// Move the cursor to the place of the mouse.
fn window_copy_move_mouse(m: &mouse_event) {
    let Some((wp, wme)) = window_copy_mouse_mode(m) else {
        return;
    };
    let Some((x, y)) = mouse_at(wp, m, false) else {
        return;
    };
    let wme = wme.as_ptr();

    // SAFETY: the entry is the first mode of a pane that is alive, so it and its data are valid.
    // The calls change the data and the screen of the mode only.
    unsafe {
        let data = window_copy_data(wme);
        let x = window_copy_cursor_unoffset(wme, x, screen_size_x(&raw mut (*data).screen));
        window_copy_update_cursor(wme, x, y);
    }
}

/// Start a drag of the mouse in the mode of the pane of the event (the place of the last event is
/// where the drag begins), and make the client call the drag functions of copy mode.
pub fn window_copy_start_drag(c: Option<ClientId>, m: &mouse_event) {
    let Some(c) = c else {
        return;
    };
    let Some((wp, wme)) = window_copy_mouse_mode(m) else {
        return;
    };
    let Some((mut x, mut y)) = mouse_at(wp, m, true) else {
        return;
    };
    let wme = wme.as_ptr();

    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.tty.mouse_drag_update = Some(window_copy_drag_update_tty);
            c.tty.mouse_drag_release = Some(window_copy_drag_release_tty);
        })
    });

    // SAFETY: the entry is the first mode of a pane that is alive, so it and its data are valid.
    // The calls change the data and the screen of the mode only, and none of them removes the mode.
    unsafe {
        let data = window_copy_data(wme);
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
                    (x, y) = window_copy_cursor_peek(
                        wme,
                        CursorMove::PreviousWordStart((*data).separators_bytes()),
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
    }
    window_copy_drag_update(Some(c), m);
}

/// The function that the tty calls while the mouse drags in copy mode (adapter for the callbacks
/// of the tty, which take pointers).
///
/// # Safety
/// `c` is null or a valid client, and `m` is a valid mouse event.
unsafe fn window_copy_drag_update_tty(c: *mut client, m: *mut mouse_event) {
    if c.is_null() {
        return;
    }
    // SAFETY: as the caller says. The event is copied: the functions below keep no reference to it.
    let (c, m) = unsafe { (client_id_of(c), *m) };
    window_copy_drag_update(Some(c), &m);
}

/// The function that the tty calls when the mouse drag ends in copy mode (adapter for the
/// callbacks of the tty, which take pointers).
///
/// # Safety
/// `c` is null or a valid client, and `m` is a valid mouse event.
unsafe fn window_copy_drag_release_tty(c: *mut client, m: *mut mouse_event) {
    if c.is_null() {
        return;
    }
    // SAFETY: as the caller says. The event is copied: the functions below keep no reference to it.
    let (c, m) = unsafe { (client_id_of(c), *m) };
    window_copy_drag_release(Some(c), &m);
}

/// The mouse moves while it drags: move the cursor and the end of the selection to it, and scroll
/// if it is at the top or at the bottom of the pane.
fn window_copy_drag_update(c: Option<ClientId>, m: &mouse_event) {
    let tv: libc::timeval = libc::timeval {
        tv_sec: 0,
        tv_usec: WINDOW_COPY_DRAG_REPEAT_TIME,
    };

    if c.is_none() {
        return;
    }
    let Some((wp, wme)) = window_copy_mouse_mode(m) else {
        return;
    };
    let wme = wme.as_ptr();

    // SAFETY: the entry is the first mode of a pane that is alive, so it and its data are valid.
    // The calls change the data and the screen of the mode only, and none of them removes the mode.
    unsafe {
        let data = window_copy_data(wme);
        (*data).dragtimer.del();

        let Some((mut x, y)) = mouse_at(wp, m, false) else {
            return;
        };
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

/// The drag of the mouse ends: stop the drag of the selection and the scroll at the border.
fn window_copy_drag_release(c: Option<ClientId>, m: &mouse_event) {
    if c.is_none() {
        return;
    }
    let Some((_, wme)) = window_copy_mouse_mode(m) else {
        return;
    };
    let wme = wme.as_ptr();

    // SAFETY: the entry is the first mode of a pane that is alive, so it and its data are valid.
    let line_numbers = unsafe { window_copy_line_numbers_active(wme) };
    if line_numbers {
        window_copy_drag_update(c, m);
    }
    // SAFETY: the drag update does not remove the mode, so the entry and its data are valid.
    unsafe {
        let data = window_copy_data(wme);
        (*data).cursordrag = cursordrag::CURSORDRAG_NONE;
        (*data).dragtimer.del();
    }
}

pub unsafe fn window_copy_jump_to_mark(wme: *mut window_mode_entry) {
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
    unsafe {
        let data = window_copy_data(wme);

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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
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
    // SAFETY: the caller gives a valid entry of a copy mode or a view mode, so its pane, its data
    // and the screens of its data are valid. Nothing here removes the mode.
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
    fn a_text_is_lower_case_if_it_has_no_upper_case_letter() {
        assert!(window_copy_is_lowercase(b"abc 12 \xc3\x84"));
        assert!(window_copy_is_lowercase(b""));
        assert!(!window_copy_is_lowercase(b"abC"));
    }

    /// The data of a mode with the screen of a grid (the cursor is at the top left).
    fn copy_data(gd: &grid) -> window_copy_mode_data {
        // SAFETY: all zero bytes are a valid screen (as in screen_.rs), and its grid is set before
        // it is read. (`screen_new` reads the global options, which a test has not.)
        let mut s: screen = unsafe { zeroed() };
        s.grid = Some(grid_create(gd.sx, gd.sy, 0));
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
        assert!(d.cursor_prompt(&gd, 1, false));
        assert_eq!((d.cx, d.cy, d.oy), (0, 1, 0));
        // Down again: there is no other prompt.
        assert!(!d.cursor_prompt(&gd, 1, false));
        assert!(d.cursor_prompt(&gd, 1, true));
        assert_eq!((d.cx, d.cy), (0, 3));
        assert!(d.cursor_prompt(&gd, 0, false));
        assert_eq!((d.cx, d.cy), (0, 1));
        assert!(!d.cursor_prompt(&gd, 0, false));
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
        assert_eq!(d.mouse_in_selection(&gd, 0, 1, 0), (false, false, false));
        select(&mut d, 2, 0, 5, 0);
        d.cx = 5;
        // On the start, on the end, nearer the start, nearer the end, and outside.
        assert_eq!(d.mouse_in_selection(&gd, 0, 2, 0), (true, true, false));
        assert_eq!(d.mouse_in_selection(&gd, 0, 5, 0), (true, false, true));
        assert_eq!(d.mouse_in_selection(&gd, 0, 3, 0), (true, true, false));
        assert_eq!(d.mouse_in_selection(&gd, 0, 4, 0), (true, false, true));
        assert_eq!(d.mouse_in_selection(&gd, 0, 8, 0), (false, false, false));
        assert_eq!(d.mouse_in_selection(&gd, 0, 3, 2), (false, false, false));
        // The line numbers move the columns: the start is at 3 + 2 on the screen.
        assert_eq!(d.mouse_in_selection(&gd, 3, 5, 0), (true, true, false));
    }

    #[test]
    fn the_columns_of_the_text_and_of_the_screen_follow_the_line_numbers() {
        // With no line numbers: the same column.
        assert_eq!(window_copy_offset(0, 7, 10), 7);
        assert_eq!(window_copy_unoffset(0, 7, 10), 7);
        // The line numbers are 4 wide, the text has 6 columns.
        assert_eq!(window_copy_offset(4, 0, 10), 4);
        assert_eq!(window_copy_offset(4, 5, 10), 9);
        assert_eq!(window_copy_offset(4, 6, 10), 9);
        assert_eq!(window_copy_unoffset(4, 3, 10), 0);
        assert_eq!(window_copy_unoffset(4, 6, 10), 2);
        assert_eq!(window_copy_unoffset(4, 20, 10), 5);
        // A screen that is not wider than the numbers has one column of text.
        assert_eq!(window_copy_offset(4, 0, 4), 4);
        assert_eq!(window_copy_offset(4, 3, 4), 3);
        assert_eq!(window_copy_unoffset(4, 9, 4), 0);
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
        d.search_place_cursor(&gd, true, false, false);
        assert_eq!((d.cx, d.cy), (3, 0));
        d.search_place_cursor(&gd, true, true, false);
        assert_eq!((d.cx, d.cy), (5, 0));
        // Up: the start of the mark.
        d.cx = 4;
        d.search_place_cursor(&gd, false, true, false);
        assert_eq!((d.cx, d.cy), (3, 0));
        d.cx = 1;
        d.search_place_cursor(&gd, false, false, false);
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
        assert_eq!(screen_write_valid_text(b"xy"), "xy");
        // A byte above 0x7f that begins no character, or that does not end one, is not there.
        assert_eq!(screen_write_valid_text(b"x\x80y"), "xy");
        assert_eq!(screen_write_valid_text(b"x\xffy"), "xy");
        // A character that the end cuts ends the text (as in tmux 3.8).
        assert_eq!(screen_write_valid_text(b"x\xe9y"), "x");
        // The text is a C string.
        assert_eq!(screen_write_valid_text(b"ab\0cd"), "ab");
        assert_eq!(screen_write_valid_text(b"a\tb"), "a\tb");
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
        assert_eq!(window_copy_content_sx(0, 80), 80);
        assert_eq!(window_copy_content_sx(4, 80), 76);
        assert_eq!(window_copy_content_sx(80, 80), 1);
        assert_eq!(window_copy_content_sx(90, 80), 1);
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
    fn the_lines_to_draw_again_for_a_selection_include_the_line_under_a_word() {
        let (c, w) = (selflag::SEL_CHAR, selflag::SEL_WORD);
        assert_eq!(window_copy_redraw_selection_lines(2, 5, c, 24, 0), (2, 4));
        assert_eq!(window_copy_redraw_selection_lines(5, 2, c, 24, 0), (2, 4));
        assert_eq!(window_copy_redraw_selection_lines(4, 4, c, 24, 0), (4, 1));
        // A selection by words: the line below the cursor too, unless it is the last one.
        assert_eq!(window_copy_redraw_selection_lines(2, 5, w, 24, 0), (2, 5));
        assert_eq!(window_copy_redraw_selection_lines(2, 22, w, 24, 0), (2, 22));
        assert_eq!(window_copy_redraw_selection_lines(2, 23, w, 24, 0), (2, 22));
        assert_eq!(window_copy_redraw_selection_lines(2, 23, w, 24, 3), (2, 23));
    }

    #[test]
    fn what_to_draw_again_after_the_cursor_moves() {
        use CursorRedraw::*;

        let plan = |numbers, selecting, cursor_line, old, new| {
            window_copy_cursor_redraw(numbers, selecting, cursor_line, old, new, 80)
        };
        // With line numbers: the cursor only, if it stays on its line and in the text.
        assert_eq!(
            plan(4, false, false, (2, 3), (5, 3)),
            [Some(CursorOnly), None]
        );
        assert_eq!(plan(4, true, false, (2, 3), (5, 3)), [Some(Screen), None]);
        assert_eq!(plan(4, false, false, (2, 3), (2, 4)), [Some(Screen), None]);
        assert_eq!(plan(4, false, false, (2, 3), (76, 3)), [Some(Screen), None]);
        assert_eq!(plan(4, false, false, (76, 3), (2, 3)), [Some(Screen), None]);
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
        assert_eq!(d.set_cursor(&gd, true, 9, 0), (1, 1));
        assert_eq!((d.cx, d.cy), (2, 0));
        d.set_cursor(&gd, false, 9, 0);
        assert_eq!((d.cx, d.cy), (3, 0));
        // A line that is not on the screen is not cut.
        d.set_cursor(&gd, true, 9, 5);
        assert_eq!((d.cx, d.cy), (9, 5));
        // A rectangle may go past the end of the line.
        d.rectflag = true;
        d.set_cursor(&gd, true, 9, 0);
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
        d.note_column(&gd);
        assert_eq!((d.lastcx, d.lastsx), (3, 6));
        // At the end of the line: the old column stays.
        d.cx = 6;
        d.note_column(&gd);
        assert_eq!((d.lastcx, d.lastsx), (3, 6));
        // On the short line: past its end, or at the column after the end of the line before.
        d.cy = 1;
        d.cx = 5;
        assert!(d.cursor_past_end(&gd));
        d.cx = 1;
        assert!(!d.cursor_past_end(&gd));
        d.cx = 6;
        assert!(d.cursor_past_end(&gd));
        // A rectangle selection lets the cursor stay.
        d.rectflag = true;
        select(&mut d, 0, 0, 1, 1);
        assert!(!d.cursor_past_end(&gd));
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
}
