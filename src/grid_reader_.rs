// Copyright (c) 2020 Anindya Mukherjee <anindya49@hotmail.com>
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

/// Compare grid cell to UTF-8 data. Return true if equal, false if not.
fn grid_reader_cell_equals_data(gc: &grid_cell, ud: &utf8_data) -> bool {
    if gc.flags.intersects(grid_flag::PADDING) {
        return false;
    }
    if gc.flags.intersects(grid_flag::TAB) && ud.size == 1 && ud.data[0] == b'\t' {
        return true;
    }
    if gc.data.size != ud.size {
        return false;
    }
    // The sizes are equal and each is at most UTF8_SIZE (an invariant of utf8_data).
    gc.data.data[..gc.data.size as usize] == ud.data[..gc.data.size as usize]
}

impl<'a> grid_reader<'a> {
    /// Start a reader at a position of the grid.
    pub fn new(gd: &'a grid, cx: u32, cy: u32) -> Self {
        grid_reader { gd, cx, cy }
    }

    /// The position of the reader.
    pub fn get_cursor(&self) -> (u32, u32) {
        (self.cx, self.cy)
    }

    /// Does the line at `py` of the grid wrap onto the next line?
    fn line_wrapped(&self, py: u32) -> bool {
        grid_peek_line(self.gd, py).is_some_and(|gl| gl.flags.intersects(grid_line_flag::WRAPPED))
    }

    pub fn line_length(&self) -> u32 {
        grid_line_length(self.gd, self.cy)
    }

    pub fn cursor_right(&mut self, wrap: u32, all: i32, onemore: i32) {
        let px = if all != 0 {
            self.gd.sx
        } else if onemore != 0 {
            self.line_length()
        } else {
            grid_line_limit(self.gd, self.cy)
        };

        if wrap != 0 && self.cx >= px && self.cy < self.gd.hsize + self.gd.sy - 1 {
            self.cursor_start_of_line(0);
            self.cursor_down();
        } else if self.cx < px {
            self.cx += 1;
            while self.cx < px {
                let gc = grid_get_cell(self.gd, self.cx, self.cy);
                if !gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
                self.cx += 1;
            }
        }
    }

    pub fn cursor_left(&mut self, wrap: i32) {
        while self.cx > 0 {
            let gc = grid_get_cell(self.gd, self.cx, self.cy);
            if !gc.flags.intersects(grid_flag::PADDING) {
                break;
            }
            self.cx -= 1;
        }
        if self.cx == 0 && self.cy > 0 && (wrap != 0 || self.line_wrapped(self.cy - 1)) {
            self.cursor_up();
            self.cursor_end_of_line(0, 0);
        } else if self.cx > 0 {
            self.cx -= 1;
        }
    }

    pub fn cursor_down(&mut self) {
        if self.cy < self.gd.hsize + self.gd.sy - 1 {
            self.cy += 1;
        }
        while self.cx > 0 {
            let gc = grid_get_cell(self.gd, self.cx, self.cy);
            if !gc.flags.intersects(grid_flag::PADDING) {
                break;
            }
            self.cx -= 1;
        }
    }

    pub fn cursor_up(&mut self) {
        if self.cy > 0 {
            self.cy -= 1;
        }
        while self.cx > 0 {
            let gc = grid_get_cell(self.gd, self.cx, self.cy);
            if !gc.flags.intersects(grid_flag::PADDING) {
                break;
            }
            self.cx -= 1;
        }
    }

    pub fn cursor_start_of_line(&mut self, wrap: i32) {
        if wrap != 0 {
            while self.cy > 0 && self.line_wrapped(self.cy - 1) {
                self.cy -= 1;
            }
        }
        self.cx = 0;
    }

    pub fn cursor_end_of_line(&mut self, wrap: i32, all: i32) {
        if wrap != 0 {
            let yy = self.gd.hsize + self.gd.sy - 1;
            while self.cy < yy && self.line_wrapped(self.cy) {
                self.cy += 1;
            }
        }
        if all != 0 {
            self.cx = self.gd.sx;
        } else {
            self.cx = self.line_length();
        }
    }

    /// Move down while the cursor is after the end `xx` of the line. False if the end `yy` of the
    /// grid stops it.
    pub fn handle_wrap(&mut self, xx: &mut u32, yy: u32) -> bool {
        while self.cx > *xx {
            if self.cy == yy {
                return false;
            }
            self.cursor_start_of_line(0);
            self.cursor_down();

            if self.line_wrapped(self.cy) {
                *xx = self.gd.sx - 1;
            } else {
                *xx = self.line_length();
            }
        }
        true
    }

    pub fn in_set(&self, set: &[u8]) -> bool {
        grid_in_set(self.gd, self.cx, self.cy, set) != 0
    }

    pub fn cursor_next_word(&mut self, separators: &[u8]) {
        // Do not break up wrapped words.
        let mut xx = if self.line_wrapped(self.cy) {
            self.gd.sx - 1
        } else {
            self.line_length()
        };
        let yy = self.gd.hsize + self.gd.sy - 1;

        if !self.handle_wrap(&mut xx, yy) {
            return;
        }
        if !self.in_set(WHITESPACE) {
            if self.in_set(separators) {
                loop {
                    self.cx += 1;

                    if !(self.handle_wrap(&mut xx, yy)
                        && self.in_set(separators)
                        && !self.in_set(WHITESPACE))
                    {
                        break;
                    }
                }
            } else {
                loop {
                    self.cx += 1;
                    if !(self.handle_wrap(&mut xx, yy)
                        && !(self.in_set(separators) || self.in_set(WHITESPACE)))
                    {
                        break;
                    }
                }
            }
        }
        // Skip the whole of a tab, not just one cell.
        while self.handle_wrap(&mut xx, yy) {
            let width = grid_in_set(self.gd, self.cx, self.cy, WHITESPACE);
            if width == 0 {
                break;
            }
            self.cx += width;
        }
    }

    pub fn cursor_next_word_end(&mut self, separators: &[u8]) {
        // Do not break up wrapped words.
        let mut xx = if self.line_wrapped(self.cy) {
            self.gd.sx - 1
        } else {
            self.line_length()
        };
        let yy = self.gd.hsize + self.gd.sy - 1;

        while self.handle_wrap(&mut xx, yy) {
            if self.in_set(WHITESPACE) {
                self.cx += 1;
            } else if self.in_set(separators) {
                loop {
                    self.cx += 1;

                    if !(self.handle_wrap(&mut xx, yy)
                        && self.in_set(separators)
                        && !self.in_set(WHITESPACE))
                    {
                        break;
                    }
                }
                return;
            } else {
                loop {
                    self.cx += 1;

                    if !(self.handle_wrap(&mut xx, yy)
                        && !(self.in_set(WHITESPACE) || self.in_set(separators)))
                    {
                        break;
                    }
                }
                return;
            }
        }
    }

    pub fn cursor_previous_word(&mut self, separators: &[u8], already: i32, stop_at_eol: bool) {
        let mut oldx: i32;
        let word_is_letters;

        if already != 0 || self.in_set(WHITESPACE) {
            loop {
                if self.cx > 0 {
                    self.cx -= 1;
                    if !self.in_set(WHITESPACE) {
                        word_is_letters = !self.in_set(separators);
                        break;
                    }
                } else {
                    if self.cy == 0 {
                        return;
                    }
                    self.cursor_up();
                    self.cursor_end_of_line(0, 0);

                    if stop_at_eol && self.cx > 0 {
                        oldx = self.cx as i32;
                        self.cx -= 1;
                        let at_eol = self.in_set(WHITESPACE);
                        self.cx = oldx as u32;
                        if at_eol {
                            word_is_letters = false;
                            break;
                        }
                    }
                }
            }
        } else {
            word_is_letters = !self.in_set(separators);
        }

        let mut oldx;
        let mut oldy;
        loop {
            oldx = self.cx;
            oldy = self.cy;
            if self.cx == 0 {
                if self.cy == 0 || !self.line_wrapped(self.cy - 1) {
                    break;
                }
                self.cursor_up();
                self.cursor_end_of_line(0, 1);
            }
            if self.cx > 0 {
                self.cx -= 1;
            }

            if self.in_set(WHITESPACE) || word_is_letters == self.in_set(separators) {
                break;
            }
        }
        self.cx = oldx;
        self.cy = oldy;
    }

    /// Jump forward to character.
    pub fn cursor_jump(&mut self, jc: &utf8_data) -> bool {
        let mut px = self.cx;
        let yy = self.gd.hsize + self.gd.sy - 1;

        let mut py = self.cy;
        while py <= yy {
            let xx = grid_line_length(self.gd, py);
            while px < xx {
                let gc = grid_get_cell(self.gd, px, py);
                if grid_reader_cell_equals_data(&gc, jc) {
                    self.cx = px;
                    self.cy = py;
                    return true;
                }
                px += 1;
            }

            if py == yy || !self.line_wrapped(py) {
                return false;
            }
            px = 0;
            py += 1;
        }
        false
    }

    /// Jump back to character.
    pub fn cursor_jump_back(&mut self, jc: &utf8_data) -> bool {
        let mut xx = self.cx + 1;

        let mut py = self.cy + 1;
        let mut px;
        while py > 0 {
            px = xx;
            while px > 0 {
                let gc = grid_get_cell(self.gd, px - 1, py - 1);
                if grid_reader_cell_equals_data(&gc, jc) {
                    self.cx = px - 1;
                    self.cy = py - 1;
                    return true;
                }
                px -= 1;
            }

            if py == 1 || !self.line_wrapped(py - 2) {
                return false;
            }
            xx = grid_line_length(self.gd, py - 2);
            py -= 1;
        }
        false
    }

    pub fn cursor_back_to_indentation(&mut self) {
        let yy = self.gd.hsize + self.gd.sy - 1;
        let oldx = self.cx;
        let oldy = self.cy;
        self.cursor_start_of_line(1);

        for py in self.cy..=yy {
            let xx = grid_line_length(self.gd, py);
            for px in 0..xx {
                let gc = grid_get_cell(self.gd, px, py);
                if (gc.data.size != 1 || gc.data.data[0] != b' ')
                    && !gc.flags.intersects(grid_flag::TAB)
                    && !gc.flags.intersects(grid_flag::PADDING)
                {
                    self.cx = px;
                    self.cy = py;
                    return;
                }
            }
            if !self.line_wrapped(py) {
                break;
            }
        }
        self.cx = oldx;
        self.cy = oldy;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(bytes: &[u8]) -> utf8_data {
        let mut ud = GRID_DEFAULT_CELL.data;
        utf8_set(&mut ud, bytes[0]);
        ud.data[..bytes.len()].copy_from_slice(bytes);
        ud.size = bytes.len() as u8;
        ud
    }

    /// A cell matches the data by its bytes. A padding cell never matches, and a tab cell matches
    /// a tab.
    #[test]
    fn a_cell_equals_data_by_its_bytes() {
        let mut gc = GRID_DEFAULT_CELL;
        gc.data = data(b"ab");
        assert!(grid_reader_cell_equals_data(&gc, &data(b"ab")));
        assert!(!grid_reader_cell_equals_data(&gc, &data(b"ac")));
        assert!(!grid_reader_cell_equals_data(&gc, &data(b"a")));

        let mut tab = GRID_DEFAULT_CELL;
        tab.flags = grid_flag::TAB;
        tab.data = data(b" ");
        assert!(grid_reader_cell_equals_data(&tab, &data(b"\t")));
        assert!(!grid_reader_cell_equals_data(&tab, &data(b"x")));

        gc.flags = grid_flag::PADDING;
        assert!(!grid_reader_cell_equals_data(&gc, &data(b"ab")));
    }

    /// A jump goes on to the next line when the line wraps, and stops when it does not. A jump
    /// back does the same toward the line before.
    #[test]
    fn a_jump_follows_wrapped_lines_only() {
        let mut gd = grid_create(4, 3, 0);
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, b'a');
        grid_set_cell(&mut gd, 0, 0, &gc);
        utf8_set(&mut gc.data, b'z');
        grid_set_cell(&mut gd, 1, 1, &gc);
        let target = data(b"z");
        let first = data(b"a");

        let mut gr = grid_reader::new(&gd, 0, 0);
        assert!(!gr.cursor_jump(&target));
        assert_eq!(gr.get_cursor(), (0, 0));
        let mut gr = grid_reader::new(&gd, 1, 1);
        assert!(!gr.cursor_jump_back(&first));
        assert_eq!(gr.get_cursor(), (1, 1));

        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        let mut gr = grid_reader::new(&gd, 0, 0);
        assert!(gr.cursor_jump(&target));
        assert_eq!(gr.get_cursor(), (1, 1));
        let mut gr = grid_reader::new(&gd, 1, 1);
        assert!(gr.cursor_jump_back(&first));
        assert_eq!(gr.get_cursor(), (0, 0));
        grid_destroy(gd);
    }
}
