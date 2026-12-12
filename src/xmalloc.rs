// Author: Tatu Ylonen <ylo@cs.hut.fi>
// Copyright (c) 1995 Tatu Ylonen <ylo@cs.hut.fi>, Espoo, Finland
//                    All rights reserved
// Versions of malloc and friends that check their results, and never return
// failure (they call fatalx if they encounter an error).
//
// As far as I am concerned, the code I have written for this software
// can be used freely for any purpose.  Any derived versions of this
// software must be clearly marked as such, and if the derived work is
// incompatible with the protocol description in the RFC file, it must be
// called by a name other than "ssh" or "Secure Shell".
use std::{
    ffi::{CStr, c_void},
    mem::MaybeUninit,
    ptr::NonNull,
};

use crate::{compat::reallocarray::reallocarray, fatal, fatalx};

pub fn xmalloc(size: usize) -> NonNull<c_void> {
    debug_assert_ne!(size, 0, "xmalloc: zero size");

    // Allocate using max_align_t to have the same allignment as malloc.
    // We allocate a bit too much when size is not a multiple of max_align_t.
    let count = size.div_ceil(size_of::<libc::max_align_t>());
    let alloc = vec![MaybeUninit::<libc::max_align_t>::uninit(); count].into_boxed_slice();
    NonNull::new(Box::into_raw(alloc))
        .expect("box pointer is not null")
        .cast()
}

pub fn xcalloc(nmemb: usize, size: usize) -> NonNull<c_void> {
    debug_assert!(size != 0 && nmemb != 0, "xcalloc: zero size");

    if nmemb != 0 && usize::MAX / nmemb < size {
        fatalx("xcalloc: nmemb * size > SIZE_MAX");
    }
    NonNull::new(unsafe { ::libc::calloc(nmemb, size) })
        .unwrap_or_else(|| fatal(&format!("xcalloc: allocating {} bytes", size * nmemb)))
}

pub fn xcalloc_<T>(nmemb: usize) -> NonNull<T> {
    xcalloc(nmemb, size_of::<T>()).cast()
}

/// A `Box` of `T` made from zero bytes, as `xcalloc_` makes it (for a struct that a table owns).
///
/// # Safety
/// All zero bytes are a valid `T`.
pub unsafe fn xcalloc_box<T>() -> Box<T> {
    // SAFETY: the caller promises that zero bytes are a valid `T`.
    unsafe { Box::<T>::new_zeroed().assume_init() }
}

pub unsafe fn xcalloc1<'a, T>() -> &'a mut T {
    let mut ptr: NonNull<T> = xcalloc(1, size_of::<T>()).cast();
    unsafe { ptr.as_mut() }
}

pub unsafe fn xreallocarray(ptr: *mut c_void, nmemb: usize, size: usize) -> NonNull<c_void> {
    unsafe { xreallocarray_old(ptr, nmemb, size) }
}

pub unsafe fn xreallocarray_old<T>(ptr: *mut T, nmemb: usize, size: usize) -> NonNull<T> {
    unsafe {
        if nmemb == 0 || size == 0 {
            fatalx("xreallocarray: zero size");
        }

        match NonNull::new(reallocarray(ptr as _, nmemb, size)) {
            None => fatal(&format!(
                "xreallocarray: allocating {} bytes",
                size.wrapping_mul(nmemb)
            )),
            Some(new_ptr) => new_ptr.cast(),
        }
    }
}

pub unsafe fn xstrdup(str: *const u8) -> NonNull<u8> {
    NonNull::new(unsafe { crate::libc::strdup(str) }).unwrap_or_else(|| fatal("xstrdup"))
}

pub fn xstrdup_(str: &CStr) -> NonNull<u8> {
    unsafe { xstrdup(str.as_ptr().cast()) }
}

/// Copy the bytes to new memory, with a NUL after them: for code that still frees a string with
/// `free_`.
pub fn xstrdup_bytes(bytes: &[u8]) -> NonNull<u8> {
    let out = xmalloc(bytes.len() + 1).cast::<u8>();
    // SAFETY: out has room for the bytes and the NUL, and it is new memory.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_ptr(), bytes.len());
        out.as_ptr().add(bytes.len()).write(b'\0');
    }
    out
}

macro_rules! format_nul {
   ($fmt:literal $(, $args:expr)* $(,)?) => {
        crate::xmalloc::format_nul_(format_args!($fmt $(, $args)*))
    };
}
pub(crate) use format_nul;
pub(crate) fn format_nul_(args: std::fmt::Arguments) -> *mut u8 {
    let mut s = args.to_string();
    s.push('\0');
    s.leak().as_mut_ptr()
}
