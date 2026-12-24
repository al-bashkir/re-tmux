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
//! The file has no unsafe code. The tty is a field of its client, and has no pointer to it: the
//! theme, the count of lost bytes, the name and the UTF-8 flag of the client are fields of the tty
//! itself, and the tty owns its terminal (`tty.term()` gives a reference to it).
//! The functions of the output, the commands (`tty_cmd_*`, which read a `tty_ctx` and a `tty_src`)
//! and the functions that write codes (`tty_send_requests`, `tty_repeat_requests`) take
//! `&mut tty`. The functions that need the descriptor of the client (`tty_init`, `tty_open`,
//! `tty_update_features`, `tty_resize`, `tty_start_tty`, `tty_stop_tty`, `tty_close`, `tty_free`)
//! take `&mut client`, and use its fields `fd` and `tty` at the same time. The callbacks of the
//! libevent events get the ID of the client, and look it up in the table. The walk over the clients
//! of a write (`tty_write`) borrows each client through the table.
#![forbid(unsafe_code)]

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
const TTY_BLOCK_GRACE: libc::suseconds_t = 10_000; // 10 millis
const TTY_QUERY_TIMEOUT: i32 = 5;
/// A Kitty graphics query of one pixel: a terminal with the protocol answers it.
const TTY_KITTY_GRAPHICS_QUERY: &[u8] =
    b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24,o=z;eJxjYGAAAAADAAE=\x1b\\";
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

/// Set up the tty of a client for its descriptor. It fails with the tty as it was if the client has
/// no descriptor or the descriptor is not a terminal. It fails after the reset of the tty (the size
/// is 0 then) if the attributes of the terminal cannot be read.
pub fn tty_init(c: &mut client) -> Result<(), ()> {
    let Some(fd) = c.fd.as_deref().map(std::os::fd::AsFd::as_fd) else {
        return Err(());
    };
    if !sys::isatty(fd) {
        return Err(());
    }

    // The fields that the client had before the tty took them (the theme and the count of lost
    // bytes) are not a part of the set-up: they stay as they are. The tty is new here (a client
    // is identified once), so the old value has nothing to drop.
    let old = &c.tty;
    c.tty = tty {
        name: c.name.clone(),
        theme: old.theme,
        active_theme: old.active_theme,
        theme_colours: old.theme_colours,
        total_discarded: old.total_discarded,
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: -1,
        fg: -1,
        bg: -1,
        mouse_last_pane: -1,
        ..tty::new()
    };

    match sys::tcgetattr(fd) {
        Ok(tio) => c.tty.tio = tio,
        Err(_) => return Err(()),
    }

    Ok(())
}

/// Read the size of the terminal of a client and set it in its tty.
pub fn tty_resize(c: &mut client) {
    let mut sx: u32;
    let mut sy: u32;
    let xpixel: u32;
    let ypixel: u32;

    let tty = &mut c.tty;
    let fd = c.fd.as_deref().map(std::os::fd::AsFd::as_fd);
    if let Some(ws) = fd.and_then(|fd| sys::tiocgwinsz(fd).ok()) {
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

        // Only images need the size of a cell in pixels.
        if cfg!(feature = "images")
            && (xpixel == 0 || ypixel == 0)
            && tty.flags.intersects(tty_flags::TTY_STARTED)
            && !tty.flags.intersects(TTY_WINSIZE_FLAGS)
            && tty.term().flags.intersects(term_flags::TERM_VT100LIKE)
        {
            tty_send_size_query(tty, false);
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

/// Set the size of the terminal in cells and in pixels per cell.
/// Set the size of the terminal. Gives true if it changed.
pub fn tty_set_size(tty: &mut tty, sx: u32, sy: u32, xpixel: u32, ypixel: u32) -> bool {
    let changed = (tty.sx, tty.sy, tty.xpixel, tty.ypixel) != (sx, sy, xpixel, ypixel);
    tty.sx = sx;
    tty.sy = sy;
    tty.xpixel = xpixel;
    tty.ypixel = ypixel;
    #[cfg(feature = "images")]
    if changed {
        crate::image_draw::image_tty_update(tty);
    }
    changed
}

/// Ask the terminal for its size in cells and pixels. With `apply` the reply resizes the client.
fn tty_send_size_query(tty: &mut tty, apply: bool) {
    tty_puts_(tty, b"\x1b[18t\x1b[14t");
    tty.flags |= tty_flags::TTY_WINSIZEQUERY | tty_flags::TTY_WINSZPIXELS;
    if apply {
        tty.flags |= tty_flags::TTY_WINSZAPPLY;
    }
    tty_start_start_timer(tty);
}

/// The query of `refresh-client -q`: the reply resizes the client.
pub fn tty_size_query(c: &mut client) {
    let control = c.flags.intersects(client_flag::CONTROL);
    let tty = &mut c.tty;
    if !tty.flags.intersects(tty_flags::TTY_STARTED)
        || tty.out.is_none()
        || control
        || !tty.term().flags.intersects(term_flags::TERM_VT100LIKE)
        || tty.flags.intersects(TTY_WINSIZE_FLAGS)
    {
        return;
    }
    log_debug!("{}: querying terminal size", tty.client_name());
    tty_send_size_query(tty, true);
}

/// The flags of a window size query that has not been answered in full.
const TTY_WINSIZE_FLAGS: tty_flags = tty_flags::TTY_WINSIZEQUERY.union(tty_flags::TTY_WINSZPIXELS);

impl tty {
    /// A tty that is not set up and not open: every number is 0, every flag is off, and nothing is
    /// set (no name, terminal, event, buffer or timer). The theme is unknown and has no
    /// colours. `client::new` sets the size and the colours of a client that has just connected, and
    /// `tty_init` the rest.
    pub fn new() -> Self {
        tty {
            name: None,
            utf8: false,
            theme: client_theme::THEME_UNKNOWN,
            active_theme: client_theme::THEME_UNKNOWN,
            theme_colours: [0; COLOUR_THEME_COUNT],
            total_discarded: 0,
            start_timer: Timer::new(),
            clipboard_timer: Timer::new(),
            last_requests: 0,
            program_status_last: None,
            #[cfg(feature = "images")]
            image_backend: None,
            sx: 0,
            sy: 0,
            xpixel: 0,
            ypixel: 0,
            cx: 0,
            cy: 0,
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: 0,
            oflag: 0,
            oox: 0,
            ooy: 0,
            osx: 0,
            osy: 0,
            mode: mode_flag::empty(),
            fg: 0,
            bg: 0,
            rlower: 0,
            rupper: 0,
            rleft: 0,
            rright: 0,
            event_in: None,
            in_: None,
            event_out: None,
            out: None,
            timer: Timer::new(),
            discarded: 0,
            written: 0,
            sync_offset: 0,
            tio: sys::termios_zeroed(),
            cell: grid_cell::ZERO,
            last_cell: grid_cell::ZERO,
            flags: tty_flags::empty(),
            term: None,
            mouse_last_x: 0,
            mouse_last_y: 0,
            mouse_last_b: 0,
            mouse_last_modifiers: 0,
            pointer: None,
            mouse_drag_flag: 0,
            mouse_drag_status: 0,
            mouse_drag_location: key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE,
            mouse_drag_x: 0,
            mouse_drag_y: 0,
            mouse_scrolling_flag: 0,
            mouse_slider_mpos: 0,
            mouse_last_pane: 0,
            mouse_drag_update: MouseDragUpdate::Off,
            mouse_drag_release: MouseDragRelease::Off,
            key_timer: Timer::new(),
            key_tree: None,
        }
    }

    /// The number of bytes in the output buffer: 0 if the tty is not open.
    pub fn out_len(&self) -> usize {
        self.out.as_ref().map_or(0, EvBuffer::len)
    }

    /// The terminal of an open tty. A tty that is not open has none: C reads a null pointer
    /// there, and so the program stops here.
    pub fn term(&self) -> &tty_term {
        self.term.as_deref().expect("the tty has no terminal")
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

    /// Does the client show UTF-8?
    pub fn client_utf8(&self) -> bool {
        self.utf8
    }

    /// The theme of the client.
    pub fn client_theme(&self) -> client_theme {
        self.theme
    }

    /// The colour that the client has for the theme colour `n`, or None if `n` is not a theme
    /// colour.
    pub fn client_theme_colour(&self, n: usize) -> Option<i32> {
        self.theme_colours.get(n).copied()
    }

    /// The name of the client, for the log.
    pub fn client_name(&self) -> DisplayBytes<'_> {
        _b(client_name_of(&self.name))
    }

    /// Count `n` bytes of the output of the client as discarded (the client cannot keep up).
    fn client_add_discarded(&mut self, n: usize) {
        self.total_discarded += n;
    }

    /// Should this terminal use ACS in place of UTF-8 line drawing?
    pub fn acs_needed(&self) -> bool {
        utf8_ambiguous_is_wide()
            || (self.has(tty_code_code::TTYC_U8) && self.number(tty_code_code::TTYC_U8) == 0)
            || !self.client_utf8()
    }

    /// The bytes to output in place of the ACS character `ch` (up to the first NUL), or None.
    pub fn acs_get(&self, ch: u8) -> Option<[u8; 4]> {
        if self.acs_needed() {
            let acs = self.term().acs[ch as usize];
            return (acs[0] != 0).then_some([acs[0], acs[1], 0, 0]);
        }
        tty_acs_get(ch).copied()
    }
}

/// Read what the terminal of a client sent, to the input buffer of its tty. The result is true if
/// the terminal is closed or the read failed (the tty then stops reading), or none if the tty has
/// no input buffer.
fn tty_read(c: &mut client) -> Option<bool> {
    let name = _b(client_name_of(&c.name));
    let tty = &mut c.tty;
    let in_ = tty.in_.as_mut()?;
    let size = in_.len();

    // A client with no descriptor reads nothing, as the descriptor -1 of C does.
    let nread =
        c.fd.as_deref()
            .map_or(-1, |fd| in_.read(std::os::fd::AsFd::as_fd(fd), -1));
    // The cause of a failed read, before another call changes it.
    let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    if nread == 0 || nread == -1 {
        if nread == 0 {
            log_debug!("{}: read closed", name);
        } else {
            log_debug!("{}: read error: {}", name, strerror_text(errno));
        }
        if let Some(event_in) = &tty.event_in {
            event_in.del();
        }
        Some(true)
    } else {
        log_debug!("{}: read {} bytes (already {})", name, nread, size);
        Some(false)
    }
}

pub extern "C-unwind" fn tty_read_callback(_fd: i32, _events: i16, data: *mut c_void) {
    let id: ClientId = id_from_bits(data);
    // The read is in a scope of its own: the scope ends before the client is lost or the keys run
    // (both reach the client by other paths).
    let Some(Some(lost)) = with_state(|st| st.clients.with_mut_any(id, tty_read)) else {
        return;
    };
    // The client is lost as in C: it is closed here, and the tty is not used again by this
    // function.
    if lost {
        server_client_lost_id(id);
        return;
    }
    while tty_keys_next(id) != 0 {}
}

/// Run `f` on the client of an event of its tty: none if the client is gone. The callbacks get the
/// ID of the client in their argument. The entry of the table lives until the client is freed, and
/// `tty_close` deletes the events of the tty before that. `f` calls no server code: it only writes
/// to the tty.
fn with_event_client<R>(data: *mut c_void, f: impl FnOnce(&mut client) -> R) -> Option<R> {
    let id: ClientId = id_from_bits(data);
    with_state(|st| st.clients.with_mut_any(id, f))
}

pub extern "C-unwind" fn tty_timer_callback(_fd: i32, _events: i16, data: *mut c_void) {
    with_event_client(data, tty_timer);
}

/// The timer of a tty runs out. After the grace period, block if the output is still large. A tty
/// that blocked redraws the client, and goes on if it did not lose too much since.
fn tty_timer(c: &mut client) {
    let tty = &mut c.tty;
    if tty.flags.intersects(tty_flags::TTY_GRACE) {
        tty.flags &= !tty_flags::TTY_GRACE;
        tty_block_maybe(tty, c.redraw, true);
        return;
    }
    let tv = libc::timeval {
        tv_sec: 0,
        tv_usec: TTY_BLOCK_INTERVAL,
    };

    // log_debug("%s: %zu discarded", (*c).name, tty.discarded);

    c.flags |= CLIENT_ALLREDRAWFLAGS;
    tty.total_discarded += tty.discarded;

    if tty.discarded < TTY_BLOCK_STOP(tty.sx, tty.sy) as usize {
        tty.flags &= !tty_flags::TTY_BLOCK;
        tty_invalidate(tty);
        return;
    }
    tty.discarded = 0;
    tty.timer.add(Some(&tv));
}

/// Drop the output of a tty that cannot keep up. `redraw` is the rest of a redraw that the client
/// waits for. A large output gets a grace period first: a fast terminal can take it (`expired` is
/// set when that period is over).
fn tty_block_maybe(tty: &mut tty, redraw: usize, expired: bool) -> i32 {
    let size = tty.out_len();
    let tv = libc::timeval {
        tv_sec: 0,
        tv_usec: TTY_BLOCK_INTERVAL,
    };
    let grace = libc::timeval {
        tv_sec: 0,
        tv_usec: TTY_BLOCK_GRACE,
    };

    if size == 0 {
        tty.flags &= !tty_flags::TTY_NOBLOCK;
    }
    if tty
        .flags
        .intersects(tty_flags::TTY_NOBLOCK | tty_flags::TTY_NOBACKOFF)
        || size < TTY_BLOCK_START(tty.sx, tty.sy) as usize
        || redraw > 0
    {
        if tty.flags.intersects(tty_flags::TTY_GRACE) {
            tty.flags &= !tty_flags::TTY_GRACE;
            tty.timer.del();
        }
        return 0;
    }

    if tty.flags.intersects(tty_flags::TTY_BLOCK) {
        return 1;
    }
    if !expired {
        if !tty.flags.intersects(tty_flags::TTY_GRACE) {
            tty.flags |= tty_flags::TTY_GRACE;
            tty.timer.add(Some(&grace));
        }
        return 0;
    }
    tty.flags |= tty_flags::TTY_BLOCK;

    // log_debug("%s: can't keep up, %zu discarded", (*c).name, size);

    if let Some(out) = tty.out.as_mut() {
        out.drain(size);
    }
    tty.program_status_last = None;
    tty.client_add_discarded(size);

    tty.discarded = 0;
    tty.timer.add(Some(&tv));
    1
}

pub extern "C-unwind" fn tty_write_callback(_fd: i32, _events: i16, data: *mut c_void) {
    with_event_client(data, tty_write_out);
}

/// Write the output buffer of the tty of a client to its terminal.
fn tty_write_out(c: &mut client) {
    let tty = &mut c.tty;
    let Some(out) = tty.out.as_mut() else {
        return;
    };

    // A client with no descriptor writes nothing, as the descriptor -1 of C does.
    let Some(fd) = c.fd.as_deref() else {
        return;
    };
    let nwrite: i32 = out.write(std::os::fd::AsFd::as_fd(fd));
    if nwrite == -1 {
        return;
    }
    // this log is too noisy
    // log_debug!("{}: wrote {} bytes (of {})", _b(client_name_of(&c.name)), nwrite, size);

    if c.redraw > 0 {
        if nwrite as usize >= c.redraw {
            c.redraw = 0;
        } else {
            c.redraw -= nwrite as usize;
        }
        log_debug!(
            "{}: waiting for redraw, {} bytes left",
            _b(client_name_of(&c.name)),
            c.redraw
        );
    } else if tty_block_maybe(tty, 0, false) != 0 {
        return;
    }

    if tty.out_len() != 0
        && let Some(event_out) = &tty.event_out
    {
        event_out.add(None);
    }
}

/// Open the tty of a client: make its terminal from what the client sent, make the events and the
/// buffers of the descriptor, and start the tty. The error is the text of the cause: the terminal
/// cannot be used. A client that has no descriptor (it is not a terminal) is an error too.
pub fn tty_open(c: &mut client) -> Result<(), Vec<u8>> {
    // The flag of the client is copied when the tty opens: only the features of the terminal
    // change it later (`tty_apply_client_features`).
    c.tty.utf8 = c.flags.intersects(client_flag::UTF8);
    let term = match tty_term_for_tty(c) {
        Ok(term) => term,
        Err(cause) => {
            tty_close(c);
            return Err(cause);
        }
    };
    c.tty.term = Some(term);
    c.tty.flags |= tty_flags::TTY_OPENED;
    #[cfg(feature = "images")]
    crate::image_draw::image_tty_update(&mut c.tty);

    c.tty.flags &= !(tty_flags::TTY_NOCURSOR
        | tty_flags::TTY_FREEZE
        | tty_flags::TTY_BLOCK
        | tty_flags::TTY_TIMER
        | tty_flags::TTY_GRACE);
    // Read once, when the terminal is opened.
    c.tty.flags.set(
        tty_flags::TTY_NOBACKOFF,
        options_global_number("disable-backoff") != 0,
    );

    let bits = id_bits(ClientId(c.id));
    let Some(fd) = c.fd.as_deref().map(std::os::fd::AsFd::as_fd) else {
        tty_close(c);
        return Err(b"not a terminal".to_vec());
    };
    let tty = &mut c.tty;
    // The descriptor of the client is open while its tty is open: the events go before it is
    // closed (`tty_close`).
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

    tty_start_tty(c);
    tty_keys_build(&mut c.tty);

    Ok(())
}

pub extern "C-unwind" fn tty_start_timer_callback(_fd: i32, _events: i16, data: *mut c_void) {
    with_event_client(data, tty_start_timer_fired);
}

/// The start timer of a tty runs out: the terminal did not answer the queries, so the features
/// that it has are the ones that apply.
fn tty_start_timer_fired(c: &mut client) {
    log_debug!("{}: start timer fired", c.tty.client_name());
    if !c
        .tty
        .flags
        .intersects(tty_flags::TTY_HAVEDA | tty_flags::TTY_HAVEDA2 | tty_flags::TTY_HAVEXDA)
    {
        tty_update_features(c);
    }
    c.tty.flags |= TTY_ALL_REQUEST_FLAGS;

    c.tty.flags &= !(tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG);
    c.tty.flags &= !(TTY_WINSIZE_FLAGS | tty_flags::TTY_WINSZAPPLY);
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

/// Start the tty of a client: the terminal is set to raw mode and gets its start codes.
pub fn tty_start_tty(c: &mut client) {
    let tty = &mut c.tty;
    let fd = c.fd.as_deref().map(std::os::fd::AsFd::as_fd);
    if let Some(fd) = fd {
        let _ = sys::setblocking(fd, false);
    }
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
    if let Some(fd) = fd
        && sys::tcsetattr(fd, libc::TCSANOW, &tio).is_ok()
    {
        let _ = sys::tcflush(fd, libc::TCOFLUSH);
    }

    if options_global_number("clear-on-attach") != 0 {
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

    // Also when UTF-8 draws the lines: the ambiguous-width option can change to ACS later.
    tty_putcode(tty, tty_code_code::TTYC_ENACS);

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
    tty_invalidate(tty);

    if tty.ccolour != -1 {
        tty_force_cursor_colour(tty, -1);
    }

    tty.mouse_drag_flag = 0;
    tty.mouse_drag_update = MouseDragUpdate::Off;
    tty.mouse_drag_release = MouseDragRelease::Off;
    tty.mouse_scrolling_flag = 0;
    tty.mouse_slider_mpos = -1;
    tty.mouse_last_pane = -1;
    tty.mouse_last_modifiers = -1;
}

pub fn tty_send_requests(tty: &mut tty) {
    if !tty.flags.intersects(tty_flags::TTY_STARTED) {
        return;
    }

    if tty.term().flags.intersects(term_flags::TERM_VT100LIKE) {
        if !tty.flags.intersects(tty_flags::TTY_HAVEDA2) {
            tty_puts_(tty, b"\x1b[>c");
        }
        if !tty.flags.intersects(tty_flags::TTY_HAVEXDA) {
            tty_puts_(tty, b"\x1b[>q");
        }
        if !tty.flags.intersects(tty_flags::TTY_HAVESYNC) {
            tty_puts_(tty, b"\x1b[?2026$p");
        }
        if !tty.flags.intersects(tty_flags::TTY_HAVEPROGRAMSTATUS) {
            tty_puts_(tty, b"\x1b]7501;?\x1b\\");
        }
        if cfg!(feature = "images")
            && tty.term().flag(tty_code_code::TTYC_XT) != 0
            && !tty.flags.intersects(tty_flags::TTY_HAVEKITTYGRAPHICS)
        {
            tty_puts_(tty, TTY_KITTY_GRAPHICS_QUERY);
        } else {
            // No query is sent, so no reply comes.
            tty.flags |= tty_flags::TTY_HAVEKITTYGRAPHICS;
        }
        tty_puts_(tty, b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
        tty.flags |= tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG;
        // Primary DA marks the end of the startup requests: its reply says that no other reply
        // comes.
        if !tty.flags.intersects(tty_flags::TTY_HAVEDA) {
            tty_puts_(tty, b"\x1b[c");
        }
    } else {
        tty.flags |= TTY_ALL_REQUEST_FLAGS;
    }
    tty.last_requests = libc::time(null_mut());
}

pub fn tty_repeat_requests(tty: &mut tty, force: bool) {
    let t = libc::time(null_mut());
    let n = t.wrapping_sub(tty.last_requests) as u32;

    if !tty.flags.intersects(tty_flags::TTY_STARTED) {
        return;
    }

    if !force && n <= TTY_REQUEST_LIMIT as u32 {
        log_debug!(
            "{}: not repeating requests ({} seconds)",
            tty.client_name(),
            n
        );
        return;
    }
    log_debug!(
        "{}: {}repeating requests ({} seconds)",
        tty.client_name(),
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

/// Stop the tty of a client: its terminal gets back its mode and its stop codes.
pub fn tty_stop_tty(c: &mut client) {
    let tty = &mut c.tty;
    let fd = c.fd.as_deref().map(std::os::fd::AsFd::as_fd);
    if !tty.flags.intersects(tty_flags::TTY_STARTED) {
        return;
    }
    tty.flags &= !tty_flags::TTY_STARTED;

    let reset_pointer = tty.pointer.take().is_some();

    tty.start_timer.del();
    tty.clipboard_timer.del();
    tty.flags &= !(TTY_WINSIZE_FLAGS | tty_flags::TTY_WINSZAPPLY);
    tty.program_status_last = None;

    tty.timer.del();
    tty.flags &= !(tty_flags::TTY_BLOCK | tty_flags::TTY_GRACE);

    if let Some(event_in) = &tty.event_in {
        event_in.del();
    }
    if let Some(event_out) = &tty.event_out {
        event_out.del();
    }

    // Be flexible about error handling and try not kill the server just
    // because the fd is invalid. Things like ssh -t can easily leave us
    // with a dead tty.
    let Some(fd) = fd else {
        return;
    };
    let Ok(ws) = sys::tiocgwinsz(fd) else {
        return;
    };
    if sys::tcsetattr(fd, libc::TCSANOW, &tty.tio).is_err() {
        return;
    }
    if tty.term().flags.intersects(term_flags::TERM_PROGRAMSTATUS) {
        tty_raw(fd, b"\x1b]7501;state=clear\x1b\\");
    }

    // A sync can be open while a redraw is deferred: without its end the terminal stays frozen.
    if tty.flags.intersects(tty_flags::TTY_SYNCING) {
        tty.flags &= !tty_flags::TTY_SYNCING;
        if tty.has(tty_code_code::TTYC_SYNC) {
            tty_raw(fd, &tty.term().string_i(tty_code_code::TTYC_SYNC, 2));
        }
    }
    tty_raw(
        fd,
        &tty.term()
            .string_ii(tty_code_code::TTYC_CSR, 0, ws.ws_row as i32 - 1),
    );
    if tty.acs_needed() {
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_RMACS));
    }
    tty_raw(fd, tty.term().string(tty_code_code::TTYC_SGR0));
    tty_raw(fd, tty.term().string(tty_code_code::TTYC_RMKX));
    if options_global_number("clear-on-attach") != 0 {
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_CLEAR));
    }
    if tty.cstyle != screen_cursor_style::SCREEN_CURSOR_DEFAULT {
        if tty.has(tty_code_code::TTYC_SE) {
            tty_raw(fd, tty.term().string(tty_code_code::TTYC_SE));
        } else if tty.has(tty_code_code::TTYC_SS) {
            tty_raw(fd, &tty.term().string_i(tty_code_code::TTYC_SS, 0));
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
    if reset_pointer {
        tty_raw(fd, &tty.term().string_s(tty_code_code::TTYC_SPT, b""));
    }
    if tty.has(tty_code_code::TTYC_DSBP) {
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSBP));
    }

    tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSESC));
    tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSFCS));
    tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSEKS));

    #[cfg(feature = "images")]
    crate::image_draw::image_tty_free(tty);

    if tty_use_margin(tty) {
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_DSMG));
    }
    if options_global_number("clear-on-attach") != 0 {
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_RMCUP));
    } else {
        tty_raw(fd, tty.term().string(tty_code_code::TTYC_CLEAR));
    }

    if tty.term().flags.intersects(term_flags::TERM_VT100LIKE) {
        tty_raw(fd, b"\x1b[?2031l");
    }

    let _ = sys::setblocking(fd, true);
}

/// Close the tty of a client: stop it, and drop its events, buffers, terminal and keys.
pub fn tty_close(c: &mut client) {
    c.tty.key_timer.del();
    tty_stop_tty(c);

    let tty = &mut c.tty;
    tty.flags &= !tty_flags::TTY_HAVEPROGRAMSTATUS;
    if tty.flags.intersects(tty_flags::TTY_OPENED) {
        #[cfg(feature = "images")]
        crate::image_draw::image_tty_free(tty);

        tty.in_ = None;
        tty.event_in = None;
        tty.out = None;
        tty.event_out = None;

        if let Some(term) = tty.term.take() {
            tty_term_drop(term);
        }
        tty_keys_free(tty);

        tty.flags &= !tty_flags::TTY_OPENED;
    }
}

/// Close the tty of a client, and drop its timers.
pub fn tty_free(c: &mut client) {
    tty_close(c);

    let tty = &mut c.tty;
    #[cfg(feature = "images")]
    crate::image_draw::image_tty_free(tty);
    // Drop the timers: each frees its event.
    tty.key_timer = Timer::new();
    tty.start_timer = Timer::new();
    tty.clipboard_timer = Timer::new();
    tty.timer = Timer::new();
}

/// Apply the features of a client to its terminal, and redraw the client if the terminal got a new
/// feature. The client is in the table
/// and has an open terminal. This calls no server code: the client is not looked up by its ID, and
/// the redraw is the flags that `server_redraw_client` sets.
pub fn tty_update_features(c: &mut client) {
    let term = c.tty.term.as_deref_mut().expect("the tty has no terminal");
    let changed = tty_apply_client_features(
        c.term_features & !c.term_nofeatures,
        &mut c.flags,
        &mut c.tty.utf8,
        term,
    );
    if changed {
        tty_term_apply_overrides(
            term,
            &tty_option_strings("terminal-overrides"),
            &options_global_string("default-terminal"),
        );
    }
    // The image backend can change with the features.
    #[cfg(feature = "images")]
    let changed = crate::image_draw::image_tty_update(&mut c.tty) || changed;

    let tty = &mut c.tty;
    if tty_use_margin(tty) {
        tty_putcode(tty, tty_code_code::TTYC_ENMG);
    }
    if options_global_number("extended-keys") != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENEKS);
    }
    if options_global_number("focus-events") != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENFCS);
    }
    tty_putcode(tty, tty_code_code::TTYC_ENESC);

    // Features might have changed since the first draw during attach. For
    // example, this happens when DA responses are received.
    if changed {
        c.flags |= CLIENT_ALLREDRAWFLAGS;
        tty_invalidate(&mut c.tty);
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

pub fn tty_putcode(tty: &mut tty, code: tty_code_code) {
    // The capability string is in the terminal, and the output is in the tty: they are two
    // parts of the tty, but the borrow checker sees one. The terminal is out of the tty for the
    // call, and `tty_puts_` does not read it (it changes the output, the counters and the events).
    let term = tty.term.take().expect("the tty has no terminal");
    tty_puts_(tty, term.string(code));
    tty.term = Some(term);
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
        && tty.cx.wrapping_add(1) >= tty.sx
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
                tty.cy = tty.cy.wrapping_add(1);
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

/// The bytes with no C1 control in UTF-8 (U+0080 to U+009F: 0xc2, then 0x80 to 0x9f). A terminal
/// can run such a character as the start of an escape sequence, and a pane can print it. Its width
/// is 0, so the cursor stays right.
pub fn without_c1(buf: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    // Most text has no 0xc2: this is the fast way out.
    if !buf.contains(&0xc2) {
        return buf.into();
    }
    let c1 = |w: &[u8]| w[0] == 0xc2 && matches!(w[1], 0x80..=0x9f);
    let mut out = Vec::with_capacity(buf.len());
    let mut rest = buf;
    while let Some(at) = rest.windows(2).position(c1) {
        out.extend_from_slice(&rest[..at]);
        rest = &rest[at + 2..];
    }
    out.extend_from_slice(rest);
    out.into()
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

    tty_add(tty, &without_c1(buf));
    // The position can be unknown (`u32::MAX`): C `u_int` sums wrap.
    if tty.cx.wrapping_add(width) > tty.sx {
        tty.cx = tty.cx.wrapping_add(width) - tty.sx;
        if tty.cx <= tty.sx {
            tty.cy = tty.cy.wrapping_add(1);
        } else {
            tty.cx = u32::MAX;
            tty.cy = u32::MAX;
        }
    } else {
        tty.cx = tty.cx.wrapping_add(width);
    }
}

/// Set the title of the terminal to the bytes `title`.
pub fn tty_set_title(tty: &mut tty, title: &[u8]) {
    if !tty.has(tty_code_code::TTYC_TSL) || !tty.has(tty_code_code::TTYC_FSL) {
        return;
    }

    tty_putcode(tty, tty_code_code::TTYC_TSL);
    tty_puts_(tty, &without_c1(title));
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}

/// Set the progress bar of the terminal.
pub fn tty_set_progress_bar(tty: &mut tty, pb: progress_bar) {
    if tty.has(tty_code_code::TTYC_SPB) {
        tty_putcode_ii(tty, tty_code_code::TTYC_SPB, pb.state as i32, pb.progress);
    }
}

/// Give the terminal the program status (OSC 7501), if it takes one and does not have it yet.
pub fn tty_set_program_status(tty: &mut tty, status: Option<&program_status>) {
    if !tty.flags.intersects(tty_flags::TTY_STARTED)
        || tty.flags.intersects(tty_flags::TTY_BLOCK)
        || !tty.term().flags.intersects(term_flags::TERM_PROGRAMSTATUS)
    {
        return;
    }

    let mut frame = b"\x1b]7501;state=".to_vec();
    match status {
        None => frame.extend_from_slice(b"clear"),
        Some(status) => {
            frame.extend_from_slice(status.state.as_bytes());
            for (key, value) in [(":kind=", &status.kind), (":app=", &status.name)] {
                if let Some(value) = value {
                    frame.extend_from_slice(key.as_bytes());
                    frame.extend_from_slice(value.as_bytes());
                }
            }
            if let Some(message) = &status.message {
                frame.extend_from_slice(b":msg=");
                frame.extend_from_slice(&b64_ntop(message.as_bytes()));
            }
        }
    }
    frame.extend_from_slice(b"\x1b\\");

    if tty.program_status_last.as_ref() != Some(&frame) {
        tty_puts_(tty, &without_c1(&frame));
        tty.program_status_last = Some(frame);
    }
}

/// Set the path of the terminal to the bytes `path`.
pub fn tty_set_path(tty: &mut tty, path: &[u8]) {
    if !tty.has(tty_code_code::TTYC_SWD) || !tty.has(tty_code_code::TTYC_FSL) {
        return;
    }

    tty_putcode(tty, tty_code_code::TTYC_SWD);
    tty_puts_(tty, &without_c1(path));
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}

/// Set the shape of the mouse pointer (OSC 22). The name can come from a format, so only
/// letters, digits, - and _ go to the terminal.
pub fn tty_set_pointer(tty: &mut tty, shape: &[u8]) {
    if !tty.has(tty_code_code::TTYC_SPT)
        || shape.is_empty()
        || !shape
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || tty.pointer.as_deref() == Some(shape)
    {
        return;
    }
    tty.pointer = Some(shape.to_vec());
    tty_putcode_s(tty, tty_code_code::TTYC_SPT, shape);
}

/// Give the terminal back its own mouse pointer, if tmux set one.
pub fn tty_reset_pointer(tty: &mut tty) {
    if tty.pointer.is_some() {
        tty_putcode_s(tty, tty_code_code::TTYC_SPT, b"");
        tty.pointer = None;
    }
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

/// Set the mode of the terminal (cursor, mouse) for the screen `s`.
pub fn tty_update_mode(tty: &mut tty, mut mode: mode_flag, s: Option<&screen>) {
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
        // The terminal can lose the pointer shape when its mouse modes change.
        if mode.intersects(ALL_MOUSE_MODES)
            && tty.has(tty_code_code::TTYC_SPT)
            && let Some(shape) = tty.pointer.take()
        {
            tty_putcode_s(tty, tty_code_code::TTYC_SPT, &shape);
            tty.pointer = Some(shape);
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

    // One space goes as a character: at the last cell of a terminal without automargin, the
    // cursor then stays where the terminal has it.
    if n == 1 {
        tty_putc(tty, b' ');
        return;
    }

    while n > SIZEOF_S as u32 {
        tty_putn(tty, &S, SIZEOF_S as u32);
        n -= SIZEOF_S as u32;
    }
    if n != 0 {
        tty_putn(tty, &S[..n as usize], n);
    }
}

/// What offset should this window be drawn at? The flag (the window is bigger than the client),
/// the offset and the size of the area that the client shows.
pub fn tty_window_offset(tty: &tty) -> (i32, u32, u32, u32, u32) {
    (tty.oflag, tty.oox, tty.ooy, tty.osx, tty.osy)
}

/// What the offset of a client depends on. The sizes of the window area are the terminal less the
/// sidebar and the status lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OffsetInput {
    tty_sx: u32,
    tty_sy: u32,
    sidebar: u32,
    lines: u32,
    /// The window that the client shows, and its size.
    window: WindowId,
    wsx: u32,
    wsy: u32,
    /// The pan of the client (`refresh-client -L -R -U -D`).
    pan_window: Option<WindowId>,
    pan_ox: u32,
    pan_oy: u32,
    /// The cursor of the active pane in the window, or none if the screen that the pane shows has
    /// no cursor.
    cursor: Option<(u32, u32)>,
}

/// What the offset of a client is: the flag (the window is bigger than the client), the offset
/// and the size of the area that the client shows, and the pan that the client keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offset {
    flag: i32,
    ox: u32,
    oy: u32,
    sx: u32,
    sy: u32,
    pan_window: Option<WindowId>,
    pan_ox: u32,
    pan_oy: u32,
}

/// What offset should this window be drawn at? The same sums as the C code, with the same wraps.
fn tty_window_offset1(i: &OffsetInput) -> Offset {
    // The window area: the terminal less the side status line, the sidebar and the status lines.
    let tsx = i.tty_sx.saturating_sub(i.sidebar);
    let mut out = Offset {
        flag: 0,
        ox: 0,
        oy: 0,
        sx: i.wsx,
        sy: i.wsy,
        pan_window: i.pan_window,
        pan_ox: i.pan_ox,
        pan_oy: i.pan_oy,
    };

    if tsx >= i.wsx && i.tty_sy - i.lines >= i.wsy {
        out.pan_window = None;
        return out;
    }

    out.flag = 1;
    out.sx = tsx;
    out.sy = i.tty_sy - i.lines;

    if i.pan_window == Some(i.window) {
        if out.sx >= i.wsx {
            out.pan_ox = 0;
        } else if out.pan_ox + out.sx > i.wsx {
            out.pan_ox = i.wsx - out.sx;
        }
        out.ox = out.pan_ox;
        if out.sy >= i.wsy {
            out.pan_oy = 0;
        } else if out.pan_oy + out.sy > i.wsy {
            out.pan_oy = i.wsy - out.sy;
        }
        out.oy = out.pan_oy;
        return out;
    }

    if let Some((cx, cy)) = i.cursor {
        out.ox = if cx < out.sx {
            0
        } else if cx > i.wsx - out.sx {
            i.wsx - out.sx
        } else {
            cx - out.sx / 2
        };

        out.oy = if cy < out.sy {
            0
        } else if cy > i.wsy - out.sy {
            i.wsy - out.sy
        } else {
            (cy - out.sy).wrapping_add(1)
        };
    }

    out.pan_window = None;
    out
}

/// The cursor of a pane at `xoff`,`yoff` in its window that shows the screen `s`: none if the
/// screen has no cursor.
fn pane_cursor(s: &screen, xoff: i32, yoff: i32) -> Option<(u32, u32)> {
    s.mode.intersects(mode_flag::MODE_CURSOR).then(|| {
        (
            (xoff as u32).wrapping_add(s.cx),
            (yoff as u32).wrapping_add(s.cy),
        )
    })
}

/// What the offset of a client depends on, read from the tables, and the offset it has now (the
/// offset and the size). None if the client has no terminal, or no window or active pane to show.
/// Each table is read in a scope of its own: no table is in a scope when this returns.
fn offset_input(cid: ClientId) -> Option<(OffsetInput, (u32, u32, u32, u32))> {
    let (terminal, tty_sx, tty_sy, sidebar, lines, pan_window, pan_ox, pan_oy, old) =
        with_state(|st| {
            st.clients.with_any(cid, |c| {
                (
                    c.flags.intersects(client_flag::TERMINAL),
                    c.tty.sx,
                    c.tty.sy,
                    status_window_taken(c),
                    status_line_size_in(st, c),
                    c.pan_window,
                    c.pan_ox,
                    c.pan_oy,
                    (c.tty.oox, c.tty.ooy, c.tty.osx, c.tty.osy),
                )
            })
        })?;
    if !terminal {
        return None;
    }
    let window = client_window(cid)?;
    let (wsx, wsy, active) =
        with_state(|st| st.windows.with_any(window, |w| (w.sx, w.sy, w.active_id)))?;
    let cursor = with_state(|st| {
        st.panes.with_any(active?, |wp| {
            let (xoff, yoff) = (wp.xoff, wp.yoff);
            // A pane whose mode is gone shows its base screen.
            window_pane_with_shown_screen(wp, |s| pane_cursor(s, xoff, yoff))
                .unwrap_or_else(|| pane_cursor(&wp.base, xoff, yoff))
        })
    })?;
    let input = OffsetInput {
        tty_sx,
        tty_sy,
        sidebar,
        lines,
        window,
        wsx,
        wsy,
        pan_window,
        pan_ox,
        pan_oy,
        cursor,
    };
    Some((input, old))
}

/// Update stored offsets for a window and redraw if necessary.
pub fn tty_update_window_offset(w: WindowId) {
    for c in all_client_ids() {
        if client_window(c) == Some(w) {
            tty_update_client_offset(c);
        }
    }
}

/// Update stored offsets for a client and redraw if necessary. No table is in a scope when this
/// runs: it reads the client, its session, its window and the active pane, each in a scope of its
/// own, and then writes the client.
pub fn tty_update_client_offset(cid: ClientId) {
    let Some((input, old)) = offset_input(cid) else {
        return;
    };
    let out = tty_window_offset1(&input);
    let new = (out.ox, out.oy, out.sx, out.sy);

    with_state(|st| {
        st.clients.with_mut_any(cid, |c| {
            c.tty.oflag = out.flag;
            c.pan_window = out.pan_window;
            c.pan_ox = out.pan_ox;
            c.pan_oy = out.pan_oy;
            if new == old {
                return;
            }

            log_debug!(
                "{}: {} offset has changed ({},{} {}x{} -> {},{} {}x{})",
                "tty_update_client_offset",
                _b(client_name_of(&c.name)),
                old.0,
                old.1,
                old.2,
                old.3,
                new.0,
                new.1,
                new.2,
                new.3,
            );

            (c.tty.oox, c.tty.ooy, c.tty.osx, c.tty.osy) = new;
            c.flags |= client_flag::REDRAWWINDOW | client_flag::REDRAWSTATUS;
        })
    });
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
pub fn tty_redraw_region(c: &mut client, ctx: &tty_ctx, s: &screen) {
    // If region is large, schedule a redraw.
    // In most cases this is likely to be followed by some more scrolling.
    if tty_large_region(&c.tty, ctx) || ctx.flags.intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED) {
        log_debug!(
            "tty_redraw_region: {} large region redraw",
            c.tty.client_name()
        );
        ctx.target
            .redraw(ctx.orupper, (ctx.orlower + 1).saturating_sub(ctx.orupper));
        return;
    }

    log_debug!(
        "tty_redraw_region: {} small region redraw ({}-{})",
        c.tty.client_name(),
        ctx.orupper,
        ctx.orlower
    );
    for i in ctx.orupper..=ctx.orlower {
        tty_draw_pane(&mut c.tty, ctx, s, i);
    }
}

/// Is this position visible in the pane?
#[expect(clippy::needless_bool)]
pub fn tty_is_visible(_tty: &tty, ctx: &tty_ctx, px: u32, py: u32, nx: u32, ny: u32) -> bool {
    // A pane can start left of or above the window: the sums wrap, as the u_int of C.
    let xoff = ctx.rxoff.wrapping_add(px);
    let yoff = ctx.ryoff.wrapping_add(py);

    if !ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER) {
        true
    } else if xoff.wrapping_add(nx) <= ctx.wox
        || xoff >= ctx.wox + ctx.wsx
        || yoff.wrapping_add(ny) <= ctx.woy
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
    *ry = ctx.yoff.wrapping_add(py).wrapping_sub(ctx.woy);
    // The columns of the sidebar: xoff is a column of the terminal, rxoff one of the window.
    let left = ctx.xoff.wrapping_sub(ctx.rxoff);

    if xoff >= ctx.wox as i32 && xend <= ctx.wox + ctx.wsx {
        // All visible.
        *i = 0;
        *x = ctx.xoff.wrapping_add(px).wrapping_sub(ctx.wox);
        *rx = nx;
    } else if xoff < ctx.wox as i32 && xend > ctx.wox + ctx.wsx {
        // Both left and right not visible. xoff is signed: the difference wraps as in C.
        *i = ctx.wox.wrapping_sub(xoff as u32);
        *x = left;
        *rx = ctx.wsx;
    } else if xoff < ctx.wox as i32 {
        // Left not visible.
        *i = ctx.wox.wrapping_sub(xoff as u32);
        *x = left;
        *rx = nx.wrapping_sub(*i);
    } else {
        // Right not visible.
        *i = 0;
        *x = ctx.xoff.wrapping_add(px).wrapping_sub(ctx.wox);
        *rx = ctx.wsx.wrapping_sub((*x).wrapping_sub(left));
    }
    if *rx > nx {
        panic!("tty_clamp_line: x too big, {} > {}", *rx, nx);
    }

    true
}

/// Clear a line with the style of the cell `gc`: with an erase sequence if it keeps the style
/// (only the background), else with spaces. `wrapped` is set for the start of a line that the
/// terminal has wrapped to.
pub fn tty_clear_line(
    tty: &mut tty,
    gc: &grid_cell,
    style_ctx: &tty_style_ctx,
    py: u32,
    px: u32,
    nx: u32,
    wrapped: bool,
) {
    // Nothing to clear.
    if nx == 0 {
        return;
    }

    tty_attributes(tty, gc, Some(style_ctx));

    // Erase sequences preserve the background but discard other styles.
    if !wrapped
        && nx >= 10
        && tty.cell.attr.is_empty()
        && tty.cell.link == 0
        && !tty_fake_bce(tty, &style_ctx.defaults, gc.bg as u32)
    {
        // Off the end of the line, use EL if available.
        if px.saturating_add(nx) >= tty.sx && tty.has(tty_code_code::TTYC_EL) {
            tty_cursor(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }

        // At the start of the line, use EL1.
        if px == 0 && tty.has(tty_code_code::TTYC_EL1) {
            tty_cursor(tty, px + nx - 1, py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }

        // Section of line. Use ECH if possible.
        if tty.has(tty_code_code::TTYC_ECH) {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as i32);
            return;
        }
    }

    // Couldn't use an escape sequence, use spaces.
    if px != 0 || !wrapped {
        tty_cursor(tty, px, py);
    }
    tty_repeat_space(tty, nx);
}

/// The blank cell of an erase with the background `bg`.
fn tty_blank_cell(bg: u32) -> grid_cell {
    grid_cell {
        bg: bg as i32,
        ..GRID_DEFAULT_CELL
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
        tty_clear_line(tty, &tty_blank_cell(bg), &ctx.style_ctx, ry, x, rx, false);
    }
}

/// Clamp area position to visible part of pane.
pub fn tty_clamp_area(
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
    let (Some(columns), Some(rows)) = (
        tty_clamp_axis(ctx.rxoff, px, nx, ctx.wox, ctx.wsx),
        tty_clamp_axis(ctx.ryoff, py, ny, ctx.woy, ctx.wsy),
    ) else {
        return false;
    };

    // ctx.xoff is a column of the terminal and ctx.rxoff one of the window: the difference is
    // the columns left of the window area. In the same way for the status lines above it.
    (*i, *x, *rx) = columns;
    *x = x.wrapping_add(ctx.xoff.wrapping_sub(ctx.rxoff));
    (*j, *y, *ry) = rows;
    *y = y.wrapping_add(ctx.yoff.wrapping_sub(ctx.ryoff));

    true
}

/// The visible part of one side of an area of a pane: `n` cells from `p` of a pane at `off` (a
/// signed number: a pane can start before the window), in a view of `ws` cells from `wo`. It
/// gives the cells to skip, the position in the view and the length, or None if nothing shows.
fn tty_clamp_axis(off: u32, p: u32, n: u32, wo: u32, ws: u32) -> Option<(u32, u32, u32)> {
    let start = i64::from(off.wrapping_add(p) as i32);
    let first = start.max(i64::from(wo));
    let last = (start + i64::from(n)).min(i64::from(wo) + i64::from(ws));
    (first < last).then(|| {
        (
            (first - start) as u32,
            (first - i64::from(wo)) as u32,
            (last - first) as u32,
        )
    })
}

/// Clear an area, adjusting to visible part of pane.
pub fn tty_clear_area(tty: &mut tty, ctx: &tty_ctx, py: u32, ny: u32, px: u32, nx: u32, bg: u32) {
    use std::io::Write;

    let defaults = &ctx.style_ctx.defaults;
    const SIZEOF_TMP: usize = 64;
    let mut tmp: [u8; SIZEOF_TMP] = [0; SIZEOF_TMP];

    // log_debug("%s: %s, %u,%u at %u,%u", __func__, (*c).name, nx, ny, px, py);

    // Nothing to clear.
    if nx == 0 || ny == 0 {
        return;
    }

    // If BCE is available, can try to clear as a region.
    if !tty_fake_bce(tty, defaults, bg) {
        // Use ED if clearing off the bottom of the terminal.
        if px == 0 && px + nx >= tty.sx && py + ny >= tty.sy && tty.has(tty_code_code::TTYC_ED) {
            tty_cursor(tty, 0, py);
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
            tty_margin_off(tty);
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
    let blank = tty_blank_cell(bg);
    for yy in py..(py + ny) {
        tty_clear_line(tty, &blank, &ctx.style_ctx, yy, px, nx, false);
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
        ctx, px, py, nx, ny, &mut i, &mut j, &mut x, &mut y, &mut rx, &mut ry,
    ) {
        tty_clear_area(tty, ctx, y, ry, x, rx, bg);
    }
}

pub fn tty_draw_pane(tty: &mut tty, ctx: &tty_ctx, s: &screen, py: u32) {
    let nx = ctx.sx;
    let mut i: u32 = 0;
    let mut x: u32 = 0;
    let mut rx: u32 = 0;
    let mut ry: u32 = 0;

    // log_debug("%s: %s %u", __func__, (*tty.client).name, py);

    if !ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER) {
        tty_draw_line(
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
        tty_draw_line(tty, s, i, py, rx, x, ry, Some(&ctx.style_ctx));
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
    if c != -1 && gc.data.width == 1 {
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

/// Update context for client (the image commands of a pane). The pane is read in the table of
/// panes and the session of the client in the table of sessions: the client that is given is
/// borrowed by the caller, so no client is looked up.
#[cfg(feature = "images")]
fn tty_image_set_client(id: PaneId, ttyctx: &mut tty_ctx, c: &client) -> i32 {
    let Some((window, has_layout, yoff)) = with_state(|st| {
        st.panes
            .with_any(id, |wp| (wp.window_id, wp.layout_cell.is_some(), wp.yoff))
    }) else {
        return 0;
    };
    if client_session_id(c)
        .and_then(session_curw)
        .and_then(winlink_window)
        != window
    {
        return 0;
    }
    if !has_layout {
        return 0;
    }

    // Set the properties relevant to the current client.
    let (bigger, wox, woy, wsx, wsy) = tty_window_offset(&c.tty);
    (ttyctx.wox, ttyctx.woy, ttyctx.wsx, ttyctx.wsy) = (wox, woy, wsx, wsy);
    if bigger != 0 {
        ttyctx.flags |= tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
    } else {
        ttyctx.flags &= !tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
    }

    ttyctx.xoff = ttyctx.rxoff.wrapping_add(status_window_left(c));

    ttyctx.yoff = yoff as u32;
    ttyctx.ryoff = yoff as u32;
    let (at_line, lines) = with_state(|st| (status_at_line_in(st, c), status_line_size_in(st, c)));
    if at_line == 0 {
        ttyctx.yoff += lines;
    }

    1
}

/// The image `n` of the screen that a pane shows, with the region of the screen and the place of
/// the pane: none if there is no such image or no pane. The pane is read in a scope of its own.
#[cfg(feature = "images")]
fn pane_image(pid: PaneId, n: usize) -> Option<(ImageId, u32, u32, i32, u32, u32)> {
    with_state(|st| {
        st.panes.with_any(pid, |wp| {
            let pick = |s: &screen| {
                s.images
                    .as_deref()
                    .and_then(|list| list.get(n))
                    .map(|&id| (id, s.rlower, s.rupper))
            };
            // A pane whose mode is gone shows its base screen.
            let (id, rlower, rupper) =
                window_pane_with_shown_screen(wp, pick).unwrap_or_else(|| pick(&wp.base))?;
            Some((id, rlower, rupper, wp.xoff, wp.sx, wp.sy))
        })
    })
    .flatten()
}

/// Draw the images of a pane to a client (the images are part of the content of the pane).
#[cfg(feature = "images")]
pub fn tty_draw_images(cid: ClientId, pid: PaneId) {
    use crate::server_state::with_images;

    let mut n = 0;
    // Drawing an image does not change the list; an ID that the store does not know is no image.
    while let Some((id, rlower, rupper, xoff, sx, sy)) = pane_image(pid, n) {
        n += 1;
        let Some((px, py)) = with_images(|st| st.get(id).map(|im| (im.px, im.py))) else {
            continue;
        };
        // Set the client independent properties.
        let mut ttyctx = tty_ctx {
            ocx: px,
            ocy: py,

            orlower: rlower,
            orupper: rupper,

            xoff: xoff as u32,
            rxoff: xoff as u32,
            sx,
            sy,

            data: tty_ctx_data::Image(id),
            target: TtyTarget::PaneImage(pid),
            flags: tty_ctx_flags::TTY_CTX_INVISIBLE_PANES,
            ..tty_ctx::default()
        };
        let src = tty_src {
            s: None,
            cell: None,
            bytes: &[],
            clip: None,
        };
        // The client is borrowed for its own command, as in the walk of a write.
        with_state(|st| {
            st.clients.with_mut_any(cid, |c| {
                tty_write_one(tty_cmd_sixelimage, c, &mut ttyctx, &src);
            })
        });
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
    tty.sync_offset = tty.out_len();

    if tty.has(tty_code_code::TTYC_SYNC) {
        // log_debug("%s sync start", (*tty.client).name);
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 1);
    }
}

pub fn tty_sync_end(tty: &mut tty) {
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

pub fn tty_client_ready(ctx: &tty_ctx, c: &client) -> bool {
    if c.session.is_none() || c.tty.term.is_none() {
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
    /// Draw the lines `py` to `py + ny` of the object again (what a command does when it cannot
    /// draw only a part). Nothing happens if the object is gone. The pane and its window are read
    /// in their tables, so neither may be in a scope of its table when this runs.
    pub fn redraw(self, py: u32, ny: u32) {
        match self {
            TtyTarget::None => {}
            TtyTarget::Pane(id) => screen_write_damage_lines(id, py, ny),
            TtyTarget::PanePending(id) => screen_write_collect_redraw_lines(id, py, ny),
            #[cfg(feature = "images")]
            TtyTarget::PaneImage(_) => {}
        }
    }

    /// Fit the context to the client: 1 if the client shows the object (the context is set for
    /// it), 0 if it does not (or the object is gone), -1 to stop the walk over the clients. The
    /// client has a session (`tty_client_ready` checked it).
    fn set_client(self, ctx: &mut tty_ctx, c: &client) -> i32 {
        match self {
            TtyTarget::None => 0,
            TtyTarget::Pane(id) | TtyTarget::PanePending(id) => screen_write_set_client(id, ctx, c),
            #[cfg(feature = "images")]
            TtyTarget::PaneImage(id) => tty_image_set_client(id, ctx, c),
        }
    }
}

/// Write a command to each client that shows the object of the context.
///
/// The walk borrows the table of clients for the whole walk and each client for the time of its own
/// command. So nothing that runs for a client may read or change that client by its ID, and nothing
/// may add, close or remove a client. What runs in the walk, and what it reads:
/// - `tty_client_ready`, `tty_window_offset`, `sidebar_width`, `status_at_line` and
///   `status_line_size`: the client that they get, the table of sessions and the options;
/// - `screen_write_set_client` and `tty_image_set_client`: the client that they get, the tables of
///   sessions, winlinks, windows and panes (so no pane may be in a scope of its table when a write
///   runs);
/// - `TtyTarget::redraw`: the pane in the table of panes;
/// - the commands (`tty_cmd_*`): the client that they get, the options, and the stores of
///   hyperlinks and images.
pub fn tty_write(cmdfn: tty_cmd_fn, ctx: &mut tty_ctx, src: &tty_src<'_>) {
    let target = ctx.target;
    if matches!(target, TtyTarget::None) {
        return;
    }

    // One borrow of the table for the whole walk, not one per step: this runs for each drawn cell.
    for_each_client_mut(|c| {
        if !tty_client_ready(ctx, c) {
            return ControlFlow::Continue(());
        }
        let state = target.set_client(ctx, c);
        if state == -1 {
            return ControlFlow::Break(());
        }
        if state != 0 {
            cmdfn(c, ctx, src);
        }
        ControlFlow::Continue(())
    });
}

/// Only write to the incoming tty instead of every client.
#[cfg(feature = "images")]
pub fn tty_write_one(cmdfn: tty_cmd_fn, c: &mut client, ctx: &mut tty_ctx, src: &tty_src<'_>) {
    let state = ctx.target.set_client(ctx, c);
    if state == 1 {
        cmdfn(c, ctx, src);
    }
}

pub fn tty_cmd_insertcharacter(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, ctx.bg)
        || (!tty.has(tty_code_code::TTYC_ICH) && !tty.has(tty_code_code::TTYC_ICH1))
    {
        tty_draw_pane(tty, ctx, src.screen(), ctx.ocy);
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

pub fn tty_cmd_deletecharacter(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, ctx.bg)
        || (!tty.has(tty_code_code::TTYC_DCH) && !tty.has(tty_code_code::TTYC_DCH1))
    {
        tty_draw_pane(tty, ctx, src.screen(), ctx.ocy);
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

pub fn tty_cmd_clearcharacter(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_clear_pane_line(tty, ctx, ctx.ocy, ctx.ocx, ctx.data.n(), ctx.bg);
}

pub fn tty_cmd_insertline(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, ctx.bg)
        || !tty.has(tty_code_code::TTYC_CSR)
        || !tty.has(tty_code_code::TTYC_IL1)
        || ctx.sx == 1
        || ctx.sy == 1
    {
        tty_redraw_region(c, ctx, src.screen());
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_off(tty);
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

pub fn tty_cmd_deleteline(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, ctx.bg)
        || !tty.has(tty_code_code::TTYC_CSR)
        || !tty.has(tty_code_code::TTYC_DL1)
        || ctx.sx == 1
        || ctx.sy == 1
    {
        tty_redraw_region(c, ctx, src.screen());
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_off(tty);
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

pub fn tty_cmd_reverseindex(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.ocy != ctx.orupper {
        return;
    }

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, 8)
        || !tty.has(tty_code_code::TTYC_CSR)
        || (!tty.has(tty_code_code::TTYC_RI) && !tty.has(tty_code_code::TTYC_RIN))
        || ctx.sx == 1
        || ctx.sy == 1
    {
        tty_redraw_region(c, ctx, src.screen());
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

pub fn tty_cmd_scrollup(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, 8)
        || !tty.has(tty_code_code::TTYC_CSR)
        || ctx.sx == 1
        || ctx.sy == 1
    {
        tty_redraw_region(c, ctx, src.screen());
        return;
    }

    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    tty_margin_pane(tty, ctx);

    if ctx.data.n() == 1 || !tty.has(tty_code_code::TTYC_INDN) {
        if !tty_use_margin(tty) {
            tty_cursor(tty, 0, tty.rlower);
        } else {
            tty_cursor(tty, tty.rright, tty.rlower);
        }
        for _ in 0..ctx.data.n() {
            tty_putc(tty, b'\n');
        }
    } else {
        if tty.cy == u32::MAX {
            tty_cursor(tty, 0, 0);
        } else {
            tty_cursor(tty, 0, tty.cy);
        }
        tty_putcode_i(tty, tty_code_code::TTYC_INDN, ctx.data.n() as i32);
    }
}

pub fn tty_cmd_scrolldown(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER)
        || (!tty_full_width(tty, ctx) && !tty_use_margin(tty))
        || tty_fake_bce(tty, &ctx.style_ctx.defaults, 8)
        || !tty.has(tty_code_code::TTYC_CSR)
        || (!tty.has(tty_code_code::TTYC_RI) && !tty.has(tty_code_code::TTYC_RIN))
        || ctx.sx == 1
        || ctx.sy == 1
    {
        tty_redraw_region(c, ctx, src.screen());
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

pub fn tty_cmd_clearendofscreen(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off(tty);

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

pub fn tty_cmd_clearstartofscreen(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off(tty);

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

pub fn tty_cmd_clearscreen(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
    let tty = &mut c.tty;
    tty_default_attributes(tty, ctx.bg, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off(tty);

    let px = 0;
    let nx = ctx.sx;
    let py = 0;
    let ny = ctx.sy;

    tty_clear_pane_area(tty, ctx, py, ny, px, nx, ctx.bg);
}

pub fn tty_cmd_alignmenttest(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
    let tty = &mut c.tty;

    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_WINDOW_BIGGER) {
        ctx.target.redraw(0, ctx.sy);
        return;
    }

    tty_attributes(tty, &GRID_DEFAULT_CELL, Some(&ctx.style_ctx));

    tty_region_pane(tty, ctx, 0, ctx.sy - 1);
    tty_margin_off(tty);

    for j in 0..ctx.sy {
        tty_cursor_pane(tty, ctx, 0, j);
        for _ in 0..ctx.sx {
            tty_putc(tty, b'E');
        }
    }
}

pub fn tty_cmd_cell(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;
    let gcp = src.cell();

    if !tty_is_visible(tty, ctx, ctx.ocx, ctx.ocy, 1, 1) {
        return;
    }

    if ctx.xoff + ctx.ocx - ctx.wox > tty.sx - 1
        && ctx.ocy == ctx.orlower
        && tty_full_width(tty, ctx)
    {
        tty_region_pane(tty, ctx, ctx.orupper, ctx.orlower);
    }

    tty_margin_off(tty);
    // A forced-wide cell: only the position of the cursor of the terminal is unknown. The rest
    // of its state (the mouse modes) stays.
    let unknown_cursor = ctx.flags.intersects(tty_ctx_flags::TTY_CTX_CELL_INVALIDATE);
    if unknown_cursor {
        (tty.cx, tty.cy) = (u32::MAX, u32::MAX);
    }
    tty_cursor_pane_unless_wrap(tty, ctx, ctx.ocx, ctx.ocy);

    tty_cell(tty, gcp, Some(&ctx.style_ctx));

    if unknown_cursor {
        (tty.cx, tty.cy) = (u32::MAX, u32::MAX);
    }
}

pub fn tty_cmd_cells(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;
    // The cells of one line: the length is the number of cells.
    let cells = src.bytes;
    let n = cells.len() as u32;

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
            tty_draw_pane(tty, ctx, src.screen(), ctx.ocy);
        } else {
            ctx.target.redraw(ctx.ocy, 1);
        }
        return;
    }

    tty_margin_off(tty);
    tty_cursor_pane_unless_wrap(tty, ctx, ctx.ocx, ctx.ocy);
    tty_attributes(tty, src.cell(), Some(&ctx.style_ctx));
    tty_putn(tty, cells, n);
}

/// Redraw a line of `ctx.data.n()` cells of the pane from `ocx,ocy` as a line, the cells that are
/// on the client.
pub fn tty_cmd_redrawline(c: &mut client, ctx: &tty_ctx, src: &tty_src<'_>) {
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
        tty_draw_line(
            tty,
            src.screen(),
            ctx.ocx + i,
            ctx.ocy,
            rx,
            x,
            ry,
            Some(&ctx.style_ctx),
        );
    }
}

pub fn tty_cmd_setselection(c: &mut client, _ctx: &tty_ctx, src: &tty_src<'_>) {
    tty_set_selection_(&mut c.tty, src.clip, src.bytes);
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

pub fn tty_cmd_rawstring(c: &mut client, _ctx: &tty_ctx, src: &tty_src<'_>) {
    let tty = &mut c.tty;
    tty.flags |= tty_flags::TTY_NOBLOCK;
    tty_add(tty, src.bytes);
    tty_invalidate(tty);
}

#[cfg(feature = "images")]
pub fn tty_cmd_sixelimage(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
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
        ctx, cx, cy, sx, sy, &mut i, &mut j, &mut x, &mut y, &mut rx, &mut ry,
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
        tty_region_off(tty);
        tty_margin_off(tty);
        tty_cursor(tty, x, y);

        tty.flags |= tty_flags::TTY_NOBLOCK;
        tty_add(tty, &data);
        tty_invalidate(tty);
    }
}

pub fn tty_cmd_syncstart(c: &mut client, ctx: &tty_ctx, _src: &tty_src<'_>) {
    if ctx.flags.intersects(tty_ctx_flags::TTY_CTX_SYNC) {
        tty_sync_start(&mut c.tty);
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

pub fn tty_reset(tty: &mut tty) {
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

pub fn tty_invalidate(tty: &mut tty) {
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
        tty_update_mode(tty, mode_flag::MODE_CURSOR, None);

        tty_cursor(tty, 0, 0);
        tty_region_off(tty);
        tty_margin_off(tty);
    } else {
        tty.mode = mode_flag::MODE_CURSOR;
    }
}

/// Turn off margin.
pub fn tty_region_off(tty: &mut tty) {
    tty_region(tty, 0, tty.sy - 1);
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
            tty_cursor(tty, 0, 0);
        } else {
            tty_cursor(tty, 0, tty.cy);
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
pub fn tty_margin_off(tty: &mut tty) {
    tty_margin(tty, 0, tty.sx - 1);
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
    tty_cursor(tty, ctx.xoff + cx - ctx.wox, ctx.yoff + cy - ctx.woy);
}

// Move cursor to absolute position.

pub fn tty_cursor(tty: &mut tty, mut cx: u32, cy: u32) {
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
            &without_c1(link.uri.to_bytes()),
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
    let default_style_ctx;
    let style_ctx = match style_ctx {
        Some(style_ctx) => style_ctx,
        None => {
            default_style_ctx = tty_style_ctx {
                defaults: GRID_DEFAULT_CELL,
                palette: None,
                dim: 0,
                hyperlinks: None,
            };
            &default_style_ctx
        }
    };
    let palette = style_ctx.palette.as_ref();

    // Copy cell and update default colours.
    let mut gc2 = *gc;
    if !gc.flags.intersects(grid_flag::NOPALETTE) {
        if gc2.fg == 8 {
            gc2.fg = style_ctx.defaults.fg;
        }
        if gc2.bg == 8 {
            gc2.bg = style_ctx.defaults.bg;
        }
        // With bold as bright, the palette gives the bright entry, before the dimming.
        let mut fg = gc2.fg;
        if fg < 8
            && gc2.attr.intersects(grid_attr::GRID_ATTR_BRIGHT)
            && !tty.has(tty_code_code::TTYC_NOBR)
        {
            fg += 90;
        }
        let mut changed = colour_palette_get(palette, fg);
        if changed != -1 {
            gc2.fg = changed;
        }
        changed = colour_palette_get(palette, gc2.bg);
        if changed != -1 {
            gc2.bg = changed;
        }
        changed = colour_palette_get(palette, gc2.us);
        if changed != -1 {
            gc2.us = changed;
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
    tty_check_ncv(tty, &mut gc2);

    // Use a full reset if a removed attribute has no reset of its own, or the underline colour
    // is now default, or in place of SGR 39 and SGR 22.
    let mut removed = tty.cell.attr & !gc2.attr;
    if !(removed - tty.term().separate_reset).is_empty()
        || (tty.cell.us != gc2.us && gc2.us == 0)
        || (removed.intersects(grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_DIM)
            && !COLOUR_DEFAULT(tty.cell.fg)
            && COLOUR_DEFAULT(gc2.fg)
            && COLOUR_DEFAULT(gc2.bg)
            && COLOUR_DEFAULT(gc2.us)
            && gc2.attr.is_empty()
            && tty.cell.link == 0)
    {
        tty_reset(tty);
    }

    // Set the colours. This may call tty_reset() (so it comes next) and
    // may add to (NOT remove) the desired attributes.
    tty_colours(tty, &gc2);

    // Clear any remaining attributes that are no longer needed.
    removed &= tty.cell.attr;
    if !removed.is_empty() {
        tty_attributes_off(tty, removed);
    }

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
        let italics = tty.term().italics;
        tty_putcode(tty, italics);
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
    if changed.intersects(grid_attr::GRID_ATTR_CHARSET)
        && tty.acs_needed()
        && tty.has(tty_code_code::TTYC_ACSC)
    {
        tty_putcode(tty, tty_code_code::TTYC_SMACS);
    }

    // Set hyperlink if any.
    tty_hyperlink(tty, gc, style_ctx.hyperlinks);

    tty.last_cell = gc2;
}

/// Turn off the attributes `removed` with one SGR sequence. Bold and dim have one reset, and so
/// have the underscores: they all go.
fn tty_attributes_off(tty: &mut tty, mut removed: grid_attr) {
    let mut codes = Vec::with_capacity(8);
    let intensity = grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_DIM;
    if removed.intersects(intensity) {
        codes.push("22");
        removed |= intensity;
    }
    if removed.intersects(GRID_ATTR_ALL_UNDERSCORE) {
        codes.push("24");
        removed |= GRID_ATTR_ALL_UNDERSCORE;
    }
    for (attr, code) in [
        (grid_attr::GRID_ATTR_ITALICS, "23"),
        (grid_attr::GRID_ATTR_BLINK, "25"),
        (grid_attr::GRID_ATTR_REVERSE, "27"),
        (grid_attr::GRID_ATTR_HIDDEN, "28"),
        (grid_attr::GRID_ATTR_STRIKETHROUGH, "29"),
    ] {
        if removed.intersects(attr) {
            codes.push(code);
        }
    }
    tty_puts_(tty, format!("\x1b[{}m", codes.join(";")).as_bytes());
    tty.cell.attr &= !removed;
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
            tty_reset(tty);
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

/// Remove the attributes that the terminal cannot combine with colours (the ncv capability).
fn tty_check_ncv(tty: &tty, gc: &mut grid_cell) {
    if COLOUR_DEFAULT(gc.fg) && COLOUR_DEFAULT(gc.bg) {
        return;
    }

    let n = tty.term().number(tty_code_code::TTYC_NCV);
    for (bit, attr) in [
        (2, GRID_ATTR_ALL_UNDERSCORE),
        (4, grid_attr::GRID_ATTR_REVERSE),
        (8, grid_attr::GRID_ATTR_BLINK),
        (16, grid_attr::GRID_ATTR_DIM),
        (32, grid_attr::GRID_ATTR_BRIGHT),
        (64, grid_attr::GRID_ATTR_HIDDEN),
        (256, grid_attr::GRID_ATTR_CHARSET),
        (32768, grid_attr::GRID_ATTR_ITALICS),
    ] {
        if n & bit != 0 {
            gc.attr.remove(attr);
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
            tty_reset(tty);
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
            break 'save;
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

/// The cell that a pane style starts from: the default cell with the colours of the palette of the
/// pane.
fn tty_window_default_style(palette: (i32, i32)) -> grid_cell {
    let mut gc = GRID_DEFAULT_CELL;
    gc.fg = palette.0;
    gc.bg = palette.1;
    gc
}

/// Work out the cached cells and dim percentages of the pane styles (`window-active-style` and
/// `window-style`) of a pane again. Nothing happens if the pane is gone. The styles expand their
/// formats outside any scope of a table, and the active cell is stored before the other one is
/// worked out, as the C code does.
fn tty_style_changed(wp: PaneId) {
    // log_debug("%%%u: style changed", wp);
    let Some(palette) = with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.flags &= !window_pane_flags::PANE_STYLECHANGED;
            (p.palette.fg, p.palette.bg)
        })
    }) else {
        return;
    };

    let mut ft = FormatTree::new(
        None,
        None,
        (FORMAT_PANE | wp.0) as i32,
        format_flags::FORMAT_NOJOBS,
    );
    ft.defaults(None, None, None, Some(wp));

    let style = |name: &str| {
        let mut gc = tty_window_default_style(palette);
        let sy = options_style(OptionsOwner::Pane(wp), name, Some(ft.tree()))
            .flatten()
            .unwrap_or(STYLE_DEFAULT);
        style_add_style(&mut gc, &sy);
        (gc, sy.dim as u32)
    };

    let (gc, dim) = style("window-active-style");
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.cached_active_gc = gc;
            p.cached_active_dim = dim;
        })
    });

    let (gc, dim) = style("window-style");
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.cached_gc = gc;
            p.cached_dim = dim;
        })
    });
}

/// Get the default colours of a pane: the foreground, the background and the dim percentage of its
/// pane style. It gives none if the pane is gone.
pub fn tty_default_colours(wp: PaneId) -> Option<(i32, i32, u32)> {
    let active = with_state(|st| st.panes.with_any(wp, window_pane::is_active))?;
    tty_default_colours_for(wp, active)
}

/// Like `tty_default_colours`, for a caller that knows if the pane is the active pane of its window
/// (the write of each line of output asks, and finds the window once). It runs outside any scope
/// of a table, as the style of the pane can have changed.
pub fn tty_default_colours_for(wp: PaneId, active: bool) -> Option<(i32, i32, u32)> {
    let unchanged = with_state(|st| {
        st.panes.with_any(wp, |p| {
            (!p.flags.intersects(window_pane_flags::PANE_STYLECHANGED))
                .then(|| tty_cached_colours(p, active))
        })
    })?;
    if unchanged.is_some() {
        return unchanged;
    }
    tty_style_changed(wp);
    with_state(|st| st.panes.with_any(wp, |p| tty_cached_colours(p, active)))
}

/// The cached colours and dim percentage of the pane style: those of the active style if the pane
/// is active and the style sets them.
pub fn tty_cached_colours(p: &window_pane, active: bool) -> (i32, i32, u32) {
    let fg = if active && p.cached_active_gc.fg != 8 {
        p.cached_active_gc.fg
    } else {
        p.cached_gc.fg
    };
    let bg = if active && p.cached_active_gc.bg != 8 {
        p.cached_active_gc.bg
    } else {
        p.cached_gc.bg
    };
    let dim = if active {
        p.cached_active_dim
    } else {
        p.cached_dim
    };
    (fg, bg, dim)
}

pub fn tty_default_attributes(tty: &mut tty, bg: u32, style_ctx: Option<&tty_style_ctx>) {
    let mut gc = GRID_DEFAULT_CELL;
    gc.bg = bg as i32;
    tty_attributes(tty, &gc, style_ctx);
}

/// A command of the tty: it writes what the context and the source say to one client.
pub type tty_cmd_fn = fn(&mut client, &tty_ctx, &tty_src<'_>);

impl<'a> tty_src<'a> {
    /// A source of a write with a screen only (the commands that move cells, lines and cursors).
    pub fn of_screen(s: &'a screen) -> Self {
        Self {
            s: Some(s),
            cell: None,
            bytes: &[],
            clip: None,
        }
    }

    /// The screen of the command.
    pub fn screen(&self) -> &'a screen {
        self.s.expect("the source has no screen")
    }

    /// The cell of a cell command.
    pub fn cell(&self) -> &'a grid_cell {
        self.cell.expect("the source has no cell")
    }
}

pub extern "C-unwind" fn tty_clipboard_query_callback(_fd: i32, _events: i16, data: *mut c_void) {
    with_event_client(data, |c| c.tty.flags &= !tty_flags::TTY_OSC52QUERY);
}

/// Ask the terminal for its clipboard.
pub fn tty_clipboard_query(tty: &mut tty) {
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

/// The strings of the array of a server option, each up to its first NUL.
pub fn tty_option_strings(option: &str) -> Vec<Vec<u8>> {
    options_read(&[OptionsOwner::Server], |sets| {
        sets[0]
            .find_only(option)
            .map_or_else(Vec::new, options_entry::array_strings)
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect()
    })
    .unwrap_or_default()
}

/// The client that a terminal is made for: it gives `tty_term_create` the name, the environment and
/// the features of the client.
struct TermHost<'a>(&'a mut client);

impl TermClient for TermHost<'_> {
    fn name(&self) -> Vec<u8> {
        self.0.name.as_deref().unwrap_or_default().to_vec()
    }

    fn option_strings(&self, option: &str) -> Vec<Vec<u8>> {
        tty_option_strings(option)
    }

    fn default_terminal(&self) -> Vec<u8> {
        options_global_string("default-terminal")
    }

    fn parse_features(&mut self, features: &[u8], sep: &[u8]) {
        tty_parse_features(
            features,
            sep,
            &mut self.0.term_features,
            Some(&mut self.0.term_nofeatures),
        );
    }

    fn colorterm(&self) -> Option<Vec<u8>> {
        self.0
            .environ
            .as_deref()?
            .find(b"COLORTERM")?
            .value()
            .map(<[u8]>::to_vec)
    }

    fn apply_features(&mut self, term: &mut tty_term) -> bool {
        let c = &mut *self.0;
        tty_apply_client_features(
            c.term_features & !c.term_nofeatures,
            &mut c.flags,
            &mut c.tty.utf8,
            term,
        )
    }
}

/// Apply the features `features` of a client to its terminal. True if the terminal gets a new
/// feature. The client shows UTF-8 after the feature "utf8": its flag and the copy of the flag in
/// its tty are set.
fn tty_apply_client_features(
    features: i32,
    flags: &mut client_flag,
    utf8: &mut bool,
    term: &mut tty_term,
) -> bool {
    let applied = tty_apply_features(features, term);
    if applied.utf8 {
        *flags |= client_flag::UTF8;
        *utf8 = true;
    }
    applied.new
}

/// Make the terminal of a client from the name and the capabilities that it sent. The error is the
/// text of the cause: the terminal cannot be used.
pub fn tty_term_for_tty(c: &mut client) -> Result<Box<tty_term>, Vec<u8>> {
    let caps: Vec<Vec<u8>> = c
        .term_caps
        .iter()
        .flat_map(|caps| caps.iter().map(|cap| cap.to_vec()))
        .collect();
    let name = c.term_name.as_deref().unwrap_or_default().to_vec();
    tty_term_create(&mut TermHost(c), &name, &caps)
}

/// Decode the vis(3) escapes of the text (as `strunvis` does, up to the first NUL byte of the
/// text). None if the text does not decode.
pub fn tty_term_unvis(text: &[u8]) -> Option<Vec<u8>> {
    crate::compat::strunvis(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_c1_drops_only_c1_controls() {
        let text = "a\u{7f}\u{a0}\u{e9}\u{4e2d}\u{1f600}".as_bytes();
        assert_eq!(*without_c1(text), *text);
        assert_eq!(*without_c1("\u{80}a\u{9b}\u{9d}b\u{9f}".as_bytes()), *b"ab");
        assert_eq!(*without_c1(b""), *b"");
    }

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
        let mut term = tty_term::blank();
        term.codes[tty_code_code::TTYC_COLORS as usize] = TtyCode::Number(colours);
        let mut t = tty::new();
        t.term = Some(Box::new(term));
        let mut gc = GRID_DEFAULT_CELL;
        gc.flags |= grid_flag::NOPALETTE;
        gc.fg = fg | COLOUR_FLAG_256;
        gc.bg = bg;
        tty_check_fg(&t, None, &mut gc);
        gc.fg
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
        // The terminal has no code, so no code is written.
        let term = tty_term::blank();
        let mut t = tty::new();
        t.term = Some(Box::new(term));
        t.cell = GRID_DEFAULT_CELL;
        t.cell.attr = grid_attr::GRID_ATTR_BRIGHT;
        t.cell.fg = old;
        let mut gc = GRID_DEFAULT_CELL;
        gc.fg = new;
        tty_colours_fg(&mut t, &gc);
        t.cell.attr.intersects(grid_attr::GRID_ATTR_BRIGHT)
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

    /// The cursor position can be unknown (`u32::MAX`, after `tty_invalidate`): C adds to it and
    /// wraps.
    #[test]
    fn text_at_an_unknown_cursor_position_wraps_the_column() {
        let mut t = tty::new();
        t.term = Some(Box::new(tty_term::blank()));
        (t.sx, t.sy, t.cx, t.cy) = (80, 24, u32::MAX, u32::MAX);
        tty_putn(&mut t, b"ab", 2);
        assert_eq!((t.cx, t.cy), (1, u32::MAX));
    }

    /// A new tty has the state that all zero bytes had: the numbers are 0, the flags are off, and
    /// nothing is set.
    #[test]
    fn a_new_tty_is_blank() {
        let t = tty::new();
        assert!(t.name.is_none() && t.term.is_none());
        assert!(t.event_in.is_none() && t.in_.is_none() && t.event_out.is_none());
        assert!(t.out.is_none() && t.key_tree.is_none());
        assert!(!t.utf8);
        assert!(t.theme == client_theme::THEME_UNKNOWN);
        assert_eq!(t.theme_colours, [0; COLOUR_THEME_COUNT]);
        assert_eq!((t.total_discarded, t.discarded, t.written), (0, 0, 0));
        assert_eq!(
            (t.sx, t.sy, t.xpixel, t.ypixel, t.cx, t.cy),
            (0, 0, 0, 0, 0, 0)
        );
        assert_eq!((t.oflag, t.oox, t.ooy, t.osx, t.osy), (0, 0, 0, 0, 0));
        assert_eq!((t.rlower, t.rupper, t.rleft, t.rright), (0, 0, 0, 0));
        assert_eq!((t.ccolour, t.fg, t.bg), (0, 0, 0));
        assert!(t.cstyle == screen_cursor_style::SCREEN_CURSOR_DEFAULT);
        assert!(t.mode.is_empty() && t.flags.is_empty());
        assert_eq!(t.last_requests, 0);
        assert_eq!((t.mouse_last_x, t.mouse_last_y, t.mouse_last_b), (0, 0, 0));
        assert_eq!((t.mouse_drag_flag, t.mouse_drag_status), (0, 0));
        assert_eq!((t.mouse_drag_x, t.mouse_drag_y), (0, 0));
        assert_eq!((t.mouse_scrolling_flag, t.mouse_slider_mpos), (0, 0));
        assert_eq!(t.mouse_last_pane, 0);
        assert!(t.mouse_drag_update == MouseDragUpdate::Off);
        assert!(t.mouse_drag_release == MouseDragRelease::Off);
        assert_eq!(
            (t.tio.c_iflag, t.tio.c_oflag, t.tio.c_cflag, t.tio.c_lflag),
            (0, 0, 0, 0)
        );
        assert!(t.tio.c_cc.iter().all(|&b| b == 0));
        assert!(t.cell.attr.is_empty() && t.last_cell.attr.is_empty());
        assert_eq!((t.cell.fg, t.cell.bg, t.cell.us), (0, 0, 0));
        for timer in [&t.start_timer, &t.clipboard_timer, &t.timer, &t.key_timer] {
            assert!(!timer.initialized());
        }
    }

    /// The set-up of the tty of a client whose descriptor is a terminal (the slave side of a new
    /// pseudo terminal, as a client has; it needs no process): the tty is reset, but the theme,
    /// the theme colours and the count of lost bytes stay, and the tty takes a copy of the name.
    #[test]
    fn the_set_up_of_a_tty_keeps_the_fields_that_the_client_had_before() {
        // macOS does not take the master side of a pseudo terminal as a terminal.
        let (_master, slave) = crate::sys::openpty();
        let mut c = client::new(1);
        c.name = Some(Box::from(&b"client-1"[..]));
        c.fd = Some(Box::new(slave));
        // The size of a new client, and what the set-up must not reset.
        assert_eq!((c.tty.sx, c.tty.sy), (80, 24));
        assert!(c.tty.theme == client_theme::THEME_UNKNOWN);
        assert_eq!(c.tty.theme_colours, [8; COLOUR_THEME_COUNT]);
        c.tty.theme = client_theme::THEME_DARK;
        c.tty.theme_colours[3] = 5;
        c.tty.total_discarded = 7;
        c.tty.written = 9;
        c.tty.utf8 = true;

        assert!(tty_init(&mut c).is_ok());

        assert!(c.tty.theme == client_theme::THEME_DARK);
        assert_eq!(c.tty.theme_colours[3], 5);
        assert_eq!(c.tty.total_discarded, 7);
        assert_eq!(c.tty.name.as_deref(), Some(&b"client-1"[..]));
        // The rest is reset, as the C code zeroes the tty and then sets the defaults.
        assert_eq!((c.tty.sx, c.tty.sy), (0, 0));
        assert_eq!(c.tty.written, 0);
        assert!(!c.tty.utf8);
        assert_eq!((c.tty.ccolour, c.tty.fg, c.tty.bg), (-1, -1, -1));
        assert_eq!(c.tty.mouse_last_pane, -1);
        assert!(c.tty.cstyle == screen_cursor_style::SCREEN_CURSOR_DEFAULT);
    }

    /// A pane that starts 5 cells left of a window that is bigger than the client: the sums wrap
    /// as in C. A run that starts left of the window is not drawn, one from column 0 is.
    #[test]
    fn a_line_of_a_pane_left_of_the_window_is_clamped() {
        let ctx = tty_ctx {
            flags: tty_ctx_flags::TTY_CTX_WINDOW_BIGGER,
            rxoff: -5_i32 as u32,
            xoff: -5_i32 as u32,
            wsx: 40,
            wsy: 10,
            ..tty_ctx::default()
        };
        let (mut i, mut x, mut rx, mut ry) = (0, 0, 0, 0);
        let c = client::new(1);
        let mut clamp =
            |px, n| tty_clamp_line(&c.tty, &ctx, px, 0, n, &mut i, &mut x, &mut rx, &mut ry);
        assert!(!clamp(0, 20));
        assert!(clamp(5, 15));
        assert_eq!((i, x, rx, ry), (0, 0, 15, 0));
    }

    /// An area that starts inside the window has the numbers of the four cases that C has for
    /// each side; one that starts before the window shows its visible part.
    #[test]
    fn an_area_of_a_pane_is_clamped_to_the_view() {
        // (skip, position, length) of C for an area from `start` of `n` cells.
        fn c_form(start: u32, n: u32, wo: u32, ws: u32) -> (u32, u32, u32) {
            if start >= wo && start + n <= wo + ws {
                (0, start - wo, n)
            } else if start < wo && start + n > wo + ws {
                (wo - start, 0, ws)
            } else if start < wo {
                (wo - start, 0, n - (wo - start))
            } else {
                (0, start - wo, ws - (start - wo))
            }
        }
        for (wo, ws) in [(0, 40), (7, 20)] {
            for start in 0..60 {
                for n in 1..50 {
                    let visible = start + n > wo && start < wo + ws;
                    assert_eq!(
                        tty_clamp_axis(start, 0, n, wo, ws),
                        visible.then(|| c_form(start, n, wo, ws)),
                        "{start} {n} {wo} {ws}"
                    );
                }
            }
        }
        // A pane at -5: the sums wrap.
        let off = -5_i32 as u32;
        assert_eq!(tty_clamp_axis(off, 0, 10, 0, 40), Some((5, 0, 5)));
        assert_eq!(tty_clamp_axis(off, 2, 10, 0, 40), Some((3, 0, 7)));
        assert_eq!(tty_clamp_axis(off, 0, 60, 0, 40), Some((5, 0, 40)));
        assert_eq!(tty_clamp_axis(off, 0, 5, 0, 40), None);

        // The sidebar and the status lines are before the window area on the terminal.
        let ctx = tty_ctx {
            rxoff: off,
            xoff: (-5_i32 + 26) as u32,
            ryoff: 3,
            yoff: 4,
            wsx: 40,
            wsy: 10,
            ..tty_ctx::default()
        };
        let [mut i, mut j, mut x, mut y, mut rx, mut ry] = [0; 6];
        assert!(tty_clamp_area(
            &ctx, 0, 0, 10, 20, &mut i, &mut j, &mut x, &mut y, &mut rx, &mut ry,
        ));
        assert_eq!((i, j, x, y, rx, ry), (5, 0, 26, 4, 5, 7));
    }

    /// A tty that stops while a synchronized update is open (a redraw is deferred) ends the update:
    /// else the terminal does not show what comes after the client.
    #[test]
    fn a_tty_that_stops_ends_an_open_synchronized_update() {
        use std::io::Read;

        crate::options_::options_ensure_global_defaults();
        let (master, slave) = crate::sys::openpty();
        let mut c = client::new(1);
        c.fd = Some(Box::new(slave));
        assert!(tty_init(&mut c).is_ok());
        let mut term = tty_term::blank();
        tty_term_apply(
            &mut term,
            b"Sync=\\E[?2026%?%p1%{1}%-%tl%eh%;",
            true,
            term_flags::empty(),
        );
        c.tty.term = Some(Box::new(term));
        c.tty.flags |= tty_flags::TTY_STARTED | tty_flags::TTY_SYNCING;

        tty_stop_tty(&mut c);
        assert!(!c.tty.flags.intersects(tty_flags::TTY_SYNCING));

        // The mark ends the read when nothing else was written.
        tty_raw(std::os::fd::AsFd::as_fd(c.fd.as_deref().unwrap()), b"MARK");
        let mut master = std::fs::File::from(master);
        let mut got = Vec::new();
        while !got.ends_with(b"MARK") {
            let mut byte = [0];
            master.read_exact(&mut byte).unwrap();
            got.push(byte[0]);
        }
        assert_eq!(got, b"\x1b[?2026lMARK");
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
    fn a_client_is_redrawn_only_when_its_terminal_gets_a_feature() {
        options_ensure_global_defaults();
        let mut c = client::new(1);
        c.tty.term = Some(Box::new(tty_term::blank()));
        let mut update = |features| {
            c.term_features = features;
            c.flags &= !CLIENT_ALLREDRAWFLAGS;
            tty_update_features(&mut c);
            c.flags.intersects(CLIENT_ALLREDRAWFLAGS)
        };
        assert!(update(1));
        assert!(!update(1));
        assert!(update(3));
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

    /// A client in the table of this thread that a write reaches: it has a session ID (no session
    /// has it) and a terminal. `drop_all` takes it out.
    fn ready_client(id: u64) -> ClientId {
        let mut c = client::new(id);
        // The reference of the server.
        c.references = 1;
        c.session = Some(SessionId(900));
        c.tty.term = Some(Box::new(tty_term::blank()));
        with_state(|st| st.clients.insert(ClientId(id), c, 0));
        ClientId(id)
    }

    /// The global server options of this thread, which a new screen reads (the options are per
    /// thread, and each test runs in its own thread).
    fn server_options() {
        options_ensure_global_defaults();
    }

    /// Take the clients of the test out of the table.
    fn drop_all(clients: &[ClientId]) {
        for &id in clients {
            drop(with_state(|st| st.clients.remove(id)));
        }
    }

    thread_local! {
        /// The clients that `note_cmd` ran for, in order.
        static WROTE: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// A command of a write that notes its client, and reads the other client by its ID: the
    /// others are not borrowed by the walk.
    fn note_cmd(c: &mut client, _ctx: &tty_ctx, _src: &tty_src<'_>) {
        WROTE.with_borrow_mut(|wrote| wrote.push(c.id));
        let other = ClientId(if c.id == 1 { 2 } else { 1 });
        assert!(with_client(other, |_| ()).is_some());
    }

    const NO_SRC: tty_src<'static> = tty_src {
        s: None,
        cell: None,
        bytes: &[],
        clip: None,
    };

    /// A context for `target`, as `tty_ctx::default` makes it (a count of 0, no flags).
    fn ctx_for(target: TtyTarget) -> tty_ctx {
        tty_ctx {
            target,
            ..tty_ctx::default()
        }
    }

    fn wrote() -> Vec<u64> {
        WROTE.with_borrow(Clone::clone)
    }

    #[test]
    fn a_write_to_a_pane_that_is_gone_reaches_no_client() {
        let (a, b) = (ready_client(1), ready_client(2));
        let mut ctx = ctx_for(TtyTarget::Pane(PaneId(77)));
        WROTE.with_borrow_mut(Vec::clear);
        tty_write(note_cmd, &mut ctx, &NO_SRC);
        assert!(wrote().is_empty());
        drop_all(&[a, b]);
    }

    /// A pane in the table of this thread: it is in a window that has no other pane, and it has no
    /// cell in a layout and no images.
    fn zero_pane() -> PaneId {
        server_options();
        let window = window_create_id(80, 24, 0, 0);
        window_pane_create_id(window, 80, 24, 0).expect("the window is there")
    }

    /// A client of 30x9 on a window of 80x24, whose cursor is at `cursor`, with no sidebar and no
    /// status line.
    fn offset_input_at(cursor: Option<(u32, u32)>) -> OffsetInput {
        OffsetInput {
            tty_sx: 30,
            tty_sy: 9,
            sidebar: 0,
            lines: 0,
            window: WindowId(3),
            wsx: 80,
            wsy: 24,
            pan_window: None,
            pan_ox: 0,
            pan_oy: 0,
            cursor,
        }
    }

    #[test]
    fn a_window_that_fits_has_no_offset_and_ends_the_pan() {
        let mut i = offset_input_at(Some((5, 5)));
        i.tty_sx = 80;
        i.tty_sy = 25;
        i.lines = 1;
        i.pan_window = Some(WindowId(3));
        i.pan_ox = 7;
        let out = tty_window_offset1(&i);
        assert_eq!(
            (out.flag, out.ox, out.oy, out.sx, out.sy),
            (0, 0, 0, 80, 24)
        );
        assert_eq!(out.pan_window, None);
        // The window area is the terminal less the sidebar: with 4 columns taken it does not fit.
        i.sidebar = 4;
        let out = tty_window_offset1(&i);
        assert_eq!((out.flag, out.sx, out.sy), (1, 76, 24));
    }

    #[test]
    fn the_offset_follows_the_cursor() {
        let at = |cx, cy| {
            let out = tty_window_offset1(&offset_input_at(Some((cx, cy))));
            (out.flag, out.ox, out.oy, out.sx, out.sy)
        };
        // Near the left and top edges the area starts at the edge.
        assert_eq!(at(5, 3), (1, 0, 0, 30, 9));
        // In the middle the column is centred, and the row is the one after the cursor less the
        // height (as in C).
        assert_eq!(at(40, 12), (1, 25, 4, 30, 9));
        // At the right and bottom edges the area ends at the edge of the window.
        assert_eq!(at(70, 20), (1, 50, 15, 30, 9));
    }

    #[test]
    fn a_screen_with_no_cursor_has_offset_zero_and_a_window_that_does_not_fit_has_flag_one() {
        let out = tty_window_offset1(&offset_input_at(None));
        assert_eq!((out.flag, out.ox, out.oy, out.sx, out.sy), (1, 0, 0, 30, 9));
    }

    #[test]
    fn a_pan_of_the_window_is_kept_and_clamped() {
        let mut i = offset_input_at(Some((70, 20)));
        i.pan_window = Some(WindowId(3));
        i.pan_ox = 7;
        i.pan_oy = 2;
        let out = tty_window_offset1(&i);
        // The pan wins over the cursor and stays.
        assert_eq!((out.flag, out.ox, out.oy), (1, 7, 2));
        assert_eq!(out.pan_window, Some(WindowId(3)));
        // A pan past the edge is brought back to the edge: 80 - 30 and 24 - 9.
        i.pan_ox = 60;
        i.pan_oy = 20;
        let out = tty_window_offset1(&i);
        assert_eq!((out.ox, out.oy, out.pan_ox, out.pan_oy), (50, 15, 50, 15));
        // The pan of another window does not count, and it ends.
        i.pan_window = Some(WindowId(4));
        let out = tty_window_offset1(&i);
        assert_eq!((out.ox, out.oy), (50, 15));
        assert_eq!(out.pan_window, None);
    }

    #[test]
    fn an_update_of_a_client_with_no_window_changes_nothing() {
        let a = ready_client(1);
        // No status lines: with a status line and no session the size is a global option.
        with_state(|st| {
            st.clients.with_mut(a, |c| {
                c.flags |= client_flag::TERMINAL | client_flag::STATUSOFF;
            })
        });
        // The session of the client is not in the table, so it shows no window.
        tty_update_client_offset(a);
        tty_update_window_offset(WindowId(3));
        assert_eq!(
            with_client(a, |c| (
                c.tty.oflag,
                c.flags.intersects(client_flag::REDRAWWINDOW)
            )),
            Some((0, false))
        );
        drop_all(&[a]);
    }

    #[test]
    #[should_panic(expected = "already mutably borrowed")]
    fn an_update_of_the_client_that_the_walk_holds_panics() {
        let a = ready_client(1);
        // The update reads the client by its ID: in the walk it is the one that is borrowed.
        for_each_client_mut(|_| {
            tty_update_client_offset(a);
            ControlFlow::Continue(())
        });
    }

    #[cfg(feature = "images")]
    #[test]
    fn the_images_of_a_pane_or_a_client_that_is_gone_are_not_drawn() {
        let a = ready_client(1);
        let pane = zero_pane();
        // No pane, no client, and a pane with no images: nothing is written and nothing panics.
        tty_draw_images(a, PaneId(77));
        tty_draw_images(ClientId(77), pane);
        tty_draw_images(a, pane);
        assert!(pane_image(pane, 0).is_none());
        assert!(pane_image(PaneId(77), 0).is_none());
        drop_all(&[a]);
        drop(with_state(|st| st.panes.remove(pane)));
    }

    #[cfg(feature = "images")]
    #[test]
    fn an_image_command_is_not_set_for_a_pane_that_is_gone_or_has_no_layout() {
        let a = ready_client(1);
        let pane = zero_pane();
        let mut ctx = ctx_for(TtyTarget::PaneImage(pane));
        // The pane that is gone is not shown, and the zero pane has no cell in a layout.
        with_state(|st| {
            st.clients.with_mut(a, |c| {
                assert_eq!(tty_image_set_client(PaneId(77), &mut ctx, c), 0);
                assert_eq!(tty_image_set_client(pane, &mut ctx, c), 0);
            })
        });
        // The write walk gives the same answer for the target.
        WROTE.with_borrow_mut(Vec::clear);
        tty_write_one_for_test(&mut ctx, a);
        assert!(wrote().is_empty());
        drop_all(&[a]);
        drop(with_state(|st| st.panes.remove(pane)));
    }

    /// `tty_write_one` for the client `cid`, with the command that notes its client.
    #[cfg(feature = "images")]
    fn tty_write_one_for_test(ctx: &mut tty_ctx, cid: ClientId) {
        with_state(|st| {
            st.clients
                .with_mut(cid, |c| tty_write_one(note_cmd_alone, c, ctx, &NO_SRC))
        });
    }

    /// A command that notes its client and reads no other client.
    #[cfg(feature = "images")]
    fn note_cmd_alone(c: &mut client, _ctx: &tty_ctx, _src: &tty_src<'_>) {
        WROTE.with_borrow_mut(|wrote| wrote.push(c.id));
    }

    #[test]
    fn a_redraw_of_lines_is_damage_of_the_window_in_the_walk() {
        let pane = zero_pane();
        let a = ready_client(1);
        let w = pane_window_id(pane).expect("the pane is in a window");
        let damage = || with_state(|st| st.windows.with_any(w, |win| win.damage.clone()));
        assert_eq!(damage(), Some(Vec::new()));
        // In the walk the client is borrowed and the pane is in another table.
        for_each_client_mut(|_| {
            TtyTarget::Pane(pane).redraw(3, 2);
            ControlFlow::Continue(())
        });
        let lines = redraw_damage {
            x: 0,
            y: 3,
            sx: 80,
            sy: 2,
        };
        assert_eq!(damage(), Some(vec![lines]));
        // A pane that is gone damages nothing, and there is no panic.
        TtyTarget::Pane(PaneId(99)).redraw(0, 24);
        assert_eq!(damage(), Some(vec![lines]));
        drop_all(&[a]);
        drop(with_state(|st| st.panes.remove(pane)));
    }
}
