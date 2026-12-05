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

use std::collections::BTreeMap;

use crate::options_::*;
use crate::*;

/// The text a C function reads from `bytes`: up to the first NUL.
fn c_string(bytes: &[u8]) -> CString {
    CString::new(until_nul(bytes)).unwrap_or_default()
}

/// An environment variable. A name is never empty of its NUL and has no `=` that
/// `Environ::put` could have cut. The value is `None` for a variable that is removed
/// (`set-environment -r`): it shows as `-NAME` and is not given to a child.
pub struct EnvironEntry {
    name: CString,
    value: Option<CString>,
    pub flags: environ_flags,
}

impl EnvironEntry {
    pub fn name(&self) -> &[u8] {
        self.name.to_bytes()
    }

    pub fn value(&self) -> Option<&[u8]> {
        self.value.as_ref().map(|v| v.to_bytes())
    }

    /// The name as a C string (adapter for code that reads C strings).
    pub fn name_ptr(&self) -> *const u8 {
        self.name.as_ptr().cast()
    }

    /// The value as a C string, null for a removed variable (adapter for code that reads C
    /// strings).
    pub fn value_ptr(&self) -> *const u8 {
        self.value.as_ref().map_or(null(), |v| v.as_ptr().cast())
    }
}

/// A set of environment variables, in `strcmp` order of their names.
///
/// The entries are boxed: old code holds a pointer to an entry (from `environ_find`) while it
/// reads the entry, and a box does not move when the map changes.
#[derive(Default)]
pub struct Environ {
    entries: BTreeMap<Vec<u8>, Box<EnvironEntry>>,
}

impl Environ {
    pub fn new() -> Self {
        Self::default()
    }

    /// The variables, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &EnvironEntry> {
        self.entries.values().map(|entry| &**entry)
    }

    /// The variable of a name. The name ends at its first NUL, as a C string does.
    pub fn find(&self, name: &[u8]) -> Option<&EnvironEntry> {
        self.entries.get(until_nul(name)).map(|entry| &**entry)
    }

    /// Set a variable. The name and the value end at their first NUL.
    pub fn set(&mut self, name: &[u8], flags: environ_flags, value: &[u8]) {
        let name = until_nul(name);
        let value = Some(c_string(value));
        match self.entries.get_mut(name) {
            Some(entry) => {
                entry.flags = flags;
                entry.value = value;
            }
            None => {
                self.entries.insert(
                    name.to_vec(),
                    Box::new(EnvironEntry {
                        name: c_string(name),
                        value,
                        flags,
                    }),
                );
            }
        }
    }

    /// Mark a variable as removed. A new variable has no flags; an old one keeps its flags.
    pub fn clear(&mut self, name: &[u8]) {
        let name = until_nul(name);
        match self.entries.get_mut(name) {
            Some(entry) => entry.value = None,
            None => {
                self.entries.insert(
                    name.to_vec(),
                    Box::new(EnvironEntry {
                        name: c_string(name),
                        value: None,
                        flags: environ_flags::empty(),
                    }),
                );
            }
        }
    }

    /// Set a variable from `NAME=value`. Text without `=` does nothing.
    pub fn put(&mut self, var: &[u8], flags: environ_flags) {
        let var = until_nul(var);
        if let Some(eq) = var.iter().position(|&b| b == b'=') {
            self.set(&var[..eq], flags, &var[eq + 1..]);
        }
    }

    /// Delete a variable.
    pub fn unset(&mut self, name: &[u8]) {
        self.entries.remove(until_nul(name));
    }

    /// Copy the variables to `dst`, a removed variable as a removed variable.
    pub fn copy_to(&self, dst: &mut Environ) {
        for entry in self.iter() {
            match entry.value() {
                Some(value) => dst.set(entry.name(), entry.flags, value),
                None => dst.clear(entry.name()),
            }
        }
    }
}

pub fn environ_create() -> NonNull<Environ> {
    NonNull::from(Box::leak(Box::new(Environ::new())))
}

/// Free an environment made by `environ_create` (adapter for old callers). A null pointer does
/// nothing.
///
/// # Safety
/// `env` is null or from `environ_create`, and nothing uses it after this.
pub unsafe fn environ_free(env: *mut Environ) {
    if !env.is_null() {
        // SAFETY: as the caller says, `env` came from `Box::leak` in `environ_create`.
        drop(unsafe { Box::from_raw(env) });
    }
}

/// Copy the variables of `srcenv` to `dstenv` (adapter for old callers).
///
/// # Safety
/// Both are valid pointers to an `Environ` that nothing else uses during the call.
pub unsafe fn environ_copy(srcenv: *mut Environ, dstenv: *mut Environ) {
    // With the same environment each variable would be set to what it has: nothing changes.
    if srcenv != dstenv {
        // SAFETY: as the caller says, and the two are not the same.
        unsafe { (*srcenv).copy_to(&mut *dstenv) };
    }
}

/// The variable of a name, null if there is none (adapter for old callers). The pointer is valid
/// until the variable is changed or deleted.
///
/// # Safety
/// `env` is a valid pointer to an `Environ`; `name` is a valid C string.
pub unsafe fn environ_find(env: *mut Environ, name: *const u8) -> *const EnvironEntry {
    // SAFETY: as the caller says.
    let (env, name) = unsafe { (&*env, CStr::from_ptr(name.cast()).to_bytes()) };
    env.find(name).map_or(null(), std::ptr::from_ref)
}

macro_rules! environ_set {
   ($env:expr, $name:expr, $flags:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::environ_::environ_set_($env, $name, $flags, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use environ_set;

/// Set a variable to a formatted text (adapter for `environ_set!`).
///
/// # Safety
/// As `environ_set_cstr`.
pub unsafe fn environ_set_(
    env: *mut Environ,
    name: *const u8,
    flags: environ_flags,
    args: std::fmt::Arguments,
) {
    let mut s = args.to_string().into_bytes();
    s.push(b'\0');
    // SAFETY: as the caller says; `s` ends with a NUL.
    unsafe { environ_set_cstr(env, name, flags, s.as_ptr()) };
}

/// Set a variable from a C string, keeping its bytes as they are (adapter for old callers).
///
/// # Safety
/// `env` is a valid pointer to an `Environ`; `name` and `value` are valid C strings.
pub unsafe fn environ_set_cstr(
    env: *mut Environ,
    name: *const u8,
    flags: environ_flags,
    value: *const u8,
) {
    // SAFETY: as the caller says.
    unsafe {
        (*env).set(
            CStr::from_ptr(name.cast()).to_bytes(),
            flags,
            CStr::from_ptr(value.cast()).to_bytes(),
        );
    }
}

/// Mark a variable as removed (adapter for old callers).
///
/// # Safety
/// `env` is a valid pointer to an `Environ`; `name` is a valid C string.
pub unsafe fn environ_clear(env: *mut Environ, name: *const u8) {
    // SAFETY: as the caller says.
    unsafe { (*env).clear(CStr::from_ptr(name.cast()).to_bytes()) };
}

/// Set a variable from `NAME=value` (adapter for old callers).
///
/// # Safety
/// `env` is a valid pointer to an `Environ`; `var` is a valid C string.
pub unsafe fn environ_put(env: *mut Environ, var: *const u8, flags: environ_flags) {
    // SAFETY: as the caller says.
    unsafe { (*env).put(CStr::from_ptr(var.cast()).to_bytes(), flags) };
}

/// Delete a variable (adapter for old callers).
///
/// # Safety
/// `env` is a valid pointer to an `Environ`; `name` is a valid C string.
pub unsafe fn environ_unset(env: *mut Environ, name: *const u8) {
    // SAFETY: as the caller says.
    unsafe { (*env).unset(CStr::from_ptr(name.cast()).to_bytes()) };
}

/// # Safety
/// `oo`, `src` and `dst` are valid pointers; `src` and `dst` are not the same environment.
pub unsafe fn environ_update(oo: *mut options, src: *mut Environ, dst: *mut Environ) {
    // SAFETY: as the caller says.
    unsafe {
        let mut found;

        let o = options_get(&mut *oo, "update-environment");
        if o.is_null() {
            return;
        }
        let mut a = options_array_first(o);
        while !a.is_null() {
            let ov = options_array_item_value(a);
            found = false;
            for envent in (*src).iter() {
                if libc::fnmatch((*ov).string, envent.name_ptr(), 0) == 0 {
                    environ_set!(
                        dst,
                        envent.name_ptr(),
                        environ_flags::empty(),
                        "{}",
                        _s(envent.value_ptr()),
                    );
                    found = true;
                }
            }
            if !found {
                environ_clear(dst, (*ov).string);
            }
            a = options_array_next(a);
        }
    }
}

/// Make the environment of this process the variables of `env`.
///
/// # Safety
/// Call it in a child after fork: it changes the environment of the process, which another
/// thread must not read, and `env` is a valid pointer to an `Environ`.
pub unsafe fn environ_push(env: *mut Environ) {
    // SAFETY: as the caller says; `environ` is the C array of variables, and a new empty array
    // starts the environment of the child.
    unsafe {
        environ = xcalloc_::<*mut u8>(1).as_ptr();
        for envent in (*env).iter() {
            if envent.value().is_some()
                && !envent.name().is_empty()
                && !envent.flags.intersects(ENVIRON_HIDDEN)
            {
                std::env::set_var(
                    cstr_to_os(envent.name_ptr()),
                    cstr_to_os(envent.value_ptr()),
                );
            }
        }
    }
}

macro_rules! environ_log {
   ($env:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::environ_::environ_log_($env, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use environ_log;

/// # Safety
/// `env` is a valid pointer to an `Environ`.
pub unsafe fn environ_log_(env: *mut Environ, args: std::fmt::Arguments) {
    let prefix = args.to_string();

    // SAFETY: as the caller says.
    for envent in unsafe { (*env).iter() } {
        if envent.value().is_some() && !envent.name().is_empty() {
            log_debug!(
                "{}{}={}",
                prefix,
                // SAFETY: the pointers are the C strings of the entry.
                unsafe { _s(envent.name_ptr()) },
                // SAFETY: as above.
                unsafe { _s(envent.value_ptr()) }
            );
        }
    }
}

/// # Safety
/// `s` is null or a valid pointer to a session; `GLOBAL_ENVIRON` is set up.
pub unsafe fn environ_for_session(s: *mut session, no_term: c_int) -> *mut Environ {
    let env: *mut Environ = environ_create().as_ptr();

    // SAFETY: as the caller says; `env` is new.
    unsafe {
        environ_copy(GLOBAL_ENVIRON, env);
        if !s.is_null() {
            environ_copy((*s).environ, env);
        }

        if no_term == 0 {
            let value = options_get_string_(GLOBAL_OPTIONS, "default-terminal");
            environ_set!(env, c!("TERM"), environ_flags::empty(), "{}", _s(value));
            environ_set!(
                env,
                c!("TERM_PROGRAM"),
                environ_flags::empty(),
                "{}",
                "tmux"
            );
            environ_set!(
                env,
                c!("TERM_PROGRAM_VERSION"),
                environ_flags::empty(),
                "{}",
                getversion()
            );
            environ_set!(
                env,
                c!("COLORTERM"),
                environ_flags::empty(),
                "{}",
                "truecolor"
            );
        }

        #[cfg(feature = "systemd")]
        {
            environ_clear(env, c!("LISTEN_PID"));
            environ_clear(env, c!("LISTEN_FDS"));
            environ_clear(env, c!("LISTEN_FDNAMES"));
        }

        let idx = if !s.is_null() { (*s).id as i32 } else { -1 };

        environ_set!(
            env,
            c!("TMUX"),
            environ_flags::empty(),
            "{},{},{}",
            _s(SOCKET_PATH),
            std::process::id(),
            idx,
        );

        env
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(env: &Environ) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
        env.iter()
            .map(|e| (e.name().to_vec(), e.value().map(<[u8]>::to_vec)))
            .collect()
    }

    #[test]
    fn iterates_in_strcmp_order() {
        let mut env = Environ::new();
        for name in [&b"bB"[..], b"a\xff", b"a", b"B", b"a\xc3\xa9", b"_x", b"aZ"] {
            env.set(name, environ_flags::empty(), b"v");
        }
        let names: Vec<_> = env.iter().map(|e| e.name().to_vec()).collect();
        let want: Vec<&[u8]> = vec![b"B", b"_x", b"a", b"aZ", b"a\xc3\xa9", b"a\xff", b"bB"];
        assert_eq!(names, want);
    }

    #[test]
    fn names_and_values_end_at_their_first_nul() {
        let mut env = Environ::new();
        env.set(b"A\0B", ENVIRON_HIDDEN, b"x\0y");
        let entry = env.find(b"A").unwrap();
        assert_eq!(entry.name(), b"A");
        assert_eq!(entry.value(), Some(&b"x"[..]));
        assert_eq!(entry.flags.bits(), ENVIRON_HIDDEN.bits());
        assert!(env.find(b"A\0other").is_some());
        assert!(env.find(b"AB").is_none());
    }

    #[test]
    fn set_replaces_the_value_and_the_flags() {
        let mut env = Environ::new();
        env.set(b"A", ENVIRON_HIDDEN, b"1");
        env.set(b"A", environ_flags::empty(), b"2");
        assert_eq!(pairs(&env), [(b"A".to_vec(), Some(b"2".to_vec()))]);
        assert_eq!(env.find(b"A").unwrap().flags.bits(), 0);
    }

    #[test]
    fn clear_keeps_the_flags_of_an_old_variable() {
        let mut env = Environ::new();
        env.set(b"A", ENVIRON_HIDDEN, b"1");
        env.clear(b"A");
        env.clear(b"N");
        let a = env.find(b"A").unwrap();
        assert_eq!((a.value(), a.flags.bits()), (None, ENVIRON_HIDDEN.bits()));
        let n = env.find(b"N").unwrap();
        assert_eq!((n.value(), n.flags.bits()), (None, 0));
        assert!(n.value_ptr().is_null());
    }

    #[test]
    fn put_cuts_at_the_first_equals_sign() {
        let mut env = Environ::new();
        env.put(b"A=b=c", environ_flags::empty());
        env.put(b"NOEQUALS", environ_flags::empty());
        env.put(b"=v", environ_flags::empty());
        env.put(b"E=", environ_flags::empty());
        env.put(b"Z=1\0X=2", environ_flags::empty());
        assert_eq!(
            pairs(&env),
            [
                (b"".to_vec(), Some(b"v".to_vec())),
                (b"A".to_vec(), Some(b"b=c".to_vec())),
                (b"E".to_vec(), Some(b"".to_vec())),
                (b"Z".to_vec(), Some(b"1".to_vec())),
            ]
        );
    }

    #[test]
    fn unset_deletes_only_that_variable() {
        let mut env = Environ::new();
        env.set(b"A", environ_flags::empty(), b"1");
        env.set(b"B", environ_flags::empty(), b"2");
        env.unset(b"A");
        env.unset(b"missing");
        assert_eq!(pairs(&env), [(b"B".to_vec(), Some(b"2".to_vec()))]);
    }

    #[test]
    fn copy_keeps_removed_variables_removed() {
        let mut src = Environ::new();
        src.set(b"A", ENVIRON_HIDDEN, b"1");
        src.clear(b"R");
        let mut dst = Environ::new();
        dst.set(b"R", environ_flags::empty(), b"old");
        dst.set(b"A", environ_flags::empty(), b"old");
        src.copy_to(&mut dst);
        assert_eq!(
            pairs(&dst),
            [(b"A".to_vec(), Some(b"1".to_vec())), (b"R".to_vec(), None)]
        );
        assert_eq!(dst.find(b"A").unwrap().flags.bits(), ENVIRON_HIDDEN.bits());
    }

    #[test]
    fn an_entry_does_not_move_when_others_change() {
        let mut env = Environ::new();
        env.set(b"M", environ_flags::empty(), b"1");
        let before = std::ptr::from_ref(env.find(b"M").unwrap());
        for i in 0..200 {
            env.set(format!("V{i}").as_bytes(), environ_flags::empty(), b"x");
        }
        assert_eq!(std::ptr::from_ref(env.find(b"M").unwrap()), before);
    }
}
