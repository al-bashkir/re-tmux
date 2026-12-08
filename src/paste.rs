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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Unbounded};

use crate::options_::*;
use crate::server_state::{with_paste, with_paste_mut};
use crate::*;

pub struct paste_buffer {
    pub data: Vec<u8>,

    pub name: String,
    pub created: time_t,
    pub automatic: bool,
    pub order: u32,
}

impl paste_buffer {
    /// The start of the data for a list, with the bytes shown as `utf8_strvis` shows them, and
    /// `...` if it is cut.
    fn sample(&self) -> String {
        let width = 200;

        let data = &self.data[..self.data.len().min(width)];
        let mut buf: Vec<u8> = Vec::with_capacity(data.len() * (4 + 4));
        utf8_strvis(
            &mut buf,
            data,
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL,
        );
        if self.data.len() > width || buf.len() > width {
            buf.extend(b"...");
        }
        String::from_utf8(buf).unwrap()
    }
}

/// The paste buffers, in a field of `ServerState`.
///
/// A buffer is boxed, so a raw pointer that old code holds does not move when the maps change.
/// Nothing calls other code while the store is borrowed (see `with_paste` and `with_paste_mut`).
pub struct PasteStore {
    /// The buffers by name, in `strcmp` order (the order of `str`).
    by_name: BTreeMap<String, Box<paste_buffer>>,
    /// The names of the buffers, the newest first: C sorts them by order, highest first.
    by_order: BTreeMap<Reverse<u32>, String>,
    /// The number that the name of the next automatic buffer gets.
    next_index: u32,
    next_order: u32,
    num_automatic: u32,
}

impl PasteStore {
    pub const fn new() -> Self {
        Self {
            by_name: BTreeMap::new(),
            by_order: BTreeMap::new(),
            next_index: 0,
            next_order: 0,
            num_automatic: 0,
        }
    }

    pub fn get(&self, name: &str) -> Option<&paste_buffer> {
        self.by_name.get(name).map(|pb| &**pb)
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut paste_buffer> {
        self.by_name.get_mut(name).map(|pb| &mut **pb)
    }

    pub fn is_empty(&self) -> bool {
        self.by_order.is_empty()
    }

    /// The buffer after the buffer of order `after` (the first for `None`), newest first.
    pub fn walk(&self, after: Option<u32>) -> Option<&paste_buffer> {
        let name = match after {
            None => self.by_order.values().next(),
            Some(order) => self
                .by_order
                .range((Excluded(Reverse(order)), Unbounded))
                .map(|(_, name)| name)
                .next(),
        }?;
        self.get(name)
    }

    /// The buffer before the buffer of order `after` (the oldest for `None`), oldest first.
    fn walk_back(&self, after: Option<u32>) -> Option<&paste_buffer> {
        let name = match after {
            None => self.by_order.values().next_back(),
            Some(order) => self
                .by_order
                .range((Unbounded, Excluded(Reverse(order))))
                .map(|(_, name)| name)
                .next_back(),
        }?;
        self.get(name)
    }

    /// The newest automatic buffer.
    pub fn top(&self) -> Option<&paste_buffer> {
        self.by_order
            .values()
            .filter_map(|name| self.get(name))
            .find(|pb| pb.automatic)
    }

    /// The order of the next buffer. It wraps as a C `u_int` does.
    fn take_order(&mut self) -> u32 {
        let order = self.next_order;
        self.next_order = order.wrapping_add(1);
        order
    }

    /// Add a buffer to both maps.
    fn insert(&mut self, pb: Box<paste_buffer>) {
        if pb.automatic {
            self.num_automatic = self.num_automatic.wrapping_add(1);
        }
        self.by_order.insert(Reverse(pb.order), pb.name.clone());
        self.by_name.insert(pb.name.clone(), pb);
    }

    /// Take a buffer out of both maps.
    fn remove(&mut self, name: &str) -> Option<Box<paste_buffer>> {
        let pb = self.by_name.remove(name)?;
        self.by_order.remove(&Reverse(pb.order));
        if pb.automatic {
            self.num_automatic = self.num_automatic.wrapping_sub(1);
        }
        Some(pb)
    }

    /// Give the buffer `old` the name `new`. It is no longer automatic.
    fn rename(&mut self, old: &str, new: String) {
        let Some(mut pb) = self.by_name.remove(old) else {
            return;
        };
        if pb.automatic {
            self.num_automatic = self.num_automatic.wrapping_sub(1);
        }
        pb.automatic = false;
        pb.name.clone_from(&new);
        self.by_order.insert(Reverse(pb.order), new.clone());
        self.by_name.insert(new, pb);
    }

    /// The name of the next automatic buffer: the prefix and a number that no buffer has.
    fn next_automatic_name(&mut self, prefix: &[u8]) -> String {
        loop {
            let tmp = self.next_index;
            let name = format!("{}{}", _b(prefix), tmp);
            self.next_index = tmp.wrapping_add(1);
            if self.get(&name).is_none() {
                return name;
            }
        }
    }
}

fn buffer_ptr(pb: Option<&paste_buffer>) -> *mut paste_buffer {
    pb.map_or(null_mut(), |pb| std::ptr::from_ref(pb).cast_mut())
}

fn paste_fire_event(name: &str, pbname: &str) {
    let mut ep = event_payload_create();
    event_payload_set_string(&mut ep, "paste_buffer", pbname.as_bytes());
    events_fire(name, ep);
}

// The functions that take a `*mut paste_buffer` or a `NonNull<paste_buffer>` are adapters for
// code that holds a buffer by pointer. The pointer is valid until the buffer is freed, and
// nothing writes through it: a buffer changes through the store.

/// # Safety
/// `pb` is a valid buffer of the store.
pub unsafe fn paste_buffer_name<'a>(pb: NonNull<paste_buffer>) -> &'a str {
    // SAFETY: as the caller says.
    unsafe { &(*pb.as_ptr()).name }
}

/// # Safety
/// `pb` is a valid buffer of the store.
pub unsafe fn paste_buffer_order(pb: NonNull<paste_buffer>) -> u32 {
    // SAFETY: as the caller says.
    unsafe { (*pb.as_ptr()).order }
}

/// # Safety
/// `pb` is a valid buffer of the store.
pub unsafe fn paste_buffer_created(pb: NonNull<paste_buffer>) -> time_t {
    // SAFETY: as the caller says.
    unsafe { (*pb.as_ptr()).created }
}

/// The data of a buffer and, if `size` is not null, its size. The data has no NUL after it.
///
/// # Safety
/// `pb` is a valid buffer of the store; `size` is null or valid for a write.
pub unsafe fn paste_buffer_data(pb: *mut paste_buffer, size: *mut usize) -> *const u8 {
    // SAFETY: as the caller says.
    unsafe {
        if !size.is_null() {
            *size = (*pb).data.len();
        }
        (*pb).data.as_ptr()
    }
}

// all usages seen pass in a param and don't use null, so we can remove the check
/// # Safety
/// `pb` is a valid buffer of the store.
pub unsafe fn paste_buffer_data_(pb: NonNull<paste_buffer>, size: &mut usize) -> *const u8 {
    // SAFETY: as the caller says.
    unsafe {
        *size = (*pb.as_ptr()).data.len();
        (*pb.as_ptr()).data.as_ptr()
    }
}

pub fn paste_is_empty() -> bool {
    with_paste(PasteStore::is_empty)
}

/// Get the most recent automatic buffer; `name` gets a copy of its name (the buffer may be freed
/// while the name is used).
///
/// # Safety
/// `name` is null or valid for a write.
pub unsafe fn paste_get_top(name: *mut Option<String>) -> *mut paste_buffer {
    with_paste(|store| {
        let pb = store.top();
        if let Some(pb) = pb
            && !name.is_null()
        {
            // SAFETY: a non-null `name` is valid for a write, as the caller says.
            unsafe { *name = Some(pb.name.clone()) };
        }
        buffer_ptr(pb)
    })
}

pub fn paste_get_name(name: Option<&str>) -> *mut paste_buffer {
    let Some(name) = name else {
        return null_mut();
    };
    if name.is_empty() {
        return null_mut();
    }
    with_paste(|store| buffer_ptr(store.get(name)))
}

/// The name of the newest automatic buffer.
pub fn paste_top_name() -> Option<String> {
    with_paste(|store| store.top().map(|pb| pb.name.clone()))
}

/// The name of the buffer that has exactly these bytes as its name. An empty name is no buffer,
/// and a name that is not valid UTF-8 is no buffer (the names of the store are text).
pub fn paste_find_name(name: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(name)
        .ok()
        .filter(|name| !name.is_empty())?;
    with_paste(|store| store.get(name).map(|pb| pb.name.clone()))
}

/// A copy of the data of the buffer with this name. An empty name is no buffer.
pub fn paste_data_by_name(name: &[u8]) -> Option<Vec<u8>> {
    let name = paste_find_name(name)?;
    with_paste(|store| store.get(&name).map(|pb| pb.data.clone()))
}

/// Ask the terminal of a client to set its selection to `data`.
pub fn paste_set_selection(c: ClientId, data: &[u8]) {
    let cp = client_ptr_any(c);
    if cp.is_null() {
        return;
    }
    // SAFETY: `cp` is the pointer of a client entry, which lives until the client is freed, and
    // `data` is valid for its length.
    unsafe { tty_set_selection(&raw mut (*cp).tty, c!(""), data.as_ptr(), data.len()) };
}

/// Delete the buffer of a name. The event comes first, so a handler still sees the buffer.
pub fn paste_free_name(name: &str) {
    paste_fire_event("paste-buffer-deleted", name);

    with_paste_mut(|store| store.remove(name));
}

/// Delete a buffer (adapter for old callers).
///
/// # Safety
/// `pb` is a valid buffer of the store; nothing uses it after this.
pub unsafe fn paste_free(pb: NonNull<paste_buffer>) {
    // The name is copied: the buffer is freed below.
    // SAFETY: as the caller says.
    let name = unsafe { (*pb.as_ptr()).name.clone() };
    paste_free_name(&name);
}

/// Add an automatic buffer, with a name that is the prefix and a number. Data with no bytes adds
/// nothing. The oldest automatic buffers are deleted while there are too many.
pub fn paste_add_bytes(prefix: &[u8], data: &[u8]) {
    if data.is_empty() {
        return;
    }
    paste_add_limit(prefix, data, options_global_number("buffer-limit"));
}

/// `paste_add_bytes` with the value of the buffer-limit option as an argument.
fn paste_add_limit(prefix: &[u8], data: &[u8], limit: i64) {
    if data.is_empty() {
        return;
    }

    // Free the oldest automatic buffers while there are too many: from the oldest to the
    // newest, until the number is below the limit.
    let mut cursor = None;
    loop {
        let victim = with_paste(|store| {
            if (store.num_automatic as i64) < limit {
                return None;
            }
            store
                .walk_back(cursor)
                .map(|pb| (pb.order, pb.name.clone(), pb.automatic))
        });
        let Some((order, name, automatic)) = victim else {
            break;
        };
        cursor = Some(order);
        if automatic {
            paste_free_name(&name);
        }
    }

    let name = with_paste_mut(|store| {
        let order = store.take_order();
        let name = store.next_automatic_name(prefix);
        store.insert(Box::new(paste_buffer {
            data: data.to_vec(),
            name: name.clone(),
            created: libc::time(null_mut()),
            automatic: true,
            order,
        }));
        name
    });

    paste_fire_event("paste-buffer-changed", &name);
}

/// Add an automatic buffer and free the data (adapter for old callers). A null prefix is
/// "buffer".
///
/// # Safety
/// `prefix` is null or a valid C string; `data` is malloc memory of `size` bytes, which nothing
/// uses after this.
pub unsafe fn paste_add(prefix: *const u8, data: *mut u8, size: usize) {
    // SAFETY: as the caller says.
    unsafe {
        if size != 0 {
            let prefix = cstr_bytes(prefix).unwrap_or(b"buffer");
            paste_add_bytes(prefix, std::slice::from_raw_parts(data, size));
        }
        free_(data);
    }
}

/// Clean a buffer name as other names are; None if it is not valid.
fn paste_clean_name(name: &[u8]) -> Option<String> {
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: name is a NUL terminated string that lives until the end of the call.
    unsafe { clean_name(name.as_ptr().cast(), false) }
}

/// The cause for a name that `paste_clean_name` refuses, with its bytes as
/// they are.
fn paste_invalid_name(name: &[u8]) -> Vec<u8> {
    [b"invalid buffer name: ", name].concat()
}

/// Give a buffer a new name, which replaces a buffer that has it. The buffer is no longer
/// automatic. The error is the text for the user.
pub fn paste_rename_bytes(oldname: Option<&str>, newname: Option<&[u8]>) -> Result<(), Vec<u8>> {
    let Some(oldname) = oldname.filter(|name| !name.is_empty()) else {
        return Err(b"no buffer".to_vec());
    };
    let Some(newname) = newname.filter(|name| !name.is_empty()) else {
        return Err(b"new name is empty".to_vec());
    };

    let Some(name) = paste_clean_name(newname) else {
        return Err(paste_invalid_name(newname));
    };

    if with_paste(|store| store.get(oldname).is_none()) {
        return Err(format!("no buffer {oldname}").into_bytes());
    }

    // The same buffer: nothing changes, and there is no event.
    if name == oldname {
        return Ok(());
    }
    if with_paste(|store| store.get(&name).is_some()) {
        paste_free_name(&name);
    }

    with_paste_mut(|store| store.rename(oldname, name.clone()));

    paste_fire_event("paste-buffer-deleted", oldname);
    paste_fire_event("paste-buffer-changed", &name);
    Ok(())
}

/// Add a buffer with a name, which replaces a buffer that has it. Without a name it is an
/// automatic buffer. Data with no bytes does nothing. The error is the text for the user.
pub fn paste_set_bytes(data: &[u8], name: Option<&[u8]>) -> Result<(), Vec<u8>> {
    if data.is_empty() {
        return Ok(());
    }
    let Some(name) = name else {
        paste_add_bytes(b"buffer", data);
        return Ok(());
    };

    if name.is_empty() {
        return Err(b"empty buffer name".to_vec());
    }

    let Some(cleaned) = paste_clean_name(name) else {
        return Err(paste_invalid_name(name));
    };

    // The order is taken before the old buffer of this name is deleted.
    let order = with_paste_mut(PasteStore::take_order);

    if with_paste(|store| store.get(&cleaned).is_some()) {
        paste_free_name(&cleaned);
    }

    with_paste_mut(|store| {
        store.insert(Box::new(paste_buffer {
            data: data.to_vec(),
            name: cleaned.clone(),
            created: libc::time(null_mut()),
            automatic: false,
            order,
        }));
    });

    paste_fire_event("paste-buffer-changed", &cleaned);
    Ok(())
}

/// Add a buffer and free the data, if there is no error (adapter for old callers). `cause` is
/// null or gets the text for the user, which the caller frees. With an error the caller still
/// owns the data.
///
/// # Safety
/// `data` is malloc memory of `size` bytes, which nothing uses after this unless it gives an
/// error; `cause` is null or valid for a write.
pub unsafe fn paste_set(
    data: *mut u8,
    size: usize,
    name: Option<&[u8]>,
    cause: *mut *mut u8,
) -> i32 {
    // SAFETY: as the caller says.
    unsafe {
        if !cause.is_null() {
            *cause = null_mut();
        }

        let slice = if size == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(data, size)
        };
        match paste_set_bytes(slice, name) {
            Ok(()) => {
                free_(data);
                0
            }
            Err(text) => {
                if !cause.is_null() {
                    *cause = xstrdup_bytes(&text).as_ptr();
                }
                -1
            }
        }
    }
}

/// Give a buffer new data.
pub fn paste_replace_bytes(name: &str, data: &[u8]) {
    with_paste_mut(|store| {
        if let Some(pb) = store.get_mut(name) {
            pb.data = data.to_vec();
        }
    });

    paste_fire_event("paste-buffer-changed", name);
}

/// Give a buffer new data and free the data (adapter for old callers).
///
/// # Safety
/// `pb` is a valid buffer of the store; `data` is malloc memory of `size` bytes, which nothing
/// uses after this.
pub unsafe fn paste_replace(pb: NonNull<paste_buffer>, data: *mut u8, size: usize) {
    // The name is copied: the buffer changes through the store.
    // SAFETY: as the caller says.
    unsafe {
        let name = (*pb.as_ptr()).name.clone();
        let slice = if size == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(data, size)
        };
        paste_replace_bytes(&name, slice);
        free_(data);
    }
}

/// The start of the data of a buffer, for a list.
///
/// # Safety
/// `pb` is a valid buffer of the store.
pub unsafe fn paste_make_sample(pb: *mut paste_buffer) -> String {
    // SAFETY: as the caller says.
    unsafe { (*pb).sample() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn buffer(name: &str, order: u32, automatic: bool) -> Box<paste_buffer> {
        Box::new(paste_buffer {
            data: Vec::new(),
            name: name.to_string(),
            created: 0,
            automatic,
            order,
        })
    }

    fn store() -> PasteStore {
        let mut store = PasteStore::new();
        for (name, automatic) in [("b", true), ("a", false), ("c", true), ("A", true)] {
            let order = store.take_order();
            store.insert(buffer(name, order, automatic));
        }
        store
    }

    fn newest_first(store: &PasteStore) -> Vec<String> {
        let mut names = Vec::new();
        let mut after = None;
        while let Some(pb) = store.walk(after) {
            names.push(pb.name.clone());
            after = Some(pb.order);
        }
        names
    }

    #[test]
    fn walk_goes_from_the_newest_to_the_oldest() {
        assert_eq!(newest_first(&store()), ["A", "c", "a", "b"]);
        assert!(PasteStore::new().walk(None).is_none());
        assert!(PasteStore::new().is_empty());
    }

    #[test]
    fn walk_back_goes_from_the_oldest_to_the_newest() {
        let store = store();
        let mut names = Vec::new();
        let mut after = None;
        while let Some(pb) = store.walk_back(after) {
            names.push(pb.name.clone());
            after = Some(pb.order);
        }
        assert_eq!(names, ["b", "a", "c", "A"]);
    }

    #[test]
    fn top_is_the_newest_automatic_buffer() {
        let mut store = store();
        assert_eq!(store.top().unwrap().name, "A");
        store.remove("A");
        store.remove("c");
        assert_eq!(store.top().unwrap().name, "b");
        store.remove("b");
        // A buffer that is not automatic is never the top.
        assert!(store.top().is_none());
        assert!(!store.is_empty());
    }

    #[test]
    fn names_are_found_in_strcmp_order_of_bytes() {
        let store = store();
        let names: Vec<_> = store.by_name.keys().cloned().collect();
        assert_eq!(names, ["A", "a", "b", "c"]);
        assert_eq!(store.get("c").unwrap().order, 2);
        assert!(store.get("C").is_none());
    }

    #[test]
    fn the_number_of_automatic_buffers_follows_insert_remove_and_rename() {
        let mut store = store();
        assert_eq!(store.num_automatic, 3);
        store.remove("a");
        assert_eq!(store.num_automatic, 3);
        store.remove("b");
        assert_eq!(store.num_automatic, 2);
        store.rename("c", "d".to_string());
        assert_eq!(store.num_automatic, 1);
        let renamed = store.get("d").unwrap();
        assert_eq!((renamed.automatic, renamed.order), (false, 2));
        assert!(store.get("c").is_none());
        // The list by order has the new name for the same place.
        assert_eq!(newest_first(&store), ["A", "d"]);
        // A buffer that is not automatic does not count again.
        store.rename("d", "e".to_string());
        assert_eq!(store.num_automatic, 1);
    }

    #[test]
    fn rename_of_an_unknown_name_changes_nothing() {
        let mut store = store();
        store.rename("zz", "y".to_string());
        assert_eq!(newest_first(&store), ["A", "c", "a", "b"]);
        assert_eq!(store.num_automatic, 3);
    }

    #[test]
    fn automatic_names_skip_names_that_exist() {
        let mut store = PasteStore::new();
        store.insert(buffer("buffer0", 0, false));
        store.insert(buffer("buffer2", 1, false));
        assert_eq!(store.next_automatic_name(b"buffer"), "buffer1");
        assert_eq!(store.next_automatic_name(b"buffer"), "buffer3");
        // The prefix is any bytes, up to the first NUL.
        assert_eq!(store.next_automatic_name(b"x\0y"), "x4");
        assert_eq!(store.next_automatic_name(b"\xff"), "%s-invalid-utf85");
    }

    #[test]
    fn the_counters_wrap_as_c_unsigned_integers() {
        let mut store = PasteStore::new();
        store.next_order = u32::MAX;
        assert_eq!(store.take_order(), u32::MAX);
        assert_eq!(store.take_order(), 0);
        store.next_index = u32::MAX;
        assert_eq!(store.next_automatic_name(b"b"), "b4294967295");
        assert_eq!(store.next_automatic_name(b"b"), "b0");
    }

    #[test]
    fn an_entry_does_not_move_when_others_change() {
        let mut store = store();
        let before = std::ptr::from_ref(store.get("b").unwrap());
        for i in 10..300 {
            store.insert(buffer(&format!("n{i}"), i, false));
        }
        assert_eq!(std::ptr::from_ref(store.get("b").unwrap()), before);
    }

    // The tests below use the store of the thread, which no other test shares.

    thread_local! {
        static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// Writes the event, the buffer, and if the buffer is in the store: the store is not
    /// borrowed while an event runs, and a deleted buffer is still there when its event runs.
    unsafe fn cb_log(name: &str, ep: &event_payload, _data: *mut c_void) {
        let pbname = event_payload_get_string(ep, "paste_buffer")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let present = with_paste(|store| store.get(&pbname).is_some());
        LOG.with_borrow_mut(|log| log.push(format!("{name} {pbname} {present}")));
    }

    fn watch() {
        for name in ["paste-buffer-deleted", "paste-buffer-changed"] {
            // SAFETY: the callback does not read its data, which is null.
            unsafe { events_add_sink(name, cb_log, null_mut()) };
        }
    }

    fn events() -> Vec<String> {
        LOG.with_borrow_mut(std::mem::take)
    }

    fn list() -> Vec<String> {
        with_paste(newest_first)
    }

    fn data(name: &str) -> Vec<u8> {
        with_paste(|store| store.get(name).unwrap().data.clone())
    }

    #[test]
    fn set_replaces_a_buffer_of_the_same_name_and_the_new_one_is_the_newest() {
        watch();
        paste_set_bytes(b"one", Some(b"a")).unwrap();
        paste_set_bytes(b"two", Some(b"b")).unwrap();
        assert_eq!(
            events(),
            ["paste-buffer-changed a true", "paste-buffer-changed b true"]
        );
        paste_set_bytes(b"three", Some(b"a")).unwrap();
        assert_eq!(list(), ["a", "b"]);
        assert_eq!(data("a"), b"three");
        assert_eq!(
            events(),
            ["paste-buffer-deleted a true", "paste-buffer-changed a true"]
        );
        // A name is cleaned as other names are.
        paste_set_bytes(b"x", Some(b"c\\d")).unwrap();
        assert_eq!(list(), ["c\\\\d", "a", "b"]);
    }

    #[test]
    fn add_makes_automatic_buffers_and_the_newest_is_the_top() {
        paste_add_limit(b"buffer", b"x", 50);
        paste_add_limit(b"buffer", b"y", 50);
        assert_eq!(list(), ["buffer1", "buffer0"]);
        assert_eq!(
            with_paste(|store| store.top().unwrap().name.clone()),
            "buffer1"
        );
        assert_eq!(with_paste(|store| store.num_automatic), 2);
    }

    #[test]
    fn set_with_no_data_or_a_bad_name_adds_nothing() {
        assert_eq!(paste_set_bytes(b"", Some(b"a")), Ok(()));
        // The data is checked before the name.
        assert_eq!(paste_set_bytes(b"", Some(b"")), Ok(()));
        assert_eq!(
            paste_set_bytes(b"x", Some(b"")),
            Err(b"empty buffer name".to_vec())
        );
        assert_eq!(
            paste_set_bytes(b"x", Some(b"a\xffb")),
            Err(b"invalid buffer name: a\xffb".to_vec())
        );
        assert_eq!(
            paste_set_bytes(b"x", Some(b"a\0b")),
            Err(b"invalid buffer name: a\0b".to_vec())
        );
        assert!(list().is_empty());
    }

    #[test]
    fn add_deletes_the_oldest_automatic_buffers_over_the_limit() {
        watch();
        paste_set_bytes(b"n", Some(b"named")).unwrap();
        for text in [b"1", b"2", b"3"] {
            paste_add_limit(b"buffer", text, 2);
        }
        // The named buffer stays; buffer0 was deleted when buffer2 came.
        assert_eq!(list(), ["buffer2", "buffer1", "named"]);
        assert_eq!(
            events(),
            [
                "paste-buffer-changed named true",
                "paste-buffer-changed buffer0 true",
                "paste-buffer-changed buffer1 true",
                "paste-buffer-deleted buffer0 true",
                "paste-buffer-changed buffer2 true",
            ]
        );
        // A limit of 0 deletes all of them before the new one.
        paste_add_limit(b"buffer", b"4", 0);
        assert_eq!(list(), ["buffer3", "named"]);
        // Data with no bytes adds nothing.
        paste_add_limit(b"buffer", b"", 0);
        assert_eq!(list(), ["buffer3", "named"]);
    }

    #[test]
    fn rename_gives_the_buffer_a_name_and_it_is_no_longer_automatic() {
        watch();
        paste_add_limit(b"buffer", b"x", 50);
        paste_add_limit(b"buffer", b"y", 50);
        events();
        assert_eq!(paste_rename_bytes(Some("buffer0"), Some(b"kept")), Ok(()));
        assert_eq!(list(), ["buffer1", "kept"]);
        assert_eq!(with_paste(|store| store.num_automatic), 1);
        assert_eq!(
            events(),
            [
                "paste-buffer-deleted buffer0 false",
                "paste-buffer-changed kept true"
            ]
        );
        // Onto a name that exists: that buffer is deleted first.
        assert_eq!(paste_rename_bytes(Some("buffer1"), Some(b"kept")), Ok(()));
        assert_eq!(list(), ["kept"]);
        assert_eq!(data("kept"), b"y");
        assert_eq!(
            events(),
            [
                "paste-buffer-deleted kept true",
                "paste-buffer-deleted buffer1 false",
                "paste-buffer-changed kept true",
            ]
        );
        // The same name: no change and no event.
        assert_eq!(paste_rename_bytes(Some("kept"), Some(b"kept")), Ok(()));
        assert!(events().is_empty());
    }

    #[test]
    fn rename_errors() {
        paste_set_bytes(b"x", Some(b"a")).unwrap();
        let err = |old, new| paste_rename_bytes(old, new).unwrap_err();
        assert_eq!(err(None, Some(b"b")), b"no buffer");
        assert_eq!(err(Some(""), Some(b"b")), b"no buffer");
        assert_eq!(err(Some("a"), None), b"new name is empty");
        assert_eq!(err(Some("a"), Some(b"")), b"new name is empty");
        assert_eq!(
            err(Some("a"), Some(b"b\xff")),
            b"invalid buffer name: b\xff"
        );
        assert_eq!(err(Some("zz"), Some(b"b")), b"no buffer zz");
        // The order of the checks: the old name is checked before the new one is cleaned.
        assert_eq!(err(None, None), b"no buffer");
        assert_eq!(list(), ["a"]);
    }

    #[test]
    fn replace_changes_the_data_and_fires_one_event() {
        watch();
        paste_set_bytes(b"old", Some(b"a")).unwrap();
        events();
        paste_replace_bytes("a", b"new data");
        assert_eq!(data("a"), b"new data");
        assert_eq!(events(), ["paste-buffer-changed a true"]);
    }

    #[test]
    fn free_fires_the_event_before_the_buffer_goes() {
        watch();
        paste_set_bytes(b"x", Some(b"a")).unwrap();
        events();
        paste_free_name("a");
        assert!(list().is_empty());
        assert_eq!(events(), ["paste-buffer-deleted a true"]);
    }

    #[test]
    fn sample_is_cut_at_200_bytes_and_shows_control_bytes() {
        let sample = |data: &[u8]| {
            paste_buffer {
                data: data.to_vec(),
                ..*buffer("s", 0, false)
            }
            .sample()
        };
        assert_eq!(sample(b"a\tb\nc\\"), "a\\tb\\nc\\\\");
        assert_eq!(sample(&[b'x'; 200]), "x".repeat(200));
        assert_eq!(sample(&[b'x'; 201]), format!("{}...", "x".repeat(200)));
        // The text is longer than 200 bytes when the bytes are shown: it gets the dots.
        assert_eq!(sample(&[b'\n'; 150]), format!("{}...", "\\n".repeat(150)));
    }

    #[test]
    #[should_panic(expected = "already")]
    fn a_nested_scope_panics() {
        with_paste(|_| with_paste_mut(|_| ()));
    }
}
