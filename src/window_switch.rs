// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::*;

const WINDOW_SWITCH_DEFAULT_COMMAND: &str = "switch-client -Zt '%%'";

const WINDOW_SWITCH_DEFAULT_FORMAT: &str = concat!(
    "#{?window_format,",
    "#{window_name} ",
    "#[dim]#{session_name}:#{window_index}#{window_flags}#[default] ",
    "#[dim]#{pane_current_command}#[default] ",
    "#[dim]#{?#{!=:#{pane_title},#{host_short}},#{pane_title},}#[default]",
    ",",
    "#{session_name} ",
    "#[dim]#{session_windows} windows#[default] ",
    "#{?session_attached,attached,#[dim]detached#[default]} ",
    "#[dim]#{window_name}#[default]",
    "}"
);

pub static WINDOW_SWITCH_MODE: window_mode = window_mode {
    name: "switch-mode",
    flags: 0,
    default_format: Some(WINDOW_SWITCH_DEFAULT_FORMAT),

    ops: ModeOps::Raw(RawModeOps {
        init: window_switch_init,
        free: window_switch_free,
        resize: window_switch_resize,
        update: None,
        style_changed: None,
        key: Some(window_switch_key),
        key_table: None,
        command: None,
        formats: None,
        get_screen: None,
    }),
};

#[derive(Copy, Clone, Eq, PartialEq)]
enum window_switch_type {
    WINDOW_SWITCH_TYPE_SESSION,
    WINDOW_SWITCH_TYPE_WINDOW,
}

/// A row of the list: a session or a window.
struct window_switch_itemdata {
    type_: window_switch_type,
    /// The id of the session, and the index of the window (-1 for a session): looked up again
    /// when the row is chosen, since the session or window can be gone by then.
    session: u32,
    winlink: i32,

    text: String,
    /// The columns of the text that the filter matched; None with no filter.
    columns: Option<Vec<u32>>,

    score: u32,
    order: u32,
}

/// The rows of the list, the filter and the selection. No pointers to the server: the rows are
/// built by `window_switch_build`.
#[derive(Default)]
struct window_switch_list {
    item_list: Vec<window_switch_itemdata>,
    /// The rows that match, best first, as indexes into `item_list`.
    matches: Vec<usize>,
    current: u32,
    offset: u32,
}

impl window_switch_list {
    /// Keep the rows that match the filter in the region of `sx` columns, best score first and
    /// rows with the same score in the order they were added.
    fn filter(&mut self, filter: &[u8], sx: u32) {
        for item in &mut self.item_list {
            item.columns = None;
            item.score = 0;
        }

        let mut matches = Vec::new();
        for (idx, item) in self.item_list.iter_mut().enumerate() {
            if !filter.is_empty() {
                let Some(found) = fuzzy_match(filter, item.text.as_bytes(), sx) else {
                    continue;
                };
                item.columns = Some(found.columns);
                item.score = found.score;
            }
            matches.push(idx);
        }
        matches.sort_by_key(|&idx| {
            (
                std::cmp::Reverse(self.item_list[idx].score),
                self.item_list[idx].order,
            )
        });
        self.matches = matches;
    }

    fn size(&self) -> u32 {
        u32::try_from(self.matches.len()).unwrap_or(u32::MAX)
    }

    /// The row at the position in the list of matches.
    fn get(&self, idx: u32) -> Option<&window_switch_itemdata> {
        self.matches
            .get(usize::try_from(idx).ok()?)
            .and_then(|&item| self.item_list.get(item))
    }

    /// The selected row.
    fn selected(&self) -> Option<&window_switch_itemdata> {
        self.get(self.current)
    }

    /// Select a row (the last one if there are fewer) and scroll so that it is in the `visible`
    /// rows.
    fn set_current(&mut self, current: u32, visible: u32) {
        let size = self.size();
        if size == 0 {
            self.current = 0;
            self.offset = 0;
            return;
        }

        self.current = current.min(size - 1);
        if self.current < self.offset {
            self.offset = self.current;
        } else if visible != 0
            && u64::from(self.current) >= u64::from(self.offset) + u64::from(visible)
        {
            self.offset = self.current - visible + 1;
        }
    }

    /// Select the row before, wrapping to the last.
    fn up(&mut self, visible: u32) {
        match self.size() {
            0 => (),
            _ if self.current == 0 => self.set_current(self.size() - 1, visible),
            _ => self.set_current(self.current - 1, visible),
        }
    }

    /// Select the row after, wrapping to the first.
    fn down(&mut self, visible: u32) {
        match self.size() {
            0 => (),
            size if self.current == size - 1 => self.set_current(0, visible),
            _ => self.set_current(self.current + 1, visible),
        }
    }

    fn page_up(&mut self, visible: u32) {
        self.set_current(self.current.saturating_sub(visible), visible);
    }

    fn page_down(&mut self, visible: u32) {
        self.set_current(self.current.saturating_add(visible), visible);
    }

    fn end(&mut self, visible: u32) {
        if let Some(last) = self.size().checked_sub(1) {
            self.set_current(last, visible);
        }
    }

    /// Move the selection for a key of movement (nothing for another key). The prompt has Home
    /// and End for the text, so they come here only from a prompt that does not take them.
    fn key(&mut self, key: key_code, visible: u32) {
        match key {
            k if k == keyc::KEYC_UP as key_code => self.up(visible),
            k if k == keyc::KEYC_DOWN as key_code => self.down(visible),
            k if k == keyc::KEYC_PPAGE as key_code => self.page_up(visible),
            k if k == keyc::KEYC_NPAGE as key_code => self.page_down(visible),
            k if k == keyc::KEYC_HOME as key_code => self.set_current(0, visible),
            k if k == keyc::KEYC_END as key_code => self.end(visible),
            _ => (),
        }
    }

    /// Move the selection by one row for the wheel. False if the key is not a wheel key.
    fn wheel(&mut self, key: key_code, visible: u32) -> bool {
        let size = self.size();
        match key {
            KEYC_WHEELUP_PANE => {
                if size != 0 && self.current != 0 {
                    self.set_current(self.current - 1, visible);
                }
            }
            KEYC_WHEELDOWN_PANE => {
                if size != 0 && self.current != size - 1 {
                    self.set_current(self.current.saturating_add(1), visible);
                }
            }
            _ => return false,
        }
        true
    }

    /// The row of the list that is on the screen row `y`, if there is one in the `visible` rows.
    fn row_at(&self, y: u32, visible: u32) -> Option<u32> {
        let row = self.offset.saturating_add(y);
        (y < visible && row < self.size()).then_some(row)
    }
}

pub struct window_switch_modedata {
    screen: screen,
    /// None: not zoomed by the mode (no -Z), Some(true): the window was zoomed already, Some(false):
    /// the mode zoomed it and unzooms it when it is done.
    zoomed: Option<bool>,

    format: CString,
    command: CString,

    type_: window_switch_type,
    filter: Vec<u8>,
    prompt: Option<PromptId>,
    prompt_cx: u32,

    list: window_switch_list,
}

/// The number of rows for the list: all but the last, which is for the prompt.
unsafe fn window_switch_visible(data: *mut window_switch_modedata) -> u32 {
    unsafe {
        let sy = screen_size_y(&raw const (*data).screen);
        sy.saturating_sub(1)
    }
}

/// A row for a session or window. The text is the format expanded for it: the names in it are
/// text, they are not expanded again.
unsafe fn window_switch_item(
    data: *mut window_switch_modedata,
    s: *mut session,
    wl: *mut winlink,
    order: u32,
) -> window_switch_itemdata {
    unsafe {
        let ft = format_create_defaults(null_mut(), null_mut(), s, wl, null_mut());
        let expanded = format_expand(ft, (*data).format.as_ptr().cast());
        let text = cstr_to_str(expanded).into_owned();
        free_(expanded);
        format_free(ft);

        let (type_, winlink) = if wl.is_null() {
            (window_switch_type::WINDOW_SWITCH_TYPE_SESSION, -1)
        } else {
            (window_switch_type::WINDOW_SWITCH_TYPE_WINDOW, (*wl).idx)
        };
        window_switch_itemdata {
            type_,
            session: (*s).id,
            winlink,
            text,
            columns: None,
            score: 0,
            order,
        }
    }
}

/// Make the rows again and filter them.
unsafe fn window_switch_build(data: *mut window_switch_modedata) {
    unsafe {
        let sort_crit = sort_criteria {
            order: SORT_NAME,
            reversed: false,
            order_seq: None,
        };
        let mut rows = Vec::new();

        match (*data).type_ {
            window_switch_type::WINDOW_SWITCH_TYPE_SESSION => {
                for s in sort_get_sessions(&sort_crit) {
                    rows.push((s, null_mut()));
                }
            }
            window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
                for wl in sort_get_winlinks(&sort_crit) {
                    rows.push(((*wl).session, wl));
                }
            }
        }

        let item_list = rows
            .into_iter()
            .zip(0..)
            .map(|((s, wl), order)| window_switch_item(data, s, wl, order))
            .collect();
        (*data).list.item_list = item_list;
        let sx = screen_size_x(&raw const (*data).screen);
        (*data).list.filter(&(*data).filter, sx);
    }
}

/// Draw a row on the line `i`: in the style of the selection if there is one, with the characters
/// that the filter matched in the style `mgc`.
unsafe fn window_switch_draw_row(
    ctx: *mut screen_write_ctx,
    item: &window_switch_itemdata,
    i: u32,
    selection: Option<&grid_cell>,
    mgc: &grid_cell,
) {
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);

        screen_write_cursormove(ctx, 0, i as i32, 0);
        match selection {
            None => format_draw(
                ctx,
                &raw const GRID_DEFAULT_CELL,
                sx,
                item.text.as_bytes(),
                null_mut(),
                0,
            ),
            Some(sgc) => {
                screen_write_clearendofline(ctx, sgc.bg as u32);
                format_draw(ctx, sgc, sx, item.text.as_bytes(), null_mut(), 0);
            }
        }

        // Mark the characters that the filter matched.
        for &j in item.columns.iter().flatten().filter(|&&j| j < sx) {
            let mut gc = grid_get_cell(&*screen_grid(s), j, i);
            gc.attr = mgc.attr;
            gc.fg = mgc.fg;
            gc.bg = mgc.bg;
            screen_write_cursormove(ctx, j as i32, i as i32, 0);
            screen_write_cell(ctx, &raw const gc);
        }
    }
}

unsafe fn window_switch_draw_screen(wme: NonNull<window_mode_entry>) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_switch_modedata;
        let oo = (*wp).options_ptr();
        let s = &raw mut (*data).screen;
        let (sx, sy) = (screen_size_x(s), screen_size_y(s));
        let mut ctx: screen_write_ctx = zeroed();

        screen_write_start(&raw mut ctx, s);
        screen_write_clearscreen(&raw mut ctx, 8);

        if sy <= 1 {
            screen_write_stop(&raw mut ctx);
            return;
        }

        let mut mgc: grid_cell = zeroed();
        let mut sgc: grid_cell = zeroed();
        style_apply(&raw mut mgc, oo, c!("switch-mode-match-style"), null_mut());
        style_apply(&raw mut sgc, oo, c!("mode-style"), null_mut());

        for i in 0..window_switch_visible(data) {
            let idx = (*data).list.offset.saturating_add(i);
            let Some(item) = (*data).list.get(idx) else {
                break;
            };
            let selected = idx == (*data).list.current;
            window_switch_draw_row(&raw mut ctx, item, i, selected.then_some(&sgc), &mgc);
        }

        if let Some(prompt) = (*data).prompt {
            let mut pdd = prompt_draw_data {
                ctx: &raw mut ctx,
                cursor_x: &raw mut (*data).prompt_cx,
                area_x: 0,
                area_width: sx,
                prompt_line: sy - 1,
            };
            (*s).mode |= mode_flag::MODE_CURSOR;
            prompt_draw_id(prompt, &mut pdd);
            screen_write_cursormove(&raw mut ctx, (*data).prompt_cx as i32, (sy - 1) as i32, 0);
        }
        screen_write_stop(&raw mut ctx);
    }
}

/// The type of the list (windows with -w), the format of a row and the command for the chosen row.
unsafe fn window_switch_arguments(args: *mut args) -> (window_switch_type, CString, CString) {
    unsafe {
        let has = |flag| !args.is_null() && args_has(args, flag);

        let type_ = if has('w') {
            window_switch_type::WINDOW_SWITCH_TYPE_WINDOW
        } else {
            window_switch_type::WINDOW_SWITCH_TYPE_SESSION
        };
        let format = if has('F') {
            CString::from(CStr::from_ptr(args_get_(args, 'F').cast()))
        } else {
            CString::new(WINDOW_SWITCH_DEFAULT_FORMAT).unwrap_or_default()
        };
        let command = if args.is_null() || args_count(args) == 0 {
            CString::new(WINDOW_SWITCH_DEFAULT_COMMAND).unwrap_or_default()
        } else {
            CString::from(CStr::from_ptr(args_string(args, 0).cast()))
        };
        (type_, format, command)
    }
}

/// Zoom the window of the pane if it is not zoomed. Returns if it was zoomed before.
pub(crate) unsafe fn window_switch_zoom(wp: *mut window_pane) -> bool {
    unsafe {
        let zoomed = (*(*wp).window).flags.intersects(window_flag::ZOOMED);
        if !zoomed && window_zoom(wp) == 0 {
            server_redraw_window((*wp).window);
        }
        zoomed
    }
}

unsafe fn window_switch_init(
    wme: NonNull<window_mode_entry>,
    _item: *mut cmdq_item,
    fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let (type_, format, command) = window_switch_arguments(args);

        let data = Box::leak(Box::new(window_switch_modedata {
            screen: zeroed(),
            zoomed: None,
            format,
            command,
            type_,
            filter: Vec::new(),
            prompt: None,
            prompt_cx: 0,
            list: window_switch_list::default(),
        })) as *mut window_switch_modedata;
        (*wme.as_ptr()).data = data.cast();

        let mut pd = prompt_create_data::new();
        prompt_set_options(
            &mut pd,
            if fs.is_null() {
                null_mut()
            } else {
                (*fs).s_ptr()
            },
        );
        pd.fs = (!fs.is_null()).then(|| *fs);
        pd.prompt = b"(search) ".to_vec();
        pd.input = Vec::new();
        pd.type_ = prompt_type::PROMPT_TYPE_SEARCH;
        pd.flags = prompt_flags::PROMPT_INCREMENTAL
            | prompt_flags::PROMPT_NOFORMAT
            | prompt_flags::PROMPT_ISMODE
            | prompt_flags::PROMPT_EDITARROWS;
        pd.handler = Some(RawPromptHandler::wrap(
            window_switch_prompt_callback,
            window_switch_prompt_free,
            data,
        ));
        let prompt = prompt_create(&pd);
        (*data).prompt = Some(prompt);
        prompt_update(prompt, b"(search) ", b"");

        // The screen is needed before the zoom, which resizes the pane and so the mode.
        let s = &raw mut (*data).screen;
        screen_init(
            s,
            screen_size_x(&raw const (*wp).base),
            screen_size_y(&raw const (*wp).base),
            0,
        );

        if !args.is_null() && args_has(args, 'Z') {
            (*data).zoomed = Some(window_switch_zoom(wp));
        }

        window_switch_build(data);
        prompt_incremental_start(prompt, None);
        window_switch_draw_screen(wme);

        s
    }
}

unsafe fn window_switch_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_switch_modedata;

        if (*data).zoomed == Some(false) {
            server_unzoom_window((*(*wme.as_ptr()).wp).window);
        }

        if let Some(prompt) = (*data).prompt.take() {
            prompt_free(prompt);
        }
        screen_free(&mut (*data).screen);

        // SAFETY: the data was made by Box::leak in window_switch_init and is freed once.
        drop(Box::from_raw(data));
    }
}

unsafe fn window_switch_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_switch_modedata;

        screen_resize(&mut (*data).screen, sx, sy, false);
        window_switch_build(data);
        let visible = window_switch_visible(data);
        let current = (*data).list.current;
        (*data).list.set_current(current, visible);
        window_switch_draw_screen(wme);
    }
}

/// Run the command for the selected row. False if there is none, or if its session or window is
/// gone.
unsafe fn window_switch_run_command(data: *mut window_switch_modedata, c: *mut client) -> bool {
    unsafe {
        let Some(item) = (*data).list.selected() else {
            return false;
        };

        let mut fs = cmd_find_state::default();
        cmd_find_clear_state(&raw mut fs, cmd_find_flags::empty());
        let target = match item.type_ {
            window_switch_type::WINDOW_SWITCH_TYPE_SESSION => {
                let Some(s) = session_find_by_id(item.session) else {
                    return false;
                };
                cmd_find_from_session(&raw mut fs, s.as_ptr(), cmd_find_flags::empty());
                format!("={}:", (*s.as_ptr()).name)
            }
            window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
                let Some(s) = session_find_by_id(item.session) else {
                    return false;
                };
                let wl = winlink_find_by_index(&raw mut (*s.as_ptr()).windows, item.winlink);
                if wl.is_null() {
                    return false;
                }
                cmd_find_from_winlink(&raw mut fs, wl, cmd_find_flags::empty());
                format!("={}:{}.", (*s.as_ptr()).name, (*wl).idx)
            }
        };

        mode_tree_run_command(
            c,
            &raw mut fs,
            (*data).command.as_ptr().cast(),
            Some(&target),
        );
        true
    }
}

/// The text of the search prompt changed: the filter is the text after the prefix of the
/// incremental prompt.
unsafe fn window_switch_prompt_callback(
    _c: *mut client,
    data: NonNull<window_switch_modedata>,
    s: *const u8,
    key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let data = data.as_ptr();

        if key != prompt_key_result::PROMPT_KEY_HANDLED {
            return prompt_result::PROMPT_CONTINUE;
        }

        let filter = if s.is_null() {
            &[][..]
        } else {
            CStr::from_ptr(s.cast())
                .to_bytes()
                .get(1..)
                .unwrap_or_default()
        };
        (*data).filter = filter.to_vec();
        window_switch_build(data);
        (*data).list.current = 0;
        (*data).list.offset = 0;

        prompt_result::PROMPT_CONTINUE
    }
}

/// The prompt is freed by the mode, there is nothing to free for it.
unsafe fn window_switch_prompt_free(_data: NonNull<window_switch_modedata>) {}

/// Is a mouse event at row `y` a click of the first button on the prompt (the last row of a
/// screen of `sy` rows)? `b` is the button state of the event.
fn window_switch_is_prompt_click(y: u32, sy: u32, b: u32) -> bool {
    sy != 0
        && y == sy - 1
        && MOUSE_BUTTONS(b) == MOUSE_BUTTON_1
        && !MOUSE_DRAG(b)
        && !MOUSE_RELEASE(b)
}

/// Draw the mode again.
unsafe fn window_switch_redraw(wme: NonNull<window_mode_entry>) {
    unsafe {
        window_switch_draw_screen(wme);
        (*(*wme.as_ptr()).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

/// A mouse key: a click on the prompt, the wheel or a row.
unsafe fn window_switch_mouse(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_switch_modedata;
        let (mut x, mut y) = (0, 0);

        if m.is_null() || cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0) != 0 {
            return;
        }
        let s = &raw const (*data).screen;
        let visible = window_switch_visible(data);

        if let Some(prompt) = (*data).prompt
            && window_switch_is_prompt_click(y, screen_size_y(s), (*m).b)
        {
            let mut redraw = false;
            let result = prompt_mouse(prompt, x, 0, screen_size_x(s), &mut redraw);
            if redraw || result == prompt_key_result::PROMPT_KEY_HANDLED {
                window_switch_redraw(wme);
            }
            return;
        }

        let redraw = if key == KEYC_MOUSEDOWN1_PANE || key == KEYC_DOUBLECLICK1_PANE {
            window_switch_click(wme, c, key, y)
        } else {
            (*data).list.wheel(key, visible)
        };
        if redraw {
            window_switch_redraw(wme);
        }
    }
}

/// A click or double click on the screen row `y`: select the row, and a double click also runs
/// the command. True if the mode has to be drawn again.
unsafe fn window_switch_click(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    key: key_code,
    y: u32,
) -> bool {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_switch_modedata;
        let visible = window_switch_visible(data);

        let Some(row) = (*data).list.row_at(y, visible) else {
            return false;
        };
        (*data).list.set_current(row, visible);
        if key != KEYC_DOUBLECLICK1_PANE {
            return true;
        }
        if window_switch_run_command(data, c) {
            window_pane_reset_mode(wp);
        }
        false
    }
}

/// The keys of the movement for the list with the keys of the same use in other modes (C-p, C-k
/// and C-n, C-j) taken as Up and Down.
fn window_switch_alias(key: key_code) -> key_code {
    const CTRL: key_code = KEYC_CTRL;

    match key {
        k if k == 'p' as key_code | CTRL || k == 'k' as key_code | CTRL => {
            keyc::KEYC_UP as key_code
        }
        k if k == 'n' as key_code | CTRL || k == 'j' as key_code | CTRL => {
            keyc::KEYC_DOWN as key_code
        }
        k => k,
    }
}

/// Does the key close the mode (Escape, C-[, C-c, C-g)?
fn window_switch_closes(key: key_code) -> bool {
    key == '\x1b' as key_code
        || key == '[' as key_code | KEYC_CTRL
        || key == 'c' as key_code | KEYC_CTRL
        || key == 'g' as key_code | KEYC_CTRL
}

unsafe fn window_switch_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_switch_modedata;

        if KEYC_IS_MOUSE(key) {
            window_switch_mouse(wme, c, key, m);
            return;
        }

        let key = window_switch_alias(key);
        if key == '\r' as key_code {
            if window_switch_run_command(data, c) {
                window_pane_reset_mode(wp);
            }
            return;
        }
        if window_switch_closes(key) {
            window_pane_reset_mode(wp);
            return;
        }

        if let Some(prompt) = (*data).prompt {
            let mut redraw = false;
            let result = prompt_key(prompt, prompt_client(c), key, &mut redraw);
            if redraw {
                window_switch_redraw(wme);
            }
            if result == prompt_key_result::PROMPT_KEY_HANDLED
                || result == prompt_key_result::PROMPT_KEY_NOT_HANDLED
            {
                return;
            }
        }

        let visible = window_switch_visible(data);
        (*data).list.key(key, visible);
        window_switch_redraw(wme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(texts: &[&str]) -> window_switch_list {
        window_switch_list {
            item_list: texts
                .iter()
                .zip(0..)
                .map(|(text, order)| window_switch_itemdata {
                    type_: window_switch_type::WINDOW_SWITCH_TYPE_WINDOW,
                    session: 0,
                    winlink: order as i32,
                    text: (*text).to_string(),
                    columns: None,
                    score: 0,
                    order,
                })
                .collect(),
            ..Default::default()
        }
    }

    fn shown(l: &window_switch_list) -> Vec<&str> {
        (0..l.size())
            .filter_map(|i| l.get(i))
            .map(|item| item.text.as_str())
            .collect()
    }

    #[test]
    fn no_filter_keeps_the_rows_in_order_with_nothing_marked() {
        let mut l = list(&["one", "two", "three"]);
        l.filter(b"", 20);
        assert_eq!(shown(&l), ["one", "two", "three"]);
        assert!(l.item_list.iter().all(|item| item.columns.is_none()));
    }

    #[test]
    fn rows_that_do_not_match_go_and_the_best_score_is_first() {
        let mut l = list(&["xbx a", "a", "ab", "b"]);
        l.filter(b"a", 20);
        // Better scores first (a at the start of the text before the one that has a space before
        // it), and the rows with the same score in the order they were added.
        assert_eq!(shown(&l), ["a", "ab", "xbx a"]);
        assert_eq!(l.selected().unwrap().columns, Some(vec![0]));
        l.filter(b"", 20);
        assert_eq!(shown(&l), ["xbx a", "a", "ab", "b"]);
        l.filter(b"zzz", 20);
        assert!(shown(&l).is_empty());
        assert!(l.selected().is_none());
    }

    #[test]
    fn the_filter_is_applied_in_the_width_of_the_region() {
        let mut l = list(&["abcdef"]);
        l.filter(b"f", 3);
        // The match is there but not in the three columns.
        assert_eq!(l.get(0).unwrap().columns, Some(vec![]));
    }

    #[test]
    fn up_and_down_wrap_and_the_list_scrolls() {
        let mut l = list(&["a", "b", "c", "d", "e"]);
        l.filter(b"", 20);

        l.up(2);
        assert_eq!((l.current, l.offset), (4, 3));
        l.down(2);
        assert_eq!((l.current, l.offset), (0, 0));
        l.down(2);
        l.down(2);
        assert_eq!((l.current, l.offset), (2, 1));
        l.up(2);
        l.up(2);
        l.up(2);
        assert_eq!((l.current, l.offset), (4, 3));
    }

    #[test]
    fn pages_and_the_ends_stop_at_the_ends() {
        let mut l = list(&["a", "b", "c", "d", "e"]);
        l.filter(b"", 20);

        l.page_down(2);
        assert_eq!(l.current, 2);
        l.page_down(2);
        l.page_down(2);
        assert_eq!(l.current, 4);
        l.page_up(2);
        assert_eq!(l.current, 2);
        l.page_up(3);
        l.page_up(3);
        assert_eq!(l.current, 0);
        l.end(2);
        assert_eq!((l.current, l.offset), (4, 3));
        l.set_current(0, 2);
        assert_eq!(l.offset, 0);
        // A list with no rows (or no room) is not moved.
        l.page_down(0);
        assert_eq!(l.current, 0);
        let mut l = list(&[]);
        l.filter(b"x", 20);
        l.up(2);
        l.down(2);
        l.page_up(2);
        l.page_down(2);
        l.end(2);
        l.set_current(7, 2);
        assert_eq!((l.current, l.offset, l.size()), (0, 0, 0));
    }

    #[test]
    fn keys_of_movement_move_the_selection_and_other_keys_do_not() {
        let mut l = list(&["a", "b", "c", "d", "e"]);
        l.filter(b"", 20);

        let at = |l: &mut window_switch_list, key: u64| {
            l.key(key, 2);
            l.current
        };
        assert_eq!(at(&mut l, keyc::KEYC_DOWN as key_code), 1);
        assert_eq!(at(&mut l, keyc::KEYC_NPAGE as key_code), 3);
        assert_eq!(at(&mut l, keyc::KEYC_PPAGE as key_code), 1);
        assert_eq!(at(&mut l, keyc::KEYC_UP as key_code), 0);
        assert_eq!(at(&mut l, keyc::KEYC_END as key_code), 4);
        assert_eq!(at(&mut l, 'x' as key_code), 4);
        assert_eq!(at(&mut l, keyc::KEYC_HOME as key_code), 0);
    }

    #[test]
    fn the_wheel_moves_one_row_and_stops_at_the_ends() {
        let mut l = list(&["a", "b", "c"]);
        l.filter(b"", 20);

        assert!(l.wheel(KEYC_WHEELUP_PANE, 2));
        assert_eq!(l.current, 0);
        assert!(l.wheel(KEYC_WHEELDOWN_PANE, 2));
        assert!(l.wheel(KEYC_WHEELDOWN_PANE, 2));
        assert!(l.wheel(KEYC_WHEELDOWN_PANE, 2));
        assert_eq!((l.current, l.offset), (2, 1));
        assert!(l.wheel(KEYC_WHEELUP_PANE, 2));
        assert_eq!(l.current, 1);
        // A key that is not the wheel is not used.
        assert!(!l.wheel(KEYC_MOUSEDOWN1_PANE, 2));
        let mut l = list(&[]);
        assert!(l.wheel(KEYC_WHEELDOWN_PANE, 2));
        assert!(l.wheel(KEYC_WHEELUP_PANE, 2));
        assert_eq!(l.current, 0);
    }

    #[test]
    fn a_row_on_the_screen_is_a_row_of_the_list_if_it_is_shown() {
        let mut l = list(&["a", "b", "c", "d"]);
        l.filter(b"", 20);
        l.set_current(3, 2);
        assert_eq!(l.offset, 2);
        assert_eq!(l.row_at(0, 2), Some(2));
        assert_eq!(l.row_at(1, 2), Some(3));
        // Not a row of the list: the screen has more rows than there are rows left, or the row
        // is the line of the prompt.
        assert_eq!(l.row_at(2, 2), None);
        assert_eq!(l.row_at(1, 1), None);
        assert_eq!(l.row_at(u32::MAX, u32::MAX), None);
        l.offset = u32::MAX;
        assert_eq!(l.row_at(5, 9), None);
    }

    #[test]
    fn keys_are_aliased_and_some_close_the_mode() {
        let ctrl = |c: char| c as key_code | KEYC_CTRL;
        let up = keyc::KEYC_UP as key_code;
        let down = keyc::KEYC_DOWN as key_code;
        assert_eq!(
            [ctrl('p'), ctrl('k'), up].map(window_switch_alias),
            [up, up, up]
        );
        assert_eq!(
            [ctrl('n'), ctrl('j'), down].map(window_switch_alias),
            [down, down, down]
        );
        assert_eq!(window_switch_alias('a' as key_code), 'a' as key_code);
        assert_eq!(window_switch_alias(ctrl('a')), ctrl('a'));

        assert!(
            [0x1b, ctrl('['), ctrl('c'), ctrl('g')]
                .into_iter()
                .all(window_switch_closes)
        );
        assert!(
            ![up, '\r' as key_code, 'q' as key_code, ctrl('q')]
                .into_iter()
                .any(window_switch_closes)
        );
    }

    #[test]
    fn only_a_press_of_the_first_button_on_the_last_row_is_a_click_on_the_prompt() {
        assert!(window_switch_is_prompt_click(4, 5, MOUSE_BUTTON_1));
        assert!(!window_switch_is_prompt_click(3, 5, MOUSE_BUTTON_1));
        assert!(!window_switch_is_prompt_click(5, 5, MOUSE_BUTTON_1));
        assert!(!window_switch_is_prompt_click(0, 0, MOUSE_BUTTON_1));
        assert!(!window_switch_is_prompt_click(4, 5, MOUSE_BUTTON_2));
        assert!(!window_switch_is_prompt_click(
            4,
            5,
            MOUSE_BUTTON_1 | MOUSE_MASK_DRAG
        ));
        // A release is the button 3.
        assert!(!window_switch_is_prompt_click(4, 5, 3));
    }

    #[test]
    fn a_selection_past_the_end_is_the_last_row_and_values_do_not_overflow() {
        let mut l = list(&["a", "b", "c"]);
        l.filter(b"", 20);
        l.set_current(u32::MAX, 2);
        assert_eq!((l.current, l.offset), (2, 1));
        l.page_down(u32::MAX);
        assert_eq!(l.current, 2);
        l.offset = u32::MAX;
        l.set_current(2, u32::MAX);
        assert_eq!(l.current, 2);
    }
}
