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
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};

use crate::*;

pub static CMD_WAIT_FOR_ENTRY: cmd_entry = cmd_entry {
    name: "wait-for",
    alias: Some("wait"),

    args: args_parse::new("EF:LSUlo:svw:", 1, 1, None),
    usage: "[-ELSUlsv] [-F filter] [-o format] [-w waiter] name",

    flags: cmd_flag::CMD_DEFERGUARD,
    exec: CmdExec::Safe(cmd_wait_for_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// A command that waits for an event: the sink gets the event and continues the command, if the
/// filter is true and the waiter is not a stream.
#[derive(Clone)]
struct wait_event_item {
    /// The key of the waiter: the sink gets it in the bits of its data.
    id: u64,
    item: CmdqItemId,
    sink: Option<EventsSinkId>,
    name: String,
    filter: Option<Vec<u8>>,
    /// What to print for an event that the filter takes.
    format: Option<Vec<u8>>,
    /// Print each event and go on with the wait.
    stream: bool,
    verbose: bool,
    /// The waiter handles an event: an event that this makes is not for it.
    firing: bool,
}

/// The key of a `wait_event_item`, in the bits of the data of its sink.
#[derive(Clone, Copy)]
struct WaitEventId(u64);

impl IdBits for WaitEventId {
    fn to_bits(self) -> u64 {
        self.0
    }

    fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

thread_local! {
    static WAIT_EVENT_ITEMS: RefCell<Vec<wait_event_item>> = const { RefCell::new(Vec::new()) };
    static NEXT_WAIT_EVENT: Cell<u64> = const { Cell::new(0) };
}

/// A channel: the items that wait for its signal and for its lock, each in the order it came.
#[derive(Default)]
struct wait_channel {
    locked: bool,
    woken: bool,
    waiters: VecDeque<CmdqItemId>,
    lockers: VecDeque<CmdqItemId>,
}

/// The channels by name, in the order of `strcmp` (the order of the bytes).
type wait_channels = BTreeMap<Vec<u8>, wait_channel>;

thread_local! {
    static WAIT_CHANNELS: RefCell<wait_channels> = const { RefCell::new(BTreeMap::new()) };
}

/// Run `f` on the channels. `f` calls no code that waits for or signals a channel.
fn with_channels<R>(f: impl FnOnce(&mut wait_channels) -> R) -> R {
    WAIT_CHANNELS.with_borrow_mut(f)
}

/// The channel with this name, made if there is none.
fn cmd_wait_for_add<'a>(channels: &'a mut wait_channels, name: &[u8]) -> &'a mut wait_channel {
    channels.entry(name.to_vec()).or_insert_with(|| {
        log_debug!("add wait channel {}", _b(name));
        wait_channel::default()
    })
}

/// Remove a channel that was signalled and has no waiters, and is not locked.
fn cmd_wait_for_remove(channels: &mut wait_channels, name: &[u8]) {
    let Some(wc) = channels.get(name) else {
        return;
    };
    if wc.locked {
        return;
    }
    if !wc.waiters.is_empty() || !wc.woken {
        return;
    }

    log_debug!("remove wait channel {}", _b(name));
    channels.remove(name);
}

/// Remove a channel that is not woken, locked or waited for.
fn cmd_wait_for_remove_empty(channels: &mut wait_channels, name: &[u8]) {
    let Some(wc) = channels.get(name) else {
        return;
    };
    if wc.locked || wc.woken {
        return;
    }
    if !wc.waiters.is_empty() || !wc.lockers.is_empty() {
        return;
    }

    log_debug!("remove empty wait channel {}", _b(name));
    channels.remove(name);
}

/// The name of the client of an item: empty if it has no client or the client has no name.
fn cmd_wait_for_item_client_name(item: CmdqItemId) -> Vec<u8> {
    cmdq_get_client_id(item)
        .and_then(client_name_opt)
        .unwrap_or_default()
}

fn cmd_wait_for_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let name = args.string(0).map_or(&[][..], CStr::to_bytes);

    if args.has(b'E') {
        return cmd_wait_for_event(self_, item, name);
    }

    if args.has(b'l') {
        return cmd_wait_for_list(item, name);
    }
    if args.has(b'w') {
        return cmd_wait_for_wake(self_, name);
    }
    if args.has(b'S') {
        return cmd_wait_for_signal(name);
    }
    if args.has(b'L') {
        return cmd_wait_for_lock(item, name);
    }
    if args.has(b'U') {
        return cmd_wait_for_unlock(item, name);
    }

    cmd_wait_for_wait(item, name)
}

/// Handle an event for a waiter: print it if wanted, and continue the command if the filter is
/// true or there is none, but not for a stream. The data of the sink is the key of the waiter in
/// its bits.
fn cmd_wait_for_event_cb(name: &str, ep: &event_payload, data: *mut c_void) {
    let WaitEventId(key) = id_from_bits(data);
    let Some(wei) = WAIT_EVENT_ITEMS.with_borrow_mut(|items| {
        let wei = items.iter_mut().find(|wei| wei.id == key && !wei.firing)?;
        wei.firing = true;
        Some(wei.clone())
    }) else {
        return;
    };

    if cmd_wait_for_event_print(&wei, name, ep) && !wei.stream {
        cmd_wait_for_event_release(key);
        return;
    }
    WAIT_EVENT_ITEMS.with_borrow_mut(|items| {
        if let Some(wei) = items.iter_mut().find(|wei| wei.id == key) {
            wei.firing = false;
        }
    });
}

/// Print an event as a waiter wants it. Gives false if the filter does not take the event.
fn cmd_wait_for_event_print(wei: &wait_event_item, name: &str, ep: &event_payload) -> bool {
    if wei.verbose {
        for (name, value) in event_payload_texts(ep) {
            cmdq_print_id!(wei.item, "{}={}", name, String::from_utf8_lossy(&value));
        }
    }

    if wei.filter.is_some() || wei.format.is_some() {
        let mut ft = FormatTree::new(
            cmdq_get_client_id(wei.item),
            Some(wei.item),
            FORMAT_NONE,
            format_flags::FORMAT_NOJOBS,
        );
        event_payload_add_formats(ep, &mut ft, None);
        event_payload_add_formats(ep, &mut ft, Some("event_"));
        if let Some(filter) = &wei.filter
            && !format_true_bytes(&ft.expand(filter))
        {
            return false;
        }
        if let Some(format) = &wei.format {
            cmdq_print_bytes_id(wei.item, &ft.expand(format));
            return true;
        }
    }
    if wei.stream {
        cmdq_print_bytes_id(wei.item, name.as_bytes());
    }
    true
}

/// Take a waiter for an event out of the list, let its command go on and remove its sink.
fn cmd_wait_for_event_release(key: u64) {
    let Some(wei) = WAIT_EVENT_ITEMS.with_borrow_mut(|items| {
        let i = items.iter().position(|wei| wei.id == key)?;
        Some(items.remove(i))
    }) else {
        return;
    };
    cmdq_continue_id(wei.item);
    if let Some(sink) = wei.sink {
        events_remove_sink(sink);
    }
}

/// The keys of the waiters for events that are there now, in order.
fn cmd_wait_for_event_items() -> Vec<u64> {
    WAIT_EVENT_ITEMS.with_borrow(|items| items.iter().map(|wei| wei.id).collect())
}

/// Wait for an event, or list or wake the waiters for it.
fn cmd_wait_for_event(self_: &cmd, item: CmdqItemId, name: &[u8]) -> cmd_retval {
    let args = &self_.args;
    let raw_name = name;
    let name = String::from_utf8_lossy(name);
    let flag_text = |flag| {
        let value = args.flag_values(flag).last();
        value.and_then(args_value::as_bytes).map(<[u8]>::to_vec)
    };
    let (filter, format) = (flag_text(b'F'), flag_text(b'o'));
    let (stream, verbose) = (args.has(b's'), args.has(b'v'));

    if !hooks_valid_event_name(&name) {
        cmdq_error_bytes_id(item, &[b"invalid event: ", raw_name].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args.has(b'l') {
        return cmd_wait_for_event_list(item, &name);
    }
    if args.has(b'w') {
        return cmd_wait_for_event_wake(self_, item, &name);
    }

    if stream && verbose {
        cmdq_error_id!(item, "-s and -v cannot be used together");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let Some(c) = cmdq_get_client_id(item) else {
        cmdq_error_id!(item, "not able to wait");
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let (session, control) = with_state(|st| {
        st.clients.with_any(c, |c| {
            (
                c.session.is_some(),
                c.flags.intersects(client_flag::CONTROL),
            )
        })
    })
    .unwrap_or_default();
    if stream && (session || !file_can_print_id(c)) {
        cmdq_error_id!(item, "can't stream from attached or control client");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if verbose && filter.is_some() && control {
        cmdq_error_id!(item, "-v and -F cannot be used together in control mode");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let id = NEXT_WAIT_EVENT.with(|next| {
        next.set(next.get() + 1);
        next.get()
    });
    let sink = events_add_sink(&name, cmd_wait_for_event_cb, id_bits(WaitEventId(id)));
    WAIT_EVENT_ITEMS.with_borrow_mut(|items| {
        items.push(wait_event_item {
            id,
            item,
            sink: Some(sink),
            name: name.to_string(),
            filter,
            format,
            stream,
            verbose,
            firing: false,
        });
    });
    cmd_retval::CMD_RETURN_WAIT
}

/// Print the clients that wait for an event.
fn cmd_wait_for_event_list(item: CmdqItemId, name: &str) -> cmd_retval {
    let waiters: Vec<CmdqItemId> = WAIT_EVENT_ITEMS.with_borrow(|items| {
        items
            .iter()
            .filter(|wei| wei.name == name)
            .map(|wei| wei.item)
            .collect()
    });
    // All the names before the first print: a print can end a waiter.
    let names: Vec<_> = waiters
        .into_iter()
        .map(cmd_wait_for_item_client_name)
        .collect();
    for client_name in names {
        cmdq_print_id!(item, "{}", String::from_utf8_lossy(&client_name));
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Wake the client that waits for an event.
fn cmd_wait_for_event_wake(self_: &cmd, item: CmdqItemId, name: &str) -> cmd_retval {
    let client_name = self_
        .args
        .flag_values(b'w')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or_default();

    for key in cmd_wait_for_event_items() {
        let Some(waiter) = WAIT_EVENT_ITEMS.with_borrow(|items| {
            items
                .iter()
                .find(|wei| wei.id == key && wei.name == name)
                .map(|wei| wei.item)
        }) else {
            continue;
        };
        if cmd_wait_for_item_client_name(waiter) != client_name {
            continue;
        }

        cmd_wait_for_event_release(key);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    cmdq_error_id!(
        item,
        "waiter {} not found",
        String::from_utf8_lossy(client_name)
    );
    cmd_retval::CMD_RETURN_ERROR
}

/// Print the clients that wait for or lock a channel.
fn cmd_wait_for_list(item: CmdqItemId, name: &[u8]) -> cmd_retval {
    let items: Vec<CmdqItemId> = with_channels(|channels| {
        channels.get(name).map_or_else(Vec::new, |wc| {
            wc.waiters.iter().chain(&wc.lockers).copied().collect()
        })
    });
    for waiter in items {
        let client_name = cmd_wait_for_item_client_name(waiter);
        cmdq_print_id!(item, "{}", String::from_utf8_lossy(&client_name));
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Wake the client that waits for or locks a channel.
fn cmd_wait_for_wake(self_: &cmd, name: &[u8]) -> cmd_retval {
    let client_name = self_
        .args
        .flag_values(b'w')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or_default();

    // The item to wake, and if it waits for the lock.
    let woken = with_channels(|channels| {
        let wc = channels.get_mut(name)?;
        let woken = [(&mut wc.waiters, false), (&mut wc.lockers, true)]
            .into_iter()
            .find_map(|(queue, locker)| {
                let i = queue
                    .iter()
                    .position(|&wi| cmd_wait_for_item_client_name(wi) == client_name)?;
                Some((queue.remove(i)?, locker))
            })?;
        cmd_wait_for_remove_empty(channels, name);
        Some(woken)
    });
    if let Some((wi, locker)) = woken {
        // The client does not get the lock: its wait-for -L fails.
        if locker {
            cmdq_error_bytes_id(wi, &[b"channel ", name, b" still locked"].concat());
        }
        cmdq_continue_id(wi);
    }
    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_wait_for_signal(name: &[u8]) -> cmd_retval {
    with_channels(|channels| {
        let wc = cmd_wait_for_add(channels, name);

        if wc.waiters.is_empty() && !wc.woken {
            log_debug!("signal wait channel {}, no waiters", _b(name));
            wc.woken = true;
            return;
        }
        log_debug!("signal wait channel {}, with waiters", _b(name));

        for wi in wc.waiters.drain(..) {
            cmdq_continue_id(wi);
        }

        cmd_wait_for_remove(channels, name);
    });
    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_wait_for_wait(item: CmdqItemId, name: &[u8]) -> cmd_retval {
    let Some(c) = cmdq_get_client_id(item) else {
        cmdq_error_id!(item, "not able to wait");
        return cmd_retval::CMD_RETURN_ERROR;
    };

    with_channels(|channels| {
        let wc = cmd_wait_for_add(channels, name);

        if wc.woken {
            log_debug!("wait channel {} already woken ({:p})", _b(name), id_bits(c));
            cmd_wait_for_remove(channels, name);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        log_debug!("wait channel {} not woken ({:p})", _b(name), id_bits(c));

        wc.waiters.push_back(item);
        cmd_retval::CMD_RETURN_WAIT
    })
}

fn cmd_wait_for_lock(item: CmdqItemId, name: &[u8]) -> cmd_retval {
    if cmdq_get_client_id(item).is_none() {
        cmdq_error_id!(item, "not able to lock");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    with_channels(|channels| {
        let wc = cmd_wait_for_add(channels, name);

        if wc.locked {
            wc.lockers.push_back(item);
            return cmd_retval::CMD_RETURN_WAIT;
        }
        wc.locked = true;
        cmd_retval::CMD_RETURN_NORMAL
    })
}

fn cmd_wait_for_unlock(item: CmdqItemId, name: &[u8]) -> cmd_retval {
    let found = with_channels(|channels| {
        let Some(wc) = channels.get_mut(name).filter(|wc| wc.locked) else {
            return false;
        };

        if let Some(wi) = wc.lockers.pop_front() {
            cmdq_continue_id(wi);
        } else {
            wc.locked = false;
            cmd_wait_for_remove(channels, name);
        }
        true
    });
    if !found {
        cmdq_error_bytes_id(item, &[b"channel ", name, b" not locked"].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Release the waiters and lockers that belong to a client that is gone.
pub fn cmd_wait_for_client_lost(c: ClientId) {
    for key in cmd_wait_for_event_items() {
        let waiter = WAIT_EVENT_ITEMS
            .with_borrow(|items| items.iter().find(|wei| wei.id == key).map(|wei| wei.item));
        if waiter.is_some_and(|waiter| cmdq_get_client_id(waiter) == Some(c)) {
            cmd_wait_for_event_release(key);
        }
    }

    let names: Vec<Vec<u8>> = with_channels(|channels| channels.keys().cloned().collect());
    for name in names {
        with_channels(|channels| {
            let Some(wc) = channels.get_mut(&name) else {
                return;
            };
            for queue in [&mut wc.waiters, &mut wc.lockers] {
                queue.retain(|&wi| {
                    let mine = cmdq_get_client_id(wi) == Some(c);
                    if mine {
                        cmdq_continue_id(wi);
                    }
                    !mine
                });
            }
            cmd_wait_for_remove_empty(channels, &name);
        });
    }
}

/// Let every waiter and locker go on, at the end of the server.
pub fn cmd_wait_for_flush() {
    for key in cmd_wait_for_event_items() {
        cmd_wait_for_event_release(key);
    }

    let names: Vec<Vec<u8>> = with_channels(|channels| channels.keys().cloned().collect());
    for name in names {
        with_channels(|channels| {
            let Some(wc) = channels.get_mut(&name) else {
                return;
            };
            for wi in wc.waiters.drain(..) {
                cmdq_continue_id(wi);
            }
            wc.woken = true;
            for wi in wc.lockers.drain(..) {
                cmdq_continue_id(wi);
            }
            wc.locked = false;
            cmd_wait_for_remove(channels, &name);
        });
    }
}
