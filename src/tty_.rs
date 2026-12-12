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
//! The output to the terminal of a client: the commands of the screen writer (`tty_cmd_*`), the
//! drawing of cells and lines, the colours and attributes, the cursor, region and margins, and the
//! life of the tty (open, start, stop, close, the events of the descriptor).
//!
//! The output functions take `&mut tty` and bytes and are safe. What is still unsafe is marked
//! with `expect(unsafe_code)`:
//! - the reads of the client through the back pointer of the tty (the tty is a part of the client,
//!   so one field is read through a raw pointer, and no reference to the whole client is made),
//!   and the terminal of the tty, which the table of terminals owns;
//! - the context of a command (`tty_ctx`): its screen and cell are raw pointers, and the data of
//!   the cell commands, the raw string and the selection are raw bytes;
//! - the walk over the clients (`tty_write`, `tty_write_one`), the targets of a command, and the
//!   code of the panes and popups that gets raw pointers;
//! - the life of the tty and its events (`tty_init` to `tty_free`, the callbacks of the libevent
//!   events), the window offset, and the client features;
//! - the adapters that keep a raw tty pointer for the code of the client, the keys, the options and
//!   the input (`tty_reset`, `tty_cursor`, `tty_set_title`, `tty_set_selection` and the like), and
//!   the adapters for the terminal table (`tty_term_*`);
//! - the tests that build a tty from zero bytes.
#![deny(unsafe_code)]

use std::ops::ControlFlow;

use crate::options_::*;
use crate::*;
use crate::{colour::colour_split_rgb, compat::b64::b64_ntop};

thread_local! {
    /// The file that gets a copy of all the output (`tmux-out-PID.log`) while the log is on.
    static TTY_LOG: std::cell::RefCell<Option<std::fs::File>> = const { std::cell::RefCell::new(None) };
}

#[inline]
fn tty_use_margin(tty: &tty) -> bool {
    tty.term().flags.intersects(term_flags::TERM_DECSLRM)
}

#[inline]
fn tty_full_width(tty: &tty, ctx: &tty_ctx) -> bool {
    ctx.xoff == 0 && ctx.sx >= tty.sx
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

/// The descriptor of a client, or None if it has none: the client owns it, and this borrow has no
/// lifetime of its own.
///
/// # Safety
/// `c` points to a client, and its descriptor is open as long as the result is used.
#[expect(unsafe_code)]
pub unsafe fn client_fd<'a>(c: *const client) -> Option<std::os::fd::BorrowedFd<'a>> {
    // SAFETY: as the caller says; a negative number is no descriptor.
    unsafe {
        let fd = (*c).fd_raw();
        (fd >= 0).then(|| std::os::fd::BorrowedFd::borrow_raw(fd))
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_init(tty_ptr: *mut tty, c: *mut client) -> i32 {
    unsafe {
        let Some(fd) = client_fd(c) else {
            return -1;
        };
        if !sys::isatty(fd) {
            return -1;
        }

        memset0(tty_ptr);
        let tty = &mut *tty_ptr;
        tty.client = c;

        tty.cstyle = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
        tty.ccolour = -1;
        tty.fg = -1;
        tty.bg = -1;
        tty.mouse_last_pane = -1;

        match sys::tcgetattr(fd) {
            Ok(tio) => tty.tio = tio,
            Err(_) => return -1,
        }

        0
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_resize(tty_ptr: *mut tty) {
    unsafe {
        let tty = &mut *tty_ptr;
        let c = tty.client;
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
                && tty.out.is_some()
                && !tty.flags.intersects(tty_flags::TTY_WINSIZEQUERY)
                && tty.term().flags.intersects(term_flags::TERM_VT100LIKE)
            {
                tty_puts_(tty, b"\x1b[18t\x1b[14t");
                tty.flags |= tty_flags::TTY_WINSIZEQUERY;
            }
        } else {
            sx = 80;
            sy = 24;
            xpixel = 0;
            ypixel = 0;
        }
        // log_debug("%s: %s now %ux%u (%ux%u)", __func__, (*c).name, sx, sy, xpixel, ypixel);
        tty_set_size(tty, sx, sy, xpixel, ypixel);
        tty_invalidate_(tty);
    }
}

/// Set the size of the terminal in cells and in pixels per cell (adapter for the resize code).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_set_size(tty_ptr: *mut tty, sx: u32, sy: u32, xpixel: u32, ypixel: u32) {
    // SAFETY: as the caller says.
    let tty = unsafe { &mut *tty_ptr };
    tty.sx = sx;
    tty.sy = sy;
    tty.xpixel = xpixel;
    tty.ypixel = ypixel;
}

/// The client of an event of its tty: none if the client is gone. The callbacks get the ID of the
/// client in their argument. The entry of the table lives until the client is freed, and
/// `tty_close` deletes the events of the tty before that, so a callback that runs has a client
/// that is not freed. No reference is made: each callback makes its own, for as short a time as it
/// can, and none is held across a call that can lose the client.
fn tty_event_client(data: *mut c_void) -> Option<NonNull<client>> {
    NonNull::new(client_ptr_any(id_from_bits(data)))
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

    /// The visible ranges that the last `tty_check_overlay_range` made.
    pub fn ranges(&self) -> &[visible_range] {
        self.r.as_ref().map_or(&[], |r| &r.ranges)
    }

    /// The terminal of an open tty. A tty that is not open has none: C reads a null pointer
    /// there, and so the program stops here.
    #[expect(unsafe_code)]
    pub fn term(&self) -> &tty_term {
        // SAFETY: the terminal of a tty is in the table of terminals from `tty_open` to
        // `tty_close`, which takes it out and clears the pointer, and the table does not move it.
        unsafe { self.term.as_ref() }.expect("the tty has no terminal")
    }

    /// Does the terminal have the capability?
    pub fn has(&self, code: tty_code_code) -> bool {
        self.term().has(code)
    }

    /// The flag capability of the terminal.
    pub fn flag(&self, code: tty_code_code) -> i32 {
        self.term().flag(code)
    }

    /// The number capability of the terminal.
    pub fn number(&self, code: tty_code_code) -> i32 {
        self.term().number(code)
    }

    /// Does the client of the tty clip its drawing to the overlay? The fields of the client that
    /// follow are read through the back pointer, one field each: the tty is a part of the client,
    /// so no reference to the whole client is made. A tty with no client (not initialised) gives
    /// the value of an empty client.
    #[expect(unsafe_code)]
    pub fn client_overlay_clip(&self) -> bool {
        // SAFETY: the client of an initialised tty is valid (it owns the tty), and the read of one
        // field makes no reference.
        !self.client.is_null() && unsafe { (&raw const (*self.client).overlay_clip).read() }
    }

    /// The overlay of the client, if it clips.
    #[expect(unsafe_code)]
    pub fn client_overlay(&self) -> Option<(&'static overlay_ops, PopupId)> {
        if self.client.is_null() {
            return None;
        }
        // SAFETY: as `client_overlay_clip`.
        unsafe {
            (&raw const (*self.client).overlay)
                .read()
                .filter(|_| (&raw const (*self.client).overlay_clip).read())
        }
    }

    /// Does the client show UTF-8?
    #[expect(unsafe_code)]
    pub fn client_utf8(&self) -> bool {
        // SAFETY: as `client_overlay_clip`.
        !self.client.is_null()
            && unsafe { (&raw const (*self.client).flags).read() }.intersects(client_flag::UTF8)
    }

    /// The theme of the client.
    #[expect(unsafe_code)]
    pub fn client_theme(&self) -> client_theme {
        if self.client.is_null() {
            return client_theme::THEME_UNKNOWN;
        }
        // SAFETY: as `client_overlay_clip`.
        unsafe { (&raw const (*self.client).theme).read() }
    }

    /// The colour that the client has for the theme colour `n`, or None for no client.
    #[expect(unsafe_code)]
    pub fn client_theme_colour(&self, n: usize) -> Option<i32> {
        if n >= COLOUR_THEME_COUNT || self.client.is_null() {
            return None;
        }
        // SAFETY: as `client_overlay_clip`; `n` is inside the array.
        unsafe {
            Some(
                (&raw const (*self.client).theme_colours)
                    .cast::<i32>()
                    .add(n)
                    .read(),
            )
        }
    }

    /// The name of the client, for the log.
    #[expect(unsafe_code)]
    pub fn client_name(&self) -> DisplayCStrPtr {
        if self.client.is_null() {
            return DisplayCStrPtr(null());
        }
        // SAFETY: as `client_overlay_clip`; the name is a C string or null.
        unsafe { _s((&raw const (*self.client).name).read()) }
    }

    /// Should this terminal use ACS in place of UTF-8 line drawing (as `tty_acs_needed`)?
    pub fn acs_needed(&self) -> bool {
        (self.has(tty_code_code::TTYC_U8) && self.number(tty_code_code::TTYC_U8) == 0)
            || !self.client_utf8()
    }

    /// The bytes to output in place of the ACS character `ch` (up to the first NUL), or None.
    #[expect(unsafe_code)]
    pub fn acs_get(&mut self, ch: u8) -> Option<[u8; 4]> {
        if self.acs_needed() {
            let acs = self.term().acs[ch as usize];
            return (acs[0] != 0).then_some([acs[0], acs[1], 0, 0]);
        }
        // `tty_acs_get` reads the terminal and the client of an open tty.
        self.term();
        // SAFETY: the tty is open, so the terminal and the client are there. The result is null or
        // an entry of the static table, which is 4 bytes.
        unsafe {
            let p = tty_acs_get(self, ch);
            (!p.is_null()).then(|| p.cast::<[u8; 4]>().read())
        }
    }
}

#[expect(unsafe_code)]
pub extern "C-unwind" fn tty_read_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let Some(c) = tty_event_client(data) else {
        return;
    };
    let c = c.as_ptr();
    // The read, in a block of its own: the reference to the tty ends before the client is lost or
    // the keys run (both can reach the client by other paths).
    // SAFETY: `c` is a client that is not freed (see `tty_event_client`).
    let lost = unsafe {
        let tty = &mut (*c).tty;
        let name = (*c).name;
        let Some(in_) = tty.in_.as_ref().map(EvBuffer::as_ptr) else {
            return;
        };
        let size = EVBUFFER_LENGTH(in_);

        let nread = evbuffer_read(in_, (*c).fd_raw(), -1);
        if nread == 0 || nread == -1 {
            if nread == 0 {
                log_debug!("{}: read closed", _s(name));
            } else {
                log_debug!("{}: read error: {}", _s(name), strerror(errno!()));
            }
            if let Some(event_in) = &tty.event_in {
                event_in.del();
            }
            true
        } else {
            log_debug!("{}: read {} bytes (already {})", _s(name), nread, size);
            false
        }
    };
    // SAFETY: as above. The client is lost as in C: it is closed here, and the tty is not used
    // again by this function. Each call of the key code gets the tty by a new pointer.
    unsafe {
        if lost {
            server_client_lost(c);
            return;
        }
        while tty_keys_next(&raw mut (*c).tty) != 0 {}
    }
}

#[expect(unsafe_code)]
pub extern "C-unwind" fn tty_timer_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let Some(c) = tty_event_client(data) else {
        return;
    };
    // SAFETY: `c` is a client that is not freed (see `tty_event_client`). The function calls no
    // server code (the invalidate only writes the output of the tty), so nothing reaches the
    // client by another path while this reference lives.
    let c = unsafe { &mut *c.as_ptr() };
    let tty = &mut c.tty;
    let tv = libc::timeval {
        tv_sec: 0,
        tv_usec: TTY_BLOCK_INTERVAL,
    };

    // log_debug("%s: %zu discarded", (*c).name, tty.discarded);

    c.flags |= CLIENT_ALLREDRAWFLAGS;
    c.discarded += tty.discarded;

    if tty.discarded < TTY_BLOCK_STOP(tty.sx, tty.sy) as usize {
        tty.flags &= !tty_flags::TTY_BLOCK;
        tty_invalidate_(tty);
        return;
    }
    tty.discarded = 0;
    tty.timer.add(Some(&tv));
}

#[expect(unsafe_code)]
pub unsafe fn tty_block_maybe(tty: &mut tty) -> i32 {
    unsafe {
        let c = tty.client;
        let size = tty.out_len();
        let tv = libc::timeval {
            tv_sec: 0,
            tv_usec: TTY_BLOCK_INTERVAL,
        };

        if size == 0 {
            tty.flags &= !tty_flags::TTY_NOBLOCK;
        } else if tty.flags.intersects(tty_flags::TTY_NOBLOCK) {
            return 0;
        }

        if size < TTY_BLOCK_START(tty.sx, tty.sy) as usize {
            return 0;
        }

        if tty.flags.intersects(tty_flags::TTY_BLOCK) {
            return 1;
        }
        tty.flags |= tty_flags::TTY_BLOCK;

        // log_debug("%s: can't keep up, %zu discarded", (*c).name, size);

        if let Some(out) = tty.out.as_mut() {
            out.drain(size);
        }
        (*c).discarded += size;

        tty.discarded = 0;
        tty.timer.add(Some(&tv));
        1
    }
}

#[expect(unsafe_code)]
pub extern "C-unwind" fn tty_write_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let Some(c) = tty_event_client(data) else {
        return;
    };
    let c = c.as_ptr();
    // SAFETY: `c` is a client that is not freed (see `tty_event_client`). The function calls no
    // server code, so nothing reaches the client by another path while the reference to its tty
    // lives.
    unsafe {
        let tty = &mut (*c).tty;
        let Some(out) = tty.out.as_ref().map(EvBuffer::as_ptr) else {
            return;
        };

        let nwrite: i32 = evbuffer_write(out, (*c).fd_raw());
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

        if tty.out_len() != 0
            && let Some(event_out) = &tty.event_out
        {
            event_out.add(None);
        }
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_open(tty_ptr: *mut tty, cause: *mut *mut u8) -> i32 {
    unsafe {
        // The terminal keeps this pointer to the tty, so it comes from the one that the caller gave.
        let term = tty_term_for_tty(tty_ptr, cause);
        let tty = &mut *tty_ptr;
        let c = tty.client;

        tty.term = term;
        if tty.term.is_null() {
            tty_close(tty);
            return -1;
        }
        tty.flags |= tty_flags::TTY_OPENED;

        tty.flags &= !(tty_flags::TTY_NOCURSOR
            | tty_flags::TTY_FREEZE
            | tty_flags::TTY_BLOCK
            | tty_flags::TTY_TIMER);

        // SAFETY: the descriptor of the client is open while its tty is open: the events go before
        // it is closed (`tty_close`).
        let fd = std::os::fd::BorrowedFd::borrow_raw((*c).fd_raw());
        let bits = id_bits(client_id_of(c));
        tty.event_in = Some(Event::new_fd(
            fd,
            EV_PERSIST | EV_READ,
            tty_read_callback,
            bits,
        ));
        tty.in_ = Some(EvBuffer::new());

        tty.event_out = Some(Event::new_fd(fd, EV_WRITE, tty_write_callback, bits));
        tty.out = Some(EvBuffer::new());

        tty.clipboard_timer.set(tty_clipboard_query_callback, bits);
        tty.start_timer.set(tty_start_timer_callback, bits);
        tty.timer.set(tty_timer_callback, bits);

        tty_start_tty(tty);
        tty_keys_build(tty);

        0
    }
}

#[expect(unsafe_code)]
pub extern "C-unwind" fn tty_start_timer_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let Some(c) = tty_event_client(data) else {
        return;
    };
    // SAFETY: `c` is a client that is not freed (see `tty_event_client`), and the tty is a part
    // of it. No reference to the tty lives across `tty_update_features`, which takes a pointer.
    unsafe {
        let tty = &raw mut (*c.as_ptr()).tty;
        log_debug!("{}: start timer fired", (*tty).client_name());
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

fn tty_start_start_timer(tty: &tty) {
    let tv = libc::timeval {
        tv_sec: TTY_QUERY_TIMEOUT as i64,
        tv_usec: 0,
    };

    log_debug!("{}: start timer started", tty.client_name());
    tty.start_timer.del();
    tty.start_timer.add(Some(&tv));
}

#[expect(unsafe_code)]
pub unsafe fn tty_start_tty(tty_ptr: *mut tty) {
    unsafe {
        let tty = &mut *tty_ptr;
        let c = tty.client;

        setblocking((*c).fd_raw(), 0);
        if let Some(event_in) = &tty.event_in {
            event_in.add(None);
        }

        let mut tio = tty.tio;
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

        if options_get_number_(global_options(), "clear-on-attach") != 0 {
            tty_putcode(tty, tty_code_code::TTYC_SMCUP);
            tty_putcode(tty, tty_code_code::TTYC_CLEAR);
        } else {
            tty_putcode_ii(
                tty,
                tty_code_code::TTYC_CSR,
                0,
                tty.sy.wrapping_sub(1) as i32,
            );
            tty_putcode_ii(
                tty,
                tty_code_code::TTYC_CUP,
                0,
                tty.sy.wrapping_sub(1) as i32,
            );
            if tty.has(tty_code_code::TTYC_INDN) {
                tty_putcode_i(tty, tty_code_code::TTYC_INDN, tty.sy.wrapping_add(1) as i32);
            } else if tty.has(tty_code_code::TTYC_IND) {
                for _ in 0..tty.sy.wrapping_add(1) {
                    tty_putcode(tty, tty_code_code::TTYC_IND);
                }
            } else {
                tty_putcode(tty, tty_code_code::TTYC_CLEAR);
            }
        }
        tty_putcode(tty, tty_code_code::TTYC_SMKX);

        if tty_acs_needed(tty) {
            // log_debug("%s: using capabilities for ACS", (*c).name);
            tty_putcode(tty, tty_code_code::TTYC_ENACS);
        } else {
            // log_debug("%s: using UTF-8 for ACS", (*c).name);
        }

        tty_putcode(tty, tty_code_code::TTYC_CNORM);
        if tty.has(tty_code_code::TTYC_KMOUS) {
            tty_puts_(tty, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            tty_puts_(tty, b"\x1b[?1006l\x1b[?1005l");
        }
        if tty.has(tty_code_code::TTYC_ENBP) {
            tty_putcode(tty, tty_code_code::TTYC_ENBP);
        }

        if tty.term().flags.intersects(term_flags::TERM_VT100LIKE) {
            // Subscribe to theme changes and request theme now.
            tty_puts_(tty, b"\x1b[?2031h\x1b[?996n");
        }

        tty_start_start_timer(tty);

        tty.flags |= tty_flags::TTY_STARTED;
        tty_invalidate_(tty);

        if tty.ccolour != -1 {
            tty_force_cursor_colour(tty, -1);
        }

        tty.mouse_drag_flag = 0;
        tty.mouse_drag_update = MouseDragUpdate::Off;
        tty.mouse_drag_release = MouseDragRelease::Off;
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_send_requests(tty_ptr: *mut tty) {
    unsafe {
        let tty = &mut *tty_ptr;
        if !tty.flags.intersects(tty_flags::TTY_STARTED) {
            return;
        }

        if tty.term().flags.intersects(term_flags::TERM_VT100LIKE) {
            if !tty.flags.intersects(tty_flags::TTY_HAVEDA) {
                tty_puts_(tty, b"\x1b[c");
            }
            if !tty.flags.intersects(tty_flags::TTY_HAVEDA2) {
                tty_puts_(tty, b"\x1b[>c");
            }
            if !tty.flags.intersects(tty_flags::TTY_HAVEXDA) {
                tty_puts_(tty, b"\x1b[>q");
            }
            if !tty.flags.intersects(tty_flags::TTY_HAVESYNC) {
                tty_puts_(tty, b"\x1b[?2026$p");
            }
            tty_puts_(tty, b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
            tty.flags |= tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG;
        } else {
            tty.flags |= TTY_ALL_REQUEST_FLAGS;
        }
        tty.last_requests = libc::time(null_mut());
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_repeat_requests(tty_ptr: *mut tty, force: bool) {
    unsafe {
        let tty = &mut *tty_ptr;
        let c = tty.client;
        let t = libc::time(null_mut());
        let n = t.wrapping_sub(tty.last_requests) as u32;

        if !tty.flags.intersects(tty_flags::TTY_STARTED) {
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
        tty.last_requests = t;

        if tty.term().flags.intersects(term_flags::TERM_VT100LIKE) {
            tty_puts_(tty, b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
            tty.flags |= tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG;
        }
        tty_start_start_timer(tty);
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_stop_tty(tty_ptr: *mut tty) {
    unsafe {
        let tty = &mut *tty_ptr;
        let c = tty.client;

        if !tty.flags.intersects(tty_flags::TTY_STARTED) {
            return;
        }
        tty.flags &= !tty_flags::TTY_STARTED;

        tty.start_timer.del();
        tty.clipboard_timer.del();

        tty.timer.del();
        tty.flags &= !tty_flags::TTY_BLOCK;

        if let Some(event_in) = &tty.event_in {
            event_in.del();
        }
        if let Some(event_out) = &tty.event_out {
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
        if sys::tcsetattr(fd, libc::TCSANOW, &tty.tio).is_err() {
            return;
        }

        tty_raw(
            fd,
            &(&*tty.term).string_ii(tty_code_code::TTYC_CSR, 0, ws.ws_row as i32 - 1),
        );
        if tty_acs_needed(tty) {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_RMACS));
        }
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_SGR0));
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_RMKX));
        if options_get_number_(global_options(), "clear-on-attach") != 0 {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_CLEAR));
        }
        if tty.cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT {
            if tty.has(tty_code_code::TTYC_SE) {
                tty_raw(fd, tty.term().string(tty_code_code::TTYC_SE));
            } else if tty.has(tty_code_code::TTYC_SS) {
                tty_raw(fd, &(&*tty.term).string_i(tty_code_code::TTYC_SS, 0));
            }
        }
        if tty.ccolour != -1 {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_CR));
        }

        tty_raw(fd, tty.term().string(tty_code_code::TTYC_CNORM));
        if tty.has(tty_code_code::TTYC_KMOUS) {
            tty_raw(fd, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l");
            tty_raw(fd, b"\x1b[?1006l\x1b[?1005l");
        }
        if tty.has(tty_code_code::TTYC_DSBP) {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSBP));
        }

        tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSESC));
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSFCS));
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSEKS));

        if tty_use_margin(tty) {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSMG));
        }
        if options_get_number_(global_options(), "clear-on-attach") != 0 {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_RMCUP));
        } else {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_CLEAR));
        }

        if tty.term().flags.intersects(term_flags::TERM_VT100LIKE) {
            tty_raw(fd, b"\x1b[?2031l");
        }

        setblocking((*c).fd_raw(), 1);
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_close(tty_ptr: *mut tty) {
    unsafe {
        let tty = &mut *tty_ptr;
        tty.key_timer.del();
        tty_stop_tty(tty);

        if tty.flags.intersects(tty_flags::TTY_OPENED) {
            tty.in_ = None;
            tty.event_in = None;
            tty.out = None;
            tty.event_out = None;

            tty_term_free(tty.term);
            tty_keys_free(tty);

            tty.flags &= !tty_flags::TTY_OPENED;
        }
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_free(tty_ptr: *mut tty) {
    unsafe {
        tty_close(tty_ptr);
        let tty = &mut *tty_ptr;

        // Drop the timers: each frees its event.
        tty.key_timer = Timer::new();
        tty.start_timer = Timer::new();
        tty.clipboard_timer = Timer::new();
        tty.timer = Timer::new();
        tty.r = None;
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_update_features(tty_ptr: *mut tty) {
    unsafe {
        let tty = &mut *tty_ptr;
        let c = tty.client;

        if tty_apply_features(c, &mut *tty.term) {
            tty_term_apply_overrides(&mut *tty.term, &tty_option_strings("terminal-overrides"));
        }

        if tty_use_margin(tty) {
            tty_putcode(tty, tty_code_code::TTYC_ENMG);
        }
        if options_get_number_(global_options(), "extended-keys") != 0 {
            tty_putcode(tty, tty_code_code::TTYC_ENEKS);
        }
        if options_get_number_(global_options(), "focus-events") != 0 {
            tty_putcode(tty, tty_code_code::TTYC_ENFCS);
        }
        tty_putcode(tty, tty_code_code::TTYC_ENESC);

        // Features might have changed since the first draw during attach. For
        // example, this happens when DA responses are received.
        server_redraw_client(c);

        tty_invalidate_(tty);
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

#[expect(unsafe_code)]
pub fn tty_putcode(tty: &mut tty, code: tty_code_code) {
    // The capability string is in the terminal, and the output is in the tty: they are two
    // parts of the tty, but the borrow checker sees one.
    let s = std::ptr::from_ref(tty.term().string(code));
    // SAFETY: the string is in the terminal, which `tty_puts_` does not touch (it changes the
    // output, the counters and the events), and which stays in the table while the tty is open.
    tty_puts_(tty, unsafe { &*s });
}

pub fn tty_putcode_i(tty: &mut tty, code: tty_code_code, a: i32) {
    if a < 0 {
        return;
    }
    let s = tty.term().string_i(code, a);
    tty_puts_(tty, &s);
}

pub fn tty_putcode_ii(tty: &mut tty, code: tty_code_code, a: i32, b: i32) {
    if a < 0 || b < 0 {
        return;
    }
    let s = tty.term().string_ii(code, a, b);
    tty_puts_(tty, &s);
}

pub fn tty_putcode_iii(tty: &mut tty, code: tty_code_code, a: i32, b: i32, c: i32) {
    if a < 0 || b < 0 || c < 0 {
        return;
    }
    let s = tty.term().string_iii(code, a, b, c);
    tty_puts_(tty, &s);
}

pub fn tty_putcode_s(tty: &mut tty, code: tty_code_code, a: &[u8]) {
    let s = tty.term().string_s(code, a);
    tty_puts_(tty, &s);
}

pub fn tty_putcode_ss(tty: &mut tty, code: tty_code_code, a: &[u8], b: &[u8]) {
    let s = tty.term().string_ss(code, a, b);
    tty_puts_(tty, &s);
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

pub fn tty_putc(tty: &mut tty, ch: u8) {
    if tty.term().flags.intersects(term_flags::TERM_NOAM)
        && ch >= 0x20
        && ch != 0x7f
        && tty.cy == tty.sy - 1
        && tty.cx + 1 >= tty.sx
    {
        return;
    }

    if tty.cell.attr.intersects(grid_attr::GRID_ATTR_CHARSET) {
        match tty.acs_get(ch) {
            Some(acs) => tty_add(tty, until_nul(&acs)),
            None => tty_add(tty, &[ch]),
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
            if tty.term().flags.intersects(term_flags::TERM_NOAM) {
                let (cy, cx) = (tty.cy as i32, tty.cx as i32);
                tty_putcode_ii(tty, tty_code_code::TTYC_CUP, cy, cx);
            }
        } else {
            tty.cx += 1;
        }
    }
}

/// Add the bytes of a cell to the output and move the cursor over its width.
pub fn tty_putn(tty: &mut tty, mut buf: &[u8], width: u32) {
    if tty.term().flags.intersects(term_flags::TERM_NOAM)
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

#[expect(unsafe_code)]
pub fn tty_set_italics(tty: &mut tty) {
    if tty.has(tty_code_code::TTYC_SITM) {
        // SAFETY: the global options are valid, and the string is used at once.
        let s = unsafe { options_get_string_(global_options(), "default-terminal") };
        // SAFETY: the option gives a C string.
        let screen = unsafe { streq_(s, "screen") || libc::strncmp(s, c!("screen-"), 7) == 0 };
        if !screen {
            tty_putcode(tty, tty_code_code::TTYC_SITM);
            return;
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMSO);
}

/// Set the title of the terminal to the bytes `title`.
pub fn tty_set_title_(tty: &mut tty, title: &[u8]) {
    if !tty.has(tty_code_code::TTYC_TSL) || !tty.has(tty_code_code::TTYC_FSL) {
        return;
    }

    tty_putcode(tty, tty_code_code::TTYC_TSL);
    tty_puts_(tty, title);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}

/// Set the title of the terminal (adapter for the code of the client, which holds the tty and
/// the title as pointers).
///
/// # Safety
/// `tty` points to a tty, and `title` is a C string.
#[expect(unsafe_code)]
pub unsafe fn tty_set_title(tty: *mut tty, title: *const u8) {
    // SAFETY: as the caller says.
    unsafe { tty_set_title_(&mut *tty, CStr::from_ptr(title.cast()).to_bytes()) }
}

/// Set the progress bar of the terminal.
pub fn tty_set_progress_bar_(tty: &mut tty, pb: progress_bar) {
    if tty.has(tty_code_code::TTYC_SPB) {
        tty_putcode_ii(tty, tty_code_code::TTYC_SPB, pb.state as i32, pb.progress);
    }
}

/// Set the progress bar of the terminal (adapter for the code of the client).
///
/// # Safety
/// `tty` points to a tty, and `pb` to a progress bar.
#[expect(unsafe_code)]
pub unsafe fn tty_set_progress_bar(tty: *mut tty, pb: *const progress_bar) {
    // SAFETY: as the caller says.
    unsafe { tty_set_progress_bar_(&mut *tty, *pb) }
}

/// Set the path of the terminal to the bytes `path`.
pub fn tty_set_path_(tty: &mut tty, path: &[u8]) {
    if !tty.has(tty_code_code::TTYC_SWD) || !tty.has(tty_code_code::TTYC_FSL) {
        return;
    }

    tty_putcode(tty, tty_code_code::TTYC_SWD);
    tty_puts_(tty, path);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}

/// Set the path of the terminal (adapter for the code of the client, which holds the tty and the
/// path as pointers).
///
/// # Safety
/// `tty` points to a tty, and `path` is a C string.
#[expect(unsafe_code)]
pub unsafe fn tty_set_path(tty: *mut tty, path: *const u8) {
    // SAFETY: as the caller says.
    unsafe { tty_set_path_(&mut *tty, CStr::from_ptr(path.cast()).to_bytes()) }
}

pub fn tty_force_cursor_colour(tty: &mut tty, mut c: i32) {
    if c != -1 {
        c = tty_map_theme_colour(tty, c);
        c = colour_force_rgb(c);
    }
    if c == tty.ccolour {
        return;
    }
    if c == -1 {
        tty_putcode(tty, tty_code_code::TTYC_CR);
    } else {
        let (r, g, b) = colour_split_rgb(c);
        let s = format!("rgb:{r:02x}/{g:02x}/{b:02x}");
        tty_putcode_s(tty, tty_code_code::TTYC_CS, s.as_bytes());
    }
    tty.ccolour = c;
}

/// Set the cursor colour and style for the screen `s` (none: the cursor of the tty as it is).
/// It gives the mode that the cursor has now.
pub fn tty_update_cursor(tty: &mut tty, mode: mode_flag, s: Option<&screen>) -> mode_flag {
    let mut cstyle: screen_cursor_style;
    let mut ccolour: i32;
    let mut cmode: mode_flag = mode;

    // Set cursor colour if changed.
    if let Some(s) = s {
        ccolour = s.ccolour;
        if s.ccolour == -1 {
            ccolour = s.default_ccolour;
        }
        tty_force_cursor_colour(tty, ccolour);
    }

    // If cursor is off, set as invisible.
    if !cmode.intersects(mode_flag::MODE_CURSOR) {
        if tty.mode.intersects(mode_flag::MODE_CURSOR) {
            tty_putcode(tty, tty_code_code::TTYC_CIVIS);
        }
        return cmode;
    }

    // Check if blinking or very visible flag changed or style changed.
    if let Some(s) = s {
        cstyle = s.cstyle;
        if cstyle == screen_cursor_style::SCREEN_CURSOR_DEFAULT {
            if !cmode.intersects(mode_flag::MODE_CURSOR_BLINKING_SET) {
                if s.default_mode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    cmode |= mode_flag::MODE_CURSOR_BLINKING;
                } else {
                    cmode &= !mode_flag::MODE_CURSOR_BLINKING;
                }
            }
            cstyle = s.default_cstyle;
        }
    } else {
        cstyle = tty.cstyle;
    }

    // If nothing changed, do nothing.
    let changed = cmode ^ tty.mode;
    if !changed.intersects(CURSOR_MODES) && cstyle == tty.cstyle {
        return cmode;
    }

    // Set cursor style. If an explicit style has been set with DECSCUSR,
    // set it if supported, otherwise send cvvis for blinking styles.
    //
    // If no style, has been set (SCREEN_CURSOR_DEFAULT), then send cvvis
    // if either the blinking or very visible flags are set.
    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    match cstyle {
        screen_cursor_style::SCREEN_CURSOR_DEFAULT => {
            if tty.cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT {
                if tty.has(tty_code_code::TTYC_SE) {
                    tty_putcode(tty, tty_code_code::TTYC_SE);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 0);
                }
            }
            if cmode
                .intersects(mode_flag::MODE_CURSOR_BLINKING | mode_flag::MODE_CURSOR_VERY_VISIBLE)
            {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_BLOCK => {
            if tty.has(tty_code_code::TTYC_SS) {
                if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 1);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 2);
                }
            } else if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_UNDERLINE => {
            if tty.has(tty_code_code::TTYC_SS) {
                if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 3);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 4);
                }
            } else if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_BAR => {
            if tty.has(tty_code_code::TTYC_SS) {
                if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 5);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 6);
                }
            } else if cmode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
    }
    tty.cstyle = cstyle;
    cmode
}

/// Set the mode of the terminal (cursor, mouse) for the screen `s`, as `tty_update_mode_` does
/// (adapter for the code of the client, which holds the tty and the screen by pointer).
///
/// # Safety
/// `tty` points to a tty, and `s` to a screen or is null.
#[expect(unsafe_code)]
pub unsafe fn tty_update_mode(tty: *mut tty, mode: mode_flag, s: *mut screen) {
    // SAFETY: as the caller says.
    unsafe { tty_update_mode_(&mut *tty, mode, s.as_ref()) }
}

pub fn tty_update_mode_(tty: &mut tty, mut mode: mode_flag, s: Option<&screen>) {
    if tty.flags.intersects(tty_flags::TTY_NOCURSOR) {
        mode &= !mode_flag::MODE_CURSOR;
    }

    if tty_update_cursor(tty, mode, s).intersects(mode_flag::MODE_CURSOR_BLINKING) {
        mode |= mode_flag::MODE_CURSOR_BLINKING;
    } else {
        mode &= !mode_flag::MODE_CURSOR_BLINKING;
    }

    let changed = mode ^ tty.mode;
    if log_get_level() != 0 && changed.bits() != 0 {
        log_debug!(
            "{}: current mode {}",
            tty.client_name(),
            screen_mode_to_string(tty.mode),
        );
        log_debug!(
            "{}: setting mode {}",
            tty.client_name(),
            screen_mode_to_string(mode),
        );
    }

    if changed.intersects(ALL_MOUSE_MODES) && tty.has(tty_code_code::TTYC_KMOUS) {
        // If the mouse modes have changed, clear then all and apply
        // again. There are differences in how terminals track the
        // various bits.
        tty_puts_(tty, b"\x1b[?1006l\x1b[?1000l\x1b[?1002l\x1b[?1003l");
        if mode.intersects(ALL_MOUSE_MODES) {
            tty_puts_(tty, b"\x1b[?1006h");
        }
        if mode.intersects(mode_flag::MODE_MOUSE_ALL) {
            tty_puts_(tty, b"\x1b[?1000h\x1b[?1002h\x1b[?1003h");
        } else if mode.intersects(mode_flag::MODE_MOUSE_BUTTON) {
            tty_puts_(tty, b"\x1b[?1000h\x1b[?1002h");
        } else if mode.intersects(mode_flag::MODE_MOUSE_STANDARD) {
            tty_puts_(tty, b"\x1b[?1000h");
        }
    }
    tty.mode = mode;
}

pub fn tty_emulate_repeat(tty: &mut tty, code: tty_code_code, code1: tty_code_code, mut n: u32) {
    if tty.has(code) {
        tty_putcode_i(tty, code, n as i32);
    } else {
        while {
            n -= 1;
            n > 0
        } {
            tty_putcode(tty, code1);
        }
    }
}

pub fn tty_repeat_space(tty: &mut tty, mut n: u32) {
    const SIZEOF_S: usize = 500;
    const S: [u8; SIZEOF_S] = [b' '; SIZEOF_S];

    while n > SIZEOF_S as u32 {
        tty_putn(tty, &S, SIZEOF_S as u32);
        n -= SIZEOF_S as u32;
    }
    if n != 0 {
        tty_putn(tty, &S[..n as usize], n);
    }
}

/// What offset should this window be drawn at?
#[expect(unsafe_code)]
pub unsafe fn tty_window_offset(
    tty_ptr: *mut tty,
    ox: *mut u32,
    oy: *mut u32,
    sx: *mut u32,
    sy: *mut u32,
) -> i32 {
    unsafe {
        let tty = &*tty_ptr;
        *ox = tty.oox;
        *oy = tty.ooy;
        *sx = tty.osx;
        *sy = tty.osy;

        tty.oflag
    }
}

/// What offset should this window be drawn at?
#[expect(unsafe_code)]
pub unsafe fn tty_window_offset1(
    tty_ptr: *mut tty,
    ox: *mut u32,
    oy: *mut u32,
    sx: *mut u32,
    sy: *mut u32,
) -> i32 {
    unsafe {
        let tty = &*tty_ptr;
        let c = tty.client;
        let w = (*(*(*c).session).curw).window;
        let wp = (*w).active;
        let cx: u32;
        let cy: u32;

        let lines: u32 = status_line_size(c);
        // The window area: the terminal less the sidebar and the status lines.
        let tsx = tty.sx - sidebar_width(&*c);

        if tsx >= (*w).sx && tty.sy - lines >= (*w).sy {
            *ox = 0;
            *oy = 0;
            *sx = (*w).sx;
            *sy = (*w).sy;

            (*c).pan_window = None;
            return 0;
        }

        *sx = tsx;
        *sy = tty.sy - lines;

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

        let shown = window_pane_screen_ptr(wp);
        if !(*shown).mode.intersects(mode_flag::MODE_CURSOR) {
            *ox = 0;
            *oy = 0;
        } else {
            cx = ((*wp).xoff as u32).wrapping_add((*shown).cx);
            cy = ((*wp).yoff as u32).wrapping_add((*shown).cy);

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
#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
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
pub fn tty_large_region(_tty: &tty, ctx: &tty_ctx) -> bool {
    ctx.orlower - ctx.orupper >= ctx.sy / 2
}

/// Return if BCE is needed but the terminal doesn't have it - it'll need to be emulated.
pub fn tty_fake_bce(tty: &tty, gc: &grid_cell, bg: u32) -> bool {
    if tty.flag(tty_code_code::TTYC_BCE) != 0 {
        false
    } else {
        !COLOUR_DEFAULT(bg as i32) || !COLOUR_DEFAULT(gc.bg)
    }
}

/// Redraw scroll region using data from screen (already updated).
///
/// Used when CSR not supported, or window is a pane that doesn't
/// take up the full width of the terminal.
pub fn tty_redraw_region(c: &mut client, ctx: &tty_ctx) {
    // If region is large, schedule a redraw.
    // In most cases this is likely to be followed by some more scrolling.
    if tty_large_region(&c.tty, ctx) || ctx.flags.intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED) {
        log_debug!(
            "tty_redraw_region: {} large region redraw",
            c.tty.client_name()
        );
        ctx.target.redraw_for(c);
        return;
    }

    log_debug!(
        "tty_redraw_region: {} small region redraw ({}-{})",
        c.tty.client_name(),
        ctx.orupper,
        ctx.orlower
    );
    for i in ctx.orupper..=ctx.orlower {
        tty_draw_pane(&mut c.tty, ctx, i);
    }
}

/// Is this position visible in the pane?
#[expect(clippy::needless_bool)]
pub fn tty_is_visible(_tty: &tty, ctx: &tty_ctx, px: u32, py: u32, nx: u32, ny: u32) -> bool {
    let xoff = ctx.rxoff + px;
    let yoff = ctx.ryoff + py;

    if !ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER) {
        true
    } else if xoff + nx <= ctx.wox
        || xoff >= ctx.wox + ctx.wsx
        || yoff + ny <= ctx.woy
        || yoff >= ctx.woy + ctx.wsy
    {
        false
    } else {
        true
    }
}

/// Clamp line position to visible part of pane.
pub fn tty_clamp_line(
    tty: &tty,
    ctx: &tty_ctx,
    px: u32,
    py: u32,
    nx: u32,
    i: &mut u32,
    x: &mut u32,
    rx: &mut u32,
    ry: &mut u32,
) -> bool {
    // The offset is signed (as C 3.7 does): a floating pane can be partly outside the window.
    let xoff = ctx.rxoff.wrapping_add(px) as i32;
    let xend = (xoff as u32).wrapping_add(nx);

    if !tty_is_visible(tty, ctx, px, py, nx, 1) {
        return false;
    }
    *ry = ctx.yoff + py - ctx.woy;
    // The columns of the sidebar: xoff is a column of the terminal, rxoff one of the window.
    let left = ctx.xoff.wrapping_sub(ctx.rxoff);

    if xoff >= ctx.wox as i32 && xend <= ctx.wox + ctx.wsx {
        // All visible.
        *i = 0;
        *x = ctx.xoff + px - ctx.wox;
        *rx = nx;
    } else if xoff < ctx.wox as i32 && xend > ctx.wox + ctx.wsx {
        // Both left and right not visible.
        *i = ctx.wox;
        *x = left;
        *rx = ctx.wsx;
    } else if xoff < ctx.wox as i32 {
        // Left not visible.
        *i = ctx.wox - (ctx.rxoff + px);
        *x = left;
        *rx = nx - *i;
    } else {
        // Right not visible.
        *i = 0;
        *x = (ctx.xoff + px) - ctx.wox;
        *rx = ctx.wsx - (*x - left);
    }
    if *rx > nx {
        panic!("tty_clamp_line: x too big, {} > {}", *rx, nx);
    }

    true
}

/// Clear a line.
pub fn tty_clear_line(tty: &mut tty, defaults: &grid_cell, py: u32, px: u32, nx: u32, bg: u32) {
    // log_debug("%s: %s, %u at %u,%u", __func__, (*c).name, nx, px, py);

    // Nothing to clear.
    if nx == 0 {
        return;
    }

    // If genuine BCE is available, can try escape sequences.
    if !tty.client_overlay_clip() && !tty_fake_bce(tty, defaults, bg) {
        // Off the end of the line, use EL if available.
        if px + nx >= tty.sx && tty.has(tty_code_code::TTYC_EL) {
            tty_cursor_(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }

        // At the start of the line. Use EL1.
        if px == 0 && tty.has(tty_code_code::TTYC_EL1) {
            tty_cursor_(tty, px + nx - 1, py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }

        // Section of line. Use ECH if possible.
        if tty.has(tty_code_code::TTYC_ECH) {
            tty_cursor_(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as i32);
            return;
        }
    }

    // Couldn't use an escape sequence, use spaces. Clear only the visible
    // bit if there is an overlay.
    let n = tty_check_overlay_range(tty, px, py, nx);
    for i in 0..n {
        let rr = tty.ranges()[i];
        if rr.nx != 0 {
            tty_cursor_(tty, rr.px, py);
            tty_repeat_space(tty, rr.nx);
        }
    }
}

/// Clear a line, adjusting to visible part of pane.
pub fn tty_clear_pane_line(tty: &mut tty, ctx: &tty_ctx, py: u32, px: u32, nx: u32, bg: u32) {
    let mut i = 0;
    let mut x = 0;
    let mut rx = 0;
    let mut ry = 0;

    log_debug!(
        "tty_clear_pane_line: {}, {} at {},{}",
        tty.client_name(),
        nx,
        px,
        py
    );

    if tty_clamp_line(tty, ctx, px, py, nx, &mut i, &mut x, &mut rx, &mut ry) {
        tty_clear_line(tty, &ctx.defaults, ry, x, rx, bg);
    }
}

/// Clamp area position to visible part of pane.
pub fn tty_clamp_area(
    tty: &tty,
    ctx: &tty_ctx,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
    i: &mut u32,
    j: &mut u32,
    x: &mut u32,
    y: &mut u32,
    rx: &mut u32,
    ry: &mut u32,
) -> bool {
    let xoff = ctx.rxoff + px;
    let yoff = ctx.ryoff + py;

    if !tty_is_visible(tty, ctx, px, py, nx, ny) {
        return false;
    }

    // The columns of the sidebar: xoff is a column of the terminal, rxoff one of the window.
    let left = ctx.xoff.wrapping_sub(ctx.rxoff);

    if xoff >= ctx.wox && xoff + nx <= ctx.wox + ctx.wsx {
        // All visible.
        *i = 0;
        *x = ctx.xoff + px - ctx.wox;
        *rx = nx;
    } else if xoff < ctx.wox && xoff + nx > ctx.wox + ctx.wsx {
        // Both left and right not visible.
        *i = ctx.wox;
        *x = left;
        *rx = ctx.wsx;
    } else if xoff < ctx.wox {
        // Left not visible.
        *i = ctx.wox - (ctx.rxoff + px);
        *x = left;
        *rx = nx - *i;
    } else {
        // Right not visible.
        *i = 0;
        *x = (ctx.xoff + px) - ctx.wox;
        *rx = ctx.wsx - (*x - left);
    }
    if *rx > nx {
        panic!("tty_clamp_area: x too big, {} > {}", *rx, nx);
    }

    // yoff is in window coordinates; ctx->yoff - ctx->ryoff is the number of status lines above
    // the window on the terminal.
    if yoff >= ctx.woy && yoff + ny <= ctx.woy + ctx.wsy {
        // All visible.
        *j = 0;
        *y = ctx.yoff + py - ctx.woy;
        *ry = ny;
    } else if yoff < ctx.woy && yoff + ny > ctx.woy + ctx.wsy {
        // Both top and bottom not visible.
        *j = ctx.woy.wrapping_sub(yoff);
        *y = ctx.yoff.wrapping_sub(ctx.ryoff);
        *ry = ctx.wsy;
    } else if yoff < ctx.woy {
        // Top not visible.
        *j = ctx.woy.wrapping_sub(yoff);
        *y = ctx.yoff.wrapping_sub(ctx.ryoff);
        *ry = ny.wrapping_sub(*j);
    } else {
        // Bottom not visible.
        *j = 0;
        *y = (ctx.yoff + py) - ctx.woy;
        *ry = (ctx.woy + ctx.wsy).wrapping_sub(yoff);
    }
    if *ry > ny {
        panic!("tty_clamp_area: y too big, {} > {}", *ry, ny);
    }

    true
}

/// Clear an area, adjusting to visible part of pane.
pub fn tty_clear_area(tty: &mut tty, ctx: &tty_ctx, py: u32, ny: u32, px: u32, nx: u32, bg: u32) {
    use std::io::Write;

    let defaults = &ctx.defaults;
    const SIZEOF_TMP: usize = 64;
    let mut tmp: [u8; SIZEOF_TMP] = [0; SIZEOF_TMP];

    // log_debug("%s: %s, %u,%u at %u,%u", __func__, (*c).name, nx, ny, px, py);

    // Nothing to clear.
    if nx == 0 || ny == 0 {
        return;
    }

    // If genuine BCE is available, can try escape sequences.
    if !tty.client_overlay_clip() && !tty_fake_bce(tty, defaults, bg) {
        // Use ED if clearing off the bottom of the terminal.
        if px == 0 && px + nx >= tty.sx && py + ny >= tty.sy && tty.has(tty_code_code::TTYC_ED) {
            tty_cursor_(tty, 0, py);
            tty_putcode(tty, tty_code_code::TTYC_ED);
            return;
        }

        // On VT420 compatible terminals we can use DECFRA if the
        // background colour isn't default (because it doesn't work
        // after SGR 0).
        if tty.term().flags.intersects(term_flags::TERM_DECFRA) && !COLOUR_DEFAULT(bg as i32) {
            let mut rest = &mut tmp[..];
            _ = write!(
                rest,
                "\x1b[32;{};{};{};{}$x",
                py + 1,
                px + 1,
                py + ny,
                px + nx,
            );
            let len = SIZEOF_TMP - rest.len();
            tty_puts_(tty, &tmp[..len]);
            return;
        }

        // Full lines can be scrolled away to clear them.
        if px == 0
            && px + nx >= tty.sx
            && ny > 2
            && tty.has(tty_code_code::TTYC_CSR)
            && tty.has(tty_code_code::TTYC_INDN)
        {
            tty_region(tty, py, py + ny - 1);
            tty_margin_off_(tty);
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as i32);
            return;
        }

        // If margins are supported, can just scroll the area off to
        // clear it.
        if nx > 2
            && ny > 2
            && tty.has(tty_code_code::TTYC_CSR)
            && tty_use_margin(tty)
            && tty.has(tty_code_code::TTYC_INDN)
        {
            tty_region(tty, py, py + ny - 1);
            tty_margin(tty, px, px + nx - 1);
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as i32);
            return;
        }
    }

    // Couldn't use an escape sequence, loop over the lines.
    for yy in py..(py + ny) {
        tty_clear_line(tty, defaults, yy, px, nx, bg);
    }
}

/// Clear an area in a pane.
pub fn tty_clear_pane_area(
    tty: &mut tty,
    ctx: &tty_ctx,
    py: u32,
    ny: u32,
    px: u32,
    nx: u32,
    bg: u32,
) {
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut rx: u32 = 0;
    let mut ry: u32 = 0;

    if tty_clamp_area(
        tty, ctx, px, py, nx, ny, &mut i, &mut j, &mut x, &mut y, &mut rx, &mut ry,
    ) {
        tty_clear_area(tty, ctx, y, ry, x, rx, bg);
    }
}

pub fn tty_draw_pane(tty: &mut tty, ctx: &tty_ctx, py: u32) {
    let s = ctx.screen();
    let nx = ctx.sx;
    let mut i: u32 = 0;
    let mut x: u32 = 0;
    let mut rx: u32 = 0;
    let mut ry: u32 = 0;

    // log_debug("%s: %s %u", __func__, (*tty.client).name, py);

    if !ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER) {
        tty_draw_line_visible(
            tty,
            s,
            0,
            py,
            nx,
            ctx.xoff,
            ctx.yoff + py,
            Some(&ctx.style_ctx),
        );
        return;
    }
    if tty_clamp_line(tty, ctx, 0, py, nx, &mut i, &mut x, &mut rx, &mut ry) {
        tty_draw_line_visible(tty, s, i, py, rx, x, ry, Some(&ctx.style_ctx));
    }
}

/// The cell to draw for a cell on this terminal: `gc` itself if the terminal can show it, else the
/// cell with a character of the alternate character set or underscores, made in `new`. The result
/// points to `gc` or to `new`.
pub fn tty_check_codeset<'a>(
    tty: &tty,
    gc: &'a grid_cell,
    new: &'a mut grid_cell,
) -> &'a grid_cell {
    // Characters less than 0x7f are always fine, no matter what.
    if gc.data.size == 1 && gc.data.data[0] < 0x7f {
        return gc;
    }
    if gc.flags.intersects(grid_flag::TAB) {
        return gc;
    }

    // UTF-8 terminal and a UTF-8 character - fine.
    if tty.client_utf8() {
        return gc;
    }
    *new = *gc;

    // See if this can be mapped to an ACS character.
    let c = tty_acs_reverse_get(&gc.data.data, gc.data.size as usize);
    if c != -1 {
        utf8_set(&mut new.data, c as u8);
        new.attr |= grid_attr::GRID_ATTR_CHARSET;
        return new;
    }

    // Replace by the right number of underscores.
    new.data.size = gc.data.width;
    if new.data.size > UTF8_SIZE as u8 {
        new.data.size = UTF8_SIZE as u8;
    }
    new.data.data[..new.data.size as usize].fill(b'_');
    new
}

/// Check if a single character is covered by the overlay.
pub fn tty_check_overlay(tty: &mut tty, px: u32, py: u32) -> bool {
    // With a single character, if there is anything visible (that is, the range is not
    // empty), it must be that character.
    tty_check_overlay_range(tty, px, py, 1);
    tty.r
        .as_deref()
        .is_some_and(|r| !server_client_ranges_is_empty(r))
}

/// Make the parts of the input range which are visible (the ranges of the tty, `tty.ranges()`),
/// and give their number.
pub fn tty_check_overlay_range(tty: &mut tty, px: u32, py: u32, nx: u32) -> usize {
    let overlay = tty.client_overlay();
    let r = &mut **tty.r.get_or_insert_default();
    if let Some((ops, id)) = overlay {
        (ops.check)(id, px, py, nx, r);
    } else {
        r.ranges.clear();
        r.ranges.push(visible_range { px, nx });
    }
    r.ranges.len()
}

/// Update context for client (the image commands of a pane).
#[cfg(feature = "sixel")]
#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
pub unsafe fn tty_draw_images(c: *mut client, wp: *mut window_pane) {
    unsafe {
        use crate::server_state::with_images;

        let s = window_pane_screen_ptr(wp);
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

pub fn tty_sync_start(tty: &mut tty) {
    if tty.flags.intersects(tty_flags::TTY_BLOCK) {
        return;
    }
    if tty.flags.intersects(tty_flags::TTY_SYNCING) {
        return;
    }
    tty.flags |= tty_flags::TTY_SYNCING;

    if tty.has(tty_code_code::TTYC_SYNC) {
        // log_debug("%s sync start", (*tty.client).name);
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 1);
    }
}

pub fn tty_sync_end_(tty: &mut tty) {
    if tty.flags.intersects(tty_flags::TTY_BLOCK) {
        return;
    }
    if !tty.flags.intersects(tty_flags::TTY_SYNCING) {
        return;
    }
    tty.flags &= !tty_flags::TTY_SYNCING;

    if tty.has(tty_code_code::TTYC_SYNC) {
        // log_debug("%s sync end", (*tty.client).name);
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 2);
    }
}

/// End the synchronised update (adapter for the code of the client, which holds the tty by
/// pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_sync_end(tty: *mut tty) {
    // SAFETY: as the caller says.
    unsafe { tty_sync_end_(&mut *tty) }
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
    #[expect(unsafe_code)]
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

    /// Mark the object for a full redraw, for a command that draws to the client `c` (the command
    /// of a tty has its client borrowed, so the popup of `c` is marked through it).
    #[expect(unsafe_code)]
    pub fn redraw_for(self, c: &mut client) {
        match self {
            TtyTarget::Popup(id) => popup_redraw_in(id, c),
            // SAFETY: as the command that called this (the object is not freed while the command
            // runs).
            target => unsafe { target.redraw() },
        }
    }

    /// Fit the context to the client: 1 if the client shows the object (the context is set for
    /// it), 0 if it does not, -1 to stop the walk over the clients.
    #[expect(unsafe_code)]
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

#[expect(unsafe_code)]
pub unsafe fn tty_write(cmdfn: unsafe fn(&mut client, &tty_ctx), ctx: *mut tty_ctx) {
    unsafe {
        let target = (*ctx).target;
        if matches!(target, TtyTarget::None) {
            return;
        }

        // One borrow for the whole walk, not one per step: this runs for each drawn cell. Drawing
        // adds, closes and removes no client, as the plain TAILQ_FOREACH of C assumes.
        for_each_client(|c| {
            let c = c.as_ptr();
            // The walk gives a client of the table, which nothing frees during it, and `ctx` is
            // valid for writes (the caller says so). The reference of the first block ends before
            // the command gets its own.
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
                cmdfn(&mut *c, &*ctx);
            }
            ControlFlow::Continue(())
        });
    }
}

/// Only write to the incoming tty instead of every client.
#[cfg(feature = "sixel")]
#[expect(unsafe_code)]
pub unsafe fn tty_write_one(
    cmdfn: unsafe fn(&mut client, &tty_ctx),
    c: *mut client,
    ctx: *mut tty_ctx,
) {
    unsafe {
        // The reference to the client ends before the command runs.
        let state = (*ctx).target.set_client(&mut *ctx, &mut *c);
        if state == 1 {
            cmdfn(&mut *c, &*ctx);
        }
    }
}

pub fn tty_cmd_insertcharacter(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.defaults, ctx.bg)
        || (!tty.has(tty_code_code::TTYC_ICH) && !tty.has(tty_code_code::TTYC_ICH1))
        || c.overlay_clip
    {
        tty_draw_pane(tty, ctx, ctx.ocy);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_cursor_pane(tty, ctx, ctx.ocx, ctx.ocy);

    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_ICH,
        tty_code_code::TTYC_ICH1,
        ctx.data.n(),
    );
}

pub fn tty_cmd_deletecharacter(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.defaults, ctx.bg)
        || (!tty.has(tty_code_code::TTYC_DCH) && !tty.has(tty_code_code::TTYC_DCH1))
        || c.overlay_clip
    {
        tty_draw_pane(tty, ctx, ctx.ocy);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_cursor_pane(tty, ctx, ctx.ocx, ctx.ocy);

    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_DCH,
        tty_code_code::TTYC_DCH1,
        ctx.data.n(),
    );
}

pub fn tty_cmd_clearcharacter(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_clear_pane_line(tty, ctx, ctx.ocy, ctx.ocx, ctx.data.n(), ctx.bg);
}

pub fn tty_cmd_insertline(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.defaults, ctx.bg)
        || !tty.has(tty_code_code::TTYC_CSR)
        || !tty.has(tty_code_code::TTYC_IL1)
        || ctx.sx == 1
        || ctx.sy == 1
        || c.overlay_clip
    {
        tty_redraw_region(c, ctx);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_off_(tty);
    tty_cursor_pane(tty, ctx, ctx.ocx, ctx.ocy);

    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_IL,
        tty_code_code::TTYC_IL1,
        ctx.data.n(),
    );
    tty.cx = u32::MAX;
    tty.cy = u32::MAX;
}

pub fn tty_cmd_deleteline(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.defaults, ctx.bg)
        || !tty.has(tty_code_code::TTYC_CSR)
        || !tty.has(tty_code_code::TTYC_DL1)
        || ctx.sx == 1
        || ctx.sy == 1
        || c.overlay_clip
    {
        tty_redraw_region(c, ctx);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_off_(tty);
    tty_cursor_pane(tty, ctx, ctx.ocx, ctx.ocy);

    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_DL,
        tty_code_code::TTYC_DL1,
        ctx.data.n(),
    );
    tty.cx = u32::MAX;
    tty.cy = u32::MAX;
}

pub fn tty_cmd_reverseindex(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.ocy != ctx.orupper {
        return;
    }

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
        || tty_fake_bce(tty, &ctx.defaults, 8)
        || !tty.has(tty_code_code::TTYC_CSR)
        || (!tty.has(tty_code_code::TTYC_RI) && !tty.has(tty_code_code::TTYC_RIN))
        || ctx.sx == 1
        || ctx.sy == 1
        || c.overlay_clip
    {
        tty_redraw_region(c, ctx);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_pane(tty, ctx);
    tty_cursor_pane(tty, ctx, ctx.ocx, ctx.orupper);

    if tty.has(tty_code_code::TTYC_RI) {
        tty_putcode(tty, tty_code_code::TTYC_RI);
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_RIN, 1);
    }
}

pub fn tty_cmd_scrollup(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
        || tty_fake_bce(tty, &ctx.defaults, 8)
        || !tty.has(tty_code_code::TTYC_CSR)
        || ctx.sx == 1
        || ctx.sy == 1
        || c.overlay_clip
    {
        tty_redraw_region(c, ctx);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_pane(tty, ctx);

    if ctx.data.n() == 1 || !tty.has(tty_code_code::TTYC_INDN) {
        if !tty_use_margin(tty) {
            tty_cursor_(tty, 0, tty.rlower);
        } else {
            tty_cursor_(tty, tty.rright, tty.rlower);
        }
        for _ in 0..ctx.data.n() {
            tty_putc(tty, b'\n');
        }
    } else {
        if tty.cy == u32::MAX {
            tty_cursor_(tty, 0, 0);
        } else {
            tty_cursor_(tty, 0, tty.cy);
        }
        tty_putcode_i(tty, tty_code_code::TTYC_INDN, ctx.data.n() as i32);
    }
}

pub fn tty_cmd_scrolldown(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
        || tty_fake_bce(tty, &ctx.defaults, 8)
        || !tty.has(tty_code_code::TTYC_CSR)
        || (!tty.has(tty_code_code::TTYC_RI) && !tty.has(tty_code_code::TTYC_RIN))
        || ctx.sx == 1
        || ctx.sy == 1
        || c.overlay_clip
    {
        tty_redraw_region(c, ctx);
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_pane(tty, ctx);
    tty_cursor_pane(tty, ctx, ctx.ocx, ctx.orupper);

    if tty.has(tty_code_code::TTYC_RIN) {
        tty_putcode_i(tty, tty_code_code::TTYC_RIN, ctx.data.n() as i32);
    } else {
        for _ in 0..ctx.data.n() {
            tty_putcode(tty, tty_code_code::TTYC_RI);
        }
    }
}

pub fn tty_cmd_clearendofscreen(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off_(tty);

    let mut px = 0;
    let mut nx = ctx.sx;
    let mut py = ctx.ocy + 1;
    let ny = ctx.sy - ctx.ocy - 1;

    tty_clear_pane_area(tty, ctx, py, ny, px, nx, ctx.bg);

    px = ctx.ocx;
    nx = ctx.sx - ctx.ocx;
    py = ctx.ocy;

    tty_clear_pane_line(tty, ctx, py, px, nx, ctx.bg);
}

pub fn tty_cmd_clearstartofscreen(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off_(tty);

    let mut px = 0;
    let mut nx = ctx.sx;
    let mut py = 0;
    let ny = ctx.ocy;

    tty_clear_pane_area(tty, ctx, py, ny, px, nx, ctx.bg);

    px = 0;
    nx = ctx.ocx + 1;
    py = ctx.ocy;

    tty_clear_pane_line(tty, ctx, py, px, nx, ctx.bg);
}

pub fn tty_cmd_clearscreen(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off_(tty);

    let px = 0;
    let nx = ctx.sx;
    let py = 0;
    let ny = ctx.sy;

    tty_clear_pane_area(tty, ctx, py, ny, px, nx, ctx.bg);
}

pub fn tty_cmd_alignmenttest(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER) || c.overlay_clip {
        ctx.target.redraw_for(c);
        return;
    }

    tty_attributes(tty, &GRID_DEFAULT_CELL, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off_(tty);

    for j in 0..ctx.sy {
        tty_cursor_pane(tty, ctx, 0, j);
        for _ in 0..ctx.sx {
            tty_putc(tty, b'E');
        }
    }
}

pub fn tty_cmd_cell(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    let gcp = ctx.cell();
    let s = ctx.screen();
    let mut vis: u32 = 0;

    // u_int sums as in C: they wrap for a cell outside the view, which returns below.
    let px = ctx.xoff.wrapping_add(ctx.ocx).wrapping_sub(ctx.wox);
    let py = ctx.yoff.wrapping_add(ctx.ocy).wrapping_sub(ctx.woy);
    if !tty_is_visible(tty, ctx, ctx.ocx, ctx.ocy, 1, 1)
        || (gcp.data.width == 1 && !tty_check_overlay(tty, px, py))
    {
        return;
    }

    // Handle partially obstructed wide characters.
    if gcp.data.width > 1 {
        tty_check_overlay_range(tty, px, py, gcp.data.width as u32);
        for rr in tty.ranges() {
            vis += rr.nx;
        }
        if vis < gcp.data.width as u32 {
            tty_draw_line_visible(
                tty,
                s,
                s.cx,
                s.cy,
                gcp.data.width as u32,
                px,
                py,
                Some(&ctx.style_ctx),
            );
            return;
        }
    }

    if ctx.xoff + ctx.ocx - ctx.wox > tty.sx - 1
        && ctx.ocy == ctx.orlower
        && tty_full_width(tty, ctx)
    {
        tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    }

    tty_margin_off_(tty);
    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_CELL_INVALIDATE) {
        tty_invalidate_(tty);
    }
    tty_cursor_pane_unless_wrap(tty, ctx, ctx.ocx, ctx.ocy);

    tty_cell(tty, gcp, Some(&ctx.style_ctx));

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_CELL_INVALIDATE) {
        tty_invalidate_(tty);
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_cmd_cells(c: &mut client, ctx: &tty_ctx) {
    unsafe {
        let tty = &mut c.tty;
        let tty_ctx_data::Data { data: cp, size } = ctx.data else {
            return;
        };
        // The cells of one line: the size is the number of cells.
        let n = size as u32;

        if !tty_is_visible(tty, ctx, ctx.ocx, ctx.ocy, n, 1) {
            return;
        }

        if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
            && (ctx.rxoff + ctx.ocx < ctx.wox || ctx.rxoff + ctx.ocx + n > ctx.wox + ctx.wsx)
        {
            if !ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WRAPPED)
                || !tty_full_width(tty, ctx)
                || (tty.term().flags.intersects(term_flags::TERM_NOAM))
                || ctx.xoff + ctx.ocx != 0
                || ctx.yoff + ctx.ocy != tty.cy + 1
                || tty.cx < tty.sx
                || tty.cy == tty.rlower
            {
                tty_draw_pane(tty, ctx, ctx.ocy);
            } else {
                ctx.target.redraw_for(c);
            }
            return;
        }

        tty_margin_off_(tty);
        tty_cursor_pane_unless_wrap(tty, ctx, ctx.ocx, ctx.ocy);
        tty_attributes(tty, ctx.cell(), Some(&ctx.style_ctx));

        // Get tty position from pane position for overlay check.
        let px = ctx.xoff + ctx.ocx - ctx.wox;
        let py = ctx.yoff + ctx.ocy - ctx.woy;

        let ranges = tty_check_overlay_range(tty, px, py, n);
        for i in 0..ranges {
            let rr = tty.ranges()[i];
            if rr.nx != 0 {
                // Convert back to pane position for printing.
                let cx = rr.px - ctx.xoff + ctx.wox;
                tty_cursor_pane_unless_wrap(tty, ctx, cx, ctx.ocy);
                tty_putn(
                    tty,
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
pub fn tty_cmd_redrawline(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    let (mut i, mut x, mut rx, mut ry) = (0, 0, 0, 0);

    if tty_clamp_line(
        tty,
        ctx,
        ctx.ocx,
        ctx.ocy,
        ctx.data.n(),
        &mut i,
        &mut x,
        &mut rx,
        &mut ry,
    ) {
        tty_draw_line_visible(
            tty,
            ctx.screen(),
            ctx.ocx + i,
            ctx.ocy,
            rx,
            x,
            ry,
            Some(&ctx.style_ctx),
        );
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_cmd_setselection(c: &mut client, ctx: &tty_ctx) {
    if let tty_ctx_data::Sel { clip, data, size } = ctx.data {
        // SAFETY: the context of a selection command gives a C string for the clipboards (or
        // null) and `size` bytes of data (or null), which live while the command runs.
        unsafe {
            let clip = (!clip.is_null()).then(|| CStr::from_ptr(clip.cast()).to_bytes());
            let data = if data.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(data, size)
            };
            tty_set_selection_(&mut c.tty, clip, data);
        }
    }
}

/// Send the clipboard `data` to the terminal for the clipboards `flags` (none: nothing is sent,
/// but the output is marked as not to block).
pub fn tty_set_selection_(tty: &mut tty, flags: Option<&[u8]>, data: &[u8]) {
    if !tty.flags.intersects(tty_flags::TTY_STARTED) {
        return;
    }
    if !tty.has(tty_code_code::TTYC_MS) {
        return;
    }

    let encoded = b64_ntop(data);

    tty.flags |= tty_flags::TTY_NOBLOCK;
    if let Some(flags) = flags {
        tty_putcode_ss(
            tty,
            tty_code_code::TTYC_MS,
            flags,
            until_nul(encoded.as_ref()),
        );
    }
}

/// Send clipboard data to the terminal (adapter for the code that holds the tty and the data as
/// pointers).
///
/// # Safety
/// `tty` points to a tty, `flags` is null or a C string, and `buf` is null or has `len` bytes.
#[expect(unsafe_code)]
pub unsafe fn tty_set_selection(tty: *mut tty, flags: *const u8, buf: *const u8, len: usize) {
    // SAFETY: as the caller says.
    unsafe {
        let flags = (!flags.is_null()).then(|| CStr::from_ptr(flags.cast()).to_bytes());
        let data = if buf.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(buf, len)
        };
        tty_set_selection_(&mut *tty, flags, data);
    }
}

#[expect(unsafe_code)]
pub unsafe fn tty_cmd_rawstring(c: &mut client, ctx: &tty_ctx) {
    unsafe {
        let tty = &mut c.tty;
        let tty_ctx_data::Data { data, size } = ctx.data else {
            return;
        };
        tty.flags |= tty_flags::TTY_NOBLOCK;
        tty_add(
            tty,
            if size == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(data, size)
            },
        );
        tty_invalidate_(tty);
    }
}

#[cfg(feature = "sixel")]
pub fn tty_cmd_sixelimage(c: &mut client, ctx: &tty_ctx) {
    use crate::image_sixel::{sixel_print, sixel_scale, sixel_size_in_cells};
    use crate::server_state::with_images;

    let tty = &mut c.tty;
    let tty_ctx_data::Image(id) = ctx.data else {
        return;
    };
    let cx = ctx.ocx;
    let cy = ctx.ocy;

    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut rx: u32 = 0;
    let mut ry: u32 = 0;
    let mut fallback = 0;

    if !tty.term().flags.intersects(term_flags::TERM_SIXEL) && !tty.has(tty_code_code::TTYC_SXL) {
        fallback = 1;
    }
    if tty.xpixel == 0 || tty.ypixel == 0 {
        fallback = 1;
    }

    // The store has the image (it is not freed while the command runs).
    let Some((sx, sy)) = with_images(|st| st.get(id).map(|im| sixel_size_in_cells(&im.data)))
    else {
        return;
    };
    log_debug!("tty_cmd_sixelimage: image is {sx}x{sy}");
    if !tty_clamp_area(
        tty, ctx, cx, cy, sx, sy, &mut i, &mut j, &mut x, &mut y, &mut rx, &mut ry,
    ) {
        return;
    }
    log_debug!("tty_cmd_sixelimage: clamping to {i},{j}-{rx},{ry} fallback={fallback}");

    // Scale and print inside the store; the terminal gets the bytes outside it. No bytes (an
    // image that cannot be scaled or that has no colour) means no write.
    let (xpixel, ypixel) = (tty.xpixel, tty.ypixel);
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
        tty_region_off_(tty);
        tty_margin_off_(tty);
        tty_cursor_(tty, x, y);

        tty.flags |= tty_flags::TTY_NOBLOCK;
        tty_add(tty, &data);
        tty_invalidate_(tty);
    }
}

pub fn tty_cmd_syncstart(c: &mut client, ctx: &tty_ctx) {
    let tty = &mut c.tty;
    let flags = ctx.flags;

    if flags.contains(tty_ctx_flags::TTY_CTX_OVERLAY_SYNC | tty_ctx_flags::TTY_CTX_SYNC) {
        // This is an overlay and a command that moves the cursor so start synchronized
        // updates.
        tty_sync_start(tty);
    } else if !flags.intersects(tty_ctx_flags::TTY_CTX_OVERLAY_SYNC) {
        // This is a pane. If there is an overlay, always start; otherwise, only if requested.
        if flags.intersects(tty_ctx_flags::TTY_CTX_SYNC) || c.overlay.is_some() {
            tty_sync_start(tty);
        }
    }
}

pub fn tty_cell(tty: &mut tty, gc: &grid_cell, style_ctx: Option<&tty_style_ctx>) {
    // Skip last character if terminal is stupid.
    if (tty.term().flags.intersects(term_flags::TERM_NOAM))
        && tty.cy == tty.sy - 1
        && tty.cx == tty.sx - 1
    {
        return;
    }

    // If this is a padding character, do nothing.
    if gc.flags.intersects(grid_flag::PADDING) {
        return;
    }

    // Check if character is covered by overlay or floating pane.
    if !tty_check_overlay(tty, tty.cx, tty.cy) {
        return;
    }

    // Check the output codeset and apply attributes.
    let mut codeset = GRID_DEFAULT_CELL;
    let gcp = tty_check_codeset(tty, gc, &mut codeset);
    tty_attributes(tty, gcp, style_ctx);

    // If it is a single character, write with putc to handle ACS.
    if gcp.data.size == 1 {
        if gcp.data.data[0] < 0x20 || gcp.data.data[0] == 0x7f {
            return;
        }
        tty_putc(tty, gcp.data.data[0]);
        return;
    }

    // Write the data.
    tty_putn(
        tty,
        &gcp.data.data[..gcp.data.size as usize],
        gcp.data.width as u32,
    );
}

pub fn tty_reset_(tty: &mut tty) {
    if !grid_cells_equal(&tty.cell, &GRID_DEFAULT_CELL) {
        if tty.cell.link != 0 {
            tty_putcode_ss(tty, tty_code_code::TTYC_HLS, b"", b"");
        }
        if tty.cell.attr.intersects(grid_attr::GRID_ATTR_CHARSET) && tty.acs_needed() {
            tty_putcode(tty, tty_code_code::TTYC_RMACS);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);
        tty.cell = GRID_DEFAULT_CELL;
    }
    tty.last_cell = GRID_DEFAULT_CELL;
}

/// Reset the attributes of the terminal (adapter for the code of the client, which holds the tty
/// by pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_reset(tty: *mut tty) {
    // SAFETY: as the caller says.
    unsafe { tty_reset_(&mut *tty) }
}

pub fn tty_invalidate_(tty: &mut tty) {
    tty.cell = GRID_DEFAULT_CELL;
    tty.last_cell = GRID_DEFAULT_CELL;

    tty.cx = u32::MAX;
    tty.cy = u32::MAX;
    tty.rupper = u32::MAX;
    tty.rlower = u32::MAX;
    tty.rright = u32::MAX;
    tty.rleft = u32::MAX;

    if tty.flags.intersects(tty_flags::TTY_STARTED) {
        if tty_use_margin(tty) {
            tty_putcode(tty, tty_code_code::TTYC_ENMG);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);

        tty.mode = mode_flag::all();
        tty_update_mode_(tty, mode_flag::MODE_CURSOR, None);

        tty_cursor_(tty, 0, 0);
        tty_region_off_(tty);
        tty_margin_off_(tty);
    } else {
        tty.mode = mode_flag::MODE_CURSOR;
    }
}

/// Forget what the terminal shows (adapter for the code of the client, which holds the tty by
/// pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_invalidate(tty: *mut tty) {
    // SAFETY: as the caller says.
    unsafe { tty_invalidate_(&mut *tty) }
}

/// Turn off margin.
pub fn tty_region_off_(tty: &mut tty) {
    tty_region(tty, 0, tty.sy - 1);
}

/// Turn off the region (adapter for the code of the client, which holds the tty by pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_region_off(tty: *mut tty) {
    // SAFETY: as the caller says.
    unsafe { tty_region_off_(&mut *tty) }
}

/// Set region inside pane.
pub fn tty_region_pane(tty: &mut tty, ctx: &tty_ctx, rupper: u32, rlower: u32) {
    tty_region(
        tty,
        ctx.yoff + rupper - ctx.woy,
        ctx.yoff + rlower - ctx.woy,
    );
}

/// Set region at absolute position.
pub fn tty_region(tty: &mut tty, rupper: u32, rlower: u32) {
    if tty.rlower == rlower && tty.rupper == rupper {
        return;
    }
    if !tty.has(tty_code_code::TTYC_CSR) {
        return;
    }

    tty.rupper = rupper;
    tty.rlower = rlower;

    // Some terminals (such as PuTTY) do not correctly reset the cursor to
    // 0,0 if it is beyond the last column (they do not reset their wrap
    // flag so further output causes a line feed). As a workaround, do an
    // explicit move to 0 first.
    if tty.cx >= tty.sx {
        if tty.cy == u32::MAX {
            tty_cursor_(tty, 0, 0);
        } else {
            tty_cursor_(tty, 0, tty.cy);
        }
    }

    tty_putcode_ii(
        tty,
        tty_code_code::TTYC_CSR,
        tty.rupper as i32,
        tty.rlower as i32,
    );
    tty.cx = u32::MAX;
    tty.cy = u32::MAX;
}

/// Turn off margin.
pub fn tty_margin_off_(tty: &mut tty) {
    tty_margin(tty, 0, tty.sx - 1);
}

/// Turn off the margin (adapter for the code of the client, which holds the tty by pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_margin_off(tty: *mut tty) {
    // SAFETY: as the caller says.
    unsafe { tty_margin_off_(&mut *tty) }
}

/// Set margin inside pane.
pub fn tty_margin_pane(tty: &mut tty, ctx: &tty_ctx) {
    let left = ctx.xoff.wrapping_sub(ctx.rxoff);
    let (l, r) = pane_margin(left, ctx.rxoff, ctx.sx, ctx.wox, ctx.wsx);
    tty_margin(tty, l, r);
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

pub fn tty_margin(tty: &mut tty, rleft: u32, rright: u32) {
    if !tty_use_margin(tty) {
        return;
    }
    if tty.rleft == rleft && tty.rright == rright {
        return;
    }

    tty_putcode_ii(
        tty,
        tty_code_code::TTYC_CSR,
        tty.rupper as i32,
        tty.rlower as i32,
    );

    tty.rleft = rleft;
    tty.rright = rright;

    if rleft == 0 && rright == tty.sx - 1 {
        tty_putcode(tty, tty_code_code::TTYC_CLMG);
    } else {
        tty_putcode_ii(tty, tty_code_code::TTYC_CMG, rleft as i32, rright as i32);
    }
    tty.cx = u32::MAX;
    tty.cy = u32::MAX;
}

// Move the cursor, unless it would wrap itself when the next character is
// printed.

pub fn tty_cursor_pane_unless_wrap(tty: &mut tty, ctx: &tty_ctx, cx: u32, cy: u32) {
    if !ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WRAPPED)
        || !tty_full_width(tty, ctx)
        || tty.term().flags.intersects(term_flags::TERM_NOAM)
        || ctx.xoff + cx != 0
        || ctx.yoff + cy != tty.cy + 1
        || tty.cx < tty.sx
        || tty.cy == tty.rlower
    {
        tty_cursor_pane(tty, ctx, cx, cy);
    } else {
        // log_debug("%s: will wrap at %u,%u", __func__, tty.cx, tty.cy);
    }
}

// Move cursor inside pane.

pub fn tty_cursor_pane(tty: &mut tty, ctx: &tty_ctx, cx: u32, cy: u32) {
    tty_cursor_(tty, ctx.xoff + cx - ctx.wox, ctx.yoff + cy - ctx.woy);
}

// Move cursor to absolute position.

/// Move the cursor (adapter for the code of the client, which holds the tty by pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_cursor(tty: *mut tty, cx: u32, cy: u32) {
    // SAFETY: as the caller says.
    unsafe { tty_cursor_(&mut *tty, cx, cy) }
}

pub fn tty_cursor_(tty: &mut tty, mut cx: u32, cy: u32) {
    if tty.flags.intersects(tty_flags::TTY_BLOCK) {
        return;
    }

    let thisx = tty.cx;
    let thisy = tty.cy;

    'out: {
        'absolute: {
            // If in the automargin space, and want to be there, do not move.
            // Otherwise, force the cursor to be in range (and complain).
            if cx == thisx && cy == thisy && cx == tty.sx {
                return;
            }
            if cx > tty.sx - 1 {
                cx = tty.sx - 1;
            } // log_debug("%s: x too big %u > %u", __func__, cx, tty.sx - 1);

            // No change.
            if cx == thisx && cy == thisy {
                return;
            }

            // Currently at the very end of the line - use absolute movement.
            if thisx > tty.sx - 1 {
                break 'absolute;
            }

            // Move to home position (0, 0).
            if cx == 0 && cy == 0 && tty.has(tty_code_code::TTYC_HOME) {
                tty_putcode(tty, tty_code_code::TTYC_HOME);
                break 'out;
            }

            // Zero on the next line.
            if cx == 0
                && cy == thisy + 1
                && thisy != tty.rlower
                && (!tty_use_margin(tty) || tty.rleft == 0)
            {
                tty_putc(tty, b'\r');
                tty_putc(tty, b'\n');
                break 'out;
            }

            // Moving column or row.
            if cy == thisy {
                // Moving column only, row staying the same.

                // To left edge.
                if cx == 0 && (!tty_use_margin(tty) || tty.rleft == 0) {
                    tty_putc(tty, b'\r');
                    break 'out;
                }

                // One to the left.
                // TODO underflows on debug rust
                if cx == thisx.wrapping_sub(1) && tty.has(tty_code_code::TTYC_CUB1) {
                    tty_putcode(tty, tty_code_code::TTYC_CUB1);
                    break 'out;
                }

                // One to the right.
                if cx == thisx + 1 && tty.has(tty_code_code::TTYC_CUF1) {
                    tty_putcode(tty, tty_code_code::TTYC_CUF1);
                    break 'out;
                }

                // Calculate difference.
                let change: i32 = thisx as i32 - cx as i32; // +ve left, -ve right

                // Use HPA if change is larger than absolute, otherwise move
                // the cursor with CUB/CUF.
                if change.unsigned_abs() > cx && tty.has(tty_code_code::TTYC_HPA) {
                    tty_putcode_i(tty, tty_code_code::TTYC_HPA, cx as i32);
                    break 'out;
                } else if change > 0 && tty.has(tty_code_code::TTYC_CUB) && !tty_use_margin(tty) {
                    if change == 2 && tty.has(tty_code_code::TTYC_CUB1) {
                        tty_putcode(tty, tty_code_code::TTYC_CUB1);
                        tty_putcode(tty, tty_code_code::TTYC_CUB1);
                        break 'out;
                    }
                    tty_putcode_i(tty, tty_code_code::TTYC_CUB, change);
                    break 'out;
                } else if change < 0 && tty.has(tty_code_code::TTYC_CUF) && !tty_use_margin(tty) {
                    tty_putcode_i(tty, tty_code_code::TTYC_CUF, -change);
                    break 'out;
                }
            } else if cx == thisx {
                // Moving row only, column staying the same.

                // One above.
                if thisy != tty.rupper
                        && cy + 1 == thisy // note avoids underflow in dev
                        && tty.has(tty_code_code::TTYC_CUU1)
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUU1);
                    break 'out;
                }

                // One below.
                if thisy != tty.rlower && cy == thisy + 1 && tty.has(tty_code_code::TTYC_CUD1) {
                    tty_putcode(tty, tty_code_code::TTYC_CUD1);
                    break 'out;
                }

                // Calculate difference.
                let change: i32 = thisy as i32 - cy as i32; // +ve up, -ve down

                // Try to use VPA if change is larger than absolute or if this
                // change would cross the scroll region, otherwise use CUU/CUD.
                if change.unsigned_abs() > cy
                    || (change < 0 && cy as i32 - change > tty.rlower as i32)
                    || (change > 0 && cy as i32 - change < tty.rupper as i32)
                {
                    if tty.has(tty_code_code::TTYC_VPA) {
                        tty_putcode_i(tty, tty_code_code::TTYC_VPA, cy as i32);
                        break 'out;
                    }
                } else if change > 0 && tty.has(tty_code_code::TTYC_CUU) {
                    tty_putcode_i(tty, tty_code_code::TTYC_CUU, change);
                    break 'out;
                } else if change < 0 && tty.has(tty_code_code::TTYC_CUD) {
                    tty_putcode_i(tty, tty_code_code::TTYC_CUD, -change);
                    break 'out;
                }
            }
        } // absolute:

        // Absolute movement.
        tty_putcode_ii(tty, tty_code_code::TTYC_CUP, cy as i32, cx as i32);
    } // out:
    tty.cx = cx;
    tty.cy = cy;
}

pub fn tty_hyperlink(tty: &mut tty, gc: &grid_cell, hl: Option<HyperlinksId>) {
    if gc.link == tty.cell.link {
        return;
    }
    tty.cell.link = gc.link;

    let Some(hl) = hl else {
        return;
    };

    let link = if gc.link == 0 {
        None
    } else {
        hyperlinks_get(hl, gc.link)
    };
    match link {
        None => tty_putcode_ss(tty, tty_code_code::TTYC_HLS, b"", b""),
        Some(link) => tty_putcode_ss(
            tty,
            tty_code_code::TTYC_HLS,
            link.external_id.to_bytes(),
            link.uri.to_bytes(),
        ),
    }
}

/// Work out the real colour of a default colour, so that it can be dimmed.
fn tty_dim_default_colour(tty: &tty, c: i32, foreground: bool) -> i32 {
    if !COLOUR_DEFAULT(c) {
        return c;
    }

    if foreground && tty.fg != -1 {
        return tty.fg;
    }
    if !foreground && tty.bg != -1 {
        return tty.bg;
    }

    match tty.client_theme() {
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

/// Set the attributes of a cell on the terminal. No `style_ctx` means the default cell, no palette
/// and no hyperlinks.
pub fn tty_attributes(tty: &mut tty, gc: &grid_cell, style_ctx: Option<&tty_style_ctx>) {
    // Use default style if not given.
    let default_style_ctx = tty_style_ctx {
        defaults: &raw const GRID_DEFAULT_CELL,
        palette: null(),
        dim: 0,
        hyperlinks: None,
    };
    let style_ctx = style_ctx.unwrap_or(&default_style_ctx);
    let palette = style_ctx.palette();

    // Copy cell and update default colours.
    let mut gc2 = *gc;
    if !gc.flags.intersects(grid_flag::NOPALETTE) {
        if gc2.fg == 8 {
            gc2.fg = style_ctx.defaults().fg;
        }
        if gc2.bg == 8 {
            gc2.bg = style_ctx.defaults().bg;
        }
        let mut changed = colour_palette_get(palette, gc2.fg);
        if changed != -1 {
            gc2.fg = changed;
        }
        changed = colour_palette_get(palette, gc2.bg);
        if changed != -1 {
            gc2.bg = changed;
        }
    }
    gc2.fg = tty_map_theme_colour(tty, gc2.fg);
    gc2.bg = tty_map_theme_colour(tty, gc2.bg);
    gc2.us = tty_map_theme_colour(tty, gc2.us);
    if style_ctx.dim != 0 {
        gc2.fg = tty_dim_default_colour(tty, gc2.fg, true);
        gc2.bg = tty_dim_default_colour(tty, gc2.bg, false);
        let mut changed = colour_dim(gc2.fg, style_ctx.dim);
        if changed != -1 {
            gc2.fg = changed;
        }
        changed = colour_dim(gc2.bg, style_ctx.dim);
        if changed != -1 {
            gc2.bg = changed;
        }
    }

    // Ignore cell if it is the same as the last one.
    if gc2.attr == tty.last_cell.attr
        && gc2.fg == tty.last_cell.fg
        && gc2.bg == tty.last_cell.bg
        && gc2.us == tty.last_cell.us
        && gc2.link == tty.last_cell.link
    {
        return;
    }

    // If no setab, try to use the reverse attribute as a best-effort for a
    // non-default background. This is a bit of a hack but it doesn't do
    // any serious harm and makes a couple of applications happier.
    if !tty.has(tty_code_code::TTYC_SETAB) {
        if gc2.attr.intersects(grid_attr::GRID_ATTR_REVERSE) {
            if gc2.fg != 7 && !COLOUR_DEFAULT(gc2.fg) {
                gc2.attr &= !grid_attr::GRID_ATTR_REVERSE;
            }
        } else if gc2.bg != 0 && !COLOUR_DEFAULT(gc2.bg) {
            gc2.attr |= grid_attr::GRID_ATTR_REVERSE;
        }
    }

    // Fix up the colours if necessary.
    tty_check_fg(tty, palette, &mut gc2);
    tty_check_bg(tty, palette, &mut gc2);
    tty_check_us(tty, palette, &mut gc2);

    // If any bits are being cleared or the underline colour is now default,
    // reset everything.
    if tty.cell.attr.intersects(!gc2.attr) || tty.cell.us != gc2.us && gc2.us == 0 {
        tty_reset_(tty);
    }

    // Set the colours. This may call tty_reset() (so it comes next) and
    // may add to (NOT remove) the desired attributes.
    tty_colours(tty, &gc2);

    // Filter out attribute bits already set.
    let changed = gc2.attr & !tty.cell.attr;
    tty.cell.attr = gc2.attr;

    // Set the attributes.
    if changed.intersects(grid_attr::GRID_ATTR_BRIGHT) {
        tty_putcode(tty, tty_code_code::TTYC_BOLD);
    }
    if changed.intersects(grid_attr::GRID_ATTR_DIM) {
        tty_putcode(tty, tty_code_code::TTYC_DIM);
    }
    if changed.intersects(grid_attr::GRID_ATTR_ITALICS) {
        tty_set_italics(tty);
    }
    if changed.intersects(GRID_ATTR_ALL_UNDERSCORE) {
        if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE) {
            tty_putcode(tty, tty_code_code::TTYC_SMUL);
        } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_2) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 2);
        } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_3) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 3);
        } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_4) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 4);
        } else if changed.intersects(grid_attr::GRID_ATTR_UNDERSCORE_5) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 5);
        }
    }
    if changed.intersects(grid_attr::GRID_ATTR_BLINK) {
        tty_putcode(tty, tty_code_code::TTYC_BLINK);
    }
    if changed.intersects(grid_attr::GRID_ATTR_REVERSE) {
        if tty.has(tty_code_code::TTYC_REV) {
            tty_putcode(tty, tty_code_code::TTYC_REV);
        } else if tty.has(tty_code_code::TTYC_SMSO) {
            tty_putcode(tty, tty_code_code::TTYC_SMSO);
        }
    }
    if changed.intersects(grid_attr::GRID_ATTR_HIDDEN) {
        tty_putcode(tty, tty_code_code::TTYC_INVIS);
    }
    if changed.intersects(grid_attr::GRID_ATTR_STRIKETHROUGH) {
        tty_putcode(tty, tty_code_code::TTYC_SMXX);
    }
    if changed.intersects(grid_attr::GRID_ATTR_OVERLINE) {
        tty_putcode(tty, tty_code_code::TTYC_SMOL);
    }
    if changed.intersects(grid_attr::GRID_ATTR_CHARSET) && tty.acs_needed() {
        tty_putcode(tty, tty_code_code::TTYC_SMACS);
    }

    // Set hyperlink if any.
    tty_hyperlink(tty, gc, style_ctx.hyperlinks);

    tty.last_cell = gc2;
}

pub fn tty_colours(tty: &mut tty, gc: &grid_cell) {
    // No changes? Nothing is necessary.
    if gc.fg == tty.cell.fg && gc.bg == tty.cell.bg && gc.us == tty.cell.us {
        return;
    }

    // Is either the default colour? This is handled specially because the
    // best solution might be to reset both colours to default, in which
    // case if only one is default need to fall onward to set the other
    // colour.
    if COLOUR_DEFAULT(gc.fg) || COLOUR_DEFAULT(gc.bg) {
        if tty.flag(tty_code_code::TTYC_AX) == 0 {
            tty_reset_(tty);
        } else {
            if COLOUR_DEFAULT(gc.fg) && !COLOUR_DEFAULT(tty.cell.fg) {
                tty_puts_(tty, b"\x1b[39m");
                tty.cell.fg = gc.fg;
            }
            if COLOUR_DEFAULT(gc.bg) && !COLOUR_DEFAULT(tty.cell.bg) {
                tty_puts_(tty, b"\x1b[49m");
                tty.cell.bg = gc.bg;
            }
        }
    } // If don't have AX, send sgr0. This resets both colours to default.
    // Otherwise, try to set the default colour only as needed.

    // Set the foreground colour.
    if !COLOUR_DEFAULT(gc.fg) && gc.fg != tty.cell.fg {
        tty_colours_fg(tty, gc);
    }

    // Set the background colour. This must come after the foreground as
    // tty_colours_fg() can call tty_reset().
    if !COLOUR_DEFAULT(gc.bg) && gc.bg != tty.cell.bg {
        tty_colours_bg(tty, gc);
    }

    // Set the underscore colour.
    if gc.us != tty.cell.us {
        tty_colours_us(tty, gc);
    }
}

/// Map a theme colour to the colour that the client has for it. Other colours stay as they are.
fn tty_map_theme_colour(tty: &tty, colour: i32) -> i32 {
    if colour & COLOUR_FLAG_THEME == 0 {
        return colour;
    }

    let n = (colour & 0xff) as usize;
    if n >= COLOUR_THEME_COUNT {
        return 8;
    }

    match tty.client_theme_colour(n) {
        Some(m) if m != -1 && m & COLOUR_FLAG_THEME == 0 => m,
        _ => 8,
    }
}

pub fn tty_check_fg(tty: &tty, palette: Option<&colour_palette>, gc: &mut grid_cell) {
    let mut c: i32;

    // Perform substitution if this pane has a palette. If the bright
    // attribute is set and Nobr is not present, use the bright entry in
    // the palette by changing to the aixterm colour
    if !gc.flags.intersects(grid_flag::NOPALETTE) {
        c = gc.fg;
        if c < 8
            && gc.attr.intersects(grid_attr::GRID_ATTR_BRIGHT)
            && !tty.has(tty_code_code::TTYC_NOBR)
        {
            c += 90;
        }
        c = colour_palette_get(palette, c);
        if c != -1 {
            gc.fg = c;
        }
    }
    gc.fg = tty_map_theme_colour(tty, gc.fg);

    // Is this a 24-bit colour?
    if gc.fg & COLOUR_FLAG_RGB != 0 {
        // Not a 24-bit terminal? Translate to 256-colour palette.
        if tty.term().flags.intersects(term_flags::TERM_RGBCOLOURS) {
            return;
        }
        let (r, g, b) = colour_split_rgb(gc.fg);
        gc.fg = colour_find_rgb(r, g, b);
    }

    // How many colours does this terminal have?
    let colours = if tty.term().flags.intersects(term_flags::TERM_256COLOURS) {
        256
    } else {
        tty.number(tty_code_code::TTYC_COLORS) as u32
    };

    // Is this a 256-colour colour?
    if gc.fg & COLOUR_FLAG_256 != 0 {
        // And not a 256 colour mode?
        if colours >= 256 {
            return;
        }
        gc.fg = colour_256to16(gc.fg);
        if gc.fg & 8 == 0 {
            return;
        }
        gc.fg &= 7;
        if colours >= 16 {
            gc.fg += 90;
        } else if gc.fg == 0 && gc.bg == 0 {
            // Mapping to black-on-black or white-on-white is not much use, so
            // change the foreground.
            gc.fg = 7;
        } else if gc.fg == 7 && gc.bg == 7 {
            gc.fg = 0;
        }
        return;
    }

    // Is this an aixterm colour?
    if gc.fg >= 90 && gc.fg <= 97 && colours < 16 {
        gc.fg -= 90;
        gc.attr |= grid_attr::GRID_ATTR_BRIGHT;
    }
}

pub fn tty_check_bg(tty: &tty, palette: Option<&colour_palette>, gc: &mut grid_cell) {
    // Perform substitution if this pane has a palette.
    if !gc.flags.intersects(grid_flag::NOPALETTE) {
        let c = colour_palette_get(palette, gc.bg);
        if c != -1 {
            gc.bg = c;
        }
    }
    gc.bg = tty_map_theme_colour(tty, gc.bg);

    // Is this a 24-bit colour?
    if gc.bg & COLOUR_FLAG_RGB != 0 {
        // Not a 24-bit terminal? Translate to 256-colour palette.
        if tty.term().flags.intersects(term_flags::TERM_RGBCOLOURS) {
            return;
        }
        let (r, g, b) = colour_split_rgb(gc.bg);
        gc.bg = colour_find_rgb(r, g, b);
    }

    // How many colours does this terminal have?
    let colours = if tty.term().flags.intersects(term_flags::TERM_256COLOURS) {
        256
    } else {
        tty.number(tty_code_code::TTYC_COLORS) as u32
    };

    // Is this a 256-colour colour?
    if gc.bg & COLOUR_FLAG_256 != 0 {
        // And not a 256 colour mode? Translate to 16-colour
        // palette. Bold background doesn't exist portably, so just
        // discard the bold bit if set.
        if colours >= 256 {
            return;
        }
        gc.bg = colour_256to16(gc.bg);
        if gc.bg & 8 == 0 {
            return;
        }
        gc.bg &= 7;
        if colours >= 16 {
            gc.bg += 90;
        }
        return;
    }

    // Is this an aixterm colour?
    if gc.bg >= 90 && gc.bg <= 97 && colours < 16 {
        gc.bg -= 90;
    }
}

pub fn tty_check_us(tty: &tty, palette: Option<&colour_palette>, gc: &mut grid_cell) {
    // Perform substitution if this pane has a palette.
    if !gc.flags.intersects(grid_flag::NOPALETTE) {
        let c = colour_palette_get(palette, gc.us);
        if c != -1 {
            gc.us = c;
        }
    }
    gc.us = tty_map_theme_colour(tty, gc.us);

    // Convert underscore colour if only RGB can be supported.
    if !tty.has(tty_code_code::TTYC_SETULC1) {
        let c = colour_force_rgb(gc.us);
        if c == -1 {
            gc.us = 8;
        } else {
            gc.us = c;
        }
    }
}

pub fn tty_colours_fg(tty: &mut tty, gc: &grid_cell) {
    use std::io::Write;

    let mut s: [u8; 32] = [0; 32];

    'save: {
        // If the current colour is an aixterm bright colour and the new is not,
        // reset because some terminals do not clear bright correctly.
        if tty.cell.fg >= 90 && tty.cell.fg <= 97 && (gc.fg < 90 || gc.fg > 97) {
            tty_reset_(tty);
        }

        // Is this a 24-bit or 256-colour colour?
        if gc.fg & COLOUR_FLAG_RGB != 0 || gc.fg & COLOUR_FLAG_256 != 0 {
            if tty_try_colour(tty, gc.fg, b'3') == 0 {
                break 'save;
            }
            // Should not get here, already converted in tty_check_fg.
            return;
        }

        // Is this an aixterm bright colour?
        if gc.fg >= 90 && gc.fg <= 97 {
            if tty.term().flags.intersects(term_flags::TERM_256COLOURS) {
                let mut rest = &mut s[..];
                _ = write!(rest, "\x1b[{}m", gc.fg);
                let len = 32 - rest.len();
                tty_puts_(tty, &s[..len]);
            } else {
                tty_putcode_i(tty, tty_code_code::TTYC_SETAF, gc.fg - 90 + 8);
            }
            break 'save;
        }

        // Otherwise set the foreground colour.
        tty_putcode_i(tty, tty_code_code::TTYC_SETAF, gc.fg);
    } // save:

    // Save the new values in the terminal current cell.
    tty.cell.fg = gc.fg;
}

pub fn tty_colours_bg(tty: &mut tty, gc: &grid_cell) {
    use std::io::Write;

    let mut s: [u8; 32] = [0; 32];

    'save: {
        // Is this a 24-bit or 256-colour colour?
        if gc.bg & COLOUR_FLAG_RGB != 0 || gc.bg & COLOUR_FLAG_256 != 0 {
            if tty_try_colour(tty, gc.bg, b'4') == 0 {
                break 'save;
            }
            // Should not get here, already converted in tty_check_bg.
            return;
        }

        // Is this an aixterm bright colour?
        if gc.bg >= 90 && gc.bg <= 97 {
            if tty.term().flags.intersects(term_flags::TERM_256COLOURS) {
                let mut rest = &mut s[..];
                _ = write!(rest, "\x1b[{}m", gc.bg + 10);
                let len = 32 - rest.len();
                tty_puts_(tty, &s[..len]);
            } else {
                tty_putcode_i(tty, tty_code_code::TTYC_SETAB, gc.bg - 90 + 8);
            }
            break 'save;
        }

        // Otherwise set the background colour.
        tty_putcode_i(tty, tty_code_code::TTYC_SETAB, gc.bg);
    } //save:

    // Save the new values in the terminal current cell.
    tty.cell.bg = gc.bg;
}

pub fn tty_colours_us(tty: &mut tty, gc: &grid_cell) {
    let mut c: u32;

    'save: {
        // Clear underline colour.
        if COLOUR_DEFAULT(gc.us) {
            tty_putcode(tty, tty_code_code::TTYC_OL);
            break 'save;
        }

        // If this is not an RGB colour, use Setulc1 if it exists, otherwise
        // convert.
        if !gc.us & COLOUR_FLAG_RGB != 0 {
            c = gc.us as u32;
            if (!c & COLOUR_FLAG_256 as u32 != 0) && (90..=97).contains(&c) {
                c -= 82;
            }
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETULC1,
                c as i32 & !COLOUR_FLAG_256,
            );
            return;
        }

        // Setulc and setal follows the ncurses(3) one argument "direct colour"
        // capability format. Calculate the colour value.
        let (r, g, b) = colour_split_rgb(gc.us);
        c = (65536 * r as u32) + (256 * g as u32) + b as u32;

        // Write the colour. Only use setal if the RGB flag is set because the
        // non-RGB version may be wrong.
        if tty.has(tty_code_code::TTYC_SETULC) {
            tty_putcode_i(tty, tty_code_code::TTYC_SETULC, c as i32);
        } else if tty.has(tty_code_code::TTYC_SETAL) && tty.has(tty_code_code::TTYC_RGB) {
            tty_putcode_i(tty, tty_code_code::TTYC_SETAL, c as i32);
        }
    } // save:

    // Save the new values in the terminal current cell.
    tty.cell.us = gc.us;
}

/// Set a 256-colour or RGB colour. `type_` is `b'3'` for the foreground, else the background.
/// Give 0 if the colour was of one of these kinds, else -1.
pub fn tty_try_colour(tty: &mut tty, colour: i32, type_: u8) -> i32 {
    if colour & COLOUR_FLAG_256 != 0 {
        if type_ == b'3' && tty.has(tty_code_code::TTYC_SETAF) {
            tty_putcode_i(tty, tty_code_code::TTYC_SETAF, colour & 0xff);
        } else if tty.has(tty_code_code::TTYC_SETAB) {
            tty_putcode_i(tty, tty_code_code::TTYC_SETAB, colour & 0xff);
        }
        return 0;
    }

    if colour & COLOUR_FLAG_RGB != 0 {
        let (r, g, b) = colour_split_rgb(colour & 0xffffff);
        if type_ == b'3' && tty.has(tty_code_code::TTYC_SETRGBF) {
            tty_putcode_iii(
                tty,
                tty_code_code::TTYC_SETRGBF,
                r as i32,
                g as i32,
                b as i32,
            );
        } else if tty.has(tty_code_code::TTYC_SETRGBB) {
            tty_putcode_iii(
                tty,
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

#[expect(unsafe_code)]
pub unsafe fn tty_window_default_style(gc: *mut grid_cell, wp: *mut window_pane) {
    unsafe {
        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        (*gc).fg = (*wp).palette.fg;
        (*gc).bg = (*wp).palette.bg;
    }
}

#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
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

pub fn tty_default_attributes(tty: &mut tty, bg: u32, style_ctx: Option<&tty_style_ctx>) {
    let mut gc = GRID_DEFAULT_CELL;
    gc.bg = bg as i32;
    tty_attributes(tty, &gc, style_ctx);
}

impl tty_style_ctx {
    /// The default cell of the pane.
    #[expect(unsafe_code)]
    pub fn defaults(&self) -> &grid_cell {
        // SAFETY: the pointer of a style context is not null and points to a cell that lives for
        // the whole drawing (the field says so).
        unsafe { &*self.defaults }
    }

    /// The palette of the pane, if it has one.
    #[expect(unsafe_code)]
    pub fn palette(&self) -> Option<&colour_palette> {
        // SAFETY: the pointer is null or points to a palette that lives for the whole drawing.
        unsafe { ptr_to_ref(self.palette) }
    }
}

impl tty_ctx {
    /// The screen of the command.
    #[expect(unsafe_code)]
    pub fn screen(&self) -> &screen {
        // SAFETY: the code that makes the context sets the screen, and the screen lives while the
        // command runs (the context is made for one write).
        unsafe { self.s.as_ref() }.expect("the context has no screen")
    }

    /// The cell of a cell command.
    #[expect(unsafe_code)]
    pub fn cell(&self) -> &grid_cell {
        // SAFETY: a cell command is given a cell that lives while the command runs.
        unsafe { self.cell.as_ref() }.expect("the context has no cell")
    }
}

#[expect(unsafe_code)]
pub extern "C-unwind" fn tty_clipboard_query_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let Some(c) = tty_event_client(data) else {
        return;
    };
    // SAFETY: `c` is a client that is not freed (see `tty_event_client`), and nothing else uses it
    // during this write of one flag.
    let c = unsafe { &mut *c.as_ptr() };
    c.tty.flags &= !tty_flags::TTY_OSC52QUERY;
}

/// Ask the terminal for its clipboard.
pub fn tty_clipboard_query_(tty: &mut tty) {
    let tv = libc::timeval {
        tv_sec: TTY_QUERY_TIMEOUT as i64,
        tv_usec: 0,
    };

    if tty.flags.intersects(tty_flags::TTY_STARTED)
        && !tty.flags.intersects(tty_flags::TTY_OSC52QUERY)
    {
        tty_putcode_ss(tty, tty_code_code::TTYC_MS, b"", b"?");
        tty.flags |= tty_flags::TTY_OSC52QUERY;
        tty.clipboard_timer.add(Some(&tv));
    }
}

/// Ask the terminal for its clipboard (adapter for the code of the client, which holds the tty by
/// pointer).
///
/// # Safety
/// `tty` points to a tty.
#[expect(unsafe_code)]
pub unsafe fn tty_clipboard_query(tty: *mut tty) {
    // SAFETY: as the caller says.
    unsafe { tty_clipboard_query_(&mut *tty) }
}

/// The strings of the array of a global option (adapter for the options, which are not rewritten).
///
/// # Safety
/// The global options are valid.
#[expect(unsafe_code)]
pub unsafe fn tty_option_strings(option: &str) -> Vec<Vec<u8>> {
    let mut strings = Vec::new();
    // SAFETY: as the caller says. The option entry, its items and their strings are valid until
    // the next change of the option, and each string is copied at once.
    unsafe {
        let o = options_get_only(global_options(), option);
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

#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
pub unsafe fn tty_term_has(term: *mut tty_term, code: tty_code_code) -> bool {
    // SAFETY: as the caller says.
    unsafe { (&*term).has(code) }
}

/// Does the terminal have the capability with this name (adapter, see `tty_term_has`).
///
/// # Safety
/// `term` points to a terminal of the table.
#[expect(unsafe_code)]
pub unsafe fn tty_term_has_name(term: *mut tty_term, name: &str) -> bool {
    // SAFETY: as the caller says.
    unsafe { (&*term).has_name(name) }
}

/// The string of the capability (adapter, see `tty_term_has`). It is valid until the terminal
/// changes or goes: the caller uses it at once.
///
/// # Safety
/// `term` points to a terminal of the table.
#[expect(unsafe_code)]
pub unsafe fn tty_term_string<'a>(term: *mut tty_term, code: tty_code_code) -> &'a [u8] {
    // SAFETY: as the caller says.
    unsafe { (&*term).string(code) }
}

/// The number of the capability (adapter, see `tty_term_has`).
///
/// # Safety
/// `term` points to a terminal of the table.
#[expect(unsafe_code)]
pub unsafe fn tty_term_number(term: *mut tty_term, code: tty_code_code) -> i32 {
    // SAFETY: as the caller says.
    unsafe { (&*term).number(code) }
}

/// Read the terminfo entry of the terminal `name` as a C array of "code=value" strings (adapter
/// for the client, which sends the array to the server). It gives 0, or -1 and the text of the
/// error in `cause`. The caller frees `cause` and the array (`tty_term_free_list`).
///
/// # Safety
/// `name` is a C string, and `caps`, `ncaps` and `cause` can be written.
#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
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
#[expect(unsafe_code)]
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
    #[expect(unsafe_code)]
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
            tty_check_fg(&t, None, &mut gc);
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
    #[expect(unsafe_code)]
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
            tty_colours_fg(&mut t, &gc);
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
