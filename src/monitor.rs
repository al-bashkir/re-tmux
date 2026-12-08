// Copyright (c) 2026 Nicholas Marriott <nicm@users.sourceforge.net>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
use crate::*;

/// Subscription pane.
#[repr(C)]
struct monitor_pane {
    pane: u32,
    idx: u32,
    last: *mut u8,
    generation: u32,

    entry: rb_entry<monitor_pane>,
}
type monitor_panes = rb_head<monitor_pane>;

/// Subscription window.
#[repr(C)]
struct monitor_window {
    window: u32,
    idx: u32,
    last: *mut u8,
    generation: u32,

    entry: rb_entry<monitor_window>,
}
type monitor_windows = rb_head<monitor_window>;

/// Subscription.
#[repr(C)]
struct monitor_item {
    name: *mut u8,
    format: *mut u8,

    type_: monitor_type,
    id: u32,
    flags: u32,

    last: *mut u8,
    panes: monitor_panes,
    windows: monitor_windows,

    fire_count: u32,
    fire_time: time_t,

    entry: rb_entry<monitor_item>,
}
type monitor_items = rb_head<monitor_item>;

/// Monitored subscription set.
#[repr(C)]
pub struct monitor_set {
    client: *mut client,
    session: *mut session,
    cb: monitor_cb,
    data: *mut c_void,

    items: monitor_items,
    timer: event,
    generation: u32,
}

/// Get the session for this monitor set.
unsafe fn monitor_get_session(ms: *mut monitor_set) -> *mut session {
    unsafe {
        if !(*ms).client.is_null() {
            return (*(*ms).client).session;
        }
        let s = (*ms).session;
        if s.is_null() {
            return all_sessions().next().map_or(null_mut(), NonNull::as_ptr);
        }
        // The set holds a reference, so the session can be dead but not freed.
        if session_find_by_id((*s).id).map(NonNull::as_ptr) != Some(s) {
            return null_mut();
        }
        s
    }
}

/// Create a format tree for a subscription. A subscription is checked by the server, not for a
/// command, so it must not start jobs.
unsafe fn monitor_create_formats(
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut format_tree {
    unsafe {
        let ft = format_create(null_mut(), null_mut(), 0, format_flags::FORMAT_NOJOBS);
        format_defaults(ft, c, NonNull::new(s), NonNull::new(wl), NonNull::new(wp));
        ft
    }
}

/// Compare subscriptions.
fn monitor_item_cmp(m1: &monitor_item, m2: &monitor_item) -> cmp::Ordering {
    unsafe { i32_to_ordering(libc::strcmp(m1.name, m2.name)) }
}
RB_GENERATE!(
    monitor_items,
    monitor_item,
    entry,
    discr_entry,
    monitor_item_cmp
);

/// Compare subscription panes.
fn monitor_pane_cmp(mp1: &monitor_pane, mp2: &monitor_pane) -> cmp::Ordering {
    mp1.pane.cmp(&mp2.pane).then_with(|| mp1.idx.cmp(&mp2.idx))
}
RB_GENERATE!(
    monitor_panes,
    monitor_pane,
    entry,
    discr_entry,
    monitor_pane_cmp
);

/// Compare subscription windows.
fn monitor_window_cmp(mw1: &monitor_window, mw2: &monitor_window) -> cmp::Ordering {
    mw1.window
        .cmp(&mw2.window)
        .then_with(|| mw1.idx.cmp(&mw2.idx))
}
RB_GENERATE!(
    monitor_windows,
    monitor_window,
    entry,
    discr_entry,
    monitor_window_cmp
);

/// Free a subscription.
unsafe fn monitor_free_item(ms: *mut monitor_set, me: *mut monitor_item) {
    unsafe {
        for mp in rb_foreach(&raw mut (*me).panes).map(NonNull::as_ptr) {
            rb_remove(&raw mut (*me).panes, mp);
            free_((*mp).last);
            free_(mp);
        }
        for mw in rb_foreach(&raw mut (*me).windows).map(NonNull::as_ptr) {
            rb_remove(&raw mut (*me).windows, mw);
            free_((*mw).last);
            free_(mw);
        }
        free_((*me).last);

        rb_remove(&raw mut (*ms).items, me);
        free_((*me).name);
        free_((*me).format);
        free_(me);
    }
}

/// Report a changed value.
unsafe fn monitor_report(
    ms: *mut monitor_set,
    me: *mut monitor_item,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    value: *const u8,
    last: *const u8,
) {
    unsafe {
        let mut change = monitor_change {
            name: (*me).name,
            value,
            last,
            c: (*ms).client,
            s,
            wl,
            wp,
        };
        log_debug!(
            "{}: {} changed to {}",
            "monitor_report",
            _s((*me).name),
            _s(value),
        );

        (*me).fire_count = (*me).fire_count.wrapping_add(1);
        (*me).fire_time = current_time();

        ((*ms).cb)(&raw mut change, (*ms).data);
    }
}

/// Check a value against its last value and report if changed. This takes the value.
unsafe fn monitor_check_value(
    ms: *mut monitor_set,
    me: *mut monitor_item,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    value: *mut u8,
    last: *mut *mut u8,
) {
    unsafe {
        if (*last).is_null() {
            *last = value;
            if (*me).flags & MONITOR_NOTIFY_INITIAL != 0
                && ((*me).flags & MONITOR_NOTIFY_TRUE == 0 || format_true(value))
            {
                monitor_report(ms, me, s, wl, wp, value, null());
            }
            return;
        }

        if libc::strcmp(value, *last) == 0 {
            free_(value);
            return;
        }

        if (*me).flags & MONITOR_NOTIFY_TRUE == 0 || format_true(value) {
            monitor_report(ms, me, s, wl, wp, value, *last);
        }
        free_(*last);
        *last = value;
    }
}

/// Check session subscription.
unsafe fn monitor_check_session(ms: *mut monitor_set, me: *mut monitor_item, ft: *mut format_tree) {
    unsafe {
        let s = monitor_get_session(ms);

        let value = format_expand(ft, (*me).format);

        monitor_check_value(
            ms,
            me,
            s,
            null_mut(),
            null_mut(),
            value,
            &raw mut (*me).last,
        );
    }
}

/// Check pane subscription.
unsafe fn monitor_check_pane(ms: *mut monitor_set, me: *mut monitor_item) {
    unsafe {
        let c = (*ms).client;
        let s = monitor_get_session(ms);
        let mut find: monitor_pane = zeroed();

        let wp = window_pane_find_by_id((*me).id);
        if wp.is_null() || (*wp).fd == -1 {
            return;
        }
        let w = (*wp).window;

        for wl in window_winlinks(w).map(NonNull::as_ptr) {
            if (*wl).session != s {
                continue;
            }

            let ft = monitor_create_formats(c, s, wl, wp);
            let value = format_expand(ft, (*me).format);
            format_free(ft);

            find.pane = (*wp).id;
            find.idx = (*wl).idx as u32;
            let mut mp = rb_find(&raw mut (*me).panes, &raw mut find);
            if mp.is_null() {
                mp = xcalloc_::<monitor_pane>(1).as_ptr();
                (*mp).pane = (*wp).id;
                (*mp).idx = (*wl).idx as u32;
                rb_insert(&raw mut (*me).panes, mp);
            }

            monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
        }
    }
}

/// Check one all-panes subscription.
unsafe fn monitor_check_all_panes_one(
    ms: *mut monitor_set,
    me: *mut monitor_item,
    ft: *mut format_tree,
    wl: *mut winlink,
    wp: *mut window_pane,
) {
    unsafe {
        let s = monitor_get_session(ms);
        let mut find: monitor_pane = zeroed();

        let value = format_expand(ft, (*me).format);

        find.pane = (*wp).id;
        find.idx = (*wl).idx as u32;
        let mut mp = rb_find(&raw mut (*me).panes, &raw mut find);
        if mp.is_null() {
            mp = xcalloc_::<monitor_pane>(1).as_ptr();
            (*mp).pane = (*wp).id;
            (*mp).idx = (*wl).idx as u32;
            rb_insert(&raw mut (*me).panes, mp);
        }
        (*mp).generation = (*ms).generation;

        monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
    }
}

/// Remove all-panes entries not seen during the current scan.
unsafe fn monitor_sweep_all_panes(me: *mut monitor_item, generation: u32) {
    unsafe {
        for mp in rb_foreach(&raw mut (*me).panes).map(NonNull::as_ptr) {
            if (*mp).generation == generation {
                continue;
            }
            rb_remove(&raw mut (*me).panes, mp);
            free_((*mp).last);
            free_(mp);
        }
    }
}

/// Check window subscription.
unsafe fn monitor_check_window(ms: *mut monitor_set, me: *mut monitor_item) {
    unsafe {
        let c = (*ms).client;
        let s = monitor_get_session(ms);
        let mut find: monitor_window = zeroed();

        let w = window_find_by_id((*me).id);
        if w.is_null() {
            return;
        }

        for wl in window_winlinks(w).map(NonNull::as_ptr) {
            if (*wl).session != s {
                continue;
            }

            let ft = monitor_create_formats(c, s, wl, null_mut());
            let value = format_expand(ft, (*me).format);
            format_free(ft);

            find.window = (*w).id;
            find.idx = (*wl).idx as u32;
            let mut mw = rb_find(&raw mut (*me).windows, &raw mut find);
            if mw.is_null() {
                mw = xcalloc_::<monitor_window>(1).as_ptr();
                (*mw).window = (*w).id;
                (*mw).idx = (*wl).idx as u32;
                rb_insert(&raw mut (*me).windows, mw);
            }

            monitor_check_value(ms, me, s, wl, null_mut(), value, &raw mut (*mw).last);
        }
    }
}

/// Check one all-windows subscription.
unsafe fn monitor_check_all_windows_one(
    ms: *mut monitor_set,
    me: *mut monitor_item,
    ft: *mut format_tree,
    wl: *mut winlink,
) {
    unsafe {
        let s = monitor_get_session(ms);
        let w = (*wl).window;
        let mut find: monitor_window = zeroed();

        let value = format_expand(ft, (*me).format);

        find.window = (*w).id;
        find.idx = (*wl).idx as u32;
        let mut mw = rb_find(&raw mut (*me).windows, &raw mut find);
        if mw.is_null() {
            mw = xcalloc_::<monitor_window>(1).as_ptr();
            (*mw).window = (*w).id;
            (*mw).idx = (*wl).idx as u32;
            rb_insert(&raw mut (*me).windows, mw);
        }
        (*mw).generation = (*ms).generation;

        monitor_check_value(ms, me, s, wl, null_mut(), value, &raw mut (*mw).last);
    }
}

/// Remove all-windows entries not seen during the current scan.
unsafe fn monitor_sweep_all_windows(me: *mut monitor_item, generation: u32) {
    unsafe {
        for mw in rb_foreach(&raw mut (*me).windows).map(NonNull::as_ptr) {
            if (*mw).generation == generation {
                continue;
            }
            rb_remove(&raw mut (*me).windows, mw);
            free_((*mw).last);
            free_(mw);
        }
    }
}

/// Check session subscriptions.
unsafe fn monitor_check_sessions(ms: *mut monitor_set) {
    unsafe {
        let c = (*ms).client;
        let s = monitor_get_session(ms);

        let ft = monitor_create_formats(c, s, null_mut(), null_mut());
        for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
            if (*me).type_ == monitor_type::MONITOR_SESSION {
                monitor_check_session(ms, me, ft);
            }
        }
        format_free(ft);
    }
}

/// Check pane and window subscriptions.
unsafe fn monitor_check_panes_windows(ms: *mut monitor_set) {
    unsafe {
        for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
            match (*me).type_ {
                monitor_type::MONITOR_PANE => monitor_check_pane(ms, me),
                monitor_type::MONITOR_WINDOW => monitor_check_window(ms, me),
                monitor_type::MONITOR_SESSION
                | monitor_type::MONITOR_ALL_PANES
                | monitor_type::MONITOR_ALL_WINDOWS => (),
            }
        }
    }
}

/// Check all-panes subscriptions.
unsafe fn monitor_check_all_panes(ms: *mut monitor_set) {
    unsafe {
        let c = (*ms).client;
        let s = monitor_get_session(ms);
        if s.is_null() {
            return;
        }

        (*ms).generation = (*ms).generation.wrapping_add(1);
        if (*ms).generation == 0 {
            (*ms).generation = 1;
        }
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            for wp in window_panes((*wl).window).map(NonNull::as_ptr) {
                let ft = monitor_create_formats(c, s, wl, wp);
                for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
                    if (*me).type_ != monitor_type::MONITOR_ALL_PANES {
                        continue;
                    }
                    monitor_check_all_panes_one(ms, me, ft, wl, wp);
                }
                format_free(ft);
            }
        }
        for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
            if (*me).type_ == monitor_type::MONITOR_ALL_PANES {
                monitor_sweep_all_panes(me, (*ms).generation);
            }
        }
    }
}

/// Check all-windows subscriptions.
unsafe fn monitor_check_all_windows(ms: *mut monitor_set) {
    unsafe {
        let c = (*ms).client;
        let s = monitor_get_session(ms);
        if s.is_null() {
            return;
        }

        (*ms).generation = (*ms).generation.wrapping_add(1);
        if (*ms).generation == 0 {
            (*ms).generation = 1;
        }
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            let ft = monitor_create_formats(c, s, wl, null_mut());
            for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
                if (*me).type_ != monitor_type::MONITOR_ALL_WINDOWS {
                    continue;
                }
                monitor_check_all_windows_one(ms, me, ft, wl);
            }
            format_free(ft);
        }
        for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
            if (*me).type_ == monitor_type::MONITOR_ALL_WINDOWS {
                monitor_sweep_all_windows(me, (*ms).generation);
            }
        }
    }
}

/// Check subscriptions.
unsafe extern "C-unwind" fn monitor_timer(_fd: i32, _events: i16, ms: NonNull<monitor_set>) {
    unsafe {
        let ms: *mut monitor_set = ms.as_ptr();
        let mut tv = timeval {
            tv_sec: 1,
            tv_usec: 0,
        };
        let mut have_session = false;
        let mut have_all_panes = false;
        let mut have_all_windows = false;

        log_debug!("{}: timer fired", "monitor_timer");
        evtimer_add(&raw mut (*ms).timer, &raw mut tv);

        if monitor_get_session(ms).is_null() {
            return;
        }

        for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
            match (*me).type_ {
                monitor_type::MONITOR_SESSION => have_session = true,
                monitor_type::MONITOR_ALL_PANES => have_all_panes = true,
                monitor_type::MONITOR_ALL_WINDOWS => have_all_windows = true,
                monitor_type::MONITOR_PANE | monitor_type::MONITOR_WINDOW => (),
            }
        }

        if have_session {
            monitor_check_sessions(ms);
        }
        monitor_check_panes_windows(ms);
        if have_all_panes {
            monitor_check_all_panes(ms);
        }
        if have_all_windows {
            monitor_check_all_windows(ms);
        }
    }
}

/// Create a monitor set.
unsafe fn monitor_create(cb: monitor_cb, data: *mut c_void) -> *mut monitor_set {
    unsafe {
        let ms = xcalloc_::<monitor_set>(1).as_ptr();
        (*ms).cb = cb;
        (*ms).data = data;
        rb_init(&raw mut (*ms).items);
        ms
    }
}

/// Create a client monitor set.
pub unsafe fn monitor_create_client(
    c: *mut client,
    cb: monitor_cb,
    data: *mut c_void,
) -> *mut monitor_set {
    unsafe {
        let ms = monitor_create(cb, data);
        (*ms).client = c;
        ms
    }
}

/// Create a monitor set for a session.
pub unsafe fn monitor_create_session(
    s: *mut session,
    cb: monitor_cb,
    data: *mut c_void,
) -> *mut monitor_set {
    unsafe {
        let ms = monitor_create(cb, data);
        (*ms).session = s;
        if !s.is_null() {
            session_add_ref(s, c!("monitor_create_session"));
        }
        ms
    }
}

/// Destroy a monitor set.
pub unsafe fn monitor_destroy(ms: *mut monitor_set) {
    unsafe {
        if ms.is_null() {
            return;
        }

        if evtimer_initialized(&raw mut (*ms).timer) {
            evtimer_del(&raw mut (*ms).timer);
        }
        for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
            monitor_free_item(ms, me);
        }
        if !(*ms).session.is_null() {
            session_remove_ref((*ms).session, c!("monitor_destroy"));
        }
        free_(ms);
    }
}

/// Parse a subscription of the form name:what:format. What is %*, %N, @* or @N; anything else
/// is a session subscription.
#[cfg(test)]
pub fn monitor_parse(value: &str) -> Option<(String, monitor_type, i32, String)> {
    let (name, type_, id, format) = monitor_parse_bytes(value.as_bytes())?;
    // The name and the format are parts of a text that is valid UTF-8, cut at colons.
    Some((
        String::from_utf8_lossy(&name).into_owned(),
        type_,
        id,
        String::from_utf8_lossy(&format).into_owned(),
    ))
}

/// Parse a subscription as `monitor_parse` does, with the bytes of the name and the format as
/// they are.
pub fn monitor_parse_bytes(value: &[u8]) -> Option<(Vec<u8>, monitor_type, i32, Vec<u8>)> {
    // The text before the first colon and the text after it.
    fn split_colon(text: &[u8]) -> Option<(&[u8], &[u8])> {
        let colon = text.iter().position(|&b| b == b':')?;
        Some((&text[..colon], &text[colon + 1..]))
    }
    let (name, rest) = split_colon(value)?;
    let (what, format) = split_colon(rest)?;

    // Like sscanf "%d" and a test for an id of 0 or more: the digits may follow white space and
    // a sign (so "-0" is 0), and text after them is ignored.
    let number = |text: &[u8]| {
        let start = text.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let text = &text[start..];
        let (negative, text) = match text.strip_prefix(b"-") {
            Some(text) => (true, text),
            None => (false, text.strip_prefix(b"+").unwrap_or(text)),
        };
        let end = text.iter().take_while(|b| b.is_ascii_digit()).count();
        let id = std::str::from_utf8(&text[..end])
            .ok()?
            .parse::<i32>()
            .ok()?;
        (!negative || id == 0).then_some(id)
    };

    let (type_, id) = if what == b"%*" {
        (monitor_type::MONITOR_ALL_PANES, -1)
    } else if let Some(id) = what.strip_prefix(b"%").and_then(number) {
        (monitor_type::MONITOR_PANE, id)
    } else if what == b"@*" {
        (monitor_type::MONITOR_ALL_WINDOWS, -1)
    } else if let Some(id) = what.strip_prefix(b"@").and_then(number) {
        (monitor_type::MONITOR_WINDOW, id)
    } else if what.is_empty() {
        (monitor_type::MONITOR_SESSION, -1)
    } else {
        return None;
    };
    Some((name.to_vec(), type_, id, format.to_vec()))
}

/// Add a subscription.
pub unsafe fn monitor_add(
    ms: *mut monitor_set,
    name: *const u8,
    type_: monitor_type,
    id: i32,
    format: *const u8,
    flags: u32,
) {
    unsafe {
        let tv = timeval {
            tv_sec: 1,
            tv_usec: 0,
        };

        let mut find: monitor_item = zeroed();
        find.name = name.cast_mut();
        let mut me = rb_find(&raw mut (*ms).items, &raw mut find);
        if !me.is_null() {
            monitor_free_item(ms, me);
        }

        me = xcalloc_::<monitor_item>(1).as_ptr();
        (*me).name = xstrdup(name).as_ptr();
        (*me).format = xstrdup(format).as_ptr();
        (*me).type_ = type_;
        (*me).id = id as u32;
        (*me).flags = flags;
        rb_init(&raw mut (*me).panes);
        rb_init(&raw mut (*me).windows);
        rb_insert(&raw mut (*ms).items, me);

        if !evtimer_initialized(&raw mut (*ms).timer) {
            evtimer_set(
                &raw mut (*ms).timer,
                monitor_timer,
                NonNull::new_unchecked(ms),
            );
        }
        if evtimer_pending(&raw mut (*ms).timer, null_mut()) == 0 {
            evtimer_add(&raw mut (*ms).timer, &tv);
        }
    }
}

/// Remove a subscription.
pub unsafe fn monitor_remove(ms: *mut monitor_set, name: *const u8) {
    unsafe {
        let mut find: monitor_item = zeroed();
        find.name = name.cast_mut();
        let me = rb_find(&raw mut (*ms).items, &raw mut find);
        if !me.is_null() {
            monitor_free_item(ms, me);
        }
        if rb_empty(&raw mut (*ms).items) && evtimer_initialized(&raw mut (*ms).timer) {
            evtimer_del(&raw mut (*ms).timer);
        }
    }
}

/// Get the number of times a subscription has fired.
pub unsafe fn monitor_get_fire_count(ms: *mut monitor_set, name: *const u8) -> u32 {
    unsafe {
        let mut find: monitor_item = zeroed();
        find.name = name.cast_mut();
        let me = rb_find(&raw mut (*ms).items, &raw mut find);
        if me.is_null() {
            return 0;
        }
        (*me).fire_count
    }
}

/// Get the time a subscription last fired.
pub unsafe fn monitor_get_fire_time(ms: *mut monitor_set, name: *const u8) -> time_t {
    unsafe {
        let mut find: monitor_item = zeroed();
        find.name = name.cast_mut();
        let me = rb_find(&raw mut (*ms).items, &raw mut find);
        if me.is_null() {
            return 0;
        }
        (*me).fire_time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_two_colons() {
        assert!(monitor_parse("name").is_none());
        assert!(monitor_parse("name:%*").is_none());
        assert!(monitor_parse("").is_none());
    }

    #[test]
    fn what_gives_the_type() {
        let cases = [
            ("n:%*:f", monitor_type::MONITOR_ALL_PANES, -1),
            ("n:%12:f", monitor_type::MONITOR_PANE, 12),
            ("n:@*:f", monitor_type::MONITOR_ALL_WINDOWS, -1),
            ("n:@3:f", monitor_type::MONITOR_WINDOW, 3),
            ("n::f", monitor_type::MONITOR_SESSION, -1),
        ];
        for (value, type_, id) in cases {
            let (name, got_type, got_id, format) = monitor_parse(value).unwrap();
            assert_eq!((name.as_str(), format.as_str()), ("n", "f"), "{value}");
            assert!(got_type == type_, "{value}");
            assert_eq!(got_id, id, "{value}");
        }
    }

    #[test]
    fn unknown_what_is_refused() {
        for value in ["n:x:f", "n:%-1:f", "n:@:f", "n:%x:f", "n:@x:f"] {
            assert!(monitor_parse(value).is_none(), "{value}");
        }
    }

    #[test]
    fn format_keeps_colons_and_name_may_be_empty() {
        let (name, _, _, format) = monitor_parse(":%*:a:b").unwrap();
        assert_eq!((name.as_str(), format.as_str()), ("", "a:b"));
    }

    #[test]
    fn name_and_format_keep_bytes_that_are_not_utf8() {
        let (name, _, _, format) = monitor_parse_bytes(b"x\x80y:%*:a\xe9b").unwrap();
        assert_eq!((&name[..], &format[..]), (&b"x\x80y"[..], &b"a\xe9b"[..]));
    }

    #[test]
    fn id_is_read_like_scanf() {
        // White space and a plus sign are skipped, and text after the digits is ignored.
        let (_, type_, id, _) = monitor_parse("n:% +7x:f").unwrap();
        assert!(type_ == monitor_type::MONITOR_PANE);
        assert_eq!(id, 7);
        // A minus sign gives an id only for 0.
        let (_, type_, id, _) = monitor_parse("n:@-0:f").unwrap();
        assert!(type_ == monitor_type::MONITOR_WINDOW);
        assert_eq!(id, 0);
        // A number that does not fit an int is not an id.
        assert!(monitor_parse("n:%99999999999:f").is_none());
    }
}
