// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use super::cmd_attach_session::cmd_attach_session;
use crate::libc::{sscanf_size, tcgetattr_fd};
use crate::options_::*;
use crate::*;

const NEW_SESSION_TEMPLATE: &[u8] = b"#{session_name}:";

pub static CMD_NEW_SESSION_ENTRY: cmd_entry = cmd_entry {
    name: "new-session",
    alias: Some("new"),

    args: args_parse::new("Ac:dDe:EF:f:n:Ps:t:x:Xy:", 0, -1, None),
    usage: "[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_STARTSERVER,
    exec: CmdExec::Safe(cmd_new_session_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_HAS_SESSION_ENTRY: cmd_entry = cmd_entry {
    name: "has-session",
    alias: Some("has"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_has_session_exec),

    source: cmd_entry_flag::zeroed(),
};

fn cmd_has_session_exec(_self: &cmd, _item: CmdqItemId) -> cmd_retval {
    // cmd_find_target() will fail if the session cannot be found,
    // so always return success here.
    cmd_retval::CMD_RETURN_NORMAL
}

/// Expand a template for the client of an item (no session, window or pane).
fn cmd_new_session_expand(item: CmdqItemId, c: Option<ClientId>, template: &[u8]) -> Vec<u8> {
    let mut ft = FormatTree::new(
        cmdq_get_client_id(item),
        Some(item),
        FORMAT_NONE,
        format_flags::empty(),
    );
    ft.defaults(c, None, None, None);
    ft.expand(template)
}

/// The width or the height from -x or -y: a number from 1, or "-" for the size of the client
/// (`client_size`, or `none` if there is no client). The error is the text of `strtonum`.
fn cmd_new_session_size(
    value: &[u8],
    client_size: Option<u32>,
    none: u32,
) -> Result<u32, &'static CStr> {
    if value == b"-" {
        return Ok(client_size.unwrap_or(none));
    }
    let value = std::str::from_utf8(value).map_err(|_| c"invalid")?;
    strtonum_(value, 1, u16::MAX).map(u32::from)
}

fn cmd_new_session_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let c = cmdq_get_client_id(item);
    let count = args.count();
    let value = |flag| args.flag_values(flag).last();

    // A bare `retmux` (no flag, no argument, a client not attached yet), the first after a restore,
    // attaches to the restored session as `-A -s NAME` does.
    if let Some(c) = c
        && with_state(|st| st.clients.with_any(c, client_session_id))
            .flatten()
            .is_none()
        && count == 0
        && args.flag_entries().next().is_none()
        && let Some(target) = persist_take_restored_target()
    {
        return cmd_attach_session(
            item,
            Some(target.as_bytes()),
            false,
            false,
            false,
            None,
            false,
            None,
        );
    }

    if args.has(b't') && (count != 0 || args.has(b'n')) {
        cmdq_error_id!(item, "command or window name given with target");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // check_name has seen that a name is valid UTF-8, so clean_name gives a name.
    let mut wname: Option<String> = None;
    if let Some(tmp) = value(b'n').and_then(args_value::as_bytes) {
        let ename = cmd_new_session_expand(item, c, tmp);
        if !check_name_bytes(&ename) {
            invalid_name_error_id(item, "window", &ename);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        wname = Some(clean_name_bytes(&ename, false).unwrap_or_default());
    }
    let mut sname: Option<String> = None;
    if let Some(tmp) = value(b's').and_then(args_value::as_bytes) {
        let ename = cmd_new_session_expand(item, c, tmp);
        if !check_name_bytes(&ename) {
            invalid_name_error_id(item, "session", &ename);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        sname = clean_name_bytes(&ename, false);
    }
    if args.has(b'A') {
        let as_ = match sname.as_deref() {
            Some(nn) => find_session_id_by_name(nn),
            None => target.s,
        };
        if let Some(as_) = as_ {
            // The session ID: a name can be empty or have a ':' or a '.'.
            let target = format!("${}", as_.0);
            return cmd_attach_session(
                item,
                Some(target.as_bytes()),
                args.has(b'D'),
                args.has(b'X'),
                false,
                value(b'c').and_then(args_value::as_c_str),
                args.has(b'E'),
                value(b'f').and_then(args_value::as_c_str),
            );
        }
    }
    if let Some(sname) = sname.as_deref()
        && find_session_id_by_name(sname).is_some()
    {
        cmdq_error_id!(item, "duplicate session: {sname}");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Is this going to be part of a session group? `group` is the name that is given, `groupwith`
    // the session of the target, `sg` the name of the group that exists, and `prefix` the prefix of
    // the names of the new session.
    let group = value(b't').and_then(args_value::as_bytes);
    let mut groupwith = None;
    let mut sg: Option<Rc<str>> = None;
    let mut prefix = None;
    if let Some(group) = group {
        groupwith = target.s;
        sg = match groupwith {
            None => {
                let name = String::from_utf8_lossy(group);
                // The name of the group, if there is one (the lossy name is the one that was
                // looked for).
                with_session_group(&name, |g| Rc::<str>::from(&*g.name))
            }
            Some(groupwith) => session_group_of(groupwith),
        };
        prefix = if let Some(sg) = &sg {
            Some(sg.to_string())
        } else if let Some(groupwith) = groupwith {
            with_state(|st| st.sessions.with_any(groupwith, |s| s.name.to_string()))
        } else {
            if !check_name_bytes(group) {
                invalid_name_error_id(item, "session group", group);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            Some(clean_name_bytes(group, false).unwrap_or_default())
        };
    }

    // Set -d if no client.
    let mut detached = args.has(b'd');
    let mut is_control = false;
    let client = c.and_then(|c| {
        with_state(|st| {
            st.clients.with_any(c, |c| {
                (
                    c.fd_raw(),
                    c.flags,
                    c.tty.sx,
                    c.tty.sy,
                    client_session_id(c),
                )
            })
        })
    });
    if c.is_none() {
        detached = true;
    } else if client.is_some_and(|(_, flags, ..)| flags.intersects(client_flag::CONTROL)) {
        is_control = true;
    }

    // Is this client already attached?
    let already_attached = client.is_some_and(|(.., session)| session.is_some());

    // Get the new session working directory.
    let cwd = match value(b'c').and_then(args_value::as_bytes) {
        Some(tmp) => {
            let cwd = cmd_new_session_expand(item, c, tmp);
            CString::new(until_nul(&cwd)).unwrap_or_default()
        }
        None => server_client_get_cwd_id(c, None),
    };

    // If this is a new client, check for nesting and save the termios
    // settings (part of which is used for new windows in this session).
    //
    // tcgetattr() is used rather than using tty.tio since if the client is
    // detached, tty_open won't be called. It must be done before opening
    // the terminal as that calls tcsetattr() to prepare for tmux taking
    // over.
    let mut tio = None;
    if let Some(c) = c
        && !detached
        && !already_attached
        && let Some((fd, flags, ..)) = client
        && fd != -1
        && !flags.intersects(client_flag::CONTROL)
    {
        if server_client_check_nested_id(c) {
            cmdq_error_id!(
                item,
                "sessions should be nested with care, unset $TMUX to force"
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let Some(termios) = tcgetattr_fd(fd) else {
            fatal("tcgetattr failed");
        };
        tio = Some(termios);
    }

    // Open the terminal if necessary.
    if let Some(c) = c
        && !detached
        && !already_attached
        && let Err(cause) = server_client_open(c)
    {
        cmdq_error_id!(item, "open terminal failed: {}", _b(&cause));
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Get default session size.
    let (client_sx, client_sy) =
        client.map_or((None, None), |(_, _, sx, sy, _)| (Some(sx), Some(sy)));
    let mut dsx = match value(b'x').and_then(args_value::as_bytes) {
        Some(tmp) => match cmd_new_session_size(tmp, client_sx, 80) {
            Ok(dsx) => dsx,
            Err(cause) => {
                cmdq_error_id!(item, "width {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        },
        None => 80,
    };
    let mut dsy = match value(b'y').and_then(args_value::as_bytes) {
        Some(tmp) => match cmd_new_session_size(tmp, client_sy, 24) {
            Ok(dsy) => dsy,
            Err(cause) => {
                cmdq_error_id!(item, "height {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        },
        None => 24,
    };

    // Find new session size.
    let (mut sx, mut sy);
    if !detached
        && !is_control
        && let Some((_, _, csx, csy, _)) = client
    {
        sx = csx;
        sy = csy;
        if sy > 0 && options_global_s_number("status") != 0 {
            sy -= 1;
        }
    } else {
        let default_size =
            CString::new(options_global_s_string("default-size")).unwrap_or_default();
        match sscanf_size(&default_size) {
            None => {
                sx = dsx;
                sy = dsy;
            }
            Some([default_sx, default_sy]) => {
                sx = default_sx;
                sy = default_sy;
                if args.has(b'x') {
                    sx = dsx;
                }
                if args.has(b'y') {
                    sy = dsy;
                }
            }
        }
    }
    if sx == 0 {
        sx = 1;
    }
    if sy == 0 {
        sy = 1;
    }

    // Create the new session.
    let mut oo = options_create_session();
    if args.has(b'x') || args.has(b'y') {
        if !args.has(b'x') {
            dsx = sx;
        }
        if !args.has(b'y') {
            dsy = sy;
        }
        oo.set_string("default-size", false, format!("{dsx}x{dsy}").as_bytes());
    }
    let mut env = Environ::new();
    if let Some(c) = c
        && !args.has(b'E')
    {
        environ_update_global_id(c, &mut env);
    }
    for av in args.flag_values(b'e') {
        env.put(av.as_string().to_bytes(), environ_flags::empty());
    }
    // The session owns the environment from now on.
    let s = session_create_id(
        prefix.as_deref(),
        sname.as_deref(),
        &cwd,
        env,
        Some(oo),
        tio,
    );

    // Spawn the initial window only if there are no windows to share.
    if sg.is_none() && groupwith.is_none() {
        let spec = WindowSpec {
            item: Some(item),
            s,
            wl: None,
            tc: if detached { None } else { c },
            name: wname.as_deref().map(str::as_bytes),
            argv: args.to_vector(),
            environ: Environ::new(),
            idx: -1,
            cwd: value(b'c').map(args_value::as_string),
            flags: spawn_flags::empty(),
        };
        if let Err(cause) = spawn_window_spec(&spec) {
            session_destroy_id(s, false, "cmd_new_session_exec");
            cmdq_error_id!(item, "create window failed: {}", cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    // If a target session is given, this is to be part of a session group,
    // so add it to the group, which gives it the windows.
    if let Some(group) = group {
        let sg = match (sg, groupwith) {
            (Some(sg), _) => sg,
            (None, Some(groupwith)) => {
                let base = with_state(|st| {
                    st.sessions
                        .with_any(groupwith, |s| Rc::<str>::from(&*s.name))
                })
                .unwrap_or_default();
                // An older group can have the name of the session: do not join it.
                let mut name = base.clone();
                let mut idx = 1u32;
                while session_group_exists(&name) {
                    name = format!("{base}-{idx}").into();
                    idx += 1;
                }
                session_group_new(&name);
                session_group_add_id(&name, groupwith);
                name
            }
            (None, None) => {
                let name = Rc::<str>::from(&*String::from_utf8_lossy(group));
                session_group_new(&name);
                name
            }
        };
        session_group_add_id(&sg, s);
    }
    events_fire_session("session-created", s);

    // Set the client to the new session. If a command client exists, it is
    // taking this session and needs to get MSG_READY and stay around.
    if !detached && let Some(c) = c {
        if let Some(fflag) = value(b'f').and_then(args_value::as_c_str) {
            server_client_set_flags_id(c, fflag);
        }
        if !already_attached {
            server_client_send_ready_id(c);
        } else {
            client_save_last_session_id(c);
        }
        server_client_set_session(c, Some(s));
        if !cmdq_get_flags_id(item).intersects(cmdq_state_flags::CMDQ_STATE_REPEAT) {
            server_client_set_key_table(c, None);
        }
    }

    // Print if requested.
    if args.has(b'P') {
        let template = value(b'F')
            .and_then(args_value::as_bytes)
            .unwrap_or(NEW_SESSION_TEMPLATE);
        let mut ft = FormatTree::new(
            cmdq_get_client_id(item),
            Some(item),
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(c, Some(s), session_curw(s), None);
        cmdq_print_bytes_id(item, &ft.expand(template));
    }

    if !detached && let Some(c) = c {
        with_state(|st| {
            st.clients
                .with_mut_any(c, |c| c.flags |= client_flag::ATTACHED)
        });
    }
    if !args.has(b'd') {
        cmdq_set_current_id(
            item,
            cmd_find_state::from_session(s, cmd_find_flags::empty()),
        );
    }

    let fs = cmd_find_state::from_session(s, cmd_find_flags::empty());
    cmdq_insert_hook_id(item, Some(&fs), format_args!("after-new-session"));

    if CFG_FINISHED.load(atomic::Ordering::Acquire) {
        cfg_show_causes_id(Some(s), false);
    }

    cmd_retval::CMD_RETURN_NORMAL
}
