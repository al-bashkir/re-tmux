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

    pub fn name_c(&self) -> &CStr {
        &self.name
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

    /// Update the variables from those of `src` (the environment of a client). For each
    /// pattern of the update-environment option, the variables of `src` whose names match are
    /// set, with no flags. If none matches, the variable that has the pattern as its name is
    /// marked as removed.
    pub fn update(&mut self, patterns: &[Vec<u8>], src: &Environ) {
        for pattern in patterns {
            let pattern = c_string(pattern);
            let mut found = false;
            for entry in src.iter() {
                if crate::libc::fnmatch_c(&pattern, entry.name_c(), 0) {
                    // A removed variable prints as a null pointer does.
                    let value = entry.value().unwrap_or(b"(null)");
                    self.set(entry.name(), environ_flags::empty(), value);
                    found = true;
                }
            }
            if !found {
                self.clear(pattern.to_bytes());
            }
        }
    }

    /// Log the variables that have a value and a name, each as `prefix` and `NAME=value`.
    pub fn log(&self, prefix: &str) {
        for entry in self.iter() {
            if let Some(value) = entry.value()
                && !entry.name().is_empty()
            {
                log_debug!("{}{}={}", prefix, _b(entry.name()), _b(value));
            }
        }
    }

    /// The environment of a child of a session: the global variables, then those of the
    /// session (with its ID), then the ones that tmux sets. `default_terminal` is the value of
    /// the option of that name and is used when `no_term` is false.
    pub fn for_session(
        global: &Environ,
        session: Option<(&Environ, u32)>,
        default_terminal: &[u8],
        socket_path: &[u8],
        no_term: bool,
    ) -> Environ {
        let mut env = Environ::new();
        let none = environ_flags::empty();

        global.copy_to(&mut env);
        if let Some((session_env, _)) = session {
            session_env.copy_to(&mut env);
        }

        if !no_term {
            env.set(b"TERM", none, default_terminal);
            env.set(b"TERM_PROGRAM", none, b"tmux");
            env.set(b"TERM_PROGRAM_VERSION", none, getversion().as_bytes());
            env.set(b"COLORTERM", none, b"truecolor");
        }

        #[cfg(feature = "systemd")]
        {
            env.clear(b"LISTEN_PID");
            env.clear(b"LISTEN_FDS");
            env.clear(b"LISTEN_FDNAMES");
        }

        let idx = session.map_or(-1, |(_, id)| id as i32);
        let mut tmux = until_nul(socket_path).to_vec();
        tmux.extend_from_slice(format!(",{},{}", std::process::id(), idx).as_bytes());
        env.set(b"TMUX", none, &tmux);

        env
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

/// The patterns of the option `update-environment` of an owner, or none if the owner is gone.
fn environ_update_patterns(owner: OptionsOwner) -> Option<Vec<Vec<u8>>> {
    options_read(&[owner], |sets| sets[0].array_strings("update-environment")).flatten()
}

/// Update the environment of a session from the environment of a client, with the patterns of
/// `update-environment` of the session (adapter for the commands that attach a client). A client
/// or a session that is gone changes nothing.
pub fn environ_update_session_id(c: ClientId, s: SessionId) {
    // The options are read before the scope of the session table starts: they are in that table.
    let Some(patterns) = environ_update_patterns(OptionsOwner::Session(s)) else {
        return;
    };
    // The client table and the session table are two tables, and the two environments are two
    // objects.
    with_session_environ(s, |dst| {
        with_state(|st| {
            st.clients.with_any(c, |c| {
                if let Some(src) = c.environ_ref() {
                    dst.update(&patterns, src);
                }
            })
        })
    });
}

/// Update an environment from the environment of a client, with the patterns of
/// `update-environment` of the global session options (adapter for the commands that make a
/// session). A client that is gone changes nothing.
pub fn environ_update_global_id(c: ClientId, dst: &mut Environ) {
    let Some(patterns) = environ_update_patterns(OptionsOwner::GlobalSession) else {
        return;
    };
    with_state(|st| {
        st.clients.with_any(c, |c| {
            if let Some(src) = c.environ_ref() {
                dst.update(&patterns, src);
            }
        })
    });
}

/// Make the environment of the child process the variables of `env` (the variables that are
/// removed, hidden or have no name are left out).
pub fn environ_push(child: &crate::sys::ChildProcess, env: &Environ) {
    let vars: Vec<(&[u8], &[u8])> = env
        .iter()
        .filter(|envent| !envent.name().is_empty() && !envent.flags.intersects(ENVIRON_HIDDEN))
        .filter_map(|envent| Some((envent.name(), envent.value()?)))
        .collect();
    crate::sys::set_environment(child, &vars);
}

macro_rules! environ_log {
   ($env:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::environ_::environ_log_($env, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use environ_log;

/// Log the variables (adapter for `environ_log!`).
///
/// # Safety
/// `env` is a valid pointer to an `Environ`.
pub unsafe fn environ_log_(env: *mut Environ, args: std::fmt::Arguments) {
    // SAFETY: as the caller says.
    unsafe { (*env).log(&args.to_string()) };
}

/// Run `f` with the global environment, or give none if it is not set up. `f` calls no other
/// server code: it stops with a panic if `f` asks for the global environment again.
pub fn with_global_environ<R>(f: impl FnOnce(&mut Environ) -> R) -> Option<R> {
    with_state(|st| st.global_environ.borrow_mut().as_mut().map(f))
}

/// Make the server state own `env` as the global environment.
pub fn set_global_environ(env: Environ) {
    let old = with_state(|st| st.global_environ.replace(Some(env)));
    drop(old);
}

/// Free the global environment (`client_main` does it when the options are not needed any more).
pub fn free_global_environ() {
    let old = with_state(|st| st.global_environ.take());
    drop(old);
}

/// Run `f` with the environment of a session, or give none if the session is gone. `f` calls no
/// other server code.
pub fn with_session_environ<R>(s: SessionId, f: impl FnOnce(&mut Environ) -> R) -> Option<R> {
    with_state(|st| st.sessions.with_mut_any(s, |s| s.environ.as_mut().map(f))).flatten()
}

/// The environment of a child of a session, or of no session. A session that is gone, or that has
/// no environment, counts as no session. The global variables are used as they are now; if the
/// global environment is not set up, there are none.
pub fn environ_for_session(s: Option<SessionId>, no_term: bool) -> Environ {
    // The option is read before the scope of the state starts.
    let term = if no_term {
        Vec::new()
    } else {
        options_global_string("default-terminal")
    };
    // A path that is not set prints as C prints a null string.
    let socket_path = socket_path_bytes().unwrap_or_else(|| b"(null)".to_vec());
    with_state(|st| {
        let global = st.global_environ.borrow();
        let none = Environ::new();
        let global = global.as_ref().unwrap_or(&none);
        let build = |session: Option<(&Environ, u32)>| {
            Environ::for_session(global, session, &term, &socket_path, no_term)
        };
        s.and_then(|id| {
            st.sessions.with_any(id, |sess| {
                sess.environ
                    .as_ref()
                    .map(|env| build(Some((env, sess.id))))
            })
        })
        .flatten()
        .unwrap_or_else(|| build(None))
    })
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

    fn value_of(env: &Environ, name: &[u8]) -> Option<Vec<u8>> {
        env.find(name).and_then(|e| e.value()).map(<[u8]>::to_vec)
    }

    fn patterns(list: &[&[u8]]) -> Vec<Vec<u8>> {
        list.iter().map(|p| p.to_vec()).collect()
    }

    #[test]
    fn update_copies_what_matches_and_clears_what_does_not() {
        let mut src = Environ::new();
        src.set(b"DISPLAY", ENVIRON_HIDDEN, b":0");
        src.set(b"XDG_A", environ_flags::empty(), b"a");
        src.set(b"XDG_B", environ_flags::empty(), b"b");
        src.set(b"OTHER", environ_flags::empty(), b"o");
        let mut dst = Environ::new();
        dst.set(b"DISPLAY", ENVIRON_HIDDEN, b"old");
        dst.set(b"KEEP", ENVIRON_HIDDEN, b"k");
        dst.update(&patterns(&[b"DISPLAY", b"XDG_*", b"MISSING"]), &src);
        assert_eq!(value_of(&dst, b"DISPLAY"), Some(b":0".to_vec()));
        // The flags of a copied variable are reset.
        assert_eq!(dst.find(b"DISPLAY").unwrap().flags.bits(), 0);
        assert_eq!(value_of(&dst, b"XDG_A"), Some(b"a".to_vec()));
        assert_eq!(value_of(&dst, b"XDG_B"), Some(b"b".to_vec()));
        assert!(dst.find(b"OTHER").is_none());
        let missing = dst.find(b"MISSING").unwrap();
        assert_eq!((missing.value(), missing.flags.bits()), (None, 0));
        assert_eq!(value_of(&dst, b"KEEP"), Some(b"k".to_vec()));
    }

    #[test]
    fn update_clears_an_old_variable_but_keeps_its_flags() {
        let src = Environ::new();
        let mut dst = Environ::new();
        dst.set(b"GONE", ENVIRON_HIDDEN, b"x");
        dst.update(&patterns(&[b"GONE"]), &src);
        let gone = dst.find(b"GONE").unwrap();
        assert_eq!(
            (gone.value(), gone.flags.bits()),
            (None, ENVIRON_HIDDEN.bits())
        );
    }

    // The value of a variable that is not valid UTF-8 is copied byte for byte, as C tmux does.
    #[test]
    fn update_copies_a_value_that_is_not_utf8() {
        let mut src = Environ::new();
        src.set(b"BAD", environ_flags::empty(), b"a\xffb");
        src.set(b"GOOD", environ_flags::empty(), "\u{e9}t\u{e9}".as_bytes());
        let mut dst = Environ::new();
        dst.update(&patterns(&[b"*"]), &src);
        assert_eq!(value_of(&dst, b"BAD"), Some(b"a\xffb".to_vec()));
        assert_eq!(
            value_of(&dst, b"GOOD"),
            Some("\u{e9}t\u{e9}".as_bytes().to_vec())
        );
    }

    #[test]
    fn update_with_no_pattern_does_nothing() {
        let mut src = Environ::new();
        src.set(b"A", environ_flags::empty(), b"1");
        let mut dst = Environ::new();
        dst.update(&[], &src);
        assert!(dst.iter().next().is_none());
    }

    fn session_env_for_tests() -> Environ {
        let mut global = Environ::new();
        global.set(b"G", environ_flags::empty(), b"global");
        global.set(b"S", environ_flags::empty(), b"from global");
        global.set(b"TERM", environ_flags::empty(), b"from global");
        global
    }

    #[test]
    fn for_session_sets_what_tmux_sets() {
        let global = session_env_for_tests();
        let mut session = Environ::new();
        session.set(b"S", environ_flags::empty(), b"from session");
        session.clear(b"G");
        let env = Environ::for_session(&global, Some((&session, 7)), b"screen", b"/tmp/s", false);
        assert_eq!(value_of(&env, b"S"), Some(b"from session".to_vec()));
        // A variable removed in the session is removed in the copy.
        assert_eq!(value_of(&env, b"G"), None);
        assert!(env.find(b"G").is_some());
        assert_eq!(value_of(&env, b"TERM"), Some(b"screen".to_vec()));
        assert_eq!(value_of(&env, b"TERM_PROGRAM"), Some(b"tmux".to_vec()));
        assert_eq!(
            value_of(&env, b"TERM_PROGRAM_VERSION"),
            Some(getversion().as_bytes().to_vec())
        );
        assert_eq!(value_of(&env, b"COLORTERM"), Some(b"truecolor".to_vec()));
        let want = format!("/tmp/s,{},7", std::process::id());
        assert_eq!(value_of(&env, b"TMUX"), Some(want.into_bytes()));
    }

    #[test]
    fn for_session_without_a_session_or_a_terminal() {
        let global = session_env_for_tests();
        let env = Environ::for_session(&global, None, b"ignored", b"/tmp/s", true);
        assert_eq!(value_of(&env, b"TERM"), Some(b"from global".to_vec()));
        assert!(env.find(b"COLORTERM").is_none());
        assert!(env.find(b"TERM_PROGRAM").is_none());
        let want = format!("/tmp/s,{},-1", std::process::id());
        assert_eq!(value_of(&env, b"TMUX"), Some(want.into_bytes()));
    }

    // The bytes that are not valid UTF-8 in the terminal and in the socket path are copied, as C
    // tmux does.
    #[test]
    fn for_session_copies_a_terminal_or_path_that_is_not_utf8() {
        let global = Environ::new();
        let env = Environ::for_session(&global, None, b"vt\xff", b"/tmp/\x80s", false);
        assert_eq!(value_of(&env, b"TERM"), Some(b"vt\xff".to_vec()));
        let mut want = b"/tmp/\x80s".to_vec();
        want.extend_from_slice(format!(",{},-1", std::process::id()).as_bytes());
        assert_eq!(value_of(&env, b"TMUX"), Some(want));
    }

    // Each test runs in its own thread, so it has its own server state.
    #[test]
    fn the_global_environment_is_owned_by_the_state_until_it_is_freed() {
        assert!(with_global_environ(|_| ()).is_none());
        let mut env = Environ::new();
        env.set(b"G", environ_flags::empty(), b"1");
        set_global_environ(env);
        with_global_environ(|env| env.set(b"H", environ_flags::empty(), b"2")).unwrap();

        // A child of no session gets the global variables and the TMUX variable. A path that is
        // not set shows as "(null)".
        let child = environ_for_session(None, true);
        assert_eq!(value_of(&child, b"G"), Some(b"1".to_vec()));
        assert_eq!(value_of(&child, b"H"), Some(b"2".to_vec()));
        let want = format!("(null),{},-1", std::process::id());
        assert_eq!(value_of(&child, b"TMUX"), Some(want.into_bytes()));
        // A session that is not in the table counts as no session.
        let gone = environ_for_session(Some(SessionId(99)), true);
        assert_eq!(value_of(&gone, b"G"), Some(b"1".to_vec()));
        assert!(gone.find(b"TERM").is_none());

        free_global_environ();
        assert!(with_global_environ(|_| ()).is_none());
        // Without a global environment the child has only what tmux sets.
        let bare = environ_for_session(None, true);
        assert!(bare.find(b"G").is_none());
        assert!(bare.find(b"TMUX").is_some());
    }

    #[test]
    fn for_session_shows_the_id_as_a_signed_number() {
        let global = Environ::new();
        let env = Environ::for_session(&global, Some((&global, u32::MAX)), b"t", b"p", true);
        let want = format!("p,{},-1", std::process::id());
        assert_eq!(value_of(&env, b"TMUX"), Some(want.into_bytes()));
    }
}
