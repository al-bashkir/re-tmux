// retmux only, tmux 3.8 has nothing like it.
//
// The agents sidebar: a column on the left of the window area of one client that lists the agents
// of every session (src/agents.rs has the model). The sidebar takes columns of the terminal as
// the status line takes rows: the window area starts after them.
use std::{cmp::min, collections::BTreeSet};

use crate::options_::{OptionsOwner, options_get_user, options_read};
use crate::*;

/// The columns of the sidebar, the border included, when `@agents-width` is not a number above 0.
const DEFAULT_WIDTH: u32 = 30;

/// The agents sidebar of a client. All zero (xcalloc) means hidden.
#[derive(Clone, Copy, Default)]
pub struct AgentSidebar {
    /// The sidebar is open now: the value that the layout reads. `agent_sidebar_apply_all` sets it
    /// from the wish of the user and the mode.
    pub shown: bool,
    /// The selected entry shows. Only a focused sidebar shows a selection.
    pub focused: bool,
    /// The index of the selected entry.
    pub selected: u32,
    /// The user wants the sidebar open: a toggle opened it (or the mode `start` did when the
    /// client started), and no toggle or `q` closed it since.
    pub opened: bool,
}

/// The values of the user option `@agents-sidebar`: when the sidebar opens by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarMode {
    /// Only the user opens and closes it. Also the mode for a value that is not one of the others.
    Manual,
    /// It opens when a client starts. The user can close it.
    Start,
    /// It is always open: toggle-agents and `q` only move the focus.
    Always,
    /// It is open while an agent exists, or when the user opened it.
    Agents,
}

impl SidebarMode {
    fn parse(option: Option<&[u8]>) -> Self {
        match option {
            Some(b"start") => Self::Start,
            Some(b"always") => Self::Always,
            Some(b"agents") => Self::Agents,
            _ => Self::Manual,
        }
    }

    /// The mode of a client: the option of its session, else the global one.
    fn of(c: &client) -> Self {
        let option = ClientOptions::of(c).user("@agents-sidebar");
        Self::parse(option.as_deref())
    }

    /// True if the sidebar must be open, when the user wants it open (`opened`) or not, and when an
    /// agent exists or not.
    fn wanted(self, opened: bool, any_agent: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Agents => any_agent || opened,
            Self::Manual | Self::Start => opened,
        }
    }

    /// True if the user cannot close the sidebar: a toggle and `q` only move the focus.
    fn locked(self, any_agent: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Agents => any_agent,
            Self::Manual | Self::Start => false,
        }
    }
}

/// Open or close the sidebar as the mode says. True if it changed: the window area changes size.
fn apply(sidebar: &mut AgentSidebar, mode: SidebarMode, any_agent: bool) -> bool {
    let want = mode.wanted(sidebar.opened, any_agent);
    if want == sidebar.shown {
        return false;
    }
    sidebar.shown = want;
    if !want {
        sidebar.focused = false;
    }
    true
}

/// The owner of the options that a client reads: its session, or the global session options if it
/// has no session.
fn client_owner(session: Option<SessionId>) -> OptionsOwner {
    session.map_or(OptionsOwner::GlobalSession, OptionsOwner::Session)
}

/// The options of the session of a client, or the global session options if it has no session. It
/// is a handle on the owner of the options: each read looks the owner up, so a session that is gone
/// gives no value, and the handle never outlives what it reads.
#[derive(Clone, Copy)]
pub struct ClientOptions(OptionsOwner);

impl ClientOptions {
    /// The options of a client.
    pub fn of(c: &client) -> Self {
        Self(client_owner(c.session))
    }

    /// The value of the user option `name` (it starts with @), or none if it is not set.
    pub fn user(self, name: &str) -> Option<Vec<u8>> {
        options_read(&[self.0], |sets| options_get_user(sets[0], name)).flatten()
    }

    /// The cell that has the colours of the style option `name`; the style is expanded for the
    /// client.
    pub fn style_cell(self, client: ClientId, name: &str) -> grid_cell {
        style_cell(self.0, client, name)
    }
}

/// The most columns of the sidebar from the value of `@agents-width`: a number above 0, else the
/// default.
fn max_width(option: Option<&[u8]>) -> u32 {
    option
        .and_then(|value| std::str::from_utf8(value).ok()?.parse::<u32>().ok())
        .filter(|&columns| columns != 0)
        .unwrap_or(DEFAULT_WIDTH)
}

/// The columns of a sidebar on a terminal that is `sx` wide, with at most `max` columns: at most
/// a third of the terminal, so the window area is never empty.
fn width(sx: u32, max: u32) -> u32 {
    min(max, sx / 3)
}

/// The columns of the sidebar of a client: the column where the window area starts. 0 when the
/// sidebar is hidden, and for a control client.
pub fn sidebar_width(c: &client) -> u32 {
    if !c.agent_sidebar.shown || c.flags.intersects(client_flag::CONTROL) {
        return 0;
    }
    let option = ClientOptions::of(c).user("@agents-width");
    width(c.tty.sx, max_width(option.as_deref()))
}

/// One agent in the list.
struct Entry {
    session: SessionId,
    window: WindowId,
    pane: PaneId,
    /// The name of the agent.
    name: Vec<u8>,
    state: AgentState,
    session_name: Vec<u8>,
    window_name: Vec<u8>,
    /// Where the agent works, as the last tick saw it.
    place: Option<Place>,
}

/// The agents of the server: each pane once, by session name, window index and pane order.
fn agent_entries() -> Vec<Entry> {
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    // SAFETY: the sessions, the winlinks and the panes are valid while they are found in the
    // tables, and nothing here changes them.
    unsafe {
        for s in all_sessions().map(NonNull::as_ptr) {
            for wl in session_winlinks(s).map(NonNull::as_ptr) {
                let w = (*wl).window_ptr();
                for wp in window_panes(w).map(NonNull::as_ptr) {
                    let Some((name, state, place)) = agent_get(PaneId((*wp).id)) else {
                        continue;
                    };
                    if !seen.insert((*wp).id) {
                        continue;
                    }
                    entries.push(Entry {
                        session: SessionId((*s).id),
                        window: WindowId((*w).id),
                        pane: PaneId((*wp).id),
                        name,
                        state,
                        session_name: (*s).name.as_bytes().to_vec(),
                        window_name: (*w).name.to_bytes().to_vec(),
                        place,
                    });
                }
            }
        }
    }
    entries
}

/// The colours and attributes of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    /// Foreground colour, 8 is the default one.
    pub(crate) fg: i32,
    /// Background colour, 8 is the default one.
    pub(crate) bg: i32,
    /// The bits of a `grid_attr`.
    pub(crate) attr: u16,
}

/// The default colours and no attribute.
const PLAIN: Style = Style {
    fg: 8,
    bg: 8,
    attr: 0,
};

/// The colours and attributes of the mark on the entry of the current pane.
type Mark = Style;

/// The styles of the texts of an entry that the user sets.
struct EntryStyles {
    /// `@agents-session-style`: the session.
    session: Style,
    /// `@agents-window-style`: the window.
    window: Style,
    /// `@agents-branch-style`: the place, the branch or the short path.
    branch: Style,
}

/// The style of the session when `@agents-session-style` is not set.
const DEFAULT_SESSION_STYLE: &str = "bold,fg=themeblue";
/// The style of the window when `@agents-window-style` is not set.
const DEFAULT_WINDOW_STYLE: &str = "fg=themecyan";
/// The style of the place when `@agents-branch-style` is not set.
const DEFAULT_BRANCH_STYLE: &str = "fg=thememagenta";

/// The colours and attributes of the style `text`: plain text when it does not parse (as an option
/// that is a style).
pub(crate) fn parse_style(text: &str) -> Style {
    if text.contains('\0') {
        return PLAIN;
    }
    let mut sy = style::ZERO;
    style_set(&mut sy, &GRID_DEFAULT_CELL);
    // A style that does not parse keeps what was read before the error.
    let _ = style_parse(&mut sy, &GRID_DEFAULT_CELL, text.as_bytes());
    cell_style(&sy.gc)
}

/// The colours and attributes of a cell.
pub(crate) fn cell_style(gc: &grid_cell) -> Style {
    Style {
        fg: gc.fg,
        bg: gc.bg,
        attr: gc.attr.bits(),
    }
}

/// A run of cells with one style.
#[derive(Debug, PartialEq, Eq)]
struct Run {
    text: String,
    /// Foreground colour, 8 is the default one.
    fg: i32,
    /// Background colour, 8 is the default one.
    bg: i32,
    /// The bits of a `grid_attr`, the reverse video of the cursor not included.
    attr: u16,
    reverse: bool,
}

/// The cells of one row of the sidebar, without the border.
type Row = Vec<Run>;

/// The width of a character in cells. A wide character is two, a combining one 0.
fn char_width(ch: char) -> usize {
    if ch.is_ascii() {
        return 1;
    }
    utf8_data_of(ch).map_or(1, |ud| ud.width as usize)
}

/// The `utf8_data` of a character, with its width.
fn utf8_data_of(ch: char) -> Option<utf8_data> {
    let mut buf = [0; 4];
    let bytes = ch.encode_utf8(&mut buf).as_bytes();
    let mut ud = utf8_data::default();
    if utf8_open(&mut ud, bytes[0]) != utf8_state::UTF8_MORE {
        return None;
    }
    let mut state = utf8_state::UTF8_MORE;
    for &b in &bytes[1..] {
        state = utf8_append(&mut ud, b);
    }
    (state == utf8_state::UTF8_DONE).then_some(ud)
}

/// The part of `text` that fits in `max` cells, and its width. Like the cells of a pane, bytes
/// that are not valid UTF-8 and control characters are not shown.
fn fit(text: &[u8], max: usize) -> (String, usize) {
    let mut out = String::new();
    let mut width = 0;
    for chunk in text.utf8_chunks() {
        for ch in chunk.valid().chars().filter(|ch| !ch.is_control()) {
            let w = char_width(ch);
            if width + w > max {
                return (out, width);
            }
            out.push(ch);
            width += w;
        }
    }
    (out, width)
}

/// The cell that shows a cut text.
const ELLIPSIS: char = '…';

/// `text` in `max` cells, and its width: whole when it fits, else its first cells and an ellipsis.
fn ellipsize_end(text: &[u8], max: usize) -> (String, usize) {
    let (all, width) = fit(text, usize::MAX);
    if width <= max {
        return (all, width);
    }
    if max == 0 {
        return (String::new(), 0);
    }
    let (mut cut, width) = fit(text, max - 1);
    cut.push(ELLIPSIS);
    (cut, width + 1)
}

/// `text` in `max` cells, and its width: whole when it fits, else an ellipsis and its last cells.
fn ellipsize_start(text: &[u8], max: usize) -> (String, usize) {
    let (all, width) = fit(text, usize::MAX);
    if width <= max {
        return (all, width);
    }
    if max == 0 {
        return (String::new(), 0);
    }
    let mut tail = Vec::new();
    let mut width = 1;
    for ch in all.chars().rev() {
        let w = char_width(ch);
        if width + w > max {
            break;
        }
        width += w;
        tail.push(ch);
    }
    tail.push(ELLIPSIS);
    (tail.into_iter().rev().collect(), width)
}

/// Where the second text of a pair is cut.
#[derive(Clone, Copy)]
enum Cut {
    End,
    Start,
}

/// The delimiter between the two texts of a row.
const DELIMITER: &str = " · ";
/// The cells of the delimiter.
const DELIMITER_CELLS: usize = 3;

/// The texts `a · b` in `max` cells. The room that is left after the delimiter goes whole to the
/// text that needs less than half of it, else half to each. The first text is cut at its end, the
/// second as `cut` says. With less than 4 cells for the two texts, or without a second text, only
/// the first shows.
fn pair(a: &[u8], b: &[u8], max: usize, cut: Cut) -> (String, Option<String>) {
    let (a_whole, a_width) = fit(a, usize::MAX);
    let (b_whole, b_width) = fit(b, usize::MAX);
    let room = max.saturating_sub(DELIMITER_CELLS);
    if b_width == 0 || room < 4 {
        return (ellipsize_end(a, max).0, None);
    }
    if a_width + b_width <= room {
        return (a_whole, Some(b_whole));
    }
    let half = room / 2;
    let (a_room, b_room) = if a_width <= half {
        (a_width, room - a_width)
    } else if b_width <= room - half {
        (room - b_width, b_width)
    } else {
        (room - half, half)
    };
    let b_text = match cut {
        Cut::End => ellipsize_end(b, b_room).0,
        Cut::Start => ellipsize_start(b, b_room).0,
    };
    (ellipsize_end(a, a_room).0, Some(b_text))
}

/// Builds a row that is `cells` cells wide.
struct RowBuilder {
    runs: Row,
    width: usize,
    cells: usize,
    reverse: bool,
    mark: Option<Mark>,
}

impl RowBuilder {
    fn new(cells: usize, reverse: bool, mark: Option<Mark>) -> Self {
        Self {
            runs: Vec::new(),
            width: 0,
            cells,
            reverse,
            mark,
        }
    }

    /// Add as much of `text` as fits in the row, with the foreground `fg`.
    fn push(&mut self, text: &[u8], fg: i32) {
        self.push_style(text, Style { fg, ..PLAIN });
    }

    /// Like `push`, with a style. On a marked row the background is the one of the mark (the
    /// background of the style does not show), the attributes are those of the style and the mark,
    /// and the text of the default colour has the foreground of the mark, and so has a colour that
    /// is the background of the mark (else a dot would not show).
    fn push_style(&mut self, text: &[u8], style: Style) {
        let (text, width) = fit(text, self.cells - self.width);
        if width != 0 {
            self.width += width;
            let (fg, bg, attr) = match self.mark {
                Some(m) if style.fg == 8 || style.fg == m.bg => (m.fg, m.bg, m.attr | style.attr),
                Some(m) => (style.fg, m.bg, m.attr | style.attr),
                None => (style.fg, style.bg, style.attr),
            };
            self.runs.push(Run {
                text,
                fg,
                bg,
                attr,
                reverse: self.reverse,
            });
        }
    }

    /// Add spaces up to column `to`.
    fn pad_to(&mut self, to: usize) {
        let to = min(to, self.cells);
        if to > self.width {
            self.push(" ".repeat(to - self.width).as_bytes(), 8);
        }
    }

    fn finish(mut self) -> Row {
        self.pad_to(self.cells);
        self.runs
    }
}

/// The colour of the dot of a state: the value of its option if that is a colour, else the default.
fn state_colour(state: AgentState, option: Option<&[u8]>) -> i32 {
    let set = option
        .and_then(|value| std::str::from_utf8(value).ok())
        .map(colour_fromstring)
        .filter(|&colour| colour != -1);
    // Theme colours: the tty gives them the colours of the terminal theme of the client.
    set.unwrap_or(match state {
        AgentState::Working => COLOUR_THEME_YELLOW | COLOUR_FLAG_THEME,
        AgentState::Blocked => COLOUR_THEME_RED | COLOUR_FLAG_THEME,
        AgentState::Done => COLOUR_THEME_GREEN | COLOUR_FLAG_THEME,
        AgentState::Idle => COLOUR_THEME_LIGHT_GREY | COLOUR_FLAG_THEME,
    })
}

/// The icon of the preset `dot`: it is the same for each state, the colour tells them apart.
const DOT: &str = "●";

/// The most cells of the icon that a user sets.
const ICON_CELLS: usize = 2;

/// The icon of a state: the text `own` of the user (the value of `@agents-icon-<state>`) in at
/// most `ICON_CELLS` cells, else the icon of the preset (the value of `@agents-icons`): `nerd` has
/// one Nerd Font icon for each state (Font Awesome code points, in Nerd Fonts 2 and 3), any other
/// value is `dot`.
fn state_icon(state: AgentState, preset: Option<&[u8]>, own: Option<&[u8]>) -> String {
    let own = own
        .map(|text| fit(text, ICON_CELLS).0)
        .filter(|text| !text.is_empty());
    own.unwrap_or_else(|| {
        match (preset, state) {
            (Some(b"nerd"), AgentState::Working) => "\u{f110}", // nf-fa-spinner
            (Some(b"nerd"), AgentState::Blocked) => "\u{f06a}", // nf-fa-exclamation_circle
            (Some(b"nerd"), AgentState::Done) => "\u{f058}",    // nf-fa-check_circle
            (Some(b"nerd"), AgentState::Idle) => "\u{f10c}",    // nf-fa-circle_o
            _ => DOT,
        }
        .to_string()
    })
}

/// The first row: the title.
fn title_row(cells: usize) -> Row {
    let mut row = RowBuilder::new(cells, false, None);
    row.push(b" Agents", 8);
    row.finish()
}

/// The attribute bits of the agent name: dim.
const DIM: u16 = grid_attr::GRID_ATTR_DIM.bits();
/// The state goes on the first row only if the names have at least this many cells with it.
const MIN_NAME_CELLS: usize = 6;

/// The rows of an entry from the value of `@agents-rows`: 1, 2 or 3; 2 (the default) for any other
/// value.
fn rows_per_entry(option: Option<&[u8]>) -> usize {
    match option {
        Some(b"1") => 1,
        Some(b"3") => 3,
        _ => 2,
    }
}

/// The rows of an entry in `cells` cells: `per_entry` of them (1, 2 or 3). The first one has the
/// icon, the session, the agent dimmed and the state at the right. With 2 rows the second one has
/// the window and the place (the branch, or the short path); with 3 rows the second one has the
/// window and the third one the place. The session, the window and the place have their style in
/// `styles`. A text that does not fit is cut with an ellipsis. When the names would have fewer
/// than `MIN_NAME_CELLS` cells with the state, the state is left out. The icon has the colour
/// `dot`. Each row has the `mark` when the entry is the one of the current pane.
fn entry_rows(
    entry: &Entry,
    per_entry: usize,
    cells: usize,
    selected: bool,
    icon: &str,
    dot: i32,
    mark: Option<Mark>,
    styles: &EntryStyles,
) -> Vec<Row> {
    let state = entry.state.as_str();
    let (icon, icon_width) = fit(icon.as_bytes(), usize::MAX);

    let mut top = RowBuilder::new(cells, selected, mark);
    top.push(icon.as_bytes(), dot);
    top.push(b" ", 8);
    // The icon and a space before the names, and a space between the names and the state.
    let room = cells.saturating_sub(icon_width + 1 + 1 + state.len());
    let (names_cells, with_state) = if room >= MIN_NAME_CELLS {
        (room, true)
    } else {
        (cells.saturating_sub(icon_width + 1), false)
    };
    let (session, agent) = pair(&entry.session_name, &entry.name, names_cells, Cut::End);
    top.push_style(session.as_bytes(), styles.session);
    if let Some(agent) = agent {
        top.push(DELIMITER.as_bytes(), 8);
        top.push_style(agent.as_bytes(), Style { attr: DIM, ..PLAIN });
    }
    if with_state {
        top.pad_to(cells - state.len());
        top.push(state.as_bytes(), 8);
    }

    let mut rows = vec![top.finish()];
    if per_entry < 2 {
        return rows;
    }
    let (place, cut) = match &entry.place {
        Some(Place::Branch(branch)) => (branch.as_slice(), Cut::End),
        Some(Place::Dir(dir)) => (dir.as_slice(), Cut::Start),
        None => (&[][..], Cut::End),
    };
    let mut bottom = RowBuilder::new(cells, selected, mark);
    bottom.push(b"  ", 8);
    if per_entry == 2 {
        let (window, place) = pair(&entry.window_name, place, cells.saturating_sub(2), cut);
        bottom.push_style(window.as_bytes(), styles.window);
        if let Some(place) = place {
            bottom.push(DELIMITER.as_bytes(), 8);
            bottom.push_style(place.as_bytes(), styles.branch);
        }
        rows.push(bottom.finish());
        return rows;
    }
    // Three rows: the window and the place each have a row of their own.
    let room = cells.saturating_sub(2);
    let window = ellipsize_end(&entry.window_name, room);
    bottom.push_style(window.0.as_bytes(), styles.window);
    rows.push(bottom.finish());
    let mut last = RowBuilder::new(cells, selected, mark);
    last.push(b"  ", 8);
    let place = match cut {
        Cut::End => ellipsize_end(place, room),
        Cut::Start => ellipsize_start(place, room),
    };
    last.push_style(place.0.as_bytes(), styles.branch);
    rows.push(last.finish());
    rows
}

/// The number of entries that fit in `rows` rows: the title takes one, an entry `per_entry`.
fn per_page(rows: u32, per_entry: usize) -> usize {
    rows.saturating_sub(1) as usize / per_entry
}

/// The index of the first entry that shows, so the selected one is the last one of the page when
/// it is past the first page.
fn first_visible(selected: usize, per_page: usize) -> usize {
    selected.saturating_sub(per_page.saturating_sub(1))
}

/// Write the character `ch` at the cursor of the context.
unsafe fn put_char(ctx: *mut screen_write_ctx, gc: &mut grid_cell, ch: char) {
    // SAFETY: the caller gives a valid context and the cell is a copy.
    unsafe {
        if ch.is_ascii() {
            (*ctx).putc(gc, ch as u8);
        } else if let Some(ud) = utf8_data_of(ch) {
            gc.data = ud;
            (*ctx).cell(gc);
        }
    }
}

/// Write the row at the line `y` of the context.
unsafe fn write_row(ctx: *mut screen_write_ctx, y: u32, row: &Row) {
    // SAFETY: the caller gives a valid context.
    unsafe {
        (*ctx).cursormove(0, y as i32, 0);
        for run in row {
            let mut gc = GRID_DEFAULT_CELL;
            gc.fg = run.fg;
            gc.bg = run.bg;
            gc.attr |= grid_attr::from_bits_truncate(run.attr);
            if run.reverse {
                gc.attr |= grid_attr::GRID_ATTR_REVERSE;
            }
            for ch in run.text.chars() {
                put_char(ctx, &mut gc, ch);
            }
        }
    }
}

/// The active pane of the current window of the client.
unsafe fn current_pane(c: *mut client) -> Option<PaneId> {
    // SAFETY: the caller gives a valid client with a session, which has a current window.
    unsafe {
        let wp = (*(*(*(*c).session_ptr()).curw_ptr()).window_ptr()).active_ptr();
        (!wp.is_null()).then(|| PaneId((*wp).id))
    }
}

/// The cell that has the colours of the style option `name` of the options of `owner`, expanded for
/// the client. The default cell if the owner is gone.
pub(crate) fn style_cell(owner: OptionsOwner, client: ClientId, name: &str) -> grid_cell {
    let mut ft = FormatTree::defaulted(None, Some(client), None, None, None);
    options_style_cell(owner, name.as_bytes(), &mut ft)
}

/// The mark of the current agent: the style `@agents-current-style` if it is set, else
/// `message-style`, which is the surface colour of a theme.
unsafe fn current_mark(c: *mut client) -> Mark {
    // SAFETY: the caller gives a valid client.
    unsafe {
        let oo = ClientOptions::of(&*c);
        let name = if oo.user("@agents-current-style").is_some() {
            "@agents-current-style"
        } else {
            "message-style"
        };
        cell_style(&oo.style_cell(client_id_of(c), name))
    }
}

/// The styles of the session, the window and the place: each one is the value of its option
/// (expanded for the client) when that is set, else the style by default.
unsafe fn entry_styles(c: *mut client) -> EntryStyles {
    // SAFETY: the caller gives a valid client.
    unsafe {
        let oo = ClientOptions::of(&*c);
        let id = client_id_of(c);
        let get = |name: &str, default| {
            if oo.user(name).is_some() {
                cell_style(&oo.style_cell(id, name))
            } else {
                parse_style(default)
            }
        };
        EntryStyles {
            session: get("@agents-session-style", DEFAULT_SESSION_STYLE),
            window: get("@agents-window-style", DEFAULT_WINDOW_STYLE),
            branch: get("@agents-branch-style", DEFAULT_BRANCH_STYLE),
        }
    }
}

/// The cell of the border column: `pane-border-style` of the current window.
unsafe fn border_cell(c: *mut client) -> grid_cell {
    // SAFETY: the caller gives a valid client with a session, which has a current window.
    unsafe {
        let w = (*(*(*c).session_ptr()).curw_ptr()).window_ptr();
        style_cell(
            OptionsOwner::Window(WindowId((*w).id)),
            client_id_of(c),
            "pane-border-style",
        )
    }
}

/// The characters of the scroll bar in the `track` cells of the border column below the title,
/// for a list of `len` entries of which `page` show from the entry `first`. The bar only shows
/// when not all entries fit; else it is the plain border. The first cell has an up arrow when
/// entries are above, the last one a down arrow when entries are below, the cells between them
/// a thumb as long as the page is of the list. The thumb of the first page is at the top and the
/// one of the last page at the bottom. A track of less than 3 cells has the arrows only (the down
/// arrow wins in a track of one cell).
fn scrollbar(len: usize, first: usize, page: usize, track: usize) -> Vec<char> {
    let mut bar = vec!['│'; track];
    if len <= page || track == 0 {
        return bar;
    }
    let above = first > 0;
    let below = first + page < len;
    if above {
        bar[0] = '▲';
    }
    if below {
        bar[track - 1] = '▼';
    }
    if track >= 3 {
        let inner = track - 2;
        let round = |n: usize| (n * inner + len / 2) / len;
        let size = round(page).clamp(1, inner);
        let start = if below {
            round(first).min(inner - size)
        } else {
            inner - size
        };
        bar[1 + start..1 + start + size].fill('┃');
    }
    bar
}

/// Draw the sidebar of the client in `rows` rows of the tty from row `top`. The rows are the
/// window area, so a popup over the sidebar stays on top.
pub unsafe fn agent_sidebar_draw(c: *mut client, top: u32, rows: u32) {
    // SAFETY: the caller gives a valid client with a session; the screen and the context are
    // made here and freed at the end.
    unsafe {
        let w = sidebar_width(&*c);
        if w == 0 || rows == 0 {
            return;
        }
        let cells = (w - 1) as usize;
        let tty = &raw mut (*c).tty;

        let entries = agent_entries();
        let sidebar = (*c).agent_sidebar;
        let selected = min(sidebar.selected as usize, entries.len().saturating_sub(1));
        let oo = ClientOptions::of(&*c);
        let per_entry = rows_per_entry(oo.user("@agents-rows").as_deref());
        let page = per_page(rows, per_entry);
        let first = first_visible(selected, page);

        let preset = oo.user("@agents-icons");
        let current = current_pane(c);
        let mark = current
            .filter(|pane| entries.iter().any(|entry| entry.pane == *pane))
            .map(|_| current_mark(c));
        let styles = entry_styles(c);
        let mut lines = vec![title_row(cells)];
        for (i, entry) in entries.iter().enumerate().skip(first).take(page) {
            let name = entry.state.as_str();
            let colour = oo.user(&format!("@agents-colour-{name}"));
            let own = oo.user(&format!("@agents-icon-{name}"));
            lines.extend(entry_rows(
                entry,
                per_entry,
                cells,
                sidebar.focused && i == selected,
                &state_icon(entry.state, preset.as_deref(), own.as_deref()),
                state_colour(entry.state, colour.as_deref()),
                mark.filter(|_| Some(entry.pane) == current),
                &styles,
            ));
        }

        let mut screen = screen_new(w, rows, 0);
        let mut ctx = screen_write_start(&raw mut screen);
        for (y, row) in lines.iter().enumerate() {
            write_row(&raw mut ctx, y as u32, row);
        }
        // The border is the last column.
        ctx.cursormove(w as i32 - 1, 0, 0);
        let border = border_cell(c);
        ctx.vline(rows, 0, 0, Some(&border));
        // The scroll bar replaces the border below the title when not all agents fit.
        if entries.len() > page {
            let mut gc = border;
            for (y, ch) in scrollbar(entries.len(), first, page, rows as usize - 1)
                .into_iter()
                .enumerate()
            {
                ctx.cursormove(w as i32 - 1, y as i32 + 1, 0);
                put_char(&raw mut ctx, &mut gc, ch);
            }
        }
        screen_write_stop(&raw mut ctx);

        for y in 0..rows {
            tty_draw_line_visible(&mut *tty, &screen, 0, y, w, 0, top + y, None);
        }
        screen_free(&mut screen);
    }
}

/// What a toggle of the sidebar needs next.
#[derive(Debug, PartialEq, Eq)]
enum Toggle {
    /// The window area changes size.
    Resize,
    /// Only the sidebar changes.
    Redraw,
}

/// Toggle: hidden becomes shown and focused, shown and focused becomes hidden, shown and not
/// focused becomes focused. A `locked` sidebar is never hidden: the toggle only moves the focus.
fn toggle(sidebar: &mut AgentSidebar, locked: bool) -> Toggle {
    if !sidebar.shown {
        sidebar.shown = true;
        sidebar.focused = true;
        sidebar.opened = true;
        Toggle::Resize
    } else if sidebar.focused && locked {
        sidebar.focused = false;
        Toggle::Redraw
    } else if sidebar.focused {
        sidebar.shown = false;
        sidebar.focused = false;
        sidebar.opened = false;
        Toggle::Resize
    } else {
        sidebar.focused = true;
        Toggle::Redraw
    }
}

/// Toggle the sidebar of the client.
pub unsafe fn agent_sidebar_toggle(c: *mut client) {
    // SAFETY: the caller gives a valid client with a session.
    unsafe {
        let locked = SidebarMode::of(&*c).locked(agents_any());
        match toggle(&mut (*c).agent_sidebar, locked) {
            Toggle::Resize => {
                recalculate_sizes();
                tty_update_client_offset(c);
                server_redraw_client(c);
            }
            Toggle::Redraw => server_status_client(c),
        }
    }
}

/// What a key does while the sidebar has the focus.
#[derive(Debug, PartialEq, Eq)]
enum KeyAction {
    Up,
    Down,
    /// Give the focus back to the pane.
    Unfocus,
    Hide,
    /// Switch to the selected entry.
    Select,
    /// Not a key of the sidebar: it ends the focus and the key is handled as usual.
    Other,
}

/// The action of a key, without flags: its code and modifiers only.
fn key_action(key: key_code) -> KeyAction {
    const UP: key_code = keyc::KEYC_UP as key_code;
    const DOWN: key_code = keyc::KEYC_DOWN as key_code;
    const ENTER: key_code = c0::C0_CR as key_code;
    const ESCAPE: key_code = c0::C0_ESC as key_code;
    match key {
        UP => KeyAction::Up,
        DOWN => KeyAction::Down,
        ENTER => KeyAction::Select,
        ESCAPE => KeyAction::Unfocus,
        k if k == b'k' as key_code => KeyAction::Up,
        k if k == b'j' as key_code => KeyAction::Down,
        k if k == b'q' as key_code => KeyAction::Hide,
        _ => KeyAction::Other,
    }
}

/// The selection after a move of one entry, in a list of `len` entries. `selected` can be past the
/// end of a list that got shorter: it counts as the last entry.
fn move_selection(selected: u32, len: usize, down: bool) -> u32 {
    let last = len.saturating_sub(1) as u32;
    let selected = min(selected, last);
    if down {
        min(selected + 1, last)
    } else {
        selected.saturating_sub(1)
    }
}

/// Give the focus back to the pane and redraw the sidebar.
unsafe fn unfocus(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    unsafe {
        (*c).agent_sidebar.focused = false;
        server_status_client(c);
    }
}

/// Unfocus the sidebar and switch the client to the entry.
unsafe fn switch_to(c: *mut client, entry: &Entry) {
    // SAFETY: the caller gives a valid client.
    unsafe {
        unfocus(c);
        switch_client_to(c, entry);
    }
}

/// Switch the client to the entry. The pane, the window and the session are by ID: the command
/// finds them when it runs, and fails with a message if they are gone.
unsafe fn switch_client_to(c: *mut client, entry: &Entry) {
    // SAFETY: the caller gives a valid client; the state is freed here.
    unsafe {
        let command = format!(
            "switch-client -Zt '${}:@{}.%{}'",
            entry.session.0, entry.window.0, entry.pane.0
        );
        // Not mode_tree_run_command: it replaces %1 in the command, and the target has a pane ID.
        if let Ok(cmdlist) = cmd_parse_bytes(command.as_bytes(), None) {
            let state = std::rc::Rc::new(cmdq_state::new(None, None, cmdq_state_flags::empty()));
            cmdq_append_list((!c.is_null()).then(|| client_id_of(c)), &cmdlist, &state);
        }
    }
}

/// The place in a list of `len` agents after a move from the agent at `current`: the next goes
/// around the end, the previous around the start. A pane that is not in the list (`None`) goes to
/// the first (next) or the last (previous). None for an empty list.
fn cycle(len: usize, current: Option<usize>, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (current, forward) {
        (Some(i), true) => (i + 1) % len,
        (Some(i), false) => (i + len - 1) % len,
        (None, true) => 0,
        (None, false) => len - 1,
    })
}

#[cfg(test)]
mod cycle_tests {
    use super::cycle;

    #[test]
    fn the_next_agent_wraps_at_the_end_and_the_previous_at_the_start() {
        assert_eq!(cycle(3, Some(0), true), Some(1));
        assert_eq!(cycle(3, Some(2), true), Some(0));
        assert_eq!(cycle(3, Some(2), false), Some(1));
        assert_eq!(cycle(3, Some(0), false), Some(2));
    }

    #[test]
    fn a_pane_that_is_not_in_the_list_starts_at_the_first_or_the_last() {
        assert_eq!(cycle(3, None, true), Some(0));
        assert_eq!(cycle(3, None, false), Some(2));
    }

    #[test]
    fn an_empty_list_has_no_place_and_one_agent_is_its_own_neighbour() {
        for current in [None, Some(0)] {
            assert_eq!(cycle(0, current, true), None);
            assert_eq!(cycle(0, current, false), None);
            assert_eq!(cycle(1, current, true), Some(0));
            assert_eq!(cycle(1, current, false), Some(0));
        }
    }
}

/// Switch the client to the next or previous agent in the order of the sidebar, from the active
/// pane of its current window. With `only_waiting` only the blocked and done agents count. The
/// sidebar keeps its focus: its selection moves to the agent. The error is the text for the user.
pub unsafe fn agent_sidebar_cycle(
    c: *mut client,
    only_waiting: bool,
    forward: bool,
) -> Result<(), &'static str> {
    // SAFETY: the caller gives a valid client with a session, which has a current window.
    unsafe {
        let current = current_pane(c);

        // The indexes in the whole list of the agents that count.
        let entries = agent_entries();
        let counted: Vec<usize> = (0..entries.len())
            .filter(|&i| {
                !only_waiting || matches!(entries[i].state, AgentState::Blocked | AgentState::Done)
            })
            .collect();
        let at = counted
            .iter()
            .position(|&i| Some(entries[i].pane) == current);
        let Some(index) = cycle(counted.len(), at, forward).map(|k| counted[k]) else {
            return Err(if only_waiting {
                "no agents are blocked or done"
            } else {
                "no agents"
            });
        };

        (*c).agent_sidebar.selected = index as u32;
        switch_client_to(c, &entries[index]);
        if (*c).agent_sidebar.shown {
            server_status_client(c);
        }
        Ok(())
    }
}

/// Handle a key of a client whose sidebar has the focus. Returns true if the sidebar took the key.
/// Only a key of the root table counts, so the prefix and the keys after it work as usual, and
/// the prefix itself is never taken.
pub unsafe fn agent_sidebar_key(c: *mut client, key: key_code) -> bool {
    // SAFETY: the caller gives a valid client with a session.
    unsafe {
        if !(*c).agent_sidebar.focused
            || sidebar_width(&*c) == 0
            || KEYC_IS_MOUSE(key)
            || (*c)
                .keytable
                .is_none_or(|table| !server_client_is_default_key_table(client_id_of(c), table))
        {
            return false;
        }
        let mask = KEYC_MASK_KEY | KEYC_MASK_MODIFIERS;
        let key = key & mask;
        let options = (*(*c).session_ptr()).options_ref();
        if key == options.number("prefix") as key_code & mask
            || key == options.number("prefix2") as key_code & mask
        {
            return false;
        }

        let action = key_action(key);
        match action {
            KeyAction::Up | KeyAction::Down => {
                let len = agent_entries().len();
                let sidebar = &mut (*c).agent_sidebar;
                sidebar.selected = move_selection(sidebar.selected, len, action == KeyAction::Down);
                server_status_client(c);
            }
            KeyAction::Unfocus => unfocus(c),
            // The sidebar has the focus, so a toggle hides it, or only gives the focus back if it is
            // locked.
            KeyAction::Hide => agent_sidebar_toggle(c),
            KeyAction::Select => {
                let entries = agent_entries();
                let selected = min(
                    (*c).agent_sidebar.selected as usize,
                    entries.len().saturating_sub(1),
                );
                match entries.get(selected) {
                    Some(entry) => switch_to(c, entry),
                    None => unfocus(c),
                }
            }
            KeyAction::Other => {
                unfocus(c);
                return false;
            }
        }
        true
    }
}

/// The index of the entry on `row` of the sidebar, in a list of `len` entries with the entry
/// `selected` and `rows` rows. The title is row 0; an entry takes `per_entry` rows. None for the
/// title, the rows after the last entry and the rows that are too few for an entry.
fn entry_at_row(
    row: u32,
    rows: u32,
    per_entry: usize,
    selected: usize,
    len: usize,
) -> Option<usize> {
    let page = per_page(rows, per_entry);
    let line = row.checked_sub(1)? as usize / per_entry;
    if line >= page {
        return None;
    }
    let index = first_visible(min(selected, len.saturating_sub(1)), page) + line;
    (index < len).then_some(index)
}

/// A mouse event in the sidebar, on `row` of the window area (the first row is the title). A click
/// of button 1 on an entry selects it and does what Enter does; the wheel moves the selection.
pub unsafe fn agent_sidebar_mouse(c: *mut client, type_: key_code_type, b: u32, row: u32) {
    // SAFETY: the caller gives a valid client with a session.
    unsafe {
        match type_ {
            // A second click that follows a click in a pane at once is a click here too.
            key_code_type::KEYC_TYPE_MOUSEDOWN
            | key_code_type::KEYC_TYPE_SECONDCLICK
            | key_code_type::KEYC_TYPE_TRIPLECLICK
                if MOUSE_BUTTONS(b) == MOUSE_BUTTON_1 =>
            {
                let entries = agent_entries();
                let rows = (*c).tty.sy.saturating_sub(status_line_size(c));
                let selected = (*c).agent_sidebar.selected as usize;
                let per_entry =
                    rows_per_entry(ClientOptions::of(&*c).user("@agents-rows").as_deref());
                if let Some(index) = entry_at_row(row, rows, per_entry, selected, entries.len()) {
                    (*c).agent_sidebar.selected = index as u32;
                    switch_to(c, &entries[index]);
                }
            }
            key_code_type::KEYC_TYPE_WHEELUP | key_code_type::KEYC_TYPE_WHEELDOWN => {
                let len = agent_entries().len();
                let sidebar = &mut (*c).agent_sidebar;
                sidebar.selected = move_selection(
                    sidebar.selected,
                    len,
                    type_ == key_code_type::KEYC_TYPE_WHEELDOWN,
                );
                server_status_client(c);
            }
            _ => (),
        }
    }
}

/// Called when an agent changed: redraw the status line of each client that has a session (and
/// with it the sidebar), so the sidebar, `#{pane_agent_state}` and `#{window_agent_state}` in a
/// status line follow at once.
pub fn agent_sidebar_changed() {
    // SAFETY: the clients are valid while they are found in the table.
    unsafe {
        for c in all_clients().map(NonNull::as_ptr) {
            if (*c).session.is_some() {
                server_status_client(c);
            }
        }
    }
    // An agent that appears or goes can open or close a sidebar.
    agent_sidebar_schedule();
}

/// Open or close the sidebar of each client as its mode says. A sidebar that opens here does not
/// get the focus.
fn agent_sidebar_apply_all() {
    let any_agent = agents_any();
    // SAFETY: the clients are valid while they are found in the table. recalculate_sizes does not
    // free a client.
    unsafe {
        let mut changed = Vec::new();
        for c in all_clients().map(NonNull::as_ptr) {
            if (*c).session.is_none() || (*c).flags.intersects(client_flag::CONTROL) {
                continue;
            }
            if apply(&mut (*c).agent_sidebar, SidebarMode::of(&*c), any_agent) {
                changed.push(c);
            }
        }
        if changed.is_empty() {
            return;
        }
        recalculate_sizes();
        for c in changed {
            tty_update_client_offset(c);
            server_redraw_client(c);
        }
    }
}

// libevent needs the event at a fixed address. The timer is global: it needs no object.
static mut APPLY_TIMER: event = unsafe { zeroed() };

unsafe extern "C-unwind" fn agent_sidebar_apply_cb(_fd: i32, _events: i16, _arg: *mut c_void) {
    agent_sidebar_apply_all();
}

/// Apply the modes of the sidebars from the event loop, at once but not here: the caller can be
/// the input parser, the destroy of a pane or `server_client_set_session`, and a resize of the
/// windows is not safe there.
pub fn agent_sidebar_schedule() {
    let tv = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: the server is one thread; the timer is set before its first use.
    unsafe {
        if !evtimer_initialized(&raw mut APPLY_TIMER) {
            evtimer_set_no_args(&raw mut APPLY_TIMER, agent_sidebar_apply_cb);
        }
        if evtimer_pending(&raw const APPLY_TIMER, null_mut()) == 0 {
            evtimer_add(&raw mut APPLY_TIMER, &raw const tv);
        }
    }
}

/// A client that starts (it has a session now, and had none) in the mode `start` wants the
/// sidebar open. The options are per session: a new session can change the mode of a client, so
/// the modes are applied in each case.
fn agent_sidebar_session_changed_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    if let Some(c) = event_payload_get_client(ep, "client") {
        let c = client_ptr_any(c);
        // SAFETY: the payload keeps a reference to the client, so it is in the table (a null
        // pointer is checked first).
        unsafe {
            if !c.is_null()
                && event_payload_get_session(ep, "old_session").is_none()
                && (*c).session.is_some()
                && SidebarMode::of(&*c) == SidebarMode::Start
            {
                (*c).agent_sidebar.opened = true;
            }
        }
    }
    agent_sidebar_schedule();
}

/// Add the event sink: once, when the server starts.
pub fn agent_sidebar_init() {
    events_add_sink(
        "client-session-changed",
        agent_sidebar_session_changed_cb,
        null_mut(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_reads_its_session_or_the_global_session_options() {
        assert_eq!(client_owner(None), OptionsOwner::GlobalSession);
        assert_eq!(
            client_owner(Some(SessionId(7))),
            OptionsOwner::Session(SessionId(7))
        );
    }

    const YELLOW: i32 = COLOUR_THEME_YELLOW | COLOUR_FLAG_THEME;
    const RED: i32 = COLOUR_THEME_RED | COLOUR_FLAG_THEME;
    const GREEN: i32 = COLOUR_THEME_GREEN | COLOUR_FLAG_THEME;
    const GREY: i32 = COLOUR_THEME_LIGHT_GREY | COLOUR_FLAG_THEME;
    /// A mark with a 256 colour background and foreground, and an attribute.
    const MARK: Mark = Mark {
        fg: 253 | COLOUR_FLAG_256,
        bg: 60 | COLOUR_FLAG_256,
        attr: grid_attr::GRID_ATTR_BRIGHT.bits(),
    };

    const BOLD: u16 = grid_attr::GRID_ATTR_BRIGHT.bits();
    const ITALICS: u16 = grid_attr::GRID_ATTR_ITALICS.bits();
    /// The styles of the first version of the sidebar: only the session is bold.
    const OLD: EntryStyles = EntryStyles {
        session: Style {
            attr: BOLD,
            ..PLAIN
        },
        window: PLAIN,
        branch: PLAIN,
    };
    /// Another colour, and an attribute for the session and for the place.
    const STYLES: EntryStyles = EntryStyles {
        session: Style {
            fg: 1,
            attr: BOLD,
            ..PLAIN
        },
        window: Style { fg: 2, ..PLAIN },
        branch: Style {
            fg: 3,
            attr: ITALICS,
            ..PLAIN
        },
    };

    /// An entry of the session "main", the window "work", in no place.
    fn entry(name: &str, state: AgentState) -> Entry {
        Entry {
            session: SessionId(1),
            window: WindowId(2),
            pane: PaneId(3),
            name: name.as_bytes().to_vec(),
            state,
            session_name: b"main".to_vec(),
            window_name: b"work".to_vec(),
            place: None,
        }
    }

    fn entry_in(session: &str, agent: &str, window: &str, place: Option<Place>) -> Entry {
        Entry {
            session_name: session.as_bytes().to_vec(),
            window_name: window.as_bytes().to_vec(),
            place,
            ..entry(agent, AgentState::Idle)
        }
    }

    /// The rows of an entry in `per_entry` rows, with the colour of its state by default.
    fn rows_n(entry: &Entry, per_entry: usize, cells: usize, selected: bool) -> Vec<Row> {
        entry_rows(
            entry,
            per_entry,
            cells,
            selected,
            DOT,
            state_colour(entry.state, None),
            None,
            &OLD,
        )
    }

    /// The rows of an entry with the colour of its state by default.
    fn rows(entry: &Entry, cells: usize, selected: bool) -> [Row; 2] {
        rows_n(entry, 2, cells, selected).try_into().unwrap()
    }

    /// The two rows of an entry.
    fn two(
        entry: &Entry,
        cells: usize,
        selected: bool,
        icon: &str,
        dot: i32,
        mark: Option<Mark>,
    ) -> [Row; 2] {
        entry_rows(entry, 2, cells, selected, icon, dot, mark, &OLD)
            .try_into()
            .unwrap()
    }

    fn text(row: &Row) -> String {
        row.iter().map(|run| run.text.as_str()).collect()
    }

    /// The text of the run that has `text` (the whole text of the run).
    fn run<'a>(row: &'a Row, text: &str) -> &'a Run {
        row.iter()
            .find(|run| run.text == text)
            .unwrap_or_else(|| panic!("no run {text:?} in {row:?}"))
    }

    #[test]
    fn the_sidebar_is_a_third_of_the_terminal_and_at_most_the_maximum() {
        assert_eq!(width(80, 30), 26);
        assert_eq!(width(120, 30), 30);
        assert_eq!(width(300, 30), 30);
        assert_eq!(width(2, 30), 0);
        assert_eq!(width(120, 20), 20);
        assert_eq!(width(120, 50), 40);
    }

    #[test]
    fn the_maximum_is_a_number_above_0_or_the_default() {
        assert_eq!(max_width(None), 30);
        assert_eq!(max_width(Some(b"20")), 20);
        assert_eq!(max_width(Some(b"0")), 30);
        assert_eq!(max_width(Some(b"")), 30);
        assert_eq!(max_width(Some(b"x")), 30);
        assert_eq!(max_width(Some(b"-5")), 30);
        assert_eq!(max_width(Some(b"\xff")), 30);
    }

    #[test]
    fn a_hidden_sidebar_has_no_columns() {
        assert!(!AgentSidebar::default().shown);
    }

    #[test]
    fn the_colour_of_a_state_is_the_option_or_the_default() {
        use AgentState::*;
        let defaults = [Working, Blocked, Done, Idle].map(|state| state_colour(state, None));
        assert_eq!(defaults, [YELLOW, RED, GREEN, GREY]);
        assert_eq!(state_colour(Working, Some(b"red")), 1);
        assert_eq!(
            state_colour(Idle, Some(b"colour208")),
            colour_fromstring("colour208")
        );
        assert_eq!(state_colour(Done, Some(b"nonsense")), GREEN);
        assert_eq!(state_colour(Done, Some(b"\xff")), GREEN);
        assert_eq!(state_colour(Done, Some(b"")), GREEN);
    }

    /// A mark with an attribute that is not bold or dim.
    const MARK_UNDERSCORE: Mark = Mark {
        attr: grid_attr::GRID_ATTR_UNDERSCORE.bits(),
        ..MARK
    };

    #[test]
    fn the_mark_is_on_both_rows_of_the_current_entry_only() {
        let e = entry("claude", AgentState::Idle);
        let [top, bottom] = two(&e, 25, false, DOT, GREY, Some(MARK));
        for row in [&top, &bottom] {
            assert_eq!(text(row).chars().count(), 25);
            assert!(
                row.iter()
                    .all(|run| run.bg == MARK.bg && run.attr & MARK.attr == MARK.attr)
            );
            assert!(row.iter().all(|run| !run.reverse));
        }
        // The text of the default colour has the foreground of the mark, the dot keeps its own.
        assert_eq!((top[0].fg, top[1].fg), (GREY, MARK.fg));
        assert_eq!(bottom[0].fg, MARK.fg);
        let [top, bottom] = rows(&e, 25, false);
        for run in top.iter().chain(&bottom) {
            assert_eq!(run.bg, 8);
            assert!([0, BOLD, DIM].contains(&run.attr));
        }
    }

    #[test]
    fn a_marked_row_keeps_the_bold_session_and_the_dim_agent_and_adds_the_mark() {
        let e = entry("claude", AgentState::Idle);
        let [top, bottom] = two(&e, 25, false, DOT, GREY, Some(MARK_UNDERSCORE));
        let mark = MARK_UNDERSCORE.attr;
        assert_eq!(run(&top, "main").attr, BOLD | mark);
        assert_eq!(run(&top, " · ").attr, mark);
        assert_eq!(run(&top, "claude").attr, DIM | mark);
        assert!(bottom.iter().all(|run| run.attr == mark));
    }

    #[test]
    fn a_dot_of_the_colour_of_the_mark_background_takes_the_foreground_of_the_mark() {
        let e = entry("claude", AgentState::Working);
        let [top, _] = two(&e, 25, false, DOT, MARK.bg, Some(MARK));
        assert_eq!(top[0].fg, MARK.fg);
    }

    #[test]
    fn the_cursor_stays_reverse_on_the_marked_entry() {
        let e = entry("claude", AgentState::Idle);
        for row in two(&e, 25, true, DOT, GREY, Some(MARK)) {
            assert!(row.iter().all(|run| run.reverse && run.bg == MARK.bg));
        }
    }

    #[test]
    fn the_title_fills_the_row() {
        assert_eq!(text(&title_row(25)), format!(" Agents{}", " ".repeat(18)));
        assert_eq!(text(&title_row(4)), " Age");
    }

    #[test]
    fn the_first_row_has_the_bold_session_a_dot_and_the_dim_agent_and_the_state_at_the_right() {
        let [top, _] = rows(&entry("claude", AgentState::Done), 25, false);
        assert_eq!(text(&top), "● main · claude      done");
        assert_eq!(top[0].fg, GREEN);
        assert_eq!((run(&top, "main").fg, run(&top, "main").attr), (8, BOLD));
        assert_eq!((run(&top, " · ").fg, run(&top, " · ").attr), (8, 0));
        assert_eq!((run(&top, "claude").fg, run(&top, "claude").attr), (8, DIM));
        assert_eq!((run(&top, "done").fg, run(&top, "done").attr), (8, 0));
        assert!(top.iter().all(|run| !run.reverse));
        let e = entry_in("Personal", "claude", "github", None);
        let [top, _] = rows(&e, 29, false);
        assert_eq!(text(&top), "● Personal · claude      idle");
        assert_eq!(text(&top).chars().count(), 29);
    }

    #[test]
    fn the_second_row_has_the_window_and_the_branch_or_the_short_path() {
        let place = |p: Place| Some(p);
        let branch = place(Place::Branch(b"feat/new-conf".to_vec()));
        let [_, bottom] = rows(&entry_in("main", "claude", "github", branch), 29, false);
        assert_eq!(text(&bottom), "  github · feat/new-conf     ");
        assert!(bottom.iter().all(|run| run.attr == 0 && run.fg == 8));
        let dir = place(Place::Dir(b"~/P/W/j/workDir".to_vec()));
        let [_, bottom] = rows(&entry_in("main", "claude", "work", dir), 29, false);
        assert_eq!(text(&bottom), "  work · ~/P/W/j/workDir     ");
        let [_, bottom] = rows(&entry("claude", AgentState::Idle), 29, false);
        assert_eq!(text(&bottom), format!("  work{}", " ".repeat(23)));
    }

    #[test]
    fn a_session_and_an_agent_that_do_not_fit_with_the_state_are_cut_with_an_ellipsis() {
        let e = entry_in("Work Project", "opencode", "work", None);
        let [top, _] = rows(&e, 29, false);
        assert_eq!(text(&top), "● Work Proje… · opencode idle");
        assert_eq!(run(&top, "Work Proje…").attr, BOLD);
        assert_eq!(run(&top, "opencode").attr, DIM);
        let e = entry("a-very-long-agent-name", AgentState::Working);
        let [top, _] = rows(&e, 29, false);
        assert_eq!(text(&top), "● main · a-very-long… working");
    }

    #[test]
    fn a_window_and_a_place_that_do_not_fit_are_cut_with_an_ellipsis() {
        let dir = Some(Place::Dir(b"~/P/W/j/workDir".to_vec()));
        let [_, bottom] = rows(&entry_in("main", "claude", "work", dir), 20, false);
        assert_eq!(text(&bottom), "  work · …/j/workDir");
        let branch = Some(Place::Branch(b"feat/new-conf-very-long".to_vec()));
        let [_, bottom] = rows(&entry_in("main", "claude", "github", branch), 20, false);
        assert_eq!(text(&bottom), "  github · feat/new…");
        let branch = Some(Place::Branch(b"main".to_vec()));
        let e = entry_in("main", "claude", "a-very-long-window-name", branch);
        assert_eq!(text(&rows(&e, 20, false)[1]), "  a-very-lon… · main");
    }

    #[test]
    fn the_state_is_left_out_when_the_text_would_have_fewer_than_6_cells() {
        let e = entry("claude", AgentState::Working);
        // 18 cells: 18 - dot, space, space = 15, less the 7 of "working" = 8 cells.
        assert_eq!(text(&rows(&e, 18, false)[0]), "● ma… · c… working");
        // 12 cells: 2 cells for the text with the state, so the state goes and the text has 10.
        assert_eq!(text(&rows(&e, 12, false)[0]), "● main · cl…");
        assert_eq!(text(&rows(&e, 8, false)[0]), "● main  ");
        assert_eq!(text(&rows(&e, 5, false)[0]), "● ma…");
        let [top, bottom] = rows(&e, 0, false);
        assert!(top.is_empty() && bottom.is_empty());
    }

    #[test]
    fn no_row_is_wider_than_the_cells_it_gets_and_every_row_fills_them() {
        let place = Some(Place::Dir(b"~/Projects/Work/jobs/workDir".to_vec()));
        for state in [AgentState::Working, AgentState::Idle] {
            let e = Entry {
                state,
                ..entry_in(
                    "Work Project",
                    "opencode",
                    "a-long-window-name",
                    place.clone(),
                )
            };
            for cells in 0..=40 {
                for selected in [false, true] {
                    for row in rows(&e, cells, selected) {
                        assert_eq!(text(&row).chars().count(), cells, "{cells}: {row:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_selected_entry_is_reversed_on_both_rows() {
        let both = rows(&entry("claude", AgentState::Idle), 25, true);
        for row in &both {
            assert!(row.iter().all(|run| run.reverse));
            assert_eq!(text(row).chars().count(), 25);
        }
        assert_eq!(both[0][0].fg, GREY);
    }

    #[test]
    fn the_dot_has_the_colour_it_is_given() {
        let e = entry("claude", AgentState::Done);
        assert_eq!(two(&e, 25, false, DOT, 208, None)[0][0].fg, 208);
    }

    #[test]
    fn the_icon_of_a_state_is_a_dot_or_a_nerd_font_icon_or_the_text_of_the_user() {
        use AgentState::*;
        let icons = |preset: Option<&[u8]>| {
            [Working, Blocked, Done, Idle].map(|state| state_icon(state, preset, None))
        };
        assert_eq!(icons(None), [DOT; 4]);
        assert_eq!(icons(Some(b"dot")), [DOT; 4]);
        assert_eq!(icons(Some(b"other")), [DOT; 4]);
        assert_eq!(icons(Some(b"")), [DOT; 4]);
        assert_eq!(icons(Some(b"Nerd")), [DOT; 4]);
        assert_eq!(
            icons(Some(b"nerd")),
            ["\u{f110}", "\u{f06a}", "\u{f058}", "\u{f10c}"]
        );
        // The text of the user replaces the icon of its state, in the cells of two at most.
        assert_eq!(state_icon(Idle, None, Some(b"x")), "x");
        assert_eq!(state_icon(Idle, Some(b"nerd"), Some(b"ab")), "ab");
        assert_eq!(state_icon(Idle, None, Some(b"abc")), "ab");
        assert_eq!(state_icon(Idle, None, Some(b"a\xffb")), "ab");
        assert_eq!(state_icon(Done, Some(b"nerd"), Some(b"x")), "x");
        // Nothing to show: the icon of the preset.
        assert_eq!(state_icon(Idle, None, Some(b"")), DOT);
        assert_eq!(
            state_icon(Idle, Some(b"nerd"), Some(b"\xff\x1b")),
            "\u{f10c}"
        );
    }

    #[test]
    fn an_icon_of_two_cells_moves_the_text_and_no_row_is_wider_than_the_cells() {
        let e = entry("claude", AgentState::Done);
        let [top, _] = two(&e, 25, false, "ab", GREEN, None);
        assert_eq!(text(&top), "ab main · claude     done");
        assert_eq!(top[0].text, "ab");
        let e = entry_in("Work Project", "opencode", "work", None);
        for cells in 0..=40 {
            for row in two(&e, cells, false, "ab", GREEN, None) {
                assert_eq!(text(&row).chars().count(), cells, "{cells}: {row:?}");
            }
        }
    }

    #[test]
    fn a_text_is_cut_at_the_end_or_at_the_start_with_an_ellipsis() {
        let end = |text: &str, max| ellipsize_end(text.as_bytes(), max);
        assert_eq!(end("abcdef", 6), ("abcdef".to_string(), 6));
        assert_eq!(end("abcdef", 9), ("abcdef".to_string(), 6));
        assert_eq!(end("abcdef", 5), ("abcd…".to_string(), 5));
        assert_eq!(end("abcdef", 2), ("a…".to_string(), 2));
        assert_eq!(end("abcdef", 1), ("…".to_string(), 1));
        assert_eq!(end("abcdef", 0), (String::new(), 0));
        assert_eq!(end("", 0), (String::new(), 0));
        assert_eq!(ellipsize_end(b"ab\xffcd", 3), ("ab…".to_string(), 3));
        let start = |text: &str, max| ellipsize_start(text.as_bytes(), max);
        assert_eq!(start("abcdef", 6), ("abcdef".to_string(), 6));
        assert_eq!(start("abcdef", 5), ("…cdef".to_string(), 5));
        assert_eq!(start("abcdef", 1), ("…".to_string(), 1));
        assert_eq!(start("abcdef", 0), (String::new(), 0));
        assert_eq!(ellipsize_start(b"ab\xffcd", 3), ("…cd".to_string(), 3));
    }

    #[test]
    fn a_pair_gives_the_room_to_the_one_that_needs_it() {
        let pair = |a: &str, b: &str, max| {
            let (a, b) = pair(a.as_bytes(), b.as_bytes(), max, Cut::End);
            (a, b.unwrap_or_default())
        };
        let strings = |a: &str, b: &str| (a.to_string(), b.to_string());
        // Both fit with the 3 cells of " · ".
        assert_eq!(
            pair("Work Project", "opencode", 23),
            strings("Work Project", "opencode")
        );
        // 22 cells: the first is cut, the second is whole (it is smaller than the half).
        assert_eq!(
            pair("Work Project", "opencode", 22),
            strings("Work Proje…", "opencode")
        );
        assert_eq!(
            pair("Work Project", "opencode", 20),
            strings("Work Pro…", "opencode")
        );
        // The first is the small one.
        assert_eq!(pair("ab", "klmnopqrstuvwxyz", 12), strings("ab", "klmnop…"));
        // Neither is small: half and half.
        assert_eq!(
            pair("abcdefghij", "klmnopqrst", 15),
            strings("abcde…", "klmno…")
        );
        assert_eq!(pair("abcdefghij", "klmnopqrst", 7), strings("a…", "k…"));
        // Less than 4 cells for the two: only the first.
        assert_eq!(pair("abcdefghij", "klmnopqrst", 6), strings("abcde…", ""));
        assert_eq!(pair("abcdefghij", "klmnopqrst", 0), strings("", ""));
        // No second text: no delimiter.
        assert_eq!(
            super::pair(b"abc", b"", 10, Cut::End),
            ("abc".to_string(), None)
        );
        // The second is cut at the start.
        assert_eq!(
            super::pair(b"work", b"~/P/W/j/workDir", 18, Cut::Start),
            ("work".to_string(), Some("…/j/workDir".to_string()))
        );
    }

    #[test]
    fn the_name_keeps_bytes_that_are_text_and_drops_the_others() {
        let (text, width) = fit(b"cl\xffau\x1bde", 25);
        assert_eq!((text.as_str(), width), ("claude", 6));
        assert_eq!(fit(b"abc", 2), ("ab".to_string(), 2));
    }

    #[test]
    fn the_page_scrolls_when_the_selection_is_past_it() {
        // 24 rows: a title and 11 entries.
        assert_eq!(per_page(23, 2), 11);
        assert_eq!(per_page(1, 2), 0);
        assert_eq!(per_page(0, 2), 0);
        assert_eq!(first_visible(0, 3), 0);
        assert_eq!(first_visible(2, 3), 0);
        assert_eq!(first_visible(3, 3), 1);
        assert_eq!(first_visible(10, 3), 8);
        assert_eq!(first_visible(5, 0), 5);
    }

    #[test]
    fn the_keys_of_the_sidebar() {
        let action = |key: u8| key_action(key as key_code);
        assert_eq!(key_action(keyc::KEYC_UP as key_code), KeyAction::Up);
        assert_eq!(action(b'k'), KeyAction::Up);
        assert_eq!(key_action(keyc::KEYC_DOWN as key_code), KeyAction::Down);
        assert_eq!(action(b'j'), KeyAction::Down);
        assert_eq!(action(b'\r'), KeyAction::Select);
        assert_eq!(action(0x1b), KeyAction::Unfocus);
        assert_eq!(action(b'q'), KeyAction::Hide);
        assert_eq!(action(b'x'), KeyAction::Other);
        assert_eq!(action(b'K'), KeyAction::Other);
        // With a modifier it is another key.
        assert_eq!(key_action(b'q' as key_code | KEYC_CTRL), KeyAction::Other);
        assert_eq!(
            key_action(keyc::KEYC_UP as key_code | KEYC_SHIFT),
            KeyAction::Other
        );
    }

    #[test]
    fn the_selection_moves_one_entry_and_stays_in_the_list() {
        assert_eq!(move_selection(0, 3, true), 1);
        assert_eq!(move_selection(2, 3, true), 2);
        assert_eq!(move_selection(1, 3, false), 0);
        assert_eq!(move_selection(0, 3, false), 0);
        // The list got shorter: the selection counts as the last entry.
        assert_eq!(move_selection(9, 3, true), 2);
        assert_eq!(move_selection(9, 3, false), 1);
        assert_eq!(move_selection(5, 0, true), 0);
        assert_eq!(move_selection(5, 0, false), 0);
    }

    #[test]
    fn a_row_of_the_sidebar_is_an_entry_or_nothing() {
        // 24 rows with the status line: 23 rows, a title and 11 entries.
        let at = |row| entry_at_row(row, 23, 2, 0, 5);
        assert_eq!(at(0), None);
        assert_eq!((at(1), at(2)), (Some(0), Some(0)));
        assert_eq!((at(3), at(4)), (Some(1), Some(1)));
        assert_eq!((at(9), at(10)), (Some(4), Some(4)));
        // Past the last of 5 entries.
        assert_eq!((at(11), at(22)), (None, None));
        // The page scrolled: the selected entry is the last one that shows.
        assert_eq!(entry_at_row(1, 7, 2, 4, 5), Some(2));
        assert_eq!(entry_at_row(5, 7, 2, 4, 5), Some(4));
        assert_eq!(entry_at_row(6, 7, 2, 4, 5), Some(4));
        assert_eq!(entry_at_row(7, 7, 2, 4, 5), None);
        // A selection past the end of a list that got shorter counts as the last entry.
        assert_eq!(entry_at_row(5, 7, 2, 40, 5), Some(4));
        // No room for an entry, and no entries.
        assert_eq!(entry_at_row(1, 2, 2, 0, 5), None);
        assert_eq!(entry_at_row(1, 23, 2, 0, 0), None);
    }

    #[test]
    fn a_toggle_goes_hidden_shown_hidden_and_a_blurred_sidebar_gets_the_focus() {
        let mut sidebar = AgentSidebar::default();
        assert_eq!(toggle(&mut sidebar, false), Toggle::Resize);
        assert!(sidebar.shown && sidebar.focused && sidebar.opened);
        sidebar.focused = false;
        assert_eq!(toggle(&mut sidebar, false), Toggle::Redraw);
        assert!(sidebar.shown && sidebar.focused && sidebar.opened);
        assert_eq!(toggle(&mut sidebar, false), Toggle::Resize);
        assert!(!sidebar.shown && !sidebar.focused && !sidebar.opened);
    }

    #[test]
    fn a_locked_toggle_only_moves_the_focus_and_never_hides() {
        // This is also what `q` does: it is a toggle of a sidebar that has the focus.
        let mut sidebar = AgentSidebar {
            shown: true,
            ..Default::default()
        };
        for _ in 0..3 {
            assert_eq!(toggle(&mut sidebar, true), Toggle::Redraw);
            assert!(sidebar.shown && sidebar.focused);
            assert_eq!(toggle(&mut sidebar, true), Toggle::Redraw);
            assert!(sidebar.shown && !sidebar.focused);
        }
        // A hidden sidebar still opens (the mode did not apply yet), with the focus.
        let mut sidebar = AgentSidebar::default();
        assert_eq!(toggle(&mut sidebar, true), Toggle::Resize);
        assert!(sidebar.shown && sidebar.focused && sidebar.opened);
    }

    #[test]
    fn the_mode_is_a_known_value_and_manual_for_the_rest() {
        let parse = |s: &[u8]| SidebarMode::parse(Some(s));
        assert_eq!(SidebarMode::parse(None), SidebarMode::Manual);
        assert_eq!(parse(b"manual"), SidebarMode::Manual);
        assert_eq!(parse(b"start"), SidebarMode::Start);
        assert_eq!(parse(b"always"), SidebarMode::Always);
        assert_eq!(parse(b"agents"), SidebarMode::Agents);
        for other in [&b""[..], b"Always", b"always ", b"on", b"1", b"\xff"] {
            assert_eq!(parse(other), SidebarMode::Manual);
        }
    }

    #[test]
    fn the_mode_says_when_the_sidebar_is_wanted_and_when_it_is_locked() {
        use SidebarMode::*;
        for opened in [false, true] {
            for any in [false, true] {
                assert_eq!(Manual.wanted(opened, any), opened);
                assert_eq!(Start.wanted(opened, any), opened);
                assert!(Always.wanted(opened, any));
                assert_eq!(Agents.wanted(opened, any), any || opened);
            }
        }
        for any in [false, true] {
            assert!(!Manual.locked(any));
            assert!(!Start.locked(any));
            assert!(Always.locked(any));
            assert_eq!(Agents.locked(any), any);
        }
    }

    #[test]
    fn apply_opens_and_closes_without_the_focus_and_says_if_it_changed() {
        let mut sidebar = AgentSidebar::default();
        // Opens by itself: no focus, and not a wish of the user.
        assert!(apply(&mut sidebar, SidebarMode::Agents, true));
        assert!(sidebar.shown && !sidebar.focused && !sidebar.opened);
        assert!(!apply(&mut sidebar, SidebarMode::Agents, true));
        // It closes when the last agent goes, and the focus goes with it.
        sidebar.focused = true;
        assert!(apply(&mut sidebar, SidebarMode::Agents, false));
        assert!(!sidebar.shown && !sidebar.focused);
        // A sidebar that the user opened stays.
        sidebar.opened = true;
        assert!(apply(&mut sidebar, SidebarMode::Agents, false));
        assert!(!apply(&mut sidebar, SidebarMode::Agents, true));
        assert!(!apply(&mut sidebar, SidebarMode::Agents, false));
        // A sidebar the user closed is closed in the modes of the user, and not in always.
        sidebar.opened = false;
        assert!(apply(&mut sidebar, SidebarMode::Manual, false));
        assert!(!sidebar.shown);
        assert!(apply(&mut sidebar, SidebarMode::Always, false));
        assert!(sidebar.shown && !sidebar.focused);
    }

    #[test]
    fn the_rows_per_entry_are_1_2_or_3_and_2_for_the_rest() {
        let parse = |s: &[u8]| rows_per_entry(Some(s));
        assert_eq!(rows_per_entry(None), 2);
        assert_eq!((parse(b"1"), parse(b"2"), parse(b"3")), (1, 2, 3));
        for other in [&b""[..], b"0", b"4", b"01", b"3 ", b"-1", b"one", b"\xff"] {
            assert_eq!(parse(other), 2);
        }
    }

    #[test]
    fn one_row_is_the_first_row_of_two() {
        let e = entry_in("Work Project", "opencode", "work", None);
        for cells in 0..=40 {
            let [top, _] = rows(&e, cells, false);
            assert_eq!(rows_n(&e, 1, cells, false), [top]);
        }
        assert_eq!(
            text(&rows_n(&e, 1, 29, false)[0]),
            "● Work Proje… · opencode idle"
        );
    }

    #[test]
    fn three_rows_are_the_first_row_the_window_and_the_place() {
        let branch = Some(Place::Branch(b"feat/new-conf".to_vec()));
        let e = entry_in("main", "claude", "github", branch);
        let [top, _] = rows(&e, 29, false);
        let three = rows_n(&e, 3, 29, false);
        assert_eq!(three.len(), 3);
        assert_eq!(three[0], top);
        assert_eq!(text(&three[1]), format!("  github{}", " ".repeat(21)));
        assert_eq!(
            text(&three[2]),
            format!("  feat/new-conf{}", " ".repeat(14))
        );
        assert!(
            three[1..]
                .iter()
                .flatten()
                .all(|run| run.attr == 0 && run.fg == 8)
        );
        // A window is cut at its end, a branch at its end, a path at its start.
        let branch = Some(Place::Branch(b"feat/new-conf-very-long".to_vec()));
        let e = entry_in("main", "claude", "a-very-long-window-name", branch);
        let three = rows_n(&e, 3, 14, false);
        assert_eq!(text(&three[1]), "  a-very-long…");
        assert_eq!(text(&three[2]), "  feat/new-co…");
        let dir = Some(Place::Dir(b"~/P/W/j/workDir".to_vec()));
        let e = entry_in("main", "claude", "work", dir);
        assert_eq!(text(&rows_n(&e, 3, 14, false)[2]), "  …W/j/workDir");
        // No place: the third row is only padding.
        let three = rows_n(&entry("claude", AgentState::Idle), 3, 12, false);
        assert_eq!(text(&three[1]), "  work      ");
        assert_eq!(text(&three[2]), " ".repeat(12));
    }

    #[test]
    fn every_row_of_an_entry_has_the_mark_and_the_cursor_and_fits_its_cells() {
        let place = Some(Place::Dir(b"~/Projects/Work/jobs/workDir".to_vec()));
        let e = entry_in("Work Project", "opencode", "a-long-window-name", place);
        for per_entry in 1..=3 {
            for cells in 0..=40 {
                for selected in [false, true] {
                    let marked =
                        entry_rows(&e, per_entry, cells, selected, DOT, GREY, Some(MARK), &OLD);
                    assert_eq!(marked.len(), per_entry);
                    for row in &marked {
                        assert_eq!(text(row).chars().count(), cells, "{cells}: {row:?}");
                        assert!(row.iter().all(|run| run.bg == MARK.bg));
                        assert!(row.iter().all(|run| run.reverse == selected));
                    }
                }
            }
        }
    }

    /// The rows of `e` in `per_entry` rows with `STYLES`, and the mark `mark`.
    fn styled(e: &Entry, per_entry: usize, mark: Option<Mark>) -> Vec<Row> {
        entry_rows(e, per_entry, 29, false, DOT, GREY, mark, &STYLES)
    }

    #[test]
    fn the_default_styles_are_theme_colours_and_a_bold_session() {
        let theme = |name: &str| colour_fromstring(name);
        let session = parse_style(DEFAULT_SESSION_STYLE);
        assert_eq!(
            (session.fg, session.bg, session.attr),
            (theme("themeblue"), 8, BOLD)
        );
        let window = parse_style(DEFAULT_WINDOW_STYLE);
        assert_eq!(
            (window.fg, window.bg, window.attr),
            (theme("themecyan"), 8, 0)
        );
        let branch = parse_style(DEFAULT_BRANCH_STYLE);
        assert_eq!(
            (branch.fg, branch.bg, branch.attr),
            (theme("thememagenta"), 8, 0)
        );
        for style in [session, window, branch] {
            assert_ne!(style.fg & COLOUR_FLAG_THEME, 0);
        }
    }

    #[test]
    fn a_style_text_that_is_default_or_does_not_parse_gives_plain_text() {
        assert_eq!(parse_style("default"), PLAIN);
        assert_eq!(parse_style(""), PLAIN);
        assert_eq!(parse_style("fg=nonsense"), PLAIN);
        assert_eq!(parse_style("fg=red,nonsense"), PLAIN);
        let style = parse_style("fg=red,bg=blue,italics");
        assert_eq!((style.fg, style.bg, style.attr), (1, 4, ITALICS));
    }

    #[test]
    fn the_session_the_window_and_the_place_have_the_colours_of_their_styles() {
        let branch = Some(Place::Branch(b"feat/new-conf".to_vec()));
        let e = entry_in("main", "claude", "github", branch);
        let look = |run: &Run| (run.fg, run.attr);
        let one = styled(&e, 1, None);
        assert_eq!(look(run(&one[0], "main")), (1, BOLD));
        // The agent stays dim, the delimiter and the state stay plain, the dot keeps its colour.
        assert_eq!(look(run(&one[0], "claude")), (8, DIM));
        assert_eq!(look(run(&one[0], " · ")), (8, 0));
        assert_eq!(look(run(&one[0], "idle")), (8, 0));
        assert_eq!(one[0][0].fg, GREY);
        // Two rows: the window and the place are on the second one.
        let two = styled(&e, 2, None);
        assert_eq!(two[0], one[0]);
        assert_eq!(look(run(&two[1], "github")), (2, 0));
        assert_eq!(look(run(&two[1], " · ")), (8, 0));
        assert_eq!(look(run(&two[1], "feat/new-conf")), (3, ITALICS));
        // Three rows: each has its own row.
        let three = styled(&e, 3, None);
        assert_eq!(three[0], two[0]);
        assert_eq!(look(run(&three[1], "github")), (2, 0));
        assert_eq!(look(run(&three[2], "feat/new-conf")), (3, ITALICS));
        // The short path has the style of the branch.
        let dir = Some(Place::Dir(b"~/P/W/j/workDir".to_vec()));
        let e = entry_in("main", "claude", "work", dir);
        assert_eq!(
            look(run(&styled(&e, 2, None)[1], "~/P/W/j/workDir")),
            (3, ITALICS)
        );
        assert_eq!(
            look(run(&styled(&e, 3, None)[2], "~/P/W/j/workDir")),
            (3, ITALICS)
        );
    }

    #[test]
    fn a_style_background_shows_on_an_unmarked_row_only() {
        let styles = EntryStyles {
            session: Style {
                bg: 4,
                ..STYLES.session
            },
            window: Style {
                bg: 5,
                ..STYLES.window
            },
            branch: Style {
                bg: 6,
                ..STYLES.branch
            },
        };
        let branch = Some(Place::Branch(b"feat/new-conf".to_vec()));
        let e = entry_in("main", "claude", "github", branch);
        let rows = |mark| entry_rows(&e, 2, 29, false, DOT, GREY, mark, &styles);
        let plain = rows(None);
        assert_eq!(run(&plain[0], "main").bg, 4);
        assert_eq!(run(&plain[1], "github").bg, 5);
        assert_eq!(run(&plain[1], "feat/new-conf").bg, 6);
        assert_eq!(run(&plain[0], "claude").bg, 8);
        for row in rows(Some(MARK)) {
            assert!(row.iter().all(|run| run.bg == MARK.bg), "{row:?}");
        }
    }

    #[test]
    fn a_marked_row_keeps_the_foreground_of_a_style_and_adds_the_mark() {
        let branch = Some(Place::Branch(b"feat/new-conf".to_vec()));
        let e = entry_in("main", "claude", "github", branch);
        let mark = MARK_UNDERSCORE.attr;
        for per_entry in [2, 3] {
            let rows = styled(&e, per_entry, Some(MARK_UNDERSCORE));
            let (window, branch) = if per_entry == 2 { (1, 1) } else { (1, 2) };
            let a = run(&rows[0], "main");
            assert_eq!((a.fg, a.bg, a.attr), (1, MARK.bg, BOLD | mark));
            let a = run(&rows[window], "github");
            assert_eq!((a.fg, a.bg, a.attr), (2, MARK.bg, mark));
            let a = run(&rows[branch], "feat/new-conf");
            assert_eq!((a.fg, a.bg, a.attr), (3, MARK.bg, ITALICS | mark));
            // The text without a colour has the foreground of the mark.
            let a = run(&rows[0], "claude");
            assert_eq!((a.fg, a.bg, a.attr), (MARK.fg, MARK.bg, DIM | mark));
        }
        // A style whose foreground is the background of the mark, or the default, takes the
        // foreground of the mark.
        let styles = EntryStyles {
            session: Style {
                fg: MARK.bg,
                ..STYLES.session
            },
            window: PLAIN,
            branch: STYLES.branch,
        };
        let rows = entry_rows(&e, 2, 29, false, DOT, GREY, Some(MARK), &styles);
        assert_eq!(run(&rows[0], "main").fg, MARK.fg);
        assert_eq!(run(&rows[1], "github").fg, MARK.fg);
        assert_eq!(run(&rows[1], "feat/new-conf").fg, 3);
    }

    #[test]
    fn a_page_holds_the_rows_after_the_title_divided_by_the_rows_of_an_entry() {
        assert_eq!(
            (per_page(23, 1), per_page(23, 2), per_page(23, 3)),
            (22, 11, 7)
        );
        for per_entry in 1..=3 {
            assert_eq!((per_page(1, per_entry), per_page(0, per_entry)), (0, 0));
        }
        assert_eq!((per_page(3, 3), per_page(4, 3)), (0, 1));
    }

    #[test]
    fn a_row_is_an_entry_with_one_two_or_three_rows_for_each() {
        let at = |row, per_entry| entry_at_row(row, 23, per_entry, 0, 5);
        assert_eq!(
            (at(0, 1), at(1, 1), at(2, 1), at(5, 1)),
            (None, Some(0), Some(1), Some(4))
        );
        assert_eq!((at(6, 1), at(22, 1)), (None, None));
        assert_eq!(
            (at(0, 3), at(1, 3), at(3, 3), at(4, 3)),
            (None, Some(0), Some(0), Some(1))
        );
        assert_eq!((at(15, 3), at(16, 3), at(21, 3)), (Some(4), None, None));
        // 3 rows: 7 entries fit in 22 rows, so the selected entry 9 of 10 is the last of the page.
        assert_eq!(entry_at_row(1, 23, 3, 9, 10), Some(3));
        assert_eq!(entry_at_row(21, 23, 3, 9, 10), Some(9));
        // With one row an entry that was on the second row of the page is on the first one now.
        assert_eq!(entry_at_row(1, 7, 1, 9, 10), Some(4));
        assert_eq!(entry_at_row(6, 7, 1, 9, 10), Some(9));
    }

    #[test]
    fn the_characters_of_the_scroll_bar_are_one_cell_wide() {
        for ch in ['▲', '▼', '┃', '│'] {
            assert_eq!(char_width(ch), 1, "{ch}");
        }
    }

    /// The scroll bar as a string.
    fn bar(len: usize, first: usize, page: usize, track: usize) -> String {
        scrollbar(len, first, page, track).into_iter().collect()
    }

    #[test]
    fn the_scroll_bar_is_plain_when_all_agents_fit() {
        assert_eq!(bar(5, 0, 5, 6), "││││││");
        assert_eq!(bar(3, 0, 5, 4), "││││");
        assert_eq!(bar(0, 0, 5, 3), "│││");
    }

    #[test]
    fn the_first_page_has_no_up_arrow_and_the_thumb_at_the_top() {
        assert_eq!(bar(10, 0, 5, 7), "│┃┃┃││▼");
        assert_eq!(bar(100, 0, 10, 12), "│┃│││││││││▼");
    }

    #[test]
    fn the_last_page_has_no_down_arrow_and_the_thumb_at_the_bottom() {
        assert_eq!(bar(10, 5, 5, 7), "▲││┃┃┃│");
        assert_eq!(bar(100, 90, 10, 12), "▲│││││││││┃│");
        // The thumb of the last page touches the bottom for each size of the list.
        for len in 4..60 {
            for page in 1..len {
                for track in 3..30 {
                    let b = scrollbar(len, len - page, page, track);
                    assert_eq!(b[track - 1], '│');
                    assert_eq!(b[track - 2], '┃', "{len} {page} {track}: {b:?}");
                    assert_eq!(
                        scrollbar(len, 0, page, track)[1],
                        '┃',
                        "{len} {page} {track}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_middle_page_has_both_arrows() {
        assert_eq!(bar(10, 3, 5, 7), "▲││┃┃┃▼");
        assert_eq!(bar(10, 1, 5, 7), "▲│┃┃┃│▼");
    }

    #[test]
    fn the_thumb_has_one_cell_in_a_list_that_is_much_longer_than_the_track() {
        assert_eq!(bar(1000, 500, 5, 8), "▲│││┃││▼");
        for first in 0..=995 {
            let thumb = scrollbar(1000, first, 5, 8)
                .iter()
                .filter(|&&c| c == '┃')
                .count();
            assert_eq!(thumb, 1, "{first}");
        }
    }

    #[test]
    fn a_track_of_one_or_two_cells_has_only_the_arrows() {
        assert_eq!(bar(10, 0, 5, 1), "▼");
        assert_eq!(bar(10, 3, 5, 1), "▼");
        assert_eq!(bar(10, 5, 5, 1), "▲");
        assert_eq!(bar(10, 0, 5, 2), "│▼");
        assert_eq!(bar(10, 3, 5, 2), "▲▼");
        assert_eq!(bar(10, 5, 5, 2), "▲│");
        assert_eq!(bar(10, 0, 5, 0), "");
        // The smallest track with a thumb.
        assert_eq!(bar(10, 3, 5, 3), "▲┃▼");
    }

    #[test]
    fn the_thumb_stays_in_the_inner_track_and_moves_down_with_the_page() {
        for len in 2..40 {
            for page in 0..len {
                for track in 0..20 {
                    let mut last_start = 0;
                    for first in 0..=len - page {
                        let b = scrollbar(len, first, page, track);
                        assert_eq!(b.len(), track);
                        if track >= 3 {
                            let thumb: Vec<usize> = (0..track).filter(|&i| b[i] == '┃').collect();
                            assert!(!thumb.is_empty(), "{len} {page} {track} {first}");
                            assert!(thumb[0] >= 1 && thumb[thumb.len() - 1] <= track - 2);
                            assert!(thumb.windows(2).all(|w| w[1] == w[0] + 1));
                            assert!(thumb[0] >= last_start);
                            last_start = thumb[0];
                        }
                    }
                }
            }
        }
    }
}
