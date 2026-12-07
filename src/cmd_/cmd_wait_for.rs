// Copyright (c) 2013 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2013 Thiago de Arruda <tpadilha84@gmail.com>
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
use std::cell::RefCell;
use std::cmp::Ordering;

use crate::compat::{
    queue::{tailq_empty, tailq_first, tailq_foreach, tailq_init, tailq_insert_tail, tailq_remove},
    tree::{rb_find, rb_foreach, rb_initializer, rb_insert, rb_remove},
};
use crate::*;

pub static CMD_WAIT_FOR_ENTRY: cmd_entry = cmd_entry {
    name: "wait-for",
    alias: Some("wait"),

    args: args_parse::new("EF:LSUlvw:", 1, 1, None),
    usage: "[-ELSUlv] [-F format] [-w waiter] name",

    flags: cmd_flag::empty(),
    exec: CmdExec::Raw(cmd_wait_for_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

impl_tailq_entry!(wait_item, entry, tailq_entry<wait_item>);
#[repr(C)]
pub struct wait_item {
    item: *mut cmdq_item,
    // #[entry]
    entry: tailq_entry<wait_item>,
}

/// A command that waits for an event: the sink gets the event and continues the command, if the
/// filter is true.
struct wait_event_item {
    item: *mut cmdq_item,
    sink: Option<EventsSinkId>,
    name: String,
    filter: Option<CString>,
    verbose: bool,
}

thread_local! {
    static WAIT_EVENT_ITEMS: RefCell<Vec<NonNull<wait_event_item>>> = const { RefCell::new(Vec::new()) };
}

#[repr(C)]
pub struct wait_channel {
    pub name: *mut u8,
    pub locked: bool,
    pub woken: bool,

    pub waiters: tailq_head<wait_item>,
    pub lockers: tailq_head<wait_item>,

    pub entry: rb_entry<wait_channel>,
}

pub type wait_channels = rb_head<wait_channel>;

static mut WAIT_CHANNELS: wait_channels = rb_initializer();

RB_GENERATE!(
    wait_channels,
    wait_channel,
    entry,
    discr_entry,
    wait_channel_cmp
);

pub fn wait_channel_cmp(wc1: &wait_channel, wc2: &wait_channel) -> Ordering {
    unsafe { i32_to_ordering(libc::strcmp(wc1.name, wc2.name)) }
}

pub unsafe fn cmd_wait_for_add(name: *const u8) -> *mut wait_channel {
    unsafe {
        let wc = Box::leak(Box::new(wait_channel {
            name: xstrdup(name).as_ptr(),
            locked: false,
            woken: false,
            waiters: zeroed(),
            lockers: zeroed(),
            entry: zeroed(),
        })) as *mut wait_channel;

        tailq_init(&raw mut (*wc).waiters);
        tailq_init(&raw mut (*wc).lockers);

        rb_insert(&raw mut WAIT_CHANNELS, wc);

        log_debug!("add wait channel {}", _s((*wc).name));

        wc
    }
}

pub unsafe fn cmd_wait_for_remove(wc: *mut wait_channel) {
    unsafe {
        if (*wc).locked {
            return;
        }
        if !tailq_empty(&raw mut (*wc).waiters) || !(*wc).woken {
            return;
        }

        log_debug!("remove wait channel {}", _s((*wc).name));

        rb_remove(&raw mut WAIT_CHANNELS, wc);

        free_((*wc).name);
        free_(wc);
    }
}

/// Remove a channel that is not woken, locked or waited for.
pub unsafe fn cmd_wait_for_remove_empty(wc: *mut wait_channel) {
    unsafe {
        if (*wc).locked || (*wc).woken {
            return;
        }
        if !tailq_empty(&raw mut (*wc).waiters) || !tailq_empty(&raw mut (*wc).lockers) {
            return;
        }

        log_debug!("remove empty wait channel {}", _s((*wc).name));

        rb_remove(&raw mut WAIT_CHANNELS, wc);

        free_((*wc).name);
        free_(wc);
    }
}

/// The name of the client of an item: empty if it has no client or the client has no name.
unsafe fn cmd_wait_for_item_client_name<'a>(item: *mut cmdq_item) -> &'a [u8] {
    unsafe {
        let c = cmdq_get_client(item);
        if c.is_null() || (*c).name.is_null() {
            return b"";
        }
        CStr::from_ptr((*c).name.cast()).to_bytes()
    }
}

pub unsafe fn cmd_wait_for_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let name = args_string(args, 0);
        // struct wait_channel *wc, find;

        if args_has(args, 'E') {
            return cmd_wait_for_event(item, name, args);
        }

        let mut find: wait_channel = zeroed();
        find.name = name as *mut u8; // TODO casting away const
        let wc = rb_find(&raw mut WAIT_CHANNELS, &raw mut find);

        if args_has(args, 'l') {
            return cmd_wait_for_list(item, wc);
        }
        if args_has(args, 'w') {
            return cmd_wait_for_wake(args, wc);
        }
        if args_has(args, 'S') {
            return cmd_wait_for_signal(item, name, wc);
        }
        if args_has(args, 'L') {
            return cmd_wait_for_lock(item, name, wc);
        }
        if args_has(args, 'U') {
            return cmd_wait_for_unlock(item, name, wc);
        }

        cmd_wait_for_wait(item, name, wc)
    }
}

/// Print the items of a payload for a waiter that wants them.
unsafe fn cmd_wait_for_event_print(wei: *mut wait_event_item, ep: &event_payload) {
    unsafe {
        for (key, value) in event_payload_texts(ep) {
            cmdq_print!((*wei).item, "{}={}", key, String::from_utf8_lossy(&value));
        }
    }
}

/// Handle an event for a waiter: print it if wanted and continue the command if the filter is
/// true or there is none.
unsafe fn cmd_wait_for_event_cb(_name: &str, ep: &event_payload, item_data: *mut c_void) {
    unsafe {
        let wei: *mut wait_event_item = item_data.cast();

        if (*wei).verbose {
            cmd_wait_for_event_print(wei, ep);
        }

        if let Some(filter) = &(*wei).filter {
            let ft = format_create(
                cmdq_get_client((*wei).item),
                (*wei).item,
                FORMAT_NONE,
                format_flags::FORMAT_NOJOBS,
            );
            event_payload_add_formats(ep, ft, None);
            let expanded = format_expand(ft, filter.as_ptr().cast());
            let flag = format_true(expanded);
            free_(expanded);
            format_free(ft);

            if !flag {
                return;
            }
        }

        WAIT_EVENT_ITEMS.with_borrow_mut(|items| items.retain(|&i| i.as_ptr() != wei));
        cmdq_continue((*wei).item);
        cmd_wait_for_event_free(wei);
    }
}

/// Free a waiter for an event: it is already out of the list.
unsafe fn cmd_wait_for_event_free(wei: *mut wait_event_item) {
    unsafe {
        if let Some(sink) = (*wei).sink {
            events_remove_sink(sink);
        }
        drop(Box::from_raw(wei));
    }
}

/// The waiters for events that were added before now, in order.
fn cmd_wait_for_event_items() -> Vec<NonNull<wait_event_item>> {
    WAIT_EVENT_ITEMS.with_borrow(Clone::clone)
}

/// Wait for an event, or list or wake the waiters for it.
unsafe fn cmd_wait_for_event(item: *mut cmdq_item, name: *const u8, args: *mut args) -> cmd_retval {
    unsafe {
        let name = cstr_to_str(name);
        let filter = args_get(args, b'F');

        if !hooks_valid_event_name(&name) {
            cmdq_error!(item, "invalid event: {}", name);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if args_has(args, 'l') {
            return cmd_wait_for_event_list(item, &name);
        }
        if args_has(args, 'w') {
            return cmd_wait_for_event_wake(item, &name, args);
        }

        if cmdq_get_client(item).is_null() {
            cmdq_error!(item, "not able to wait");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let wei = Box::into_raw(Box::new(wait_event_item {
            item,
            sink: None,
            name: name.to_string(),
            filter: if filter.is_null() {
                None
            } else {
                Some(CStr::from_ptr(filter.cast()).to_owned())
            },
            verbose: args_has(args, 'v'),
        }));
        // SAFETY: the waiter lives until cmd_wait_for_event_free removes the sink and then frees it.
        (*wei).sink = Some(events_add_sink(&name, cmd_wait_for_event_cb, wei.cast()));
        WAIT_EVENT_ITEMS.with_borrow_mut(|items| items.push(NonNull::new_unchecked(wei)));
    }
    cmd_retval::CMD_RETURN_WAIT
}

/// Print the clients that wait for an event.
unsafe fn cmd_wait_for_event_list(item: *mut cmdq_item, name: &str) -> cmd_retval {
    unsafe {
        for wei in cmd_wait_for_event_items() {
            if (*wei.as_ptr()).name == name {
                let client_name = cmd_wait_for_item_client_name((*wei.as_ptr()).item);
                cmdq_print!(item, "{}", String::from_utf8_lossy(client_name));
            }
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Wake the client that waits for an event.
unsafe fn cmd_wait_for_event_wake(item: *mut cmdq_item, name: &str, args: *mut args) -> cmd_retval {
    unsafe {
        let client_name = CStr::from_ptr(args_get(args, b'w').cast()).to_bytes();

        for wei in cmd_wait_for_event_items() {
            let wei = wei.as_ptr();
            if (*wei).name != name {
                continue;
            }
            if cmd_wait_for_item_client_name((*wei).item) != client_name {
                continue;
            }

            WAIT_EVENT_ITEMS.with_borrow_mut(|items| items.retain(|&i| i.as_ptr() != wei));
            cmdq_continue((*wei).item);
            cmd_wait_for_event_free(wei);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        cmdq_error!(
            item,
            "waiter {} not found",
            String::from_utf8_lossy(client_name)
        );
    }
    cmd_retval::CMD_RETURN_ERROR
}

/// Print the clients that wait for or lock a channel.
unsafe fn cmd_wait_for_list(item: *mut cmdq_item, wc: *mut wait_channel) -> cmd_retval {
    unsafe {
        if wc.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        for wi in tailq_foreach::<_, ()>(&raw mut (*wc).waiters).map(NonNull::as_ptr) {
            let client_name = cmd_wait_for_item_client_name((*wi).item);
            cmdq_print!(item, "{}", String::from_utf8_lossy(client_name));
        }
        for wi in tailq_foreach::<_, ()>(&raw mut (*wc).lockers).map(NonNull::as_ptr) {
            let client_name = cmd_wait_for_item_client_name((*wi).item);
            cmdq_print!(item, "{}", String::from_utf8_lossy(client_name));
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Wake the client that waits for or locks a channel.
unsafe fn cmd_wait_for_wake(args: *mut args, wc: *mut wait_channel) -> cmd_retval {
    unsafe {
        let client_name = CStr::from_ptr(args_get(args, b'w').cast()).to_bytes();

        if !wc.is_null() {
            for wi in tailq_foreach::<_, ()>(&raw mut (*wc).waiters).map(NonNull::as_ptr) {
                if cmd_wait_for_item_client_name((*wi).item) != client_name {
                    continue;
                }
                cmdq_continue((*wi).item);
                tailq_remove::<_, ()>(&raw mut (*wc).waiters, wi);
                free_(wi);
                cmd_wait_for_remove_empty(wc);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            for wi in tailq_foreach::<_, ()>(&raw mut (*wc).lockers).map(NonNull::as_ptr) {
                if cmd_wait_for_item_client_name((*wi).item) != client_name {
                    continue;
                }
                cmdq_continue((*wi).item);
                tailq_remove::<_, ()>(&raw mut (*wc).lockers, wi);
                free_(wi);
                cmd_wait_for_remove_empty(wc);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

pub unsafe fn cmd_wait_for_signal(
    _item: *const cmdq_item,
    name: *const u8,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    unsafe {
        if wc.is_null() {
            wc = cmd_wait_for_add(name);
        }

        if tailq_empty(&raw mut (*wc).waiters) && !(*wc).woken {
            log_debug!("signal wait channel {}, no waiters", _s((*wc).name));
            (*wc).woken = true;
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        log_debug!("signal wait channel {}, with waiters", _s((*wc).name));

        for wi in tailq_foreach::<_, ()>(&raw mut (*wc).waiters).map(NonNull::as_ptr) {
            cmdq_continue((*wi).item);

            tailq_remove::<_, ()>(&raw mut (*wc).waiters, wi);
            free_(wi);
        }

        cmd_wait_for_remove(wc);

        cmd_retval::CMD_RETURN_NORMAL
    }
}

pub unsafe fn cmd_wait_for_wait(
    item: *mut cmdq_item,
    name: *const u8,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    unsafe {
        let c = cmdq_get_client(item);

        if c.is_null() {
            cmdq_error!(item, "not able to wait");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if wc.is_null() {
            wc = cmd_wait_for_add(name);
        }

        if (*wc).woken {
            log_debug!("wait channel {} already woken ({:p})", _s((*wc).name), c);
            cmd_wait_for_remove(wc);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        log_debug!("wait channel {} not woken ({:p})", _s((*wc).name), c);

        let wi: *mut wait_item = xcalloc1();
        (*wi).item = item;
        tailq_insert_tail(&raw mut (*wc).waiters, wi);
    }
    cmd_retval::CMD_RETURN_WAIT
}

pub unsafe fn cmd_wait_for_lock(
    item: *mut cmdq_item,
    name: *const u8,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    unsafe {
        if cmdq_get_client(item).is_null() {
            cmdq_error!(item, "not able to lock");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if wc.is_null() {
            wc = cmd_wait_for_add(name);
        }

        if (*wc).locked {
            let wi = xcalloc1::<wait_item>();
            wi.item = item;
            tailq_insert_tail(&raw mut (*wc).lockers, wi);
            return cmd_retval::CMD_RETURN_WAIT;
        }
        (*wc).locked = true;
    }
    cmd_retval::CMD_RETURN_NORMAL
}

pub unsafe fn cmd_wait_for_unlock(
    item: *mut cmdq_item,
    name: *const u8,
    wc: *mut wait_channel,
) -> cmd_retval {
    unsafe {
        if wc.is_null() || !(*wc).locked {
            cmdq_error!(item, "channel {} not locked", _s(name));
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let wi = tailq_first(&raw mut (*wc).lockers);
        if !wi.is_null() {
            cmdq_continue((*wi).item);
            tailq_remove(&raw mut (*wc).lockers, wi);
            free_(wi);
        } else {
            (*wc).locked = false;
            cmd_wait_for_remove(wc);
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Release the waiters and lockers that belong to a client that is gone.
pub unsafe fn cmd_wait_for_client_lost(c: *mut client) {
    unsafe {
        for wei in cmd_wait_for_event_items() {
            let wei = wei.as_ptr();
            if cmdq_get_client((*wei).item) == c {
                WAIT_EVENT_ITEMS.with_borrow_mut(|items| items.retain(|&i| i.as_ptr() != wei));
                cmdq_continue((*wei).item);
                cmd_wait_for_event_free(wei);
            }
        }

        for wc in rb_foreach(&raw mut WAIT_CHANNELS).map(NonNull::as_ptr) {
            for wi in tailq_foreach(&raw mut (*wc).waiters).map(NonNull::as_ptr) {
                if cmdq_get_client((*wi).item) == c {
                    cmdq_continue((*wi).item);
                    tailq_remove(&raw mut (*wc).waiters, wi);
                    free_(wi);
                }
            }
            for wi in tailq_foreach(&raw mut (*wc).lockers).map(NonNull::as_ptr) {
                if cmdq_get_client((*wi).item) == c {
                    cmdq_continue((*wi).item);
                    tailq_remove(&raw mut (*wc).lockers, wi);
                    free_(wi);
                }
            }
            cmd_wait_for_remove_empty(wc);
        }
    }
}

pub unsafe fn cmd_wait_for_flush() {
    unsafe {
        for wei in cmd_wait_for_event_items() {
            let wei = wei.as_ptr();
            WAIT_EVENT_ITEMS.with_borrow_mut(|items| items.retain(|&i| i.as_ptr() != wei));
            cmdq_continue((*wei).item);
            cmd_wait_for_event_free(wei);
        }

        for wc in rb_foreach(&raw mut WAIT_CHANNELS).map(NonNull::as_ptr) {
            for wi in tailq_foreach(&raw mut (*wc).waiters).map(NonNull::as_ptr) {
                cmdq_continue((*wi).item);
                tailq_remove(&raw mut (*wc).waiters, wi);
                free_(wi);
            }
            (*wc).woken = true;
            for wi in tailq_foreach(&raw mut (*wc).lockers).map(NonNull::as_ptr) {
                cmdq_continue((*wi).item);
                tailq_remove(&raw mut (*wc).lockers, wi);
                free_(wi);
            }
            (*wc).locked = false;
            cmd_wait_for_remove(wc);
        }
    }
}
