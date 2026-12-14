// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::libc::fnmatch_c;
use crate::*;

// Option handling; each option has a name, type and value and is stored in a red-black tree.

/// The name of an option, a hook or an event: bytes. The names of the options table are text, and
/// the names that a user types can have bytes that are not valid UTF-8, so the functions that find
/// or set an option by name take a `&str`, a `String`, a `&Cow<str>`, a `&[u8]` or a `Vec<u8>`.
pub trait ByteName {
    /// The bytes of the name.
    fn byte_name(&self) -> &[u8];
}

impl ByteName for str {
    fn byte_name(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl ByteName for String {
    fn byte_name(&self) -> &[u8] {
        self.as_bytes()
    }
}

// A `&Cow<str>` and not a `Cow<str>`: the text that comes from a C string is a `Cow`, and callers
// pass a reference to it.
impl ByteName for &Cow<'_, str> {
    fn byte_name(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl ByteName for [u8] {
    fn byte_name(&self) -> &[u8] {
        self
    }
}

impl<const N: usize> ByteName for [u8; N] {
    fn byte_name(&self) -> &[u8] {
        self
    }
}

impl ByteName for Vec<u8> {
    fn byte_name(&self) -> &[u8] {
        self
    }
}

impl ByteName for Box<[u8]> {
    fn byte_name(&self) -> &[u8] {
        self
    }
}

impl<T: ByteName + ?Sized> ByteName for &T {
    fn byte_name(&self) -> &[u8] {
        (**self).byte_name()
    }
}

/// An item of an array option. The key is bytes; a key that is a number is kept in its
/// plain form ("007" is "7"), sorts before the other keys and by its value.
pub struct options_array_item {
    /// The key as it is stored: a number without leading zeros, or bytes. It is the key of the
    /// item in the map of its option.
    key: Vec<u8>,
    value: OptionsValue,
}

/// What an array key is.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum options_array_key_kind {
    /// A number that fits an unsigned int.
    Number(u32),
    /// Any other text.
    Text,
    /// Not a key: empty, or a number that is too large.
    Invalid,
}

fn options_array_key_to_number(key: impl AsRef<[u8]>) -> options_array_key_kind {
    let key = key.as_ref();
    if key.is_empty() {
        return options_array_key_kind::Invalid;
    }
    if !key.iter().all(u8::is_ascii_digit) {
        return options_array_key_kind::Text;
    }
    // The bytes are digits, so they are valid UTF-8.
    match std::str::from_utf8(key).map(str::parse::<u32>) {
        Ok(Ok(n)) => options_array_key_kind::Number(n),
        _ => options_array_key_kind::Invalid,
    }
}

/// The key as it is stored: a number without leading zeros. None if it is not a key.
fn options_array_correct_key(key: impl AsRef<[u8]>) -> Option<Vec<u8>> {
    let key = key.as_ref();
    match options_array_key_to_number(key) {
        options_array_key_kind::Invalid => None,
        options_array_key_kind::Number(n) => Some(n.to_string().into_bytes()),
        options_array_key_kind::Text => Some(key.to_vec()),
    }
}

/// The key of an item of an array option, in the order of the items: the numbers first and by
/// value, then the other keys by their bytes. The order of the variants gives the order of the
/// numbers before the text.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum ArrayKey {
    Number(u32),
    Text(Vec<u8>),
}

impl ArrayKey {
    /// The key of some bytes, or None if they are not a key (see `options_array_correct_key`).
    fn parse(key: impl AsRef<[u8]>) -> Option<Self> {
        let key = key.as_ref();
        match options_array_key_to_number(key) {
            options_array_key_kind::Number(n) => Some(Self::Number(n)),
            options_array_key_kind::Text => Some(Self::Text(key.to_vec())),
            options_array_key_kind::Invalid => None,
        }
    }
}

/// The items of an array option, in the order of their keys.
type options_array = BTreeMap<ArrayKey, Box<options_array_item>>;

pub struct options_entry {
    /// The name, which is the key of the entry in the map of its options. It is bytes: the name
    /// of a user option can have bytes that are not valid UTF-8.
    name: Box<[u8]>,
    tableentry: *const options_table_entry,
    value: OptionsValue,
    /// The items of an array option, which has no other value.
    array: options_array,
    /// The style of the value is parsed and in `style` (see `options_string_to_style`).
    cached: Cell<bool>,
    style: Cell<style>,
    monitor_data: Option<HooksMonitorId>,
    fire_count: u32,
    fire_time: time_t,
}

/// A set of options. Its entries are in a map by name; the names sort by their bytes, as
/// `strcmp` does.
pub struct options {
    tree: BTreeMap<Box<[u8]>, Box<options_entry>>,
    /// The owner of the options that have the entries that this set has not. It is a plain value:
    /// the set of the parent is looked up when it is used (a parent that is gone gives no entry).
    parent: Option<OptionsOwner>,
}

/// The value of an option, or of an item of an array option. It has the member that the type of
/// the option needs: a string, a number or a command list. An array option has no value of its
/// own: its items are in `options_entry::array`.
#[derive(Default)]
pub(crate) enum OptionsValue {
    /// No value: a string or a command list that is null, or the number 0.
    #[default]
    Unset,
    /// A string option. The C string ends at the first NUL of the text.
    String(CString),
    /// A number, key, colour, flag or choice option.
    Number(i64),
    /// A command option: the option holds one reference of the list.
    Command(Rc<cmd_list>),
}

impl OptionsValue {
    /// A string value: the text up to its first NUL, as `xstrdup` of a C string.
    fn string(text: &[u8]) -> Self {
        Self::String(CString::new(until_nul(text)).unwrap_or_default())
    }

    /// The C string of a string option or of an item of a string array, or null.
    pub(crate) fn string_ptr(&self) -> *const u8 {
        match self {
            Self::String(string) => string.as_ptr().cast(),
            _ => null(),
        }
    }

    /// The text of a string option or of an item of a string array, up to its first NUL, or None
    /// for a value that is no string.
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::String(string) => Some(string.to_bytes()),
            _ => None,
        }
    }

    /// The number of a number, key, colour, flag or choice option, or of an item of a colour
    /// array. It is 0 for a value that is not a number.
    pub(crate) fn number(&self) -> i64 {
        match self {
            Self::Number(number) => *number,
            _ => 0,
        }
    }

    /// The command list of a command option or of an item of a command array, or None. The option
    /// keeps its reference.
    pub(crate) fn cmdlist(&self) -> Option<&Rc<cmd_list>> {
        match self {
            Self::Command(cmdlist) => Some(cmdlist),
            _ => None,
        }
    }
}

impl options_entry {
    /// The entry of the options table that this option has, None for a user option.
    #[expect(unsafe_code)]
    pub fn table(&self) -> Option<&'static options_table_entry> {
        // SAFETY: `tableentry` is null or points to an entry of the options table, which lives
        // as long as the process (see `options_empty`).
        unsafe { self.tableentry.as_ref() }
    }

    /// A string option; a user option is a string option.
    pub fn is_string(&self) -> bool {
        self.table()
            .is_none_or(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_STRING)
    }

    /// A number, key, colour, flag or choice option.
    fn is_number(&self) -> bool {
        self.table().is_some_and(|oe| {
            matches!(
                oe.type_,
                options_table_type::OPTIONS_TABLE_NUMBER
                    | options_table_type::OPTIONS_TABLE_KEY
                    | options_table_type::OPTIONS_TABLE_COLOUR
                    | options_table_type::OPTIONS_TABLE_FLAG
                    | options_table_type::OPTIONS_TABLE_CHOICE
            )
        })
    }

    fn is_command(&self) -> bool {
        self.table()
            .is_some_and(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_COMMAND)
    }

    /// An array option.
    pub fn is_array(&self) -> bool {
        self.table()
            .is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_ARRAY != 0)
    }

    /// The bytes of the name.
    pub fn name(&self) -> &[u8] {
        &self.name
    }

    /// The keys of the items of an array option, in the order of the keys.
    pub fn array_keys(&self) -> Vec<&[u8]> {
        self.array
            .values()
            .map(|item| item.key.as_slice())
            .collect()
    }

    /// The command lists of the items of an array option, in the order of the keys (none for an
    /// item that has no list). The lists are copies of the references, so the caller can use them
    /// while the option changes.
    pub fn array_commands(&self) -> Vec<Option<Rc<cmd_list>>> {
        self.array
            .values()
            .map(|item| item.value.cmdlist().cloned())
            .collect()
    }

    /// The value of the item of an array option that has this number as its key, or None if the
    /// option is no array or has no such item.
    pub(crate) fn array_item(&self, idx: u32) -> Option<&OptionsValue> {
        if !self.is_array() {
            return None;
        }
        self.array
            .get(&ArrayKey::Number(idx))
            .map(|item| &item.value)
    }

    /// The values of the items of an array option, in the order of the keys.
    pub(crate) fn array_values(&self) -> impl Iterator<Item = &OptionsValue> {
        self.array.values().map(|item| &item.value)
    }

    /// The texts of the items of a string array option, in the order of the keys, each up to its
    /// first NUL (an item that is no string has an empty text).
    pub fn array_strings(&self) -> Vec<&[u8]> {
        self.array_values()
            .map(|value| value.bytes().unwrap_or_default())
            .collect()
    }

    /// This option holds the subscription of a hook.
    pub fn has_monitor(&self) -> bool {
        self.monitor_data.is_some()
    }

    pub fn fire_count(&self) -> u32 {
        self.fire_count
    }

    pub fn fire_time(&self) -> time_t {
        self.fire_time
    }
}

impl options_entry {
    /// The text of a value of this option: the value of the option, or the value of an item of an
    /// array option. `numeric` gives a flag as a number.
    fn value_to_bytes(&self, ov: &OptionsValue, numeric: i32) -> Vec<u8> {
        if self.is_command() {
            return match ov {
                OptionsValue::Command(cmdlist) => cmdlist.print(0),
                _ => Vec::new(),
            };
        }

        if let Some(oe) = self.table().filter(|_| self.is_number()) {
            let number = ov.number();
            return match oe.type_ {
                options_table_type::OPTIONS_TABLE_NUMBER => number.to_string().into_bytes(),
                options_table_type::OPTIONS_TABLE_KEY => {
                    until_nul(&key_string_lookup_key(number as u64, 0)).to_vec()
                }
                options_table_type::OPTIONS_TABLE_COLOUR => {
                    colour_tostring(number as i32).into_owned().into_bytes()
                }
                options_table_type::OPTIONS_TABLE_FLAG => {
                    if numeric != 0 {
                        number.to_string().into_bytes()
                    } else if number != 0 {
                        b"on".to_vec()
                    } else {
                        b"off".to_vec()
                    }
                }
                options_table_type::OPTIONS_TABLE_CHOICE => {
                    oe.choices[number as usize].as_bytes().to_vec()
                }
                _ => {
                    fatalx("not a number option type");
                }
            };
        }

        if self.is_string() {
            return match ov {
                OptionsValue::String(string) => string.to_bytes().to_vec(),
                _ => Vec::new(),
            };
        }

        Vec::new()
    }

    /// The text of the option. For an array option with no key it is the values of the items in
    /// the order of the keys, with a space between them; with a key it is the value of that item,
    /// or nothing if there is none. `numeric` gives a flag as a number.
    pub fn to_bytes(&self, key: Option<&[u8]>, numeric: i32) -> Vec<u8> {
        if self.is_array() {
            let Some(key) = key else {
                let mut result: Option<Vec<u8>> = None;
                for a in self.array.values() {
                    let next = self.value_to_bytes(&a.value, numeric);
                    result = Some(match result {
                        None => next,
                        Some(last) => [last.as_slice(), b" ", next.as_slice()].concat(),
                    });
                }
                return result.unwrap_or_default();
            };

            let Some(key) = ArrayKey::parse(key) else {
                return Vec::new();
            };
            return match self.array.get(&key) {
                Some(a) => self.value_to_bytes(&a.value, numeric),
                None => Vec::new(),
            };
        }

        self.value_to_bytes(&self.value, numeric)
    }
}

#[expect(non_snake_case)]
#[inline]
#[expect(unsafe_code)]
unsafe fn OPTIONS_IS_STRING(o: *const options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { (*o).is_string() }
}

#[expect(non_snake_case)]
#[inline]
#[expect(unsafe_code)]
unsafe fn OPTIONS_IS_COMMAND(o: *const options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { (*o).is_command() }
}

#[expect(non_snake_case)]
#[inline]
#[expect(unsafe_code)]
unsafe fn OPTIONS_IS_ARRAY(o: *const options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { (*o).is_array() }
}

/// If a name is the name of a user option: it starts with `@`.
pub fn is_user_option_name(name: &[u8]) -> bool {
    name.first() == Some(&b'@')
}

fn options_map_name(name: &[u8]) -> Option<&'static str> {
    for &options_name_map { from, to } in &OPTIONS_OTHER_NAMES {
        if from.as_bytes() == name {
            return Some(to);
        }
    }
    None
}

#[expect(unsafe_code)]
unsafe fn options_parent_table_entry(oo: *mut options, s: &[u8]) -> *const options_table_entry {
    // SAFETY: the caller gives a valid set.
    let parent = unsafe { (*oo).parent };
    // The table entry is read inside the walk of the parent; it lives as long as the process.
    let found = parent
        .and_then(|parent| options_with_set(parent, |set| set.find_with(s, |o| o.tableentry)));
    match found {
        None => fatalx_!("no parent options for {}", _b(s)),
        Some(None) => fatalx_!("{} not in parent options", _b(s)),
        Some(Some(tableentry)) => tableentry,
    }
}

/// Make a set of options for the tests, as a raw pointer (see `options::new`).
#[cfg(test)]
fn options_create(parent: Option<OptionsOwner>) -> *mut options {
    Box::into_raw(options::new(parent))
}

impl options {
    /// A set of options. The parent is the owner of the options that have the entries that the
    /// new set has not (none for a global set). The owner of the set drops it where C frees it:
    /// the drop of a set can end hook monitors, so the place is behaviour.
    pub fn new(parent: Option<OptionsOwner>) -> Box<Self> {
        Box::new(options {
            tree: BTreeMap::new(),
            parent,
        })
    }

    /// A set of options with no parent: a global set.
    pub fn new_root() -> Box<Self> {
        Self::new(None)
    }

    /// The owner of the options that have the entries that this set has not, or none for a global
    /// set. The set of the owner is not looked up: it is read in a scope of its table (see
    /// `find_with`).
    pub fn parent_owner(&self) -> Option<OptionsOwner> {
        self.parent
    }
}

impl Drop for options {
    /// The entries go in the order of their names, each with its value and its hook monitor, as C
    /// frees a set.
    fn drop(&mut self) {
        while let Some((_, o)) = self.tree.pop_first() {
            options_entry_release(o);
        }
    }
}

/// End an entry that left its set: its items or its value go first, then its hook monitor.
fn options_entry_release(mut o: Box<options_entry>) {
    if o.is_array() {
        // The items go in the order of their keys, as one by one.
        drop(std::mem::take(&mut o.array));
    } else {
        // The value goes here, as C frees it here.
        drop(std::mem::take(&mut o.value));
    }
    if let Some(hm) = o.monitor_data {
        hooks_monitor_free(hm);
    }
}

/// Free a set that `options_create` made (for the tests).
///
/// # Safety
/// `oo` is a set that `options_create` made and that nothing else uses after this call.
#[cfg(test)]
#[expect(unsafe_code)]
unsafe fn options_free(oo: *mut options) {
    // SAFETY: as the caller says. The drop of the set frees its entries.
    unsafe { drop(Box::from_raw(oo)) };
}

/// Set the parent of a set of options.
pub fn options_set_parent(oo: &mut options, parent: Option<OptionsOwner>) {
    oo.parent = parent;
}

/// The entry of this name in these options only, or of the name that the table of other names has
/// for it, or null. The name is bytes (a `&str` or a `String` is bytes too).
#[expect(unsafe_code)]
pub unsafe fn options_get_only(oo: *mut options, name: impl ByteName) -> *mut options_entry {
    let name = name.byte_name();
    // SAFETY: the caller gives a valid set.
    unsafe {
        let tree = &mut (*oo).tree;
        if let Some(o) = tree.get_mut(name) {
            return &raw mut **o;
        }
        match options_map_name(name).and_then(|name| tree.get_mut(name.as_bytes())) {
            Some(o) => &raw mut **o,
            None => null_mut(),
        }
    }
}

impl options {
    /// The entries of these options only, in the order of the names.
    pub fn entries(&self) -> impl Iterator<Item = &options_entry> {
        self.tree.values().map(|o| &**o)
    }

    /// The entry of this name in these options only, or of the name that the table of other names
    /// has for it. The name is bytes (a `&str` or a `String` is bytes too).
    pub fn find_only(&self, name: impl ByteName) -> Option<&options_entry> {
        let name = name.byte_name();
        let found = self
            .tree
            .get(name)
            .or_else(|| options_map_name(name).and_then(|name| self.tree.get(name.as_bytes())));
        found.map(|o| &**o)
    }

    /// The entry of this name in these options only, to change it (see `find_only`).
    pub fn find_only_mut(&mut self, name: impl ByteName) -> Option<&mut options_entry> {
        let name = name.byte_name();
        let key: &[u8] = if self.tree.contains_key(name) {
            name
        } else {
            options_map_name(name)?.as_bytes()
        };
        self.tree.get_mut(key).map(|o| &mut **o)
    }

    /// Run a function on the entry of this name in these options or in the options of their
    /// parents. A parent is read in a scope of its table, so no reference to it leaves the walk:
    /// the function gets the entry and gives back what the caller keeps. It gets no call if no
    /// set has the name. Inside the function, call no code that changes a set or ends an object.
    pub fn find_with<R>(
        &self,
        name: impl ByteName,
        f: impl FnOnce(&options_entry) -> R,
    ) -> Option<R> {
        match self.find_only(name.byte_name()) {
            Some(o) => Some(f(o)),
            None => options_with_set(self.parent?, |parent| parent.find_with(name, f)).flatten(),
        }
    }

    /// The texts of the items of the string array option of this name, here or in a parent, in
    /// the order of the keys. None if there is no option of this name.
    pub fn array_strings(&self, name: impl ByteName) -> Option<Vec<Vec<u8>>> {
        self.find_with(name, |o| {
            o.array_strings().into_iter().map(<[u8]>::to_vec).collect()
        })
    }

    /// Run a function on the entry of this name (see `find_with`), which has to be there and to be
    /// of the kind that `is` tests. It stops the process if it is not, as C does.
    fn expect_with<R>(
        &self,
        name: impl ByteName,
        is: fn(&options_entry) -> bool,
        kind: &str,
        f: impl FnOnce(&options_entry) -> R,
    ) -> R {
        let name = name.byte_name();
        match self.find_with(name, |o| is(o).then(|| f(o))) {
            None => fatalx_!("missing option {}", _b(name)),
            Some(None) => fatalx_!("option {} is not a {kind}", _b(name)),
            Some(Some(result)) => result,
        }
    }

    /// The value of a number option here or in a parent. It stops the process for a name that is
    /// not an option or not a number.
    pub fn number(&self, name: impl ByteName) -> i64 {
        self.expect_with(name, options_entry::is_number, "number", |o| {
            o.value.number()
        })
    }

    /// Run a function on the bytes of a string option here or in a parent, up to the first NUL. It
    /// stops the process for a name that is not an option or not a string.
    pub fn with_string<R>(&self, name: impl ByteName, f: impl FnOnce(&[u8]) -> R) -> R {
        self.expect_with(name, options_entry::is_string, "string", |o| {
            f(o.value.bytes().unwrap_or_default())
        })
    }

    /// The bytes of a string option here or in a parent, up to the first NUL. It stops the
    /// process for a name that is not an option or not a string.
    pub fn string(&self, name: impl ByteName) -> Vec<u8> {
        self.with_string(name, <[u8]>::to_vec)
    }

    /// The C string of a string option, or null (adapter for readers that use the pointer). It
    /// stays valid until the option is set. It stops the process, as `string`.
    fn string_ptr(&self, name: &str) -> *const u8 {
        self.expect_with(name, options_entry::is_string, "string", |o| {
            o.value.string_ptr()
        })
    }

    /// The command list of a command option here or in a parent, or None. The caller gets its own
    /// reference of the list. It stops the process for a name that is not an option or not a
    /// command.
    pub fn command(&self, name: impl ByteName) -> Option<Rc<cmd_list>> {
        self.expect_with(name, options_entry::is_command, "command", |o| {
            o.value.cmdlist().cloned()
        })
    }

    /// If an option of this name is set here, not in a parent.
    pub fn is_set(&self, name: impl ByteName) -> bool {
        self.find_only(name).is_some()
    }

    /// If the option of this name, here or in a parent, is an array option.
    pub fn is_array(&self, name: impl ByteName) -> bool {
        self.find_with(name, options_entry::is_array)
            .unwrap_or(false)
    }

    /// The table entry of the option of this name, here or in a parent. None for a user option
    /// and for a name that is not an option.
    pub fn table_entry(&self, name: impl ByteName) -> Option<&'static options_table_entry> {
        self.find_with(name, options_entry::table).flatten()
    }

    /// If the array option of this name, set here, has an item with this key (a key may be a
    /// number with leading zeros).
    pub fn has_array_key(&self, name: impl ByteName, key: impl AsRef<[u8]>) -> bool {
        self.find_only(name)
            .is_some_and(|o| o.has_array_key(key.as_ref()))
    }
}

#[expect(unsafe_code)]
pub unsafe fn options_empty(
    oo: *mut options,
    oe: *const options_table_entry,
) -> *mut options_entry {
    // SAFETY: the caller gives a valid set and a valid table entry. `options_add` gives a valid
    // entry of the set.
    unsafe {
        let o = options_add(oo, (*oe).name.as_bytes());
        (*o).tableentry = oe;
        o
    }
}

#[expect(unsafe_code)]
pub unsafe fn options_default(
    oo: *mut options,
    oe: *const options_table_entry,
) -> *mut options_entry {
    // SAFETY: the caller gives a valid set and a valid table entry.
    unsafe { options_default_parsed(oo, oe, None) }
}

/// Make the global sets of options of this thread, each with the default values of the table (for
/// the tests of code that reads the options).
#[cfg(test)]
#[expect(unsafe_code)]
pub fn options_make_global_defaults() {
    set_global_options(options::new_root());
    set_global_s_options(options::new_root());
    set_global_w_options(options::new_root());

    // SAFETY: each global set was just made, and the entries of the table live as long as the
    // process. Nothing else uses the sets here.
    unsafe {
        for oe in &OPTIONS_TABLE {
            if oe.scope & OPTIONS_TABLE_SERVER != 0 {
                options_default(global_options(), oe);
            }
            if oe.scope & OPTIONS_TABLE_SESSION != 0 {
                options_default(global_s_options(), oe);
            }
            if oe.scope & OPTIONS_TABLE_WINDOW != 0 {
                options_default(global_w_options(), oe);
            }
        }
    }
}

/// The list that the default value of a command option makes (none for another option). The parse
/// reads the aliases from the options of the server, so a caller that is inside a write gets the
/// list before the write and gives it to `options_default_parsed`.
pub fn options_default_command(name: &[u8]) -> Option<Result<Rc<cmd_list>, Vec<u8>>> {
    let oe = options_search(std::str::from_utf8(name).ok()?)?;
    (oe.type_ == options_table_type::OPTIONS_TABLE_COMMAND
        && oe.flags & OPTIONS_TABLE_IS_ARRAY == 0)
        .then(|| cmd_parse_bytes(oe.default_str.unwrap_or_default().as_bytes(), None))
}

/// Make the entry with its default value, as `options_default`. `command` is the list that the
/// default of a command option makes, if it was parsed before (else it is parsed here).
#[expect(unsafe_code)]
unsafe fn options_default_parsed(
    oo: *mut options,
    oe: *const options_table_entry,
    command: Option<Result<Rc<cmd_list>, Vec<u8>>>,
) -> *mut options_entry {
    // SAFETY: the caller gives a valid set and a valid table entry. `options_empty` gives a valid
    // entry of the set.
    unsafe {
        let o = options_empty(oo, oe);
        if (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
            let default_arr = (*oe).default_arr;
            if default_arr.is_empty() {
                _ = options_array_assign(o, (*oe).default_str.unwrap());
                return o;
            }
            for (i, item) in default_arr.iter().enumerate() {
                _ = options_array_set(o, i.to_string(), Some(item), false);
            }
            return o;
        }

        match (*oe).type_ {
            options_table_type::OPTIONS_TABLE_STRING => {
                (*o).value = match (*oe).default_str {
                    Some(default) => OptionsValue::string(default.as_bytes()),
                    None => OptionsValue::Unset,
                };
            }
            options_table_type::OPTIONS_TABLE_COMMAND => {
                let default = (*oe).default_str.unwrap_or_default();
                let parsed = command.unwrap_or_else(|| cmd_parse_bytes(default.as_bytes(), None));
                if let Ok(cmdlist) = parsed {
                    (*o).value = OptionsValue::Command(cmdlist);
                }
            }
            _ => {
                (*o).value = OptionsValue::Number((*oe).default_num);
            }
        }
        o
    }
}

/// The text of the default value of an option (for an array option, the text of the default string).
pub fn options_default_to_string(oe: &options_table_entry) -> Vec<u8> {
    match oe.type_ {
        options_table_type::OPTIONS_TABLE_STRING | options_table_type::OPTIONS_TABLE_COMMAND => {
            oe.default_str.unwrap_or_default().as_bytes().to_vec()
        }
        options_table_type::OPTIONS_TABLE_NUMBER => oe.default_num.to_string().into_bytes(),
        options_table_type::OPTIONS_TABLE_KEY => {
            until_nul(&key_string_lookup_key(oe.default_num as u64, 0)).to_vec()
        }
        options_table_type::OPTIONS_TABLE_COLOUR => colour_tostring(oe.default_num as i32)
            .into_owned()
            .into_bytes(),
        options_table_type::OPTIONS_TABLE_FLAG => {
            if oe.default_num != 0 {
                b"on".to_vec()
            } else {
                b"off".to_vec()
            }
        }
        options_table_type::OPTIONS_TABLE_CHOICE => {
            oe.choices[oe.default_num as usize].as_bytes().to_vec()
        }
    }
}

#[expect(unsafe_code)]
unsafe fn options_add(oo: *mut options, name: &[u8]) -> *mut options_entry {
    // SAFETY: the caller gives a valid set. The new entry is in a box that the set owns, so its
    // pointer stays valid until `options_remove`.
    unsafe {
        let mut o = options_get_only(oo, name);
        if !o.is_null() {
            options_remove(oo, o);
        }

        let mut entry = Box::new(options_entry {
            name: name.into(),
            tableentry: null(),
            value: OptionsValue::Unset,
            array: BTreeMap::new(),
            cached: Cell::new(false),
            style: Cell::new(style::ZERO),
            monitor_data: None,
            fire_count: 0,
            fire_time: 0,
        });
        o = &raw mut *entry;

        (*oo).tree.insert(name.into(), entry);
        o
    }
}

thread_local! {
    /// The entries that were taken out of their sets and are not ended yet: the end of an entry
    /// ends its hook monitor, which can reach any option, so it waits until no reference to a set
    /// is live (see `options_release_removed`).
    static REMOVED: RefCell<Vec<options_entry>> = const { RefCell::new(Vec::new()) };
}

/// End the entries that were taken out of their sets, in the order in which they were taken out,
/// each with its value and its hook monitor. The code that removes an option calls it when its
/// reference to the set has ended and before the code that tells the server about the change.
pub fn options_release_removed() {
    loop {
        let entries = REMOVED.with(RefCell::take);
        if entries.is_empty() {
            break;
        }
        for entry in entries {
            options_entry_release(Box::new(entry));
        }
    }
}

/// Take an entry out of the set that has it.
///
/// # Safety
/// `oo` is a valid set, and `o` is a valid entry of it. The caller does not use `o` after the call.
#[expect(unsafe_code)]
unsafe fn options_remove(oo: *mut options, o: *mut options_entry) {
    // SAFETY: as the caller says. The entry is not used after it is taken out of the set.
    unsafe {
        let name = (*o).name.clone();
        // The entry goes with its box, which is its only owner. It is ended later, when no
        // reference to the set is live.
        if let Some(entry) = (*oo).tree.remove(&*name) {
            REMOVED.with(|removed| removed.borrow_mut().push(*entry));
        }
    }
}

impl options_entry {
    /// The hook monitor that this entry holds, if it holds one.
    pub fn monitor(&self) -> Option<HooksMonitorId> {
        self.monitor_data
    }

    /// Give the entry a hook monitor, or none. It gives the monitor that the entry held before,
    /// which the caller ends.
    pub fn set_monitor(&mut self, monitor: Option<HooksMonitorId>) -> Option<HooksMonitorId> {
        std::mem::replace(&mut self.monitor_data, monitor)
    }

    /// Count a hook as fired now.
    pub fn hook_fired(&mut self) {
        self.fire_count = self.fire_count.wrapping_add(1);
        self.fire_time = current_time();
    }
}

/// Find an item by its key.
#[expect(unsafe_code)]
unsafe fn options_array_find(o: *mut options_entry, key: &ArrayKey) -> *mut options_array_item {
    // SAFETY: the caller gives a valid entry.
    unsafe {
        match (*o).array.get_mut(key) {
            Some(item) => &raw mut **item,
            None => null_mut(),
        }
    }
}

/// Find an item by its key, which has to be a key as it is stored (see
/// `options_array_correct_key`).
#[expect(unsafe_code)]
unsafe fn options_array_item(o: *mut options_entry, key: &[u8]) -> *mut options_array_item {
    // SAFETY: the caller gives a valid entry.
    unsafe {
        match ArrayKey::parse(key) {
            Some(key) => options_array_find(o, &key),
            None => null_mut(),
        }
    }
}

/// Make an item with this key, which has to be a key as it is stored and has to be free.
#[expect(unsafe_code)]
unsafe fn options_array_new(o: *mut options_entry, key: &[u8]) -> *mut options_array_item {
    // SAFETY: the caller gives a valid entry. The new item is in a box that the entry owns, so its
    // pointer stays valid until `options_array_free`.
    unsafe {
        // A key that is not a key is not stored by any caller; the text key is a safe answer.
        let map_key = ArrayKey::parse(key).unwrap_or_else(|| ArrayKey::Text(key.to_vec()));
        let mut item = Box::new(options_array_item {
            key: key.to_vec(),
            value: OptionsValue::Unset,
        });
        let a = &raw mut *item;
        (*o).array.insert(map_key, item);
        a
    }
}

#[expect(unsafe_code)]
unsafe fn options_array_free(o: *mut options_entry, a: *mut options_array_item) {
    // SAFETY: the caller gives a valid entry and a valid item of it. The item is not used after its
    // box is dropped at the end.
    unsafe {
        let key = (*a).key.clone();
        if let Some(key) = ArrayKey::parse(&key) {
            // The value goes first, as C frees it first; the item goes with the box.
            drop(std::mem::take(&mut (*a).value));
            drop((*o).array.remove(&key));
        }
    }
}

#[expect(unsafe_code)]
pub unsafe fn options_array_clear(o: *mut options_entry) {
    // SAFETY: the caller gives a valid entry. The items are not used after their boxes are dropped.
    unsafe {
        if !options_is_array(o) {
            return;
        }

        // The items go in the order of their keys, as one by one.
        drop(std::mem::take(&mut (*o).array));
    }
}

/// Set the item of an array option from the bytes of a value (no value removes the item). A string
/// keeps the bytes as they are, also with `append`, and so does a command that is parsed from the
/// value. A colour is read from the value with the bytes that are not valid UTF-8 replaced (no
/// colour has such a byte).
///
/// # Safety
/// `o` points to a valid entry.
#[expect(unsafe_code)]
pub unsafe fn options_array_set_bytes(
    o: *mut options_entry,
    key: impl AsRef<[u8]>,
    value: Option<&[u8]>,
    append: bool,
) -> Result<(), CString> {
    // SAFETY: as the caller says.
    unsafe { options_array_set_parsed(o, key, value, append, None) }
}

/// Like `options_array_set_bytes`, with the list that the value of an option of commands makes,
/// if the caller parsed it before.
///
/// # Safety
/// `o` points to a valid entry.
#[expect(unsafe_code)]
unsafe fn options_array_set_parsed(
    o: *mut options_entry,
    key: impl AsRef<[u8]>,
    value: Option<&[u8]>,
    append: bool,
    command: Option<Result<Rc<cmd_list>, Vec<u8>>>,
) -> Result<(), CString> {
    let key = key.as_ref();
    // SAFETY: the caller gives a valid entry. An item that `options_array_item` or
    // `options_array_new` gives is valid until `options_array_free`, and the code frees none
    // while it uses one.
    unsafe {
        if !OPTIONS_IS_ARRAY(o) {
            return Err(CString::new("not an array").unwrap());
        }

        let Some(new_key) = options_array_correct_key(key) else {
            return Err(CString::new([b"bad array key: ", key].concat()).unwrap_or_default());
        };
        let key = new_key.as_slice();

        let Some(value) = value else {
            let a = options_array_item(o, key);
            if !a.is_null() {
                options_array_free(o, a);
            }
            return Ok(());
        };

        if OPTIONS_IS_COMMAND(o) {
            let cmdlist = match command.unwrap_or_else(|| cmd_parse_bytes(value, None)) {
                Err(error) => return Err(CString::new(until_nul(&error)).unwrap_or_default()),
                Ok(cmdlist) => cmdlist,
            };

            let mut a = options_array_item(o, key);
            if a.is_null() {
                a = options_array_new(o, key);
            }
            (*a).value = OptionsValue::Command(cmdlist);
            return Ok(());
        }

        if OPTIONS_IS_STRING(o) {
            let mut a = options_array_item(o, key);
            let new = if !a.is_null() && append {
                let old = match &(*a).value {
                    OptionsValue::String(old) => old.to_bytes(),
                    _ => b"",
                };
                OptionsValue::string(&[old, value].concat())
            } else {
                OptionsValue::string(value)
            };

            if a.is_null() {
                a = options_array_new(o, key);
            }
            (*a).value = new;
            return Ok(());
        }

        if !(*o).tableentry.is_null()
            && (*(*o).tableentry).type_ == options_table_type::OPTIONS_TABLE_COLOUR
        {
            let number = colour_fromstring(&String::from_utf8_lossy(value));
            if number == -1 {
                return Err(options_value_error("bad colour: ", until_nul(value)));
            }
            let mut a = options_array_item(o, key);
            if a.is_null() {
                a = options_array_new(o, key);
            }
            (*a).value = OptionsValue::Number(number as i64);
            return Ok(());
        }

        Err(CString::new("wrong array type").unwrap())
    }
}

/// Set the item of an array option from a string (adapter for the commands and the customize
/// mode; see `options_array_set_bytes`).
///
/// # Safety
/// `o` points to a valid entry.
#[expect(unsafe_code)]
pub unsafe fn options_array_set(
    o: *mut options_entry,
    key: impl AsRef<[u8]>,
    value: Option<&str>,
    append: bool,
) -> Result<(), CString> {
    // SAFETY: as the caller says.
    unsafe { options_array_set_bytes(o, key, value.map(str::as_bytes), append) }
}

/// The first number that is not the key of an item, or `u32::MAX` if there is none.
#[expect(unsafe_code)]
unsafe fn options_array_free_index(o: *mut options_entry) -> u32 {
    // SAFETY: the caller gives a valid entry.
    unsafe {
        let mut i = 0;
        while i < u32::MAX {
            if !(*o).array.contains_key(&ArrayKey::Number(i)) {
                break;
            }
            i += 1;
        }
        i
    }
}

/// Add the items of a list to an array option: the bytes are cut at the separators of the option
/// (a space and a comma if the table has none), and an empty piece is left out. An option with an
/// empty separator takes the whole value as one item. The list ends at its first NUL, as a C string
/// does.
///
/// # Safety
/// `o` points to a valid entry that has a table entry.
#[expect(unsafe_code)]
pub unsafe fn options_array_assign_bytes(o: *mut options_entry, s: &[u8]) -> Result<(), CString> {
    // SAFETY: as the caller says.
    unsafe { options_array_assign_parsed(o, s, None) }
}

/// Like `options_array_assign_bytes`, with the list that the value of an option of commands
/// makes, if the caller parsed it before.
///
/// # Safety
/// `o` points to a valid entry that has a table entry.
#[expect(unsafe_code)]
unsafe fn options_array_assign_parsed(
    o: *mut options_entry,
    s: &[u8],
    command: Option<Result<Rc<cmd_list>, Vec<u8>>>,
) -> Result<(), CString> {
    // SAFETY: the caller gives a valid entry that has a table entry (see `# Safety`).
    unsafe {
        let separator = (*(*o).tableentry).separator.unwrap_or(" ,");
        let s = until_nul(s);
        if separator.is_empty() {
            if s.is_empty() {
                return Ok(());
            }
            let i = options_array_free_index(o);
            return options_array_set_parsed(o, i.to_string(), Some(s), false, command);
        }

        for piece in s
            .split(|b| separator.as_bytes().contains(b))
            .filter(|piece| !piece.is_empty())
        {
            let i = options_array_free_index(o);
            if i == u32::MAX {
                break;
            }
            options_array_set_bytes(o, i.to_string(), Some(piece), false)?;
        }
        Ok(())
    }
}

/// Add the items of a list to an array option (adapter for the commands; see
/// `options_array_assign_bytes`).
///
/// # Safety
/// `o` points to a valid entry that has a table entry.
#[expect(unsafe_code)]
pub unsafe fn options_array_assign(o: *mut options_entry, s: &str) -> Result<(), CString> {
    // SAFETY: as the caller says.
    unsafe { options_array_assign_bytes(o, s.as_bytes()) }
}

#[expect(unsafe_code)]
pub unsafe fn options_is_array(o: *mut options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { OPTIONS_IS_ARRAY(o) }
}

/// Split an option name into the name and the key of an array item: `name[key]`. The key is in
/// its stored form (see `options_array_correct_key`). None if the name is empty or the brackets
/// or the key are not valid. The name and the key are bytes, which can be not valid UTF-8.
pub fn options_parse(name: impl ByteName) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let name = name.byte_name();
    if name.is_empty() {
        return None;
    }

    let Some(cp) = name.iter().position(|&b| b == b'[') else {
        return Some((name.to_vec(), None));
    };

    let end = name[cp + 1..]
        .iter()
        .position(|&b| b == b']')
        .map(|end| end + cp + 1)?;

    if end != name.len() - 1 || end == cp + 1 {
        return None;
    }

    let key = options_array_correct_key(&name[cp + 1..end])?;
    Some((name[..cp].to_vec(), Some(key)))
}

/// Why a name is not the name of an option.
#[derive(Debug, Eq, PartialEq)]
pub enum OptionsMatchError {
    /// The name is empty, or its brackets or its key are not valid.
    Invalid,
    /// No option has this name or starts with it.
    Unknown,
    /// More than one option starts with the name.
    Ambiguous,
}

/// Find the option that a name stands for: a user option (it starts with `@`), the exact name of
/// an option or its other name, or the start of the name of one option. Give the name of the
/// option and the key, which is None if the name has none. The name is bytes.
pub fn options_match_name(
    s: impl ByteName,
) -> Result<(Vec<u8>, Option<Vec<u8>>), OptionsMatchError> {
    let (parsed, key) = options_parse(s).ok_or(OptionsMatchError::Invalid)?;

    if is_user_option_name(&parsed) {
        return Ok((parsed, key));
    }

    let name = options_map_name(&parsed).map_or(parsed.as_slice(), str::as_bytes);

    let mut found: Option<&options_table_entry> = None;
    for oe in &OPTIONS_TABLE {
        if oe.name.as_bytes() == name {
            found = Some(oe);
            break;
        }
        if oe.name.as_bytes().starts_with(name) {
            if found.is_some() {
                return Err(OptionsMatchError::Ambiguous);
            }
            found = Some(oe);
        }
    }

    found
        .map(|oe| (oe.name.as_bytes().to_vec(), key))
        .ok_or(OptionsMatchError::Unknown)
}

/// The C string of the string option `name` (adapter for old callers that use the pointer; see
/// `options::string`). It stays valid until the option is set.
pub fn options_get_string_(oo: &options, name: &str) -> *const u8 {
    oo.string_ptr(name)
}

/// The value of the user option `name` (it starts with @) in `oo` or a parent, None if it is not
/// set.
pub fn options_get_user(oo: &options, name: &str) -> Option<Vec<u8>> {
    oo.find_with(name, |o| o.value.bytes().map(<[u8]>::to_vec))
        .flatten()
}

/// Read the global options of an owner (the server, session or window ones), or stop the process
/// if they are not set up.
fn options_read_global<R>(owner: OptionsOwner, f: impl FnOnce(&options) -> R) -> R {
    options_read(&[owner], |sets| f(sets[0]))
        .unwrap_or_else(|| fatalx("the global options are not set up"))
}

/// The value of a number option of the global options. It stops the process for a name that is
/// not an option or not a number.
pub fn options_global_number(name: &str) -> i64 {
    options_read_global(OptionsOwner::Server, |oo| oo.number(name))
}

/// The value of a number option of the global session options. It stops the process, as
/// `options_global_number`.
pub fn options_global_s_number(name: &str) -> i64 {
    options_read_global(OptionsOwner::GlobalSession, |oo| oo.number(name))
}

/// The value of a number option of the global window options. It stops the process, as
/// `options_global_number`.
pub fn options_global_w_number(name: &str) -> i64 {
    options_read_global(OptionsOwner::GlobalWindow, |oo| oo.number(name))
}

/// The bytes of a string option of the global options (up to the first NUL). It stops the process
/// for a name that is not an option or not a string.
pub fn options_global_string(name: &str) -> Vec<u8> {
    options_read_global(OptionsOwner::Server, |oo| oo.string(name))
}

/// The bytes of a string option of the global session options (up to the first NUL). It stops the
/// process, as `options_global_string`.
pub fn options_global_s_string(name: &str) -> Vec<u8> {
    options_read_global(OptionsOwner::GlobalSession, |oo| oo.string(name))
}

/// A new set of options for a session: its parent is the global session options (adapter for the
/// commands that make a session).
pub fn options_create_session() -> Box<options> {
    options::new(Some(OptionsOwner::GlobalSession))
}

/// The values of an array option of the global options, in order, each up to its first NUL. It
/// stops the process, as `options_global_string`, for a name that is not an option.
pub fn options_global_array(name: &str) -> Vec<Vec<u8>> {
    let found = options_read_global(OptionsOwner::Server, |oo| {
        oo.find_with(name, |o| {
            o.array_values()
                .map(|value| value.bytes().unwrap_or_default().to_vec())
                .collect()
        })
    });
    let Some(values) = found else {
        fatalx_!("no option {name}");
    };
    values
}

/// panics if internally stored value is out of range of returned type
#[track_caller]
pub fn options_get_number___<T: TryFrom<i64>>(oo: &options, name: &str) -> T {
    let Some(found) = oo.find_with(name, |o| o.is_number().then(|| o.value.number())) else {
        panic!("missing option {name}");
    };
    let Some(number) = found else {
        panic!("option {name} is not a number");
    };

    match T::try_from(number) {
        Ok(value) => value,
        Err(_) => panic!("options_get_number out of range"),
    }
}

/// The entry of this name in these options only. If there is none, make it with the default of the
/// entry of the parent (it stops the process if the parent has none). Null if it cannot be made.
#[expect(unsafe_code)]
unsafe fn options_entry_to_set(oo: *mut options, name: &[u8]) -> *mut options_entry {
    // SAFETY: the caller gives a valid set. The entries that the callees give are valid, and the
    // parent is valid (see `options_create`).
    unsafe {
        let mut o = options_get_only(oo, name);
        if o.is_null() {
            o = options_default(oo, options_parent_table_entry(oo, name));
        }
        o
    }
}

impl options {
    /// Set a string option from bytes, which end at their first NUL. A name that starts with `@`
    /// is a user option, which is made if it is not here. With `append`, the new text goes after the
    /// old text and the separator of the option. Give the entry, or None if it cannot be made.
    /// It stops the process or panics, as C does, for a name that is not a string option.
    #[expect(unsafe_code)]
    pub fn set_string(
        &mut self,
        name: impl ByteName,
        append: bool,
        new: &[u8],
    ) -> Option<NonNull<options_entry>> {
        let name = name.byte_name();
        let oo: *mut options = self;
        // SAFETY: `oo` is valid as it comes from a reference, the entries are boxes in its map, and
        // its parent is valid (see `options_create`).
        unsafe {
            let new = until_nul(new);
            let mut o = options_get_only(oo, name);
            let value = if !o.is_null() && append && (*o).is_string() {
                let separator = if is_user_option_name(name) {
                    ""
                } else {
                    (*o).table().and_then(|oe| oe.separator).unwrap_or("")
                };
                let mut joined = match &(*o).value {
                    OptionsValue::String(old) => old.to_bytes().to_vec(),
                    _ => Vec::new(),
                };
                joined.extend_from_slice(separator.as_bytes());
                joined.extend_from_slice(new);
                OptionsValue::string(&joined)
            } else {
                OptionsValue::string(new)
            };

            if o.is_null() && is_user_option_name(name) {
                o = options_add(oo, name);
            } else if o.is_null() {
                o = options_entry_to_set(oo, name);
                if o.is_null() {
                    return None;
                }
            }

            if !(*o).is_string() {
                panic!("option {} is not a string", _b(name));
            }
            (*o).value = value;
            (*o).cached.set(false);
            NonNull::new(o)
        }
    }

    /// Set a number option. Give the entry, or None if it cannot be made. It panics, as C stops,
    /// for a user option and for a name that is not a number option.
    #[expect(unsafe_code)]
    pub fn set_number(
        &mut self,
        name: impl ByteName,
        value: i64,
    ) -> Option<NonNull<options_entry>> {
        let name = name.byte_name();
        let oo: *mut options = self;
        // SAFETY: as for `set_string`.
        unsafe {
            if is_user_option_name(name) {
                panic!("user option {} must be a string", _b(name));
            }

            let o = options_entry_to_set(oo, name);
            if o.is_null() {
                return None;
            }

            if !(*o).is_number() {
                panic!("option {} is not a number", _b(name));
            }
            (*o).value = OptionsValue::Number(value);
            NonNull::new(o)
        }
    }

    /// Set a command option. The old command list is dropped first. Give the entry, or None if it
    /// cannot be made. It panics, as C stops, for a user option and for a name that is not a
    /// command option.
    #[expect(unsafe_code)]
    pub fn set_command(
        &mut self,
        name: impl ByteName,
        value: Rc<cmd_list>,
    ) -> Option<NonNull<options_entry>> {
        let name = name.byte_name();
        let oo: *mut options = self;
        // SAFETY: as for `set_string`.
        unsafe {
            if is_user_option_name(name) {
                panic!("user option {} must be a string", _b(name));
            }

            let o = options_entry_to_set(oo, name);
            if o.is_null() {
                return None;
            }

            if !(*o).is_command() {
                panic!("option {} is not a command", _b(name));
            }
            // The old list is dropped here, before the new one is set, as C does.
            (*o).value = OptionsValue::Command(value);
            NonNull::new(o)
        }
    }

    /// Set the item with this key of an array option here, or with no key add the items of a list
    /// (it clears the array first unless `append`). The array is made here, with the table entry
    /// that the parents give, if it is not set yet. Give the text of the cause if the value or the
    /// key is not right.
    #[cfg(test)]
    pub fn set_array(
        &mut self,
        name: impl ByteName,
        key: Option<&[u8]>,
        value: &[u8],
        append: bool,
    ) -> Result<(), CString> {
        self.set_array_parsed(name, key, value, append, None)
    }

    /// Like `set_array`, for an array option of commands with the list that the value makes, if
    /// the caller parsed it before (see `options_set_array`).
    #[expect(unsafe_code)]
    pub fn set_array_parsed(
        &mut self,
        name: impl ByteName,
        key: Option<&[u8]>,
        value: &[u8],
        append: bool,
        command: Option<Result<Rc<cmd_list>, Vec<u8>>>,
    ) -> Result<(), CString> {
        let name = name.byte_name();
        let Some(oe) = self.table_entry(name) else {
            return Err(CString::new("not an array").unwrap_or_default());
        };
        let oo: *mut options = self;
        // SAFETY: `oo` is valid as it comes from a reference, and the entry is a box in its map.
        unsafe {
            let mut o = options_get_only(oo, name);
            if o.is_null() {
                o = options_empty(oo, oe);
            }
            match key {
                Some(key) => options_array_set_parsed(o, key, Some(value), append, command),
                None => {
                    if !append {
                        options_array_clear(o);
                    }
                    options_array_assign_parsed(o, value, command)
                }
            }
        }
    }
}

/// If these options are the global server, session or window options.
pub fn options_is_global(oo: *const options) -> bool {
    std::ptr::eq(oo, global_options())
        || std::ptr::eq(oo, global_s_options())
        || std::ptr::eq(oo, global_w_options())
}

/// The owner of a set of options: a global set, or the object that has the set. It is a plain
/// value, so a mode can keep it, and the set is looked up when it is used (an object that is gone
/// has no set).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptionsOwner {
    Server,
    GlobalSession,
    GlobalWindow,
    Session(SessionId),
    Window(WindowId),
    Pane(PaneId),
}

impl OptionsOwner {
    /// If the options are the global server, session or window options.
    pub fn is_global(self) -> bool {
        matches!(
            self,
            Self::Server | Self::GlobalSession | Self::GlobalWindow
        )
    }
}

#[cfg(debug_assertions)]
thread_local! {
    /// How many options reads and writes are active (a debug build only). A format that is
    /// expanded inside one could read the set that the write holds.
    static OPTIONS_SCOPES: Cell<u32> = const { Cell::new(0) };
}

/// Counts an active read or write of options in a debug build, and ends the count on drop (also
/// when the code in the scope panics). It does nothing in a release build.
struct OptionsScope;

impl OptionsScope {
    fn new() -> Self {
        #[cfg(debug_assertions)]
        OPTIONS_SCOPES.set(OPTIONS_SCOPES.get() + 1);
        Self
    }
}

impl Drop for OptionsScope {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        OPTIONS_SCOPES.set(OPTIONS_SCOPES.get() - 1);
    }
}

/// Stop a debug build that is inside a read or a write of options. The code that expands a format
/// calls it first: a format reads options, so inside a write of the same table it would panic, and
/// inside a read it would hold the table longer than the read needs. `what` names the caller.
pub fn assert_no_options_scope(what: &str) {
    #[cfg(debug_assertions)]
    assert!(
        OPTIONS_SCOPES.get() == 0,
        "{what}: inside a read or a write of options"
    );
    #[cfg(not(debug_assertions))]
    let _ = what;
}

/// Run a function on the set of options of an owner, in a scope of the table that holds the set
/// (each global set has a table of its own). The function gets no call if the object of the owner
/// is gone or has no set. It reads the set and calls no code that changes a set or ends an object.
fn options_with_set<R>(owner: OptionsOwner, f: impl FnOnce(&options) -> R) -> Option<R> {
    let _scope = OptionsScope::new();
    with_state(|st| match owner {
        OptionsOwner::Server => st
            .global_sets
            .table(GlobalSet::Server)
            .with(GlobalSet::Server, f),
        OptionsOwner::GlobalSession => st
            .global_sets
            .table(GlobalSet::Session)
            .with(GlobalSet::Session, f),
        OptionsOwner::GlobalWindow => st
            .global_sets
            .table(GlobalSet::Window)
            .with(GlobalSet::Window, f),
        OptionsOwner::Session(s) => st
            .sessions
            .with_any(s, |s| s.options.as_deref().map(f))
            .flatten(),
        OptionsOwner::Window(w) => st
            .windows
            .with_any(w, |w| w.options.as_deref().map(f))
            .flatten(),
        OptionsOwner::Pane(wp) => st
            .panes
            .with_any(wp, |wp| wp.options.as_deref().map(f))
            .flatten(),
    })
}

/// Run a function on the sets of options of some owners, in the order of the list. The function
/// gets no call if one of the owners is gone. It runs inside a shared scope of the table of each
/// owner (the global sets have a table each), so the sets stay as they are while it runs. The
/// function reads the sets: it does not set or remove an option, expand a format, print or fire an
/// event, and it ends no object.
///
/// # Panics
/// If the function calls code that takes an exclusive scope of one of these tables (`options_write`
/// of an owner of the same table, or the code that changes the object), or that ends an object. A
/// debug build also panics if the function expands a format.
pub fn options_read<R>(owners: &[OptionsOwner], f: impl FnOnce(&[&options]) -> R) -> Option<R> {
    match owners {
        [] => Some(f(&[])),
        // One owner is the usual case: no list is made for it.
        [owner] => options_with_set(*owner, |set| f(&[set])),
        _ => options_read_nested(owners, &[], f),
    }
}

/// Take the scope of the first owner, then of the others in turn, and run the function on all the
/// sets (`sets` has the ones that are taken already).
fn options_read_nested<R>(
    owners: &[OptionsOwner],
    sets: &[&options],
    f: impl FnOnce(&[&options]) -> R,
) -> Option<R> {
    let Some((&owner, rest)) = owners.split_first() else {
        return Some(f(sets));
    };
    options_with_set(owner, |set| {
        let mut all = sets.to_vec();
        all.push(set);
        options_read_nested(rest, &all, f)
    })
    .flatten()
}

/// The owner of the set that has the entry which `find_with` finds for a name: this owner, or
/// the first of its parents that has it. None if no set has it, or the owner is gone. The set can
/// then be changed with `options_write`.
pub fn options_holder(mut owner: OptionsOwner, name: impl ByteName) -> Option<OptionsOwner> {
    let name = name.byte_name();
    loop {
        let (has, parent) = options_read(&[owner], |sets| {
            (sets[0].find_only(name).is_some(), sets[0].parent)
        })?;
        if has {
            return Some(owner);
        }
        owner = parent?;
    }
}

/// Run a function on the set of options of an owner, to change it. The function gets no call if
/// the owner is gone. It runs inside an exclusive scope of the table of the owner (each global set
/// has a table of its own), so nothing else holds a reference to the set while it runs. The
/// function calls the methods of `options` that set and remove options, and no code that expands a
/// format, prints, fires an event, reads an object of the same table, or ends an object. The
/// options that it removed are ended after it, when the scope has ended.
///
/// # Panics
/// If a scope of the table of the owner is open when the function is called (a read of the same
/// table, or another write), or if the function takes one. A debug build also panics if the
/// function expands a format.
pub fn options_write<R>(owner: OptionsOwner, f: impl FnOnce(&mut options) -> R) -> Option<R> {
    let result = {
        let _scope = OptionsScope::new();
        with_state(|st| match owner {
            OptionsOwner::Server => st
                .global_sets
                .table(GlobalSet::Server)
                .with_mut(GlobalSet::Server, f),
            OptionsOwner::GlobalSession => st
                .global_sets
                .table(GlobalSet::Session)
                .with_mut(GlobalSet::Session, f),
            OptionsOwner::GlobalWindow => st
                .global_sets
                .table(GlobalSet::Window)
                .with_mut(GlobalSet::Window, f),
            OptionsOwner::Session(s) => st
                .sessions
                .with_mut_any(s, |s| s.options.as_deref_mut().map(f))
                .flatten(),
            OptionsOwner::Window(w) => st
                .windows
                .with_mut_any(w, |w| w.options.as_deref_mut().map(f))
                .flatten(),
            OptionsOwner::Pane(wp) => st
                .panes
                .with_mut_any(wp, |wp| wp.options.as_deref_mut().map(f))
                .flatten(),
        })?
    };
    options_release_removed();
    Some(result)
}

/// Set the item of an array option of an owner (see `options::set_array`), or none if the owner
/// is gone. The items of an array of commands are parsed before the set is written: the parse
/// reads the aliases, and expands the formats of a `%if`, and both read options.
pub fn options_set_array(
    owner: OptionsOwner,
    name: impl ByteName,
    key: Option<&[u8]>,
    value: &[u8],
    append: bool,
) -> Option<Result<(), CString>> {
    let name = name.byte_name();
    let is_command = options_read(&[owner], |sets| {
        sets[0]
            .table_entry(name)
            .is_some_and(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_COMMAND)
    })?;
    let command = is_command.then(|| match key {
        Some(_) => cmd_parse_bytes(value, None),
        None => cmd_parse_bytes(until_nul(value), None),
    });
    options_write(owner, |set| {
        set.set_array_parsed(name, key, value, append, command)
    })
}

/// Tell the server that the option `name` changed: the code that depends on an option runs again
/// (see `options_push_changes`).
#[expect(unsafe_code)]
pub fn options_changed(name: impl ByteName) {
    // SAFETY: the function takes no pointer. It reads the tables and the global options, which
    // exist from the start of the server.
    unsafe { options_push_changes(name) }
}

impl options_entry {
    /// How often a hook has fired and when it fired last: the numbers of its subscription if it
    /// has one, else those of the option.
    pub fn fired(&self) -> (u32, time_t) {
        if self.has_monitor() {
            (
                hooks_monitor_get_fire_count(self),
                hooks_monitor_get_fire_time(self),
            )
        } else {
            (self.fire_count, self.fire_time)
        }
    }

    /// The text of the subscription of a hook that watches a monitor, or none for any other
    /// option.
    pub fn monitor_text(&self) -> Option<Vec<u8>> {
        hooks_monitor_to_bytes(self)
    }

    /// If this is an array option that has an item with this key (a key may be a number with
    /// leading zeros).
    pub fn has_array_key(&self, key: &[u8]) -> bool {
        self.is_array() && self.has_array_item(key)
    }

    /// If the item of an array option has this key.
    fn has_array_item(&self, key: &[u8]) -> bool {
        options_array_correct_key(key)
            .and_then(|key| ArrayKey::parse(&key))
            .is_some_and(|key| self.array.contains_key(&key))
    }

    /// If the option, or the item of an array option with this key, differs from its default.
    /// An option that has no table entry, and a hook with a subscription, always differs. A key
    /// that only one of them has is a difference.
    #[expect(unsafe_code)]
    pub fn differs_from_default(&self, key: Option<&[u8]>) -> bool {
        let Some(oe) = self.table() else {
            return true;
        };
        if self.has_monitor() {
            return true;
        }
        if !self.is_array() {
            return self.to_bytes(None, 0) != options_default_to_string(oe);
        }

        let mut set = options::new_root();
        // SAFETY: the set is valid, and the table entry lives as long as the process.
        let entry = unsafe { options_default(&raw mut *set, oe) };
        // SAFETY: the entry is a box in the set, which lives until the end of this function.
        let defaults = unsafe { &*entry };
        if let Some(key) = key
            && (!self.has_array_item(key) || !defaults.has_array_item(key))
        {
            return self.has_array_item(key) != defaults.has_array_item(key);
        }
        self.to_bytes(key, 0) != defaults.to_bytes(key, 0)
    }
}

/// The flags of a command that say which options it works on.
pub struct OptionsScopeFlags {
    /// The text of -t, or none if the command has no -t.
    pub target: Option<Vec<u8>>,
    /// -g: the global options.
    pub global: bool,
    /// -p: the options of a pane.
    pub pane: bool,
    /// -w: the options of a window.
    pub window: bool,
    /// -s: the server options.
    pub server: bool,
}

impl OptionsScopeFlags {
    /// The flags of the arguments of a command.
    pub fn from_args(args: &args) -> Self {
        Self {
            target: args
                .flag_values(b't')
                .last()
                .and_then(args_value::as_bytes)
                .map(<[u8]>::to_vec),
            global: args.has(b'g'),
            pane: args.has(b'p'),
            window: args.has(b'w'),
            server: args.has(b's'),
        }
    }
}

/// The text for a session, window or pane that a command needs and does not have: the target
/// is not found, or there is no current one.
fn options_scope_missing(what: &str, target: Option<&[u8]>) -> Vec<u8> {
    match target {
        Some(target) => [format!("no such {what}: ").as_bytes(), until_nul(target)].concat(),
        None => format!("no current {what}").into_bytes(),
    }
}

/// The owner of the options of the session of a find state, or none if it has none.
fn options_of_state_session(fs: &cmd_find_state) -> Option<OptionsOwner> {
    let owner = OptionsOwner::Session(fs.s?);
    options_read(&[owner], |_| owner)
}

/// The owner of the options of the window of the winlink of a find state, or none if it has none.
fn options_of_state_window(fs: &cmd_find_state) -> Option<OptionsOwner> {
    let owner = OptionsOwner::Window(winlink_window(fs.wl?)?);
    options_read(&[owner], |_| owner)
}

/// The owner of the options of the pane of a find state, or none if it has none.
fn options_of_state_pane(fs: &cmd_find_state) -> Option<OptionsOwner> {
    let owner = OptionsOwner::Pane(fs.wp?);
    options_read(&[owner], |_| owner)
}

/// The scope and the owner of the options of a window option, or the error text.
fn options_scope_of_window(
    flags: &OptionsScopeFlags,
    fs: &cmd_find_state,
) -> Result<(i32, OptionsOwner), Vec<u8>> {
    if flags.global {
        return Ok((OPTIONS_TABLE_WINDOW, OptionsOwner::GlobalWindow));
    }
    match options_of_state_window(fs) {
        Some(oo) => Ok((OPTIONS_TABLE_WINDOW, oo)),
        None => Err(options_scope_missing("window", flags.target.as_deref())),
    }
}

/// The scope and the owner of the options for an option of a name: where a command sets or shows
/// it. A user option goes by the flags (see `options_scope_from_flags_state`). The error is the
/// text of the cause.
pub fn options_scope_from_name_state(
    flags: &OptionsScopeFlags,
    window: bool,
    name: impl ByteName,
    fs: &cmd_find_state,
) -> Result<(i32, OptionsOwner), Vec<u8>> {
    let name = name.byte_name();
    if is_user_option_name(name) {
        return options_scope_from_flags_state(flags, window, fs);
    }

    let Some(oe) = OPTIONS_TABLE.iter().find(|oe| oe.name.as_bytes() == name) else {
        return Err([b"unknown option: ", name].concat());
    };

    const OPTIONS_TABLE_WINDOW_AND_PANE: i32 = OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE;
    match oe.scope {
        OPTIONS_TABLE_SERVER => Ok((OPTIONS_TABLE_SERVER, OptionsOwner::Server)),
        OPTIONS_TABLE_SESSION => {
            if flags.global {
                return Ok((OPTIONS_TABLE_SESSION, OptionsOwner::GlobalSession));
            }
            match options_of_state_session(fs) {
                Some(oo) => Ok((OPTIONS_TABLE_SESSION, oo)),
                None => Err(options_scope_missing("session", flags.target.as_deref())),
            }
        }
        OPTIONS_TABLE_WINDOW_AND_PANE if flags.pane => match options_of_state_pane(fs) {
            Some(oo) => Ok((OPTIONS_TABLE_PANE, oo)),
            None => Err(options_scope_missing("pane", flags.target.as_deref())),
        },
        // A window and pane option without -p is a window option.
        OPTIONS_TABLE_WINDOW_AND_PANE | OPTIONS_TABLE_WINDOW => options_scope_of_window(flags, fs),
        // The scope of an option in the table is always one of the above.
        _ => Err(Vec::new()),
    }
}

/// The scope and the owner of the options for the flags of a command: -s, -p, -w (or `window`,
/// for the commands of window options) and -g, and else the session. The error is the text of
/// the cause.
pub fn options_scope_from_flags_state(
    flags: &OptionsScopeFlags,
    window: bool,
    fs: &cmd_find_state,
) -> Result<(i32, OptionsOwner), Vec<u8>> {
    if flags.server {
        return Ok((OPTIONS_TABLE_SERVER, OptionsOwner::Server));
    }

    if flags.pane {
        match options_of_state_pane(fs) {
            Some(oo) => Ok((OPTIONS_TABLE_PANE, oo)),
            None => Err(options_scope_missing("pane", flags.target.as_deref())),
        }
    } else if window || flags.window {
        options_scope_of_window(flags, fs)
    } else if flags.global {
        Ok((OPTIONS_TABLE_SESSION, OptionsOwner::GlobalSession))
    } else {
        match options_of_state_session(fs) {
            Some(oo) => Ok((OPTIONS_TABLE_SESSION, oo)),
            None => Err(options_scope_missing("session", flags.target.as_deref())),
        }
    }
}

/// The style that a string option makes, or none if there is no such option, it is no string, or
/// its value is no style. A value with no format is parsed once and then kept by the entry, even
/// when it is no style (the next call gives the style that the failed parse left). A value with a
/// format is parsed on each call, after it is expanded with `ft` if there is one. The tests of the
/// style options call it; the server reads a style through `options_style`.
#[cfg(test)]
pub fn options_string_to_style(
    oo: &options,
    name: &str,
    ft: Option<&format_tree>,
) -> Option<style> {
    options_style_text(oo, name).and_then(|found| options_style_finish(found, ft))
}

/// What a read of the options finds for a style option: the style, or the text that makes it
/// after the read (see `options_style_finish`).
enum StyleText {
    /// The style, which the entry keeps (or none if the text is no style).
    Style(Option<style>),
    /// The text of a value with a format, which is expanded and parsed after the read.
    Format { text: Vec<u8>, is_colour: bool },
}

/// Find the style option `name` here or in a parent. A value with no format is parsed and kept by
/// the entry here. A value with a format is only copied: it is expanded after the read. None if
/// there is no such option, or it is no string.
fn options_style_text(oo: &options, name: &str) -> Option<StyleText> {
    oo.find_with(name, |o| {
        if !o.is_string() {
            return None;
        }
        if o.cached.get() {
            return Some(StyleText::Style(Some(o.style.get())));
        }
        let s = until_nul(o.value.bytes().unwrap_or_default());
        let is_colour = o
            .table()
            .is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_COLOUR != 0);
        log_debug!("{}: {} is '{}'", "options_string_to_style", name, _b(s));

        if s.windows(2).any(|pair| pair == b"#{") {
            return Some(StyleText::Format {
                text: s.to_vec(),
                is_colour,
            });
        }
        let mut sy = style::ZERO;
        style_set(&mut sy, &GRID_DEFAULT_CELL);
        o.cached.set(true);
        let parsed = options_style_parse(&mut sy, s, is_colour);
        o.style.set(sy);
        Some(StyleText::Style(parsed.ok().map(|()| sy)))
    })
    .flatten()
}

fn options_style_parse(sy: &mut style, text: &[u8], is_colour: bool) -> Result<(), ()> {
    if is_colour {
        style_parse_colour(sy, &GRID_DEFAULT_CELL, text)
    } else {
        style_parse(sy, &GRID_DEFAULT_CELL, text)
    }
}

/// The style of what `options_style_text` found. A value with a format is expanded with `ft` if
/// there is one, and parsed on each call: the entry does not keep it.
fn options_style_finish(found: StyleText, ft: Option<&format_tree>) -> Option<style> {
    match found {
        StyleText::Style(sy) => sy,
        StyleText::Format { text, is_colour } => {
            let mut sy = style::ZERO;
            style_set(&mut sy, &GRID_DEFAULT_CELL);
            let parsed = match ft {
                Some(ft) => {
                    let expanded = format_expand_tree(ft, &text, false);
                    options_style_parse(&mut sy, until_nul(&expanded), is_colour)
                }
                None => options_style_parse(&mut sy, &text, is_colour),
            };
            parsed.ok().map(|()| sy)
        }
    }
}

/// The style that the string option `name` of the options of an owner makes (see
/// `options_string_to_style`). The options are read, and then the style is expanded and parsed:
/// no format expands while the options are read. The first None is for an owner that is gone.
pub fn options_style(
    owner: OptionsOwner,
    name: &str,
    ft: Option<&format_tree>,
) -> Option<Option<style>> {
    let found = options_read(&[owner], |sets| options_style_text(sets[0], name))?;
    Some(found.and_then(|found| options_style_finish(found, ft)))
}

/// An error text of `prefix` and `value`, with the bytes of the value as they are (`value` has
/// no NUL).
fn options_value_error(prefix: &str, value: &[u8]) -> CString {
    CString::new([prefix.as_bytes(), value].concat()).unwrap_or_default()
}

/// Check the new value of an option with the checks of its table entry (None for a user option).
fn options_from_string_check(
    oe: Option<&options_table_entry>,
    value: &[u8],
) -> Result<(), CString> {
    let mut sy = STYLE_DEFAULT;

    let Some(oe) = oe else {
        return Ok(());
    };
    let value = until_nul(value);
    let has_format = value.windows(2).any(|pair| pair == b"#{");
    // The bytes up to the first NUL cannot make a C string with a NUL in it.
    let text = CString::new(value).unwrap_or_default();
    if oe.name == "default-shell" && !checkshell_bytes(value) {
        return Err(options_value_error("not a suitable shell: ", value));
    }
    if let Some(pattern) = oe.pattern
        && !fnmatch_c(pattern, &text, 0)
    {
        return Err(options_value_error("value is invalid: ", value));
    }
    if (oe.flags & OPTIONS_TABLE_IS_STYLE) != 0
        && !has_format
        && style_parse(&mut sy, &GRID_DEFAULT_CELL, value).is_err()
    {
        return Err(options_value_error("invalid style: ", value));
    }
    if (oe.flags & OPTIONS_TABLE_IS_COLOUR) != 0
        && !has_format
        && style_parse_colour(&mut sy, &GRID_DEFAULT_CELL, value).is_err()
    {
        return Err(options_value_error("invalid colour: ", value));
    }
    Ok(())
}

/// The flag that the value of a flag option says: on, yes and 1 are true, and off, no and 0 are
/// false, with any case of the letters. None for no value or an empty one: the flag is toggled.
fn options_parse_flag(value: Option<&[u8]>) -> Result<Option<bool>, CString> {
    let value = until_nul(value.unwrap_or_default());
    if value.is_empty() {
        Ok(None)
    } else if value == b"1"
        || value.eq_ignore_ascii_case(b"on")
        || value.eq_ignore_ascii_case(b"yes")
    {
        Ok(Some(true))
    } else if value == b"0"
        || value.eq_ignore_ascii_case(b"off")
        || value.eq_ignore_ascii_case(b"no")
    {
        Ok(Some(false))
    } else {
        Err(options_value_error("bad value: ", value))
    }
}

/// Set a flag option from the text of a value; no value toggles it.
fn options_from_string_flag(
    oo: &mut options,
    name: &[u8],
    value: Option<&[u8]>,
) -> Result<(), CString> {
    let flag = match options_parse_flag(value)? {
        Some(flag) => flag,
        None => oo.number(name) == 0,
    };
    oo.set_number(name, flag as i64);
    Ok(())
}

/// Find an entry in the options table by its exact name.
pub fn options_search(name: &str) -> Option<&'static options_table_entry> {
    OPTIONS_TABLE.iter().find(|oe| oe.name == name)
}

/// The number of the choice of a choice option that has this text.
fn options_choice_index(oe: &options_table_entry, value: &[u8]) -> Option<i32> {
    let value = until_nul(value);
    oe.choices
        .iter()
        .position(|cp| cp.as_bytes() == value)
        .map(|choice| choice as i32)
}

/// The number of the choice of a choice option that has this text. The cause has the bytes of
/// the value as they are.
pub fn options_find_choice(oe: &options_table_entry, value: &[u8]) -> Result<i32, CString> {
    options_choice_index(oe, value)
        .ok_or_else(|| options_value_error("unknown value: ", until_nul(value)))
}

/// Set a choice option from the text of a value; no value goes to the next choice, and the first
/// two choices toggle.
fn options_from_string_choice(
    oe: &options_table_entry,
    oo: &mut options,
    name: &[u8],
    value: Option<&[u8]>,
) -> Result<(), CString> {
    let choice = match value {
        None => {
            let mut choice = oo.number(name);
            #[expect(clippy::bool_to_int_with_if, reason = "more readable this way")]
            if choice < 2 {
                choice = if choice == 0 { 1 } else { 0 };
            }
            choice
        }
        Some(value) => match options_choice_index(oe, value) {
            Some(choice) => i64::from(choice),
            None => return Err(options_value_error("unknown value: ", until_nul(value))),
        },
    };
    oo.set_number(name, choice);
    Ok(())
}

/// Set the option `name` from the text of a value, by the type of its table entry `oe` (none for
/// a user option, which is a string). A string is checked, and the old text comes back if the
/// check fails. Give the text of the cause if the value is not right. The value ends at its first
/// NUL; no value is an error, except for a flag and a choice, which it toggles. A value that
/// is not valid UTF-8 is a number or a colour that is not right, and a command with the
/// characters U+FFFD in it. The set of the owner is changed with `options_write`; the result is
/// none if the owner is gone.
pub fn options_from_string_bytes(
    owner: OptionsOwner,
    oe: Option<&options_table_entry>,
    name: impl ByteName,
    value: Option<&[u8]>,
    append: bool,
) -> Option<Result<(), Vec<u8>>> {
    let name = name.byte_name();
    let value = value.map(until_nul);
    // A command is parsed before the options are written: the parse reads the aliases from the
    // options of the server, which can be the options that the write changes.
    let command = match (oe, value) {
        (Some(oe), Some(value)) if oe.type_ == options_table_type::OPTIONS_TABLE_COMMAND => {
            Some(cmd_parse_bytes(value, None))
        }
        _ => None,
    };
    options_write(owner, |oo| {
        options_from_string_set(oo, oe, name, value, append, command)
    })
}

/// Set the option in a set, as `options_from_string_bytes`. `command` is the list that the value
/// of a command option makes, if it was parsed before.
fn options_from_string_set(
    oo: &mut options,
    oe: Option<&options_table_entry>,
    name: &[u8],
    value: Option<&[u8]>,
    append: bool,
    command: Option<Result<Rc<cmd_list>, Vec<u8>>>,
) -> Result<(), Vec<u8>> {
    let value = value.map(until_nul);
    let type_ = match oe {
        Some(oe) => oe.type_,
        None if is_user_option_name(name) => options_table_type::OPTIONS_TABLE_STRING,
        None => return Err(b"bad option name".to_vec()),
    };
    let empty = || Err(b"empty value".to_vec());
    let cause = |text: CString| text.into_bytes();

    match (type_, oe, value) {
        (options_table_type::OPTIONS_TABLE_FLAG, _, value) => {
            options_from_string_flag(oo, name, value).map_err(cause)
        }
        (options_table_type::OPTIONS_TABLE_CHOICE, Some(oe), value) => {
            options_from_string_choice(oe, oo, name, value).map_err(cause)
        }
        (_, _, None) => empty(),

        (options_table_type::OPTIONS_TABLE_STRING, oe, Some(value)) => {
            let old = oo.string(name);
            oo.set_string(name, append, value);

            let new = oo.string(name);
            if let Err(err) = options_from_string_check(oe, &new) {
                oo.set_string(name, false, &old);
                return Err(cause(err));
            }
            Ok(())
        }

        (options_table_type::OPTIONS_TABLE_NUMBER, Some(oe), Some(value)) => {
            let parsed = std::str::from_utf8(value)
                .map_err(|_| c"invalid")
                .and_then(|text| strtonum_(text, oe.minimum as i64, oe.maximum as i64));
            match parsed {
                Ok(number) => {
                    oo.set_number(name, number);
                    Ok(())
                }
                Err(errstr) => Err([
                    format!("value is {}: ", errstr.to_string_lossy()).as_bytes(),
                    value,
                ]
                .concat()),
            }
        }

        (options_table_type::OPTIONS_TABLE_KEY, _, Some(value)) => {
            let key = key_string_lookup_string(value);
            if key == KEYC_UNKNOWN {
                return Err([b"bad key: ", value].concat());
            }
            oo.set_number(name, key as i64);
            Ok(())
        }

        (options_table_type::OPTIONS_TABLE_COLOUR, _, Some(value)) => {
            let number = colour_fromstring(&String::from_utf8_lossy(value)) as i64;
            if number == -1 {
                return Err([b"bad colour: ", value].concat());
            }
            oo.set_number(name, number);
            Ok(())
        }

        (options_table_type::OPTIONS_TABLE_COMMAND, _, Some(value)) => {
            match command.unwrap_or_else(|| cmd_parse_bytes(value, None)) {
                Err(error) => Err(until_nul(&error).to_vec()),
                Ok(cmdlist) => {
                    oo.set_command(name, cmdlist);
                    Ok(())
                }
            }
        }

        // Only a user option has no entry, and it is a string, so this does not happen.
        (_, None, Some(_)) => Err(b"bad option name".to_vec()),
    }
}

#[expect(unsafe_code)]
pub unsafe fn options_push_changes(name: impl ByteName) {
    // The options that were removed end first, as C ends them when it removes them.
    options_release_removed();
    let __func__ = c!("options_push_changes");
    let bytes = name.byte_name();
    // The names of the options of the table are ASCII, so a name that is not valid UTF-8 is the
    // name of a user option, and "@" does the same as it.
    let name = std::str::from_utf8(bytes).unwrap_or("@");
    // Each block below has one pointer from an `all_*` cursor, which gives live objects, and uses
    // it in its own pass of the loop. The callees are old code that take a live client, window,
    // pane or session.
    // SAFETY: `__func__` is a C string.
    log_debug!("{}: {}", unsafe { _s(__func__) }, _b(bytes));

    if name == "theme" || name.starts_with("dark-theme-") || name.starts_with("light-theme-") {
        for loop_ in all_clients().map(NonNull::as_ptr) {
            // SAFETY: as above, `loop_` is a live client.
            unsafe {
                server_client_update_theme_colours(loop_);
                if (*loop_).tty.flags.intersects(tty_flags::TTY_OPENED) {
                    tty_invalidate(&mut (*loop_).tty);
                }
                server_redraw_client(loop_);
            }
        }
    }

    if name == "automatic-rename" {
        for w in all_windows().map(NonNull::as_ptr) {
            // SAFETY: as above, `w` is a live window, and its active pane is null or live.
            unsafe {
                if (*w).active_ptr().is_null() {
                    continue;
                }
                if (*w).options_ref().number(name) != 0 {
                    (*(*w).active_ptr()).flags |= window_pane_flags::PANE_CHANGED;
                }
            }
        }
    }

    if name == "cursor-colour" {
        for wp in all_panes() {
            // SAFETY: as above, `wp` is a live pane.
            unsafe { window_pane_default_cursor(wp.as_ptr()) };
        }
    }

    if name == "cursor-style" {
        for wp in all_panes() {
            // SAFETY: as above, `wp` is a live pane.
            unsafe { window_pane_default_cursor(wp.as_ptr()) };
        }
    }

    if name == "fill-character" {
        for w in all_window_ids().collect::<Vec<_>>() {
            window_set_fill_cells_id(w);
        }
    }

    if name == "key-table" {
        for loop_ in all_client_ids() {
            server_client_set_key_table(loop_, None);
        }
    }

    if name == "user-keys" {
        for loop_ in all_clients().map(NonNull::as_ptr) {
            // SAFETY: as above, `loop_` is a live client.
            unsafe {
                if (*loop_).tty.flags.intersects(tty_flags::TTY_OPENED) {
                    tty_keys_build(&mut (*loop_).tty);
                }
            }
        }
    }

    if name == "status" || name == "status-interval" {
        status_timer_start_all();
    }

    if matches!(
        name,
        "status"
            | "status-position"
            | "pane-border-indicators"
            | "pane-border-lines"
            | "pane-border-status"
            | "pane-scrollbars"
            | "pane-scrollbars-timeout"
            | "pane-scrollbars-position"
            | "pane-scrollbars-style"
    ) {
        redraw_invalidate_all_scenes();
    }

    if name == "monitor-silence" {
        alerts_reset_all();
    }

    if name == "window-style" || name == "window-active-style" {
        for wp in all_panes() {
            // SAFETY: as above, `wp` is a live pane.
            unsafe {
                (*wp.as_ptr()).flags |=
                    window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
            }
        }
    }

    if name.starts_with('@') {
        for wp in all_panes() {
            // SAFETY: as above, `wp` is a live pane.
            unsafe { (*wp.as_ptr()).flags |= window_pane_flags::PANE_STYLECHANGED };
        }
    }

    if name == "pane-colours" {
        for wp in all_panes().map(NonNull::as_ptr) {
            // SAFETY: as above, `wp` is a live pane.
            unsafe {
                if let Some(oo) = (*wp).options.as_deref() {
                    colour_palette_from_option(Some(&mut (*wp).palette), oo);
                }
            }
        }
    }

    if name == "pane-border-status"
        || name == "pane-scrollbars"
        || name == "pane-scrollbars-position"
    {
        for w in all_windows() {
            // SAFETY: as above, `w` is a live window.
            unsafe {
                (*w.as_ptr()).sb = (*w.as_ptr()).options_ref().number("pane-scrollbars") as i32;
                (*w.as_ptr()).sb_pos = (*w.as_ptr())
                    .options_ref()
                    .number("pane-scrollbars-position")
                    as i32;
                layout_fix_panes(window_id_of(w.as_ptr()), None);
            }
        }
    }

    if name == "pane-scrollbars" {
        for wp in all_panes().map(NonNull::as_ptr) {
            // SAFETY: as above, `wp` is a live pane.
            unsafe { window_pane_scrollbar_hide(wp) };
        }
    }

    if name == "pane-scrollbars-style" {
        for wp in all_panes().map(NonNull::as_ptr) {
            // SAFETY: as above, `wp` is a live pane.
            unsafe {
                if let Some(oo) = (*wp).options.as_deref() {
                    style_set_scrollbar_style_from_option(&mut (*wp).scrollbar_style, oo);
                }
            }
        }
        for w in all_windows() {
            // SAFETY: as above, `w` is a live window.
            layout_fix_panes(unsafe { window_id_of(w.as_ptr()) }, None);
        }
    }

    if name == "codepoint-widths" {
        utf8_update_width_cache(&options_global_array("codepoint-widths"));
    }
    if name == "input-buffer-size" {
        input_set_buffer_size(options_global_number(name) as usize);
    }
    if name == "history-limit" {
        for s in all_sessions() {
            // SAFETY: as above, `s` is a live session.
            session_update_history(unsafe { session_id_of(s.as_ptr()) });
        }
    }
    for s in all_sessions() {
        // SAFETY: as above, `s` is a live session.
        unsafe { status_update_cache(s.as_ptr()) };
    }

    recalculate_sizes();

    for loop_ in all_clients().map(NonNull::as_ptr) {
        // SAFETY: as above, `loop_` is a live client.
        unsafe {
            if (*loop_).session.is_some() {
                server_redraw_client(loop_);
            }
        }
    }
}

/// Unset an option of these options only (nothing if it is not here). With a key, remove that
/// item of an array option. Else the global options get the default value, and other options lose
/// the entry. The cause is the text of the error of the array.
pub fn options_remove_or_default_name(
    set: &mut options,
    name: impl ByteName,
    key: Option<&[u8]>,
) -> Result<(), Vec<u8>> {
    options_remove_or_default_parsed(set, name, key, None)
}

/// As `options_remove_or_default_name`. A caller that is inside a write gives the list that the
/// default of a command option makes (see `options_default_command`).
#[expect(unsafe_code)]
pub fn options_remove_or_default_parsed(
    set: &mut options,
    name: impl ByteName,
    key: Option<&[u8]>,
    command: Option<Result<Rc<cmd_list>, Vec<u8>>>,
) -> Result<(), Vec<u8>> {
    let name = name.byte_name();
    let oo: *mut options = set;
    // SAFETY: `oo` is valid as it comes from a reference. The entry is a box in its map, and it is
    // not used after it is removed or set again.
    unsafe {
        let o = options_get_only(oo, name);
        if o.is_null() {
            return Ok(());
        }

        let Some(key) = key else {
            if !(*o).tableentry.is_null() && options_is_global(oo) {
                options_default_parsed(oo, (*o).tableentry, command);
            } else {
                options_remove(oo, o);
            }
            return Ok(());
        };
        options_array_set(o, key, None, false).map_err(CString::into_bytes)
    }
}

/// Unset an option in the set that has its entry: the set of this owner, or the first of its
/// parents that has it (the entry that `options_get` finds). Nothing happens if no set has it.
/// See `options_remove_or_default_name`.
pub fn options_unset_found(
    owner: OptionsOwner,
    name: impl ByteName,
    key: Option<&[u8]>,
) -> Result<(), Vec<u8>> {
    let name = name.byte_name();
    let Some(holder) = options_holder(owner, name) else {
        return Ok(());
    };
    // A default that is a command is parsed before the write (it reads the aliases).
    let command = options_default_command(name);
    options_write(holder, |set| {
        // The entry can be found by its other name: it is unset by its own name.
        let Some(entry_name) = set.find_only(name).map(|o| o.name().to_vec()) else {
            return Ok(());
        };
        options_remove_or_default_parsed(set, entry_name, key, command)
    })
    .unwrap_or(Ok(()))
}

/// Unset an option in the set of this owner and in each of its parents, one after the other (see
/// `options_remove_or_default_name`): a global set gets the default value.
pub fn options_unset_chain(owner: OptionsOwner, name: impl ByteName) {
    let name = name.byte_name();
    let mut next = Some(owner);
    while let Some(owner) = next {
        // A default that is a command is parsed before the write (it reads the aliases).
        let command = options_default_command(name);
        // The cause of an error does not matter here, as in C: only an array key gives one.
        next = options_write(owner, |set| {
            _ = options_remove_or_default_parsed(set, name, None, command);
            set.parent
        })
        .flatten();
    }
}

#[cfg(test)]
#[expect(unsafe_code)]
mod tests {
    use super::*;

    fn order(k1: &str, k2: &str) -> cmp::Ordering {
        let key = |text| ArrayKey::parse(text).unwrap();
        key(k1).cmp(&key(k2))
    }

    #[test]
    fn keys_are_numbers_text_or_invalid() {
        use options_array_key_kind::*;
        assert_eq!(options_array_key_to_number("0"), Number(0));
        assert_eq!(options_array_key_to_number("0042"), Number(42));
        assert_eq!(options_array_key_to_number("4294967295"), Number(u32::MAX));
        assert_eq!(options_array_key_to_number("4294967296"), Invalid);
        assert_eq!(options_array_key_to_number(""), Invalid);
        assert_eq!(options_array_key_to_number("zoom"), Text);
        assert_eq!(options_array_key_to_number("1a"), Text);
        assert_eq!(options_array_key_to_number("-1"), Text);
    }

    #[test]
    fn owned_options_give_the_set_and_none_is_null() {
        assert_eq!(size_of::<Option<Box<options>>>(), size_of::<*mut options>());
        assert!(None::<Box<options>>.as_deref().is_none());
        // The parent is the global session set, which the server state owns.
        set_global_s_options(options::new_root());
        let child = Some(options::new(Some(OptionsOwner::GlobalSession)));
        assert_eq!(
            child.as_deref().unwrap().parent,
            Some(OptionsOwner::GlobalSession)
        );
        let parent = child.as_deref().unwrap().parent.unwrap();
        assert_eq!(
            options_with_set(parent, |set| std::ptr::from_ref(set).cast_mut()),
            Some(global_s_options())
        );
        assert!(child.as_deref().is_some());
        // SAFETY: the global set is valid.
        assert!(unsafe { &mut *global_s_options() }.tree.is_empty());
        drop(child);
        free_global_options();
    }

    #[test]
    fn the_holder_of_a_name_is_the_first_set_that_has_it() {
        // The parent is the global session set, and its child is the global window set: the server
        // state owns both.
        set_global_s_options(options::new_root());
        set_global_w_options(options::new(Some(OptionsOwner::GlobalSession)));
        let (parent, child) = (OptionsOwner::GlobalSession, OptionsOwner::GlobalWindow);
        assert!(options_holder(child, "@x").is_none());
        options_write(parent, |set| set.set_string("@x", false, b"p")).unwrap();
        assert_eq!(options_holder(child, "@x"), Some(parent));
        options_write(child, |set| set.set_string("@x", false, b"c")).unwrap();
        assert_eq!(options_holder(child, "@x"), Some(child));
        assert_eq!(options_holder(parent, "@x"), Some(parent));
        free_global_options();
    }

    #[test]
    fn a_command_option_of_the_server_is_set_with_the_aliases_of_the_server() {
        // The parse of the command reads the aliases from the set that the write changes.
        set_global_options(options::new_root());
        // SAFETY: the global set is valid, and no scope is open: nothing else uses it. The default
        // of a command option is parsed, which reads the aliases from the same set.
        unsafe {
            options_default(global_options(), options_search("command-alias").unwrap());
            options_default(
                global_options(),
                options_search("default-client-command").unwrap(),
            );
        }
        options_write(OptionsOwner::Server, |set| {
            set.set_array("command-alias", Some(b"0"), b"mynew=new-session -d", false)
                .unwrap();
        })
        .unwrap();
        let oe = options_search("default-client-command");
        assert_eq!(
            options_from_string_bytes(
                OptionsOwner::Server,
                oe,
                "default-client-command",
                Some(b"mynew"),
                false
            ),
            Some(Ok(()))
        );
        let command = options_read(&[OptionsOwner::Server], |sets| {
            sets[0].command("default-client-command")
        })
        .flatten();
        assert!(command.is_some());
        free_global_options();
    }

    #[test]
    fn a_command_option_of_the_server_is_unset_with_the_aliases_of_the_server() {
        // The default of a command option is parsed, which reads the aliases from the set that the
        // unset changes: the parse is done before the write.
        set_global_options(options::new_root());
        // SAFETY: the global set is valid, and no scope is open: nothing else uses it.
        unsafe {
            options_default(global_options(), options_search("command-alias").unwrap());
            options_default(
                global_options(),
                options_search("default-client-command").unwrap(),
            );
        }
        let command = || {
            options_read(&[OptionsOwner::Server], |sets| {
                sets[0].command("default-client-command")
            })
            .flatten()
        };
        assert_eq!(
            options_from_string_bytes(
                OptionsOwner::Server,
                options_search("default-client-command"),
                "default-client-command",
                Some(b"display-message -p one"),
                false
            ),
            Some(Ok(()))
        );
        let set = command().unwrap();
        options_unset_chain(OptionsOwner::Server, "default-client-command");
        assert!(!Rc::ptr_eq(&command().unwrap(), &set));
        assert_eq!(
            options_unset_found(OptionsOwner::Server, "default-client-command", None),
            Ok(())
        );
        free_global_options();
    }

    #[test]
    #[should_panic(expected = "table already borrowed")]
    fn a_write_inside_a_read_of_the_same_owner_panics() {
        set_global_s_options(options::new_root());
        options_read(&[OptionsOwner::GlobalSession], |_| {
            options_write(OptionsOwner::GlobalSession, |set| {
                set.set_string("@x", false, b"1");
            });
        });
    }

    #[test]
    fn a_write_of_a_global_set_runs_inside_a_read_of_another_one() {
        // A hook of the global session options is parsed with the aliases of the server options.
        set_global_options(options::new_root());
        set_global_s_options(options::new_root());
        let seen = options_read(&[OptionsOwner::Server], |_| {
            options_write(OptionsOwner::GlobalSession, |set| {
                set.set_string("@x", false, b"1");
                set.string("@x")
            })
        });
        assert_eq!(seen, Some(Some(b"1".to_vec())));
        // The same for a read of the two sets in turn.
        let both = options_read(
            &[OptionsOwner::Server, OptionsOwner::GlobalSession],
            |sets| sets.len(),
        );
        assert_eq!(both, Some(2));
        free_global_options();
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "inside a read or a write of options")]
    fn a_format_is_not_expanded_inside_a_read() {
        set_global_s_options(options::new_root());
        let ft = FormatTree::new(None, None, 0, format_flags::FORMAT_NOJOBS);
        options_read(&[OptionsOwner::GlobalSession], |_| ft.expand(b"x"));
    }

    #[test]
    fn a_hook_is_parsed_before_its_set_is_written() {
        // The parse of a %if expands a format, which reads the set that the write changes.
        set_global_s_options(options::new_root());
        let owner = OptionsOwner::GlobalSession;
        options_write(owner, |set| {
            set.set_string("@x", false, b"1");
            // SAFETY: the pointer comes from the reference of the set, which nothing else uses.
            unsafe { options_default(set, options_search("after-new-window").unwrap()) };
        })
        .unwrap();
        let text = b"%if #{==:#{@x},1}\nlist-keys\n%endif";
        let result = options_set_array(owner, "after-new-window", Some(b"0"), text, false);
        assert_eq!(result, Some(Ok(())));
        let items = options_read(&[owner], |sets| {
            sets[0]
                .find_only("after-new-window")
                .map(|o| o.array_keys().len())
        });
        assert_eq!(items, Some(Some(1)));
        free_global_options();
    }

    #[test]
    fn a_removed_option_is_ended_when_the_code_that_removed_it_says_so() {
        let mut set = options::new_root();
        set.set_string("@x", false, b"v");
        set.set_string("@y", false, b"v");
        assert!(options_remove_or_default_name(&mut set, "@x", None).is_ok());
        // The entry is out of the set, and not ended yet.
        assert!(!set.is_set("@x"));
        assert_eq!(REMOVED.with(|removed| removed.borrow().len()), 1);
        options_release_removed();
        assert_eq!(REMOVED.with(|removed| removed.borrow().len()), 0);
        assert!(set.is_set("@y"));

        // The write of an owner ends the options that it removed.
        set_global_s_options(options::new_root());
        let owner = OptionsOwner::GlobalSession;
        options_write(owner, |set| set.set_string("@z", false, b"v")).unwrap();
        options_write(owner, |set| {
            assert!(options_remove_or_default_name(set, "@z", None).is_ok());
        })
        .unwrap();
        assert_eq!(REMOVED.with(|removed| removed.borrow().len()), 0);
        assert_eq!(options_holder(owner, "@z"), None);
        free_global_options();
    }

    #[test]
    fn a_plain_style_is_kept_by_the_entry_and_a_format_style_is_not() {
        let mut set = options::new_root();
        set.set_string("@plain", false, b"fg=red,bold");
        set.set_string("@format", false, b"#{?#{==:a,a},fg=red,fg=blue},bold");
        set.set_string("@bad", false, b"nonsense");
        let cached = |name: &str| set.find_only(name).unwrap().cached.get();
        let ft = FormatTree::new(None, None, 0, format_flags::FORMAT_NOJOBS);

        assert!(!cached("@plain"));
        let plain = options_string_to_style(&set, "@plain", Some(ft.tree())).unwrap();
        assert!(cached("@plain"));
        assert_eq!(plain.gc.fg, 1);
        // The next call gives the style that the entry keeps.
        let again = options_string_to_style(&set, "@plain", None).unwrap();
        assert!(again.gc.fg == plain.gc.fg && again.gc.attr == plain.gc.attr);

        // A format is expanded on each call, and the entry keeps nothing.
        let format = options_string_to_style(&set, "@format", Some(ft.tree())).unwrap();
        assert!(!cached("@format"));
        assert!(format.gc.fg == plain.gc.fg && format.gc.attr == plain.gc.attr);
        let format = options_string_to_style(&set, "@format", Some(ft.tree())).unwrap();
        assert!(!cached("@format"));
        assert_eq!(format.gc.fg, plain.gc.fg);
        // With no tree the text is parsed as it is, and a format is no style.
        assert!(options_string_to_style(&set, "@format", None).is_none());
        assert!(!cached("@format"));

        // A text that is no style gives none, and the entry keeps what the parse left.
        assert!(options_string_to_style(&set, "@bad", None).is_none());
        assert!(cached("@bad"));
        assert!(options_string_to_style(&set, "@bad", None).is_some());
        // A name that is not there gives none.
        assert!(options_string_to_style(&set, "@missing", None).is_none());
    }

    #[test]
    fn the_style_of_an_owner_is_read_first_and_expanded_after() {
        set_global_s_options(options::new_root());
        let owner = OptionsOwner::GlobalSession;
        options_write(owner, |set| {
            set.set_string("@plain", false, b"fg=red,bold");
            set.set_string("@format", false, b"#{?#{==:a,a},fg=red,fg=blue},bold");
        })
        .unwrap();
        let ft = FormatTree::new(None, None, 0, format_flags::FORMAT_NOJOBS);

        let plain = options_style(owner, "@plain", Some(ft.tree()))
            .unwrap()
            .unwrap();
        let format = options_style(owner, "@format", Some(ft.tree()))
            .unwrap()
            .unwrap();
        assert_eq!(plain.gc.fg, 1);
        assert!(format.gc.fg == plain.gc.fg && format.gc.attr == plain.gc.attr);
        // A name that is not there gives no style; an owner that is gone gives no answer.
        assert!(options_style(owner, "@missing", None).unwrap().is_none());
        assert!(
            options_style(OptionsOwner::Session(SessionId(u32::MAX)), "@plain", None).is_none()
        );
        free_global_options();
    }

    #[test]
    fn the_holder_by_owner_is_the_first_owner_that_has_the_name() {
        set_global_s_options(options::new_root());
        set_global_w_options(options::new_root());
        let session = OptionsOwner::GlobalSession;
        assert_eq!(options_holder(session, "@x"), None);
        options_write(session, |set| set.set_string("@x", false, b"p")).unwrap();
        assert_eq!(options_holder(session, "@x"), Some(session));
        assert_eq!(options_holder(OptionsOwner::GlobalWindow, "@x"), None);
        // The unset of the chain removes the option from the set that has it.
        options_unset_chain(session, "@x");
        assert_eq!(options_holder(session, "@x"), None);
        options_write(session, |set| set.set_string("@y", false, b"p")).unwrap();
        assert!(options_unset_found(session, "@y", None).is_ok());
        assert_eq!(options_holder(session, "@y"), None);
        free_global_options();
    }

    #[test]
    fn numbers_are_stored_plain() {
        assert_eq!(options_array_correct_key("007").as_deref(), Some(&b"7"[..]));
        assert_eq!(
            options_array_correct_key("zoom").as_deref(),
            Some(&b"zoom"[..])
        );
        assert_eq!(options_array_correct_key("99999999999"), None);
        assert_eq!(options_array_correct_key(""), None);
    }

    #[test]
    fn numbers_sort_first_and_by_value() {
        assert_eq!(order("2", "10"), cmp::Ordering::Less);
        assert_eq!(order("10", "2"), cmp::Ordering::Greater);
        assert_eq!(order("10", "a"), cmp::Ordering::Less);
        assert_eq!(order("a", "10"), cmp::Ordering::Greater);
        assert_eq!(order("a", "b"), cmp::Ordering::Less);
        assert_eq!(order("b", "b"), cmp::Ordering::Equal);
    }

    #[test]
    fn a_map_of_keys_lists_numbers_first_and_then_text() {
        let mut map = BTreeMap::new();
        for key in ["zoom", "100", "apple", "10", "2", "Zoom", "0", "1", "007"] {
            let key = options_array_correct_key(key).unwrap();
            map.insert(ArrayKey::parse(&key).unwrap(), key);
        }
        let keys: Vec<&str> = map
            .values()
            .map(|key| std::str::from_utf8(key).unwrap())
            .collect();
        assert_eq!(
            keys,
            ["0", "1", "2", "7", "10", "100", "Zoom", "apple", "zoom"]
        );
        assert_eq!(ArrayKey::parse(""), None);
        assert_eq!(ArrayKey::parse("4294967296"), None);
        assert_eq!(
            ArrayKey::parse("4294967295"),
            Some(ArrayKey::Number(u32::MAX))
        );
    }

    /// The names of the entries in a walk of the set.
    fn names(oo: *mut options) -> Vec<String> {
        // SAFETY: oo is a set made by the test, and the walk changes nothing.
        let set = unsafe { &*oo };
        set.entries()
            .map(|o| String::from_utf8_lossy(o.name()).into_owned())
            .collect()
    }

    #[test]
    fn an_option_differs_from_its_default_by_its_value() {
        let mut set = options::new_root();
        let oe = options_search("escape-time").unwrap();
        // SAFETY: the set is valid, and the table entry lives as long as the process.
        unsafe { options_default(&raw mut *set, oe) };
        let o = |set: &options| {
            set.find_with("escape-time", |o| o.differs_from_default(None))
                .unwrap()
        };

        assert!(!o(&set));
        set.set_number("escape-time", 11);
        assert!(o(&set));
        set.set_number("escape-time", 10);
        assert!(!o(&set));

        // A user option has no default.
        set.set_string("@user", false, b"v");
        assert!(
            set.find_with("@user", |o| o.differs_from_default(None))
                .unwrap()
        );
    }

    #[test]
    fn an_item_of_an_array_differs_from_its_default_by_its_value_or_its_key() {
        let mut set = options::new_root();
        let oe = options_search("status-format").unwrap();
        // SAFETY: as above.
        unsafe { options_default(&raw mut *set, oe) };
        let differs = |set: &options, key: Option<&str>| {
            set.find_with("status-format", |o| {
                o.differs_from_default(key.map(str::as_bytes))
            })
            .unwrap()
        };

        assert!(!differs(&set, None));
        assert!(!differs(&set, Some("0")));
        set.set_array("status-format", Some(b"0"), b"changed", false)
            .unwrap();
        set.set_array("status-format", Some(b"5"), b"new", false)
            .unwrap();
        assert!(differs(&set, None));
        assert!(differs(&set, Some("0")));
        assert!(!differs(&set, Some("1")));
        // A key that only the option has differs, and a key that neither has does not.
        assert!(differs(&set, Some("5")));
        assert!(!differs(&set, Some("9")));
    }

    #[test]
    fn entries_are_walked_by_name_and_found_by_the_other_name() {
        // SAFETY: the sets are made here, nothing else uses them, and they are freed at the end.
        unsafe {
            set_global_s_options(options::new_root());
            let parent = global_s_options();
            let oo = options_create(Some(OptionsOwner::GlobalSession));
            for name in ["status", "@b", "Zed", "exit-empty", "@a"] {
                options_add(oo, name.as_bytes());
            }
            assert_eq!(names(oo), ["@a", "@b", "Zed", "exit-empty", "status"]);
            assert!(names(parent).is_empty());

            // A name that is in the table of other names finds the entry of the table name.
            options_default(oo, options_search("cursor-colour").unwrap());
            let o = options_get_only(oo, "cursor-colour");
            assert!(!o.is_null());
            assert_eq!(options_get_only(oo, "cursor-color"), o);
            assert_eq!(
                (*oo).find_only("cursor-color").map(std::ptr::from_ref),
                Some(o.cast_const())
            );
            assert!(options_get_only(oo, "cursor-colors").is_null());

            // The entry of a parent is found with `options_get` and not with `options_get_only`.
            options_default(parent, options_search("status").unwrap());
            options_remove(oo, options_get_only(oo, "status"));
            assert!(options_get_only(oo, "status").is_null());
            assert!((*oo).find_with("status", |_| ()).is_some());

            // A new entry of a name takes the place of the old one.
            options_add(oo, b"@a");
            let o = options_add(oo, b"@a");
            assert_eq!(options_get_only(oo, "@a"), o);
            assert_eq!(
                names(oo),
                ["@a", "@b", "Zed", "cursor-colour", "exit-empty"]
            );

            options_free(oo);
            free_global_options();
        }
    }

    #[test]
    fn the_getters_and_setters_work_on_references_and_parents() {
        // SAFETY: the sets are made here, nothing else uses them, and they are freed at the end.
        unsafe {
            set_global_s_options(options::new_root());
            let parent = global_s_options();
            let oo = options_create(Some(OptionsOwner::GlobalSession));
            options_default(parent, options_search("status-interval").unwrap());
            options_default(parent, options_search("status-left").unwrap());
            let (parent_ref, child) = (&mut *parent, &mut *oo);

            // A child reads the options of its parent.
            assert_eq!(child.number("status-interval"), 15);
            assert_eq!(child.string("status-left"), b"[#{session_name}] ");
            assert_eq!(options_get_number___::<u32>(child, "status-interval"), 15);

            // A set makes the entry in the child from the entry of the parent, and not in the
            // parent.
            assert!(child.set_number("status-interval", 3).is_some());
            assert_eq!(child.number("status-interval"), 3);
            assert_eq!(parent_ref.number("status-interval"), 15);
            assert!(!options_get_only(oo, "status-interval").is_null());

            // A string is added to only when this set has the option; the text ends at its first NUL.
            assert!(child.set_string("status-left", true, b"<>\0no").is_some());
            assert_eq!(child.string("status-left"), b"<>");
            assert!(child.set_string("status-left", true, b"!").is_some());
            assert_eq!(child.string("status-left"), b"<>!");
            assert_eq!(parent_ref.string("status-left"), b"[#{session_name}] ");
            assert!(child.set_string("@user", false, b"ab\0cd").is_some());
            assert!(child.set_string("@user", true, b"ef").is_some());
            assert_eq!(child.string("@user"), b"abef");
            let o = child.set_string("@user", false, b"new");
            assert!(o.is_some());
            assert_eq!(child.string("@user"), b"new");

            options_free(oo);
            free_global_options();
        }
    }

    #[test]
    fn a_flag_and_a_choice_are_read_from_bytes() {
        let flag = |value: &[u8]| options_parse_flag(Some(value)).map_err(CString::into_bytes);
        assert_eq!(options_parse_flag(None), Ok(None));
        assert_eq!(flag(b""), Ok(None));
        for yes in [&b"1"[..], b"on", b"On", b"YES", b"yes"] {
            assert_eq!(flag(yes), Ok(Some(true)));
        }
        for no in [&b"0"[..], b"off", b"OFF", b"No", b"no"] {
            assert_eq!(flag(no), Ok(Some(false)));
        }
        assert_eq!(flag(b"maybe"), Err(b"bad value: maybe".to_vec()));
        assert_eq!(flag(b"yess"), Err(b"bad value: yess".to_vec()));
        assert_eq!(flag(b"\xff"), Err(b"bad value: \xff".to_vec()));
        // The value ends at its first NUL, as a C string does.
        assert_eq!(flag(b"on\0x"), Ok(Some(true)));
        assert_eq!(flag(b"\0x"), Ok(None));

        let status = options_search("status").unwrap();
        assert_eq!(options_find_choice(status, b"off"), Ok(0));
        assert_eq!(options_find_choice(status, b"5"), Ok(5));
        assert_eq!(options_find_choice(status, b"2\0x"), Ok(2));
        let unknown = options_find_choice(status, b"nonsense").unwrap_err();
        assert_eq!(unknown.to_bytes(), b"unknown value: nonsense");
        let empty = options_find_choice(status, b"").unwrap_err();
        assert_eq!(empty.to_bytes(), b"unknown value: ");
    }

    #[test]
    fn the_error_of_an_unknown_choice_has_the_bytes_of_the_value() {
        let status = options_search("status").unwrap();
        let unknown = options_find_choice(status, b"a\x80b\xe9\0x").unwrap_err();
        assert_eq!(unknown.to_bytes(), b"unknown value: a\x80b\xe9");
    }

    #[test]
    fn the_checks_of_a_value_use_its_table_entry() {
        let check = |name: &str, value: &[u8]| {
            options_from_string_check(options_search(name), value).map_err(CString::into_bytes)
        };
        // A user option and an option with no check take any value.
        assert_eq!(options_from_string_check(None, b"anything"), Ok(()));
        assert_eq!(check("status-left", b"fg=nonsense"), Ok(()));
        // A pattern.
        assert_eq!(check("default-size", b"80x24"), Ok(()));
        assert_eq!(
            check("default-size", b"5"),
            Err(b"value is invalid: 5".to_vec())
        );
        // A style: a format is not checked.
        assert_eq!(check("status-style", b"fg=red,bg=blue"), Ok(()));
        assert_eq!(check("status-style", b"#{?x,fg=nonsense,}"), Ok(()));
        assert_eq!(
            check("status-style", b"fg=nonsense"),
            Err(b"invalid style: fg=nonsense".to_vec())
        );
        // A colour that is kept as a string.
        assert_eq!(check("dark-theme-black", b"red"), Ok(()));
        assert_eq!(
            check("dark-theme-black", b"nonsense"),
            Err(b"invalid colour: nonsense".to_vec())
        );
        // A shell: the name has to be the path of a program.
        assert_eq!(
            check("default-shell", b"sh"),
            Err(b"not a suitable shell: sh".to_vec())
        );
        assert_eq!(
            check("default-shell", b""),
            Err(b"not a suitable shell: ".to_vec())
        );
        assert_eq!(check("default-shell", b"/bin/sh"), Ok(()));
    }

    #[test]
    fn the_error_for_a_style_or_a_colour_keeps_the_bytes_of_the_value() {
        let check = |name: &str, value: &[u8]| {
            options_from_string_check(options_search(name), value).map_err(CString::into_bytes)
        };
        assert_eq!(
            check("status-style", b"fg=a\xff\x80"),
            Err(b"invalid style: fg=a\xff\x80".to_vec())
        );
        assert_eq!(
            check("dark-theme-black", b"\x80\xff"),
            Err(b"invalid colour: \x80\xff".to_vec())
        );
        // The value ends at its first NUL.
        assert_eq!(
            check("dark-theme-black", b"\x80\0x"),
            Err(b"invalid colour: \x80".to_vec())
        );
    }

    #[test]
    fn the_text_of_a_value_depends_on_the_type_of_the_option() {
        let default = |name: &str| options_default_to_string(options_search(name).unwrap());
        assert_eq!(default("status-interval"), b"15");
        assert_eq!(default("status-left"), b"[#{session_name}] ");
        assert_eq!(default("status"), b"on");
        assert_eq!(default("exit-empty"), b"on");
        assert_eq!(default("prefix"), b"C-b");
        assert_eq!(default("status-fg"), b"default");
        assert_eq!(default("default-client-command"), b"new-session");

        // SAFETY: the sets are made here, nothing else uses them, and they are freed at the end.
        unsafe {
            let oo = options_create(None);
            let to_bytes = |name: &str, key: Option<&str>, numeric: i32| {
                let o = options_get_only(oo, name);
                assert!(!o.is_null());
                (*o).to_bytes(key.map(str::as_bytes), numeric)
            };
            for name in [
                "status-interval",
                "exit-empty",
                "prefix",
                "status-fg",
                "status",
            ] {
                options_default(oo, options_search(name).unwrap());
            }
            assert_eq!(to_bytes("status-interval", None, 0), b"15");
            assert_eq!(to_bytes("exit-empty", None, 0), b"on");
            assert_eq!(to_bytes("exit-empty", None, 1), b"1");
            assert_eq!(to_bytes("prefix", None, 0), b"C-b");
            assert_eq!(to_bytes("status-fg", None, 0), b"default");
            assert_eq!(to_bytes("status", None, 0), b"on");

            // An array option: the items in the order of the keys, with a space between.
            let o = options_empty(oo, options_search("user-keys").unwrap());
            assert_eq!(to_bytes("user-keys", None, 0), b"");
            for (key, value) in [("b", "text"), ("10", "ten"), ("2", "two")] {
                options_array_set(o, key, Some(value), false).unwrap();
            }
            assert_eq!(to_bytes("user-keys", None, 0), b"two ten text");
            assert_eq!(to_bytes("user-keys", Some("10"), 0), b"ten");
            assert_eq!(to_bytes("user-keys", Some("002"), 0), b"two");
            assert_eq!(to_bytes("user-keys", Some("3"), 0), b"");
            assert_eq!(to_bytes("user-keys", Some("99999999999"), 0), b"");

            options_free(oo);
        }
    }

    #[test]
    fn name_and_key_are_split() {
        assert_eq!(options_parse("status"), Some((b"status".to_vec(), None)));
        assert_eq!(
            options_parse("command-alias[zoom]"),
            Some((b"command-alias".to_vec(), Some(b"zoom".to_vec())))
        );
        assert_eq!(
            options_parse("status-format[007]"),
            Some((b"status-format".to_vec(), Some(b"7".to_vec())))
        );
        // The bytes of a name and of a key are kept, as tmux 3.8 keeps them.
        assert_eq!(
            options_parse(b"@x\x80y[a\xe9]"),
            Some((b"@x\x80y".to_vec(), Some(b"a\xe9".to_vec())))
        );
        assert_eq!(options_parse("a[]"), None);
        assert_eq!(options_parse("a[b"), None);
        assert_eq!(options_parse("a[b]c"), None);
        assert_eq!(options_parse("a[99999999999]"), None);
        assert_eq!(options_parse(""), None);
    }

    #[test]
    fn a_string_value_ends_at_the_first_nul() {
        let value = OptionsValue::string(b"ab\0cd");
        // SAFETY: a string value is a C string.
        let text = unsafe { CStr::from_ptr(value.string_ptr().cast()) };
        assert_eq!(text.to_bytes(), b"ab");
        let value = OptionsValue::string(b"");
        assert_eq!(
            // SAFETY: as above.
            unsafe { CStr::from_ptr(value.string_ptr().cast()) }.to_bytes(),
            b""
        );
    }

    #[test]
    fn a_value_of_another_kind_reads_as_null_or_zero() {
        assert!(OptionsValue::Unset.string_ptr().is_null());
        assert_eq!(OptionsValue::Unset.number(), 0);
        assert!(OptionsValue::Unset.cmdlist().is_none());
        assert!(OptionsValue::Number(7).string_ptr().is_null());
        assert!(OptionsValue::Number(7).cmdlist().is_none());
        assert_eq!(OptionsValue::string(b"7").number(), 0);
        assert_eq!(OptionsValue::Number(-7).number(), -7);
        let list = Rc::new(cmd_list_new());
        let value = OptionsValue::Command(Rc::clone(&list));
        assert!(Rc::ptr_eq(value.cmdlist().unwrap(), &list));
        assert!(value.string_ptr().is_null());
    }

    #[test]
    fn an_array_item_keeps_the_bytes_of_its_value() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(None);
            let o = options_empty(oo, options_search("status-format").unwrap());
            options_array_set_bytes(o, "0", Some(b"a\xffb"), false).unwrap();
            options_array_set_bytes(o, "0", Some(b"\x80c"), true).unwrap();
            assert_eq!((*o).to_bytes(Some(b"0"), 0), b"a\xffb\x80c");
            options_array_set_bytes(o, "01", Some(b"z"), false).unwrap();
            assert_eq!((*o).to_bytes(None, 0), b"a\xffb\x80c z");
            // The same as a string.
            options_array_set(o, "1", Some("y"), true).unwrap();
            assert_eq!((*o).to_bytes(Some(b"1"), 0), b"zy");
            // No value removes the item, and a key that is not a key is an error.
            options_array_set_bytes(o, "0", None, false).unwrap();
            assert_eq!((*o).to_bytes(None, 0), b"zy");
            let err = options_array_set_bytes(o, "", Some(b"v"), false).unwrap_err();
            assert_eq!(err.to_bytes(), b"bad array key: ");

            // The error for a colour of an array has the bytes of the value.
            let colours = options_empty(oo, options_search("pane-colours").unwrap());
            let err = options_array_set_bytes(colours, "0", Some(b"x\x80\xe9"), false).unwrap_err();
            assert_eq!(err.to_bytes(), b"bad colour: x\x80\xe9");

            // A list is cut at the separators, and the empty pieces are left out.
            let o = options_empty(oo, options_search("command-alias").unwrap());
            options_array_assign_bytes(o, b"a=b,,c=d e\xff,").unwrap();
            assert_eq!((*o).to_bytes(Some(b"0"), 0), b"a=b");
            assert_eq!((*o).to_bytes(Some(b"1"), 0), b"c=d e\xff");
            assert_eq!((*o).to_bytes(Some(b"2"), 0), b"");
            options_array_assign(o, "f=g").unwrap();
            assert_eq!((*o).to_bytes(Some(b"2"), 0), b"f=g");
            options_array_assign_bytes(o, b"").unwrap();
            options_array_assign_bytes(o, b"\0x").unwrap();
            assert_eq!((*o).to_bytes(Some(b"3"), 0), b"");

            // A colour array: a colour that is not right.
            let o = options_empty(oo, options_search("pane-colours").unwrap());
            options_array_set_bytes(o, "0", Some(b"red"), false).unwrap();
            let err = options_array_set_bytes(o, "1", Some(b"nonsense"), false).unwrap_err();
            assert_eq!(err.to_bytes(), b"bad colour: nonsense");
            options_free(oo);
        }
    }

    #[test]
    fn a_value_is_set_by_the_type_of_the_option() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(None);
            for name in [
                "mouse",
                "history-limit",
                "prefix",
                "status-fg",
                "status-position",
                "status-left",
                "default-shell",
            ] {
                options_default(oo, options_search(name).unwrap());
            }
            let set = |name: &str, value: Option<&[u8]>, append: bool| {
                options_from_string_set(
                    &mut *oo,
                    options_search(name),
                    name.as_bytes(),
                    value,
                    append,
                    None,
                )
            };
            let err = |text: &str| Err(text.as_bytes().to_vec());

            // A flag: no value toggles it.
            assert_eq!(set("mouse", Some(b"off"), false), Ok(()));
            assert_eq!((*oo).number("mouse"), 0);
            assert_eq!(set("mouse", None, false), Ok(()));
            assert_eq!((*oo).number("mouse"), 1);
            assert_eq!(set("mouse", Some(b"maybe"), false), err("bad value: maybe"));
            // A number.
            assert_eq!(set("history-limit", Some(b"42"), false), Ok(()));
            assert_eq!((*oo).number("history-limit"), 42);
            assert_eq!(
                set("history-limit", Some(b"abc"), false),
                err("value is invalid: abc")
            );
            assert_eq!(
                set("history-limit", Some(b"-1"), false),
                err("value is too small: -1")
            );
            assert_eq!(
                set("history-limit", Some(b"99999999999"), false),
                err("value is too large: 99999999999")
            );
            assert_eq!(set("history-limit", Some(b"7\0x"), false), Ok(()));
            assert_eq!((*oo).number("history-limit"), 7);
            assert_eq!(set("history-limit", None, false), err("empty value"));
            // The text of an error keeps the bytes of the value that are not valid UTF-8.
            let bad = |text: &[u8], value: &[u8]| Err([text, value].concat());
            let value = b"x\xffy\x80";
            assert_eq!(set("mouse", Some(value), false), bad(b"bad value: ", value));
            assert_eq!(
                set("history-limit", Some(value), false),
                bad(b"value is invalid: ", value)
            );
            assert_eq!(set("prefix", Some(value), false), bad(b"bad key: ", value));
            assert_eq!(
                set("status-fg", Some(value), false),
                bad(b"bad colour: ", value)
            );
            assert_eq!(
                set("status-position", Some(value), false),
                bad(b"unknown value: ", value)
            );
            assert_eq!(
                set("default-shell", Some(value), false),
                bad(b"not a suitable shell: ", value)
            );
            // A key and a colour.
            assert_eq!(set("prefix", Some(b"C-a"), false), Ok(()));
            assert_eq!(
                (*oo).number("prefix"),
                (KEYC_CTRL | key_code::from(b'a')) as i64
            );
            assert_eq!(
                set("prefix", Some(b"nonsense"), false),
                err("bad key: nonsense")
            );
            assert_eq!(set("status-fg", Some(b"red"), false), Ok(()));
            assert_eq!((*oo).number("status-fg"), 1);
            assert_eq!(
                set("status-fg", Some(b"nonsense"), false),
                err("bad colour: nonsense")
            );
            // A choice: no value goes to the next one.
            let position = (*oo).number("status-position");
            assert_eq!(set("status-position", None, false), Ok(()));
            assert_eq!((*oo).number("status-position"), 1 - position);
            assert_eq!(
                set("status-position", Some(b"nonsense"), false),
                err("unknown value: nonsense")
            );
            // A string, with an add, and a check that gives the old text back.
            assert_eq!(set("status-left", Some(b"ab"), false), Ok(()));
            assert_eq!(set("status-left", Some(b"cd"), true), Ok(()));
            assert_eq!((*oo).string("status-left"), b"abcd");
            assert_eq!(set("default-shell", Some(b"/bin/sh"), false), Ok(()));
            assert_eq!(
                set("default-shell", Some(b"sh"), false),
                err("not a suitable shell: sh")
            );
            assert_eq!((*oo).string("default-shell"), b"/bin/sh");
            // A user option has no entry, and its name starts with @.
            (*oo).set_string("@u", false, b"a");
            assert_eq!(
                options_from_string_set(&mut *oo, None, b"@u", Some(b"x"), true, None),
                Ok(())
            );
            assert_eq!((*oo).string("@u"), b"ax");
            assert_eq!(
                options_from_string_set(&mut *oo, None, b"u", Some(b"x"), false, None),
                err("bad option name")
            );
            assert_eq!(
                options_from_string_set(&mut *oo, None, b"@u", None, false, None),
                err("empty value")
            );
            options_free(oo);
        }
    }

    #[test]
    fn a_name_matches_an_option_by_its_start() {
        let found = |s: &str| options_match_name(s);
        let name = |name: &str, key: Option<&str>| {
            Ok((
                name.as_bytes().to_vec(),
                key.map(|key| key.as_bytes().to_vec()),
            ))
        };
        // The whole name, the start of one name, and the key of an item.
        assert_eq!(found("status"), name("status", None));
        assert_eq!(found("history-l"), name("history-limit", None));
        assert_eq!(found("status-form[03]"), name("status-format", Some("3")));
        // An exact name wins over the start of another name.
        assert_eq!(found("status-left"), name("status-left", None));
        // A user option is any name with @, and keeps its key.
        assert_eq!(found("@x"), name("@x", None));
        assert_eq!(found("@x[1]"), name("@x", Some("1")));
        assert_eq!(found("hist"), Err(OptionsMatchError::Ambiguous));
        assert_eq!(found("nonsense"), Err(OptionsMatchError::Unknown));
        assert_eq!(found("ambiguous"), Err(OptionsMatchError::Unknown));
        // A name that does not parse.
        assert_eq!(found(""), Err(OptionsMatchError::Invalid));
        assert_eq!(found("status-format[]"), Err(OptionsMatchError::Invalid));
        assert_eq!(found("status-format[0"), Err(OptionsMatchError::Invalid));
    }

    #[test]
    fn the_scope_of_a_name_follows_the_flags_and_the_state() {
        let flags = |global, pane, window, server, target: Option<&str>| OptionsScopeFlags {
            target: target.map(|t| t.as_bytes().to_vec()),
            global,
            pane,
            window,
            server,
        };
        let none = cmd_find_state::EMPTY;
        let text = |r: Result<(i32, OptionsOwner), Vec<u8>>| r.map(|(scope, _)| scope);
        let err = |text: &str| Err(text.as_bytes().to_vec());
        // No session, window or pane: "no current X", or "no such X" with a target.
        let f = flags(false, false, false, false, None);
        assert_eq!(
            text(options_scope_from_name_state(&f, false, "status", &none)),
            err("no current session")
        );
        assert_eq!(
            text(options_scope_from_name_state(
                &f,
                false,
                "monitor-activity",
                &none
            )),
            err("no current window")
        );
        let f = flags(false, true, false, false, Some("x:1.2"));
        assert_eq!(
            text(options_scope_from_name_state(
                &f,
                false,
                "window-style",
                &none
            )),
            err("no such pane: x:1.2")
        );
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            err("no such pane: x:1.2")
        );
        let f = flags(false, false, true, false, Some("x"));
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            err("no such window: x")
        );
        let f = flags(false, false, false, false, Some("x"));
        assert_eq!(
            text(options_scope_from_flags_state(&f, true, &none)),
            err("no such window: x")
        );
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            err("no such session: x")
        );
        assert_eq!(
            text(options_scope_from_name_state(&f, false, "nonsense", &none)),
            err("unknown option: nonsense")
        );
        // The target text is as the bytes are, up to the first NUL.
        let f = flags(false, false, false, false, Some("x\0y"));
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            err("no such session: x")
        );
        // A target that is not UTF-8 is in the text as it is.
        let f = OptionsScopeFlags {
            target: Some(b"x\x80\xe9y".to_vec()),
            ..flags(false, false, false, false, None)
        };
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            Err(b"no such session: x\x80\xe9y".to_vec())
        );
        // The global options need no state; -s needs none either.
        let f = flags(true, false, false, false, None);
        assert_eq!(
            text(options_scope_from_name_state(&f, false, "status", &none)),
            Ok(OPTIONS_TABLE_SESSION)
        );
        assert_eq!(
            text(options_scope_from_name_state(
                &f,
                false,
                "monitor-activity",
                &none
            )),
            Ok(OPTIONS_TABLE_WINDOW)
        );
        assert_eq!(
            text(options_scope_from_flags_state(&f, true, &none)),
            Ok(OPTIONS_TABLE_WINDOW)
        );
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            Ok(OPTIONS_TABLE_SESSION)
        );
        // A server option has the server scope, whatever the flags say.
        let f = flags(false, false, false, true, None);
        assert_eq!(
            text(options_scope_from_flags_state(&f, false, &none)),
            Ok(OPTIONS_TABLE_SERVER)
        );
        assert_eq!(
            text(options_scope_from_name_state(
                &f,
                false,
                "exit-empty",
                &none
            )),
            Ok(OPTIONS_TABLE_SERVER)
        );
    }

    #[test]
    fn an_option_is_unset_by_its_name() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(None);
            let o = options_empty(oo, options_search("status-format").unwrap());
            options_array_set_bytes(o, "0", Some(b"a"), false).unwrap();
            options_array_set_bytes(o, "1", Some(b"b"), false).unwrap();
            let unset = |name: &str, key: Option<&str>| {
                options_remove_or_default_name(&mut *oo, name, key.map(str::as_bytes))
            };
            // A name that is not here is no error.
            assert_eq!(unset("nonsense", None), Ok(()));
            assert_eq!(unset("status-format", Some("7")), Ok(()));
            // One item of an array.
            assert_eq!(unset("status-format", Some("0")), Ok(()));
            assert_eq!((*o).to_bytes(None, 0), b"b");
            // Not the global options: the entry goes.
            assert_eq!(unset("status-format", None), Ok(()));
            assert!(options_get_only(oo, "status-format").is_null());
            options_free(oo);
        }
    }

    #[test]
    fn an_array_option_is_set_in_a_set_from_the_option_of_its_parent() {
        // SAFETY: the sets are made here, nothing else uses them, and they are freed at the end.
        unsafe {
            set_global_s_options(options::new_root());
            let parent = global_s_options();
            let oo = options_create(Some(OptionsOwner::GlobalSession));
            options_default(parent, options_search("status-format").unwrap());
            options_default(parent, options_search("mouse").unwrap());
            let (parent_ref, child) = (&mut *parent, &mut *oo);

            // The child sees the array of the parent, and has not set it.
            assert!(child.is_array("status-format"));
            assert!(!child.is_array("mouse"));
            assert!(!child.is_array("nonsense"));
            assert!(!child.is_set("status-format"));
            assert!(child.table_entry("status-format").is_some());
            assert!(child.table_entry("@user").is_none());

            // One item makes the array in the child, and the parent keeps its items.
            assert_eq!(
                child.set_array("status-format", Some(b"3"), b"a", false),
                Ok(())
            );
            assert!(child.is_set("status-format"));
            assert!(child.has_array_key("status-format", "3"));
            assert!(child.has_array_key("status-format", "003"));
            assert!(!child.has_array_key("status-format", "4"));
            assert!(!child.has_array_key("mouse", "0"));
            assert_eq!(
                child.set_array("status-format", Some(b"3"), b"b", true),
                Ok(())
            );
            let child_entry = options_get_only(oo, "status-format");
            assert_eq!((*child_entry).to_bytes(Some(b"3"), 0), b"ab");
            assert_ne!(
                parent_ref.has_array_key("status-format", "3"),
                child.has_array_key("status-format", "3")
            );

            // No key: the items of a list, and the array is cleared first unless it is added to.
            assert_eq!(
                child.set_array("status-format", None, b"p,q", false),
                Ok(())
            );
            assert_eq!((*child_entry).to_bytes(None, 0), b"p q");
            assert_eq!(child.set_array("status-format", None, b"r", true), Ok(()));
            assert_eq!((*child_entry).to_bytes(None, 0), b"p q r");
            // The value keeps its bytes that are not UTF-8.
            assert_eq!(
                child.set_array("status-format", Some(b"0"), b"\xff\x80", false),
                Ok(())
            );
            assert_eq!((*child_entry).to_bytes(Some(b"0"), 0), b"\xff\x80");
            // The causes: a key that is not a key, and an option that is not an array.
            assert_eq!(
                child.set_array("status-format", Some(b""), b"a", false),
                Err(c"bad array key: ".to_owned())
            );
            assert_eq!(
                child.set_array("mouse", Some(b"0"), b"a", false),
                Err(c"not an array".to_owned())
            );
            assert_eq!(
                child.set_array("nonsense", None, b"a", false),
                Err(c"not an array".to_owned())
            );

            options_free(oo);
            free_global_options();
        }
    }

    #[test]
    fn the_entries_and_the_keys_of_a_set_come_in_order() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(None);
            options_empty(oo, options_search("status-format").unwrap());
            let set = &mut *oo;
            set.set_string("@b", false, b"1");
            set.set_string("@a", false, b"2");
            set.set_array("status-format", Some(b"10"), b"x", false)
                .unwrap();
            set.set_array("status-format", Some(b"2"), b"y", false)
                .unwrap();
            let names: Vec<_> = set.entries().map(options_entry::name).collect();
            assert_eq!(names, [&b"@a"[..], b"@b", b"status-format"]);
            let o = set.find_only("status-format").unwrap();
            assert_eq!(o.array_keys(), [b"2".as_slice(), b"10"]);
            assert!(o.is_array() && o.is_string() && o.table().is_some());
            assert!(!o.has_monitor());
            assert_eq!((o.fire_count(), o.fire_time()), (0, 0));
            let user = set.find_only("@a").unwrap();
            assert!(user.is_string() && user.table().is_none() && user.array_keys().is_empty());
            options_free(oo);
        }
    }

    #[test]
    fn a_key_that_is_not_valid_utf8_is_a_key_of_its_own() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(None);
            let set = &mut *oo;
            options_empty(oo, options_search("user-keys").unwrap());
            // The keys do not meet at U+FFFD, and they sort by their bytes, as strcmp does,
            // after the numbers.
            for (key, value) in [
                (&b"x\xe9y"[..], &b"e"[..]),
                (b"x\x80y", b"a"),
                (b"x~", b"t"),
                (b"7", b"n"),
            ] {
                set.set_array("user-keys", Some(key), value, false).unwrap();
            }
            let o = set.find_only("user-keys").unwrap();
            assert_eq!(o.array_keys(), [&b"7"[..], b"x~", b"x\x80y", b"x\xe9y"]);
            assert_eq!(o.to_bytes(Some(b"x\x80y"), 0), b"a");
            assert_eq!(o.to_bytes(Some(b"x\xe9y"), 0), b"e");
            assert!(set.has_array_key("user-keys", b"x\x80y"));
            assert!(!set.has_array_key("user-keys", "x\u{fffd}y"));
            options_free(oo);
        }
    }

    #[test]
    fn a_name_that_is_not_valid_utf8_is_a_name_of_its_own() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(None);
            let set = &mut *oo;
            // The two names do not meet at U+FFFD, and they sort by their bytes, as strcmp does.
            set.set_string(b"@x\xe9y", false, b"e");
            set.set_string(b"@x\x80y", false, b"a");
            set.set_string(b"@x~", false, b"t");
            set.set_string("@xz", false, b"z");
            let names: Vec<_> = set.entries().map(options_entry::name).collect();
            assert_eq!(names, [&b"@xz"[..], b"@x~", b"@x\x80y", b"@x\xe9y"]);
            assert_eq!(set.string(b"@x\x80y"), b"a");
            assert_eq!(set.string(b"@x\xe9y"), b"e");
            assert!(set.find_with("@x\u{fffd}y", |_| ()).is_none());
            // The name that is found has its bytes.
            assert_eq!(
                options_match_name(b"@x\x80y[3]"),
                Ok((b"@x\x80y".to_vec(), Some(b"3".to_vec())))
            );
            // An option of such a name is unset by its name.
            assert!(options_remove_or_default_name(set, b"@x\x80y", None).is_ok());
            assert!(!set.is_set(b"@x\x80y"));
            assert!(set.is_set(b"@x\xe9y"));
            options_free(oo);
        }
    }
}
