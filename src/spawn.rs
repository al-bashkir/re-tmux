// Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::compat::{closefrom, fdforkpty::fdforkpty};
use crate::libc::{
    _exit, SIG_BLOCK, SIG_SETMASK, STDERR_FILENO, STDIN_FILENO, TCSANOW, VERASE, close, execl,
    execvp, sigfillset, sigprocmask, strrchr, tcgetattr, tcsetattr,
};
use crate::options_::*;
#[cfg(feature = "utempter")]
use crate::utempter::utempter_add_record;
use crate::*;

pub unsafe fn spawn_log(from: &str, sc: *mut spawn_context) {
    unsafe {
        let s = (*sc).s;
        let wl = (*sc).wl;
        let wp0 = (*sc).wp0;
        let name = if (*sc).name.is_null() {
            c!("none")
        } else {
            (*sc).name
        };
        type tmp_type = [u8; 128];
        let mut tmp = MaybeUninit::<tmp_type>::uninit();

        log_debug!("{}: name={}, flags={:#x}", from, _s(name), (*sc).flags);

        if !wl.is_null() && !wp0.is_null() {
            _ = xsnprintf_!(
                tmp.as_mut_ptr().cast(),
                size_of::<tmp_type>(),
                "wl={} wp0=%{}",
                (*wl).idx,
                (*wp0).id,
            );
        } else if !wl.is_null() {
            _ = xsnprintf_!(
                tmp.as_mut_ptr().cast(),
                size_of::<tmp_type>(),
                "wl={} wp0=none",
                (*wl).idx,
            );
        } else if !wp0.is_null() {
            _ = xsnprintf_!(
                tmp.as_mut_ptr().cast(),
                size_of::<tmp_type>(),
                "wl=none wp0=%{}",
                (*wp0).id,
            );
        } else {
            _ = xsnprintf_!(
                tmp.as_mut_ptr().cast(),
                size_of::<tmp_type>(),
                "wl=none wp0=none",
            );
        }
        log_debug!(
            "{}: s=${} {} idx={}",
            from,
            (*s).id,
            _s(tmp.as_ptr().cast::<i8>()),
            (*sc).idx
        );
    }
}

/// Fire the event for a new pane, with its command and current path.
unsafe fn spawn_fire_pane_created(sc: *mut spawn_context, wp: *mut window_pane) {
    unsafe {
        let mut ep = event_payload_create();
        let mut fs: cmd_find_state = zeroed();

        cmd_find_from_winlink_pane(&raw mut fs, (*sc).wl, wp, cmd_find_flags::empty());
        event_payload_set_target(&mut ep, &raw const fs);
        event_payload_set_session(&mut ep, "session", (*sc).s);
        event_payload_set_window(&mut ep, "window", (*wp).window);
        event_payload_set_int(&mut ep, "window_index", (*(*sc).wl).idx);
        event_payload_set_pane(&mut ep, "pane", wp);

        let cmd = if (*wp).argc != 0 {
            cmd_stringify_argv((*wp).argc, (*wp).argv)
        } else {
            String::new()
        };
        if !cmd.is_empty() {
            event_payload_set_string(&mut ep, "pane_command", cmd.as_bytes());
        } else if !(*wp).shell.is_null() {
            event_payload_set_string(
                &mut ep,
                "pane_command",
                CStr::from_ptr((*wp).shell.cast()).to_bytes(),
            );
        }

        if !(*wp).cwd.is_null() {
            event_payload_set_string(
                &mut ep,
                "pane_current_path",
                CStr::from_ptr((*wp).cwd.cast()).to_bytes(),
            );
        }

        let flags = (*sc).flags;
        event_payload_set_int(
            &mut ep,
            "created_empty",
            flags.intersects(SPAWN_EMPTY) as i32,
        );
        event_payload_set_int(
            &mut ep,
            "created_respawn",
            flags.intersects(SPAWN_RESPAWN) as i32,
        );

        events_fire("pane-created", ep);
    }
}

pub unsafe fn spawn_window(sc: *mut spawn_context, cause: *mut *mut u8) -> *mut winlink {
    unsafe {
        let s = (*sc).s;
        let mut idx = (*sc).idx;
        let mut w: *mut window;

        spawn_log("spawn_window", sc);

        // If the window already exists, we are respawning, so destroy all the
        // panes except one.
        if (*sc).flags.intersects(spawn_flags::SPAWN_RESPAWN) {
            w = (*(*sc).wl).window;
            if !(*sc).flags.intersects(SPAWN_KILL)
                && tailq_foreach::<_, discr_entry>(&raw mut (*w).panes)
                    .map(NonNull::as_ptr)
                    .any(|wp| (*wp).fd != -1)
            {
                *cause = format_nul!("window {}:{} still active", (*s).name, (*(*sc).wl).idx,);
                return null_mut();
            }

            (*sc).wp0 = tailq_first(&raw mut (*w).panes);
            tailq_remove::<_, discr_entry>(&raw mut (*w).panes, (*sc).wp0);

            layout_free(w, false);
            window_destroy_panes(w);

            tailq_insert_head::<_, discr_entry>(&raw mut (*w).panes, (*sc).wp0);
            window_pane_resize((*sc).wp0, (*w).sx, (*w).sy);

            layout_init(w, (*sc).wp0);
            (*w).active = null_mut();
            window_set_active_pane(w, (*sc).wp0, 0);
        }

        // Otherwise we have no window so we will need to create one. First
        // check if the given index already exists and destroy it if so.
        if !(*sc).flags.intersects(SPAWN_RESPAWN) && idx != -1 {
            let wl = winlink_find_by_index(&raw mut (*s).windows, idx);
            if !wl.is_null() && !(*sc).flags.intersects(SPAWN_KILL) {
                *cause = format_nul!("index {} in use", idx);
                return null_mut();
            }
            if !wl.is_null() {
                // Can't use session_detach as it won't detach the only window.
                (*wl).flags &= !WINLINK_ALERTFLAGS;
                events_fire_winlink("window-unlinked", wl);
                winlink_stack_remove(&raw mut (*s).lastw, wl);
                winlink_remove(&raw mut (*s).windows, wl);

                if (*s).curw == wl {
                    (*s).curw = null_mut();
                    (*sc).flags &= !SPAWN_DETACHED;
                }
            }
        }

        // Then create a window if needed.
        if !(*sc).flags.intersects(SPAWN_RESPAWN) {
            if idx == -1 {
                idx = -1 - options_get_number_((*s).options_ptr(), "base-index") as i32;
            }
            (*sc).wl = winlink_add(&raw mut (*s).windows, idx);
            if (*sc).wl.is_null() {
                *cause = format_nul!("couldn't add window {}", idx);
                return null_mut();
            }
            let mut sx = 0u32;
            let mut sy = 0u32;
            let mut xpixel = 0u32;
            let mut ypixel = 0u32;
            default_window_size(
                (*sc).tc,
                s,
                null_mut(),
                &raw mut sx,
                &raw mut sy,
                &raw mut xpixel,
                &raw mut ypixel,
                None,
            );
            w = window_create(sx, sy, xpixel, ypixel);
            if w.is_null() {
                winlink_remove(&raw mut (*s).windows, (*sc).wl);
                *cause = format_nul!("couldn't create window {idx}");
                return null_mut();
            }
            if (*s).curw.is_null() {
                (*s).curw = (*sc).wl;
            }
            (*(*sc).wl).session = s;
            (*w).latest = (*sc).tc.cast();
            winlink_set_window((*sc).wl, w);
        } else {
            w = null_mut();
        }
        (*sc).flags |= SPAWN_NONOTIFY;

        // Spawn the pane.
        let wp = spawn_pane(sc, cause);
        if wp.is_null() {
            if !(*sc).flags.intersects(SPAWN_RESPAWN) {
                winlink_remove(&raw mut (*s).windows, (*sc).wl);
            }
            return null_mut();
        }

        // Set the name of the new window.
        if !(*sc).flags.intersects(SPAWN_RESPAWN) {
            free_((*w).name);
            // The name was checked, expanded and cleaned by the command.
            if !(*sc).name.is_null() {
                (*w).name = xstrdup((*sc).name).as_ptr();
                options_set_number((*w).options_ptr(), "automatic-rename", 0);
            } else {
                (*w).name = CString::new(default_window_name(w))
                    .unwrap()
                    .into_raw()
                    .cast();
            }
            window_set_fill_cells(w);
        }

        // Switch to the new window if required.
        if !(*sc).flags.intersects(SPAWN_DETACHED) {
            session_select(s, (*(*sc).wl).idx);
        }

        // Fire notification if new window.
        if !(*sc).flags.intersects(SPAWN_RESPAWN) {
            events_fire_window("window-created", w);
            events_fire_winlink("window-linked", (*sc).wl);
        }

        session_group_synchronize_from(s);
        (*sc).wl
    }
}

pub unsafe fn spawn_pane(sc: *mut spawn_context, cause: *mut *mut u8) -> *mut window_pane {
    unsafe {
        let item = (*sc).item;
        let s = (*sc).s;
        // There is no command queue item when the pane is not made by a command (the editor of
        // a mode): the session of the pane and the client of the context stand in for them.
        let (ts, c) = if item.is_null() {
            (s, (*sc).tc)
        } else {
            ((*cmdq_get_target(item)).s, cmdq_get_client(item))
        };
        let w = (*(*sc).wl).window;
        let new_wp: *mut window_pane;
        let child: *mut Environ;
        let ee: *const EnvironEntry;
        let argv: *mut *mut u8;
        let argvp: *mut *mut u8;
        let argv0: *mut u8;
        let mut cwd: *mut u8;
        let new_cwd: *mut u8;
        let mut cmd: *const u8;
        let argc;
        let mut idx: u32 = 0;
        let mut now: libc::termios = zeroed();
        let hlimit: u32;
        let mut ws: libc::winsize = zeroed();
        let mut set: libc::sigset_t = zeroed();
        let mut oldset: libc::sigset_t = zeroed();
        let key: key_code;

        'complete: {
            spawn_log("spawn_pane", sc);

            if (*sc).flags.intersects(spawn_flags::SPAWN_MODAL) {
                if !(*sc).flags.intersects(spawn_flags::SPAWN_FLOATING) {
                    *cause = format_nul!("modal pane must be floating");
                    return null_mut();
                }
                if !(*w).modal.is_null() {
                    *cause = format_nul!("window already has a modal pane");
                    return null_mut();
                }
            }

            if !(*sc).cwd.is_null() {
                cwd = if item.is_null() {
                    xstrdup((*sc).cwd).as_ptr()
                } else {
                    format_single_cstr(item, (*sc).cwd, c, ts, null_mut(), null_mut())
                };
                if *cwd != b'/' {
                    let mut joined = CStr::from_ptr(server_client_get_cwd(c, ts).cast())
                        .to_bytes()
                        .to_vec();
                    if *cwd != b'\0' {
                        joined.push(b'/');
                    }
                    joined.extend_from_slice(CStr::from_ptr(cwd.cast()).to_bytes());
                    joined.push(b'\0');
                    new_cwd = xstrdup(joined.as_ptr()).as_ptr();
                    free_(cwd);
                    cwd = new_cwd;
                }
            } else if !(*sc).flags.intersects(SPAWN_RESPAWN) {
                cwd = xstrdup(server_client_get_cwd(c, ts)).as_ptr();
            } else {
                cwd = null_mut();
            }

            // If we are respawning then get rid of the old process. Otherwise
            // either create a new cell or assign to the one we are given.
            hlimit = options_get_number_((*s).options_ptr(), "history-limit") as u32;
            if (*sc).flags.intersects(SPAWN_RESPAWN) {
                if (*(*sc).wp0).fd != -1 && !(*sc).flags.intersects(SPAWN_KILL) {
                    window_pane_index((*sc).wp0, &raw mut idx);
                    *cause = format_nul!(
                        "pane {}:{}.{} still active",
                        (*s).name,
                        (*(*sc).wl).idx,
                        idx
                    );
                    free_(cwd);
                    return null_mut();
                }
                if !(*(*sc).wp0).event.is_null() {
                    bufferevent_free((*(*sc).wp0).event);
                    (*(*sc).wp0).event = null_mut();
                }
                if (*(*sc).wp0).fd != -1 {
                    close((*(*sc).wp0).fd);
                    (*(*sc).wp0).fd = -1;
                }
                window_pane_reset_mode_all((*sc).wp0);
                screen_reinit(&mut (*(*sc).wp0).base);
                if !(*(*sc).wp0).ictx.is_null() {
                    input_free((*(*sc).wp0).ictx);
                    (*(*sc).wp0).ictx = null_mut();
                }

                // The old buffer is gone and the new one starts empty, so
                // offsets into the old buffer no longer mean anything. Reset
                // them, and drop output control clients still had queued.
                (*(*sc).wp0).offset.used = 0;
                (*(*sc).wp0).base_offset = 0;
                (*(*sc).wp0).pipe_offset.used = 0;
                for loop_ in all_clients().map(NonNull::as_ptr) {
                    if (*loop_).flags.intersects(client_flag::CONTROL) {
                        control_reset_pane(loop_, (*sc).wp0);
                    }
                }

                new_wp = (*sc).wp0;
                (*new_wp).flags &=
                    !(window_pane_flags::PANE_STATUSREADY | window_pane_flags::PANE_STATUSDRAWN);
            } else {
                if (*sc).lc.is_null() {
                    new_wp = window_add_pane(w, null_mut(), hlimit, (*sc).flags);
                    layout_init(w, new_wp);
                } else {
                    new_wp = window_add_pane(w, (*sc).wp0, hlimit, (*sc).flags);
                    if (*sc).flags.intersects(SPAWN_ZOOM) {
                        layout_assign_pane((*sc).lc, new_wp, 1);
                    } else {
                        layout_assign_pane((*sc).lc, new_wp, 0);
                    }
                }

                if (*sc).flags.intersects(spawn_flags::SPAWN_FLOATING)
                    && !(*new_wp).layout_cell.is_null()
                {
                    (*(*new_wp).layout_cell).flags |= LAYOUT_CELL_FLOATING;
                }
                if (*sc).flags.intersects(spawn_flags::SPAWN_FLOATOVERZOOM) {
                    (*new_wp).flags |= window_pane_flags::PANE_FLOATOVERZOOM;
                }

                // If the window is currently zoomed, window_set_active_pane calls window_unzoom,
                // which copies back the saved_layout_cell. A respawned pane keeps its own.
                if (*w).flags.intersects(window_flag::ZOOMED) {
                    (*new_wp).saved_layout_cell = (*new_wp).layout_cell;
                }
            }

            // Now we have a pane with nothing running in it ready for the new
            // process. Work out the command and arguments and store the working
            // directory.
            if (*sc).argc == 0 && !(*sc).flags.intersects(SPAWN_RESPAWN) {
                cmd = options_get_string_((*s).options_ptr(), "default-command");
                if !cmd.is_null() && *cmd != b'\0' {
                    argc = 1;
                    argv = &raw mut cmd as *mut *mut u8;
                } else {
                    argc = 0;
                    argv = null_mut();
                }
            } else {
                argc = (*sc).argc;
                argv = (*sc).argv;
            }
            if !cwd.is_null() {
                free_((*new_wp).cwd);
                (*new_wp).cwd = cwd;
            }

            // Replace the stored arguments if there are new ones. If not, the
            // existing ones will be used (they will only exist for respawn).
            if argc > 0 {
                cmd_free_argv((*new_wp).argc, (*new_wp).argv);
                (*new_wp).argc = argc;
                (*new_wp).argv = cmd_copy_argv(argc, argv);
            }

            // Create an environment for this pane.
            child = environ_for_session(s, 0);
            if !(*sc).environ.is_null() {
                environ_copy((*sc).environ, child);
            }
            environ_set!(
                child,
                c!("TMUX_PANE"),
                environ_flags::empty(),
                "%{}",
                (*new_wp).id,
            );

            // Then the PATH environment variable. The session one is replaced from
            // the client if there is one because otherwise running "tmux new
            // myprogram" wouldn't work if myprogram isn't in the session's path.
            if !c.is_null() && (*c).session.is_null() {
                // only unattached clients
                ee = environ_find((*c).environ, c!("PATH"));
                if !ee.is_null() {
                    environ_set!(
                        child,
                        c!("PATH"),
                        environ_flags::empty(),
                        "{}",
                        _s((*ee).value_ptr())
                    );
                }
            }
            if environ_find(child, c!("PATH")).is_null() {
                environ_set!(
                    child,
                    c!("PATH"),
                    environ_flags::empty(),
                    "{}",
                    _s(_PATH_DEFPATH)
                );
            }

            // Then the shell. If respawning, use the old one.
            if !(*sc).flags.intersects(SPAWN_RESPAWN) {
                let mut tmp = options_get_string_((*s).options_ptr(), "default-shell");
                if !checkshell_(tmp) {
                    tmp = _PATH_BSHELL;
                }
                free_((*new_wp).shell);
                (*new_wp).shell = xstrdup(tmp).as_ptr();
            }
            environ_set!(
                child,
                c!("SHELL"),
                environ_flags::empty(),
                "{}",
                _s((*new_wp).shell)
            );

            // Log the arguments we are going to use.
            log_debug!("spawn_pane: shell={}", _s((*new_wp).shell));
            if (*new_wp).argc != 0 {
                let cp = cmd_stringify_argv((*new_wp).argc, (*new_wp).argv);
                log_debug!("spawn_pane: cmd={}", cp);
            }
            log_debug!("spawn_pane: cwd={}", _s((*new_wp).cwd));
            cmd_log_argv!((*new_wp).argc, (*new_wp).argv, "spawn_pan");
            environ_log!(child, "spawn_pan: environment ");

            // Initialize the window size.
            memset0(&raw mut ws);
            ws.ws_col = screen_size_x(&raw mut (*new_wp).base) as u16;
            ws.ws_row = screen_size_y(&raw mut (*new_wp).base) as u16;
            ws.ws_xpixel = ((*w).xpixel * ws.ws_col as u32) as u16;
            ws.ws_ypixel = ((*w).ypixel * ws.ws_row as u32) as u16;

            // Block signals until fork has completed.
            sigfillset(&raw mut set);
            sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);

            // If the command is empty, don't fork a child process.
            if (*sc).flags.intersects(SPAWN_EMPTY) {
                (*new_wp).flags |= window_pane_flags::PANE_EMPTY;
                (*new_wp).base.mode &= !mode_flag::MODE_CURSOR;
                (*new_wp).base.mode |= mode_flag::MODE_CRLF;
                // The process of a respawned pane has gone (or is going): its exit must not close the empty pane.
                (*new_wp).pid = 0;
                break 'complete;
            }
            (*new_wp).flags &= !window_pane_flags::PANE_EMPTY;

            // Store current working directory and change to new one.
            let home = find_home();
            let path = std::env::current_dir();
            let mut actual_cwd: *const u8 = std::ptr::null();
            if path.is_ok() {
                if std::env::set_current_dir(cstr_to_os((*new_wp).cwd)).is_ok() {
                    actual_cwd = (*new_wp).cwd;
                } else if let Some(home) = home
                    && std::env::set_current_dir(cstr_to_os(home.as_ptr().cast())).is_ok()
                {
                    actual_cwd = home.as_ptr().cast();
                } else if std::env::set_current_dir("/").is_ok() {
                    actual_cwd = c!("/");
                }
            }
            // Change back to the old working directory, or home, or /.
            let restore_cwd = || {
                if !actual_cwd.is_null()
                    && !path
                        .as_ref()
                        .is_ok_and(|p| std::env::set_current_dir(p).is_ok())
                    && !home.is_some_and(|h| {
                        std::env::set_current_dir(cstr_to_os(h.as_ptr().cast())).is_ok()
                    })
                {
                    let _ = std::env::set_current_dir("/");
                }
            };

            // Fork the new process.
            (*new_wp).pid = fdforkpty(
                PTM_FD,
                &raw mut (*new_wp).fd,
                (*new_wp).tty.as_mut_ptr(),
                null_mut(),
                &raw mut ws,
            );
            if (*new_wp).pid == -1 {
                restore_cwd();
                *cause = format_nul!("fork failed: {}", strerror(errno!()));
                (*new_wp).fd = -1;
                if !(*sc).flags.intersects(SPAWN_RESPAWN) {
                    server_client_remove_pane(new_wp);
                    layout_close_pane(new_wp);
                    window_remove_pane(w, new_wp);
                }
                sigprocmask(SIG_SETMASK, &raw mut oldset, null_mut());
                environ_free(child);
                return null_mut();
            }

            // In the parent process, everything is done now. Change the
            // working directory back.
            if (*new_wp).pid != 0 {
                restore_cwd();
                #[cfg(all(feature = "systemd", feature = "cgroups"))]
                {
                    // Move the child process into a new cgroup for systemd-oomd
                    // isolation.
                    if (systemd_move_pid_to_new_cgroup((*new_wp).pid, cause) < 0) {
                        log_debug!(
                            "{}: moving pane to new cgroup failed: {}",
                            _s(__func__),
                            _s(*cause)
                        );
                        free_(*cause);
                    }
                }
                break 'complete;
            }

            // Child process. Set PWD to the working directory.
            if !actual_cwd.is_null() {
                environ_set_cstr(child, c!("PWD"), environ_flags::empty(), actual_cwd);
            }

            // Update terminal escape characters from the session if available and
            // force VERASE to tmux's backspace.
            if tcgetattr(STDIN_FILENO, &raw mut now) != 0 {
                _exit(1);
            }
            if let Some(tio) = &(*s).tio {
                memcpy__(now.c_cc.as_mut_ptr(), tio.c_cc.as_ptr());
            }
            key = options_get_number_(GLOBAL_OPTIONS, "backspace") as u64;
            if key >= 0x7f {
                now.c_cc[VERASE] = b'\x7f';
            } else {
                now.c_cc[VERASE] = key as u8;
            }
            // Both supported targets (Linux, macOS) have IUTF8.
            now.c_iflag |= crate::libc::IUTF8;
            if tcsetattr(STDIN_FILENO, TCSANOW, &now) != 0 {
                _exit(1);
            }

            // Clean up file descriptors and signals and update the environment.
            proc_clear_signals(SERVER_PROC, 1);
            closefrom(STDERR_FILENO + 1);
            sigprocmask(SIG_SETMASK, &raw mut oldset, null_mut());
            log_close();
            environ_push(&*child);

            // If given multiple arguments, use execvp(). Copy the arguments to
            // ensure they end in a NULL.
            if (*new_wp).argc != 0 && (*new_wp).argc != 1 {
                argvp = cmd_copy_argv((*new_wp).argc, (*new_wp).argv);
                execvp((*argvp).cast(), argvp.cast());
                _exit(1);
            }

            // If one argument, pass it to $SHELL -c. Otherwise create a login
            // shell.
            let cp = strrchr((*new_wp).shell, b'/' as i32);
            if (*new_wp).argc == 1 {
                let tmp = *(*new_wp).argv;
                argv0 = if !cp.is_null() && *cp.add(1) != b'\0' {
                    format_nul!("{}", _s(cp.add(1)))
                } else {
                    format_nul!("{}", _s((*new_wp).shell))
                };
                execl(
                    (*new_wp).shell.cast(),
                    argv0.cast(),
                    c!("-c"),
                    tmp,
                    null_mut::<u8>(),
                );
                _exit(1);
            }
            argv0 = if !cp.is_null() && *cp.add(1) != b'\0' {
                format_nul!("-{}", _s(cp.add(1)))
            } else {
                format_nul!("-{}", _s((*new_wp).shell))
            };
            execl((*new_wp).shell.cast(), argv0.cast(), null_mut::<u8>());
            _exit(1);
        }

        // complete:
        #[cfg(feature = "utempter")]
        {
            if !(*new_wp).flags.intersects(window_pane_flags::PANE_EMPTY) {
                let cp = format_nul!("tmux({}).%{}", std::process::id() as c_long, (*new_wp).id);
                utempter_add_record((*new_wp).fd, cp);
                kill(std::process::id() as i32, SIGCHLD);
                free_(cp);
            }
        }

        (*new_wp).flags &= !window_pane_flags::PANE_EXITED;

        sigprocmask(SIG_SETMASK, &raw mut oldset, null_mut());
        window_pane_set_event(new_wp);

        environ_free(child);
        spawn_fire_pane_created(sc, new_wp);

        if (*sc).flags.intersects(SPAWN_RESPAWN) {
            return new_wp;
        }
        if (*sc).flags.intersects(spawn_flags::SPAWN_MODAL) {
            (*w).modal_last = (*w).active;
            (*w).modal = new_wp;
            window_redraw_active_switch(w, new_wp);
            if (*sc).flags.intersects(SPAWN_NONOTIFY) {
                window_set_active_pane(w, new_wp, 0);
            } else {
                window_set_active_pane(w, new_wp, 1);
            }
        } else if (!(*sc).flags.intersects(SPAWN_DETACHED) || (*w).active.is_null())
            && (*w).modal.is_null()
        {
            if (*sc).flags.intersects(SPAWN_NONOTIFY) {
                window_set_active_pane(w, new_wp, 0);
            } else {
                window_set_active_pane(w, new_wp, 1);
            }
        }
        if !(*sc).flags.intersects(SPAWN_NONOTIFY) {
            events_fire_window("window-layout-changed", w);
        }

        new_wp
    }
}

/// Called with the new text when the editor of `spawn_editor` has finished, or with a null buffer
/// if it failed. The callback owns the buffer (it is made by malloc).
pub type spawn_finish_edit_cb = Option<unsafe fn(*mut u8, usize, *mut c_void)>;

/// An editor that runs in a pane. It is kept in the pane (`window_pane.editor`) until the pane has
/// exited.
pub struct spawn_editor_state {
    path: String,
    pid: pid_t,
    cb: spawn_finish_edit_cb,
    arg: *mut c_void,
}

/// Remove the file of the editor and free the state.
unsafe fn spawn_editor_free(es: *mut spawn_editor_state) {
    unsafe {
        let es = Box::from_raw(es);
        _ = std::fs::remove_file(&es.path);
    }
}

/// The edit is not wanted any more: the editor goes on, but the callback is not called.
pub unsafe fn spawn_cancel_editor(es: *mut spawn_editor_state) {
    unsafe {
        if es.is_null() {
            return;
        }
        (*es).cb = None;
        (*es).arg = null_mut();
    }
}

pub unsafe fn spawn_get_editor_pid(es: *mut spawn_editor_state) -> pid_t {
    unsafe {
        if es.is_null() {
            return -1;
        }
        (*es).pid
    }
}

/// While an editor is open, say so in the middle of the screen of the mode of the pane.
pub unsafe fn spawn_editor_draw_waiting(wp: *mut window_pane, es: *mut spawn_editor_state) {
    unsafe {
        if es.is_null() {
            return;
        }
        let s = (*wp).screen;
        let sx = screen_size_x(s);
        let sy = screen_size_y(s);
        if sx == 0 || sy == 0 {
            return;
        }

        let pid = spawn_get_editor_pid(es);
        let text = if pid == -1 {
            "WAITING FOR EDITOR".to_string()
        } else {
            format!("WAITING FOR EDITOR (PID {pid})")
        };

        let textlen = text.len() as u32;
        let box_w = textlen + 4;
        let box_h = 3;
        if sx < box_w || sy < box_h {
            return;
        }
        let x = (sx - box_w) / 2;
        let y = (sy - box_h) / 2;
        let text_x = x + (box_w - textlen) / 2;

        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        let mut ctx: screen_write_ctx = zeroed();
        screen_write_start(&raw mut ctx, s);
        screen_write_cursormove(&raw mut ctx, x as i32, y as i32, 0);
        screen_write_box(
            &raw mut ctx,
            box_w,
            box_h,
            box_lines::BOX_LINES_DEFAULT,
            &gc,
            None,
        );
        screen_write_cursormove(&raw mut ctx, x as i32 + 1, y as i32 + 1, 0);
        screen_write_clearcharacter(&raw mut ctx, box_w - 2, gc.bg as u32);
        screen_write_cursormove(&raw mut ctx, text_x as i32, y as i32 + 1, 0);
        screen_write_nputs!(&raw mut ctx, (box_w - 2) as isize, &raw mut gc, "{}", text);
        screen_write_stop(&raw mut ctx);
    }
}

/// The pane of an editor has exited: read the file and call the callback.
pub unsafe fn spawn_editor_finish(wp: *mut window_pane) {
    unsafe {
        let es = (*wp).editor;
        if es.is_null() {
            return;
        }
        (*wp).editor = null_mut();

        let mut status = 128 + libc::SIGHUP;
        if (*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY) {
            if libc::WIFEXITED((*wp).status) {
                status = libc::WEXITSTATUS((*wp).status);
            } else if libc::WIFSIGNALED((*wp).status) {
                status = libc::WTERMSIG((*wp).status) + 128;
            }
        }

        let Some(cb) = (*es).cb else {
            spawn_editor_free(es);
            return;
        };
        let arg = (*es).arg;
        if status != 0 {
            cb(null_mut(), 0, arg);
            spawn_editor_free(es);
            return;
        }

        let mut buf: *mut u8 = null_mut();
        let mut len = 0;
        if let Ok(data) = std::fs::read(&(*es).path)
            && !data.is_empty()
        {
            buf = xmalloc(data.len()).as_ptr().cast();
            std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
            len = data.len();
        }

        cb(buf, len, arg);
        spawn_editor_free(es);
    }
}

/// Run the editor on a copy of `buf` in a floating pane of the current window of the session of
/// `c`. When it has exited, `cb` gets the new text. Return null if the editor could not be
/// started.
pub unsafe fn spawn_editor(
    c: *mut client,
    buf: &[u8],
    cb: spawn_finish_edit_cb,
    arg: *mut c_void,
) -> *mut spawn_editor_state {
    unsafe {
        if c.is_null() || (*c).session.is_null() || (*(*c).session).curw.is_null() {
            return null_mut();
        }
        let s = (*c).session;
        let wl = (*s).curw;
        let w = (*wl).window;

        if !(*w).modal.is_null() {
            return null_mut();
        }

        let editor = options_get_string_(GLOBAL_OPTIONS, "editor");
        if *editor == b'\0' {
            return null_mut();
        }

        // The file is made by mkstemp, so that it is private to the user and nobody else can have
        // made it before.
        let mut path = *b"/tmp/tmux.XXXXXXXX\0";
        let fd = libc::mkstemp(path.as_mut_ptr().cast());
        if fd == -1 {
            return null_mut();
        }
        let path = String::from_utf8_lossy(&path[..path.len() - 1]).into_owned();
        // SAFETY: fd is a file that mkstemp has just opened and nothing else owns.
        let mut f = <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd);
        if std::io::Write::write_all(&mut f, buf).is_err() {
            drop(f);
            _ = std::fs::remove_file(&path);
            return null_mut();
        }
        drop(f);

        let es = Box::into_raw(Box::new(spawn_editor_state {
            path,
            pid: -1,
            cb,
            arg,
        }));

        let sx = ((*w).sx * 9 / 10).clamp(PANE_MINIMUM, (*w).sx.max(PANE_MINIMUM));
        let sy = ((*w).sy * 9 / 10).clamp(PANE_MINIMUM, (*w).sy.max(PANE_MINIMUM));
        let px = ((*w).sx / 2).saturating_sub(sx / 2);
        let py = ((*w).sy / 2).saturating_sub(sy / 2);
        window_push_zoom(w, false, true);
        let mut lg = layout_geometry {
            sx,
            sy,
            xoff: px as i32,
            yoff: py as i32,
        };
        let lc = layout_floating_pane(w, null_mut(), &raw mut lg);
        if lc.is_null() {
            window_pop_zoom(w);
            spawn_editor_free(es);
            return null_mut();
        }

        // The command is the editor and the file, the same text as for the popup editor. The
        // file name has only letters and digits.
        let mut cmd = format_nul!("{} {}", _s(editor), (*es).path);
        let env = environ_create().as_ptr();
        let mut sc: spawn_context = zeroed();
        sc.s = s;
        sc.wl = wl;
        sc.tc = c;
        sc.wp0 = (*w).active;
        sc.lc = lc;
        sc.argc = 1;
        sc.argv = &raw mut cmd;
        sc.environ = env;
        sc.idx = -1;
        sc.cwd = c!("/tmp/");
        sc.flags = spawn_flags::SPAWN_FLOATING
            | spawn_flags::SPAWN_MODAL
            | spawn_flags::SPAWN_FLOATOVERZOOM;

        let mut cause = null_mut();
        let wp = spawn_pane(&raw mut sc, &raw mut cause);
        free_(cmd);
        environ_free(env);
        if wp.is_null() {
            free_(cause);
            window_pop_zoom(w);
            spawn_editor_free(es);
            return null_mut();
        }
        window_pop_zoom(w);
        options_set_number((*wp).options_ptr(), "remain-on-exit", 0);
        (*es).pid = (*wp).pid;
        (*wp).editor = es;
        es
    }
}
