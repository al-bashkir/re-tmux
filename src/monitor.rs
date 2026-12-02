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

    entry: rb_entry<monitor_pane>,
}
type monitor_panes = rb_head<monitor_pane>;

/// Subscription window.
#[repr(C)]
struct monitor_window {
    window: u32,
    idx: u32,
    last: *mut u8,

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

    last: *mut u8,
    panes: monitor_panes,
    windows: monitor_windows,

    entry: rb_entry<monitor_item>,
}
type monitor_items = rb_head<monitor_item>;

/// Monitored subscription set.
#[repr(C)]
pub struct monitor_set {
    client: *mut client,
    cb: monitor_cb,
    data: *mut c_void,

    items: monitor_items,
    timer: event,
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
    mp1.pane
        .cmp(&mp2.pane)
        .then_with(|| mp1.idx.cmp(&mp2.idx))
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
) {
    unsafe {
        let mut change = monitor_change {
            name: (*me).name,
            value,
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
        ((*ms).cb)(&raw mut change, (*ms).data);
    }
}

/// Check session subscription.
unsafe fn monitor_check_session(
    ms: *mut monitor_set,
    me: *mut monitor_item,
    ft: *mut format_tree,
) {
    unsafe {
        let s = (*(*ms).client).session;

        let value = format_expand(ft, (*me).format);

        if !(*me).last.is_null() && libc::strcmp(value, (*me).last) == 0 {
            free_(value);
            return;
        }

        monitor_report(ms, me, s, null_mut(), null_mut(), value);
        free_((*me).last);
        (*me).last = value;
    }
}

/// Check pane subscription.
unsafe fn monitor_check_pane(ms: *mut monitor_set, me: *mut monitor_item) {
    unsafe {
        let c = (*ms).client;
        let s = (*c).session;
        let mut find: monitor_pane = zeroed();

        let wp = window_pane_find_by_id((*me).id);
        if wp.is_null() || (*wp).fd == -1 {
            return;
        }
        let w = (*wp).window;

        for wl in tailq_foreach::<_, discr_wentry>(&raw mut (*w).winlinks).map(NonNull::as_ptr) {
            if (*wl).session != s {
                continue;
            }

            let ft = format_create_defaults(null_mut(), c, s, wl, wp);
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

            if !(*mp).last.is_null() && libc::strcmp(value, (*mp).last) == 0 {
                free_(value);
                continue;
            }

            monitor_report(ms, me, s, wl, wp, value);
            free_((*mp).last);
            (*mp).last = value;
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
        let s = (*(*ms).client).session;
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

        if !(*mp).last.is_null() && libc::strcmp(value, (*mp).last) == 0 {
            free_(value);
            return;
        }

        monitor_report(ms, me, s, wl, wp, value);
        free_((*mp).last);
        (*mp).last = value;
    }
}

/// Check window subscription.
unsafe fn monitor_check_window(ms: *mut monitor_set, me: *mut monitor_item) {
    unsafe {
        let c = (*ms).client;
        let s = (*c).session;
        let mut find: monitor_window = zeroed();

        let w = window_find_by_id((*me).id);
        if w.is_null() {
            return;
        }

        for wl in
            tailq_foreach::<winlink, discr_wentry>(&raw mut (*w).winlinks).map(NonNull::as_ptr)
        {
            if (*wl).session != s {
                continue;
            }

            let ft = format_create_defaults(null_mut(), c, s, wl, null_mut());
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

            if !(*mw).last.is_null() && libc::strcmp(value, (*mw).last) == 0 {
                free_(value);
                continue;
            }

            monitor_report(ms, me, s, wl, null_mut(), value);
            free_((*mw).last);
            (*mw).last = value;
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
        let s = (*(*ms).client).session;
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

        if !(*mw).last.is_null() && libc::strcmp(value, (*mw).last) == 0 {
            free_(value);
            return;
        }

        monitor_report(ms, me, s, wl, null_mut(), value);
        free_((*mw).last);
        (*mw).last = value;
    }
}

/// Check session subscriptions.
unsafe fn monitor_check_sessions(ms: *mut monitor_set) {
    unsafe {
        let c = (*ms).client;
        let s = (*c).session;

        let ft = format_create_defaults(null_mut(), c, s, null_mut(), null_mut());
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
        let s = (*c).session;

        for wl in rb_foreach(&raw mut (*s).windows).map(NonNull::as_ptr) {
            for wp in tailq_foreach::<_, discr_entry>(&raw mut (*(*wl).window).panes)
                .map(NonNull::as_ptr)
            {
                let ft = format_create_defaults(null_mut(), c, s, wl, wp);
                for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
                    if (*me).type_ != monitor_type::MONITOR_ALL_PANES {
                        continue;
                    }
                    monitor_check_all_panes_one(ms, me, ft, wl, wp);
                }
                format_free(ft);
            }
        }
    }
}

/// Check all-windows subscriptions.
unsafe fn monitor_check_all_windows(ms: *mut monitor_set) {
    unsafe {
        let c = (*ms).client;
        let s = (*c).session;

        for wl in rb_foreach(&raw mut (*s).windows).map(NonNull::as_ptr) {
            let ft = format_create_defaults(null_mut(), c, s, wl, null_mut());
            for me in rb_foreach(&raw mut (*ms).items).map(NonNull::as_ptr) {
                if (*me).type_ != monitor_type::MONITOR_ALL_WINDOWS {
                    continue;
                }
                monitor_check_all_windows_one(ms, me, ft, wl);
            }
            format_free(ft);
        }
    }
}

/// Check subscriptions.
unsafe extern "C-unwind" fn monitor_timer(_fd: i32, _events: i16, ms: NonNull<monitor_set>) {
    unsafe {
        let ms: *mut monitor_set = ms.as_ptr();
        let c = (*ms).client;
        let mut tv = timeval {
            tv_sec: 1,
            tv_usec: 0,
        };
        let mut have_session = false;
        let mut have_all_panes = false;
        let mut have_all_windows = false;

        log_debug!("{}: timer fired", "monitor_timer");
        evtimer_add(&raw mut (*ms).timer, &raw mut tv);

        if (*c).session.is_null() {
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
pub unsafe fn monitor_create(
    c: *mut client,
    cb: monitor_cb,
    data: *mut c_void,
) -> *mut monitor_set {
    unsafe {
        let ms = xcalloc_::<monitor_set>(1).as_ptr();
        (*ms).client = c;
        (*ms).cb = cb;
        (*ms).data = data;
        rb_init(&raw mut (*ms).items);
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
        free_(ms);
    }
}

/// Add a subscription.
pub unsafe fn monitor_add(
    ms: *mut monitor_set,
    name: *const u8,
    type_: monitor_type,
    id: i32,
    format: *const u8,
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
        rb_init(&raw mut (*me).panes);
        rb_init(&raw mut (*me).windows);
        rb_insert(&raw mut (*ms).items, me);

        if !evtimer_initialized(&raw mut (*ms).timer) {
            evtimer_set(&raw mut (*ms).timer, monitor_timer, NonNull::new_unchecked(ms));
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
