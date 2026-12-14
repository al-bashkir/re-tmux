#![allow(clippy::transmute_ptr_to_ptr)]
#![allow(non_upper_case_globals)]
#![allow(unused)]
#![expect(unsafe_code, reason = "not converted yet")]

use std::{
    ffi::{c_int, c_short, c_void},
    option::Option,
    ptr::NonNull,
};

use ::libc::timeval;

/// Add formatted text to a buffer (`evbuffer_add_printf`).
///
/// # Safety
///
/// `buf` must point to a live `evbuffer`, and no other code may use it during the call.
#[expect(clippy::disallowed_methods)]
pub unsafe fn evbuffer_add_vprintf(buf: *mut evbuffer, args: std::fmt::Arguments) -> i32 {
    let s = args.to_string(); // TODO this is doing unecessary allocating and freeing
    // SAFETY: the caller guarantees that `buf` is a live evbuffer. `s` is valid for `s.len()`
    // bytes, and `evbuffer_add` copies them.
    unsafe { evbuffer_add(buf, s.as_ptr().cast(), s.len()) }
}

pub const EVLOOP_NO_EXIT_ON_EMPTY: i32 = 0x04;
pub const EVLOOP_NONBLOCK: i32 = 0x02;
pub const EVLOOP_ONCE: i32 = 0x01;

/// What a bufferevent error callback gets for an error (`BEV_EVENT_ERROR`).
pub const EVBUFFER_ERROR: i16 = 0x20;
pub const EV_CLOSED: i16 = 0x80;
pub const EV_ET: i16 = 0x20;
pub const EV_FINALIZE: i16 = 0x40;
pub const EV_PERSIST: i16 = 0x10;
pub const EV_READ: i16 = 0x02;
pub const EV_SIGNAL: i16 = 0x08;
pub const EV_TIMEOUT: i16 = 0x01;
pub const EV_WRITE: i16 = 0x04;

/// The event base of the process, which `event_init` made. The process keeps it for its whole life,
/// so there is no free.
pub struct EventBase(NonNull<event_base>);

impl EventBase {
    /// Make the event base (`event_init`), or none if libevent cannot. libevent reads the
    /// environment when it makes the base: the caller sets the variables that it needs first, so
    /// this is for the start of the process, before a thread starts (it stops with a panic after
    /// that).
    pub fn new() -> Option<EventBase> {
        crate::sys::assert_one_thread("EventBase::new");
        // SAFETY: event_init has no argument. No thread was started (the check above), so no
        // other thread changes the environment that it reads.
        NonNull::new(unsafe { event_init() }).map(EventBase)
    }

    /// Make the base work in a new process after a `fork` (`event_reinit`). The result is false if
    /// libevent cannot. Like `new`, it stops with a panic if a thread was started: libevent does
    /// not lock its base.
    pub fn reinit(&self) -> bool {
        crate::sys::assert_one_thread("EventBase::reinit");
        // SAFETY: the base is the one that `event_init` made, and it lives for the process. No
        // thread was started (the check above), so nothing else uses the base.
        unsafe { event_reinit(self.0.as_ptr()) == 0 }
    }
}

// /usr/include/event2/event.h

/// Set up a timer event that has no argument (`evtimer_set` with a null argument).
///
/// # Safety
///
/// `ev` must be valid for a write of an `event`, and it must not be pending in an event base. It
/// must not move or be freed until the event is deleted. `cb` must be sound to call from the
/// event loop of the process.
pub unsafe fn evtimer_set_no_args(
    ev: *mut event,
    cb: unsafe extern "C-unwind" fn(_: c_int, _: c_short, _: *mut c_void),
) {
    // SAFETY: the caller guarantees that `ev` is writable and not pending, and that `cb` is sound
    // to call. The argument is null.
    unsafe { event_set(ev, -1, 0, Some(cb), std::ptr::null_mut()) }
}

// #define evtimer_add(ev, tv)		event_add((ev), (tv))
/// Start a timer event (`evtimer_add`).
///
/// # Safety
///
/// `ev` must point to an `event` that was set up and that stays valid and in place while it is
/// pending. `tv` must be null or valid for a read of a `timeval`.
pub unsafe fn evtimer_add(ev: *mut event, tv: *const timeval) -> c_int {
    // SAFETY: the caller guarantees that `ev` is a set up event and `tv` is null or readable.
    unsafe { event_add(ev, tv) }
}

/// Was the event set up (`evtimer_initialized`)?
///
/// # Safety
///
/// `ev` must be valid for a read of an `event`.
pub unsafe fn evtimer_initialized(ev: *mut event) -> bool {
    // SAFETY: the caller guarantees that `ev` is readable.
    unsafe { event_initialized(ev) != 0 }
}

// #define evtimer_pending(ev, tv)		event_pending((ev), EV_TIMEOUT, (tv))
/// Is the timer event pending (`evtimer_pending`)?
///
/// # Safety
///
/// `ev` must point to an `event` that was set up. `tv` must be null or valid for a write of a
/// `timeval`.
pub unsafe fn evtimer_pending(ev: *const event, tv: *mut libc::timeval) -> c_int {
    // SAFETY: the caller guarantees that `ev` is a set up event and `tv` is null or writable.
    unsafe { event_pending(ev, EV_TIMEOUT, tv) }
}

/// The callback of a libevent timer or one-shot event of an object. It gets an ID in the bits of
/// `arg` (see `id_bits`), looks the object up and does nothing if it is gone.
pub type IdCallback = extern "C-unwind" fn(c_int, c_short, *mut c_void);

/// A libevent timer that owns its event on the heap, so that libevent writes never alias a Rust
/// reference to the object that holds the timer. All zero bytes are a valid empty timer, so a
/// struct made from zero bytes can hold one. The drop deletes the event and frees it. `add` and
/// `del` take `&self`: libevent changes the event on the heap, not the value of the timer.
pub struct Timer {
    ev: Option<NonNull<event>>,
}

impl Timer {
    pub const fn new() -> Self {
        Self { ev: None }
    }

    /// Set the callback and its argument, as `evtimer_set` does. The first call makes the event.
    /// `arg` is opaque to libevent: the callback gets it back as it is. An added timer is deleted
    /// first: libevent must not set an added event (its timer heap would keep the old entry).
    pub fn set(&mut self, cb: IdCallback, arg: *mut c_void) {
        self.del();
        let ev = *self.ev.get_or_insert_with(|| {
            // SAFETY: all zero bytes are a valid event: `event_set` sets it up.
            NonNull::from(Box::leak(unsafe { crate::xmalloc::xcalloc_box::<event>() }))
        });
        // SAFETY: `ev` is the event of this timer, valid until the drop. libevent calls `cb` with
        // the signature it has and does not read `arg`.
        unsafe { event_set(ev.as_ptr(), -1, 0, Some(cb), arg) };
    }

    /// True if `set` was called.
    pub fn initialized(&self) -> bool {
        // SAFETY: `ev` is the event of this timer, valid until the drop.
        self.ev
            .is_some_and(|ev| unsafe { event_initialized(ev.as_ptr()) } != 0)
    }

    /// Add the timer, with a timeout (`evtimer_add`). Gives -1 if `set` was not called.
    pub fn add(&self, tv: Option<&timeval>) -> c_int {
        let Some(ev) = self.ev else {
            return -1;
        };
        // SAFETY: `ev` is the event of this timer, valid until the drop. libevent copies the
        // timeout.
        unsafe { event_add(ev.as_ptr(), tv.map_or(std::ptr::null(), std::ptr::from_ref)) }
    }

    /// Make the callback run at the next pass of the loop with `res` as its events, without a
    /// delay (`event_active`). Nothing happens if `set` was not called.
    pub fn active(&self, res: c_int, ncalls: c_short) {
        if let Some(ev) = self.ev {
            // SAFETY: `ev` is the event of this timer, valid until the drop.
            unsafe { event_active(ev.as_ptr(), res, ncalls) };
        }
    }

    /// Delete the timer if it was set (`evtimer_del`).
    pub fn del(&self) {
        if self.initialized()
            && let Some(ev) = self.ev
        {
            // SAFETY: `ev` is the event of this timer, valid until the drop.
            unsafe { event_del(ev.as_ptr()) };
        }
    }

    /// True if the timer is added and has not fired.
    pub fn pending(&self) -> bool {
        // SAFETY: `ev` is the event of this timer, valid until the drop.
        self.ev.is_some_and(|ev| unsafe {
            event_pending(ev.as_ptr(), EV_TIMEOUT, std::ptr::null_mut()) != 0
        })
    }
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.del();
        if let Some(ev) = self.ev.take() {
            // SAFETY: the event came from `Box::leak` in `set`, and it is deleted: libevent holds
            // no pointer to it any more.
            drop(unsafe { Box::from_raw(ev.as_ptr()) });
        }
    }
}

/// A libevent event for a file descriptor or a signal. It owns its event on the heap (from
/// `event_new`, on the current base of libevent: the one that `event_init` made), so libevent
/// writes never alias a Rust reference. The drop deletes the event and frees it. `add`, `del` and
/// `pending` take `&self`: libevent changes the event on the heap, not the value of this type.
///
/// The callback gets its argument back as it is. The argument is an ID in the bits of the pointer
/// (see `id_bits`), never a pointer to an object (the callback looks the object up and does
/// nothing if it is gone), or null if the callback needs none.
pub struct Event {
    ev: NonNull<event>,
}

impl Event {
    /// An event for the descriptor `fd` that is not added yet. `flags` are `EV_READ`, `EV_WRITE`,
    /// `EV_TIMEOUT` and `EV_PERSIST`. The event does not own the descriptor: the owner keeps it
    /// open while the event is added.
    pub fn new_fd(
        fd: std::os::fd::BorrowedFd<'_>,
        flags: c_short,
        cb: IdCallback,
        bits: *mut c_void,
    ) -> Self {
        use std::os::fd::AsRawFd;
        Self::new(fd.as_raw_fd(), flags, cb, bits)
    }

    /// A persistent event for the signal `sig` that is not added yet (`signal_set`).
    pub fn new_signal(sig: c_int, cb: IdCallback, bits: *mut c_void) -> Self {
        Self::new(sig, EV_SIGNAL | EV_PERSIST, cb, bits)
    }

    fn new(fd: c_int, flags: c_short, cb: IdCallback, bits: *mut c_void) -> Self {
        // SAFETY: a null base is the current base. libevent calls `cb` with the signature it has
        // and does not read `bits`.
        let ev = unsafe { event_new(std::ptr::null_mut(), fd, flags, Some(cb), bits) };
        match NonNull::new(ev) {
            Some(ev) => Self { ev },
            None => crate::log::fatalx("event_new failed"),
        }
    }

    /// Add the event, with a timeout or without one (`event_add`).
    pub fn add(&self, tv: Option<&timeval>) -> c_int {
        // SAFETY: `ev` is the event of this value, valid until the drop. libevent copies the
        // timeout.
        unsafe {
            event_add(
                self.ev.as_ptr(),
                tv.map_or(std::ptr::null(), std::ptr::from_ref),
            )
        }
    }

    /// Delete the event (`event_del`). It can be added again.
    pub fn del(&self) {
        // SAFETY: `ev` is the event of this value, valid until the drop.
        unsafe { event_del(self.ev.as_ptr()) };
    }

    /// True if the event is added for one of `events` (`event_pending`).
    pub fn pending(&self, events: c_short) -> bool {
        // SAFETY: `ev` is the event of this value, valid until the drop.
        unsafe { event_pending(self.ev.as_ptr(), events, std::ptr::null_mut()) != 0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: `ev` came from `event_new` and is not used after this. It is deleted first, so
        // libevent holds no pointer to it when it is freed.
        unsafe {
            event_del(self.ev.as_ptr());
            event_free(self.ev.as_ptr());
        }
    }
}

/// The bytes that an object holds (an evbuffer). It is freed at drop.
pub struct EvBuffer(NonNull<evbuffer>);

impl EvBuffer {
    pub fn new() -> Self {
        // SAFETY: evbuffer_new has no precondition.
        let evb = unsafe { evbuffer_new() };
        match NonNull::new(evb) {
            Some(evb) => Self(evb),
            None => crate::log::fatalx("out of memory"),
        }
    }

    /// Add bytes at the end. False if libevent cannot grow the buffer.
    pub fn add(&mut self, data: &[u8]) -> bool {
        // SAFETY: the buffer is valid, and `data` is valid for its length.
        unsafe { evbuffer_add(self.0.as_ptr(), data.as_ptr().cast(), data.len()) == 0 }
    }

    /// Add text at the end. False if libevent cannot grow the buffer.
    pub fn add_fmt(&mut self, args: std::fmt::Arguments) -> bool {
        // SAFETY: the buffer is valid.
        unsafe { evbuffer_add_vprintf(self.0.as_ptr(), args) == 0 }
    }

    pub fn len(&self) -> usize {
        // SAFETY: the buffer is valid.
        unsafe { EVBUFFER_LENGTH(self.0.as_ptr()) }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes of the buffer. libevent makes them one run first.
    pub fn data(&mut self) -> &[u8] {
        let len = self.len();
        if len == 0 {
            return &[];
        }
        // SAFETY: the buffer is valid. The pullup of the whole buffer gives a pointer to `len`
        // bytes that stay valid until the next change of the buffer (a `&mut self` method).
        unsafe {
            let data = EVBUFFER_DATA(self.0.as_ptr());
            if data.is_null() {
                return &[];
            }
            std::slice::from_raw_parts(data, len)
        }
    }

    /// Remove `len` bytes from the start.
    pub fn drain(&mut self, len: usize) {
        // SAFETY: the buffer is valid.
        unsafe { evbuffer_drain(self.0.as_ptr(), len) };
    }

    /// Read from a descriptor to the end of the buffer (`evbuffer_read`): at most `howmuch` bytes,
    /// or as many as libevent chooses if it is -1. The result is the number of bytes read, 0 at the
    /// end of the file, or -1 for an error (`errno` has the cause).
    pub fn read(&mut self, fd: std::os::fd::BorrowedFd<'_>, howmuch: i32) -> i32 {
        // SAFETY: the buffer is valid, and the descriptor is open while it is borrowed.
        unsafe {
            evbuffer_read(
                self.0.as_ptr(),
                std::os::fd::AsRawFd::as_raw_fd(&fd),
                howmuch,
            )
        }
    }

    /// Write the start of the buffer to a descriptor and remove what was written
    /// (`evbuffer_write`). The result is the number of bytes written, or -1 for an error (`errno`
    /// has the cause).
    pub fn write(&mut self, fd: std::os::fd::BorrowedFd<'_>) -> i32 {
        // SAFETY: the buffer is valid, and the descriptor is open while it is borrowed.
        unsafe { evbuffer_write(self.0.as_ptr(), std::os::fd::AsRawFd::as_raw_fd(&fd)) }
    }

    /// The evbuffer (adapter for the old callbacks that take one).
    pub fn as_ptr(&self) -> *mut evbuffer {
        self.0.as_ptr()
    }
}

impl Default for EvBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for EvBuffer {
    fn drop(&mut self) {
        // SAFETY: the buffer is valid, and nothing uses it after this.
        unsafe { evbuffer_free(self.0.as_ptr()) };
    }
}

/// The callback of a bufferevent when its input has data or its output has drained to the low
/// watermark. The first argument is the bufferevent: it is not used, because the callback looks
/// its object up by the ID in the bits of the second argument (see `id_bits`).
pub type BufferEventDataCb = extern "C-unwind" fn(*mut bufferevent, *mut c_void);

/// The callback of a bufferevent for an error or an end of file, with the same rule for the
/// argument as `BufferEventDataCb`.
pub type BufferEventErrorCb = extern "C-unwind" fn(*mut bufferevent, c_short, *mut c_void);

/// A libevent bufferevent on a file descriptor: it reads the descriptor into an input buffer and
/// writes an output buffer to it. The drop frees it (`bufferevent_free`). It does not own the
/// descriptor: the owner keeps it open until the drop. The callbacks get an ID in the bits of the
/// pointer, never an object pointer.
pub struct BufferEvent {
    bev: NonNull<bufferevent>,
}

impl BufferEvent {
    /// A bufferevent for `fd`, with no event enabled (`bufferevent_new`). A callback that is
    /// `None` is not called.
    pub fn new(
        fd: std::os::fd::BorrowedFd<'_>,
        read: Option<BufferEventDataCb>,
        write: Option<BufferEventDataCb>,
        error: Option<BufferEventErrorCb>,
        bits: *mut c_void,
    ) -> Self {
        use std::os::fd::AsRawFd;
        Self::with_raw_fd(fd.as_raw_fd(), read, write, error, bits)
    }

    /// A bufferevent that has no descriptor (-1, as `bufferevent_new` allows): it keeps what is
    /// written to it, and reads nothing.
    pub fn without_fd(
        read: Option<BufferEventDataCb>,
        write: Option<BufferEventDataCb>,
        error: Option<BufferEventErrorCb>,
        bits: *mut c_void,
    ) -> Self {
        Self::with_raw_fd(-1, read, write, error, bits)
    }

    fn with_raw_fd(
        fd: c_int,
        read: Option<BufferEventDataCb>,
        write: Option<BufferEventDataCb>,
        error: Option<BufferEventErrorCb>,
        bits: *mut c_void,
    ) -> Self {
        // SAFETY: libevent calls the callbacks with the signature they have and does not read
        // `bits`. A safe `extern "C-unwind" fn` is a valid `unsafe extern "C-unwind" fn`. `fd` is
        // an open descriptor of a borrow, or -1.
        let bev = unsafe {
            bufferevent_new(
                fd,
                read.map(|cb| cb as unsafe extern "C-unwind" fn(*mut bufferevent, *mut c_void)),
                write.map(|cb| cb as unsafe extern "C-unwind" fn(*mut bufferevent, *mut c_void)),
                error.map(|cb| {
                    cb as unsafe extern "C-unwind" fn(*mut bufferevent, c_short, *mut c_void)
                }),
                bits,
            )
        };
        match NonNull::new(bev) {
            Some(bev) => Self { bev },
            None => crate::log::fatalx("out of memory"),
        }
    }

    /// Enable `EV_READ`, `EV_WRITE` or both (`bufferevent_enable`).
    pub fn enable(&self, events: c_short) {
        // SAFETY: `bev` is valid until the drop.
        unsafe { bufferevent_enable(self.bev.as_ptr(), events) };
    }

    /// Disable `EV_READ`, `EV_WRITE` or both (`bufferevent_disable`).
    pub fn disable(&self, events: c_short) {
        // SAFETY: `bev` is valid until the drop.
        unsafe { bufferevent_disable(self.bev.as_ptr(), events) };
    }

    /// Set the watermarks for `events` (`bufferevent_setwatermark`).
    pub fn set_watermark(&self, events: c_short, low: usize, high: usize) {
        // SAFETY: `bev` is valid until the drop.
        unsafe { bufferevent_setwatermark(self.bev.as_ptr(), events, low, high) };
    }

    /// Add bytes at the end of the output buffer (`bufferevent_write`). False if libevent cannot
    /// grow the buffer.
    pub fn write(&self, data: &[u8]) -> bool {
        // SAFETY: `bev` is valid until the drop, and `data` is valid for its length.
        unsafe { bufferevent_write(self.bev.as_ptr(), data.as_ptr().cast(), data.len()) == 0 }
    }

    /// The input buffer (`bufferevent_get_input`). It belongs to the bufferevent.
    pub fn input(&self) -> EvBufferRef<'_> {
        // SAFETY: `bev` is valid until the drop.
        EvBufferRef::new(unsafe { bufferevent_get_input(self.bev.as_ptr()) })
    }

    /// The output buffer (`bufferevent_get_output`). It belongs to the bufferevent.
    pub fn output(&self) -> EvBufferRef<'_> {
        // SAFETY: `bev` is valid until the drop.
        EvBufferRef::new(unsafe { bufferevent_get_output(self.bev.as_ptr()) })
    }
}

impl Drop for BufferEvent {
    fn drop(&mut self) {
        // SAFETY: `bev` came from `bufferevent_new`, and nothing uses it after this.
        unsafe { bufferevent_free(self.bev.as_ptr()) };
    }
}

/// An evbuffer that a bufferevent owns. It is valid as long as the bufferevent is not dropped.
pub struct EvBufferRef<'a> {
    evb: NonNull<evbuffer>,
    bev: std::marker::PhantomData<&'a BufferEvent>,
}

impl EvBufferRef<'_> {
    fn new(evb: *mut evbuffer) -> Self {
        match NonNull::new(evb) {
            Some(evb) => Self {
                evb,
                bev: std::marker::PhantomData,
            },
            None => crate::log::fatalx("bufferevent has no buffer"),
        }
    }

    pub fn len(&self) -> usize {
        // SAFETY: the buffer is valid as long as the bufferevent is.
        unsafe { evbuffer_get_length(self.evb.as_ptr()) }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes of the buffer in one piece (`evbuffer_pullup` of all of them). `drain` takes
    /// `&mut self`, so it cannot run while this slice is borrowed.
    pub fn data(&self) -> &[u8] {
        let len = self.len();
        if len == 0 {
            return &[];
        }
        // SAFETY: the pullup makes the first `len` bytes one piece, and they stay where they are
        // until the buffer changes.
        unsafe {
            let ptr = evbuffer_pullup(self.evb.as_ptr(), -1);
            if ptr.is_null() {
                return &[];
            }
            std::slice::from_raw_parts(ptr, len)
        }
    }

    /// Remove `len` bytes from the front of the buffer (`evbuffer_drain`).
    pub fn drain(&mut self, len: usize) {
        // SAFETY: the buffer is valid as long as the bufferevent is. The function drains at most
        // what the buffer has.
        unsafe { evbuffer_drain(self.evb.as_ptr(), len) };
    }

    /// Take the first line off the front of the buffer (`evbuffer_readline`: any run of CR and LF
    /// ends a line). The line has no end of line and stops at its first NUL byte, as a C string
    /// does. `None` if no line is complete.
    pub fn readline(&mut self) -> Option<Vec<u8>> {
        // SAFETY: the buffer is valid as long as the bufferevent is. The line is a new C string:
        // it is copied, then freed with `free`.
        unsafe {
            let line = NonNull::new(evbuffer_readline(self.evb.as_ptr()))?;
            let bytes = std::ffi::CStr::from_ptr(line.as_ptr().cast())
                .to_bytes()
                .to_vec();
            ::libc::free(line.as_ptr().cast());
            Some(bytes)
        }
    }

    /// The evbuffer (adapter for old code that takes one).
    pub fn as_ptr(&self) -> *mut evbuffer {
        self.evb.as_ptr()
    }
}

/// Run `cb` once, at the next loop pass, with an ID in the bits of the argument (`event_once` with
/// no timeout). Nothing is allocated for the argument, so nothing leaks if the callback never
/// runs. The callback looks the object up and does nothing if it is gone.
pub fn event_once_id<K: crate::server_state::IdBits>(cb: IdCallback, id: K) -> c_int {
    // SAFETY: libevent calls `cb` with the signature it has and does not read the argument.
    unsafe {
        event_once(
            -1,
            EV_TIMEOUT,
            Some(cb),
            crate::server_state::id_bits(id),
            std::ptr::null(),
        )
    }
}

/// Run `f` once, at the next loop pass (`event_once` with no timeout). `f` holds what it needs, as
/// an ID: it looks the object up and does nothing if it is gone. If the loop never runs it, `f` is
/// not dropped, as the argument of C is not freed.
pub fn event_once_fn(f: Box<dyn FnOnce()>) -> c_int {
    extern "C-unwind" fn run(_fd: c_int, _events: c_short, arg: *mut c_void) {
        // SAFETY: `arg` comes from `Box::into_raw` in `event_once_fn`, and libevent calls this
        // once for it.
        let f = unsafe { Box::from_raw(arg.cast::<Box<dyn FnOnce()>>()) };
        f();
    }

    let arg = Box::into_raw(Box::new(f)).cast::<c_void>();
    // SAFETY: libevent calls `run` with the signature it has, and gives it `arg` as it is.
    let rc = unsafe { event_once(-1, EV_TIMEOUT, Some(run), arg, std::ptr::null()) };
    if rc != 0 {
        // SAFETY: libevent did not take `arg`, so `run` never gets it.
        drop(unsafe { Box::from_raw(arg.cast::<Box<dyn FnOnce()>>()) });
    }
    rc
}

/// The time of day (`gettimeofday`), or `None` if the system call fails.
pub fn now() -> Option<timeval> {
    let mut tv = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `tv` is valid for a write, and the time zone argument may be null.
    (unsafe { ::libc::gettimeofday(&raw mut tv, std::ptr::null_mut()) } == 0).then_some(tv)
}

/// The bytes of a message that libevent logs: its C string, or "(null)" for null.
///
/// # Safety
/// `msg` is null, or a C string that is valid for the life of the result.
unsafe fn log_message<'a>(msg: *const u8) -> &'a [u8] {
    if msg.is_null() {
        return b"(null)";
    }
    // SAFETY: as the caller says.
    unsafe { std::ffi::CStr::from_ptr(msg.cast()) }.to_bytes()
}

/// The log callback of libevent: the message goes to the log file of retmux.
///
/// # Safety
///
/// `msg` must be null or a C string that is valid until the call returns. Only libevent calls this
/// function.
unsafe extern "C-unwind" fn log_cb(_severity: c_int, msg: *const u8) {
    // SAFETY: libevent gives a C string, which lives until the callback returns.
    crate::log::log_event_message(unsafe { log_message(msg) });
}

/// Send the log messages of libevent to the log file of retmux (`true`), or to nowhere (`false`).
pub fn event_log_to_file(on: bool) {
    let cb: event_log_cb = if on { Some(log_cb) } else { None };
    // SAFETY: `log_cb` has the signature that libevent wants for a log callback, and None removes it.
    unsafe { event_set_log_callback(cb) };
}

/// The number of bytes in a buffer.
///
/// # Safety
///
/// `x` must point to a live `evbuffer`.
#[expect(non_snake_case)]
#[inline]
pub unsafe fn EVBUFFER_LENGTH(x: *mut evbuffer) -> usize {
    // SAFETY: the caller guarantees that `x` is a live evbuffer.
    unsafe { evbuffer_get_length(x) }
}

/// The data of a buffer as one block. The result is valid until the buffer changes.
///
/// # Safety
///
/// `x` must point to a live `evbuffer`, and no other code may use it during the call. The caller
/// must not use the result after the next change of the buffer.
#[expect(non_snake_case)]
#[inline]
pub unsafe fn EVBUFFER_DATA(x: *mut evbuffer) -> *mut u8 {
    // SAFETY: the caller guarantees that `x` is a live evbuffer that nothing else uses.
    unsafe { evbuffer_pullup(x, -1) }
}

/// The input buffer of a `bufferevent`. The result lives as long as `x`.
///
/// # Safety
///
/// `x` must point to a live `bufferevent`.
#[expect(non_snake_case)]
#[inline]
pub unsafe fn EVBUFFER_INPUT(x: *mut bufferevent) -> *mut evbuffer {
    // SAFETY: the caller guarantees that `x` is a live bufferevent.
    unsafe { bufferevent_get_input(x) }
}

/// The output buffer of a `bufferevent`. The result lives as long as `x`.
///
/// # Safety
///
/// `x` must point to a live `bufferevent`.
#[expect(non_snake_case)]
#[inline]
pub unsafe fn EVBUFFER_OUTPUT(x: *mut bufferevent) -> *mut evbuffer {
    // SAFETY: the caller guarantees that `x` is a live bufferevent.
    unsafe { bufferevent_get_output(x) }
}

#[repr(C)]
pub struct __BindgenUnionField<T>(::core::marker::PhantomData<T>);
impl<T> __BindgenUnionField<T> {
    #[inline]
    pub const fn new() -> Self {
        __BindgenUnionField(::core::marker::PhantomData)
    }
}
impl<T> ::core::default::Default for __BindgenUnionField<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
impl<T> ::core::clone::Clone for __BindgenUnionField<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> ::core::marker::Copy for __BindgenUnionField<T> {}
impl<T> ::core::fmt::Debug for __BindgenUnionField<T> {
    fn fmt(&self, fmt: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        fmt.write_str("__BindgenUnionField")
    }
}
impl<T> ::core::hash::Hash for __BindgenUnionField<T> {
    fn hash<H: ::core::hash::Hasher>(&self, _state: &mut H) {}
}
impl<T> ::core::cmp::PartialEq for __BindgenUnionField<T> {
    fn eq(&self, _other: &__BindgenUnionField<T>) -> bool {
        true
    }
}
impl<T> ::core::cmp::Eq for __BindgenUnionField<T> {}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct evbuffer {
    _unused: [u8; 0],
}

#[repr(u32)]
pub(crate) enum evbuffer_eol_style {
    EVBUFFER_EOL_ANY = 0,
    EVBUFFER_EOL_CRLF = 1,
    EVBUFFER_EOL_CRLF_STRICT = 2,
    EVBUFFER_EOL_LF = 3,
    EVBUFFER_EOL_NUL = 4,
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct event_base {
    _unused: [u8; 0],
}
pub type bufferevent_data_cb =
    Option<unsafe extern "C-unwind" fn(bev: *mut bufferevent, ctx: *mut c_void)>;
pub type bufferevent_event_cb =
    Option<unsafe extern "C-unwind" fn(bev: *mut bufferevent, what: c_short, ctx: *mut c_void)>;
#[repr(C)]
#[derive(Copy, Clone)]
pub struct event_callback {
    pub evcb_active_next: event_callback__bindgen_ty_1,
    pub evcb_flags: i16,
    pub evcb_pri: u8,
    pub evcb_closure: u8,
    pub evcb_cb_union: event_callback__bindgen_ty_2,
    pub evcb_arg: *mut c_void,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct event_callback__bindgen_ty_1 {
    pub tqe_next: *mut event_callback,
    pub tqe_prev: *mut *mut event_callback,
}
#[repr(C)]
#[derive(Copy, Clone)]
pub union event_callback__bindgen_ty_2 {
    pub evcb_callback:
        Option<unsafe extern "C-unwind" fn(arg1: c_int, arg2: c_short, arg3: *mut c_void)>,
    pub evcb_selfcb:
        Option<unsafe extern "C-unwind" fn(arg1: *mut event_callback, arg2: *mut c_void)>,
    pub evcb_evfinalize: Option<unsafe extern "C-unwind" fn(arg1: *mut event, arg2: *mut c_void)>,
    pub evcb_cbfinalize:
        Option<unsafe extern "C-unwind" fn(arg1: *mut event_callback, arg2: *mut c_void)>,
}
#[repr(C)]
pub struct event {
    pub ev_evcallback: event_callback,
    pub ev_timeout_pos: event__bindgen_ty_1,
    pub ev_fd: c_int,
    pub ev_base: *mut event_base,
    pub ev_: event__bindgen_ty_2,
    pub ev_events: c_short,
    pub ev_res: c_short,
    pub ev_timeout: timeval,
}
impl event {
    /// An event with every field zero, as `calloc` gives it: it is not set (`event_initialized`
    /// is false) and not added. `event_set` sets it up. Each union is written with its largest
    /// field, so every field byte is zero (only the padding between fields is not set).
    pub const fn zero() -> Self {
        Self {
            ev_evcallback: event_callback {
                evcb_active_next: event_callback__bindgen_ty_1 {
                    tqe_next: std::ptr::null_mut(),
                    tqe_prev: std::ptr::null_mut(),
                },
                evcb_flags: 0,
                evcb_pri: 0,
                evcb_closure: 0,
                evcb_cb_union: event_callback__bindgen_ty_2 {
                    evcb_callback: None,
                },
                evcb_arg: std::ptr::null_mut(),
            },
            ev_timeout_pos: event__bindgen_ty_1 {
                ev_next_with_common_timeout: event__bindgen_ty_1__bindgen_ty_1 {
                    tqe_next: std::ptr::null_mut(),
                    tqe_prev: std::ptr::null_mut(),
                },
            },
            ev_fd: 0,
            ev_base: std::ptr::null_mut(),
            ev_: event__bindgen_ty_2 {
                ev_io: __BindgenUnionField::new(),
                ev_signal: __BindgenUnionField::new(),
                bindgen_union_field: [0; 4],
            },
            ev_events: 0,
            ev_res: 0,
            ev_timeout: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
pub union event__bindgen_ty_1 {
    pub ev_next_with_common_timeout: event__bindgen_ty_1__bindgen_ty_1,
    pub min_heap_idx: c_int,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct event__bindgen_ty_1__bindgen_ty_1 {
    pub tqe_next: *mut event,
    pub tqe_prev: *mut *mut event,
}
#[repr(C)]
pub struct event__bindgen_ty_2 {
    pub ev_io: __BindgenUnionField<event__bindgen_ty_2__bindgen_ty_1>,
    pub ev_signal: __BindgenUnionField<event__bindgen_ty_2__bindgen_ty_2>,
    pub bindgen_union_field: [u64; 4usize],
}
#[repr(C)]
pub struct event__bindgen_ty_2__bindgen_ty_1 {
    pub ev_io_next: event__bindgen_ty_2__bindgen_ty_1__bindgen_ty_1,
    pub ev_timeout: timeval,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct event__bindgen_ty_2__bindgen_ty_1__bindgen_ty_1 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct event__bindgen_ty_2__bindgen_ty_2 {
    pub ev_signal_next: event__bindgen_ty_2__bindgen_ty_2__bindgen_ty_1,
    pub ev_ncalls: c_short,
    pub ev_pncalls: *mut c_short,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct event__bindgen_ty_2__bindgen_ty_2__bindgen_ty_1 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
/// A libevent bufferevent. Its layout is private to libevent: read its buffers with
/// `bufferevent_get_input` and `bufferevent_get_output`.
#[repr(C)]
pub struct bufferevent {
    _unused: [u8; 0],
}
pub type event_log_cb = Option<unsafe extern "C-unwind" fn(severity: c_int, msg: *const u8)>;

// event_core
unsafe extern "C" {
    pub fn evbuffer_new() -> *mut evbuffer;
    pub fn evbuffer_free(buf: *mut evbuffer);
    pub fn evbuffer_get_length(buf: *const evbuffer) -> usize;
    pub fn evbuffer_add(buf: *mut evbuffer, data: *const c_void, datlen: usize) -> c_int;

    pub fn evbuffer_write(buffer: *mut evbuffer, fd: i32) -> i32;
    pub fn evbuffer_read(buffer: *mut evbuffer, fd: i32, howmuch: i32) -> i32;
    pub fn evbuffer_readline(buffer: *mut evbuffer) -> *mut u8;
    pub fn evbuffer_readln(
        buffer: *mut evbuffer,
        n_read_out: *mut usize,
        eol_style: evbuffer_eol_style,
    ) -> *mut u8;
    pub fn evbuffer_drain(buf: *mut evbuffer, len: usize) -> c_int;
    pub fn evbuffer_pullup(buf: *mut evbuffer, size: isize) -> *mut u8;
    pub fn bufferevent_free(bufev: *mut bufferevent);
    pub fn bufferevent_write(bufev: *mut bufferevent, data: *const c_void, size: usize) -> c_int;
    pub fn bufferevent_get_input(bufev: *mut bufferevent) -> *mut evbuffer;
    pub fn bufferevent_get_output(bufev: *mut bufferevent) -> *mut evbuffer;
    pub fn bufferevent_enable(bufev: *mut bufferevent, event: i16) -> c_int;
    pub fn bufferevent_disable(bufev: *mut bufferevent, event: i16) -> c_int;
    pub fn bufferevent_setwatermark(
        bufev: *mut bufferevent,
        events: i16,
        lowmark: usize,
        highmark: usize,
    );
    pub fn bufferevent_new(
        fd: c_int,
        readcb: bufferevent_data_cb,
        writecb: bufferevent_data_cb,
        errorcb: bufferevent_event_cb,
        cbarg: *mut c_void,
    ) -> *mut bufferevent;
    pub fn event_init() -> *mut event_base;
    pub fn event_reinit(base: *mut event_base) -> c_int;
    pub fn event_set_log_callback(cb: event_log_cb);
    pub fn event_new(
        base: *mut event_base,
        fd: c_int,
        events: c_short,
        cb: Option<unsafe extern "C-unwind" fn(arg1: c_int, arg2: c_short, arg3: *mut c_void)>,
        arg: *mut c_void,
    ) -> *mut event;
    pub fn event_free(ev: *mut event);
    pub fn event_add(ev: *mut event, timeout: *const timeval) -> c_int;
    pub fn event_del(arg1: *mut event) -> c_int;
    pub fn event_active(ev: *mut event, res: c_int, ncalls: c_short);
    pub fn event_pending(ev: *const event, events: c_short, tv: *mut timeval) -> c_int;
    pub fn event_initialized(ev: *const event) -> c_int;
    pub fn event_get_version() -> *const u8;
    pub fn event_loop(arg1: c_int) -> c_int;
    pub fn event_once(
        arg1: c_int,
        arg2: c_short,
        arg3: Option<unsafe extern "C-unwind" fn(arg1: c_int, arg2: c_short, arg3: *mut c_void)>,
        arg4: *mut c_void,
        arg5: *const timeval,
    ) -> c_int;
    pub fn event_get_method() -> *const u8;
    pub fn event_set(
        arg1: *mut event,
        arg2: c_int,
        arg3: c_short,
        arg4: Option<unsafe extern "C-unwind" fn(arg1: c_int, arg2: c_short, arg3: *mut c_void)>,
        arg5: *mut c_void,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server_state::SessionId;
    use std::cell::Cell;

    thread_local! {
        static FIRED: Cell<usize> = const { Cell::new(0) };
    }

    /// Adds the argument to the sum.
    extern "C-unwind" fn cb_add(_fd: c_int, _events: c_short, arg: *mut c_void) {
        FIRED.set(FIRED.get() + arg.addr());
    }

    #[test]
    fn zero_event_is_not_initialized() {
        let mut ev = event::zero();
        // SAFETY: `ev` is a valid event.
        assert_eq!(unsafe { event_initialized(&raw mut ev) }, 0);
        assert_eq!(ev.ev_evcallback.evcb_flags, 0);
        assert_eq!(ev.ev_fd, 0);
        assert!(ev.ev_base.is_null());
    }

    /// The tests that use the global base of libevent and the loop run one at a time: each holds
    /// this lock. The base is made once.
    static BASE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn lock_base() -> std::sync::MutexGuard<'static, ()> {
        static INIT: std::sync::Once = std::sync::Once::new();
        let guard = BASE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        INIT.call_once(|| {
            // SAFETY: only the tests that hold the lock use libevent.
            unsafe { event_init() };
        });
        guard
    }

    #[test]
    fn timer_sets_adds_fires_and_deletes() {
        let _base = lock_base();
        let mut t = Timer::new();
        assert!(!t.initialized());
        assert!(!t.pending());
        t.del();
        assert_eq!(t.add(None), -1);

        t.set(cb_add, std::ptr::without_provenance_mut(5));
        assert!(t.initialized());
        assert!(!t.pending());
        // A second set uses the same event.
        let event = t.ev;
        t.set(cb_add, std::ptr::without_provenance_mut(5));
        assert_eq!(t.ev, event);
        let later = timeval {
            tv_sec: 100,
            tv_usec: 0,
        };
        assert_eq!(t.add(Some(&later)), 0);
        assert!(t.pending());
        t.del();
        assert!(!t.pending());
        // A deleted timer does not fire.
        // SAFETY: the loop runs the events of this thread only.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 0);

        let now = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        assert_eq!(t.add(Some(&now)), 0);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(FIRED.get(), 5);
        assert!(!t.pending());

        // event_once_id gives the callback the ID in the bits of the argument.
        assert_eq!(event_once_id(cb_add, SessionId(7)), 0);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(FIRED.get(), 12);

        // The drop of a timer that is added deletes it: it does not fire later.
        assert_eq!(t.add(Some(&now)), 0);
        drop(t);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 12);

        // A set of a timer that is added deletes it first (libevent must not set an added
        // event): it does not fire, and an add after the set works.
        let mut u = Timer::new();
        u.set(cb_add, std::ptr::without_provenance_mut(1));
        assert_eq!(u.add(Some(&now)), 0);
        u.set(cb_add, std::ptr::without_provenance_mut(2));
        assert!(!u.pending());
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 12);
        assert_eq!(u.add(Some(&now)), 0);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(FIRED.get(), 14);
    }

    #[test]
    fn event_fd_and_signal_fire_and_delete() {
        use std::io::Write;
        use std::os::fd::AsFd;

        let _base = lock_base();
        FIRED.set(0);
        let (reader, mut writer) = std::io::pipe().unwrap();

        // An fd event fires when the descriptor is readable, once (it is not persistent).
        let ev = Event::new_fd(
            reader.as_fd(),
            EV_READ,
            cb_add,
            std::ptr::without_provenance_mut(3),
        );
        assert!(!ev.pending(EV_READ));
        assert_eq!(ev.add(None), 0);
        assert!(ev.pending(EV_READ));
        // SAFETY: the loop runs the events of this thread only.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 0);
        writer.write_all(b"x").unwrap();
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(FIRED.get(), 3);
        assert!(!ev.pending(EV_READ));

        // A deleted event does not fire, though the byte is still in the pipe.
        assert_eq!(ev.add(None), 0);
        ev.del();
        assert!(!ev.pending(EV_READ));
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 3);

        // The drop of an event that is added deletes it.
        assert_eq!(ev.add(None), 0);
        drop(ev);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 3);

        // An fd event with a timeout and no read flag fires at the timeout, with no data.
        let ev = Event::new_fd(
            reader.as_fd(),
            EV_TIMEOUT,
            cb_add,
            std::ptr::without_provenance_mut(4),
        );
        let later = timeval {
            tv_sec: 100,
            tv_usec: 0,
        };
        assert_eq!(ev.add(Some(&later)), 0);
        assert!(ev.pending(EV_TIMEOUT));
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 3);
        let now = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        assert_eq!(ev.add(Some(&now)), 0);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(FIRED.get(), 7);
        assert!(!ev.pending(EV_TIMEOUT));
        drop(ev);

        // A signal event is persistent: it fires for each signal until it is deleted.
        let sig = Event::new_signal(
            ::libc::SIGUSR2,
            cb_add,
            std::ptr::without_provenance_mut(10),
        );
        assert!(!sig.pending(EV_SIGNAL));
        assert_eq!(sig.add(None), 0);
        assert!(sig.pending(EV_SIGNAL));
        // SAFETY: the signal is handled by libevent while the event is added.
        unsafe { ::libc::raise(::libc::SIGUSR2) };
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 17);
        assert!(sig.pending(EV_SIGNAL));
        // SAFETY: as above.
        unsafe { ::libc::raise(::libc::SIGUSR2) };
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(FIRED.get(), 27);
        sig.del();
        assert!(!sig.pending(EV_SIGNAL));
    }

    #[test]
    fn an_evbuffer_adds_and_drains() {
        let mut buffer = EvBuffer::new();
        assert!(buffer.is_empty());
        assert_eq!(buffer.data(), b"");
        assert!(buffer.add(b"ab\xff"));
        assert!(buffer.add_fmt(format_args!("{}-{}", 1, "x")));
        assert_eq!(buffer.len(), 6);
        assert_eq!(buffer.data(), b"ab\xff1-x");
        buffer.drain(3);
        assert_eq!(buffer.data(), b"1-x");
        buffer.drain(3);
        assert!(buffer.is_empty());
    }

    thread_local! {
        static READ_LEN: Cell<usize> = const { Cell::new(0) };
    }

    /// Takes the bytes of the input and gives their number.
    extern "C-unwind" fn bev_read(bev: *mut bufferevent, arg: *mut c_void) {
        // SAFETY: libevent gives the bufferevent of this callback, which is valid during the call.
        unsafe {
            let input = bufferevent_get_input(bev);
            let len = evbuffer_get_length(input);
            READ_LEN.set(READ_LEN.get() + len);
            evbuffer_drain(input, len);
        }
        FIRED.set(FIRED.get() + arg.addr());
    }

    /// Adds the argument to the sum.
    extern "C-unwind" fn bev_write(_bev: *mut bufferevent, arg: *mut c_void) {
        FIRED.set(FIRED.get() + arg.addr());
    }

    /// Adds the argument and the events to the sum.
    extern "C-unwind" fn bev_error(_bev: *mut bufferevent, what: c_short, arg: *mut c_void) {
        FIRED.set(FIRED.get() + arg.addr() + usize::try_from(what).unwrap_or(0));
    }

    #[test]
    fn a_bufferevent_writes_reads_and_calls_back_with_the_bits() {
        use std::io::{Read, Write};
        use std::os::fd::AsFd;

        let _base = lock_base();
        FIRED.set(0);
        READ_LEN.set(0);
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let bev = BufferEvent::new(
            ours.as_fd(),
            Some(bev_read),
            Some(bev_write),
            Some(bev_error),
            std::ptr::without_provenance_mut(100),
        );

        // With no event enabled, a write waits in the output buffer.
        assert!(bev.output().is_empty());
        assert!(bev.write(b"ab\0c"));
        assert_eq!(bev.output().len(), 4);
        assert!(!bev.output().is_empty());
        bev.set_watermark(EV_WRITE, 0, 0);
        bev.enable(EV_WRITE);
        // SAFETY: the loop runs the events of this thread only.
        unsafe { event_loop(EVLOOP_ONCE) };
        let mut got = [0u8; 4];
        theirs.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ab\0c");
        assert!(bev.output().is_empty());
        // The write callback ran when the output was empty again, with the bits.
        assert_eq!(FIRED.get(), 100);
        bev.disable(EV_WRITE);

        // The read callback gets the bytes in the input buffer, with the bits.
        bev.enable(EV_READ);
        theirs.write_all(b"xyz").unwrap();
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(READ_LEN.get(), 3);
        assert_eq!(FIRED.get(), 200);
        assert!(bev.input().is_empty());

        // A disabled read gets no callback.
        bev.disable(EV_READ);
        theirs.write_all(b"q").unwrap();
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_NONBLOCK) };
        assert_eq!(READ_LEN.get(), 3);

        // An end of file calls the error callback.
        bev.enable(EV_READ);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(READ_LEN.get(), 4);
        drop(theirs);
        // SAFETY: as above.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert!(FIRED.get() > 300);
        drop(bev);
    }

    #[test]
    fn the_input_of_a_bufferevent_is_read_in_one_piece_and_drained_from_the_front() {
        use std::io::Write;
        use std::os::fd::AsFd;

        let _base = lock_base();
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        // No read callback: the bytes wait in the input buffer.
        let bev = BufferEvent::new(ours.as_fd(), None, None, None, std::ptr::null_mut());
        assert!(bev.input().data().is_empty());
        bev.enable(EV_READ);
        theirs.write_all(b"ab\0cde").unwrap();
        // SAFETY: the loop runs the events of this thread only.
        unsafe { event_loop(EVLOOP_ONCE) };
        assert_eq!(bev.input().data(), b"ab\0cde");
        bev.input().drain(2);
        assert_eq!(bev.input().data(), b"\0cde");
        // A drain of more than the buffer has takes all of it.
        bev.input().drain(100);
        assert!(bev.input().is_empty());
        assert!(bev.input().data().is_empty());
    }

    #[test]
    fn now_is_the_time_of_day() {
        let tv = now().unwrap();
        // After 2020 and a valid number of microseconds.
        assert!(tv.tv_sec > 1_577_836_800);
        assert!((0..1_000_000).contains(&tv.tv_usec));
        let later = now().unwrap();
        assert!((later.tv_sec, later.tv_usec) >= (tv.tv_sec, tv.tv_usec));
    }

    #[test]
    fn a_log_message_of_libevent_is_its_c_string_or_null() {
        // SAFETY: these are C strings and null, and they live for the whole test.
        unsafe {
            assert_eq!(log_message(c"a message".as_ptr().cast()), b"a message");
            assert_eq!(log_message(c"bad \xff".as_ptr().cast()), b"bad \xff");
            assert_eq!(log_message(std::ptr::null()), b"(null)");
        }
    }
}
