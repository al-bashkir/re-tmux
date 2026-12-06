// Copyright (c) 2012 George Nachman <tmux@georgester.com>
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
use crate::options_::*;
use crate::*;

/// Hook monitor state owned by an option entry: a hook that is run when the value of a
/// subscription changes (set-hook -B).
pub struct hooks_monitor {
    oo: *mut options,

    set: *mut monitor_set,
    sink: Option<EventsSinkId>,
    fs: cmd_find_state,

    type_: monitor_type,
    id: i32,
    format: CString,
}

/// Hook command data built from an event payload.
struct hooks_data<'a> {
    name: &'a str,
    fs: cmd_find_state,
    formats: *mut format_tree,
    oo: *mut options,
    client: *mut client,
    expand: bool,
}

/// Insert one hook command list.
unsafe fn hooks_insert_one(
    item: *mut cmdq_item,
    hd: &hooks_data,
    cmdlist: *mut cmd_list,
    state: *mut cmdq_state,
) -> *mut cmdq_item {
    unsafe {
        if cmdlist.is_null() {
            return item;
        }
        if log_get_level() != 0 {
            let s = cmd_list_print(&*cmdlist, 0);
            log_debug!("{}: hook {} is: {}", "hooks_insert_one", hd.name, _s(s));
            free_(s);
        }
        let new_item = cmdq_get_command(cmdlist, state);
        if !item.is_null() {
            return cmdq_insert_after(item, new_item);
        }
        cmdq_append(null_mut(), new_item)
    }
}

/// Parse a hook command. If the data has to be expanded, the value is expanded first with the
/// state of the hook and the formats of the data.
unsafe fn hooks_parse(
    hd: &hooks_data,
    fs: *mut cmd_find_state,
    value: *const u8,
) -> Result<*mut cmd_list, *mut u8> {
    unsafe {
        if !hd.expand {
            return cmd_parse_from_string(&cstr_to_str(value), None);
        }

        let ft = format_create_defaults(null_mut(), hd.client, (*fs).s, (*fs).wl, (*fs).wp);
        if !hd.formats.is_null() {
            format_merge(ft, hd.formats);
        }
        let expanded = format_expand(ft, value);
        format_free(ft);

        let pr = cmd_parse_from_string(&cstr_to_str(expanded), None);
        free_(expanded);
        pr
    }
}

/// Insert commands for a hook.
unsafe fn hooks_insert(mut item: *mut cmdq_item, hd: &hooks_data) {
    let __func__ = "hooks_insert";
    unsafe {
        log_debug!("{}: inserting hook {}", __func__, hd.name);

        let mut fs: cmd_find_state = zeroed();
        cmd_find_clear_state(&raw mut fs, cmd_find_flags::empty());
        if cmd_find_empty_state(&hd.fs) != 0 || !cmd_find_valid_state(&hd.fs) {
            cmd_find_from_nothing(&raw mut fs, cmd_find_flags::empty());
        } else {
            cmd_find_copy_state(&raw mut fs, &hd.fs);
        }

        let mut oo;
        let mut o;
        if !hd.oo.is_null() {
            oo = hd.oo;
            o = options_get_only(oo, hd.name);
        } else {
            oo = if fs.s.is_null() {
                GLOBAL_S_OPTIONS
            } else {
                (*fs.s).options_ptr()
            };
            o = options_get(&mut *oo, hd.name);
            if o.is_null() && !fs.wp.is_null() {
                oo = (*fs.wp).options_ptr();
                o = options_get(&mut *oo, hd.name);
            }
            if o.is_null() && !fs.wl.is_null() {
                oo = (*(*fs.wl).window).options_ptr();
                o = options_get(&mut *oo, hd.name);
            }
        }
        if o.is_null() {
            log_debug!("{}: hook {} not found", __func__, hd.name);
            return;
        }
        options_hook_fired(o);

        let state = if item.is_null() {
            cmdq_new_state(&raw const fs, null(), cmdq_state_flags::CMDQ_STATE_NOHOOKS)
        } else {
            cmdq_new_state(
                &raw const fs,
                cmdq_get_event(item),
                cmdq_state_flags::CMDQ_STATE_NOHOOKS,
            )
        };
        cmdq_add_formats(state, hd.formats);

        if hd.name.starts_with('@') {
            let value = options_get_string(oo, hd.name);
            match hooks_parse(hd, &raw mut fs, value) {
                Err(error) => {
                    log_debug!("{}: can't parse hook {}: {}", __func__, hd.name, _s(error));
                    free_(error);
                }
                Ok(cmdlist) => {
                    hooks_insert_one(item, hd, cmdlist, state);
                }
            }
        } else {
            let mut a = options_array_first(o);
            while !a.is_null() {
                let cmdlist = (*options_array_item_value(a)).cmdlist();
                item = hooks_insert_one(item, hd, cmdlist, state);
                a = options_array_next(a);
            }
        }

        cmdq_free_state(state);
    }
}

/// Insert commands for a hook event.
unsafe fn hooks_insert_event(
    item: *mut cmdq_item,
    name: &str,
    ep: &event_payload,
    oo: *mut options,
    expand: bool,
) {
    unsafe {
        if !item.is_null() && cmdq_get_flags(item).intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS)
        {
            return;
        }

        let c = event_payload_get_client_ptr(ep, "client").map_or(null_mut(), NonNull::as_ptr);
        let ft = format_create(c, item, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
        event_payload_add_formats(ep, ft, Some("hook_"));
        format_add!(ft, "hook", "{}", name);
        format_log_debug(ft, c!("hooks_insert_event"));

        let mut hd = hooks_data {
            name,
            fs: zeroed(),
            formats: ft,
            oo,
            client: c,
            expand,
        };
        cmd_find_clear_state(&raw mut hd.fs, cmd_find_flags::empty());
        event_payload_get_target(ep, &raw mut hd.fs);

        hooks_insert(item, &hd);
        format_free(ft);
    }
}

/// Handle an event for hooks.
unsafe fn hooks_event_cb(name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    unsafe {
        if !event_payload_get_pointer(ep, "_hooks_monitor").is_null() {
            return;
        }

        let item: *mut cmdq_item = event_payload_get_pointer(ep, "_cmdq_item").cast();
        if !item.is_null() {
            hooks_insert_event(item, name, ep, null_mut(), false);
            return;
        }

        let item = cmdq_running(null_mut());
        if item.is_null() || !cmdq_get_flags(item).intersects(cmdq_state_flags::CMDQ_STATE_NOHOOKS)
        {
            hooks_insert_event(null_mut(), name, ep, null_mut(), false);
        }
    }
}

/// Add a hook event sink.
pub fn hooks_add_event(name: &str) {
    if hooks_is_event(name) {
        return;
    }

    // SAFETY: the callback does not read its data, which is null.
    unsafe { events_add_sink(name, hooks_event_cb, null_mut()) };
    with_state(|st| st.hook_events.borrow_mut().push(name.to_string()));
}

/// Return if a hook event sink exists.
pub fn hooks_is_event(name: &str) -> bool {
    with_state(|st| st.hook_events.borrow().iter().any(|n| n == name))
}

/// Return if an event name can be fired through the hooks path.
pub fn hooks_valid_event_name(name: &str) -> bool {
    name.starts_with('@')
        || options_search(name).is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0)
}

/// Add hook event sinks for all built-in hooks.
pub fn hooks_build_events() {
    for oe in &OPTIONS_TABLE {
        if oe.flags & OPTIONS_TABLE_IS_HOOK != 0 {
            hooks_add_event(oe.name);
        }
    }
}

/// Run a hook immediately.
pub unsafe fn hooks_run(item: *mut cmdq_item, name: &str) {
    unsafe {
        let target = cmdq_get_target(item);

        let mut hd = hooks_data {
            name,
            fs: zeroed(),
            formats: format_create(null_mut(), null_mut(), 0, format_flags::FORMAT_NOJOBS),
            oo: null_mut(),
            client: cmdq_get_client(item),
            expand: false,
        };
        cmd_find_copy_state(&raw mut hd.fs, target);

        format_add!(hd.formats, "hook", "{}", name);
        format_log_debug(hd.formats, c!("hooks_run"));

        hooks_insert(item, &hd);
        format_free(hd.formats);
    }
}

/// Free a hook monitor.
pub unsafe fn hooks_monitor_free(hm: *mut hooks_monitor) {
    unsafe {
        if let Some(sink) = (*hm).sink {
            events_remove_sink(sink);
        }
        monitor_destroy((*hm).set);
        drop(Box::from_raw(hm));
    }
}

/// Remove the subscription of a hook, if it has one.
pub unsafe fn hooks_monitor_remove(oo: *mut options, name: &str) {
    unsafe {
        let o = options_get_only(oo, name);
        if o.is_null() {
            return;
        }

        let hm = options_get_monitor_data(o);
        if !hm.is_null() {
            options_set_monitor_data(o, null_mut());
            hooks_monitor_free(hm);
        }
    }
}

/// Handle a hook monitor event.
unsafe fn hooks_monitor_hook_cb(name: &str, ep: &event_payload, sink_data: *mut c_void) {
    unsafe {
        let hm: *mut hooks_monitor = sink_data.cast();

        if event_payload_get_pointer(ep, "_hooks_monitor") == sink_data {
            hooks_insert_event(cmdq_running(null_mut()), name, ep, (*hm).oo, true);
        }
    }
}

/// The text of a C string that may be null.
unsafe fn hooks_bytes<'a>(s: *const u8) -> &'a [u8] {
    unsafe {
        if s.is_null() {
            b""
        } else {
            CStr::from_ptr(s.cast()).to_bytes()
        }
    }
}

/// Fire a hook monitor event: the value of a subscription changed. The formats of the
/// subscription do not start jobs, and neither do the formats that expand the hook.
unsafe fn hooks_monitor_cb(change: *mut monitor_change, data: *mut c_void) {
    unsafe {
        let hm: *mut hooks_monitor = data.cast();
        let mut ep = event_payload_create();
        let wl = (*change).wl;
        let wp = (*change).wp;
        let mut fs: cmd_find_state = zeroed();

        event_payload_set_pointer(&mut ep, "_hooks_monitor", data);

        cmd_find_clear_state(&raw mut fs, cmd_find_flags::empty());
        if !wl.is_null() && !wp.is_null() && (*wp).window == (*wl).window {
            cmd_find_from_winlink_pane(&raw mut fs, wl, wp, cmd_find_flags::empty());
        } else if !wl.is_null() {
            cmd_find_from_winlink(&raw mut fs, wl, cmd_find_flags::empty());
        } else if !wp.is_null() {
            cmd_find_from_pane(&raw mut fs, wp, cmd_find_flags::empty());
        } else if !(*change).s.is_null() {
            cmd_find_from_session(&raw mut fs, (*change).s, cmd_find_flags::empty());
        } else {
            cmd_find_copy_state(&raw mut fs, &raw mut (*hm).fs);
        }
        event_payload_set_target(&mut ep, &raw const fs);

        event_payload_set_string(&mut ep, "value", hooks_bytes((*change).value));
        event_payload_set_string(&mut ep, "last", hooks_bytes((*change).last));

        if !(*change).c.is_null() {
            event_payload_set_client(&mut ep, "client", (*change).c);
        }
        if !(*change).s.is_null() {
            event_payload_set_session(&mut ep, "session", (*change).s);
        }
        if !wl.is_null() {
            if (*change).s.is_null() {
                event_payload_set_session(&mut ep, "session", (*wl).session);
            }
            event_payload_set_window(&mut ep, "window", (*wl).window);
            event_payload_set_int(&mut ep, "window_index", (*wl).idx);
        }
        if !wp.is_null() {
            event_payload_set_pane(&mut ep, "pane", wp);
            if wl.is_null() {
                event_payload_set_window(&mut ep, "window", (*wp).window);
            }
        }

        events_fire(&cstr_to_str((*change).name), ep);
    }
}

/// Add a subscription to a hook: when the value of the format changes, the hook runs.
pub unsafe fn hooks_monitor_add(
    oo: *mut options,
    name: &str,
    type_: monitor_type,
    id: i32,
    format: &str,
    flags: u32,
    fs: *mut cmd_find_state,
    s: *mut session,
) {
    unsafe {
        let (Ok(cname), Ok(cformat)) = (CString::new(name), CString::new(format)) else {
            return;
        };

        hooks_monitor_remove(oo, name);
        let mut o = options_get_only(oo, name);
        if o.is_null() {
            o = options_set_string!(oo, name, false, "");
        }

        let hm = Box::into_raw(Box::new(hooks_monitor {
            oo,
            set: null_mut(),
            sink: None,
            fs: zeroed(),
            type_,
            id,
            format: cformat,
        }));
        cmd_find_copy_state(&raw mut (*hm).fs, fs);
        (*hm).set = monitor_create_session(s, hooks_monitor_cb, hm.cast());
        // SAFETY: the monitor lives until hooks_monitor_free removes the sink and then frees it.
        (*hm).sink = Some(events_add_sink(name, hooks_monitor_hook_cb, hm.cast()));
        options_set_monitor_data(o, hm);
        monitor_add(
            (*hm).set,
            cname.as_ptr().cast(),
            type_,
            id,
            (*hm).format.as_ptr().cast(),
            flags,
        );
    }
}

/// Get the number of times the subscription of a hook has fired.
pub unsafe fn hooks_monitor_get_fire_count(o: *mut options_entry) -> u32 {
    unsafe {
        let hm = options_get_monitor_data(o);
        if hm.is_null() {
            return 0;
        }
        let Ok(name) = CString::new(options_name(o)) else {
            return 0;
        };
        monitor_get_fire_count((*hm).set, name.as_ptr().cast())
    }
}

/// Get the time the subscription of a hook last fired.
pub unsafe fn hooks_monitor_get_fire_time(o: *mut options_entry) -> time_t {
    unsafe {
        let hm = options_get_monitor_data(o);
        if hm.is_null() {
            return 0;
        }
        let Ok(name) = CString::new(options_name(o)) else {
            return 0;
        };
        monitor_get_fire_time((*hm).set, name.as_ptr().cast())
    }
}

/// Get the type, id and format of the subscription of a hook, or None if it has none.
pub unsafe fn hooks_monitor_get(o: *mut options_entry) -> Option<(monitor_type, i32, CString)> {
    unsafe {
        let hm = options_get_monitor_data(o);
        if hm.is_null() {
            return None;
        }
        Some(((*hm).type_, (*hm).id, (*hm).format.clone()))
    }
}

/// Convert the subscription of a hook to the text that sets it, or None if it has none.
pub unsafe fn hooks_monitor_to_string(o: *mut options_entry) -> Option<String> {
    unsafe {
        let hm = options_get_monitor_data(o);
        if hm.is_null() {
            return None;
        }
        let name = options_name(o);
        let format = (*hm).format.to_string_lossy();

        Some(match (*hm).type_ {
            monitor_type::MONITOR_SESSION => format!("{name}::{format}"),
            monitor_type::MONITOR_PANE => format!("{name}:%{}:{format}", (*hm).id),
            monitor_type::MONITOR_ALL_PANES => format!("{name}:%*:{format}"),
            monitor_type::MONITOR_WINDOW => format!("{name}:@{}:{format}", (*hm).id),
            monitor_type::MONITOR_ALL_WINDOWS => format!("{name}:@*:{format}"),
        })
    }
}
