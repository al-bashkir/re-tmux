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
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Unbounded};

use crate::options_::*;
use crate::server_state::{with_paste, with_paste_mut};
use crate::*;

pub struct paste_buffer {
    pub data: *mut u8,
    pub size: usize,

    pub name: String,
    pub created: time_t,
    pub automatic: i32,
    pub order: u32,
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
            .find(|pb| pb.automatic != 0)
    }

    /// The order of the next buffer. It wraps as a C `u_int` does.
    fn take_order(&mut self) -> u32 {
        let order = self.next_order;
        self.next_order = order.wrapping_add(1);
        order
    }

    /// Add a buffer to both maps.
    fn insert(&mut self, pb: Box<paste_buffer>) {
        if pb.automatic != 0 {
            self.num_automatic = self.num_automatic.wrapping_add(1);
        }
        self.by_order.insert(Reverse(pb.order), pb.name.clone());
        self.by_name.insert(pb.name.clone(), pb);
    }

    /// Take a buffer out of both maps.
    fn remove(&mut self, name: &str) -> Option<Box<paste_buffer>> {
        let pb = self.by_name.remove(name)?;
        self.by_order.remove(&Reverse(pb.order));
        if pb.automatic != 0 {
            self.num_automatic = self.num_automatic.wrapping_sub(1);
        }
        Some(pb)
    }

    /// Give the buffer `old` the name `new`. It is no longer automatic.
    fn rename(&mut self, old: &str, new: String) {
        let Some(mut pb) = self.by_name.remove(old) else {
            return;
        };
        if pb.automatic != 0 {
            self.num_automatic = self.num_automatic.wrapping_sub(1);
        }
        pb.automatic = 0;
        pb.name.clone_from(&new);
        self.by_order.insert(Reverse(pb.order), new.clone());
        self.by_name.insert(new, pb);
    }

    /// The name of the next automatic buffer: the prefix and a number that no buffer has.
    fn next_automatic_name(&mut self, prefix: *const u8) -> String {
        loop {
            let tmp = self.next_index;
            // SAFETY: `prefix` is a valid C string, as `paste_add` says.
            let name = format!("{}{}", unsafe { _s(prefix) }, tmp);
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

unsafe fn paste_fire_event(name: &str, pbname: &str) {
    let mut ep = event_payload_create();
    event_payload_set_string(&mut ep, "paste_buffer", pbname.as_bytes());
    // SAFETY: the payload has no references.
    unsafe { events_fire(name, ep) };
}

pub unsafe fn paste_buffer_name<'a>(pb: NonNull<paste_buffer>) -> &'a str {
    unsafe { &(*pb.as_ptr()).name }
}

pub unsafe fn paste_buffer_order(pb: NonNull<paste_buffer>) -> u32 {
    unsafe { (*pb.as_ptr()).order }
}

pub unsafe fn paste_buffer_created(pb: NonNull<paste_buffer>) -> time_t {
    unsafe { (*pb.as_ptr()).created }
}

pub unsafe fn paste_buffer_data(pb: *mut paste_buffer, size: *mut usize) -> *const u8 {
    unsafe {
        if !size.is_null() {
            *size = (*pb).size;
        }
        (*pb).data
    }
}
// all usages seen pass in a param and don't use null, so we can remove the check
pub unsafe fn paste_buffer_data_(pb: NonNull<paste_buffer>, size: &mut usize) -> *const u8 {
    unsafe {
        *size = (*pb.as_ptr()).size;
        (*pb.as_ptr()).data
    }
}

/// The buffer after `pb` from the newest to the oldest, the newest for null (adapter for old
/// callers). The pointer is valid until the buffer is freed.
pub unsafe fn paste_walk(pb: *mut paste_buffer) -> *mut paste_buffer {
    // SAFETY: `pb` is null or a buffer of the store, as the caller says.
    let after = unsafe { pb.as_ref() }.map(|pb| pb.order);
    with_paste(|store| buffer_ptr(store.walk(after)))
}

pub unsafe fn paste_is_empty() -> bool {
    with_paste(PasteStore::is_empty)
}

/// Get the most recent automatic buffer; `name` gets a copy of its name (the buffer may be freed
/// while the name is used).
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

pub unsafe fn paste_get_name(name: Option<&str>) -> *mut paste_buffer {
    let Some(name) = name else {
        return null_mut();
    };
    if name.is_empty() {
        return null_mut();
    }
    with_paste(|store| buffer_ptr(store.get(name)))
}

pub unsafe fn paste_free(pb: NonNull<paste_buffer>) {
    unsafe {
        // The name is copied: the buffer is freed below, and the event handlers run first.
        let name = (*pb.as_ptr()).name.clone();
        paste_fire_event("paste-buffer-deleted", &name);

        if let Some(pb) = with_paste_mut(|store| store.remove(&name)) {
            free_(pb.data);
        }
    }
}

pub unsafe fn paste_add(mut prefix: *const u8, data: *mut u8, size: usize) {
    unsafe {
        if prefix.is_null() {
            prefix = c!("buffer");
        }

        if size == 0 {
            free_(data);
            return;
        }

        // Free the oldest automatic buffers while there are too many: from the oldest to the
        // newest, until the number is below the limit.
        let limit = options_get_number_(GLOBAL_OPTIONS, "buffer-limit");
        let mut cursor = None;
        loop {
            let victim = with_paste(|store| {
                if (store.num_automatic as i64) < limit {
                    return None;
                }
                store
                    .walk_back(cursor)
                    .map(|pb| (pb.order, pb.name.clone(), pb.automatic != 0))
            });
            let Some((order, name, automatic)) = victim else {
                break;
            };
            cursor = Some(order);
            if automatic && let Some(pb) = NonNull::new(paste_get_name(Some(&name))) {
                paste_free(pb);
            }
        }

        let name = with_paste_mut(|store| {
            let order = store.take_order();
            let name = store.next_automatic_name(prefix);
            store.insert(Box::new(paste_buffer {
                data,
                size,
                name: name.clone(),
                created: libc::time(null_mut()),
                automatic: 1,
                order,
            }));
            name
        });

        paste_fire_event("paste-buffer-changed", &name);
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
fn paste_invalid_name(name: &[u8]) -> *mut u8 {
    let mut msg = b"invalid buffer name: ".to_vec();
    msg.extend_from_slice(name);
    msg.push(b'\0');
    // SAFETY: msg ends with a NUL byte and lives until xstrdup has copied it.
    unsafe { xstrdup(msg.as_ptr()).as_ptr() }
}

pub unsafe fn paste_rename(
    oldname: Option<&str>,
    newname: Option<&[u8]>,
    cause: *mut *mut u8,
) -> i32 {
    unsafe {
        if !cause.is_null() {
            *cause = null_mut();
        }

        if oldname.is_none_or(str::is_empty) {
            if !cause.is_null() {
                *cause = xstrdup_(c"no buffer").as_ptr();
            }
            return -1;
        }
        if newname.is_none_or(<[u8]>::is_empty) {
            if !cause.is_null() {
                *cause = xstrdup_(c"new name is empty").as_ptr();
            }
            return -1;
        }

        let newname = newname.unwrap();
        let Some(name) = paste_clean_name(newname) else {
            if !cause.is_null() {
                *cause = paste_invalid_name(newname);
            }
            return -1;
        };

        let pb = paste_get_name(oldname);
        if pb.is_null() {
            if !cause.is_null() {
                *cause = format_nul!("no buffer {}", oldname.unwrap());
            }
            return -1;
        }

        let pb_new = paste_get_name(Some(&name));
        if pb_new == pb {
            return 0;
        }
        if let Some(pb_new) = NonNull::new(pb_new) {
            paste_free(pb_new);
        }

        with_paste_mut(|store| store.rename(oldname.unwrap_or_default(), name.clone()));

        paste_fire_event("paste-buffer-deleted", oldname.unwrap_or_default());
        paste_fire_event("paste-buffer-changed", &name);
    }
    0
}

pub unsafe fn paste_set(
    data: *mut u8,
    size: usize,
    name: Option<&[u8]>,
    cause: *mut *mut u8,
) -> i32 {
    unsafe {
        if !cause.is_null() {
            *cause = null_mut();
        }

        if size == 0 {
            free_(data);
            return 0;
        }
        let Some(name) = name else {
            paste_add(null_mut(), data, size);
            return 0;
        };

        if name.is_empty() {
            if !cause.is_null() {
                *cause = xstrdup_(c"empty buffer name").as_ptr();
            }
            return -1;
        }

        let Some(name) = paste_clean_name(name) else {
            if !cause.is_null() {
                *cause = paste_invalid_name(name);
            }
            return -1;
        };

        // The order is taken before the old buffer of this name is freed.
        let order = with_paste_mut(PasteStore::take_order);

        if let Some(old) = NonNull::new(paste_get_name(Some(&name))) {
            paste_free(old);
        }

        with_paste_mut(|store| {
            store.insert(Box::new(paste_buffer {
                data,
                size,
                name: name.clone(),
                created: libc::time(null_mut()),
                automatic: 0,
                order,
            }));
        });

        paste_fire_event("paste-buffer-changed", &name);
    }
    0
}

pub unsafe fn paste_replace(pb: NonNull<paste_buffer>, data: *mut u8, size: usize) {
    unsafe {
        // The name is copied: the buffer is changed through the store.
        let name = (*pb.as_ptr()).name.clone();
        with_paste_mut(|store| {
            if let Some(pb) = store.get_mut(&name) {
                free_(pb.data);
                pb.data = data;
                pb.size = size;
            }
        });

        paste_fire_event("paste-buffer-changed", &name);
    }
}

pub unsafe fn paste_make_sample(pb: *mut paste_buffer) -> String {
    unsafe {
        let width = 200;

        let mut len = (*pb).size;
        if len > width {
            len = width;
        }
        let mut buf: Vec<u8> = Vec::with_capacity(len * (4 + 4));

        let data: &[u8] = if len == 0 {
            &[]
        } else {
            // SAFETY: the paste buffer owns size bytes at data.
            std::slice::from_raw_parts((*pb).data, len)
        };
        utf8_strvis(
            &mut buf,
            data,
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL,
        );
        if (*pb).size > width || buf.len() > width {
            buf.extend(b"...");
        }
        String::from_utf8(buf).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(name: &str, order: u32, automatic: bool) -> Box<paste_buffer> {
        Box::new(paste_buffer {
            data: null_mut(),
            size: 0,
            name: name.to_string(),
            created: 0,
            automatic: automatic as i32,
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
        assert_eq!((renamed.automatic, renamed.order), (0, 2));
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
        assert_eq!(store.next_automatic_name(c!("buffer")), "buffer1");
        assert_eq!(store.next_automatic_name(c!("buffer")), "buffer3");
        // The prefix is any C string.
        assert_eq!(store.next_automatic_name(c!("x")), "x4");
    }

    #[test]
    fn the_counters_wrap_as_c_unsigned_integers() {
        let mut store = PasteStore::new();
        store.next_order = u32::MAX;
        assert_eq!(store.take_order(), u32::MAX);
        assert_eq!(store.take_order(), 0);
        store.next_index = u32::MAX;
        assert_eq!(store.next_automatic_name(c!("b")), "b4294967295");
        assert_eq!(store.next_automatic_name(c!("b")), "b0");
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
}
