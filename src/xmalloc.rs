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
#![expect(unsafe_code, reason = "not converted yet")]
use std::{ffi::c_void, ptr::NonNull};

use crate::{fatal, fatalx};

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
