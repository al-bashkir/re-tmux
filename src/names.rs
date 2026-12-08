// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use crate::options_::*;
use crate::*;

/// The timer of the wait before the next automatic rename (`arg` has the ID of the window in the
/// bits, see `id_bits`). A window that is gone does nothing.
extern "C-unwind" fn name_time_callback(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let id: WindowId = id_from_bits(arg);
    if with_state(|st| st.windows.find(id)).is_some() {
        log_debug!("@{} timer expired", id.0);
    }
}

/// The microseconds that are left of the wait since the last automatic rename (`name_time`), or 0
/// if the window can be renamed now.
fn name_time_expired(now: &timeval, name_time: &timeval) -> i32 {
    let mut sec = now.tv_sec.wrapping_sub(name_time.tv_sec);
    let mut usec = now.tv_usec.wrapping_sub(name_time.tv_usec);
    if usec < 0 {
        sec = sec.wrapping_sub(1);
        usec = usec.wrapping_add(1_000_000);
    }

    if sec != 0 || usec > NAME_INTERVAL {
        0
    } else {
        (NAME_INTERVAL - usec) as c_int
    }
}

/// Rename a window from the format `automatic-rename-format`, if its active pane has changed and
/// the wait since the last rename is over. If it is not, a timer ends the wait. The loop calls
/// this for each window at each pass, so the usual case (nothing changed) ends after one lookup
/// of the window and one of its active pane.
pub fn check_window_name(w: WindowId) {
    let active = with_state(|st| {
        st.windows.with(w, |win| {
            let active = win.active_id?;
            let changed = st.panes.with_any(active, |wp| {
                wp.flags.intersects(window_pane_flags::PANE_CHANGED)
            })?;
            let renames = || {
                win.options
                    .as_ref()
                    .is_some_and(|o| o.get().number("automatic-rename") != 0)
            };
            (changed && renames()).then_some(active)
        })
    })
    .flatten();
    let Some(active) = active else {
        return;
    };
    log_debug!("@{} pane changed", w.0);

    let tv = now().unwrap_or(timeval {
        tv_sec: 0,
        tv_usec: 0,
    });
    let Some(left) = with_state(|st| {
        st.windows
            .with(w, |win| name_time_expired(&tv, &win.name_time))
    }) else {
        return;
    };
    if left != 0 {
        let queued = with_state(|st| {
            st.windows.with_mut(w, |win| {
                if !win.name_event.initialized() {
                    win.name_event.set(name_time_callback, id_bits(w));
                }
                let queued = win.name_event.pending();
                if !queued {
                    let next = timeval {
                        tv_sec: 0,
                        tv_usec: left as libc::suseconds_t,
                    };
                    win.name_event.add(Some(&next));
                }
                queued
            })
        });
        match queued {
            Some(true) => log_debug!("@{} timer already queued ({})", w.0, left),
            Some(false) => log_debug!("@{} timer queued ({})", w.0, left),
            None => (),
        }
        return;
    }
    with_state(|st| {
        st.windows.with_mut(w, |win| {
            win.name_time = tv;
            win.name_event.del();
        });
        st.panes.with_mut_any(active, |wp| {
            wp.flags &= !window_pane_flags::PANE_CHANGED;
        });
    });

    let Some(name) = format_window_name(w, active) else {
        return;
    };
    let Some(old) = with_state(|st| st.windows.with(w, |win| win.name_bytes().to_vec())) else {
        return;
    };
    if name != old {
        log_debug!("@{} name {} (was {})", w.0, _b(&name), _b(&old));
        window_set_name_id(w, &name, true);
        server_redraw_window_borders_id(w);
        server_status_window_id(w);
    } else {
        log_debug!("@{} not changed (still {})", w.0, _b(&old));
    }
}

/// The name of a window from the command of its active pane (the arguments, or the shell if
/// there are none), or the empty name if it has no active pane.
///
/// # Safety
/// The arguments and the shell of the active pane of the window are valid (a null shell is
/// allowed), and nothing writes them while this runs. The spawn code owns them (adapter for it).
pub unsafe fn default_window_name(w: WindowId) -> String {
    let pane = with_state(|st| {
        let active = st.windows.with_any(w, |win| win.active_id).flatten()?;
        st.panes.with_any(active, |wp| (wp.argc, wp.argv, wp.shell))
    });
    let Some((argc, argv, shell)) = pane else {
        return String::new();
    };

    // SAFETY: as the caller says.
    unsafe {
        let cmd = cmd_stringify_argv(argc, argv);
        let shell = if shell.is_null() {
            &[]
        } else {
            CStr::from_ptr(shell.cast()).to_bytes()
        };
        window_name_of_command(cmd.as_bytes(), shell)
    }
}

/// `default_window_name` for a window in the table (adapter for the commands that have an ID).
pub fn default_window_name_id(w: WindowId) -> String {
    // SAFETY: the arguments and the shell of the active pane belong to the pane, which is in the
    // table, and nothing writes them while this runs.
    unsafe { default_window_name(w) }
}

/// The name for a command: the name of the command, or the name of the shell if the command is
/// empty.
fn window_name_of_command(cmd: &[u8], shell: &[u8]) -> String {
    if cmd.is_empty() {
        parse_window_name(shell)
    } else {
        parse_window_name(cmd)
    }
}

/// Expand the format `automatic-rename-format` of a window with the formats of the window and of
/// its active pane (adapter for the format code, which takes pointers). None if the window or the
/// pane is gone.
fn format_window_name(w: WindowId, active: PaneId) -> Option<Vec<u8>> {
    let (window, pane) = (window_ptr(w), pane_ptr(active));
    let options = with_state(|st| st.windows.with(w, window::options_ptr))?;
    if window.is_null() || pane.is_null() || options.is_null() {
        return None;
    }

    // SAFETY: the table gave `window` and `pane` just now. The format code only reads them, and
    // nothing removes them while it runs. `options` are the options of the window, which stay as
    // long as the window.
    unsafe {
        let ft = format_create(
            null_mut(),
            null_mut(),
            (FORMAT_WINDOW | w.0) as i32,
            format_flags::empty(),
        );
        format_defaults_window(ft, window);
        format_defaults_pane(ft, pane);

        let fmt = options_get_string_(options, "automatic-rename-format");
        let name = format_expand(ft, fmt);

        format_free(ft);
        let bytes = CStr::from_ptr(name.cast()).to_bytes().to_vec();
        free_(name);
        Some(bytes)
    }
}

/// The name of a program, from its command line: the first word, without a quote, an `exec `, and
/// the spaces and dashes before it, and without the bytes at its end that are not a letter, a
/// digit or a punctuation mark (a byte of a character with more than one byte is one of them);
/// the last part of it if it is a path. The result is cleaned (`clean_name_bytes`), and it is the
/// empty name if it is not valid UTF-8.
pub fn parse_window_name(input: &[u8]) -> String {
    let mut name = until_nul(input);
    if let Some(rest) = name.strip_prefix(b"\"") {
        name = rest;
    }
    name = name.split(|&b| b == b'"').next().unwrap_or_default();

    if let Some(rest) = name.strip_prefix(b"exec ") {
        name = rest;
    }

    let skip = name.iter().take_while(|&&b| b == b' ' || b == b'-').count();
    name = name.get(skip..).unwrap_or_default();

    name = name.split(|&b| b == b' ').next().unwrap_or_default();

    // The last byte stays, as the C loop stops at the start of the name.
    let mut end = name.len();
    while end > 1
        && name
            .get(end - 1)
            .is_some_and(|b| !b.is_ascii_alphanumeric() && !b.is_ascii_punctuation())
    {
        end -= 1;
    }
    name = name.get(..end).unwrap_or_default();

    if name.first() == Some(&b'/') {
        name = basename_bytes(name);
    }
    clean_name_bytes(name, false).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tv(tv_sec: i64, tv_usec: i64) -> timeval {
        timeval { tv_sec, tv_usec }
    }

    #[test]
    fn name_time_left_of_the_wait() {
        assert_eq!(name_time_expired(&tv(10, 100_000), &tv(10, 0)), 400_000);
        // The microseconds of the old time are more: a second less.
        assert_eq!(name_time_expired(&tv(10, 0), &tv(9, 900_000)), 400_000);
        assert_eq!(name_time_expired(&tv(10, 0), &tv(10, 0)), 500_000);
    }

    #[test]
    fn name_time_over() {
        assert_eq!(name_time_expired(&tv(10, 500_000), &tv(10, 0)), 0);
        assert_eq!(name_time_expired(&tv(10, 600_000), &tv(10, 0)), 0);
        assert_eq!(name_time_expired(&tv(11, 0), &tv(10, 0)), 0);
        assert_eq!(name_time_expired(&tv(12, 100_000), &tv(10, 900_000)), 0);
    }

    #[test]
    fn parse_gives_the_first_word() {
        assert_eq!(parse_window_name(b"bash"), "bash");
        assert_eq!(parse_window_name(b"sh -c foo"), "sh");
        assert_eq!(parse_window_name(b"  -zsh -l"), "zsh");
        assert_eq!(parse_window_name(b"vim   "), "vim");
        assert_eq!(parse_window_name(b""), "");
        assert_eq!(parse_window_name(b"vim\0rest"), "vim");
    }

    #[test]
    fn parse_takes_off_a_quote_and_exec() {
        assert_eq!(parse_window_name(b"\"vim file\""), "vim");
        assert_eq!(parse_window_name(b"\"vim\" x"), "vim");
        assert_eq!(parse_window_name(b"exec -bash"), "bash");
        assert_eq!(parse_window_name(b"exec "), "");
        assert_eq!(parse_window_name(b"execute"), "execute");
    }

    #[test]
    fn parse_takes_off_the_bytes_at_the_end() {
        assert_eq!(parse_window_name(b"top\t"), "top");
        assert_eq!(parse_window_name(b"a-"), "a-");
        assert_eq!(parse_window_name(b"trail~~"), "trail~~");
        // The two bytes of the last character go, and the name is what is left.
        assert_eq!(parse_window_name("caf\u{e9}".as_bytes()), "caf");
        // The first byte stays, and clean_name gives no name for a tab.
        assert_eq!(parse_window_name(b"\t"), "");
    }

    #[test]
    fn parse_gives_the_last_part_of_a_path() {
        assert_eq!(parse_window_name(b"/usr/bin/vim"), "vim");
        assert_eq!(parse_window_name(b"/usr/bin/"), "bin");
        assert_eq!(parse_window_name(b"/usr/bin/."), ".");
        assert_eq!(parse_window_name(b"/usr/.."), "..");
        assert_eq!(parse_window_name(b"/"), "/");
        assert_eq!(parse_window_name(b"//"), "/");
        assert_eq!(parse_window_name(b"/bin/sh -c x"), "sh");
    }

    #[test]
    fn parse_gives_no_name_for_bytes_that_are_not_utf8() {
        assert_eq!(parse_window_name(b"\xffbad"), "");
        assert_eq!(parse_window_name(b"a\xffb"), "");
        // The byte at the end goes first.
        assert_eq!(parse_window_name(b"a\xff"), "a");
        assert_eq!(parse_window_name(b"/usr/\xffbad"), "");
    }

    #[test]
    fn parse_does_not_change_the_text_of_a_command() {
        assert_eq!(parse_window_name(b"#(cmd)"), "#(cmd)");
        assert_eq!(parse_window_name(b"#[fg=red]x"), "#[fg=red]x");
    }

    #[test]
    fn name_of_a_command_or_of_the_shell() {
        assert_eq!(window_name_of_command(b"vim x", b"/bin/sh"), "vim");
        assert_eq!(window_name_of_command(b"", b"/bin/sh"), "sh");
        assert_eq!(window_name_of_command(b"", b""), "");
    }
}
