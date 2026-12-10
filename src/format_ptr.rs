//! The pointer side of the formats: the functions that old code calls with raw pointers, and the
//! reads of objects that are still C-shaped (a pane argv, the global options, the terminal of a
//! client). `format.rs` has no unsafe code: it calls the safe functions of this file, which hold
//! the reason that each read is sound. The file goes when the callers of the pointer functions and
//! the objects that they read are rewritten.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ptr::NonNull;

use crate::client_fields;
use crate::libc::{getuid, ispunct};
use crate::options_::*;
use crate::*;

/// The time of the monotonic clock in milliseconds (the clock of the time limit and of the cycle).
pub(crate) fn format_clock() -> u64 {
    // SAFETY: get_timer has no precondition.
    unsafe { get_timer() }
}

/// The user ID of the server.
pub(crate) fn current_uid() -> uid_t {
    // SAFETY: getuid has no precondition and cannot fail.
    unsafe { getuid() }
}

/// Is the byte punctuation (`ispunct` of the C locale)?
pub(crate) fn is_punct(c: u8) -> bool {
    // SAFETY: ispunct takes any value of an unsigned char.
    unsafe { ispunct(i32::from(c)) != 0 }
}

/// The path of the socket of the server, or none if it is not set.
pub(crate) fn socket_path() -> Option<Vec<u8>> {
    // SAFETY: SOCKET_PATH is set once at start, before the server runs any format, and then it is
    // a C string that is never freed.
    unsafe { cstr_bytes(SOCKET_PATH) }.map(<[u8]>::to_vec)
}

/// Call a function of a key that reads the tree through a pointer (the functions of copy mode and
/// of other files that have not moved to the safe form). Such a function only reads the tree.
pub(crate) fn call_raw(cb: format_cb, ft: &format_tree) -> format_table_type {
    // SAFETY: the function only reads the tree, as the comment of `FormatCb` says, and the tree
    // lives for the call.
    unsafe { cb(std::ptr::from_ref(ft).cast_mut()) }
}

/// Run `f` on the screen of a pane: its base screen, or the screen of its first mode. It gives
/// none if the pane has no screen yet.
pub(crate) fn with_pane_screen<R>(wp: &window_pane, f: impl FnOnce(&screen) -> R) -> Option<R> {
    if wp.screen.is_null() {
        return None;
    }
    // SAFETY: the screen of a pane is its base screen or the screen of its first mode, and the
    // pane keeps both while it is in the table.
    Some(f(unsafe { &*wp.screen }))
}

/// The default colour of a pane, from `pick` (the foreground or the background of its default
/// cell). It gives none if the pane is not in the table.
pub(crate) fn pane_default_colour(wp: PaneId, pick: fn(&grid_cell) -> i32) -> Option<i32> {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return None;
    }
    let mut gc = MaybeUninit::<grid_cell>::uninit();
    // SAFETY: the pane is in the table, and the call writes the whole cell. It runs outside any
    // scope of the table, as it can change the pane (a style that has changed).
    Some(unsafe {
        tty_default_colours(gc.as_mut_ptr(), wp, null_mut());
        pick(gc.assume_init_ref())
    })
}

/// The command of a pane as a line (`cmd_stringify_argv`).
pub(crate) fn pane_start_command(wp: &window_pane) -> String {
    // SAFETY: argv has argc strings that each end with a NUL, and the pane keeps them until it is
    // freed.
    unsafe { cmd_stringify_argv(wp.argc, wp.argv) }
}

/// The arguments of the command of a pane (none if it has none).
pub(crate) fn pane_argv(wp: &window_pane) -> Vec<Vec<u8>> {
    if wp.argc <= 0 || wp.argv.is_null() {
        return Vec::new();
    }
    (0..wp.argc as usize)
        // SAFETY: argv has argc strings that each end with a NUL, and the pane keeps them until it
        // is freed.
        .map(|i| unsafe { CStr::from_ptr((*wp.argv.add(i)).cast()).to_bytes().to_vec() })
        .collect()
}

/// The working directory that a pane started in, or none if it has none.
pub(crate) fn pane_start_path(wp: &window_pane) -> Option<Vec<u8>> {
    if wp.cwd.is_null() {
        return None;
    }
    // SAFETY: the working directory of a pane is a C string that the pane keeps until it is freed.
    Some(unsafe { CStr::from_ptr(wp.cwd.cast()) }.to_bytes().to_vec())
}

/// The shell of a pane, or none if it has none.
pub(crate) fn pane_shell(wp: &window_pane) -> Option<Vec<u8>> {
    if wp.shell.is_null() {
        return None;
    }
    // SAFETY: the shell of a pane is a C string that the pane keeps until it is freed.
    Some(
        unsafe { CStr::from_ptr(wp.shell.cast()) }
            .to_bytes()
            .to_vec(),
    )
}

/// The name of the process that runs in a pane, or nothing if it is not known.
pub(crate) fn process_name(fd: i32, tty: [u8; TTY_NAME_MAX]) -> Vec<u8> {
    // SAFETY: the function gives null or a string that it allocated, and that is freed here. The
    // name of the terminal is a C string: it is the copy of the field of a pane.
    unsafe {
        let p = osdep_get_name(fd, tty.as_ptr());
        let name = (!p.is_null()).then(|| CStr::from_ptr(p.cast()).to_bytes().to_vec());
        free_(p);
        name.unwrap_or_default()
    }
}

/// The working directory of the process that runs in a pane, or none.
pub(crate) fn process_cwd(fd: i32) -> Option<Vec<u8>> {
    // SAFETY: the function gives null or a C string in a buffer that stays until the next call,
    // and the string is copied here.
    unsafe {
        let cwd = osdep_get_cwd(fd);
        (!cwd.is_null()).then(|| CStr::from_ptr(cwd.cast()).to_bytes().to_vec())
    }
}

/// The flags of a pane as text (`window_pane_printable_flags`), or none if the pane is not in the
/// table.
pub(crate) fn pane_printable_flags(wp: PaneId) -> Option<String> {
    let wp = pane_ptr_any(wp);
    // SAFETY: the pointer is the one of a pane in the table, and nothing here frees an object.
    (!wp.is_null()).then(|| unsafe { window_pane_printable_flags(wp) })
}

/// The number of modes of a pane, or none if the pane is not in the table.
pub(crate) fn pane_mode_count(wp: PaneId) -> Option<u32> {
    let wp = pane_ptr_any(wp);
    // SAFETY: as `pane_printable_flags`.
    (!wp.is_null()).then(|| unsafe { window_pane_mode_count(wp) })
}

/// The name of the first mode of a pane, or none if the pane has no mode or is not in the table.
pub(crate) fn pane_mode_name(wp: PaneId) -> Option<&'static str> {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return None;
    }
    // SAFETY: as `pane_printable_flags`.
    unsafe { window_pane_mode_name(wp) }
}

/// The place of a pane in the stack of the panes of its window, or none if the pane is not in the
/// table or in no stack.
pub(crate) fn pane_zindex(wp: PaneId) -> Option<u32> {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return None;
    }
    let mut idx = 0;
    // SAFETY: as `pane_printable_flags`, and `idx` is a valid place for the result.
    (unsafe { window_pane_zindex(wp, &raw mut idx) } == 0).then_some(idx)
}

/// The word at a place of a pane in a mode of copy mode (`window_copy_get_word`), or none if the
/// pane is not live.
pub(crate) fn copy_word(wp: PaneId, x: u32, y: u32) -> Option<Vec<u8>> {
    let wp = pane_ptr(wp);
    // SAFETY: the pointer is the one of a live pane that has a mode that is not the plain mode.
    // The copy mode function reads the pane and its mode data only.
    (!wp.is_null()).then(|| unsafe { window_copy_get_word(wp, x, y) })
}

/// The hyperlink at a place of a pane in copy mode, or none (`window_copy_get_hyperlink`).
pub(crate) fn copy_hyperlink(wp: PaneId, x: u32, y: u32) -> Option<Vec<u8>> {
    let wp = pane_ptr(wp);
    if wp.is_null() {
        return None;
    }
    // SAFETY: as `copy_word`.
    unsafe { window_copy_get_hyperlink(wp, x, y) }
}

/// The line at a place of a pane in copy mode (`window_copy_get_line`), or none if the pane is not
/// live.
pub(crate) fn copy_line(wp: PaneId, y: u32) -> Option<Vec<u8>> {
    let wp = pane_ptr(wp);
    // SAFETY: as `copy_word`.
    (!wp.is_null()).then(|| unsafe { window_copy_get_line(wp, y) })
}

/// Add the keys of the first mode of a pane to a tree (`window_pane_mode_formats`). Nothing
/// happens if the pane is not in the table.
pub(crate) fn pane_mode_formats(wp: PaneId, ft: &mut format_tree) {
    let pane = pane_ptr_any(wp);
    if pane.is_null() {
        return;
    }
    // SAFETY: the pointer is the one of a pane in the table, and the tree is valid. The mode adds
    // keys through the pointer of the tree, and the caller does not use the tree until the call
    // returns.
    unsafe { window_pane_mode_formats(pane, ft) };
}

/// The flags of a winlink as text (`window_printable_flags`), or none if the winlink is not in
/// the table.
pub(crate) fn winlink_printable_flags(wl: WinlinkId, escape: i32) -> Option<String> {
    let wl = winlink_ptr(wl);
    // SAFETY: the pointer is the one of a winlink in the table, and nothing here frees an object.
    (!wl.is_null()).then(|| unsafe { window_printable_flags(wl, escape) })
}

/// Is the winlink the first one (`first`) or the last one of its session? None if the winlink is
/// not in the table.
pub(crate) fn winlink_is_end(wl: WinlinkId, first: bool) -> Option<bool> {
    let wlp = winlink_ptr(wl);
    if wlp.is_null() {
        return None;
    }
    // SAFETY: the pointer is the one of a winlink in the table, and so is its session.
    unsafe {
        let s = (*wlp).session;
        Some(
            wlp == if first {
                session_winlink_first(s)
            } else {
                session_winlink_last(s)
            },
        )
    }
}

/// The number of sessions in the group of a session, and the number of clients that are attached
/// to them. None if the session is in no group.
pub(crate) fn session_group_counts(s: SessionId) -> Option<(u32, u32)> {
    let s = session_ptr_any(s);
    // SAFETY: the pointer is null or the one of a session in the table, and so is its group.
    unsafe {
        let sg = session_group_contains(s);
        (!sg.is_null()).then(|| (session_group_count(sg), session_group_attached_count(sg)))
    }
}

/// The number of sessions that have a window: for each group the first session of it counts, and
/// each session that is in no group.
pub(crate) fn window_linked_sessions_count(w: WindowId) -> u32 {
    let w = window_ptr_any(w);
    let mut n: u32 = 0;
    // SAFETY: the pointers are those of the sessions and the groups in the tables, and nothing
    // here frees an object. A group has at least one session.
    unsafe {
        for sg in all_session_groups().map(NonNull::as_ptr) {
            let s = session_group_first(sg);
            if winlink_find_by_window(&raw mut (*s).windows, w).is_some() {
                n += 1;
            }
        }
        for s in all_sessions().map(NonNull::as_ptr) {
            if !session_group_contains(s).is_null() {
                continue;
            }
            if winlink_find_by_window(&raw mut (*s).windows, w).is_some() {
                n += 1;
            }
        }
    }
    n
}

/// The flags for the layout of a window that a client asks for (`layout_client_flags`).
pub(crate) fn layout_flags(c: Option<ClientId>) -> i32 {
    let c = c.map_or(null_mut(), client_ptr_any);
    // SAFETY: the pointer is null or the one of a client in the table.
    unsafe { layout_client_flags(c) }
}

/// The paste buffer with an order, as a pointer: a buffer is boxed, so the pointer stays valid
/// until the store frees the buffer.
fn paste_buffer_of(order: u32) -> Option<NonNull<paste_buffer>> {
    NonNull::new(paste_buffer_ptr_by_order(order))
}

/// The sample of the data of a paste buffer (`paste_make_sample`), or none if the buffer is gone.
pub(crate) fn paste_sample(order: u32) -> Option<String> {
    let pb = paste_buffer_of(order)?;
    // SAFETY: the buffer is in the store, and nothing here frees a buffer.
    Some(unsafe { paste_make_sample(pb.as_ptr()) })
}

/// The time that a paste buffer was made, or none if the buffer is gone.
pub(crate) fn paste_created(order: u32) -> Option<time_t> {
    let pb = paste_buffer_of(order)?;
    // SAFETY: as `paste_sample`.
    Some(unsafe { paste_buffer_created(pb) })
}

/// The options that a format reads: the options of an object, or the global ones.
#[derive(Clone, Copy)]
pub(crate) enum OptionsSource {
    /// The server options.
    Global,
    GlobalWindow,
    GlobalSession,
    Pane(PaneId),
    Window(WindowId),
    Session(SessionId),
}

impl OptionsSource {
    /// The options, or none if the object is not in its table.
    fn options(self) -> Option<NonNull<options>> {
        let oo = match self {
            // SAFETY: the global options are set up when the server runs, and the statics are not
            // changed while a format expands.
            Self::Global => unsafe { GLOBAL_OPTIONS },
            // SAFETY: as above.
            Self::GlobalWindow => unsafe { GLOBAL_W_OPTIONS },
            // SAFETY: as above.
            Self::GlobalSession => unsafe { GLOBAL_S_OPTIONS },
            Self::Pane(wp) => with_state(|st| st.panes.with_any(wp, window_pane::options_ptr))?,
            Self::Window(w) => with_state(|st| st.windows.with_any(w, window::options_ptr))?,
            Self::Session(s) => with_state(|st| st.sessions.with_any(s, session::options_ptr))?,
        };
        NonNull::new(oo)
    }

    /// The number of an option of these options (`options_get_number`), or none if the object is
    /// not in its table.
    pub(crate) fn number(self, name: &str) -> Option<i64> {
        let oo = self.options()?;
        // SAFETY: the options are those of an object that is in its table, or the global options,
        // and nothing changes them during the read.
        Some(options_get_number___(unsafe { oo.as_ref() }, name))
    }

    /// The bytes of a string option of these options (`options_get_string`), or none if the
    /// object is not in its table.
    pub(crate) fn string(self, name: &str) -> Option<Vec<u8>> {
        let oo = self.options()?;
        // SAFETY: the options are those of an object that is in its table, or the global options,
        // and nothing changes them during the read.
        Some(unsafe { oo.as_ref() }.string(name).to_vec())
    }

    /// Set `gc` to the default cell with the style option `name` of these options on it
    /// (`style_apply`), and give `true`. The style expands its formats with `ft`. It gives `false`
    /// and leaves `gc` as it is if the object is not in its table.
    pub(crate) fn style_apply(self, gc: &mut grid_cell, name: &CStr, ft: &mut FormatTree) -> bool {
        let Some(oo) = self.options() else {
            return false;
        };
        // SAFETY: the options are those of an object that is in its table, or the global options.
        // `style_apply` reads them and the tree, and nothing else uses them during the call.
        unsafe { style_apply(gc, oo.as_ptr(), name.as_ptr().cast(), ft.as_ptr()) };
        true
    }
}

/// The text of an option as a format shows it: the key is the key of an array item or none. The
/// bytes are those of the text, which is not changed to UTF-8.
///
/// # Safety
/// `o` points to a valid option.
unsafe fn option_text(o: *mut options_entry, key: Option<&[u8]>, numeric: i32) -> Vec<u8> {
    // SAFETY: as the caller says. The text is a new C string that is freed after the copy.
    unsafe {
        let text = options_to_string(o, key, numeric);
        let bytes = CStr::from_ptr(text.cast()).to_bytes().to_vec();
        free_(text);
        bytes
    }
}

/// The text of the option that a key names, from the first of the options that has it
/// (`options_parse_get`). The options of an object that is gone are not looked at.
pub(crate) fn find_option_text(sources: &[Option<OptionsSource>], key: &[u8]) -> Option<Vec<u8>> {
    for oo in sources
        .iter()
        .flatten()
        .filter_map(|source| source.options())
    {
        let mut array_key = None;
        // SAFETY: the options are those of an object that is in its table, or the global options,
        // and nothing changes them until the text is copied.
        let o = unsafe { options_parse_get(oo.as_ptr(), key, &mut array_key, 0) };
        if !o.is_null() {
            // SAFETY: the entry is valid.
            return Some(unsafe { option_text(o, array_key.as_deref(), 1) });
        }
    }
    None
}

/// The user options of a window as pairs of name and text, in order. A window that is gone has
/// none.
pub(crate) fn window_user_options(w: WindowId) -> Vec<(Vec<u8>, Vec<u8>)> {
    let Some(oo) = OptionsSource::Window(w).options() else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    // SAFETY: the options belong to a window that is in the table, and nothing changes them while
    // the loop runs.
    unsafe {
        let mut o = options_first(oo.as_ptr());
        while !o.is_null() {
            let oname = options_name_bytes(o);
            if is_user_option_name(oname) {
                pairs.push((oname.to_vec(), option_text(o, None, 1)));
            }
            o = options_next(o);
        }
    }
    pairs
}

/// The items of a loop over options: an item for each option that is not an array or has no item,
/// and one for each item of an array option. The texts are copied, so the options can change while
/// the loop expands. None if the object of the options is gone.
pub(crate) fn loop_option_items(source: OptionsSource) -> Option<Vec<LoopOption>> {
    let oo = source.options()?;
    // SAFETY: the options belong to an object that is in its table, or they are global, and
    // nothing changes them while the items are copied. The entries and the items are valid until
    // the options change.
    Some(unsafe {
        let mut items = Vec::new();
        let mut o = options_first(oo.as_ptr());
        while !o.is_null() {
            let name = until_nul(options_name_bytes(o)).to_vec();
            let oe = options_table_entry(o);
            let is_hook = !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0;
            let is_user = oe.is_null();
            let is_array = options_is_array(o);
            let last_option = options_next(o).is_null();

            let mut count = 0;
            let mut a = options_array_first(o);
            while !a.is_null() {
                count += 1;
                a = options_array_next(a);
            }

            if !is_array || count == 0 {
                items.push(LoopOption {
                    name,
                    key: None,
                    text: option_text(o, None, 0),
                    is_hook,
                    is_user,
                    is_array,
                    first: is_array,
                    last: is_array,
                    count,
                    last_item: last_option,
                });
            } else {
                let mut a = options_array_first(o);
                while !a.is_null() {
                    let key = options_array_item_key(a);
                    let next = options_array_next(a);
                    items.push(LoopOption {
                        name: name.clone(),
                        key: Some(key.to_vec()),
                        text: option_text(o, Some(key), 0),
                        is_hook,
                        is_user,
                        is_array: true,
                        first: a == options_array_first(o),
                        last: next.is_null(),
                        count,
                        last_item: next.is_null() && last_option,
                    });
                    a = next;
                }
            }
            o = options_next(o);
        }
        items
    })
}

/// The variables of the environment of a client, or none if the client has none or is gone.
pub(crate) fn client_environ_items(c: ClientId) -> Option<Vec<LoopEnviron>> {
    let env = client_fields::with_client(c, |c| c.environ)?;
    // SAFETY: the environment of a client is made with the client and freed with it, and the
    // client is in the table. Nothing changes the environment while it is copied.
    unsafe { env.as_ref() }.map(format_loop_environ_items)
}

/// The `I` modifiers: look up a capability or a feature of the terminal of a client, or a variable
/// of the environment of the client.
pub(crate) fn client_term_info(c: ClientId, flags: format_modifiers, name: &[u8]) -> Vec<u8> {
    let info = client_fields::with_client(c, |c| (c.tty.term, c.flags, c.environ));
    let Some((term, _, client_env)) = info.filter(|(term, client_flags, _)| {
        !term.is_null() && !client_flags.intersects(CLIENT_UNATTACHEDFLAGS)
    }) else {
        return Vec::new();
    };

    let name_text = String::from_utf8_lossy(name);
    let mut value = Vec::new();
    if flags.intersects(format_modifiers::FORMAT_CLIENT_TERMCAP) {
        // SAFETY: the terminal of a client that has one lives as long as the client.
        value = format_bool_text(unsafe { tty_term_has_name(term, &name_text) });
    }
    if flags.intersects(format_modifiers::FORMAT_CLIENT_TERMFEAT) {
        // SAFETY: as above.
        value = format_bool_text(unsafe { tty_feature_present(term, &name_text) });
    }
    if flags.intersects(format_modifiers::FORMAT_CLIENT_ENVIRON) {
        // SAFETY: the environment of a client lives as long as the client, and nothing changes it
        // while the value is copied.
        value = unsafe { client_env.as_ref() }
            .and_then(|env| env.find(name))
            .and_then(EnvironEntry::value)
            .map_or_else(Vec::new, <[u8]>::to_vec);
    }
    value
}

/// The escape sequence for a colour on the terminal of a client (`colour_toescape`).
pub(crate) fn colour_escape(c: Option<ClientId>, colour: i32, bg: bool) -> Option<String> {
    let c = c.map_or(null_mut(), client_ptr_any);
    // SAFETY: the pointer is null or the one of a client in the table.
    unsafe { colour_toescape(c, colour, bg) }
}

/// Callback for the cycle timer: redraw the status line (`arg` has the ID of the client in the
/// bits, see `id_bits`). A client that is gone is not changed.
extern "C-unwind" fn format_cycle_callback(_fd: i32, _events: i16, arg: *mut c_void) {
    with_state(|st| {
        st.clients.with_mut_any(id_from_bits(arg), |c| {
            if c.message_string.is_none() && c.prompt.is_null() {
                c.flags |= client_flag::REDRAWSTATUS;
            }
        })
    });
}

/// Arm the cycle timer of a client to redraw the status line if it is not already.
pub(crate) fn cycle_start_timer(c: ClientId) {
    let tv = libc::timeval {
        tv_sec: (FORMAT_CYCLE_PERIOD / 1000) as libc::time_t,
        tv_usec: ((FORMAT_CYCLE_PERIOD % 1000) * 1000) as libc::suseconds_t,
    };

    with_state(|st| {
        st.clients.with_mut_any(c, |cl| {
            if !cl.cycle_timer.initialized() {
                cl.cycle_timer.set(format_cycle_callback, id_bits(c));
            }
            if !cl.cycle_timer.pending() {
                cl.cycle_timer.add(Some(&tv));
            }
        })
    });
}

/// Return the pane of a tree (adapter for the old code that has a tree pointer).
///
/// # Safety
/// `ft` is a valid tree.
pub unsafe fn format_get_pane(ft: *mut format_tree) -> *mut window_pane {
    // SAFETY: as the caller says.
    unsafe { (*ft).wp_ptr() }
}

/// Make a tree (adapter for the callers that hold pointers).
///
/// # Safety
/// `c` is null or points to a live or closed client, and `item` is null or points to an item in
/// the table.
pub unsafe fn format_create(
    c: *mut client,
    item: *mut cmdq_item,
    tag: i32,
    flags: format_flags,
) -> *mut format_tree {
    // SAFETY: as the caller says.
    let (c, item) = unsafe {
        (
            (!c.is_null()).then(|| client_id_of(c)),
            (!item.is_null()).then(|| cmdq_item_id_of(item)),
        )
    };
    format_create_ids(c, item, tag, flags)
}

/// Free a tree (adapter for the callers that hold pointers): the drop gives the reference of the
/// client back.
///
/// # Safety
/// `ft` is a tree that `format_create` gave, and the caller does not use it after the call. The
/// call is not in a scope of a table.
pub unsafe fn format_free(ft: *mut format_tree) {
    // SAFETY: as the caller says.
    drop(unsafe { Box::from_raw(ft) });
}

/// Write the formats of a tree to the log (adapter for the callers that hold a pointer).
///
/// # Safety
/// `ft` is a valid tree, and `prefix` is a C string.
pub unsafe fn format_log_debug(ft: *mut format_tree, prefix: *const u8) {
    if log_get_level() == 0 {
        return;
    }
    // SAFETY: as the caller says.
    unsafe {
        (*ft).each(|key, value| {
            log_debug!(
                "{}: {}={}",
                _s(prefix),
                String::from_utf8_lossy(key),
                String::from_utf8_lossy(value)
            );
        });
    }
}

/// Add a key-value pair (adapter for the macro `format_add!` of the callers that hold a pointer).
///
/// # Safety
/// `ft` is a valid tree.
pub unsafe fn format_add_(ft: *mut format_tree, key: &str, args: std::fmt::Arguments) {
    let value = args.to_string().into_bytes();
    // SAFETY: as the caller says.
    unsafe { (*ft).set_entry(key.as_bytes(), format_entry::from_vec(value)) };
}

/// Add a key and function (adapter for the callers that hold a pointer).
///
/// # Safety
/// `ft` is a valid tree, and `key` is a C string.
pub unsafe fn format_add_cb(ft: *mut format_tree, key: *const u8, cb: format_cb) {
    // SAFETY: as the caller says.
    unsafe {
        let key = CStr::from_ptr(key.cast()).to_bytes();
        (*ft).set_entry(key, format_entry::from_cb(FormatCb::Raw(cb)));
    }
}

/// Is this true? (adapter for the callers that hold a C string)
///
/// # Safety
/// `s` is null or a C string.
pub unsafe fn format_true(s: *const u8) -> bool {
    // SAFETY: as the caller says; the second byte is read only if the first is not NUL.
    unsafe { !s.is_null() && *s != b'\0' && (*s != b'0' || *s.add(1) != b'\0') }
}

/// Expand the keys in a template, passing through `strftime` first (adapter for the callers that
/// hold C strings).
///
/// # Safety
/// `ft` is a valid tree, and `fmt` is a C string.
pub unsafe fn format_expand_time(ft: *mut format_tree, fmt: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let text = format_expand_tree(&*ft, cstr_bytes(fmt).unwrap_or_default(), true);
        xstrdup_bytes(&text).as_ptr()
    }
}

/// Expand keys in a template (adapter for the callers that hold C strings).
///
/// # Safety
/// `ft` is a valid tree, and `fmt` is a C string.
pub unsafe fn format_expand(ft: *mut format_tree, fmt: *const u8) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe {
        let text = format_expand_tree(&*ft, cstr_bytes(fmt).unwrap_or_default(), false);
        xstrdup_bytes(&text).as_ptr()
    }
}

/// Expand a single string.
pub unsafe fn format_single(
    item: *mut cmdq_item,
    fmt: &str,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut u8 {
    // SAFETY: as the caller of the function says: the pointers are null or those of live objects.
    unsafe {
        let fmt = CString::new(fmt).unwrap(); // TODO shim to not have to rewrite
        // format_expand now, remove later
        format_single_cstr(item, fmt.as_ptr().cast(), c, s, wl, wp)
    }
}

/// Expand a single C string. The bytes that are not valid UTF-8 stay as they are.
pub unsafe fn format_single_cstr(
    item: *mut cmdq_item,
    fmt: *const u8,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut u8 {
    // SAFETY: as the caller says: the pointers are null or those of live objects, and `fmt` is a
    // C string. The tree is made and freed here.
    unsafe {
        let ft = format_create_defaults(item, c, s, wl, wp);
        let expanded: *mut u8 = format_expand(ft, fmt);
        format_free(ft);
        expanded
    }
}

/// Expand a single string using target.
pub unsafe fn format_single_from_target(item: *mut cmdq_item, fmt: *const u8) -> *mut u8 {
    // SAFETY: as the caller says: `item` is an item in the table, and `fmt` is a C string.
    unsafe {
        let tc = cmdq_get_target_client(item);
        let fs = cmdq_get_target(item);

        format_single_cstr(item, fmt, tc, (*fs).s_ptr(), (*fs).wl_ptr(), (*fs).wp_ptr())
    }
}

/// Create and add defaults.
pub unsafe fn format_create_defaults(
    item: *mut cmdq_item,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut format_tree {
    // SAFETY: as the caller says: the pointers are null or those of live objects.
    unsafe {
        let ft = if !item.is_null() {
            format_create(
                cmdq_get_client(item),
                item,
                FORMAT_NONE,
                format_flags::empty(),
            )
        } else {
            format_create(null_mut(), item, FORMAT_NONE, format_flags::empty())
        };
        format_defaults(ft, c, NonNull::new(s), NonNull::new(wl), NonNull::new(wp));
        ft
    }
}

/// Set defaults for any of arguments that are not NULL (adapter for the callers that hold
/// pointers).
///
/// # Safety
/// `ft` is a valid tree. `c`, `s`, `wl` and `wp` are null or point to live or closed objects.
pub unsafe fn format_defaults(
    ft: *mut format_tree,
    c: *mut client,
    s: Option<NonNull<session>>,
    wl: Option<NonNull<winlink>>,
    wp: Option<NonNull<window_pane>>,
) {
    // SAFETY: as the caller says.
    unsafe {
        (*ft).defaults(
            (!c.is_null()).then(|| client_id_of(c)),
            s.map(|s| session_id_of(s.as_ptr())),
            wl.map(|wl| winlink_id_of(wl.as_ptr())),
            wp.map(|wp| pane_id_of(wp.as_ptr())),
        );
    }
}

/// Set default format keys for a window (adapter for the callers that hold pointers).
///
/// # Safety
/// `ft` is a valid tree, and `w` points to a live or closed window.
pub unsafe fn format_defaults_window(ft: *mut format_tree, w: *mut window) {
    // SAFETY: as the caller says.
    unsafe { (*ft).defaults_window(window_id_of(w)) }
}

/// Set default format keys for a window pane (adapter for the callers that hold pointers).
///
/// # Safety
/// `ft` is a valid tree, and `wp` points to a live or closed pane.
pub unsafe fn format_defaults_pane(ft: *mut format_tree, wp: *mut window_pane) {
    // SAFETY: as the caller says.
    unsafe { (*ft).defaults_pane(pane_id_of(wp)) }
}

/// Return word at given coordinates (adapter for the old code that has a pointer).
///
/// # Safety
/// `gd` points to a grid that is valid.
pub unsafe fn format_grid_word(gd: *mut grid, x: u32, y: u32) -> Vec<u8> {
    // SAFETY: as the caller says.
    format_grid_word_of(unsafe { &*gd }, x, y)
}

/// Return line at given coordinates (adapter for the old code that has a pointer).
///
/// # Safety
/// `gd` points to a grid that is valid.
pub unsafe fn format_grid_line(gd: *mut grid, y: u32) -> Vec<u8> {
    // SAFETY: as the caller says.
    format_grid_line_of(unsafe { &*gd }, y)
}

/// Return hyperlink at given coordinates (adapter for the old code that has pointers).
///
/// # Safety
/// `gd` points to a grid that is valid, and `s` to a screen that is valid.
pub unsafe fn format_grid_hyperlink(
    gd: *mut grid,
    x: u32,
    y: u32,
    s: *mut screen,
) -> Option<Vec<u8>> {
    // SAFETY: as the caller says.
    format_grid_hyperlink_of(unsafe { &*gd }, x, y, unsafe { &*s })
}

/// The write context that `format_draw` draws to (adapter for the callers that hold the pointer
/// of a context that is started on the screen of a window, a menu, a prompt, a status line and so
/// on). The context can have a pane or a callback: a write goes where it went before.
pub struct DrawCtx {
    ctx: NonNull<screen_write_ctx>,
}

/// Draw the title of a box of `nx` cells that `screen_write_box` drew at the cursor. It takes the
/// title as bytes: `screen_write_box` takes a `str`, and the bytes of a title that are not UTF-8
/// are data. The cursor stays where it was.
///
/// # Safety
/// `ctx` is a started context, and the box is the one that was drawn at its cursor.
pub unsafe fn screen_write_box_title(
    ctx: *mut screen_write_ctx,
    nx: u32,
    gc: Option<&grid_cell>,
    title: &[u8],
) {
    let mut gc = gc.copied().unwrap_or(GRID_DEFAULT_CELL);
    gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
    gc.flags |= grid_flag::NOPALETTE;
    // SAFETY: as the caller says, the screen of the context is valid.
    unsafe {
        let (cx, cy) = ((*(*ctx).s).cx as i32, (*(*ctx).s).cy as i32);
        screen_write_cursormove(ctx, cx + 2, cy, 0);
        // C `u_int`: for a box of less than 4 columns the width wraps to a huge one, and the whole
        // title is drawn (the screen cuts it at its edge).
        format_draw(ctx, &raw const gc, nx.wrapping_sub(4), title, null_mut(), 0);
        screen_write_cursormove(ctx, cx, cy, 0);
    }
}

impl DrawCtx {
    /// Wrap a context.
    ///
    /// # Safety
    /// `ctx` points to a context that `screen_write_start` (or the pane or callback form) started.
    /// Its screen is valid and has a grid. Nothing else changes the context or its screen while
    /// the value lives.
    pub unsafe fn new(ctx: *mut screen_write_ctx) -> Self {
        Self {
            // SAFETY: the caller gives a pointer to a context, so it is not null.
            ctx: unsafe { NonNull::new_unchecked(ctx) },
        }
    }

    fn screen(&self) -> &screen {
        // SAFETY: the context is started (see `new`), so its screen is valid.
        unsafe { &*self.ctx.as_ref().s }
    }

    /// The column and the line of the cursor of the screen.
    pub fn cursor(&self) -> (u32, u32) {
        let s = self.screen();
        (s.cx, s.cy)
    }

    /// The hyperlinks of the screen.
    pub fn hyperlinks(&self) -> Option<HyperlinksId> {
        self.screen().hyperlinks
    }

    /// Move the cursor (`screen_write_cursormove` with no origin mode).
    pub fn cursormove(&mut self, px: i32, py: i32) {
        // SAFETY: the context is started (see `new`).
        unsafe { screen_write_cursormove(self.ctx.as_ptr(), px, py, 0) };
    }

    /// Copy `nx` by `ny` cells from `src` at (`px`, `py`) to the cursor. `src` is only read.
    pub fn fast_copy(&mut self, src: &mut screen, px: u32, py: u32, nx: u32, ny: u32) {
        src.grid();
        // SAFETY: the context is started (see `new`), and `src` has a grid (checked above).
        unsafe { screen_write_fast_copy(self.ctx.as_ptr(), src, px, py, nx, ny) };
    }

    /// Write a cell at the cursor (`screen_write_cell`).
    pub fn cell(&mut self, gc: &grid_cell) {
        // SAFETY: the context is started (see `new`), and `gc` is a cell.
        unsafe { screen_write_cell(self.ctx.as_ptr(), gc) };
    }

    /// Write the character `ch` with the cell `gc` (`screen_write_putc`).
    pub fn putc(&mut self, gc: &grid_cell, ch: u8) {
        // SAFETY: the context is started (see `new`), and `gc` is a cell.
        unsafe { screen_write_putc(self.ctx.as_ptr(), gc, ch) };
    }

    /// Clear the screen with the background colour `bg` (`screen_write_clearscreen`).
    pub fn clearscreen(&mut self, bg: u32) {
        // SAFETY: the context is started (see `new`).
        unsafe { screen_write_clearscreen(self.ctx.as_ptr(), bg) };
    }

    /// Draw a box of `nx` by `ny` cells at the cursor, with `gc` for its cells (`None` for the
    /// default cell) and a title in its top line (`screen_write_box`). The cursor stays where it
    /// was.
    pub fn box_(
        &self,
        nx: u32,
        ny: u32,
        lines: box_lines,
        gc: Option<&grid_cell>,
        title: Option<&[u8]>,
    ) {
        let ctx = self.ctx.as_ptr();
        // SAFETY: the context is started (see `new`), and `gc` is null or a cell.
        unsafe {
            screen_write_box(
                ctx,
                nx,
                ny,
                lines,
                gc.map_or(null(), std::ptr::from_ref),
                None,
            );
        }
        if let Some(title) = title {
            // SAFETY: the context is started (see `new`), and `gc` is null or a cell.
            unsafe { screen_write_box_title(ctx, nx, gc, title) };
        }
    }

    /// Draw a horizontal line of `nx` cells at the cursor (`screen_write_hline`).
    pub fn hline(
        &mut self,
        nx: u32,
        left: i32,
        right: i32,
        lines: box_lines,
        gc: Option<&grid_cell>,
    ) {
        // SAFETY: the context is started (see `new`), and `gc` is null or a cell.
        unsafe {
            screen_write_hline(
                self.ctx.as_ptr(),
                nx,
                left,
                right,
                lines,
                gc.map_or(null(), std::ptr::from_ref),
            );
        }
    }
}

/// A write context for a screen that is not the screen of a pane (for example the screen of a
/// status line). The context has no pane and no callback, so a write reaches only the screen (see
/// `ScreenWriter`), and the value holds the screen for its whole life (the borrow). The drop stops
/// the context. The value gives a `DrawCtx` that `format_draw_to` draws to.
pub struct ScreenDraw<'a> {
    ctx: NonNull<screen_write_ctx>,
    draw: DrawCtx,
    screen: std::marker::PhantomData<&'a mut screen>,
}

impl<'a> ScreenDraw<'a> {
    /// Start writing to a screen. This panics if the screen has no grid (it is not initialised).
    pub fn start(s: &'a mut screen) -> Self {
        s.grid();
        // SAFETY: all zero bytes are a valid context (`screen_write_init` sets it to zero bytes
        // too).
        let ctx: screen_write_ctx = unsafe { zeroed() };
        let ctx = NonNull::from(Box::leak(Box::new(ctx)));
        // SAFETY: `ctx` is valid for writes. `s` has a grid (checked above), and the value keeps it
        // borrowed until the drop, so nothing else changes or frees it.
        unsafe { screen_write_start(ctx.as_ptr(), s) };
        Self {
            ctx,
            // SAFETY: the context is started, its screen is valid and has a grid, and only this
            // value and its `DrawCtx` use it (the pointer is not given out).
            draw: unsafe { DrawCtx::new(ctx.as_ptr()) },
            screen: std::marker::PhantomData,
        }
    }

    /// The part that draws.
    pub fn draw(&mut self) -> &mut DrawCtx {
        &mut self.draw
    }

    /// The context, for the code that draws through a pointer of it (a prompt). The pointer is
    /// valid until the value drops.
    pub fn ctx_ptr(&self) -> *mut screen_write_ctx {
        self.ctx.as_ptr()
    }
}

impl Drop for ScreenDraw<'_> {
    fn drop(&mut self) {
        // SAFETY: the context is the one that `start` made and started. The box came from
        // `Box::leak` in `start`, and nothing uses the context after this.
        unsafe {
            screen_write_stop(self.ctx.as_ptr());
            drop(Box::from_raw(self.ctx.as_ptr()));
        }
    }
}

/// Draw a format to a screen (adapter for the callers that hold the pointer of a context). The
/// text ends at the first NUL, as a C string does. `srs` is null or gets the ranges.
///
/// # Safety
/// `octx` is a context that was started (see `DrawCtx::new`), `base` points to a cell, and `srs`
/// is null or points to a vector. Nothing else uses them during the call.
pub unsafe fn format_draw(
    octx: *mut screen_write_ctx,
    base: *const grid_cell,
    available: c_uint,
    expanded: &[u8],
    srs: *mut Vec<style_range>,
    default_colours: c_int,
) {
    // SAFETY: as the caller says.
    let (mut out, base, ranges) = unsafe { (DrawCtx::new(octx), &*base, srs.as_mut()) };
    format_draw_to(
        &mut out,
        base,
        available,
        expanded,
        ranges,
        default_colours != 0,
    );
}

/// A format tree with an owner: it is freed when the owner drops it (`format_free`). The tree
/// holds the IDs of the objects that it was made for. The owner holds the pointer of the tree, so
/// that old code can read it (`as_ptr`).
pub struct FormatTree {
    ft: NonNull<format_tree>,
}

impl FormatTree {
    /// A tree for a client and a command queue item (`format_create`). The tree holds a
    /// reference of the client.
    pub fn new(
        client: Option<ClientId>,
        item: Option<CmdqItemId>,
        tag: i32,
        flags: format_flags,
    ) -> Self {
        // An item that is gone is no item.
        let item = item.filter(|&item| !cmdq_item_ptr(item).is_null());
        let ft = format_create_ids(client, item, tag, flags);
        Self {
            // SAFETY: `format_create_ids` gives a new tree.
            ft: unsafe { NonNull::new_unchecked(ft) },
        }
    }

    /// The tree, to change.
    pub(crate) fn tree_mut(&mut self) -> &mut format_tree {
        // SAFETY: the owner holds the only pointer of the tree, and `&mut self` means that no
        // other reference of the tree is live.
        unsafe { self.ft.as_mut() }
    }

    /// A tree for the client and the target of an item, with the defaults of the target
    /// (`format_create_from_target`).
    pub fn from_target(item: CmdqItemId) -> Self {
        if cmdq_item_ptr(item).is_null() {
            // The item is gone: there is no target.
            return Self::new(None, None, FORMAT_NONE, format_flags::empty());
        }
        Self::from_state(
            Some(item),
            cmdq_get_target_client_id(item),
            &cmdq_get_target_id(item),
        )
    }

    /// A tree for the client of an item and the item, with the defaults of a target state
    /// (`format_create_from_state`). `client` is the client of the defaults, which need not be
    /// the client of the item.
    pub fn from_state(
        item: Option<CmdqItemId>,
        client: Option<ClientId>,
        fs: &cmd_find_state,
    ) -> Self {
        let mut ft = Self::new(
            item.and_then(cmdq_get_client_id),
            item,
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(client, fs.s, fs.wl, fs.wp);
        ft
    }

    /// Expand a template with the defaults of a client, a session, a winlink and a pane
    /// (`format_single_cstr`). The template ends at its first NUL byte.
    pub fn single(
        item: Option<CmdqItemId>,
        template: &[u8],
        client: Option<ClientId>,
        session: Option<SessionId>,
        winlink: Option<WinlinkId>,
        pane: Option<PaneId>,
    ) -> Vec<u8> {
        let mut ft = Self::new(
            item.and_then(cmdq_get_client_id),
            item,
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(client, session, winlink, pane);
        ft.expand(template)
    }

    /// The tree for old code that reads the pointer (adapter for the callers of the format
    /// functions). The owner keeps the tree: the caller does not free it.
    pub fn as_ptr(&self) -> *mut format_tree {
        self.ft.as_ptr()
    }

    /// Add a key with a value (`format_add`).
    pub fn add(&mut self, key: &str, value: impl std::fmt::Display) {
        let value = format!("{value}").into_bytes();
        self.tree_mut()
            .set_entry(key.as_bytes(), format_entry::from_vec(value));
    }

    /// Add a key of bytes with a value of bytes: the key can have bytes that are not UTF-8 (the
    /// name of a user option). The key and the value end at their first NUL byte.
    pub(crate) fn put(&mut self, key: &[u8], value: &[u8]) {
        let value = until_nul(value).to_vec();
        self.tree_mut()
            .set_entry(key, format_entry::from_vec(value));
    }

    /// Add a key with a value of bytes (`format_add_cstr`): the bytes that are not UTF-8 stay as
    /// they are. The value ends at its first NUL byte.
    pub fn add_bytes(&mut self, key: &str, value: &[u8]) {
        self.put(key.as_bytes(), value);
    }

    /// Add a key with a time (`format_add_tv`).
    pub fn add_tv(&mut self, key: &str, tv: &timeval) {
        self.tree_mut()
            .set_entry(key.as_bytes(), format_entry::from_time(tv.tv_sec));
    }

    /// Call `cb` with each key and its value (`format_each`).
    pub fn each(&self, cb: impl FnMut(&[u8], &[u8])) {
        self.tree().each(cb);
    }

    /// Add the keys of another tree (`format_merge`).
    pub fn merge(&mut self, from: &FormatTree) {
        self.tree_mut().merge(from.tree());
    }

    /// The tree, to read.
    pub fn tree(&self) -> &format_tree {
        // SAFETY: the owner holds the only pointer of the tree, and it is valid until the drop.
        unsafe { self.ft.as_ref() }
    }

    /// Add the defaults of a client, a session, a winlink and a pane, for those that are given
    /// (`format_defaults`).
    pub fn defaults(
        &mut self,
        client: Option<ClientId>,
        session: Option<SessionId>,
        winlink: Option<WinlinkId>,
        pane: Option<PaneId>,
    ) {
        self.tree_mut().defaults(client, session, winlink, pane);
    }

    /// Add the defaults of the paste buffer of a name (`format_defaults_paste_buffer`): the tree
    /// has no buffer if there is none of that name. The tree finds the buffer by its order, so
    /// the tree has no buffer if the buffer is freed before the tree is.
    pub fn defaults_paste_buffer(&mut self, name: &str) {
        self.tree_mut().pb = with_paste(|store| store.get(name).map(|pb| pb.order));
    }

    /// Expand the keys of a template. The template ends at its first NUL byte, as a C string.
    pub fn expand(&self, template: &[u8]) -> Vec<u8> {
        format_expand_tree(self.tree(), template, false)
    }

    /// Expand the keys of a template, and then the time formats of the result
    /// (`format_expand_time`). The template ends at its first NUL byte, as a C string.
    pub fn expand_time(&self, template: &[u8]) -> Vec<u8> {
        format_expand_tree(self.tree(), template, true)
    }
}

impl Drop for FormatTree {
    fn drop(&mut self) {
        // SAFETY: the owner holds the only pointer that frees the tree.
        unsafe { format_free(self.ft.as_ptr()) }
    }
}

#[cfg(test)]
mod client_not_identified_tests {
    use super::*;

    /// The name, terminal name and tty of a client that has not sent its identify messages yet
    /// are not set: the formats for them have no value, not the text "(null)".
    #[test]
    fn a_client_that_is_not_identified_has_no_name_terminal_or_tty() {
        // SAFETY: an all-zero client is a valid blank client; the callbacks only read it.
        unsafe {
            let mut c: Box<client> = Box::new(zeroed());
            // The tree holds the client by its ID: the client is in the table.
            let id = client_id_of(&raw const *c);
            with_state(|st| st.clients.insert_raw(id, NonNull::from(&mut *c)));
            let ft = format_create(null_mut(), null_mut(), 0, format_flags::empty());
            (*ft).c = Some(id);
            assert!(matches!(
                format_cb_client_name(&*ft),
                format_table_type::None
            ));
            assert!(matches!(
                format_cb_client_termname(&*ft),
                format_table_type::None
            ));
            assert!(matches!(
                format_cb_client_tty(&*ft),
                format_table_type::None
            ));

            c.name = c!("main").cast();
            c.term_name = xstrdup(c!("xterm")).as_ptr();
            c.ttyname = xstrdup(c!("/dev/pts/9")).as_ptr();
            assert!(
                matches!(format_cb_client_name(&*ft), format_table_type::String(s) if s == "main")
            );
            assert!(
                matches!(format_cb_client_termname(&*ft), format_table_type::String(s) if s == "xterm")
            );
            assert!(
                matches!(format_cb_client_tty(&*ft), format_table_type::String(s) if s == "/dev/pts/9")
            );
            free_(c.term_name);
            free_(c.ttyname);
            format_free(ft);
            with_state(|st| st.clients.remove_raw(id));
        }
    }
}

#[cfg(test)]
mod skip_tests {
    use super::*;

    fn skip(s: &[u8], end: &[u8]) -> Option<usize> {
        format_skip_bytes(s, end)
    }

    // The end is the first byte of the set that is not inside #{...} and not escaped with #.
    #[test]
    fn skip_to_the_end_byte() {
        assert_eq!(skip(b"abc]def", b"]"), Some(3));
        assert_eq!(skip(b"abc", b"]"), None);
        assert_eq!(skip(b"", b"]"), None);
        assert_eq!(skip(b"a]b", b""), None);
        assert_eq!(skip(b"a:b;c", b":;"), Some(1));
        assert_eq!(skip(b"a;b", b":;"), Some(1));
        // A # before a byte that is not one of ,#{}: does not escape it.
        assert_eq!(skip(b"a#]b]", b"]"), Some(2));
        assert_eq!(skip(b"a#", b"]"), None);
        // A # before one of ,#{}: escapes it (also a } that no #{ opened).
        assert_eq!(skip(b"a#,b,", b","), Some(4));
        assert_eq!(skip(b"a##,", b","), Some(3));
        assert_eq!(skip(b"#}]", b"]"), Some(2));
    }

    #[test]
    fn skip_does_not_stop_inside_brackets() {
        // The text ends at the first NUL.
        assert_eq!(format_skip_bytes(b"a\0]", b"]"), None);
        assert_eq!(format_skip_bytes(b"a]\0", b"]\0,"), Some(1));
        assert_eq!(skip(b"#{a,b},c", b","), Some(6));
        assert_eq!(skip(b"x#{y]z}]", b"]"), Some(7));
        assert_eq!(skip(b"#{a,b", b","), None);
        // A } with no #{ before it keeps the count below zero: the end is not found.
        assert_eq!(skip(b"}x,", b","), None);
    }
}

#[cfg(test)]
mod draw_tests {
    use super::*;
    use crate::options_::{options_create, options_default};

    /// What `format_draw` draws on a line of `sx` cells: the first byte of each cell.
    fn drawn(text: &[u8], sx: u32, available: u32) -> Vec<u8> {
        // `format_draw` makes screens, and a new screen reads the global server options.
        static OPTIONS: std::sync::Once = std::sync::Once::new();
        OPTIONS.call_once(|| {
            // SAFETY: nothing else sets the global options in the tests; `options_default` gets
            // entries of the table, which lives as long as the process.
            unsafe {
                GLOBAL_OPTIONS = options_create(null_mut());
                for oe in &OPTIONS_TABLE {
                    if oe.scope & OPTIONS_TABLE_SERVER != 0 {
                        options_default(GLOBAL_OPTIONS, oe);
                    }
                }
            }
        });
        // SAFETY: all zero bytes are a valid screen (as in screen_write.rs), and its grid is set
        // before it is read; the context has no pane, so nothing is written to a terminal.
        unsafe {
            let mut s: screen = zeroed();
            s.grid = Some(grid_create(sx, 1, 0));
            let mut ctx: screen_write_ctx = zeroed();
            ctx.s = &raw mut s;
            format_draw(
                &raw mut ctx,
                &GRID_DEFAULT_CELL,
                available,
                text,
                null_mut(),
                0,
            );
            (0..sx)
                .map(|x| grid_get_cell(&*screen_grid(&raw const s), x, 0).data.data[0])
                .collect()
        }
    }

    #[test]
    fn a_text_is_drawn_to_the_width_that_is_given() {
        assert_eq!(drawn(b"abc", 6, 6), b"abc   ");
        assert_eq!(drawn(b"abc", 6, 2), b"ab    ");
        assert_eq!(drawn(b"#[fg=red]ab#[default]c", 6, 6), b"abc   ");
        assert_eq!(drawn(b"a##b", 6, 6), b"a#b   ");
    }

    #[test]
    fn a_text_is_drawn_to_the_first_nul() {
        assert_eq!(drawn(b"ab\0cd", 6, 6), b"ab    ");
        assert_eq!(drawn(b"\0ab", 6, 6), b"      ");
    }
}
