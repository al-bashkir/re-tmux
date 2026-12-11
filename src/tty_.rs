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
use std::ops::ControlFlow;

use crate::options_::*;
use crate::*;
use crate::{colour::colour_split_rgb, compat::b64::b64_ntop};

thread_local! {
    /// The file that gets a copy of all the output (`tmux-out-PID.log`) while the log is on.
    static TTY_LOG: std::cell::RefCell<Option<std::fs::File>> = const { std::cell::RefCell::new(None) };
}

#[inline]
unsafe fn tty_use_margin(tty: *const tty) -> bool {
    unsafe { (*(*tty).term).flags.intersects(term_flags::TERM_DECSLRM) }
}

#[inline]
unsafe fn tty_full_width(tty: *const tty, ctx: *const tty_ctx) -> bool {
    unsafe { (*ctx).xoff == 0 && (*ctx).sx >= (*tty).sx }
}

const TTY_BLOCK_INTERVAL: libc::suseconds_t = 100_000; // 100 millis
const TTY_QUERY_TIMEOUT: i32 = 5;
const TTY_REQUEST_LIMIT: i32 = 30;

/// The output size at which a client that cannot keep up is blocked. C `u_int` arithmetic: a very
/// large terminal wraps.
#[expect(non_snake_case)]
#[inline]
fn TTY_BLOCK_START(sx: u32, sy: u32) -> u32 {
    sx.wrapping_mul(sy).wrapping_mul(8).wrapping_add(1)
}

/// The number of discarded bytes under which a blocked client is let go. C `u_int` arithmetic: a
/// very large terminal wraps.
#[expect(non_snake_case)]
#[inline]
fn TTY_BLOCK_STOP(sx: u32, sy: u32) -> u32 {
    (sx.wrapping_mul(sy) / 8).wrapping_add(1)
}

/// Open the file that gets a copy of all the output. No file (the open fails) means no log. The
/// descriptor is not inherited by a child: std opens a file with `O_CLOEXEC`.
pub fn tty_create_log() {
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(format!("tmux-out-{}.log", std::process::id()))
        .ok();
    TTY_LOG.with_borrow_mut(|log| *log = file);
}

/// The descriptor of a client, or None if it has none: `client.fd` is a plain number until the
/// client owns it.
///
/// # Safety
/// `c` points to a client, and its descriptor is open as long as the result is used.
pub unsafe fn client_fd<'a>(c: *const client) -> Option<std::os::fd::BorrowedFd<'a>> {
    // SAFETY: as the caller says; a negative number is no descriptor.
    unsafe {
        let fd = (*c).fd;
        (fd >= 0).then(|| std::os::fd::BorrowedFd::borrow_raw(fd))
    }
}

pub unsafe fn tty_init(tty: *mut tty, c: *mut client) -> i32 {
    unsafe {
        let Some(fd) = client_fd(c) else {
            return -1;
        };
        if !sys::isatty(fd) {
            return -1;
        }

        memset0(tty);
        (*tty).client = c;

        (*tty).cstyle = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
        (*tty).ccolour = -1;
        (*tty).fg = -1;
        (*tty).bg = -1;
        (*tty).mouse_last_pane = -1;

        match sys::tcgetattr(fd) {
            Ok(tio) => (*tty).tio = tio,
            Err(_) => return -1,
        }

        0
    }
}

pub unsafe fn tty_resize(tty: *mut tty) {
    unsafe {
        let c = (*tty).client;
        let mut sx: u32;
        let mut sy: u32;
        let xpixel: u32;
        let ypixel: u32;

        if let Some(ws) = client_fd(c).and_then(|fd| sys::tiocgwinsz(fd).ok()) {
            sx = ws.ws_col as u32;
            if let Some(v) = (ws.ws_xpixel as u32).checked_div(sx) {
                xpixel = v;
            } else {
                sx = 80;
                xpixel = 0;
            }
            sy = ws.ws_row as u32;
            if let Some(v) = (ws.ws_ypixel as u32).checked_div(sy) {
                ypixel = v;
            } else {
                sy = 24;
                ypixel = 0;
            }

            if (xpixel == 0 || ypixel == 0)
                && (*tty).out.is_some()
                && !(*tty).flags.intersects(tty_flags::TTY_WINSIZEQUERY)
                && (*(*tty).term).flags.intersects(term_flags::TERM_VT100LIKE)
            {
                tty_puts_(&mut *tty, b"\x1b[18t\x1b[14t");
                (*tty).flags |= tty_flags::TTY_WINSIZEQUERY;
            }
        } else {
            sx = 80;
            sy = 24;
            xpixel = 0;
            ypixel = 0;
        }
        // log_debug("%s: %s now %ux%u (%ux%u)", __func__, (*c).name, sx, sy, xpixel, ypixel);
        tty_set_size(tty, sx, sy, xpixel, ypixel);
        tty_invalidate(tty);
    }
}

pub unsafe fn tty_set_size(tty: *mut tty, sx: u32, sy: u32, xpixel: u32, ypixel: u32) {
    unsafe {
        (*tty).sx = sx;
        (*tty).sy = sy;
        (*tty).xpixel = xpixel;
        (*tty).ypixel = ypixel;
    }
}

/// The tty of a client: the pointer is null if the client is gone (adapter for the callbacks,
/// which get the ID of the client).
fn tty_of_client(id: ClientId) -> *mut tty {
    let c = client_ptr_any(id);
    if c.is_null() {
        return null_mut();
    }
    // SAFETY: the table gave the pointer of a client entry, which lives until the client is freed,
    // and `tty_close` deletes the events of the tty before that. No reference is made.
    unsafe { &raw mut (*c).tty }
}

impl tty {
    /// The number of bytes in the output buffer: 0 if the tty is not open.
    pub fn out_len(&self) -> usize {
        self.out.as_ref().map_or(0, EvBuffer::len)
    }

    /// The input buffer for the libevent calls of the key code: null if the tty is not open.
    pub fn in_ptr(&self) -> *mut evbuffer {
        self.in_.as_ref().map_or(null_mut(), EvBuffer::as_ptr)
    }
}

pub extern "C-unwind" fn tty_read_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let tty = tty_of_client(id_from_bits(data));
    if tty.is_null() {
        return;
    }
    // SAFETY: `tty` is the tty of a client that is not freed (see `tty_of_client`), and its
    // client is that client.
    unsafe {
        let c = (*tty).client;
        let name = (*c).name;
        let Some(in_) = (*tty).in_.as_ref().map(EvBuffer::as_ptr) else {
            return;
        };
        let size = EVBUFFER_LENGTH(in_);

        let nread = evbuffer_read(in_, (*c).fd, -1);
        if nread == 0 || nread == -1 {
            if nread == 0 {
                log_debug!("{}: read closed", _s(name));
            } else {
                log_debug!("{}: read error: {}", _s(name), strerror(errno!()));
            }
            if let Some(event_in) = &(*tty).event_in {
                event_in.del();
            }
            server_client_lost((*tty).client);
            return;
        }
        log_debug!("{}: read {} bytes (already {})", _s(name), nread, size);

        while tty_keys_next(tty) != 0 {}
    }
}

pub extern "C-unwind" fn tty_timer_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let tty = tty_of_client(id_from_bits(data));
    if tty.is_null() {
        return;
    }
    // SAFETY: `tty` is the tty of a client that is not freed (see `tty_of_client`), and its
    // client is that client.
    unsafe {
        let c = (*tty).client;
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: TTY_BLOCK_INTERVAL,
        };

        // log_debug("%s: %zu discarded", (*c).name, (*tty).discarded);

        (*c).flags |= CLIENT_ALLREDRAWFLAGS;
        (*c).discarded += (*tty).discarded;

        if (*tty).discarded < TTY_BLOCK_STOP((*tty).sx, (*tty).sy) as usize {
            (*tty).flags &= !tty_flags::TTY_BLOCK;
            tty_invalidate(tty);
            return;
        }
        (*tty).discarded = 0;
        (*tty).timer.add(Some(&tv));
    }
}

pub unsafe fn tty_block_maybe(tty: *mut tty) -> i32 {
    unsafe {
        let c = (*tty).client;
        let size = (*tty).out_len();
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: TTY_BLOCK_INTERVAL,
        };

        if size == 0 {
            (*tty).flags &= !tty_flags::TTY_NOBLOCK;
        } else if (*tty).flags.intersects(tty_flags::TTY_NOBLOCK) {
            return 0;
        }

        if size < TTY_BLOCK_START((*tty).sx, (*tty).sy) as usize {
            return 0;
        }

        if (*tty).flags.intersects(tty_flags::TTY_BLOCK) {
            return 1;
        }
        (*tty).flags |= tty_flags::TTY_BLOCK;

        // log_debug("%s: can't keep up, %zu discarded", (*c).name, size);

        if let Some(out) = (*tty).out.as_mut() {
            out.drain(size);
        }
        (*c).discarded += size;

        (*tty).discarded = 0;
        (*tty).timer.add(Some(&tv));
        1
    }
}

pub extern "C-unwind" fn tty_write_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let tty = tty_of_client(id_from_bits(data));
    if tty.is_null() {
        return;
    }
    // SAFETY: `tty` is the tty of a client that is not freed (see `tty_of_client`), and its
    // client is that client.
    unsafe {
        let c = (*tty).client;
        let Some(out) = (*tty).out.as_ref().map(EvBuffer::as_ptr) else {
            return;
        };

        let nwrite: i32 = evbuffer_write(out, (*c).fd);
        if nwrite == -1 {
            return;
        }
        // this log is too noisy
        // log_debug!("{}: wrote {} bytes (of {})", _s((*c).name), nwrite, size);

        if (*c).redraw > 0 {
            if nwrite as usize >= (*c).redraw {
                (*c).redraw = 0;
            } else {
                (*c).redraw -= nwrite as usize;
            }
            log_debug!(
                "{}: waiting for redraw, {} bytes left",
                _s((*c).name),
                (*c).redraw
            );
        } else if tty_block_maybe(tty) != 0 {
            return;
        }

        if (*tty).out_len() != 0
            && let Some(event_out) = &(*tty).event_out
        {
            event_out.add(None);
        }
    }
}

pub unsafe fn tty_open(tty: *mut tty, cause: *mut *mut u8) -> i32 {
    unsafe {
        let c = (*tty).client;

        (*tty).term = tty_term_for_tty(tty, cause);
        if (*tty).term.is_null() {
            tty_close(tty);
            return -1;
        }
        (*tty).flags |= tty_flags::TTY_OPENED;

        (*tty).flags &= !(tty_flags::TTY_NOCURSOR
            | tty_flags::TTY_FREEZE
            | tty_flags::TTY_BLOCK
            | tty_flags::TTY_TIMER);

        // SAFETY: the descriptor of the client is open while its tty is open: the events go before
        // it is closed (`tty_close`).
        let fd = std::os::fd::BorrowedFd::borrow_raw((*c).fd);
        let bits = id_bits(client_id_of(c));
        (*tty).event_in = Some(Event::new_fd(
            fd,
            EV_PERSIST | EV_READ,
            tty_read_callback,
            bits,
        ));
        (*tty).in_ = Some(EvBuffer::new());

        (*tty).event_out = Some(Event::new_fd(fd, EV_WRITE, tty_write_callback, bits));
        (*tty).out = Some(EvBuffer::new());

        (*tty)
            .clipboard_timer
            .set(tty_clipboard_query_callback, bits);
        (*tty).start_timer.set(tty_start_timer_callback, bits);
        (*tty).timer.set(tty_timer_callback, bits);

        tty_start_tty(tty);
        tty_keys_build(&mut *tty);

        0
    }
}

pub extern "C-unwind" fn tty_start_timer_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let tty = tty_of_client(id_from_bits(data));
    if tty.is_null() {
        return;
    }
    // SAFETY: `tty` is the tty of a client that is not freed (see `tty_of_client`), and its
    // client is that client.
    unsafe {
        let c = (*tty).client;

        log_debug!("{}: start timer fired", _s((*c).name));
        if !(*tty)
            .flags
            .intersects(tty_flags::TTY_HAVEDA | tty_flags::TTY_HAVEDA2 | tty_flags::TTY_HAVEXDA)
        {
            tty_update_features(tty);
        }
        (*tty).flags |= TTY_ALL_REQUEST_FLAGS;

        (*tty).flags &= !(tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG);
    }
}

unsafe fn tty_start_start_timer(tty: *mut tty) {
    unsafe {
        let c = (*tty).client;
        let tv = libc::timeval {
            tv_sec: TTY_QUERY_TIMEOUT as i64,
            tv_usec: 0,
        };

        log_debug!("{}: start timer started", _s((*c).name));
        (*tty).start_timer.del();
        (*tty).start_timer.add(Some(&tv));
    }
}

pub unsafe fn tty_start_tty(tty: *mut tty) {
    unsafe {
        let c = (*tty).client;

        setblocking((*c).fd, 0);
        if let Some(event_in) = &(*tty).event_in {
            event_in.add(None);
        }

        let mut tio = (*tty).tio;
        tio.c_iflag &= !(libc::IXON
            | libc::IXOFF
            | libc::ICRNL
            | libc::INLCR
            | libc::IGNCR
            | libc::IMAXBEL
            | libc::ISTRIP);
        tio.c_iflag |= libc::IGNBRK;
        tio.c_oflag &= !(libc::OPOST | libc::ONLCR | libc::OCRNL | libc::ONLRET);
        tio.c_lflag &= !(libc::IEXTEN
            | libc::ICANON
            | libc::ECHO
            | libc::ECHOE
            | libc::ECHONL
            | libc::ECHOCTL
            | libc::ECHOPRT
            | libc::ECHOKE
            | libc::ISIG);
        tio.c_cc[libc::VMIN] = 1;
        tio.c_cc[libc::VTIME] = 0;
        if let Some(fd) = client_fd(c)
            && sys::tcsetattr(fd, libc::TCSANOW, &tio).is_ok()
        {
            let _ = sys::tcflush(fd, libc::TCOFLUSH);
        }

        if options_get_number_(GLOBAL_OPTIONS, "clear-on-attach") != 0 {
            tty_putcode(&mut *tty, tty_code_code::TTYC_SMCUP);
            tty_putcode(&mut *tty, tty_code_code::TTYC_CLEAR);
        } else {
            tty_putcode_ii(
                &mut *tty,
                tty_code_code::TTYC_CSR,
                0,
                (*tty).sy.wrapping_sub(1) as i32,
            );
            tty_putcode_ii(
                &mut *tty,
                tty_code_code::TTYC_CUP,
                0,
                (*tty).sy.wrapping_sub(1) as i32,
            );
            if tty_term_has((*tty).term, tty_code_code::TTYC_INDN) {
                tty_putcode_i(
                    &mut *tty,
                    tty_code_code::TTYC_INDN,
                    (*tty).sy.wrapping_add(1) as i32,
                );
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_IND) {
                for _ in 0..(*tty).sy.wrapping_add(1) {
                    tty_putcode(&mut *tty, tty_code_code::TTYC_IND);
                }
            } else {
                tty_putcode(&mut *tty, tty_code_code::TTYC_CLEAR);
            }
        }
        tty_putcode(&mut *tty, tty_code_code::TTYC_SMKX);

        if tty_acs_needed(tty) {
            // log_debug("%s: using capabilities for ACS", (*c).name);
            tty_putcode(&mut *tty, tty_code_code::TTYC_ENACS);
        } else {
            // log_debug("%s: using UTF-8 for ACS", (*c).name);
        }

        tty_putcode(&mut *tty, tty_code_code::TTYC_CNORM);
        if tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) {
            tty_puts_(&mut *tty, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            tty_puts_(&mut *tty, b"\x1b[?1006l\x1b[?1005l");
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ENBP) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_ENBP);
        }

        if (*(*tty).term).flags.intersects(term_flags::TERM_VT100LIKE) {
            // Subscribe to theme changes and request theme now.
            tty_puts_(&mut *tty, b"\x1b[?2031h\x1b[?996n");
        }

        tty_start_start_timer(tty);

        (*tty).flags |= tty_flags::TTY_STARTED;
        tty_invalidate(tty);

        if (*tty).ccolour != -1 {
            tty_force_cursor_colour(tty, -1);
        }

        (*tty).mouse_drag_flag = 0;
        (*tty).mouse_drag_update = None;
        (*tty).mouse_drag_release = None;
    }
}

pub unsafe fn tty_send_requests(tty: *mut tty) {
    unsafe {
        if !(*tty).flags.intersects(tty_flags::TTY_STARTED) {
            return;
        }

        if (*(*tty).term).flags.intersects(term_flags::TERM_VT100LIKE) {
            if !(*tty).flags.intersects(tty_flags::TTY_HAVEDA) {
                tty_puts_(&mut *tty, b"\x1b[c");
            }
            if !(*tty).flags.intersects(tty_flags::TTY_HAVEDA2) {
                tty_puts_(&mut *tty, b"\x1b[>c");
            }
            if !(*tty).flags.intersects(tty_flags::TTY_HAVEXDA) {
                tty_puts_(&mut *tty, b"\x1b[>q");
            }
            if !(*tty).flags.intersects(tty_flags::TTY_HAVESYNC) {
                tty_puts_(&mut *tty, b"\x1b[?2026$p");
            }
            tty_puts_(&mut *tty, b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
            (*tty).flags |= tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG;
        } else {
            (*tty).flags |= TTY_ALL_REQUEST_FLAGS;
        }
        (*tty).last_requests = libc::time(null_mut());
    }
}

pub unsafe fn tty_repeat_requests(tty: *mut tty, force: bool) {
    unsafe {
        let c = (*tty).client;
        let t = libc::time(null_mut());
        let n = t.wrapping_sub((*tty).last_requests) as u32;

        if !(*tty).flags.intersects(tty_flags::TTY_STARTED) {
            return;
        }

        if !force && n <= TTY_REQUEST_LIMIT as u32 {
            log_debug!("{}: not repeating requests ({} seconds)", _s((*c).name), n);
            return;
        }
        log_debug!(
            "{}: {}repeating requests ({} seconds)",
            _s((*c).name),
            if force { "(force) " } else { "" },
            n
        );
        (*tty).last_requests = t;

        if (*(*tty).term).flags.intersects(term_flags::TERM_VT100LIKE) {
            tty_puts_(&mut *tty, b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
            (*tty).flags |= tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG;
        }
        tty_start_start_timer(tty);
    }
}

pub unsafe fn tty_stop_tty(tty: *mut tty) {
    unsafe {
        let c = (*tty).client;

        if !(*tty).flags.intersects(tty_flags::TTY_STARTED) {
            return;
        }
        (*tty).flags &= !tty_flags::TTY_STARTED;

        (*tty).start_timer.del();
        (*tty).clipboard_timer.del();

        (*tty).timer.del();
        (*tty).flags &= !tty_flags::TTY_BLOCK;

        if let Some(event_in) = &(*tty).event_in {
            event_in.del();
        }
        if let Some(event_out) = &(*tty).event_out {
            event_out.del();
        }

        // Be flexible about error handling and try not kill the server just
        // because the fd is invalid. Things like ssh -t can easily leave us
        // with a dead tty.
        let Some(fd) = client_fd(c) else {
            return;
        };
        let Ok(ws) = sys::tiocgwinsz(fd) else {
            return;
        };
        if sys::tcsetattr(fd, libc::TCSANOW, &(*tty).tio).is_err() {
            return;
        }

        tty_raw(
            fd,
            &(&*(*tty).term).string_ii(tty_code_code::TTYC_CSR, 0, ws.ws_row as i32 - 1),
        );
        if tty_acs_needed(tty) {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_RMACS));
        }
        tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_SGR0));
        tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_RMKX));
        if options_get_number_(GLOBAL_OPTIONS, "clear-on-attach") != 0 {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_CLEAR));
        }
        if (*tty).cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SE) {
                tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_SE));
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_SS) {
                tty_raw(fd, &(&*(*tty).term).string_i(tty_code_code::TTYC_SS, 0));
            }
        }
        if (*tty).ccolour != -1 {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_CR));
        }

        tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_CNORM));
        if tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) {
            tty_raw(fd, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            tty_raw(fd, b"\x1b[?1006l\x1b[?1005l");
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_DSBP) {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_DSBP));
        }

        tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_DSESC));
        tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_DSFCS));
        tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_DSEKS));

        if tty_use_margin(tty) {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_DSMG));
        }
        if options_get_number_(GLOBAL_OPTIONS, "clear-on-attach") != 0 {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_RMCUP));
        } else {
            tty_raw(fd, tty_term_string((*tty).term, tty_code_code::TTYC_CLEAR));
        }

        if (*(*tty).term).flags.intersects(term_flags::TERM_VT100LIKE) {
            tty_raw(fd, b"\x1b[?2031l");
        }

        setblocking((*c).fd, 1);
    }
}

pub unsafe fn tty_close(tty: *mut tty) {
    unsafe {
        (*tty).key_timer.del();
        tty_stop_tty(tty);

        if (*tty).flags.intersects(tty_flags::TTY_OPENED) {
            (*tty).in_ = None;
            (*tty).event_in = None;
            (*tty).out = None;
            (*tty).event_out = None;

            tty_term_free((*tty).term);
            tty_keys_free(&mut *tty);

            (*tty).flags &= !tty_flags::TTY_OPENED;
        }
    }
}

pub unsafe fn tty_free(tty: *mut tty) {
    unsafe {
        tty_close(tty);

        // Drop the timers: each frees its event.
        (*tty).key_timer = Timer::new();
        (*tty).start_timer = Timer::new();
        (*tty).clipboard_timer = Timer::new();
        (*tty).timer = Timer::new();
        (*tty).r = None;
    }
}

pub unsafe fn tty_update_features(tty: *mut tty) {
    unsafe {
        let c = (*tty).client;

        if tty_apply_features(c, &mut *(*tty).term) {
            tty_term_apply_overrides(&mut *(*tty).term, &tty_option_strings("terminal-overrides"));
        }

        if tty_use_margin(tty) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_ENMG);
        }
        if options_get_number_(GLOBAL_OPTIONS, "extended-keys") != 0 {
            tty_puts_(
                &mut *tty,
                tty_term_string((*tty).term, tty_code_code::TTYC_ENEKS),
            );
        }
        if options_get_number_(GLOBAL_OPTIONS, "focus-events") != 0 {
            tty_puts_(
                &mut *tty,
                tty_term_string((*tty).term, tty_code_code::TTYC_ENFCS),
            );
        }
        tty_puts_(
            &mut *tty,
            tty_term_string((*tty).term, tty_code_code::TTYC_ENESC),
        );

        // Features might have changed since the first draw during attach. For
        // example, this happens when DA responses are received.
        server_redraw_client(c);

        tty_invalidate(tty);
    }
}

/// Write the bytes straight to the descriptor of the terminal, up to 5 tries: the output buffer
/// is not used. It is for the codes that restore the terminal when the tty stops.
pub fn tty_raw(fd: std::os::fd::BorrowedFd<'_>, mut s: &[u8]) {
    for _ in 0..5 {
        match sys::write(fd, s) {
            Ok(n) => {
                s = &s[n..];
                if s.is_empty() {
                    break;
                }
            }
            Err(e) if e.0 != libc::EAGAIN => break,
            Err(_) => {}
        }
        std::thread::sleep(std::time::Duration::from_micros(100));
    }
}

pub unsafe fn tty_putcode(tty: &mut tty, code: tty_code_code) {
    unsafe {
        let term = tty.term;
        tty_puts_(tty, tty_term_string(term, code));
    }
}

pub unsafe fn tty_putcode_i(tty: &mut tty, code: tty_code_code, a: i32) {
    unsafe {
        if a < 0 {
            return;
        }
        let term = tty.term;
        tty_puts_(tty, &(&*term).string_i(code, a));
    }
}

pub unsafe fn tty_putcode_ii(tty: &mut tty, code: tty_code_code, a: i32, b: i32) {
    unsafe {
        if a < 0 || b < 0 {
            return;
        }
        let term = tty.term;
        tty_puts_(tty, &(&*term).string_ii(code, a, b));
    }
}

pub unsafe fn tty_putcode_iii(tty: &mut tty, code: tty_code_code, a: i32, b: i32, c: i32) {
    unsafe {
        if a < 0 || b < 0 || c < 0 {
            return;
        }
        let term = tty.term;
        tty_puts_(tty, &(&*term).string_iii(code, a, b, c));
    }
}

pub unsafe fn tty_putcode_s(tty: &mut tty, code: tty_code_code, a: &[u8]) {
    unsafe {
        let term = tty.term;
        tty_puts_(tty, &(&*term).string_s(code, a));
    }
}

pub unsafe fn tty_putcode_ss(tty: &mut tty, code: tty_code_code, a: &[u8], b: &[u8]) {
    unsafe {
        let term = tty.term;
        tty_puts_(tty, &(&*term).string_ss(code, a, b));
    }
}

/// Add bytes to the output of the tty, or count them as discarded when the client is blocked.
pub fn tty_add(tty: &mut tty, buf: &[u8]) {
    use std::io::Write;

    if tty.flags.intersects(tty_flags::TTY_BLOCK) {
        tty.discarded += buf.len();
        return;
    }

    if let Some(out) = tty.out.as_mut() {
        out.add(buf);
    }
    // log_debug("%s: %.*s", (*c).name, (int)len, buf);
    tty.written += buf.len();

    // One write, as C does: a short write or an error is ignored.
    TTY_LOG.with_borrow(|log| {
        if let Some(mut file) = log.as_ref() {
            let _ = file.write(buf);
        }
    });
    if tty.flags.intersects(tty_flags::TTY_STARTED)
        && let Some(event_out) = &tty.event_out
        && !event_out.pending(EV_WRITE)
    {
        event_out.add(None);
    }
}

pub fn tty_puts_(tty: &mut tty, s: &[u8]) {
    if !s.is_empty() {
        tty_add(tty, s);
    }
}

pub unsafe fn tty_putc(tty: &mut tty, ch: u8) {
    unsafe {
        if (*tty.term).flags.intersects(term_flags::TERM_NOAM)
            && ch >= 0x20
            && ch != 0x7f
            && tty.cy == tty.sy - 1
            && tty.cx + 1 >= tty.sx
        {
            return;
        }

        if tty.cell.attr.intersects(grid_attr::GRID_ATTR_CHARSET) {
            let acs = tty_acs_get(tty, ch);
            if !acs.is_null() {
                tty_add(tty, CStr::from_ptr(acs.cast()).to_bytes());
            } else {
                tty_add(tty, &[ch]);
            }
        } else {
            tty_add(tty, &[ch]);
        }

        if ch >= 0x20 && ch != 0x7f {
            if tty.cx >= tty.sx {
                tty.cx = 1;
                if tty.cy != tty.rlower {
                    tty.cy += 1;
                }

                // On !am terminals, force the cursor position to where
                // we think it should be after a line wrap - this means
                // it works on sensible terminals as well.
                if (*tty.term).flags.intersects(term_flags::TERM_NOAM) {
                    let (cy, cx) = (tty.cy as i32, tty.cx as i32);
                    tty_putcode_ii(tty, tty_code_code::TTYC_CUP, cy, cx);
                }
            } else {
                tty.cx += 1;
            }
        }
    }
}

/// Add the bytes of a cell to the output and move the cursor over its width.
pub unsafe fn tty_putn(tty: &mut tty, mut buf: &[u8], width: u32) {
    unsafe {
        if (*tty.term).flags.intersects(term_flags::TERM_NOAM)
            && tty.cy == tty.sy - 1
            && tty.cx as usize + buf.len() >= tty.sx as usize
        {
            // C reads the length from a u_int that can wrap here (the cursor is past the last
            // column): it cannot be longer than the bytes that there are.
            let keep = tty.sx.wrapping_sub(tty.cx).wrapping_sub(1) as usize;
            buf = &buf[..keep.min(buf.len())];
        }

        tty_add(tty, buf);
        if tty.cx + width > tty.sx {
            tty.cx = (tty.cx + width) - tty.sx;
            if tty.cx <= tty.sx {
                tty.cy += 1;
            } else {
                tty.cx = u32::MAX;
                tty.cy = u32::MAX;
            }
        } else {
            tty.cx += width;
        }
    }
}

pub unsafe fn tty_set_italics(tty: *mut tty) {
    unsafe {
        if tty_term_has((*tty).term, tty_code_code::TTYC_SITM) {
            let s = options_get_string_(GLOBAL_OPTIONS, "default-terminal");
            if !streq_(s, "screen") && libc::strncmp(s, c!("screen-"), 7) != 0 {
                tty_putcode(&mut *tty, tty_code_code::TTYC_SITM);
                return;
            }
        }
        tty_putcode(&mut *tty, tty_code_code::TTYC_SMSO);
    }
}

pub unsafe fn tty_set_title(tty: *mut tty, title: *const u8) {
    unsafe {
        if !tty_term_has((*tty).term, tty_code_code::TTYC_TSL)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_FSL)
        {
            return;
        }

        tty_putcode(&mut *tty, tty_code_code::TTYC_TSL);
        tty_puts_(&mut *tty, CStr::from_ptr(title.cast()).to_bytes());
        tty_putcode(&mut *tty, tty_code_code::TTYC_FSL);
    }
}

pub unsafe fn tty_set_progress_bar(tty: *mut tty, pb: *const progress_bar) {
    unsafe {
        if tty_term_has((*tty).term, tty_code_code::TTYC_SPB) {
            tty_putcode_ii(
                &mut *tty,
                tty_code_code::TTYC_SPB,
                (*pb).state as i32,
                (*pb).progress,
            );
        }
    }
}

pub unsafe fn tty_set_path(tty: *mut tty, title: *const u8) {
    unsafe {
        if !tty_term_has((*tty).term, tty_code_code::TTYC_SWD)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_FSL)
        {
            return;
        }

        tty_putcode(&mut *tty, tty_code_code::TTYC_SWD);
        tty_puts_(&mut *tty, CStr::from_ptr(title.cast()).to_bytes());
        tty_putcode(&mut *tty, tty_code_code::TTYC_FSL);
    }
}

pub unsafe fn tty_force_cursor_colour(tty: *mut tty, mut c: i32) {
    unsafe {
        if c != -1 {
            c = tty_map_theme_colour(tty, c);
            c = colour_force_rgb(c);
        }
        if c == (*tty).ccolour {
            return;
        }
        if c == -1 {
            tty_putcode(&mut *tty, tty_code_code::TTYC_CR);
        } else {
            let (r, g, b) = colour_split_rgb(c);
            let s = format!("rgb:{r:02x}/{g:02x}/{b:02x}");
            tty_putcode_s(&mut *tty, tty_code_code::TTYC_CS, s.as_bytes());
        }
        (*tty).ccolour = c;
    }
}

pub unsafe fn tty_update_cursor(tty: *mut tty, mode: mode_flag, s: *mut screen) -> mode_flag {
    unsafe {
        let mut cstyle: screen_cursor_style;
        let mut ccolour: i32;
        let mut cmode: mode_flag = mode;

        // Set cursor colour if changed.
        if !s.is_null() {
            ccolour = (*s).ccolour;
            if (*s).ccolour == -1 {
                ccolour = (*s).default_ccolour;
            }
            tty_force_cursor_colour(tty, ccolour);
        }

        // If cursor is off, set as invisible.
        if !cmode.intersects(mode_flag::MODE_CURSOR) {
            if (*tty).mode.intersects(mode_flag::MODE_CURSOR) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_CIVIS);
            }
            return cmode;
        }

        // Check if blinking or very visible flag changed or style changed.
        if s.is_null() {
            cstyle = (*tty).cstyle;
        } else {
            cstyle = (*s).cstyle;
            if cstyle == screen_cursor_style::SCREEN_CURSOR_DEFAULT {
                if !cmode.intersects(mode_flag::MODE_CURSOR_BLINKING_SET) {
                    if (*s)
                        .default_mode
                        .intersects(mode_flag::MODE_CURSOR_BLINKING)
                    {
                        cmode |= mode_flag::MODE_CURSOR_BLINKING;
                    } else {
                        cmode &= !mode_flag::MODE_CURSOR_BLINKING;
                    }
                }
                cstyle = (*s).default_cstyle;
            }
        }

        // If nothing changed, do nothing.
        let changed = cmode ^ (*tty).mode;
        if !changed.intersects(CURSOR_MODES) && cstyle == (*tty).cstyle {
            return cmode;
        }

        // Set cursor style. If an explicit style has been set with DECSCUSR,
        // set it if supported, otherwise send cvvis for blinking styles.
        //
        // If no style, has been set (SCREEN_CURSOR_DEFAULT), then send cvvis
        // if either the blinking or very visible flags are set.
        tty_putcode(&mut *tty, tty_code_code::TTYC_CNORM);
        match cstyle {
            screen_cursor_style::SCREEN_CURSOR_DEFAULT => {
                if (*tty).cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT {
                    if tty_term_has((*tty).term, tty_code_code::TTYC_SE) {
                        tty_putcode(&mut *tty, tty_code_code::TTYC_SE);
                    } else {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 0);
                    }
                }
                if cmode.intersects(
                    mode_flag::MODE_CURSOR_BLINKING | mode_flag::MODE_CURSOR_VERY_VISIBLE,
                ) {
                    tty_putcode(&mut *tty, tty_code_code::TTYC_CVVIS);
                }
            }
            screen_cursor_style::SCREEN_CURSOR_BLOCK => {
                if tty_term_has((*tty).term, tty_code_code::TTYC_SS) {
                    if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 1);
                    } else {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 2);
                    }
                } else if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    tty_putcode(&mut *tty, tty_code_code::TTYC_CVVIS);
                }
            }
            screen_cursor_style::SCREEN_CURSOR_UNDERLINE => {
                if tty_term_has((*tty).term, tty_code_code::TTYC_SS) {
                    if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 3);
                    } else {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 4);
                    }
                } else if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    tty_putcode(&mut *tty, tty_code_code::TTYC_CVVIS);
                }
            }
            screen_cursor_style::SCREEN_CURSOR_BAR => {
                if tty_term_has((*tty).term, tty_code_code::TTYC_SS) {
                    if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 5);
                    } else {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_SS, 6);
                    }
                } else if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    tty_putcode(&mut *tty, tty_code_code::TTYC_CVVIS);
                }
            }
        }
        (*tty).cstyle = cstyle;
        cmode
    }
}

pub unsafe fn tty_update_mode(tty: *mut tty, mut mode: mode_flag, s: *mut screen) {
    unsafe {
        let term = (*tty).term;
        let c = (*tty).client;

        if (*tty).flags.intersects(tty_flags::TTY_NOCURSOR) {
            mode &= !mode_flag::MODE_CURSOR;
        }

        if tty_update_cursor(tty, mode, s).intersects(mode_flag::MODE_CURSOR_BLINKING) {
            mode |= mode_flag::MODE_CURSOR_BLINKING;
        } else {
            mode &= !mode_flag::MODE_CURSOR_BLINKING;
        }

        let changed = mode ^ (*tty).mode;
        if log_get_level() != 0 && changed.bits() != 0 {
            log_debug!(
                "{}: current mode {}",
                _s((*c).name),
                screen_mode_to_string((*tty).mode),
            );
            log_debug!(
                "{}: setting mode {}",
                _s((*c).name),
                screen_mode_to_string(mode),
            );
        }

        if changed.intersects(ALL_MOUSE_MODES) && tty_term_has(term, tty_code_code::TTYC_KMOUS) {
            // If the mouse modes have changed, clear then all and apply
            // again. There are differences in how terminals track the
            // various bits.
            tty_puts_(&mut *tty, b"\x1b[?1006l\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            if mode.intersects(ALL_MOUSE_MODES) {
                tty_puts_(&mut *tty, b"\x1b[?1006h");
            }
            if mode.intersects(mode_flag::MODE_MOUSE_ALL) {
                tty_puts_(&mut *tty, b"\x1b[?1000h\x1b[?1002h\x1b[?1003h");
            } else if mode.intersects(mode_flag::MODE_MOUSE_BUTTON) {
                tty_puts_(&mut *tty, b"\x1b[?1000h\x1b[?1002h");
            } else if mode.intersects(mode_flag::MODE_MOUSE_STANDARD) {
                tty_puts_(&mut *tty, b"\x1b[?1000h");
            }
        }
        (*tty).mode = mode;
    }
}

pub unsafe fn tty_emulate_repeat(
    tty: *mut tty,
    code: tty_code_code,
    code1: tty_code_code,
    mut n: u32,
) {
    unsafe {
        if tty_term_has((*tty).term, code) {
            tty_putcode_i(&mut *tty, code, n as i32);
        } else {
            while {
                n -= 1;
                n > 0
            } {
                tty_putcode(&mut *tty, code1);
            }
        }
    }
}

pub unsafe fn tty_repeat_space(tty: *mut tty, mut n: u32) {
    const SIZEOF_S: usize = 500;
    const S: [u8; SIZEOF_S] = [b' '; SIZEOF_S];

    unsafe {
        while n > SIZEOF_S as u32 {
            tty_putn(&mut *tty, &S, SIZEOF_S as u32);
            n -= SIZEOF_S as u32;
        }
        if n != 0 {
            tty_putn(&mut *tty, &S[..n as usize], n);
        }
    }
}

/// What offset should this window be drawn at?
pub unsafe fn tty_window_offset(
    tty: *mut tty,
    ox: *mut u32,
    oy: *mut u32,
    sx: *mut u32,
    sy: *mut u32,
) -> i32 {
    unsafe {
        *ox = (*tty).oox;
        *oy = (*tty).ooy;
        *sx = (*tty).osx;
        *sy = (*tty).osy;

        (*tty).oflag
    }
}

/// What offset should this window be drawn at?
pub unsafe fn tty_window_offset1(
    tty: *mut tty,
    ox: *mut u32,
    oy: *mut u32,
    sx: *mut u32,
    sy: *mut u32,
) -> i32 {
    unsafe {
        let c = (*tty).client;
        let w = (*(*(*c).session).curw).window;
        let wp = (*w).active;
        let cx: u32;
        let cy: u32;

        let lines: u32 = status_line_size(c);
        // The window area: the terminal less the sidebar and the status lines.
        let tsx = (*tty).sx - sidebar_width(&*c);

        if tsx >= (*w).sx && (*tty).sy - lines >= (*w).sy {
            *ox = 0;
            *oy = 0;
            *sx = (*w).sx;
            *sy = (*w).sy;

            (*c).pan_window = None;
            return 0;
        }

        *sx = tsx;
        *sy = (*tty).sy - lines;

        if (*c).pan_window == Some(WindowId((*w).id)) {
            if *sx >= (*w).sx {
                (*c).pan_ox = 0;
            } else if (*c).pan_ox + *sx > (*w).sx {
                (*c).pan_ox = (*w).sx - *sx;
            }
            *ox = (*c).pan_ox;
            if *sy >= (*w).sy {
                (*c).pan_oy = 0;
            } else if (*c).pan_oy + *sy > (*w).sy {
                (*c).pan_oy = (*w).sy - *sy;
            }
            *oy = (*c).pan_oy;
            return 1;
        }

        if !(*(*wp).screen).mode.intersects(mode_flag::MODE_CURSOR) {
            *ox = 0;
            *oy = 0;
        } else {
            cx = ((*wp).xoff as u32).wrapping_add((*(*wp).screen).cx);
            cy = ((*wp).yoff as u32).wrapping_add((*(*wp).screen).cy);

            if cx < *sx {
                *ox = 0;
            } else if cx > (*w).sx - *sx {
                *ox = (*w).sx - *sx;
            } else {
                *ox = cx - *sx / 2;
            }

            if cy < *sy {
                *oy = 0;
            } else if cy > (*w).sy - *sy {
                *oy = (*w).sy - *sy;
            } else {
                *oy = (cy - *sy).wrapping_add(1);
            }
        }

        (*c).pan_window = None;
        1
    }
}

/// Update stored offsets for a window and redraw if necessary.
pub unsafe fn tty_update_window_offset(w: *mut window) {
    unsafe {
        for c in all_clients().map(NonNull::as_ptr) {
            if !(*c).session.is_null()
                && !(*(*c).session).curw.is_null()
                && (*(*(*c).session).curw).window == w
            {
                tty_update_client_offset(c);
            }
        }
    }
}

/// Update stored offsets for a client and redraw if necessary.
pub unsafe fn tty_update_client_offset(c: *mut client) {
    unsafe {
        let mut ox: u32 = 0;
        let mut oy: u32 = 0;
        let mut sx: u32 = 0;
        let mut sy: u32 = 0;

        if !(*c).flags.intersects(client_flag::TERMINAL) {
            return;
        }

        (*c).tty.oflag = tty_window_offset1(
            &raw mut (*c).tty,
            &raw mut ox,
            &raw mut oy,
            &raw mut sx,
            &raw mut sy,
        );
        if ox == (*c).tty.oox && oy == (*c).tty.ooy && sx == (*c).tty.osx && sy == (*c).tty.osy {
            return;
        }

        log_debug!(
            "{}: {} offset has changed ({},{} {}x{} -> {},{} {}x{})",
            "tty_update_client_offset",
            _s((*c).name),
            (*c).tty.oox,
            (*c).tty.ooy,
            (*c).tty.osx,
            (*c).tty.osy,
            ox,
            oy,
            sx,
            sy,
        );

        (*c).tty.oox = ox;
        (*c).tty.ooy = oy;
        (*c).tty.osx = sx;
        (*c).tty.osy = sy;

        (*c).flags |= client_flag::REDRAWWINDOW | client_flag::REDRAWSTATUS;
    }
}

/// Is the region large enough to be worth redrawing once later rather than
/// probably several times now? Currently yes if it is more than 50% of the
/// pane.
pub unsafe fn tty_large_region(_tty: *mut tty, ctx: *const tty_ctx) -> bool {
    unsafe { (*ctx).orlower - (*ctx).orupper >= (*ctx).sy / 2 }
}

/// Return if BCE is needed but the terminal doesn't have it - it'll need to be emulated.
pub unsafe fn tty_fake_bce(tty: *const tty, gc: *const grid_cell, bg: u32) -> bool {
    unsafe {
        if tty_term_flag((*tty).term, tty_code_code::TTYC_BCE) != 0 {
            false
        } else {
            !COLOUR_DEFAULT(bg as i32) || !COLOUR_DEFAULT((*gc).bg)
        }
    }
}

/// Redraw scroll region using data from screen (already updated).
///
/// Used when CSR not supported, or window is a pane that doesn't
/// take up the full width of the terminal.
pub unsafe fn tty_redraw_region(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        // If region is large, schedule a redraw.
        // In most cases this is likely to be followed by some more scrolling.
        if tty_large_region(tty, ctx)
            || (*ctx)
                .flags
                .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            log_debug!("tty_redraw_region: {} large region redraw", _s((*c).name));
            (*ctx).target.redraw();
            return;
        }

        log_debug!(
            "tty_redraw_region: {} small region redraw ({}-{})",
            _s((*c).name),
            (*ctx).orupper,
            (*ctx).orlower
        );
        for i in (*ctx).orupper..=(*ctx).orlower {
            tty_draw_pane(tty, ctx, i);
        }
    }
}

/// Is this position visible in the pane?
#[expect(clippy::needless_bool)]
pub unsafe fn tty_is_visible(
    _tty: *mut tty,
    ctx: *const tty_ctx,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
) -> bool {
    unsafe {
        let xoff = (*ctx).rxoff + px;
        let yoff = (*ctx).ryoff + py;

        if !(*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        {
            true
        } else if xoff + nx <= (*ctx).wox
            || xoff >= (*ctx).wox + (*ctx).wsx
            || yoff + ny <= (*ctx).woy
            || yoff >= (*ctx).woy + (*ctx).wsy
        {
            false
        } else {
            true
        }
    }
}

/// Clamp line position to visible part of pane.
pub unsafe fn tty_clamp_line(
    tty: *mut tty,
    ctx: *const tty_ctx,
    px: u32,
    py: u32,
    nx: u32,
    i: *mut u32,
    x: *mut u32,
    rx: *mut u32,
    ry: *mut u32,
) -> bool {
    unsafe {
        // The offset is signed (as C 3.7 does): a floating pane can be partly outside the window.
        let xoff = (*ctx).rxoff.wrapping_add(px) as i32;
        let xend = (xoff as u32).wrapping_add(nx);

        if !tty_is_visible(tty, ctx, px, py, nx, 1) {
            return false;
        }
        *ry = (*ctx).yoff + py - (*ctx).woy;
        // The columns of the sidebar: xoff is a column of the terminal, rxoff one of the window.
        let left = (*ctx).xoff.wrapping_sub((*ctx).rxoff);

        if xoff >= (*ctx).wox as i32 && xend <= (*ctx).wox + (*ctx).wsx {
            // All visible.
            *i = 0;
            *x = (*ctx).xoff + px - (*ctx).wox;
            *rx = nx;
        } else if xoff < (*ctx).wox as i32 && xend > (*ctx).wox + (*ctx).wsx {
            // Both left and right not visible.
            *i = (*ctx).wox;
            *x = left;
            *rx = (*ctx).wsx;
        } else if xoff < (*ctx).wox as i32 {
            // Left not visible.
            *i = (*ctx).wox - ((*ctx).rxoff + px);
            *x = left;
            *rx = nx - *i;
        } else {
            // Right not visible.
            *i = 0;
            *x = ((*ctx).xoff + px) - (*ctx).wox;
            *rx = (*ctx).wsx - (*x - left);
        }
        if *rx > nx {
            panic!("tty_clamp_line: x too big, {} > {}", *rx, nx);
        }

        true
    }
}

/// Clear a line.
pub unsafe fn tty_clear_line(
    tty: *mut tty,
    defaults: *const grid_cell,
    py: u32,
    px: u32,
    nx: u32,
    bg: u32,
) {
    unsafe {
        let c = (*tty).client;

        // log_debug("%s: %s, %u at %u,%u", __func__, (*c).name, nx, px, py);

        // Nothing to clear.
        if nx == 0 {
            return;
        }

        // If genuine BCE is available, can try escape sequences.
        if !(*c).overlay_clip && !tty_fake_bce(tty, defaults, bg) {
            // Off the end of the line, use EL if available.
            if px + nx >= (*tty).sx && tty_term_has((*tty).term, tty_code_code::TTYC_EL) {
                tty_cursor(tty, px, py);
                tty_putcode(&mut *tty, tty_code_code::TTYC_EL);
                return;
            }

            // At the start of the line. Use EL1.
            if px == 0 && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) {
                tty_cursor(tty, px + nx - 1, py);
                tty_putcode(&mut *tty, tty_code_code::TTYC_EL1);
                return;
            }

            // Section of line. Use ECH if possible.
            if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) {
                tty_cursor(tty, px, py);
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_ECH, nx as i32);
                return;
            }
        }

        // Couldn't use an escape sequence, use spaces. Clear only the visible
        // bit if there is an overlay.
        let r = tty_check_overlay_range(tty, px, py, nx);
        for i in 0..(*r).ranges.len() {
            let rr = (&(*r).ranges)[i];
            if rr.nx != 0 {
                tty_cursor(tty, rr.px, py);
                tty_repeat_space(tty, rr.nx);
            }
        }
    }
}

/// Clear a line, adjusting to visible part of pane.
pub unsafe fn tty_clear_pane_line(
    tty: *mut tty,
    ctx: *const tty_ctx,
    py: u32,
    px: u32,
    nx: u32,
    bg: u32,
) {
    unsafe {
        let c = (*tty).client;

        let mut i = 0;
        let mut x = 0;
        let mut rx = 0;
        let mut ry = 0;

        log_debug!(
            "tty_clear_pane_line: {}, {} at {},{}",
            _s((*c).name),
            nx,
            px,
            py
        );

        if tty_clamp_line(
            tty,
            ctx,
            px,
            py,
            nx,
            &raw mut i,
            &raw mut x,
            &raw mut rx,
            &raw mut ry,
        ) {
            tty_clear_line(tty, &raw const (*ctx).defaults, ry, x, rx, bg);
        }
    }
}

/// Clamp area position to visible part of pane.
pub unsafe fn tty_clamp_area(
    tty: *mut tty,
    ctx: *const tty_ctx,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
    i: *mut u32,
    j: *mut u32,
    x: *mut u32,
    y: *mut u32,
    rx: *mut u32,
    ry: *mut u32,
) -> bool {
    unsafe {
        let xoff = (*ctx).rxoff + px;
        let yoff = (*ctx).ryoff + py;

        if !tty_is_visible(tty, ctx, px, py, nx, ny) {
            return false;
        }

        // The columns of the sidebar: xoff is a column of the terminal, rxoff one of the window.
        let left = (*ctx).xoff.wrapping_sub((*ctx).rxoff);

        if xoff >= (*ctx).wox && xoff + nx <= (*ctx).wox + (*ctx).wsx {
            // All visible.
            *i = 0;
            *x = (*ctx).xoff + px - (*ctx).wox;
            *rx = nx;
        } else if xoff < (*ctx).wox && xoff + nx > (*ctx).wox + (*ctx).wsx {
            // Both left and right not visible.
            *i = (*ctx).wox;
            *x = left;
            *rx = (*ctx).wsx;
        } else if xoff < (*ctx).wox {
            // Left not visible.
            *i = (*ctx).wox - ((*ctx).rxoff + px);
            *x = left;
            *rx = nx - *i;
        } else {
            // Right not visible.
            *i = 0;
            *x = ((*ctx).xoff + px) - (*ctx).wox;
            *rx = (*ctx).wsx - (*x - left);
        }
        if *rx > nx {
            panic!("tty_clamp_area: x too big, {} > {}", *rx, nx);
        }

        // yoff is in window coordinates; ctx->yoff - ctx->ryoff is the number of status lines above
        // the window on the terminal.
        if yoff >= (*ctx).woy && yoff + ny <= (*ctx).woy + (*ctx).wsy {
            // All visible.
            *j = 0;
            *y = (*ctx).yoff + py - (*ctx).woy;
            *ry = ny;
        } else if yoff < (*ctx).woy && yoff + ny > (*ctx).woy + (*ctx).wsy {
            // Both top and bottom not visible.
            *j = (*ctx).woy.wrapping_sub(yoff);
            *y = (*ctx).yoff.wrapping_sub((*ctx).ryoff);
            *ry = (*ctx).wsy;
        } else if yoff < (*ctx).woy {
            // Top not visible.
            *j = (*ctx).woy.wrapping_sub(yoff);
            *y = (*ctx).yoff.wrapping_sub((*ctx).ryoff);
            *ry = ny.wrapping_sub(*j);
        } else {
            // Bottom not visible.
            *j = 0;
            *y = ((*ctx).yoff + py) - (*ctx).woy;
            *ry = ((*ctx).woy + (*ctx).wsy).wrapping_sub(yoff);
        }
        if *ry > ny {
            panic!("tty_clamp_area: y too big, {} > {}", *ry, ny);
        }

        true
    }
}

/// Clear an area, adjusting to visible part of pane.
pub unsafe fn tty_clear_area(
    tty: *mut tty,
    ctx: *const tty_ctx,
    py: u32,
    ny: u32,
    px: u32,
    nx: u32,
    bg: u32,
) {
    unsafe {
        let c = (*tty).client;
        let defaults: *const grid_cell = &raw const (*ctx).defaults;
        const SIZEOF_TMP: usize = 64;
        let mut tmp: [u8; SIZEOF_TMP] = [0; SIZEOF_TMP];

        // log_debug("%s: %s, %u,%u at %u,%u", __func__, (*c).name, nx, ny, px, py);

        // Nothing to clear.
        if nx == 0 || ny == 0 {
            return;
        }

        // If genuine BCE is available, can try escape sequences.
        if !(*c).overlay_clip && !tty_fake_bce(tty, defaults, bg) {
            // Use ED if clearing off the bottom of the terminal.
            if px == 0
                && px + nx >= (*tty).sx
                && py + ny >= (*tty).sy
                && tty_term_has((*tty).term, tty_code_code::TTYC_ED)
            {
                tty_cursor(tty, 0, py);
                tty_putcode(&mut *tty, tty_code_code::TTYC_ED);
                return;
            }

            // On VT420 compatible terminals we can use DECFRA if the
            // background colour isn't default (because it doesn't work
            // after SGR 0).
            if (*(*tty).term).flags.intersects(term_flags::TERM_DECFRA)
                && !COLOUR_DEFAULT(bg as i32)
            {
                _ = xsnprintf_!(
                    (&raw mut tmp).cast(),
                    SIZEOF_TMP,
                    "\x1b[32;{};{};{};{}$x",
                    py + 1,
                    px + 1,
                    py + ny,
                    px + nx,
                );
                tty_puts_(
                    &mut *tty,
                    CStr::from_ptr((&raw const tmp).cast()).to_bytes(),
                );
                return;
            }

            // Full lines can be scrolled away to clear them.
            if px == 0
                && px + nx >= (*tty).sx
                && ny > 2
                && tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
                && tty_term_has((*tty).term, tty_code_code::TTYC_INDN)
            {
                tty_region(tty, py, py + ny - 1);
                tty_margin_off(tty);
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_INDN, ny as i32);
                return;
            }

            // If margins are supported, can just scroll the area off to
            // clear it.
            if nx > 2
                && ny > 2
                && tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
                && tty_use_margin(tty)
                && tty_term_has((*tty).term, tty_code_code::TTYC_INDN)
            {
                tty_region(tty, py, py + ny - 1);
                tty_margin(tty, px, px + nx - 1);
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_INDN, ny as i32);
                return;
            }
        }

        // Couldn't use an escape sequence, loop over the lines.
        for yy in py..(py + ny) {
            tty_clear_line(tty, defaults, yy, px, nx, bg);
        }
    }
}

/// Clear an area in a pane.
pub unsafe fn tty_clear_pane_area(
    tty: *mut tty,
    ctx: *const tty_ctx,
    py: u32,
    ny: u32,
    px: u32,
    nx: u32,
    bg: u32,
) {
    unsafe {
        let mut i: u32 = 0;
        let mut j: u32 = 0;
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        let mut rx: u32 = 0;
        let mut ry: u32 = 0;

        if tty_clamp_area(
            tty,
            ctx,
            px,
            py,
            nx,
            ny,
            &raw mut i,
            &raw mut j,
            &raw mut x,
            &raw mut y,
            &raw mut rx,
            &raw mut ry,
        ) {
            tty_clear_area(tty, ctx, y, ry, x, rx, bg);
        }
    }
}

pub unsafe fn tty_draw_pane(tty: *mut tty, ctx: *const tty_ctx, py: u32) {
    unsafe {
        let s = (*ctx).s;
        let nx = (*ctx).sx;
        let mut i: u32 = 0;
        let mut x: u32 = 0;
        let mut rx: u32 = 0;
        let mut ry: u32 = 0;

        // log_debug("%s: %s %u", __func__, (*(*tty).client).name, py);

        if !(*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        {
            tty_draw_line_visible(
                tty,
                s,
                0,
                py,
                nx,
                (*ctx).xoff,
                (*ctx).yoff + py,
                &raw const (*ctx).style_ctx,
            );
            return;
        }
        if tty_clamp_line(
            tty,
            ctx,
            0,
            py,
            nx,
            &raw mut i,
            &raw mut x,
            &raw mut rx,
            &raw mut ry,
        ) {
            tty_draw_line_visible(tty, s, i, py, rx, x, ry, &raw const (*ctx).style_ctx);
        }
    }
}

/// The cell to draw for a cell on this terminal: `gc` itself if the terminal can show it, else the
/// cell with a character of the alternate character set or underscores, made in `new`. The result
/// points to `gc` or to `new`.
pub unsafe fn tty_check_codeset(
    tty: *mut tty,
    gc: *const grid_cell,
    new: &mut grid_cell,
) -> *const grid_cell {
    unsafe {
        // Characters less than 0x7f are always fine, no matter what.
        if (*gc).data.size == 1 && (*gc).data.data[0] < 0x7f {
            return gc;
        }
        if (*gc).flags.intersects(grid_flag::TAB) {
            return gc;
        }

        // UTF-8 terminal and a UTF-8 character - fine.
        if (*(*tty).client).flags.intersects(client_flag::UTF8) {
            return gc;
        }
        memcpy__(&raw mut *new, gc);

        // See if this can be mapped to an ACS character.
        let c = tty_acs_reverse_get(&(*gc).data.data, (*gc).data.size as usize);
        if c != -1 {
            utf8_set(&mut new.data, c as u8);
            new.attr |= grid_attr::GRID_ATTR_CHARSET;
            return &raw const *new;
        }

        // Replace by the right number of underscores.
        new.data.size = (*gc).data.width;
        if new.data.size > UTF8_SIZE as u8 {
            new.data.size = UTF8_SIZE as u8;
        }
        new.data.data[..new.data.size as usize].fill(b'_');
        &raw const *new
    }
}

/// Check if a single character is covered by the overlay.
pub unsafe fn tty_check_overlay(tty: *mut tty, px: u32, py: u32) -> bool {
    unsafe {
        // With a single character, if there is anything visible (that is, the range is not
        // empty), it must be that character.
        let r = tty_check_overlay_range(tty, px, py, 1);
        !server_client_ranges_is_empty(&*r)
    }
}

/// Return parts of the input range which are visible.
pub unsafe fn tty_check_overlay_range(
    tty: *mut tty,
    px: u32,
    py: u32,
    nx: u32,
) -> *mut visible_ranges {
    unsafe {
        let overlay = (*(*tty).client)
            .overlay
            .filter(|_| (*(*tty).client).overlay_clip);
        let r = &mut **(*tty).r.get_or_insert_default();
        if let Some((ops, id)) = overlay {
            (ops.check)(id, px, py, nx, r);
        } else {
            r.ranges.clear();
            r.ranges.push(visible_range { px, nx });
        }
        r
    }
}

/// Update context for client (the image commands of a pane).
#[cfg(feature = "sixel")]
unsafe fn tty_image_set_client(wp: *mut window_pane, ttyctx: &mut tty_ctx, c: &mut client) -> i32 {
    unsafe {
        if (*(*c.session).curw).window != (*wp).window {
            return 0;
        }
        if (*wp).layout_cell.is_none() {
            return 0;
        }

        // Set the properties relevant to the current client.
        if tty_window_offset(
            &raw mut c.tty,
            &raw mut ttyctx.wox,
            &raw mut ttyctx.woy,
            &raw mut ttyctx.wsx,
            &raw mut ttyctx.wsy,
        ) != 0
        {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        } else {
            ttyctx.flags &= !tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        }

        ttyctx.xoff = ttyctx.rxoff.wrapping_add(sidebar_width(c));

        ttyctx.yoff = (*wp).yoff as u32;
        ttyctx.ryoff = (*wp).yoff as u32;
        if status_at_line(c) == 0 {
            ttyctx.yoff += status_line_size(c);
        }

        1
    }
}

#[cfg(feature = "sixel")]
pub unsafe fn tty_draw_images(c: *mut client, wp: *mut window_pane) {
    unsafe {
        use crate::server_state::with_images;

        let s = (*wp).screen;
        let mut n = 0;
        // Drawing an image does not change the list; an ID that the store does not know is no image.
        while let Some(&id) = (*s).images.as_deref().and_then(|list| list.get(n)) {
            n += 1;
            let Some((px, py)) = with_images(|st| st.get(id).map(|im| (im.px, im.py))) else {
                continue;
            };
            let mut ttyctx: tty_ctx = zeroed();
            memset0(&raw mut ttyctx);

            // Set the client independent properties.
            ttyctx.ocx = px;
            ttyctx.ocy = py;

            ttyctx.orlower = (*s).rlower;
            ttyctx.orupper = (*s).rupper;

            ttyctx.xoff = (*wp).xoff as u32;
            ttyctx.rxoff = (*wp).xoff as u32;
            ttyctx.sx = (*wp).sx;
            ttyctx.sy = (*wp).sy;

            ttyctx.data = tty_ctx_data::Image(id);
            ttyctx.target = TtyTarget::PaneImage(pane_id_of(wp));
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_INVISIBLE_PANES;
            tty_write_one(tty_cmd_sixelimage, c, &raw mut ttyctx);
        }
    }
}

pub unsafe fn tty_sync_start(tty: *mut tty) {
    unsafe {
        if (*tty).flags.intersects(tty_flags::TTY_BLOCK) {
            return;
        }
        if (*tty).flags.intersects(tty_flags::TTY_SYNCING) {
            return;
        }
        (*tty).flags |= tty_flags::TTY_SYNCING;

        if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) {
            // log_debug("%s sync start", (*(*tty).client).name);
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_SYNC, 1);
        }
    }
}

pub unsafe fn tty_sync_end(tty: *mut tty) {
    unsafe {
        if (*tty).flags.intersects(tty_flags::TTY_BLOCK) {
            return;
        }
        if !(*tty).flags.intersects(tty_flags::TTY_SYNCING) {
            return;
        }
        (*tty).flags &= !tty_flags::TTY_SYNCING;

        if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) {
            // log_debug("%s sync end", (*(*tty).client).name);
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_SYNC, 2);
        }
    }
}

pub fn tty_client_ready(ctx: &tty_ctx, c: &client) -> bool {
    if c.session.is_null() || c.tty.term.is_null() {
        return false;
    }
    if c.flags.intersects(client_flag::SUSPENDED) {
        return false;
    }

    // If invisible panes are allowed (used for passthrough), don't care if
    // redrawing or frozen.
    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_INVISIBLE_PANES) {
        return true;
    }

    if c.flags.intersects(client_flag::REDRAWWINDOW) {
        return false;
    }
    if c.tty.flags.intersects(tty_flags::TTY_FREEZE) {
        return false;
    }
    true
}

impl TtyTarget {
    /// Mark the object for a full redraw (what a command does when it cannot draw only a part).
    /// An object that is gone is not marked.
    pub unsafe fn redraw(self) {
        // SAFETY: as the caller says; the table gives the pointer of an object that is not freed
        // while the command runs.
        unsafe {
            match self {
                TtyTarget::None => {}
                TtyTarget::Pane(id) => screen_write_redraw(pane_ptr_any(id)),
                #[cfg(feature = "sixel")]
                TtyTarget::PaneImage(_) => {}
                TtyTarget::Popup(id) => popup_redraw(id),
            }
        }
    }

    /// Fit the context to the client: 1 if the client shows the object (the context is set for
    /// it), 0 if it does not, -1 to stop the walk over the clients.
    fn set_client(self, ctx: &mut tty_ctx, c: &mut client) -> i32 {
        // SAFETY: the client has a session (`tty_client_ready` checked it), and the pane pointers
        // come from the table: an object that is gone gives null, which the callee checks, and
        // the others are not freed while the command runs.
        unsafe {
            match self {
                TtyTarget::None => 0,
                TtyTarget::Pane(id) => match pane_ptr_any(id) {
                    wp if wp.is_null() => 0,
                    wp => screen_write_set_client(wp, ctx, c),
                },
                #[cfg(feature = "sixel")]
                TtyTarget::PaneImage(id) => match pane_ptr_any(id) {
                    wp if wp.is_null() => 0,
                    wp => tty_image_set_client(wp, ctx, c),
                },
                TtyTarget::Popup(id) => popup_set_client(id, ctx, c),
            }
        }
    }
}

pub unsafe fn tty_write(cmdfn: unsafe fn(*mut tty, *const tty_ctx), ctx: *mut tty_ctx) {
    unsafe {
        let target = (*ctx).target;
        if matches!(target, TtyTarget::None) {
            return;
        }

        // One borrow for the whole walk, not one per step: this runs for each drawn cell. Drawing
        // adds, closes and removes no client, as the plain TAILQ_FOREACH of C assumes.
        for_each_client(|c| {
            let c = c.as_ptr();
            // The one block that makes a reference to the client. It ends before the command
            // runs: the command reaches the client through the pointer of its tty. The walk gives
            // a client of the table, which nothing frees during it, and `ctx` is valid for writes
            // (the caller says so).
            let state = {
                if !tty_client_ready(&*ctx, &*c) {
                    return ControlFlow::Continue(());
                }
                target.set_client(&mut *ctx, &mut *c)
            };
            if state == -1 {
                return ControlFlow::Break(());
            }
            if state != 0 {
                cmdfn(&raw mut (*c).tty, ctx);
            }
            ControlFlow::Continue(())
        });
    }
}

/// Only write to the incoming tty instead of every client.
#[cfg(feature = "sixel")]
pub unsafe fn tty_write_one(
    cmdfn: unsafe fn(*mut tty, *const tty_ctx),
    c: *mut client,
    ctx: *mut tty_ctx,
) {
    unsafe {
        // The reference to the client ends before the command runs.
        let state = (*ctx).target.set_client(&mut *ctx, &mut *c);
        if state == 1 {
            cmdfn(&raw mut (*c).tty, ctx);
        }
    }
}

pub unsafe fn tty_cmd_insertcharacter(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || !tty_full_width(tty, ctx)
            || tty_fake_bce(tty, &(*ctx).defaults, (*ctx).bg)
            || (!tty_term_has((*tty).term, tty_code_code::TTYC_ICH)
                && !tty_term_has((*tty).term, tty_code_code::TTYC_ICH1))
            || (*c).overlay_clip
        {
            tty_draw_pane(tty, ctx, (*ctx).ocy);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);

        tty_emulate_repeat(
            tty,
            tty_code_code::TTYC_ICH,
            tty_code_code::TTYC_ICH1,
            (*ctx).data.n(),
        );
    }
}

pub unsafe fn tty_cmd_deletecharacter(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || !tty_full_width(tty, ctx)
            || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg)
            || (!tty_term_has((*tty).term, tty_code_code::TTYC_DCH)
                && !tty_term_has((*tty).term, tty_code_code::TTYC_DCH1))
            || (*c).overlay_clip
        {
            tty_draw_pane(tty, ctx, (*ctx).ocy);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);

        tty_emulate_repeat(
            tty,
            tty_code_code::TTYC_DCH,
            tty_code_code::TTYC_DCH1,
            (*ctx).data.n(),
        );
    }
}

pub unsafe fn tty_cmd_clearcharacter(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_clear_pane_line(tty, ctx, (*ctx).ocy, (*ctx).ocx, (*ctx).data.n(), (*ctx).bg);
    }
}

pub unsafe fn tty_cmd_insertline(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || !tty_full_width(tty, ctx)
            || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_IL1)
            || (*ctx).sx == 1
            || (*ctx).sy == 1
            || (*c).overlay_clip
        {
            tty_redraw_region(tty, ctx);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
        tty_margin_off(tty);
        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);

        tty_emulate_repeat(
            tty,
            tty_code_code::TTYC_IL,
            tty_code_code::TTYC_IL1,
            (*ctx).data.n(),
        );
        (*tty).cx = u32::MAX;
        (*tty).cy = u32::MAX;
    }
}

pub unsafe fn tty_cmd_deleteline(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || !tty_full_width(tty, ctx)
            || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_DL1)
            || (*ctx).sx == 1
            || (*ctx).sy == 1
            || (*c).overlay_clip
        {
            tty_redraw_region(tty, ctx);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
        tty_margin_off(tty);
        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);

        tty_emulate_repeat(
            tty,
            tty_code_code::TTYC_DL,
            tty_code_code::TTYC_DL1,
            (*ctx).data.n(),
        );
        (*tty).cx = u32::MAX;
        (*tty).cy = u32::MAX;
    }
}

pub unsafe fn tty_cmd_reverseindex(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx).ocy != (*ctx).orupper {
            return;
        }

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
            || tty_fake_bce(tty, &raw const (*ctx).defaults, 8)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
            || (!tty_term_has((*tty).term, tty_code_code::TTYC_RI)
                && !tty_term_has((*tty).term, tty_code_code::TTYC_RIN))
            || (*ctx).sx == 1
            || (*ctx).sy == 1
            || (*c).overlay_clip
        {
            tty_redraw_region(tty, ctx);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
        tty_margin_pane(tty, &*ctx);
        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).orupper);

        if tty_term_has((*tty).term, tty_code_code::TTYC_RI) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_RI);
        } else {
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_RIN, 1);
        }
    }
}

pub unsafe fn tty_cmd_scrollup(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
            || tty_fake_bce(tty, &raw const (*ctx).defaults, 8)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
            || (*ctx).sx == 1
            || (*ctx).sy == 1
            || (*c).overlay_clip
        {
            tty_redraw_region(tty, ctx);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
        tty_margin_pane(tty, &*ctx);

        if (*ctx).data.n() == 1 || !tty_term_has((*tty).term, tty_code_code::TTYC_INDN) {
            if !tty_use_margin(tty) {
                tty_cursor(tty, 0, (*tty).rlower);
            } else {
                tty_cursor(tty, (*tty).rright, (*tty).rlower);
            }
            for _ in 0..(*ctx).data.n() {
                tty_putc(&mut *tty, b'\n');
            }
        } else {
            if (*tty).cy == u32::MAX {
                tty_cursor(tty, 0, 0);
            } else {
                tty_cursor(tty, 0, (*tty).cy);
            }
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_INDN, (*ctx).data.n() as i32);
        }
    }
}

pub unsafe fn tty_cmd_scrolldown(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
            || tty_fake_bce(tty, &raw const (*ctx).defaults, 8)
            || !tty_term_has((*tty).term, tty_code_code::TTYC_CSR)
            || (!tty_term_has((*tty).term, tty_code_code::TTYC_RI)
                && !tty_term_has((*tty).term, tty_code_code::TTYC_RIN))
            || (*ctx).sx == 1
            || (*ctx).sy == 1
            || (*c).overlay_clip
        {
            tty_redraw_region(tty, ctx);
            return;
        }

        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
        tty_margin_pane(tty, &*ctx);
        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).orupper);

        if tty_term_has((*tty).term, tty_code_code::TTYC_RIN) {
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_RIN, (*ctx).data.n() as i32);
        } else {
            for _ in 0..(*ctx).data.n() {
                tty_putcode(&mut *tty, tty_code_code::TTYC_RI);
            }
        }
    }
}

pub unsafe fn tty_cmd_clearendofscreen(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, 0, (*ctx).sy - 1);
        tty_margin_off(tty);

        let mut px = 0;
        let mut nx = (*ctx).sx;
        let mut py = (*ctx).ocy + 1;
        let ny = (*ctx).sy - (*ctx).ocy - 1;

        tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);

        px = (*ctx).ocx;
        nx = (*ctx).sx - (*ctx).ocx;
        py = (*ctx).ocy;

        tty_clear_pane_line(tty, ctx, py, px, nx, (*ctx).bg);
    }
}

pub unsafe fn tty_cmd_clearstartofscreen(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, 0, (*ctx).sy - 1);
        tty_margin_off(tty);

        let mut px = 0;
        let mut nx = (*ctx).sx;
        let mut py = 0;
        let ny = (*ctx).ocy;

        tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);

        px = 0;
        nx = (*ctx).ocx + 1;
        py = (*ctx).ocy;

        tty_clear_pane_line(tty, ctx, py, px, nx, (*ctx).bg);
    }
}

pub unsafe fn tty_cmd_clearscreen(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);

        tty_region_pane(tty, ctx, 0, (*ctx).sy - 1);
        tty_margin_off(tty);

        let px = 0;
        let nx = (*ctx).sx;
        let py = 0;
        let ny = (*ctx).sy;

        tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
    }
}

pub unsafe fn tty_cmd_alignmenttest(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            || (*c).overlay_clip
        {
            (*ctx).target.redraw();
            return;
        }

        tty_attributes(
            tty,
            &raw const GRID_DEFAULT_CELL,
            &raw const (*ctx).style_ctx,
        );

        tty_region_pane(tty, ctx, 0, (*ctx).sy - 1);
        tty_margin_off(tty);

        for j in 0..(*ctx).sy {
            tty_cursor_pane(tty, ctx, 0, j);
            for _ in 0..(*ctx).sx {
                tty_putc(&mut *tty, b'E');
            }
        }
    }
}

pub unsafe fn tty_cmd_cell(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let gcp = (*ctx).cell;
        let s = (*ctx).s;
        let mut vis: u32 = 0;

        // u_int sums as in C: they wrap for a cell outside the view, which returns below.
        let px = (*ctx)
            .xoff
            .wrapping_add((*ctx).ocx)
            .wrapping_sub((*ctx).wox);
        let py = (*ctx)
            .yoff
            .wrapping_add((*ctx).ocy)
            .wrapping_sub((*ctx).woy);
        if !tty_is_visible(tty, ctx, (*ctx).ocx, (*ctx).ocy, 1, 1)
            || ((*gcp).data.width == 1 && !tty_check_overlay(tty, px, py))
        {
            return;
        }

        // Handle partially obstructed wide characters.
        if (*gcp).data.width > 1 {
            let r = tty_check_overlay_range(tty, px, py, (*gcp).data.width as u32);
            for rr in &(*r).ranges {
                vis += rr.nx;
            }
            if vis < (*gcp).data.width as u32 {
                tty_draw_line_visible(
                    tty,
                    s,
                    (*s).cx,
                    (*s).cy,
                    (*gcp).data.width as u32,
                    px,
                    py,
                    &raw const (*ctx).style_ctx,
                );
                return;
            }
        }

        if (*ctx).xoff + (*ctx).ocx - (*ctx).wox > (*tty).sx - 1
            && (*ctx).ocy == (*ctx).orlower
            && tty_full_width(tty, ctx)
        {
            tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
        }

        tty_margin_off(tty);
        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_CELL_INVALIDATE)
        {
            tty_invalidate(tty);
        }
        tty_cursor_pane_unless_wrap(tty, ctx, (*ctx).ocx, (*ctx).ocy);

        tty_cell(tty, (*ctx).cell, &raw const (*ctx).style_ctx);

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_CELL_INVALIDATE)
        {
            tty_invalidate(tty);
        }
    }
}

pub unsafe fn tty_cmd_cells(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let tty_ctx_data::Data { data: cp, size } = (*ctx).data else {
            return;
        };
        // The cells of one line: the size is the number of cells.
        let n = size as u32;

        if !tty_is_visible(tty, ctx, (*ctx).ocx, (*ctx).ocy, n, 1) {
            return;
        }

        if (*ctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            && ((*ctx).rxoff + (*ctx).ocx < (*ctx).wox
                || (*ctx).rxoff + (*ctx).ocx + n > (*ctx).wox + (*ctx).wsx)
        {
            if !(*ctx).flags.intersects(tty_ctx_flags::TTY_CTX_WRAPPED)
                || !tty_full_width(tty, ctx)
                || ((*(*tty).term).flags.intersects(term_flags::TERM_NOAM))
                || (*ctx).xoff + (*ctx).ocx != 0
                || (*ctx).yoff + (*ctx).ocy != (*tty).cy + 1
                || (*tty).cx < (*tty).sx
                || (*tty).cy == (*tty).rlower
            {
                tty_draw_pane(tty, ctx, (*ctx).ocy);
            } else {
                (*ctx).target.redraw();
            }
            return;
        }

        tty_margin_off(tty);
        tty_cursor_pane_unless_wrap(tty, ctx, (*ctx).ocx, (*ctx).ocy);
        tty_attributes(tty, (*ctx).cell, &raw const (*ctx).style_ctx);

        // Get tty position from pane position for overlay check.
        let px = (*ctx).xoff + (*ctx).ocx - (*ctx).wox;
        let py = (*ctx).yoff + (*ctx).ocy - (*ctx).woy;

        let r = tty_check_overlay_range(tty, px, py, n);
        for i in 0..(*r).ranges.len() {
            let rr = (&(*r).ranges)[i];
            if rr.nx != 0 {
                // Convert back to pane position for printing.
                let cx = rr.px - (*ctx).xoff + (*ctx).wox;
                tty_cursor_pane_unless_wrap(tty, ctx, cx, (*ctx).ocy);
                tty_putn(
                    &mut *tty,
                    std::slice::from_raw_parts(
                        cp.add(rr.px as usize - px as usize).cast(),
                        rr.nx as usize,
                    ),
                    rr.nx,
                );
            }
        }
    }
}

/// Redraw a line of `ctx.data.n()` cells of the pane from `ocx,ocy` as a line, the cells that are
/// on the client and not under an overlay.
pub unsafe fn tty_cmd_redrawline(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let (mut i, mut x, mut rx, mut ry) = (0, 0, 0, 0);

        if tty_clamp_line(
            tty,
            ctx,
            (*ctx).ocx,
            (*ctx).ocy,
            (*ctx).data.n(),
            &raw mut i,
            &raw mut x,
            &raw mut rx,
            &raw mut ry,
        ) {
            tty_draw_line_visible(
                tty,
                (*ctx).s,
                (*ctx).ocx + i,
                (*ctx).ocy,
                rx,
                x,
                ry,
                &raw const (*ctx).style_ctx,
            );
        }
    }
}

pub unsafe fn tty_cmd_setselection(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        if let tty_ctx_data::Sel { clip, data, size } = (*ctx).data {
            tty_set_selection(tty, clip, data, size);
        }
    }
}

pub unsafe fn tty_set_selection(tty: *mut tty, flags: *const u8, buf: *const u8, len: usize) {
    unsafe {
        if !(*tty).flags.intersects(tty_flags::TTY_STARTED) {
            return;
        }
        if !tty_term_has((*tty).term, tty_code_code::TTYC_MS) {
            return;
        }

        let data: &[u8] = if buf.is_null() {
            &[]
        } else {
            // SAFETY: the caller gives len bytes at buf.
            std::slice::from_raw_parts(buf, len)
        };
        let encoded = b64_ntop(data);

        (*tty).flags |= tty_flags::TTY_NOBLOCK;
        if !flags.is_null() {
            tty_putcode_ss(
                &mut *tty,
                tty_code_code::TTYC_MS,
                CStr::from_ptr(flags.cast()).to_bytes(),
                until_nul(encoded.as_ref()),
            );
        }
    }
}

pub unsafe fn tty_cmd_rawstring(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let tty_ctx_data::Data { data, size } = (*ctx).data else {
            return;
        };
        (*tty).flags |= tty_flags::TTY_NOBLOCK;
        tty_add(
            &mut *tty,
            if size == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(data, size)
            },
        );
        tty_invalidate(tty);
    }
}

#[cfg(feature = "sixel")]
pub unsafe fn tty_cmd_sixelimage(tty: *mut tty, ctx: *const tty_ctx) {
    use crate::image_sixel::{sixel_print, sixel_scale, sixel_size_in_cells};
    use crate::server_state::with_images;

    unsafe {
        let tty_ctx_data::Image(id) = (*ctx).data else {
            return;
        };
        let cx = (*ctx).ocx;
        let cy = (*ctx).ocy;

        let mut i: u32 = 0;
        let mut j: u32 = 0;
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        let mut rx: u32 = 0;
        let mut ry: u32 = 0;
        let mut fallback = 0;

        if !(*(*tty).term).flags.intersects(term_flags::TERM_SIXEL)
            && !tty_term_has((*tty).term, tty_code_code::TTYC_SXL)
        {
            fallback = 1;
        }
        if (*tty).xpixel == 0 || (*tty).ypixel == 0 {
            fallback = 1;
        }

        // The store has the image (it is not freed while the command runs).
        let Some((sx, sy)) = with_images(|st| st.get(id).map(|im| sixel_size_in_cells(&im.data)))
        else {
            return;
        };
        log_debug!("tty_cmd_sixelimage: image is {sx}x{sy}");
        if !tty_clamp_area(
            tty,
            ctx,
            cx,
            cy,
            sx,
            sy,
            &raw mut i,
            &raw mut j,
            &raw mut x,
            &raw mut y,
            &raw mut rx,
            &raw mut ry,
        ) {
            return;
        }
        log_debug!("tty_cmd_sixelimage: clamping to {i},{j}-{rx},{ry} fallback={fallback}");

        // Scale and print inside the store; the terminal gets the bytes outside it. No bytes (an
        // image that cannot be scaled or that has no colour) means no write.
        let (xpixel, ypixel) = ((*tty).xpixel, (*tty).ypixel);
        let data = with_images(|st| {
            let im = st.get(id)?;
            if fallback == 1 {
                Some(im.fallback.to_bytes().to_vec())
            } else {
                let new = sixel_scale(&im.data, xpixel, ypixel, i, j, rx, ry, 0)?;
                sixel_print(&new, Some(&im.data))
            }
        });
        if let Some(data) = data {
            log_debug!(
                "tty_cmd_sixelimage: {} bytes: {}",
                data.len(),
                String::from_utf8_lossy(&data)
            );
            tty_region_off(tty);
            tty_margin_off(tty);
            tty_cursor(tty, x, y);

            (*tty).flags |= tty_flags::TTY_NOBLOCK;
            tty_add(&mut *tty, &data);
            tty_invalidate(tty);
        }
    }
}

pub unsafe fn tty_cmd_syncstart(tty: *mut tty, ctx: *const tty_ctx) {
    unsafe {
        let c = (*tty).client;
        let flags = (*ctx).flags;

        if flags.contains(tty_ctx_flags::TTY_CTX_OVERLAY_SYNC | tty_ctx_flags::TTY_CTX_SYNC) {
            // This is an overlay and a command that moves the cursor so start synchronized
            // updates.
            tty_sync_start(tty);
        } else if !flags.intersects(tty_ctx_flags::TTY_CTX_OVERLAY_SYNC) {
            // This is a pane. If there is an overlay, always start; otherwise, only if requested.
            if flags.intersects(tty_ctx_flags::TTY_CTX_SYNC) || (*c).overlay.is_some() {
                tty_sync_start(tty);
            }
        }
    }
}

pub unsafe fn tty_cell(tty: *mut tty, gc: *const grid_cell, style_ctx: *const tty_style_ctx) {
    unsafe {
        // Skip last character if terminal is stupid.
        if ((*(*tty).term).flags.intersects(term_flags::TERM_NOAM))
            && (*tty).cy == (*tty).sy - 1
            && (*tty).cx == (*tty).sx - 1
        {
            return;
        }

        // If this is a padding character, do nothing.
        if (*gc).flags.intersects(grid_flag::PADDING) {
            return;
        }

        // Check if character is covered by overlay or floating pane.
        if !tty_check_overlay(tty, (*tty).cx, (*tty).cy) {
            return;
        }

        // Check the output codeset and apply attributes.
        let mut codeset: grid_cell = zeroed();
        let gcp = tty_check_codeset(tty, gc, &mut codeset);
        tty_attributes(tty, gcp, style_ctx);

        // If it is a single character, write with putc to handle ACS.
        if (*gcp).data.size == 1 {
            if (*gcp).data.data[0] < 0x20 || (*gcp).data.data[0] == 0x7f {
                return;
            }
            tty_putc(&mut *tty, (*gcp).data.data[0]);
            return;
        }

        // Write the data.
        tty_putn(
            &mut *tty,
            &(&(*gcp).data.data)[..(*gcp).data.size as usize],
            (*gcp).data.width as u32,
        );
    }
}

pub unsafe fn tty_reset(tty: *mut tty) {
    unsafe {
        let gc = &raw mut (*tty).cell;

        if !grid_cells_equal(&*gc, &GRID_DEFAULT_CELL) {
            if (*gc).link != 0 {
                tty_putcode_ss(&mut *tty, tty_code_code::TTYC_HLS, b"", b"");
            }
            if (*gc).attr.intersects(grid_attr::GRID_ATTR_CHARSET) && tty_acs_needed(tty) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_RMACS);
            }
            tty_putcode(&mut *tty, tty_code_code::TTYC_SGR0);
            memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        }
        memcpy__(&raw mut (*tty).last_cell, &raw const GRID_DEFAULT_CELL);
    }
}

pub unsafe fn tty_invalidate(tty: *mut tty) {
    unsafe {
        memcpy__(&raw mut (*tty).cell, &raw const GRID_DEFAULT_CELL);
        memcpy__(&raw mut (*tty).last_cell, &raw const GRID_DEFAULT_CELL);

        (*tty).cx = u32::MAX;
        (*tty).cy = u32::MAX;
        (*tty).rupper = u32::MAX;
        (*tty).rlower = u32::MAX;
        (*tty).rright = u32::MAX;
        (*tty).rleft = u32::MAX;

        if (*tty).flags.intersects(tty_flags::TTY_STARTED) {
            if tty_use_margin(tty) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_ENMG);
            }
            tty_putcode(&mut *tty, tty_code_code::TTYC_SGR0);

            (*tty).mode = mode_flag::all();
            tty_update_mode(tty, mode_flag::MODE_CURSOR, null_mut());

            tty_cursor(tty, 0, 0);
            tty_region_off(tty);
            tty_margin_off(tty);
        } else {
            (*tty).mode = mode_flag::MODE_CURSOR;
        }
    }
}

/// Turn off margin.
pub unsafe fn tty_region_off(tty: *mut tty) {
    unsafe {
        tty_region(tty, 0, (*tty).sy - 1);
    }
}

/// Set region inside pane.
pub unsafe fn tty_region_pane(tty: *mut tty, ctx: *const tty_ctx, rupper: u32, rlower: u32) {
    unsafe {
        tty_region(
            tty,
            (*ctx).yoff + rupper - (*ctx).woy,
            (*ctx).yoff + rlower - (*ctx).woy,
        );
    }
}

/// Set region at absolute position.
pub unsafe fn tty_region(tty: *mut tty, rupper: u32, rlower: u32) {
    unsafe {
        if (*tty).rlower == rlower && (*tty).rupper == rupper {
            return;
        }
        if !tty_term_has((*tty).term, tty_code_code::TTYC_CSR) {
            return;
        }

        (*tty).rupper = rupper;
        (*tty).rlower = rlower;

        // Some terminals (such as PuTTY) do not correctly reset the cursor to
        // 0,0 if it is beyond the last column (they do not reset their wrap
        // flag so further output causes a line feed). As a workaround, do an
        // explicit move to 0 first.
        if (*tty).cx >= (*tty).sx {
            if (*tty).cy == u32::MAX {
                tty_cursor(tty, 0, 0);
            } else {
                tty_cursor(tty, 0, (*tty).cy);
            }
        }

        tty_putcode_ii(
            &mut *tty,
            tty_code_code::TTYC_CSR,
            (*tty).rupper as i32,
            (*tty).rlower as i32,
        );
        (*tty).cx = u32::MAX;
        (*tty).cy = u32::MAX;
    }
}

/// Turn off margin.
pub unsafe fn tty_margin_off(tty: *mut tty) {
    unsafe {
        tty_margin(tty, 0, (*tty).sx - 1);
    }
}

/// Set margin inside pane.
pub unsafe fn tty_margin_pane(tty: *mut tty, ctx: &tty_ctx) {
    unsafe {
        let left = ctx.xoff.wrapping_sub(ctx.rxoff);
        let (l, r) = pane_margin(left, ctx.rxoff, ctx.sx, ctx.wox, ctx.wsx);
        tty_margin(tty, l, r);
    }
}

/// The left and right margin of a pane that is `sx` wide at column `rxoff` of a window that is
/// `wsx` wide and drawn from column `wox`, on a terminal that has `left` columns (the sidebar)
/// before the window. The offsets are signed (a floating pane can be partly outside the window)
/// and the margins stay inside the window.
fn pane_margin(left: u32, rxoff: u32, sx: u32, wox: u32, wsx: u32) -> (u32, u32) {
    let wsx = wsx as i32;
    let l = (rxoff.wrapping_sub(wox) as i32).clamp(0, wsx);
    let r = (rxoff.wrapping_add(sx).wrapping_sub(1).wrapping_sub(wox) as i32).clamp(0, wsx);
    (l as u32 + left, r as u32 + left)
}

// Set margin at absolute position.

pub unsafe fn tty_margin(tty: *mut tty, rleft: u32, rright: u32) {
    unsafe {
        if !tty_use_margin(tty) {
            return;
        }
        if (*tty).rleft == rleft && (*tty).rright == rright {
            return;
        }

        tty_putcode_ii(
            &mut *tty,
            tty_code_code::TTYC_CSR,
            (*tty).rupper as i32,
            (*tty).rlower as i32,
        );

        (*tty).rleft = rleft;
        (*tty).rright = rright;

        if rleft == 0 && rright == (*tty).sx - 1 {
            tty_putcode(&mut *tty, tty_code_code::TTYC_CLMG);
        } else {
            tty_putcode_ii(
                &mut *tty,
                tty_code_code::TTYC_CMG,
                rleft as i32,
                rright as i32,
            );
        }
        (*tty).cx = u32::MAX;
        (*tty).cy = u32::MAX;
    }
}

// Move the cursor, unless it would wrap itself when the next character is
// printed.

pub unsafe fn tty_cursor_pane_unless_wrap(tty: *mut tty, ctx: *const tty_ctx, cx: u32, cy: u32) {
    unsafe {
        if !(*ctx).flags.intersects(tty_ctx_flags::TTY_CTX_WRAPPED)
            || !tty_full_width(tty, ctx)
            || (*(*tty).term).flags.intersects(term_flags::TERM_NOAM)
            || (*ctx).xoff + cx != 0
            || (*ctx).yoff + cy != (*tty).cy + 1
            || (*tty).cx < (*tty).sx
            || (*tty).cy == (*tty).rlower
        {
            tty_cursor_pane(tty, ctx, cx, cy);
        } else {
            // log_debug("%s: will wrap at %u,%u", __func__, (*tty).cx, (*tty).cy);
        }
    }
}

// Move cursor inside pane.

pub unsafe fn tty_cursor_pane(tty: *mut tty, ctx: *const tty_ctx, cx: u32, cy: u32) {
    unsafe {
        tty_cursor(
            tty,
            (*ctx).xoff + cx - (*ctx).wox,
            (*ctx).yoff + cy - (*ctx).woy,
        );
    }
}

// Move cursor to absolute position.

pub unsafe fn tty_cursor(tty: *mut tty, mut cx: u32, cy: u32) {
    unsafe {
        let term = (*tty).term;

        if (*tty).flags.intersects(tty_flags::TTY_BLOCK) {
            return;
        }

        let thisx = (*tty).cx;
        let thisy = (*tty).cy;

        'out: {
            'absolute: {
                // If in the automargin space, and want to be there, do not move.
                // Otherwise, force the cursor to be in range (and complain).
                if cx == thisx && cy == thisy && cx == (*tty).sx {
                    return;
                }
                if cx > (*tty).sx - 1 {
                    cx = (*tty).sx - 1;
                } // log_debug("%s: x too big %u > %u", __func__, cx, (*tty).sx - 1);

                // No change.
                if cx == thisx && cy == thisy {
                    return;
                }

                // Currently at the very end of the line - use absolute movement.
                if thisx > (*tty).sx - 1 {
                    break 'absolute;
                }

                // Move to home position (0, 0).
                if cx == 0 && cy == 0 && tty_term_has(term, tty_code_code::TTYC_HOME) {
                    tty_putcode(&mut *tty, tty_code_code::TTYC_HOME);
                    break 'out;
                }

                // Zero on the next line.
                if cx == 0
                    && cy == thisy + 1
                    && thisy != (*tty).rlower
                    && (!tty_use_margin(tty) || (*tty).rleft == 0)
                {
                    tty_putc(&mut *tty, b'\r');
                    tty_putc(&mut *tty, b'\n');
                    break 'out;
                }

                // Moving column or row.
                if cy == thisy {
                    // Moving column only, row staying the same.

                    // To left edge.
                    if cx == 0 && (!tty_use_margin(tty) || (*tty).rleft == 0) {
                        tty_putc(&mut *tty, b'\r');
                        break 'out;
                    }

                    // One to the left.
                    // TODO underflows on debug rust
                    if cx == thisx.wrapping_sub(1) && tty_term_has(term, tty_code_code::TTYC_CUB1) {
                        tty_putcode(&mut *tty, tty_code_code::TTYC_CUB1);
                        break 'out;
                    }

                    // One to the right.
                    if cx == thisx + 1 && tty_term_has(term, tty_code_code::TTYC_CUF1) {
                        tty_putcode(&mut *tty, tty_code_code::TTYC_CUF1);
                        break 'out;
                    }

                    // Calculate difference.
                    let change: i32 = thisx as i32 - cx as i32; // +ve left, -ve right

                    // Use HPA if change is larger than absolute, otherwise move
                    // the cursor with CUB/CUF.
                    if change.unsigned_abs() > cx && tty_term_has(term, tty_code_code::TTYC_HPA) {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_HPA, cx as i32);
                        break 'out;
                    } else if change > 0
                        && tty_term_has(term, tty_code_code::TTYC_CUB)
                        && !tty_use_margin(tty)
                    {
                        if change == 2 && tty_term_has(term, tty_code_code::TTYC_CUB1) {
                            tty_putcode(&mut *tty, tty_code_code::TTYC_CUB1);
                            tty_putcode(&mut *tty, tty_code_code::TTYC_CUB1);
                            break 'out;
                        }
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_CUB, change);
                        break 'out;
                    } else if change < 0
                        && tty_term_has(term, tty_code_code::TTYC_CUF)
                        && !tty_use_margin(tty)
                    {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_CUF, -change);
                        break 'out;
                    }
                } else if cx == thisx {
                    // Moving row only, column staying the same.

                    // One above.
                    if thisy != (*tty).rupper
                        && cy + 1 == thisy // note avoids underflow in dev
                        && tty_term_has(term, tty_code_code::TTYC_CUU1)
                    {
                        tty_putcode(&mut *tty, tty_code_code::TTYC_CUU1);
                        break 'out;
                    }

                    // One below.
                    if thisy != (*tty).rlower
                        && cy == thisy + 1
                        && tty_term_has(term, tty_code_code::TTYC_CUD1)
                    {
                        tty_putcode(&mut *tty, tty_code_code::TTYC_CUD1);
                        break 'out;
                    }

                    // Calculate difference.
                    let change: i32 = thisy as i32 - cy as i32; // +ve up, -ve down

                    // Try to use VPA if change is larger than absolute or if this
                    // change would cross the scroll region, otherwise use CUU/CUD.
                    if change.unsigned_abs() > cy
                        || (change < 0 && cy as i32 - change > (*tty).rlower as i32)
                        || (change > 0 && cy as i32 - change < (*tty).rupper as i32)
                    {
                        if tty_term_has(term, tty_code_code::TTYC_VPA) {
                            tty_putcode_i(&mut *tty, tty_code_code::TTYC_VPA, cy as i32);
                            break 'out;
                        }
                    } else if change > 0 && tty_term_has(term, tty_code_code::TTYC_CUU) {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_CUU, change);
                        break 'out;
                    } else if change < 0 && tty_term_has(term, tty_code_code::TTYC_CUD) {
                        tty_putcode_i(&mut *tty, tty_code_code::TTYC_CUD, -change);
                        break 'out;
                    }
                }
            } // absolute:

            // Absolute movement.
            tty_putcode_ii(&mut *tty, tty_code_code::TTYC_CUP, cy as i32, cx as i32);
        } // out:
        (*tty).cx = cx;
        (*tty).cy = cy;
    }
}

pub unsafe fn tty_hyperlink(tty: *mut tty, gc: *const grid_cell, hl: Option<HyperlinksId>) {
    unsafe {
        if (*gc).link == (*tty).cell.link {
            return;
        }
        (*tty).cell.link = (*gc).link;

        let Some(hl) = hl else {
            return;
        };

        let link = if (*gc).link == 0 {
            None
        } else {
            hyperlinks_get(hl, (*gc).link)
        };
        match link {
            None => tty_putcode_ss(&mut *tty, tty_code_code::TTYC_HLS, b"", b""),
            Some(link) => tty_putcode_ss(
                &mut *tty,
                tty_code_code::TTYC_HLS,
                link.external_id.to_bytes(),
                link.uri.to_bytes(),
            ),
        }
    }
}

/// Work out the real colour of a default colour, so that it can be dimmed.
unsafe fn tty_dim_default_colour(tty: *mut tty, c: i32, foreground: bool) -> i32 {
    unsafe {
        if !COLOUR_DEFAULT(c) {
            return c;
        }

        if foreground && (*tty).fg != -1 {
            return (*tty).fg;
        }
        if !foreground && (*tty).bg != -1 {
            return (*tty).bg;
        }

        match (*(*tty).client).theme {
            client_theme::THEME_DARK => {
                if foreground {
                    7
                } else {
                    0
                }
            }
            client_theme::THEME_LIGHT => {
                if foreground {
                    0
                } else {
                    7
                }
            }
            _ => c,
        }
    }
}

/// Set the attributes of a cell on the terminal. A null `style_ctx` means the default cell, no
/// palette and no hyperlinks.
pub unsafe fn tty_attributes(tty: *mut tty, gc: *const grid_cell, style_ctx: *const tty_style_ctx) {
    unsafe {
        let tc = &raw mut (*tty).cell;
        let mut gc2: grid_cell = zeroed();

        // Use default style if not given.
        let default_style_ctx = tty_style_ctx {
            defaults: &raw const GRID_DEFAULT_CELL,
            palette: null(),
            dim: 0,
            hyperlinks: None,
        };
        let style_ctx = if style_ctx.is_null() {
            &raw const default_style_ctx
        } else {
            style_ctx
        };
        let palette = (*style_ctx).palette;

        // Copy cell and update default colours.
        memcpy__(&raw mut gc2, gc);
        if !(*gc).flags.intersects(grid_flag::NOPALETTE) {
            if gc2.fg == 8 {
                gc2.fg = (*(*style_ctx).defaults).fg;
            }
            if gc2.bg == 8 {
                gc2.bg = (*(*style_ctx).defaults).bg;
            }
            let mut changed = colour_palette_get(ptr_to_ref(palette), gc2.fg);
            if changed != -1 {
                gc2.fg = changed;
            }
            changed = colour_palette_get(ptr_to_ref(palette), gc2.bg);
            if changed != -1 {
                gc2.bg = changed;
            }
        }
        gc2.fg = tty_map_theme_colour(tty, gc2.fg);
        gc2.bg = tty_map_theme_colour(tty, gc2.bg);
        gc2.us = tty_map_theme_colour(tty, gc2.us);
        if (*style_ctx).dim != 0 {
            gc2.fg = tty_dim_default_colour(tty, gc2.fg, true);
            gc2.bg = tty_dim_default_colour(tty, gc2.bg, false);
            let mut changed = colour_dim(gc2.fg, (*style_ctx).dim);
            if changed != -1 {
                gc2.fg = changed;
            }
            changed = colour_dim(gc2.bg, (*style_ctx).dim);
            if changed != -1 {
                gc2.bg = changed;
            }
        }

        // Ignore cell if it is the same as the last one.
        if gc2.attr == (*tty).last_cell.attr
            && gc2.fg == (*tty).last_cell.fg
            && gc2.bg == (*tty).last_cell.bg
            && gc2.us == (*tty).last_cell.us
            && gc2.link == (*tty).last_cell.link
        {
            return;
        }

        // If no setab, try to use the reverse attribute as a best-effort for a
        // non-default background. This is a bit of a hack but it doesn't do
        // any serious harm and makes a couple of applications happier.
        if !tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) {
            if gc2.attr.intersects(grid_attr::GRID_ATTR_REVERSE) {
                if gc2.fg != 7 && !COLOUR_DEFAULT(gc2.fg) {
                    gc2.attr &= !grid_attr::GRID_ATTR_REVERSE;
                }
            } else if gc2.bg != 0 && !COLOUR_DEFAULT(gc2.bg) {
                gc2.attr |= grid_attr::GRID_ATTR_REVERSE;
            }
        }

        // Fix up the colours if necessary.
        tty_check_fg(tty, palette, &raw mut gc2);
        tty_check_bg(tty, palette, &raw mut gc2);
        tty_check_us(tty, palette, &raw mut gc2);

        // If any bits are being cleared or the underline colour is now default,
        // reset everything.
        if (*tc).attr.intersects(!gc2.attr) || (*tc).us != gc2.us && gc2.us == 0 {
            tty_reset(tty);
        }

        // Set the colours. This may call tty_reset() (so it comes next) and
        // may add to (NOT remove) the desired attributes.
        tty_colours(tty, &raw mut gc2);

        // Filter out attribute bits already set.
        let changed = gc2.attr & !(*tc).attr;
        (*tc).attr = gc2.attr;

        // Set the attributes.
        if changed.intersects(grid_attr::GRID_ATTR_BRIGHT) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_BOLD);
        }
        if changed.intersects(grid_attr::GRID_ATTR_DIM) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_DIM);
        }
        if changed.intersects(grid_attr::GRID_ATTR_ITALICS) {
            tty_set_italics(tty);
        }
        if changed.intersects(GRID_ATTR_ALL_UNDERSCORE) {
            if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_SMUL);
            } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_2) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SMULX, 2);
            } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_3) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SMULX, 3);
            } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_4) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SMULX, 4);
            } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_5) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SMULX, 5);
            }
        }
        if changed.intersects(grid_attr::GRID_ATTR_BLINK) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_BLINK);
        }
        if changed.intersects(grid_attr::GRID_ATTR_REVERSE) {
            if tty_term_has((*tty).term, tty_code_code::TTYC_REV) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_REV);
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_SMSO) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_SMSO);
            }
        }
        if changed.intersects(grid_attr::GRID_ATTR_HIDDEN) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_INVIS);
        }
        if changed.intersects(grid_attr::GRID_ATTR_STRIKETHROUGH) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_SMXX);
        }
        if changed.intersects(grid_attr::GRID_ATTR_OVERLINE) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_SMOL);
        }
        if changed.intersects(grid_attr::GRID_ATTR_CHARSET) && tty_acs_needed(tty) {
            tty_putcode(&mut *tty, tty_code_code::TTYC_SMACS);
        }

        // Set hyperlink if any.
        tty_hyperlink(tty, gc, (*style_ctx).hyperlinks);

        memcpy__(&raw mut (*tty).last_cell, &raw const gc2);
    }
}

pub unsafe fn tty_colours(tty: *mut tty, gc: *const grid_cell) {
    unsafe {
        let tc = &raw mut (*tty).cell;

        // No changes? Nothing is necessary.
        if (*gc).fg == (*tc).fg && (*gc).bg == (*tc).bg && (*gc).us == (*tc).us {
            return;
        }

        // Is either the default colour? This is handled specially because the
        // best solution might be to reset both colours to default, in which
        // case if only one is default need to fall onward to set the other
        // colour.
        if COLOUR_DEFAULT((*gc).fg) || COLOUR_DEFAULT((*gc).bg) {
            if tty_term_flag((*tty).term, tty_code_code::TTYC_AX) == 0 {
                tty_reset(tty);
            } else {
                if COLOUR_DEFAULT((*gc).fg) && !COLOUR_DEFAULT((*tc).fg) {
                    tty_puts_(&mut *tty, b"\x1b[39m");
                    (*tc).fg = (*gc).fg;
                }
                if COLOUR_DEFAULT((*gc).bg) && !COLOUR_DEFAULT((*tc).bg) {
                    tty_puts_(&mut *tty, b"\x1b[49m");
                    (*tc).bg = (*gc).bg;
                }
            }
        } // If don't have AX, send sgr0. This resets both colours to default.
        // Otherwise, try to set the default colour only as needed.

        // Set the foreground colour.
        if !COLOUR_DEFAULT((*gc).fg) && (*gc).fg != (*tc).fg {
            tty_colours_fg(tty, gc);
        }

        // Set the background colour. This must come after the foreground as
        // tty_colours_fg() can call tty_reset().
        if !COLOUR_DEFAULT((*gc).bg) && (*gc).bg != (*tc).bg {
            tty_colours_bg(tty, gc);
        }

        // Set the underscore colour.
        if (*gc).us != (*tc).us {
            tty_colours_us(tty, gc);
        }
    }
}

/// Map a theme colour to the colour that the client has for it. Other colours stay as they are.
unsafe fn tty_map_theme_colour(tty: *const tty, colour: i32) -> i32 {
    unsafe {
        if colour & COLOUR_FLAG_THEME == 0 {
            return colour;
        }

        let n = (colour & 0xff) as usize;
        if n >= COLOUR_THEME_COUNT || tty.is_null() || (*tty).client.is_null() {
            return 8;
        }

        let m = (*(*tty).client).theme_colours[n];
        if m == -1 || m & COLOUR_FLAG_THEME != 0 {
            return 8;
        }
        m
    }
}

pub unsafe fn tty_check_fg(tty: *const tty, palette: *const colour_palette, gc: *mut grid_cell) {
    unsafe {
        let mut c: i32;

        // Perform substitution if this pane has a palette. If the bright
        // attribute is set and Nobr is not present, use the bright entry in
        // the palette by changing to the aixterm colour
        if !(*gc).flags.intersects(grid_flag::NOPALETTE) {
            c = (*gc).fg;
            if c < 8
                && (*gc).attr.intersects(grid_attr::GRID_ATTR_BRIGHT)
                && !tty_term_has((*tty).term, tty_code_code::TTYC_NOBR)
            {
                c += 90;
            }
            c = colour_palette_get(ptr_to_ref(palette), c);
            if c != -1 {
                (*gc).fg = c;
            }
        }
        (*gc).fg = tty_map_theme_colour(tty, (*gc).fg);

        // Is this a 24-bit colour?
        if (*gc).fg & COLOUR_FLAG_RGB != 0 {
            // Not a 24-bit terminal? Translate to 256-colour palette.
            if (*(*tty).term).flags.intersects(term_flags::TERM_RGBCOLOURS) {
                return;
            }
            let (r, g, b) = colour_split_rgb((*gc).fg);
            (*gc).fg = colour_find_rgb(r, g, b);
        }

        // How many colours does this terminal have?
        let colours = if (*(*tty).term).flags.intersects(term_flags::TERM_256COLOURS) {
            256
        } else {
            tty_term_number((*tty).term, tty_code_code::TTYC_COLORS) as u32
        };

        // Is this a 256-colour colour?
        if (*gc).fg & COLOUR_FLAG_256 != 0 {
            // And not a 256 colour mode?
            if colours >= 256 {
                return;
            }
            (*gc).fg = colour_256to16((*gc).fg);
            if (*gc).fg & 8 == 0 {
                return;
            }
            (*gc).fg &= 7;
            if colours >= 16 {
                (*gc).fg += 90;
            } else if (*gc).fg == 0 && (*gc).bg == 0 {
                // Mapping to black-on-black or white-on-white is not much use, so
                // change the foreground.
                (*gc).fg = 7;
            } else if (*gc).fg == 7 && (*gc).bg == 7 {
                (*gc).fg = 0;
            }
            return;
        }

        // Is this an aixterm colour?
        if (*gc).fg >= 90 && (*gc).fg <= 97 && colours < 16 {
            (*gc).fg -= 90;
            (*gc).attr |= grid_attr::GRID_ATTR_BRIGHT;
        }
    }
}

pub unsafe fn tty_check_bg(tty: *const tty, palette: *const colour_palette, gc: *mut grid_cell) {
    unsafe {
        let c: i32;

        // Perform substitution if this pane has a palette.
        if !(*gc).flags.intersects(grid_flag::NOPALETTE) {
            c = colour_palette_get(ptr_to_ref(palette), (*gc).bg);
            if c != -1 {
                (*gc).bg = c;
            }
        }
        (*gc).bg = tty_map_theme_colour(tty, (*gc).bg);

        // Is this a 24-bit colour?
        if (*gc).bg & COLOUR_FLAG_RGB != 0 {
            // Not a 24-bit terminal? Translate to 256-colour palette.
            if (*(*tty).term).flags.intersects(term_flags::TERM_RGBCOLOURS) {
                return;
            }
            let (r, g, b) = colour_split_rgb((*gc).bg);
            (*gc).bg = colour_find_rgb(r, g, b);
        }

        // How many colours does this terminal have?
        let colours = if (*(*tty).term).flags.intersects(term_flags::TERM_256COLOURS) {
            256
        } else {
            tty_term_number((*tty).term, tty_code_code::TTYC_COLORS) as u32
        };

        // Is this a 256-colour colour?
        if (*gc).bg & COLOUR_FLAG_256 != 0 {
            // And not a 256 colour mode? Translate to 16-colour
            // palette. Bold background doesn't exist portably, so just
            // discard the bold bit if set.
            if colours >= 256 {
                return;
            }
            (*gc).bg = colour_256to16((*gc).bg);
            if (*gc).bg & 8 == 0 {
                return;
            }
            (*gc).bg &= 7;
            if colours >= 16 {
                (*gc).bg += 90;
            }
            return;
        }

        // Is this an aixterm colour?
        if (*gc).bg >= 90 && (*gc).bg <= 97 && colours < 16 {
            (*gc).bg -= 90;
        }
    }
}

pub unsafe fn tty_check_us(tty: *const tty, palette: *const colour_palette, gc: *mut grid_cell) {
    unsafe {
        let mut c;

        // Perform substitution if this pane has a palette.
        if !(*gc).flags.intersects(grid_flag::NOPALETTE) {
            c = colour_palette_get(ptr_to_ref(palette), (*gc).us);
            if c != -1 {
                (*gc).us = c;
            }
        }
        (*gc).us = tty_map_theme_colour(tty, (*gc).us);

        // Convert underscore colour if only RGB can be supported.
        if !tty_term_has((*tty).term, tty_code_code::TTYC_SETULC1) {
            c = colour_force_rgb((*gc).us);
            if c == -1 {
                (*gc).us = 8;
            } else {
                (*gc).us = c;
            }
        }
    }
}

pub unsafe fn tty_colours_fg(tty: *mut tty, gc: *const grid_cell) {
    unsafe {
        let tc = &raw mut (*tty).cell;
        let sizeof_s: usize = 32;
        let mut s: [u8; 32] = [0; 32];

        'save: {
            // If the current colour is an aixterm bright colour and the new is not,
            // reset because some terminals do not clear bright correctly.
            if (*tty).cell.fg >= 90 && (*tty).cell.fg <= 97 && ((*gc).fg < 90 || (*gc).fg > 97) {
                tty_reset(tty);
            }

            // Is this a 24-bit or 256-colour colour?
            if (*gc).fg & COLOUR_FLAG_RGB != 0 || (*gc).fg & COLOUR_FLAG_256 != 0 {
                if tty_try_colour(tty, (*gc).fg, c!("38")) == 0 {
                    break 'save;
                }
                // Should not get here, already converted in tty_check_fg.
                return;
            }

            // Is this an aixterm bright colour?
            if (*gc).fg >= 90 && (*gc).fg <= 97 {
                if (*(*tty).term).flags.intersects(term_flags::TERM_256COLOURS) {
                    _ = xsnprintf_!((&raw mut s).cast(), sizeof_s, "\x1b[{}m", (*gc).fg,);
                    tty_puts_(&mut *tty, CStr::from_ptr((&raw const s).cast()).to_bytes());
                } else {
                    tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAF, (*gc).fg - 90 + 8);
                }
                break 'save;
            }

            // Otherwise set the foreground colour.
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAF, (*gc).fg);
        } // save:

        // Save the new values in the terminal current cell.
        (*tc).fg = (*gc).fg;
    }
}

pub unsafe fn tty_colours_bg(tty: *mut tty, gc: *const grid_cell) {
    unsafe {
        let tc = &raw mut (*tty).cell;
        let sizeof_s: usize = 32;
        let mut s: [u8; 32] = [0; 32];

        'save: {
            // Is this a 24-bit or 256-colour colour?
            if (*gc).bg & COLOUR_FLAG_RGB != 0 || (*gc).bg & COLOUR_FLAG_256 != 0 {
                if tty_try_colour(tty, (*gc).bg, c!("48")) == 0 {
                    break 'save;
                }
                // Should not get here, already converted in tty_check_bg.
                return;
            }

            // Is this an aixterm bright colour?
            if (*gc).bg >= 90 && (*gc).bg <= 97 {
                if (*(*tty).term).flags.intersects(term_flags::TERM_256COLOURS) {
                    _ = xsnprintf_!((&raw mut s).cast(), sizeof_s, "\x1b[{}m", (*gc).bg + 10,);
                    tty_puts_(&mut *tty, CStr::from_ptr((&raw const s).cast()).to_bytes());
                } else {
                    tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAB, (*gc).bg - 90 + 8);
                }
                break 'save;
            }

            // Otherwise set the background colour.
            tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAB, (*gc).bg);
        } //save:

        // Save the new values in the terminal current cell.
        (*tc).bg = (*gc).bg;
    }
}

pub unsafe fn tty_colours_us(tty: *mut tty, gc: *const grid_cell) {
    unsafe {
        let tc = &raw mut (*tty).cell;
        let mut c: u32;

        'save: {
            // Clear underline colour.
            if COLOUR_DEFAULT((*gc).us) {
                tty_putcode(&mut *tty, tty_code_code::TTYC_OL);
                break 'save;
            }

            // If this is not an RGB colour, use Setulc1 if it exists, otherwise
            // convert.
            if !(*gc).us & COLOUR_FLAG_RGB != 0 {
                c = (*gc).us as u32;
                if (!c & COLOUR_FLAG_256 as u32 != 0) && (90..=97).contains(&c) {
                    c -= 82;
                }
                tty_putcode_i(
                    &mut *tty,
                    tty_code_code::TTYC_SETULC1,
                    c as i32 & !COLOUR_FLAG_256,
                );
                return;
            }

            // Setulc and setal follows the ncurses(3) one argument "direct colour"
            // capability format. Calculate the colour value.
            let (r, g, b) = colour_split_rgb((*gc).us);
            c = (65536 * r as u32) + (256 * g as u32) + b as u32;

            // Write the colour. Only use setal if the RGB flag is set because the
            // non-RGB version may be wrong.
            if tty_term_has((*tty).term, tty_code_code::TTYC_SETULC) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETULC, c as i32);
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETAL)
                && tty_term_has((*tty).term, tty_code_code::TTYC_RGB)
            {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAL, c as i32);
            }
        } // save:

        // Save the new values in the terminal current cell.
        (*tc).us = (*gc).us;
    }
}

pub unsafe fn tty_try_colour(tty: *mut tty, colour: i32, type_: *const u8) -> i32 {
    unsafe {
        if colour & COLOUR_FLAG_256 != 0 {
            if *type_ == b'3' && tty_term_has((*tty).term, tty_code_code::TTYC_SETAF) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAF, colour & 0xff);
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) {
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_SETAB, colour & 0xff);
            }
            return 0;
        }

        if colour & COLOUR_FLAG_RGB != 0 {
            let (r, g, b) = colour_split_rgb(colour & 0xffffff);
            if *type_ == b'3' && tty_term_has((*tty).term, tty_code_code::TTYC_SETRGBF) {
                tty_putcode_iii(
                    &mut *tty,
                    tty_code_code::TTYC_SETRGBF,
                    r as i32,
                    g as i32,
                    b as i32,
                );
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETRGBB) {
                tty_putcode_iii(
                    &mut *tty,
                    tty_code_code::TTYC_SETRGBB,
                    r as i32,
                    g as i32,
                    b as i32,
                );
            }
            return 0;
        }

        -1
    }
}

pub unsafe fn tty_window_default_style(gc: *mut grid_cell, wp: *mut window_pane) {
    unsafe {
        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        (*gc).fg = (*wp).palette.fg;
        (*gc).bg = (*wp).palette.bg;
    }
}

unsafe fn tty_style_changed(wp: *mut window_pane) {
    unsafe {
        let oo = (*wp).options_ptr();

        // log_debug("%%%u: style changed", (*wp).id);
        (*wp).flags &= !window_pane_flags::PANE_STYLECHANGED;

        let ft = format_create(
            null_mut(),
            null_mut(),
            (FORMAT_PANE | (*wp).id) as i32,
            format_flags::FORMAT_NOJOBS,
        );
        format_defaults(ft, null_mut(), None, None, NonNull::new(wp));

        tty_window_default_style(&raw mut (*wp).cached_active_gc, wp);
        let sy = style_add(
            &raw mut (*wp).cached_active_gc,
            oo,
            c!("window-active-style"),
            ft,
        );
        (*wp).cached_active_dim = (*sy).dim as u32;

        tty_window_default_style(&raw mut (*wp).cached_gc, wp);
        let sy = style_add(&raw mut (*wp).cached_gc, oo, c!("window-style"), ft);
        (*wp).cached_dim = (*sy).dim as u32;

        format_free(ft);
    }
}

/// Get the default colours of a pane. If `dim` is not null, it is set to the dim percentage of
/// the pane style.
pub unsafe fn tty_default_colours(gc: *mut grid_cell, wp: *mut window_pane, dim: *mut u32) {
    unsafe {
        if (*wp).flags.intersects(window_pane_flags::PANE_STYLECHANGED) {
            tty_style_changed(wp);
        }

        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        if wp == (*(*wp).window).active && (*wp).cached_active_gc.fg != 8 {
            (*gc).fg = (*wp).cached_active_gc.fg;
        } else {
            (*gc).fg = (*wp).cached_gc.fg;
        }
        if wp == (*(*wp).window).active && (*wp).cached_active_gc.bg != 8 {
            (*gc).bg = (*wp).cached_active_gc.bg;
        } else {
            (*gc).bg = (*wp).cached_gc.bg;
        }

        if !dim.is_null() {
            *dim = if wp == (*(*wp).window).active {
                (*wp).cached_active_dim
            } else {
                (*wp).cached_dim
            };
        }
    }
}

pub unsafe fn tty_default_attributes(tty: *mut tty, bg: u32, style_ctx: *const tty_style_ctx) {
    unsafe {
        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        gc.bg = bg as i32;
        tty_attributes(tty, &gc, style_ctx);
    }
}

pub extern "C-unwind" fn tty_clipboard_query_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let tty = tty_of_client(id_from_bits(data));
    if tty.is_null() {
        return;
    }
    // SAFETY: `tty` is the tty of a client that is not freed (see `tty_of_client`).
    unsafe {
        (*tty).flags &= !tty_flags::TTY_OSC52QUERY;
    }
}

pub unsafe fn tty_clipboard_query(tty: *mut tty) {
    unsafe {
        let tv = libc::timeval {
            tv_sec: TTY_QUERY_TIMEOUT as i64,
            tv_usec: 0,
        };

        if (*tty).flags.intersects(tty_flags::TTY_STARTED)
            && !(*tty).flags.intersects(tty_flags::TTY_OSC52QUERY)
        {
            tty_putcode_ss(&mut *tty, tty_code_code::TTYC_MS, b"", b"?");
            (*tty).flags |= tty_flags::TTY_OSC52QUERY;
            (*tty).clipboard_timer.add(Some(&tv));
        }
    }
}

/// The strings of the array of a global option (adapter for the options, which are not rewritten).
///
/// # Safety
/// The global options are valid.
pub unsafe fn tty_option_strings(option: &str) -> Vec<Vec<u8>> {
    let mut strings = Vec::new();
    // SAFETY: as the caller says. The option entry, its items and their strings are valid until
    // the next change of the option, and each string is copied at once.
    unsafe {
        let o = options_get_only(GLOBAL_OPTIONS, option);
        let mut a = options_array_first(o);
        while !a.is_null() {
            let ov = options_array_item_value(a);
            strings.push(cstr_bytes((*ov).string_ptr()).unwrap_or_default().to_vec());
            a = options_array_next(a);
        }
    }
    strings
}

/// The client that a terminal is made for (adapter for `tty_term_create`: the client, its
/// environment and its features are not rewritten).
struct TermHost(*mut client);

impl TermClient for TermHost {
    fn name(&self) -> Vec<u8> {
        // SAFETY: the client of a tty that opens is valid, and its name is a C string.
        unsafe { cstr_bytes((*self.0).name) }
            .unwrap_or_default()
            .to_vec()
    }

    fn option_strings(&self, option: &str) -> Vec<Vec<u8>> {
        // SAFETY: the global options are valid.
        unsafe { tty_option_strings(option) }
    }

    fn parse_features(&mut self, features: &[u8], sep: &[u8]) {
        // SAFETY: the client of a tty that opens is valid.
        unsafe { tty_parse_client_features(self.0, features, sep) }
    }

    fn colorterm(&self) -> Option<Vec<u8>> {
        // SAFETY: the client of a tty that opens is valid, and so is its environment.
        unsafe {
            let envent = environ_find((*self.0).environ, c!("COLORTERM"));
            if envent.is_null() {
                return None;
            }
            (*envent).value().map(<[u8]>::to_vec)
        }
    }

    fn apply_features(&mut self, term: &mut tty_term) -> bool {
        // SAFETY: the client of a tty that opens is valid.
        unsafe { tty_apply_features(self.0, term) }
    }
}

/// Make the terminal of a tty from the name and the capabilities that its client sent, and put it
/// in the table. It gives null and the text of the error in `cause` (the caller frees it) if the
/// terminal cannot be used.
///
/// # Safety
/// `tty` is the tty of a client, and `cause` can be written.
pub unsafe fn tty_term_for_tty(tty: *mut tty, cause: *mut *mut u8) -> *mut tty_term {
    // SAFETY: as the caller says. The capabilities are C strings that the client owns.
    unsafe {
        let c = (*tty).client;
        let caps: Vec<Vec<u8>> = (*c)
            .term_caps
            .iter()
            .flat_map(|caps| caps.iter().map(|cap| cap.to_vec()))
            .collect();
        let name = (*c).term_name.as_deref().unwrap_or_default();
        match tty_term_create(&mut TermHost(c), name, &caps) {
            Ok(mut term) => {
                term.tty = tty;
                insert_term(term).as_ptr()
            }
            Err(text) => {
                *cause = xstrdup_bytes(&text).as_ptr();
                null_mut()
            }
        }
    }
}

/// Take the terminal out of the table and drop it.
///
/// # Safety
/// `term` points to a terminal of the table.
pub unsafe fn tty_term_free(term: *mut tty_term) {
    // SAFETY: as the caller says.
    let id = unsafe { (*term).id };
    if let Some(term) = remove_term(id) {
        tty_term_drop(term);
    }
}

/// Does the terminal have the capability (adapter for the code that holds a pointer to the
/// terminal).
///
/// # Safety
/// `term` points to a terminal of the table.
pub unsafe fn tty_term_has(term: *mut tty_term, code: tty_code_code) -> bool {
    // SAFETY: as the caller says.
    unsafe { (&*term).has(code) }
}

/// Does the terminal have the capability with this name (adapter, see `tty_term_has`).
///
/// # Safety
/// `term` points to a terminal of the table.
pub unsafe fn tty_term_has_name(term: *mut tty_term, name: &str) -> bool {
    // SAFETY: as the caller says.
    unsafe { (&*term).has_name(name) }
}

/// The string of the capability (adapter, see `tty_term_has`). It is valid until the terminal
/// changes or goes: the caller uses it at once.
///
/// # Safety
/// `term` points to a terminal of the table.
pub unsafe fn tty_term_string<'a>(term: *mut tty_term, code: tty_code_code) -> &'a [u8] {
    // SAFETY: as the caller says.
    unsafe { (&*term).string(code) }
}

/// The number of the capability (adapter, see `tty_term_has`).
///
/// # Safety
/// `term` points to a terminal of the table.
pub unsafe fn tty_term_number(term: *mut tty_term, code: tty_code_code) -> i32 {
    // SAFETY: as the caller says.
    unsafe { (&*term).number(code) }
}

/// The flag of the capability (adapter, see `tty_term_has`).
///
/// # Safety
/// `term` points to a terminal of the table.
pub unsafe fn tty_term_flag(term: *mut tty_term, code: tty_code_code) -> i32 {
    // SAFETY: as the caller says.
    unsafe { (&*term).flag(code) }
}

/// Read the terminfo entry of the terminal `name` as a C array of "code=value" strings (adapter
/// for the client, which sends the array to the server). It gives 0, or -1 and the text of the
/// error in `cause`. The caller frees `cause` and the array (`tty_term_free_list`).
///
/// # Safety
/// `name` is a C string, and `caps`, `ncaps` and `cause` can be written.
pub unsafe fn tty_term_read_list(
    name: *const u8,
    _fd: i32,
    caps: *mut *mut *mut u8,
    ncaps: *mut u32,
    cause: *mut *mut u8,
) -> i32 {
    // SAFETY: as the caller says. The array is made with `xreallocarray` and its strings with
    // `xstrdup_bytes`, which `tty_term_free_list` frees.
    unsafe {
        match tty_term_read_caps(CStr::from_ptr(name.cast()).to_bytes()) {
            Ok(list) => {
                *ncaps = 0;
                *caps = null_mut();
                for cap in &list {
                    *caps =
                        xreallocarray((*caps).cast(), (*ncaps) as usize + 1, size_of::<*mut u8>())
                            .as_ptr()
                            .cast();
                    *(*caps).add(*ncaps as usize) = xstrdup_bytes(cap).as_ptr();
                    (*ncaps) += 1;
                }
                0
            }
            Err(text) => {
                *cause = xstrdup_bytes(&text).as_ptr();
                -1
            }
        }
    }
}

/// Free the array of `tty_term_read_list` (adapter for the client and for the server client).
///
/// # Safety
/// `caps` and its `ncaps` strings are from `tty_term_read_list` or from `xstrdup`, or `caps` is
/// null and `ncaps` is 0.
pub unsafe fn tty_term_free_list(caps: *mut *mut u8, ncaps: u32) {
    // SAFETY: as the caller says.
    unsafe {
        for i in 0..ncaps {
            free_(*caps.add(i as usize));
        }
        free_(caps);
    }
}

/// Decode the vis(3) escapes of the text (as `strunvis` does, up to the first NUL byte of the
/// text and of the result). None if the text does not decode (adapter for `strunvis`, which has
/// no safe form).
pub fn tty_term_unvis(text: &[u8]) -> Option<Vec<u8>> {
    let src = CString::new(until_nul(text)).ok()?;
    // The decoded text is never longer than the text, and `strunvis` adds a NUL.
    let mut dst = vec![0u8; src.as_bytes().len() + 1];
    // SAFETY: `src` is a C string and `dst` has room for the decoded text and its NUL.
    let n = unsafe { crate::compat::strunvis(dst.as_mut_ptr(), src.as_ptr().cast()) };
    let n = usize::try_from(n).ok()?;
    dst.truncate(n);
    Some(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unvis_decodes_the_escapes() {
        assert_eq!(
            tty_term_unvis(b"a\\033[Hb").as_deref(),
            Some(&b"a\x1b[Hb"[..])
        );
        assert_eq!(tty_term_unvis(b"plain").as_deref(), Some(&b"plain"[..]));
        assert_eq!(tty_term_unvis(b"").as_deref(), Some(&b""[..]));
        assert_eq!(tty_term_unvis(b"a\x80b").as_deref(), Some(&b"a\x80b"[..]));
        assert_eq!(tty_term_unvis(b"x\\^Zy").as_deref(), Some(&b"x\x1ay"[..]));
    }

    /// Colour of `tty_check_fg` for a 256-colour `fg` on `bg`, on a terminal with `colours` colours.
    fn check_fg(colours: i32, fg: i32, bg: i32) -> i32 {
        // SAFETY: the zero tty is only read for its term.
        unsafe {
            let mut term = tty_term::blank();
            term.codes[tty_code_code::TTYC_COLORS as usize] = TtyCode::Number(colours);
            let mut t: tty = zeroed();
            t.term = &raw mut term;
            let mut gc = GRID_DEFAULT_CELL;
            gc.flags |= grid_flag::NOPALETTE;
            gc.fg = fg | COLOUR_FLAG_256;
            gc.bg = bg;
            tty_check_fg(&raw const t, null(), &raw mut gc);
            gc.fg
        }
    }

    #[test]
    fn bright_black_on_black_becomes_white_with_eight_colours() {
        assert_eq!(check_fg(8, 8, 0), 7);
    }

    #[test]
    fn bright_black_is_kept_when_background_is_not_black() {
        assert_eq!(check_fg(8, 8, 1), 0);
        assert_eq!(check_fg(8, 8, 8), 0);
    }

    #[test]
    fn bright_black_is_aixterm_with_sixteen_colours() {
        assert_eq!(check_fg(16, 8, 0), 90);
    }

    #[test]
    fn bright_white_on_white_becomes_black_with_eight_colours() {
        assert_eq!(check_fg(8, 15, 7), 0);
    }

    #[test]
    fn bright_white_is_kept_when_background_is_not_white() {
        assert_eq!(check_fg(8, 15, 0), 7);
        assert_eq!(check_fg(8, 15, 6), 7);
    }

    #[test]
    fn white_on_white_without_the_bright_bit_is_not_changed() {
        assert_eq!(check_fg(8, 7, 7), 7);
    }

    /// Is the bright attribute of the terminal cell still set after `tty_colours_fg` moves the
    /// cell from the foreground colour `old` to `new`? It is gone only if the terminal was reset.
    fn bright_kept_by_fg_change(old: i32, new: i32) -> bool {
        // SAFETY: the terminal has no code, so no code is written, and the zero tty is only read
        // for its term and its cell.
        unsafe {
            let mut term = tty_term::blank();
            let mut t: tty = zeroed();
            t.term = &raw mut term;
            memcpy__(&raw mut t.cell, &raw const GRID_DEFAULT_CELL);
            t.cell.attr = grid_attr::GRID_ATTR_BRIGHT;
            t.cell.fg = old;
            let mut gc = GRID_DEFAULT_CELL;
            gc.fg = new;
            tty_colours_fg(&raw mut t, &raw const gc);
            t.cell.attr.intersects(grid_attr::GRID_ATTR_BRIGHT)
        }
    }

    #[test]
    fn a_bright_aixterm_colour_is_reset_when_the_new_colour_is_not_bright() {
        assert!(!bright_kept_by_fg_change(91, 1));
        assert!(!bright_kept_by_fg_change(97, 7));
        assert!(!bright_kept_by_fg_change(97, 256 | COLOUR_FLAG_256));
    }

    #[test]
    fn a_colour_that_is_not_aixterm_bright_is_not_reset() {
        assert!(bright_kept_by_fg_change(1, 2));
        assert!(bright_kept_by_fg_change(98, 1));
        assert!(bright_kept_by_fg_change(100 | COLOUR_FLAG_256, 2));
        assert!(bright_kept_by_fg_change(
            200 | COLOUR_FLAG_256,
            100 | COLOUR_FLAG_256
        ));
    }

    #[test]
    fn a_bright_aixterm_colour_is_kept_for_another_bright_aixterm_colour() {
        assert!(bright_kept_by_fg_change(91, 92));
    }

    #[test]
    fn the_block_sizes_wrap_as_in_c() {
        assert_eq!(TTY_BLOCK_START(80, 24), 1 + 80 * 24 * 8);
        assert_eq!(TTY_BLOCK_STOP(80, 24), 1 + 80 * 24 / 8);
        // 30000 x 30000 overflows u_int in C: the products wrap.
        let area = 30000u32.wrapping_mul(30000);
        assert_eq!(
            TTY_BLOCK_START(30000, 30000),
            area.wrapping_mul(8).wrapping_add(1)
        );
        assert_eq!(TTY_BLOCK_STOP(30000, 30000), (area / 8).wrapping_add(1));
        // The sum wraps too: 536870911 x 8 + 1 does not fit in u_int.
        assert_eq!(TTY_BLOCK_START(0x1fff_ffff, 1), 0xffff_fff9);
        assert_eq!(TTY_BLOCK_START(0x2000_0000, 1), 1);
        assert_eq!(TTY_BLOCK_STOP(u32::MAX, 1), 0x2000_0000);
    }

    #[test]
    fn the_pane_margin_stays_inside_the_window() {
        assert_eq!(pane_margin(0, 0, 10, 0, 80), (0, 9));
        assert_eq!(pane_margin(0, 11, 10, 5, 80), (6, 15));
        // A floating pane partly left of the window and one partly right of it.
        assert_eq!(pane_margin(0, 0u32.wrapping_sub(3), 10, 0, 80), (0, 6));
        assert_eq!(pane_margin(0, 75, 20, 0, 80), (75, 80));
        assert_eq!(pane_margin(0, 0u32.wrapping_sub(30), 10, 0, 80), (0, 0));
    }

    #[test]
    fn the_pane_margin_starts_after_the_sidebar() {
        // The margins are terminal columns: the window area begins at column 26, and the right
        // margin of a pane at the right edge of the window is not cut.
        assert_eq!(pane_margin(26, 0, 27, 0, 54), (26, 52));
        assert_eq!(pane_margin(26, 28, 26, 0, 54), (54, 79));
        assert_eq!(pane_margin(26, 0, 54, 0, 54), (26, 79));
    }
}
