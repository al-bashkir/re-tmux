// Copyright (c) 2026 Ilya Priven <ikon@google.com>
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
#![forbid(unsafe_code)]
//! The Linux session keyring of the server (C: `compat/keyring-linux.c`).

use libc::{KEY_SPEC_SESSION_KEYRING, KEY_SPEC_THREAD_KEYRING, KEY_SPEC_USER_KEYRING};

use crate::log::log_debug;
use crate::sys::{Keyctl, keyctl};

/// The keys of the session keyring: none if it cannot be read.
fn session_keys() -> Vec<i32> {
    let mut keys = Vec::new();
    // KEYCTL_READ returns the full size; retry if keys were added.
    loop {
        match keyctl(Keyctl::Read(KEY_SPEC_SESSION_KEYRING, &mut keys)) {
            Ok(size) => {
                let n = size / size_of::<i32>();
                if n <= keys.len() {
                    keys.truncate(n);
                    return keys;
                }
                keys.resize(n, 0);
            }
            Err(_) => return Vec::new(),
        }
    }
}

/// Create a new session keyring since the current one belongs to the login session which we're
/// meant to outlive (and `pam_keyinit(8)` is likely to revoke the login session's keyring when it
/// ends). Link the keys from the current session keyring into it so they remain available after
/// that.
pub(crate) fn fork_session_keyring() {
    let keys = session_keys();

    // Link the current session keyring into the thread keyring so we still possess its keys (and
    // so are allowed to link them) after leaving it.
    if let Err(e) = keyctl(Keyctl::Link(
        KEY_SPEC_SESSION_KEYRING,
        KEY_SPEC_THREAD_KEYRING,
    )) {
        log_debug!("fork_session_keyring: link failed: {e}");
    }

    match keyctl(Keyctl::JoinNewSession) {
        Ok(_) => {
            for key in keys {
                if let Err(e) = keyctl(Keyctl::Link(key, KEY_SPEC_SESSION_KEYRING)) {
                    log_debug!("fork_session_keyring: link {key} failed: {e}");
                }
            }
            if let Err(e) = keyctl(Keyctl::Link(
                KEY_SPEC_USER_KEYRING,
                KEY_SPEC_SESSION_KEYRING,
            )) {
                log_debug!("fork_session_keyring: link failed: {e}");
            }
        }
        Err(e) => log_debug!("fork_session_keyring: join failed: {e}"),
    }
    // C ignores the result.
    let _ = keyctl(Keyctl::Clear(KEY_SPEC_THREAD_KEYRING));
}
