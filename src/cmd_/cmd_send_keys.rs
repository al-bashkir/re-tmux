// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::compat::queue::tailq_first;
use crate::libc::strtol;
use crate::*;

pub static CMD_SEND_KEYS_ENTRY: cmd_entry = cmd_entry {
    name: "send-keys",
    alias: Some("send"),

    args: args_parse::new("c:FHKlMN:Rt:X", 0, -1, None),
    usage: "[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK
        .union(cmd_flag::CMD_CLIENT_CFLAG)
        .union(cmd_flag::CMD_CLIENT_CANFAIL)
        .union(cmd_flag::CMD_READONLY),
    exec: CmdExec::Safe(cmd_send_keys_exec),

    source: cmd_entry_flag::zeroed(),
};

pub static CMD_SEND_PREFIX_ENTRY: cmd_entry = cmd_entry {
    name: "send-prefix",
    alias: None,

    args: args_parse::new("2t:", 0, 0, None),
    usage: "[-2] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_send_keys_exec),
    source: cmd_entry_flag::zeroed(),
};

/// The first mode of a pane (adapter for the mode code, which keeps its entries as raw pointers).
fn pane_first_mode(wp: PaneId) -> Option<NonNull<window_mode_entry>> {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return None;
    }
    // SAFETY: `wp` is the pointer of a pane that the table holds, so it stays valid while this
    // runs. `modes` is the list that the mode functions change, and an entry is valid until it
    // leaves the list.
    unsafe { NonNull::new(tailq_first(&raw mut (*wp).modes)) }
}

/// True if the mode of the entry takes commands (send-keys -X).
fn mode_has_command(wme: NonNull<window_mode_entry>) -> bool {
    // SAFETY: the caller gives an entry of the list of modes, and its mode is a mode static.
    unsafe { (*(*wme.as_ptr()).mode).command.is_some() }
}

/// The name of the key table of the mode of the entry, or none if the mode has no key table.
fn mode_key_table(wme: NonNull<window_mode_entry>) -> Option<Vec<u8>> {
    // SAFETY: the caller gives an entry of the list of modes, and its mode is a mode static. The
    // function of the mode gives a C string that stays valid, and the bytes are copied here.
    unsafe {
        let key_table = (*(*wme.as_ptr()).mode).key_table?;
        let name = key_table(wme.as_ptr());
        Some(CStr::from_ptr(name.cast()).to_bytes().to_vec())
    }
}

/// The pointer of a client, or null.
fn client_ptr(c: Option<ClientId>) -> *mut client {
    c.map_or(null_mut(), client_ptr_any)
}

/// Send a key to a pane (adapter for the pane code, which takes raw pointers).
fn pane_key(
    wp: PaneId,
    tc: Option<ClientId>,
    target: &cmd_find_state,
    key: key_code,
    m: Option<&mut mouse_event>,
) -> i32 {
    // SAFETY: the pointers are the ones that the tables give just now, and the pane code uses
    // them for this call only. The mouse event is null or a valid event.
    unsafe {
        window_pane_key_id(
            wp,
            client_ptr(tc),
            target.s_ptr(),
            target.wl_ptr(),
            key,
            m.map_or(null_mut(), std::ptr::from_mut),
        )
    }
}

/// The ID of an item that the queue code gave as a pointer, or none for null.
fn item_id_of(item: *mut cmdq_item) -> Option<CmdqItemId> {
    // SAFETY: the queue code gives null or the pointer of an item that is in a queue.
    NonNull::new(item).map(|item| unsafe { cmdq_item_id_of(item.as_ptr()) })
}

/// The number option `name` of a session.
fn session_number(s: Option<SessionId>, name: &str) -> Option<i64> {
    with_state(|st| {
        st.sessions
            .with_any(s?, |s| s.options.as_ref().map(|oo| oo.get().number(name)))
    })
    .flatten()
}

/// Send the key to the pane of the target, or run the binding of the key in the key table of the
/// mode of the pane, or make the client handle it (-K). It gives back the item that the next key
/// goes after.
pub fn cmd_send_keys_inject_key(
    item: CmdqItemId,
    mut after: Option<CmdqItemId>,
    args: &args,
    key: key_code,
) -> Option<CmdqItemId> {
    let mut target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let wp = target.wp?;

    if args.has(b'K') {
        let tc = client_ptr(tc);
        if tc.is_null() {
            return Some(item);
        }
        let event = Box::into_raw(Box::new(key_event {
            client: null_mut(),
            key: key | KEYC_SENT,
            m: mouse_event::default(),
            buf: null_mut(),
            len: 0,
        }));
        let mut new_after = after.map_or(null_mut(), cmdq_item_ptr);
        // SAFETY: `tc` is the pointer of a client that the table gave just now. `event` is a new
        // event that the client code keeps if it queues it (the callback of the queue frees it) and
        // leaves to us if it does not (a result of 0). `new_after` is null or the pointer of an item.
        unsafe {
            if after.is_none() {
                if server_client_handle_key(tc, event) != 0 {
                    return Some(item);
                }
            } else if server_client_handle_key_after(tc, event, new_after, &raw mut new_after) != 0
            {
                return item_id_of(new_after);
            }
            free_((*event).buf);
            drop(Box::from_raw(event));
        }
        return Some(item);
    }

    let Some(wme) = pane_first_mode(wp) else {
        if pane_key(wp, tc, &target, key, None) != 0 {
            return None;
        }
        return Some(item);
    };
    let Some(table_name) = mode_key_table(wme) else {
        if pane_key(wp, tc, &target, key, None) != 0 {
            return None;
        }
        return Some(item);
    };

    // The table is made if it is not there (as the mode needs it).
    if let Some(table) = key_tables_get(&table_name, true) {
        let bd = key_bindings_get(table, key & !KEYC_MASK_FLAGS);
        if !bd.is_null() {
            let ptr = key_table_ptr(table);
            // SAFETY: `ptr` is the pointer of a table that the index holds. The reference that
            // this takes keeps the table (and so the binding `bd`, which only a remove of the
            // key or of the table frees) while the binding runs, and it is given back after.
            // `after` is null or the pointer of an item, and the client pointer is the one of a
            // client in the table or null. The target is a local copy that the call copies.
            unsafe {
                key_bindings_ref_table(ptr);
                after = item_id_of(key_bindings_dispatch(
                    bd,
                    after.map_or(null_mut(), cmdq_item_ptr),
                    client_ptr(tc),
                    null_mut(),
                    &raw mut target,
                ));
                key_bindings_unref_table(ptr);
            }
        }
    }
    after
}

/// Send the keys of a string: the key that it names, or else its characters (-l), or the byte of
/// a hexadecimal number (-H).
pub fn cmd_send_keys_inject_string(
    item: CmdqItemId,
    mut after: Option<CmdqItemId>,
    args: &args,
    i: u32,
) -> Option<CmdqItemId> {
    let s = args.string(i).unwrap_or_default();

    if args.has(b'H') {
        let mut endptr: *mut u8 = null_mut();
        // SAFETY: `s` is a C string, and `endptr` is a pointer that `strtol` sets into it.
        let n = unsafe { strtol(s.as_ptr().cast(), &raw mut endptr, 16) };
        // SAFETY: `endptr` points into the string `s`, up to its NUL.
        if s.is_empty() || !(0..=0xff).contains(&n) || unsafe { *endptr } != b'\0' {
            return Some(item);
        }
        return cmd_send_keys_inject_key(item, after, args, KEYC_LITERAL | n as u64);
    }

    let mut literal = args.has(b'l');
    if !literal {
        let key = key_string_lookup_string(s.to_bytes());
        if key != KEYC_NONE && key != KEYC_UNKNOWN {
            after = cmd_send_keys_inject_key(item, after, args, key);
            if after.is_some() {
                return after;
            }
        }
        literal = true;
    }
    if literal {
        for ud in utf8_from_bytes(s.to_bytes()) {
            let key: key_code = if ud.size == 1 && ud.data[0] <= 0x7f {
                ud.data[0] as _
            } else {
                let (state, uc) = utf8_from_data(&ud);
                if state != utf8_state::UTF8_DONE {
                    continue;
                }
                uc as _
            };
            after = cmd_send_keys_inject_key(item, after, args, key);
        }
    }
    after
}

fn cmd_send_keys_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let Some(wp) = target.wp else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let Some(event) = cmdq_get_event_id(item) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let mut m = event.m;
    let wme = pane_first_mode(wp);
    let mut after = Some(item);
    let mut np: u32 = 1;
    let count = args.count();

    // A read-only client must not send keys: check the client that runs the command as well
    // as the target client (with -c or the best client they are not the same).
    let readonly = |c: Option<ClientId>| {
        c.and_then(client_flags_and_session)
            .is_some_and(|(flags, _)| flags.intersects(client_flag::READONLY))
    };
    let issuer = cmdq_get_client_id(item);
    let issuer_readonly = readonly(issuer);
    if (issuer_readonly || readonly(tc)) && !args.has(b'X') {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'N') {
        let mut cause: *mut u8 = null_mut();
        // SAFETY: the arguments live for this call and the call only reads them. The item
        // pointer is the one of the item that runs, and `cause` is an out pointer.
        unsafe {
            np = args_strtonum_and_expand(
                std::ptr::from_ref(args).cast_mut(),
                b'N',
                1,
                i64::from(u32::MAX),
                cmdq_item_ptr(item),
                &raw mut cause,
            ) as u32;
            if !cause.is_null() {
                cmdq_error_id!(item, "repeat count {}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        if let Some(wme) = wme
            && (args.has(b'X') || count == 0)
        {
            if !mode_has_command(wme) {
                cmdq_error_id!(item, "not in a mode");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            // SAFETY: `wme` is an entry of the list of modes of the pane, valid until the mode
            // leaves, and nothing here runs mode code.
            unsafe { (*wme.as_ptr()).prefix = np };
        }
    }

    if args.has(b'X') {
        let Some(wme) = wme.filter(|&wme| mode_has_command(wme)) else {
            cmdq_error_id!(item, "not in a mode");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        // The mode refuses the copy commands for a read-only client: give it the issuer then.
        let c = client_ptr(if issuer_readonly { issuer } else { tc });
        // SAFETY: `wme` is an entry of the list of modes of the pane, and the mode has a command
        // function (checked above). The pointers are the ones that the tables give just now, `args`
        // is only read by the mode, and the mouse event is null or the local copy, which the mode
        // reads for this call only.
        unsafe {
            if let Some(command) = (*(*wme.as_ptr()).mode).command {
                command(
                    wme,
                    c,
                    target.s_ptr(),
                    target.wl_ptr(),
                    std::ptr::from_ref(args).cast_mut(),
                    if m.valid { &raw mut m } else { null_mut() },
                );
            }
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'M') {
        let mut s: *mut session = null_mut();
        // SAFETY: `m` is the local copy of the mouse event, and `s` is an out pointer.
        let mouse_wp = unsafe { cmd_mouse_pane(&raw mut m, &raw mut s, null_mut()) };
        let Some(mouse_wp) = mouse_wp else {
            cmdq_error_id!(item, "no mouse target");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        let key = m.key;
        // SAFETY: the pointers are the ones that the tables give just now, and the pane code uses
        // them for this call only (the session is the one of the mouse; the winlink is the one of
        // the target, as in tmux).
        unsafe {
            window_pane_key(
                mouse_wp.as_ptr(),
                client_ptr(tc),
                s,
                target.wl_ptr(),
                key,
                &raw mut m,
            );
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if std::ptr::eq(self_.entry, &CMD_SEND_PREFIX_ENTRY) {
        let name = if args.has(b'2') { "prefix2" } else { "prefix" };
        let key =
            u64::try_from(session_number(target.s, name).unwrap_or_default()).unwrap_or_default();
        cmd_send_keys_inject_key(item, Some(item), args, key);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'R') {
        let ictx = with_state(|st| {
            st.panes.with_mut(wp, |p| {
                colour_palette_clear(Some(&mut p.palette));
                p.ictx
            })
        });
        if let Some(ictx) = ictx {
            // SAFETY: `ictx` is the input context of the pane, which the pane owns while it is in
            // the table.
            unsafe { input_reset(ictx, 1) };
        }
        with_state(|st| {
            st.panes.with_mut(wp, |p| {
                p.flags |= window_pane_flags::PANE_STYLECHANGED
                    | window_pane_flags::PANE_THEMECHANGED
                    | window_pane_flags::PANE_REDRAW;
            })
        });
    }

    if count == 0 {
        if args.has(b'N') || args.has(b'R') {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        after = args.has(b'K').then_some(item);
        while np != 0 {
            after = cmd_send_keys_inject_key(item, after, args, event.key);
            np -= 1;
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    while np != 0 {
        for i in 0..count {
            after = cmd_send_keys_inject_string(item, after, args, i);
        }
        np -= 1;
    }

    cmd_retval::CMD_RETURN_NORMAL
}
