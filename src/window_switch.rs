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
#![forbid(unsafe_code)]

use std::rc::Rc;

use crate::*;

const WINDOW_SWITCH_DEFAULT_COMMAND: &str = "switch-client -Zt '%%'";

const WINDOW_SWITCH_DEFAULT_FORMAT: &str = concat!(
    "#{?window_format,",
    "#{window_name} ",
    "#{?is_selected,,#[dim]}",
    "#{session_name}:#{window_index}#{window_flags}#[default] ",
    "#{?is_selected,,#[dim]}#{pane_current_command}#[default] ",
    "#{?is_selected,,#[dim]}",
    "#{?#{!=:#{pane_title},#{host_short}},#{pane_title},}",
    "#[default]",
    "#{?pane_program_state, #{?is_selected,,#[dim]}",
    "#{q/e:pane_program_name} #{pane_program_state}",
    "#{?pane_program_kind, (#{q/e:pane_program_kind}),}#[default],}",
    ",",
    "#{session_name} ",
    "#{?is_selected,,#[dim]}",
    "#{session_windows} windows#[default] ",
    "#{?session_attached,attached,",
    "#{?is_selected,,#[dim]}detached#[default]} ",
    "#{?is_selected,,#[dim]}#{window_name}#[default]",
    "}"
);

pub static WINDOW_SWITCH_MODE: window_mode = window_mode {
    name: "switch-mode",
    flags: 0,
    default_format: Some(WINDOW_SWITCH_DEFAULT_FORMAT),

    ops: ModeOps {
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
        with_screen: window_switch_with_screen,
    },
};

#[derive(Copy, Clone, Eq, PartialEq)]
enum window_switch_type {
    WINDOW_SWITCH_TYPE_SESSION,
    WINDOW_SWITCH_TYPE_WINDOW,
    /// A line of the file of -f.
    WINDOW_SWITCH_TYPE_INPUT,
}

/// A row of the list: a session or a window.
struct window_switch_itemdata {
    type_: window_switch_type,
    /// The id of the session, and the index of the window (-1 for a session): looked up again
    /// when the row is chosen, since the session or window can be gone by then.
    session: u32,
    winlink: i32,

    text: Vec<u8>,
    /// The text of the row when it is selected; None if it is the same as `text`.
    selected_text: Option<Vec<u8>>,
    /// The line of the file of an input row.
    value: Vec<u8>,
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
            // A row with no text is left out.
            if item.text.is_empty() {
                continue;
            }
            if !filter.is_empty() {
                let Some(found) = fuzzy_match(filter, &item.text, sx) else {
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

/// What switch mode keeps for a pane (`ModeData::Switch`).
pub struct SwitchMode {
    pane: PaneId,
    /// The screen of the mode. It is in a box, so the pointer that the pane keeps stays valid. It
    /// is none while the mode draws on it (see `window_switch_draw_screen`).
    screen: Option<Box<screen>>,
    /// None: not zoomed by the mode (no -Z), Some(true): the window was zoomed already, Some(false):
    /// the mode zoomed it and unzooms it when it is done.
    zoomed: Option<bool>,

    format: Vec<u8>,
    command: Vec<u8>,

    type_: window_switch_type,
    /// The sort order of the rows (-O and -r).
    sort: sort_criteria,
    /// The lines of the file of -f.
    lines: Vec<Vec<u8>>,
    filter: Vec<u8>,
    prompt: Option<PromptId>,
    prompt_cx: u32,

    list: window_switch_list,
}

impl SwitchMode {
    /// The number of rows for the list: all but the last, which is for the prompt.
    fn visible(&self) -> u32 {
        let sy = self.screen.as_ref().map_or(0, |s| s.grid().sy);
        sy.saturating_sub(1)
    }

    /// The width of the screen.
    fn width(&self) -> u32 {
        self.screen.as_ref().map_or(0, |s| s.grid().sx)
    }
}

/// Run a function on the data of a switch mode. It gets no call if the mode is gone. The scope of
/// the table lasts for the function only: it calls no server code.
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut SwitchMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Switch(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// Run `f` on the screen of a switch mode (the screen that its pane shows). It gets no call if the
/// mode is gone, or if it has no screen (it is out of the mode).
fn window_switch_with_screen(mode: ModeId, f: &mut dyn FnMut(&mut screen)) {
    with_data(mode, |data| {
        if let Some(s) = data.screen.as_deref_mut() {
            f(s);
        }
    });
}

/// The text of a row, and the text that it has as the selected row if that differs: the format
/// sees `is_selected`.
fn window_switch_expand(ft: &mut FormatTree, format: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    ft.add("is_selected", 0);
    let text = until_nul(&ft.expand(format)).to_vec();
    ft.add("is_selected", 1);
    let selected = until_nul(&ft.expand(format)).to_vec();
    let selected = (selected != text).then_some(selected);
    (text, selected)
}

/// A row for a session or window. The text is the format expanded for it: the names in it are
/// text, they are not expanded again. None if the winlink is gone.
fn window_switch_item(
    format: &[u8],
    s: SessionId,
    wl: Option<WinlinkId>,
    order: u32,
) -> Option<window_switch_itemdata> {
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, Some(s), wl, None);
    let (text, selected_text) = window_switch_expand(&mut ft, format);
    drop(ft);

    let (type_, winlink) = match wl {
        None => (window_switch_type::WINDOW_SWITCH_TYPE_SESSION, -1),
        Some(wl) => (
            window_switch_type::WINDOW_SWITCH_TYPE_WINDOW,
            winlink_idx(wl)?,
        ),
    };
    Some(window_switch_itemdata {
        type_,
        session: s.0,
        winlink,
        text,
        selected_text,
        value: Vec::new(),
        columns: None,
        score: 0,
        order,
    })
}

/// The rows of the lines of a file: the format is expanded for the objects of the pane, with the
/// line as `switch_item`.
fn window_switch_input_items(mode: ModeId, format: &[u8]) -> Vec<window_switch_itemdata> {
    let Some((lines, reversed, pane)) = with_data(mode, |data| {
        (data.lines.clone(), data.sort.reversed, data.pane)
    }) else {
        return Vec::new();
    };
    let fs = cmd_find_state::from_pane(pane, cmd_find_flags::empty());
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(
        None,
        fs.and_then(|fs| fs.s),
        fs.and_then(|fs| fs.wl),
        fs.and_then(|fs| fs.wp),
    );
    let count = lines.len() as u32;
    lines
        .into_iter()
        .zip(0..)
        .map(|(value, idx)| {
            ft.add_bytes("switch_item", &value);
            let (text, selected_text) = window_switch_expand(&mut ft, format);
            window_switch_itemdata {
                type_: window_switch_type::WINDOW_SWITCH_TYPE_INPUT,
                session: 0,
                winlink: -1,
                text,
                selected_text,
                value,
                columns: None,
                score: 0,
                order: if reversed { count - idx - 1 } else { idx },
            }
        })
        .collect()
}

/// Give a switch mode of -f the bytes of the file: each line that is not empty is a row.
pub fn window_switch_set_input(mode: ModeId, buf: &[u8]) {
    let lines = buf
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .map(<[u8]>::to_vec)
        .collect();
    if with_data(mode, |data| data.lines = lines).is_none() {
        return;
    }
    window_switch_build(mode);
    with_data(mode, |data| {
        let visible = data.visible();
        data.list.set_current(0, visible);
    });
    window_switch_redraw(mode);
}

/// Make the rows again and filter them.
fn window_switch_build(mode: ModeId) {
    let Some((type_, format, sort_crit)) =
        with_data(mode, |data| (data.type_, data.format.clone(), data.sort))
    else {
        return;
    };

    let rows: Vec<(SessionId, Option<WinlinkId>)> = match type_ {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION => sort_get_session_ids(&sort_crit)
            .into_iter()
            .map(|s| (s, None))
            .collect(),
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => sort_get_winlink_ids(&sort_crit)
            .into_iter()
            .filter_map(|wl| {
                let s = with_state(|st| st.winlinks.with(wl, |x| x.session_id)).flatten()?;
                Some((s, Some(wl)))
            })
            .collect(),
        window_switch_type::WINDOW_SWITCH_TYPE_INPUT => Vec::new(),
    };

    let item_list = if type_ == window_switch_type::WINDOW_SWITCH_TYPE_INPUT {
        window_switch_input_items(mode, &format)
    } else {
        rows.into_iter()
            .zip(0..)
            .filter_map(|((s, wl), order)| window_switch_item(&format, s, wl, order))
            .collect()
    };
    with_data(mode, |data| {
        data.list.item_list = item_list;
        let sx = data.width();
        data.list.filter(&data.filter, sx);
    });
}

/// A row of the list as the drawing needs it: a copy, so that the drawing holds no scope of the
/// table.
struct window_switch_row {
    text: Vec<u8>,
    /// The columns of the text that the filter matched.
    columns: Option<Vec<u32>>,
    selected: bool,
}

/// Draw a row on the line `i`: in the style of the selection if there is one, with the characters
/// that the filter matched in the style `mgc`.
fn window_switch_draw_row(
    w: &mut ScreenWriter,
    item: &window_switch_row,
    i: u32,
    selection: Option<&grid_cell>,
    mgc: &grid_cell,
) {
    let sx = w.screen().grid().sx;

    w.cursormove(0, i as i32);
    match selection {
        None => w.draw_format(&GRID_DEFAULT_CELL, sx, &item.text, 0),
        Some(sgc) => {
            w.clearendofline(sgc.bg as u32);
            w.draw_format(sgc, sx, &item.text, 0);
        }
    }

    // Mark the characters that the filter matched.
    for &j in item.columns.iter().flatten().filter(|&&j| j < sx) {
        let mut gc = grid_get_cell(w.screen().grid(), j, i);
        gc.attr = mgc.attr;
        gc.fg = mgc.fg;
        gc.bg = mgc.bg;
        w.cursormove(j as i32, i as i32);
        w.cell(&gc);
    }
}

/// Draw the mode. The screen leaves the data while it is drawn on, and the rows, the prompt and
/// the styles are copies, so no scope of the table is open while the format and the prompt code
/// run.
fn window_switch_draw_screen(mode: ModeId) {
    let Some((pane, mut s, rows, prompt, mut cx)) = with_data(mode, |data| {
        let s = data.screen.take()?;
        let visible = s.grid().sy.saturating_sub(1);
        let rows: Vec<window_switch_row> = (0..visible)
            .map_while(|i| {
                let idx = data.list.offset.saturating_add(i);
                let item = data.list.get(idx)?;
                let selected = idx == data.list.current;
                let mut text = &item.text;
                let mut columns = item.columns.clone();
                // The selected row can have another text, with the matches at other places.
                if selected && let Some(other) = &item.selected_text {
                    text = other;
                    if columns.is_some() {
                        columns =
                            fuzzy_match(&data.filter, text, s.grid().sx).map(|found| found.columns);
                    }
                }
                Some(window_switch_row {
                    text: text.clone(),
                    columns,
                    selected,
                })
            })
            .collect();
        Some((data.pane, s, rows, data.prompt, data.prompt_cx))
    })
    .flatten() else {
        return;
    };

    let (sx, sy) = (s.grid().sx, s.grid().sy);
    if sy > 1 && prompt.is_some() {
        s.mode |= mode_flag::MODE_CURSOR;
    }
    let styles = (sy > 1).then(|| {
        let owner = StyleOwner::Pane(pane);
        (
            tree_style_cell_of(owner, "switch-mode-match-style", None),
            tree_style_cell_of(owner, "mode-style", None),
        )
    });
    {
        let mut w = ScreenWriter::start(&mut s);
        w.clearscreen(8);

        if let Some((mgc, sgc)) = &styles {
            for (i, row) in (0..).zip(&rows) {
                window_switch_draw_row(&mut w, row, i, row.selected.then_some(sgc), mgc);
            }

            if let Some(prompt) = prompt {
                w.prompt(prompt, &mut cx, 0, sx, sy - 1);
                w.cursormove(cx as i32, (sy - 1) as i32);
            }
        }
    }

    // The mode can be gone: nothing is drawn after the data is.
    let mut back = Some(s);
    with_data(mode, |data| {
        data.screen = back.take();
        data.prompt_cx = cx;
    });
    if let Some(mut s) = back {
        screen_free(&mut s);
    }
}

/// The type of the list (windows with -w), the format of a row and the command for the chosen row.
fn window_switch_arguments(args: Option<&args>) -> (window_switch_type, Vec<u8>, Vec<u8>) {
    let type_ = if args.is_some_and(|args| args.has(b'f')) {
        window_switch_type::WINDOW_SWITCH_TYPE_INPUT
    } else if args.is_some_and(|args| args.has(b'w')) {
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW
    } else {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION
    };
    let default = if type_ == window_switch_type::WINDOW_SWITCH_TYPE_INPUT {
        "#{switch_item}"
    } else {
        WINDOW_SWITCH_DEFAULT_FORMAT
    };
    let format = mode_tree_flag_or_default(args, b'F', default);
    let command = args
        .filter(|args| args.count() != 0)
        .and_then(|args| args.string(0))
        .map_or_else(
            || WINDOW_SWITCH_DEFAULT_COMMAND.as_bytes().to_vec(),
            |command| command.to_bytes().to_vec(),
        );
    (type_, format, command)
}

/// Zoom the window of the pane if it is not zoomed. Returns if it was zoomed before.
pub(crate) fn window_switch_zoom(pane: PaneId) -> bool {
    let Some(w) = with_state(|st| st.panes.with_any(pane, |wp| wp.window_id)).flatten() else {
        return false;
    };
    let zoomed = with_state(|st| {
        st.windows
            .with_any(w, |w| w.flags.intersects(window_flag::ZOOMED))
    }) == Some(true);
    if !zoomed && window_zoom_id(pane) == 0 {
        server_redraw_window_id(w);
    }
    zoomed
}

fn window_switch_init(
    mode: ModeId,
    _item: Option<CmdqItemId>,
    fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> bool {
    let Some(pane) = with_state(|st| st.modes.with_any(mode, |wme| wme.pane)) else {
        return false;
    };
    let Some((sx, sy)) = with_state(|st| {
        st.panes.with_any(pane, |wp| {
            let grid = wp.base.grid();
            (grid.sx, grid.sy)
        })
    }) else {
        return false;
    };
    let (type_, format, command) = window_switch_arguments(args);
    let mut sort = args.map_or(
        sort_criteria {
            order: SORT_NAME,
            reversed: false,
            order_seq: None,
        },
        sort_criteria_of_args,
    );
    if sort.order == SORT_END {
        sort.order = SORT_NAME;
    }

    // The screen is needed before the zoom, which resizes the pane and so the mode.
    let data = SwitchMode {
        pane,
        screen: Some(Box::new(screen_new(sx, sy, 0))),
        zoomed: None,
        format,
        command,
        type_,
        sort,
        lines: Vec::new(),
        filter: Vec::new(),
        prompt: None,
        prompt_cx: 0,
        list: window_switch_list::default(),
    };
    let kept = with_state(|st| {
        st.modes
            .with_mut_any(mode, |wme| wme.mode_data = ModeData::Switch(Box::new(data)))
    });
    if kept.is_none() {
        return false;
    }

    let mut pd = prompt_create_data::new();
    prompt_set_options_id(&mut pd, fs.as_ref().and_then(|fs| fs.s));
    pd.fs = fs;
    pd.prompt = b"(search) ".to_vec();
    pd.input = Vec::new();
    pd.type_ = prompt_type::PROMPT_TYPE_SEARCH;
    pd.flags = prompt_flags::PROMPT_INCREMENTAL
        | prompt_flags::PROMPT_NOFORMAT
        | prompt_flags::PROMPT_ISMODE
        | prompt_flags::PROMPT_EDITARROWS;
    pd.handler = Some(Rc::new(SwitchPrompt { mode }));
    let prompt = prompt_create(&pd);
    with_data(mode, |data| data.prompt = Some(prompt));
    prompt_update(prompt, b"(search) ", b"");

    if args.is_some_and(|args| args.has(b'Z')) {
        let zoomed = window_switch_zoom(pane);
        with_data(mode, |data| data.zoomed = Some(zoomed));
    }

    window_switch_build(mode);
    prompt_incremental_start(prompt, None);
    window_switch_draw_screen(mode);

    true
}

fn window_switch_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Switch(mut data)) = data else {
        return;
    };

    if data.zoomed == Some(false)
        && let Some(w) = with_state(|st| st.panes.with_any(data.pane, |wp| wp.window_id)).flatten()
    {
        server_unzoom_window_id(w);
    }

    if let Some(prompt) = data.prompt.take() {
        prompt_free(prompt);
    }
    if let Some(screen) = &mut data.screen {
        screen_free(screen);
    }
}

fn window_switch_resize(mode: ModeId, sx: u32, sy: u32) {
    with_data(mode, |data| {
        if let Some(s) = &mut data.screen {
            screen_resize(s, sx, sy, false);
        }
    });
    window_switch_build(mode);
    with_data(mode, |data| {
        let visible = data.visible();
        let current = data.list.current;
        data.list.set_current(current, visible);
    });
    window_switch_draw_screen(mode);
}

/// Run the command for the selected row. False if there is none, or if its session or window is
/// gone.
fn window_switch_run_command(mode: ModeId, c: Option<ClientId>) -> bool {
    let Some(((type_, session, winlink), value, command, pane)) = with_data(mode, |data| {
        data.list.selected().map(|item| {
            (
                (item.type_, item.session, item.winlink),
                item.value.clone(),
                data.command.clone(),
                data.pane,
            )
        })
    })
    .flatten() else {
        return false;
    };

    if type_ == window_switch_type::WINDOW_SWITCH_TYPE_INPUT {
        let fs = cmd_find_state::from_pane(pane, cmd_find_flags::empty());
        mode_tree_run_command_item(c, fs.as_ref(), &command, &value, &value);
        return true;
    }

    let s = SessionId(session);
    // A session that is gone (or closed) has no row to run.
    if with_state(|st| st.sessions.with(s, |_| ())).is_none() {
        return false;
    }
    let (target, fs) = match type_ {
        window_switch_type::WINDOW_SWITCH_TYPE_SESSION => (
            format!("${session}:"),
            cmd_find_state::from_session(s, cmd_find_flags::empty()),
        ),
        window_switch_type::WINDOW_SWITCH_TYPE_WINDOW => {
            let Some(wl) = session_winlink_at(s, winlink) else {
                return false;
            };
            (
                format!("${session}:{winlink}."),
                cmd_find_state::from_winlink(wl, cmd_find_flags::empty()),
            )
        }
        // Run above.
        window_switch_type::WINDOW_SWITCH_TYPE_INPUT => return false,
    };

    mode_tree_run_command_bytes(c, Some(&fs), &command, Some(target.as_bytes()));
    true
}

/// The prompt of the search: the text that is typed is the filter of the list.
struct SwitchPrompt {
    mode: ModeId,
}

impl PromptHandler for SwitchPrompt {
    /// The text of the search prompt changed: the filter is the text after the prefix of the
    /// incremental prompt.
    fn input(
        &self,
        _client: Option<ClientId>,
        text: Option<&[u8]>,
        key: prompt_key_result,
    ) -> prompt_result {
        if key != prompt_key_result::PROMPT_KEY_HANDLED {
            return prompt_result::PROMPT_CONTINUE;
        }

        let filter = text
            .map(until_nul)
            .and_then(|text| text.get(1..))
            .unwrap_or_default()
            .to_vec();
        if with_data(self.mode, |data| data.filter = filter).is_none() {
            return prompt_result::PROMPT_CLOSE;
        }
        window_switch_build(self.mode);
        with_data(self.mode, |data| {
            data.list.current = 0;
            data.list.offset = 0;
        });

        prompt_result::PROMPT_CONTINUE
    }
}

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
fn window_switch_redraw(mode: ModeId) {
    window_switch_draw_screen(mode);
    if let Some(pane) = with_data(mode, |data| data.pane) {
        mode_tree_redraw_pane(pane);
    }
}

/// A mouse key: a click on the prompt, the wheel or a row.
fn window_switch_mouse(mode: ModeId, c: Option<ClientId>, key: key_code, m: Option<&mouse_event>) {
    let Some(m) = m else {
        return;
    };
    let Some((pane, prompt, sx, sy, visible)) = with_data(mode, |data| {
        (
            data.pane,
            data.prompt,
            data.width(),
            data.screen.as_ref().map_or(0, |s| s.grid().sy),
            data.visible(),
        )
    }) else {
        return;
    };
    let Some((x, y)) = mouse_at(pane, m, false) else {
        return;
    };

    if let Some(prompt) = prompt
        && window_switch_is_prompt_click(y, sy, m.b)
    {
        let mut redraw = false;
        let result = prompt_mouse(prompt, x, 0, sx, &mut redraw);
        if redraw || result == prompt_key_result::PROMPT_KEY_HANDLED {
            window_switch_redraw(mode);
        }
        return;
    }

    let redraw = if key == KEYC_MOUSEDOWN1_PANE || key == KEYC_DOUBLECLICK1_PANE {
        window_switch_click(mode, c, key, y)
    } else {
        with_data(mode, |data| data.list.wheel(key, visible)).unwrap_or(false)
    };
    if redraw {
        window_switch_redraw(mode);
    }
}

/// A click or double click on the screen row `y`: select the row, and a double click also runs
/// the command. True if the mode has to be drawn again.
fn window_switch_click(mode: ModeId, c: Option<ClientId>, key: key_code, y: u32) -> bool {
    let Some(pane) = with_data(mode, |data| {
        let visible = data.visible();
        let row = data.list.row_at(y, visible)?;
        data.list.set_current(row, visible);
        Some(data.pane)
    })
    .flatten() else {
        return false;
    };
    if key != KEYC_DOUBLECLICK1_PANE {
        return true;
    }
    if window_switch_run_command(mode, c) {
        window_pane_reset_mode_id(pane);
    }
    false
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

fn window_switch_key(
    mode: ModeId,
    c: Option<ClientId>,
    _s: Option<SessionId>,
    _wl: Option<WinlinkId>,
    key: key_code,
    m: Option<&mouse_event>,
) {
    let Some((pane, prompt)) = with_data(mode, |data| (data.pane, data.prompt)) else {
        return;
    };

    if KEYC_IS_MOUSE(key) {
        window_switch_mouse(mode, c, key, m);
        return;
    }

    let key = window_switch_alias(key);
    if key == '\r' as key_code {
        if window_switch_run_command(mode, c) {
            window_pane_reset_mode_id(pane);
        }
        return;
    }
    if window_switch_closes(key) {
        window_pane_reset_mode_id(pane);
        return;
    }

    if let Some(prompt) = prompt {
        let mut redraw = false;
        let result = prompt_key(prompt, c, key, &mut redraw);
        if redraw {
            window_switch_redraw(mode);
        }
        if result == prompt_key_result::PROMPT_KEY_HANDLED
            || result == prompt_key_result::PROMPT_KEY_NOT_HANDLED
        {
            return;
        }
    }

    with_data(mode, |data| {
        let visible = data.visible();
        data.list.key(key, visible);
    });
    window_switch_redraw(mode);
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
                    text: text.as_bytes().to_vec(),
                    selected_text: None,
                    value: Vec::new(),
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
            .map(|item| std::str::from_utf8(&item.text).unwrap())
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
