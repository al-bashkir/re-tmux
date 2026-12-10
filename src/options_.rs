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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::collections::BTreeMap;
use std::ops::Bound;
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
    /// The option that has this item (for `options_array_next`).
    owner: *mut options_entry,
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
    owner: *mut options,
    /// The name, which is the key of the entry in the map of its options. It is bytes: the name
    /// of a user option can have bytes that are not valid UTF-8.
    name: Box<[u8]>,
    tableentry: *const options_table_entry,
    value: OptionsValue,
    /// The items of an array option, which has no other value.
    array: options_array,
    cached: i32,
    style: style,
    monitor_data: Option<HooksMonitorId>,
    fire_count: u32,
    fire_time: time_t,
}

/// A set of options. Its entries are in a map by name; the names sort by their bytes, as
/// `strcmp` does.
pub struct options {
    tree: BTreeMap<Box<[u8]>, Box<options_entry>>,
    /// The options that have the entries that this set has not. They have to stay valid as long
    /// as this set (see `options_create`).
    parent: *mut options,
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
                OptionsValue::Command(cmdlist) => cmd_list_print(cmdlist, 0),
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
unsafe fn OPTIONS_IS_STRING(o: *const options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { (*o).is_string() }
}

#[expect(non_snake_case)]
#[inline]
unsafe fn OPTIONS_IS_COMMAND(o: *const options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { (*o).is_command() }
}

#[expect(non_snake_case)]
#[inline]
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

unsafe fn options_parent_table_entry(oo: *mut options, s: &[u8]) -> *const options_table_entry {
    // SAFETY: the caller gives a valid set, and its parent is null or valid (see `options_create`).
    // The entry that `options_get` finds in the parent is valid.
    unsafe {
        if (*oo).parent.is_null() {
            fatalx_!("no parent options for {}", _b(s));
        }

        let o = options_get(&mut *(*oo).parent, s);
        if o.is_null() {
            fatalx_!("{} not in parent options", _b(s));
        }

        (*o).tableentry
    }
}

/// Make a set of options.
///
/// # Safety
/// `parent` is null or points to options that stay valid as long as the new set.
pub unsafe fn options_create(parent: *mut options) -> *mut options {
    Box::into_raw(Box::new(options {
        tree: BTreeMap::new(),
        parent,
    }))
}

pub unsafe fn options_free(oo: *mut options) {
    // SAFETY: the caller gives a set that `options_create` made and that nothing else uses after
    // this call. `options_first` and `options_remove` get its own valid entries.
    unsafe {
        // The entries go in the order of their names.
        loop {
            let o = options_first(oo);
            if o.is_null() {
                break;
            }
            options_remove(o);
        }
        // SAFETY: the set was made by `options_create` with `Box::new`.
        drop(Box::from_raw(oo));
    }
}

/// The set of options that a session, a window or a pane owns. The drop frees the set with
/// `options_free`; an owner that has to free it at a given place takes it out of its
/// `Option<OwnedOptions>` there (the free of a set can remove hook monitors and drop references
/// of a session, so the place is behaviour).
///
/// The pointer is private to this module, and the only way to make a value is `from_raw`. It is
/// `unsafe` and says that the set is made by `options_create` and owned by nobody else. So the
/// set is valid for the whole life of the value, and `get` and `get_mut` are sound without a
/// check. Old code that keeps a `*mut options` from `as_ptr` follows the rules
/// of its own `unsafe` code: it does not use that pointer while a reference from `get` or
/// `get_mut` is alive. All zero bytes are `None` of this type (`repr(transparent)` over a
/// `NonNull`).
#[repr(transparent)]
pub struct OwnedOptions {
    ptr: NonNull<options>,
}

impl OwnedOptions {
    /// Own a set of options that `options_create` made. Gives `None` for null.
    ///
    /// # Safety
    /// `oo` is null or made by `options_create`, and nothing else frees it or owns it.
    pub unsafe fn from_raw(oo: *mut options) -> Option<Self> {
        NonNull::new(oo).map(|ptr| Self { ptr })
    }

    /// The set of options, for old code that reads it through a raw pointer. The pointer is valid
    /// as long as this value (adapter for the callers that have no reference).
    pub fn as_ptr(&self) -> *mut options {
        self.ptr.as_ptr()
    }

    /// The set of options.
    pub fn get(&self) -> &options {
        // SAFETY: the set is valid and owned by this value (see the type).
        unsafe { self.ptr.as_ref() }
    }

    /// The set of options, to change.
    pub fn get_mut(&mut self) -> &mut options {
        // SAFETY: the set is valid and owned by this value, and `&mut self` is the only way to a
        // reference (see the type).
        unsafe { self.ptr.as_mut() }
    }
}

impl Drop for OwnedOptions {
    fn drop(&mut self) {
        // SAFETY: the set is valid and owned by this value, and nothing uses it after the drop.
        unsafe { options_free(self.ptr.as_ptr()) };
    }
}

pub unsafe fn options_get_parent(oo: *mut options) -> *mut options {
    // SAFETY: the caller gives a valid set.
    unsafe { (*oo).parent }
}

/// Set the parent of a set of options.
///
/// # Safety
/// `parent` is null or points to options that stay valid as long as `oo`.
pub unsafe fn options_set_parent(oo: &mut options, parent: *mut options) {
    oo.parent = parent;
}

/// The first entry, in the order of the names, or null.
pub unsafe fn options_first(oo: *mut options) -> *mut options_entry {
    // SAFETY: the caller gives a valid set.
    unsafe {
        match (*oo).tree.values_mut().next() {
            Some(o) => &raw mut **o,
            None => null_mut(),
        }
    }
}

/// The entry after this one, in the order of the names, or null. The entry has to be in its
/// options.
pub unsafe fn options_next(o: *mut options_entry) -> *mut options_entry {
    // SAFETY: the caller gives a valid entry that is in its set, so its owner is valid.
    unsafe {
        let name: &[u8] = &(*o).name;
        let range = (Bound::Excluded(name), Bound::Unbounded);
        match (*(*o).owner).tree.range_mut::<[u8], _>(range).next() {
            Some((_, o)) => &raw mut **o,
            None => null_mut(),
        }
    }
}

/// The entry of this name in these options only, or of the name that the table of other names has
/// for it, or null. The name is bytes (a `&str` or a `String` is bytes too).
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

    /// The entry of this name in these options or in the options of their parents.
    pub fn find(&self, name: impl ByteName) -> Option<&options_entry> {
        let name = name.byte_name();
        let mut oo = self;
        loop {
            if let Some(o) = oo.find_only(name) {
                return Some(o);
            }
            // SAFETY: a parent is null or valid as long as its children (see `options_create` and
            // `options_set_parent`).
            oo = unsafe { oo.parent.as_ref() }?;
        }
    }

    /// The entry of this name, which has to be there and to be of the kind that `is` tests. It
    /// stops the process if it is not, as C does.
    fn expect(
        &self,
        name: impl ByteName,
        is: fn(&options_entry) -> bool,
        kind: &str,
    ) -> &options_entry {
        let name = name.byte_name();
        let Some(o) = self.find(name) else {
            fatalx_!("missing option {}", _b(name));
        };
        if !is(o) {
            fatalx_!("option {} is not a {kind}", _b(name));
        }
        o
    }

    /// The value of a number option here or in a parent. It stops the process for a name that is
    /// not an option or not a number.
    pub fn number(&self, name: impl ByteName) -> i64 {
        self.expect(name, options_entry::is_number, "number")
            .value
            .number()
    }

    /// The bytes of a string option here or in a parent, up to the first NUL. It stops the
    /// process for a name that is not an option or not a string.
    pub fn string(&self, name: impl ByteName) -> &[u8] {
        match &self.expect(name, options_entry::is_string, "string").value {
            OptionsValue::String(string) => string.to_bytes(),
            _ => b"",
        }
    }

    /// The C string of a string option, or null (adapter for readers that use the pointer). It
    /// stays valid until the option is set. It stops the process, as `string`.
    fn string_ptr(&self, name: &str) -> *const u8 {
        self.expect(name, options_entry::is_string, "string")
            .value
            .string_ptr()
    }

    /// The command list of a command option here or in a parent, or None. The option keeps its
    /// reference. It stops the process for a name that is not an option or not a command.
    pub fn command(&self, name: impl ByteName) -> Option<&Rc<cmd_list>> {
        self.expect(name, options_entry::is_command, "command")
            .value
            .cmdlist()
    }

    /// If an option of this name is set here, not in a parent.
    pub fn is_set(&self, name: impl ByteName) -> bool {
        self.find_only(name).is_some()
    }

    /// If the option of this name, here or in a parent, is an array option.
    pub fn is_array(&self, name: impl ByteName) -> bool {
        self.find(name).is_some_and(options_entry::is_array)
    }

    /// The table entry of the option of this name, here or in a parent. None for a user option
    /// and for a name that is not an option.
    pub fn table_entry(&self, name: impl ByteName) -> Option<&'static options_table_entry> {
        self.find(name).and_then(options_entry::table)
    }

    /// If the array option of this name, set here, has an item with this key (a key may be a
    /// number with leading zeros).
    pub fn has_array_key(&self, name: impl ByteName, key: impl AsRef<[u8]>) -> bool {
        let found = self.find_only(name).filter(|o| o.is_array());
        found.is_some_and(|o| {
            options_array_correct_key(key)
                .and_then(|key| ArrayKey::parse(&key))
                .is_some_and(|key| o.array.contains_key(&key))
        })
    }
}

pub fn options_get(oo: &mut options, name: impl ByteName) -> *mut options_entry {
    #[expect(clippy::shadow_same)]
    let mut oo: *mut options = oo;
    let name = name.byte_name();

    // SAFETY: `oo` is a reference, and a parent is null or valid as long as its children (see
    // `options_create` and `options_set_parent`).
    unsafe {
        let mut o = options_get_only(oo, name);
        while o.is_null() {
            oo = (*oo).parent;
            if oo.is_null() {
                break;
            }
            o = options_get_only(oo, name);
        }
        o
    }
}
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

pub unsafe fn options_default(
    oo: *mut options,
    oe: *const options_table_entry,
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
                if let Ok(cmdlist) = cmd_parse_bytes(default.as_bytes(), None) {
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

unsafe fn options_add(oo: *mut options, name: &[u8]) -> *mut options_entry {
    // SAFETY: the caller gives a valid set. The new entry is in a box that the set owns, so its
    // pointer stays valid until `options_remove`.
    unsafe {
        let mut o = options_get_only(oo, name);
        if !o.is_null() {
            options_remove(o);
        }

        let mut entry = Box::new(options_entry {
            owner: oo,
            name: name.into(),
            tableentry: null(),
            value: OptionsValue::Unset,
            array: BTreeMap::new(),
            cached: 0,
            style: zeroed(),
            monitor_data: None,
            fire_count: 0,
            fire_time: 0,
        });
        o = &raw mut *entry;

        (*oo).tree.insert(name.into(), entry);
        o
    }
}

unsafe fn options_remove(o: *mut options_entry) {
    // SAFETY: the caller gives a valid entry, and its owner is valid. The entry is not used after
    // its box is dropped at the end.
    unsafe {
        let oo = (*o).owner;

        if options_is_array(o) {
            options_array_clear(o);
        } else {
            // The value goes here, as C frees it here.
            drop(std::mem::take(&mut (*o).value));
        }
        if let Some(hm) = (*o).monitor_data {
            hooks_monitor_free(hm);
        }
        // The entry goes with its box, which is its only owner.
        let name = (*o).name.clone();
        drop((*oo).tree.remove(&*name));
    }
}

/// The name of an option as bytes. The entry has to live as long as the name is used.
pub unsafe fn options_name_bytes<'a>(o: *mut options_entry) -> &'a [u8] {
    // SAFETY: the caller gives a valid entry that lives as long as the name is used.
    unsafe { &(*o).name }
}

pub unsafe fn options_get_monitor_data(o: *mut options_entry) -> MonitorData {
    // SAFETY: the caller gives a valid entry.
    unsafe { MonitorData((*o).monitor_data) }
}

pub unsafe fn options_set_monitor_data(o: *mut options_entry, data: MonitorData) {
    // SAFETY: the caller gives a valid entry.
    unsafe {
        (*o).monitor_data = data.0;
    }
}

/// Count a hook as fired now.
pub unsafe fn options_hook_fired(o: *mut options_entry) {
    // SAFETY: the caller gives a valid entry.
    unsafe {
        (*o).fire_count = (*o).fire_count.wrapping_add(1);
        (*o).fire_time = current_time();
    }
}

pub unsafe fn options_table_entry(o: *mut options_entry) -> *const options_table_entry {
    // SAFETY: the caller gives a valid entry.
    unsafe { (*o).tableentry }
}

/// Find an item by its key.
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
unsafe fn options_array_new(o: *mut options_entry, key: &[u8]) -> *mut options_array_item {
    // SAFETY: the caller gives a valid entry. The new item is in a box that the entry owns, so its
    // pointer stays valid until `options_array_free`.
    unsafe {
        // A key that is not a key is not stored by any caller; the text key is a safe answer.
        let map_key = ArrayKey::parse(key).unwrap_or_else(|| ArrayKey::Text(key.to_vec()));
        let mut item = Box::new(options_array_item {
            key: key.to_vec(),
            value: OptionsValue::Unset,
            owner: o,
        });
        let a = &raw mut *item;
        (*o).array.insert(map_key, item);
        a
    }
}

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

/// The value of the item with a numeric key, or null.
pub unsafe fn options_array_get_index(o: *mut options_entry, idx: u32) -> *mut OptionsValue {
    // SAFETY: the caller gives a valid entry, and the item that is found is valid.
    unsafe {
        if !options_is_array(o) {
            return null_mut();
        }
        let a = options_array_find(o, &ArrayKey::Number(idx));
        if a.is_null() {
            return null_mut();
        }
        &raw mut (*a).value
    }
}

/// Set the item of an array option from the bytes of a value (no value removes the item). A string
/// keeps the bytes as they are, also with `append`, and so does a command that is parsed from the
/// value. A colour is read from the value with the bytes that are not valid UTF-8 replaced (no
/// colour has such a byte).
///
/// # Safety
/// `o` points to a valid entry.
pub unsafe fn options_array_set_bytes(
    o: *mut options_entry,
    key: impl AsRef<[u8]>,
    value: Option<&[u8]>,
    append: bool,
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
            let cmdlist = match cmd_parse_bytes(value, None) {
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
pub unsafe fn options_array_assign_bytes(o: *mut options_entry, s: &[u8]) -> Result<(), CString> {
    // SAFETY: the caller gives a valid entry that has a table entry (see `# Safety`).
    unsafe {
        let separator = (*(*o).tableentry).separator.unwrap_or(" ,");
        let s = until_nul(s);
        if separator.is_empty() {
            if s.is_empty() {
                return Ok(());
            }
            let i = options_array_free_index(o);
            return options_array_set_bytes(o, i.to_string(), Some(s), false);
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
pub unsafe fn options_array_assign(o: *mut options_entry, s: &str) -> Result<(), CString> {
    // SAFETY: as the caller says.
    unsafe { options_array_assign_bytes(o, s.as_bytes()) }
}

pub unsafe fn options_array_first(o: *mut options_entry) -> *mut options_array_item {
    // SAFETY: the caller gives a valid entry.
    unsafe {
        if !OPTIONS_IS_ARRAY(o) {
            return null_mut();
        }
        match (*o).array.values_mut().next() {
            Some(item) => &raw mut **item,
            None => null_mut(),
        }
    }
}

/// The item after this one, in the order of the keys, or null. The item has to be in its option.
pub unsafe fn options_array_next(a: *mut options_array_item) -> *mut options_array_item {
    // SAFETY: the caller gives a valid item that is in its option, so its owner is valid.
    unsafe {
        let Some(key) = ArrayKey::parse(&(*a).key) else {
            return null_mut();
        };
        let range = (Bound::Excluded(key), Bound::Unbounded);
        match (*(*a).owner).array.range_mut(range).next() {
            Some((_, item)) => &raw mut **item,
            None => null_mut(),
        }
    }
}

pub unsafe fn options_array_item_key<'a>(a: *mut options_array_item) -> &'a [u8] {
    // SAFETY: the caller gives a valid item that lives as long as the key is used.
    unsafe { &(*a).key }
}

pub unsafe fn options_array_item_value(a: *mut options_array_item) -> *mut OptionsValue {
    // SAFETY: the caller gives a valid item.
    unsafe { &raw mut (*a).value }
}

pub unsafe fn options_is_array(o: *mut options_entry) -> bool {
    // SAFETY: the caller gives a valid entry.
    unsafe { OPTIONS_IS_ARRAY(o) }
}

/// The text of an option as a new C string (adapter for old callers; see
/// `options_entry::to_bytes`).
///
/// # Safety
/// `o` points to a valid entry.
pub unsafe fn options_to_string(
    o: *mut options_entry,
    key: Option<&[u8]>,
    numeric: i32,
) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe { xstrdup_bytes(&(*o).to_bytes(key, numeric)).as_ptr() }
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

/// Get the option of a name with a key, in these options only if `only` is set, else also in the
/// parents. Give the entry and the key, which is None if the name has none. None if the name is
/// not valid or there is no option.
pub fn options_find_with_key(
    oo: &mut options,
    s: impl ByteName,
    only: bool,
) -> Option<(NonNull<options_entry>, Option<Vec<u8>>)> {
    let (name, key) = options_parse(s)?;
    let o = if only {
        let raw: *mut options = oo;
        // SAFETY: `raw` comes from a reference, so it is valid.
        unsafe { options_get_only(raw, &name) }
    } else {
        options_get(oo, &name)
    };
    NonNull::new(o).map(|o| (o, key))
}

/// Get the option of a name with a key (adapter for the formats and the modes; see
/// `options_find_with_key`). The key is None if the name has none, or if there is no option.
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_parse_get(
    oo: *mut options,
    s: impl ByteName,
    array_key: &mut Option<Vec<u8>>,
    only: i32,
) -> *mut options_entry {
    // SAFETY: the caller gives valid options.
    let found = options_find_with_key(unsafe { &mut *oo }, s, only != 0);
    let (o, key) = match found {
        Some((o, key)) => (o.as_ptr(), key),
        None => (null_mut(), None),
    };
    *array_key = key;
    o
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

/// The string option `name` (adapter for old callers; see `options::string`).
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_get_string(oo: *mut options, name: &str) -> *const u8 {
    // SAFETY: as the caller says.
    unsafe { (*oo).string_ptr(name) }
}

/// The string option `name` (adapter for old callers; see `options::string`).
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_get_string_(oo: *const options, name: &str) -> *const u8 {
    // SAFETY: as the caller says.
    unsafe { (*oo).string_ptr(name) }
}

/// The value of the user option `name` (it starts with @) in `oo` or a parent, None if it is not
/// set.
pub fn options_get_user<'a>(oo: &'a options, name: &str) -> Option<&'a [u8]> {
    match &oo.find(name)?.value {
        OptionsValue::String(string) => Some(string.to_bytes()),
        _ => None,
    }
}

/// The command option `name` (adapter for old callers; see `options::command`).
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_get_command(oo: *mut options, name: &str) -> *const cmd_list {
    // SAFETY: as the caller says.
    unsafe { (*oo).command(name) }.map_or(null(), Rc::as_ptr)
}

/// The number option `name` (adapter for old callers; see `options::number`).
///
/// # Safety
/// `oo` points to valid options.
unsafe fn options_get_number(oo: *mut options, name: &str) -> i64 {
    // SAFETY: as the caller says.
    unsafe { (*oo).number(name) }
}

/// The number option `name` (adapter for old callers; see `options::number`).
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_get_number_(oo: *const options, name: &str) -> i64 {
    // SAFETY: as the caller says.
    unsafe { (*oo).number(name) }
}

/// The global options, for the readers below.
fn options_global() -> *const options {
    // SAFETY: GLOBAL_OPTIONS is set once at the start of the process and read in the server
    // thread only.
    let oo = unsafe { GLOBAL_OPTIONS };
    if oo.is_null() {
        fatalx_!("the global options are not set up");
    }
    oo
}

/// The value of a number option of the global options. It stops the process, as
/// `options_get_number_`, for a name that is not an option or not a number.
pub fn options_global_number(name: &str) -> i64 {
    // SAFETY: `options_global` gives a valid options tree, which lives as long as the process.
    unsafe { (*options_global()).number(name) }
}

/// The value of a number option of the global session options. It stops the process, as
/// `options_get_number_`, for a name that is not an option or not a number.
pub fn options_global_s_number(name: &str) -> i64 {
    // SAFETY: GLOBAL_S_OPTIONS is set once at the start of the process and read in the server
    // thread only.
    let oo = unsafe { GLOBAL_S_OPTIONS };
    if oo.is_null() {
        fatalx_!("the global session options are not set up");
    }
    // SAFETY: `oo` is the valid options tree, which lives as long as the process.
    unsafe { (*oo).number(name) }
}

/// The value of a number option of the global window options. It stops the process, as
/// `options_get_number_`, for a name that is not an option or not a number.
pub fn options_global_w_number(name: &str) -> i64 {
    // SAFETY: GLOBAL_W_OPTIONS is set once at the start of the process and read in the server
    // thread only.
    let oo = unsafe { GLOBAL_W_OPTIONS };
    if oo.is_null() {
        fatalx_!("the global window options are not set up");
    }
    // SAFETY: `oo` is the valid options tree, which lives as long as the process.
    unsafe { (*oo).number(name) }
}

/// The bytes of a string option of the global options (up to the first NUL). It stops the process,
/// as `options_get_string_`, for a name that is not an option or not a string.
pub fn options_global_string(name: &str) -> Vec<u8> {
    // SAFETY: as above; the bytes are copied before any other code can change the option.
    unsafe { (*options_global()).string(name).to_vec() }
}

/// The bytes of a string option of the global session options (up to the first NUL). It stops the
/// process, as `options_get_string_`, for a name that is not an option or not a string.
pub fn options_global_s_string(name: &str) -> Vec<u8> {
    // SAFETY: GLOBAL_S_OPTIONS is set once at the start of the process and read in the server
    // thread only.
    let oo = unsafe { GLOBAL_S_OPTIONS };
    if oo.is_null() {
        fatalx_!("the global session options are not set up");
    }
    // SAFETY: `oo` is the valid options tree, which lives as long as the process. The bytes are
    // copied before any other code can change the option.
    unsafe { (*oo).string(name).to_vec() }
}

/// A new set of options for a session: its parent is the global session options (adapter for the
/// commands that make a session).
pub fn options_create_session() -> OwnedOptions {
    // SAFETY: GLOBAL_S_OPTIONS is set once at the start of the process and read in the server
    // thread only, and it stays valid as long as the process.
    let oo = unsafe { options_create(GLOBAL_S_OPTIONS) };
    // SAFETY: `options_create` made the set, and nothing else owns it.
    match unsafe { OwnedOptions::from_raw(oo) } {
        Some(oo) => oo,
        None => fatalx_!("options_create gave no options"),
    }
}

/// The values of an array option of the global options, in order, each up to its first NUL. It
/// stops the process, as `options_global_string`, for a name that is not an option.
pub fn options_global_array(name: &str) -> Vec<Vec<u8>> {
    // SAFETY: as above; an item of a string array option holds a valid C string, and it is copied
    // before any other code can change the option.
    unsafe {
        // Stops the process when the global options are not set up.
        options_global();
        let o = options_get(&mut *GLOBAL_OPTIONS, name);
        if o.is_null() {
            fatalx_!("no option {name}");
        }
        let mut values = Vec::new();
        let mut a = options_array_first(o);
        while !a.is_null() {
            let s = (*options_array_item_value(a)).string_ptr();
            values.push(CStr::from_ptr(s.cast()).to_bytes().to_vec());
            a = options_array_next(a);
        }
        values
    }
}

/// panics if internally stored value is out of range of returned type
#[track_caller]
pub fn options_get_number___<T: TryFrom<i64>>(oo: &options, name: &str) -> T {
    let Some(o) = oo.find(name) else {
        panic!("missing option {name}");
    };
    if !o.is_number() {
        panic!("option {name} is not a number");
    }

    match T::try_from(o.value.number()) {
        Ok(value) => value,
        Err(_) => panic!("options_get_number out of range"),
    }
}

/// The entry of this name in these options only. If there is none, make it with the default of the
/// entry of the parent (it stops the process if the parent has none). Null if it cannot be made.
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
            (*o).cached = 0;
            NonNull::new(o)
        }
    }

    /// Set a number option. Give the entry, or None if it cannot be made. It panics, as C stops,
    /// for a user option and for a name that is not a number option.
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
    pub fn set_array(
        &mut self,
        name: impl ByteName,
        key: Option<&[u8]>,
        value: &[u8],
        append: bool,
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
                Some(key) => options_array_set_bytes(o, key, Some(value), append),
                None => {
                    if !append {
                        options_array_clear(o);
                    }
                    options_array_assign_bytes(o, value)
                }
            }
        }
    }
}

/// If these options are the global server, session or window options.
pub fn options_is_global(oo: *const options) -> bool {
    // SAFETY: the global options are set once at the start of the process and read in the server
    // thread only; the pointers are only compared.
    unsafe {
        std::ptr::eq(oo, GLOBAL_OPTIONS)
            || std::ptr::eq(oo, GLOBAL_S_OPTIONS)
            || std::ptr::eq(oo, GLOBAL_W_OPTIONS)
    }
}

/// The options of a pane, or None if the pane or its options are gone.
pub fn options_of_pane_id(wp: PaneId) -> Option<NonNull<options>> {
    with_state(|st| st.panes.with_any(wp, window_pane::options_ptr)).and_then(NonNull::new)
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

/// The set of options of an owner, or none if its object is gone or has no set (adapter for the
/// code that needs a pointer). It dereferences nothing.
pub fn options_owner_ptr(owner: OptionsOwner) -> Option<*mut options> {
    let oo = match owner {
        OptionsOwner::Server => options_global_server(),
        OptionsOwner::GlobalSession => options_global_session(),
        OptionsOwner::GlobalWindow => options_global_window(),
        OptionsOwner::Session(s) => with_state(|st| st.sessions.with_any(s, session::options_ptr))?,
        OptionsOwner::Window(w) => with_state(|st| st.windows.with_any(w, window::options_ptr))?,
        OptionsOwner::Pane(wp) => with_state(|st| st.panes.with_any(wp, window_pane::options_ptr))?,
    };
    (!oo.is_null()).then_some(oo)
}

/// Run a function on the sets of options of some owners, in the order of the list. The function
/// gets no call if one of the owners is gone. No scope of the table is open while it runs, and the
/// function changes no object of the table: it reads the sets, and calls no code that sets an
/// option or ends an object.
pub fn options_read<R>(owners: &[OptionsOwner], f: impl FnOnce(&[&options]) -> R) -> Option<R> {
    let mut sets: Vec<&options> = Vec::with_capacity(owners.len());
    for &owner in owners {
        let oo = options_owner_ptr(owner)?;
        // SAFETY: the set is owned by an object of the table (or it is a global set), so it is
        // valid, and it stays valid while `f` runs because `f` ends no object (see above). Nothing
        // changes the set while `f` runs: the changes go through `options_write`.
        sets.push(unsafe { &*oo });
    }
    Some(f(&sets))
}

impl options {
    /// The set that has the entry which `options_get` finds for a name: this set, or the first of its
    /// parents that has the name.
    pub fn holder(&self, name: impl ByteName) -> Option<&options> {
        let name = name.byte_name();
        let mut oo = self;
        loop {
            if oo.find_only(name).is_some() {
                return Some(oo);
            }
            oo = oo.parent()?;
        }
    }

    /// The set that has the entry which `options_get` finds for a name (see `holder`), to change it.
    pub fn holder_mut(&mut self, name: impl ByteName) -> Option<&mut options> {
        let name = name.byte_name();
        let mut oo: *mut options = self;
        while !oo.is_null() {
            // SAFETY: `oo` is valid: it is the reference at the start, or a parent, which is valid as
            // long as its children (see `options_create` and `options_set_parent`). The set that is
            // returned is the only reference that this function gives out.
            unsafe {
                if (*oo).find_only(name).is_some() {
                    return Some(&mut *oo);
                }
                oo = (*oo).parent;
            }
        }
        None
    }
}

/// Run a function on the set of options of an owner, to change it. The function gets no call if
/// the owner is gone. No scope of the table is open while it runs, and the function ends no object
/// and calls no code that does: it calls the methods of `options` that set and remove options. No
/// reference of the set is open while it runs (the references of `options_read` end before).
pub fn options_write<R>(owner: OptionsOwner, f: impl FnOnce(&mut options) -> R) -> Option<R> {
    let oo = options_owner_ptr(owner)?;
    // SAFETY: the set is owned by an object of the table (or it is a global set), so it is valid,
    // and nothing else holds a reference of it while `f` runs (see above).
    Some(f(unsafe { &mut *oo }))
}

/// Tell the server that the option `name` changed: the code that depends on an option runs again
/// (see `options_push_changes`).
pub fn options_changed(name: impl ByteName) {
    // SAFETY: the function takes no pointer. It reads the tables and the global options, which
    // exist from the start of the server.
    unsafe { options_push_changes(name) }
}

impl options {
    /// The options that this set uses for the entries that it has not (see `options_create`).
    pub fn parent(&self) -> Option<&options> {
        // SAFETY: a parent is null or valid as long as its children (see `options_create` and
        // `options_set_parent`).
        unsafe { self.parent.as_ref() }
    }
}

impl options_entry {
    /// How often a hook has fired and when it fired last: the numbers of its subscription if it
    /// has one, else those of the option.
    pub fn fired(&self) -> (u32, time_t) {
        if self.has_monitor() {
            let o = std::ptr::from_ref(self).cast_mut();
            // SAFETY: the entry is valid for the call, and the functions only read it.
            unsafe {
                (
                    hooks_monitor_get_fire_count(o),
                    hooks_monitor_get_fire_time(o),
                )
            }
        } else {
            (self.fire_count, self.fire_time)
        }
    }

    /// The text of the subscription of a hook that watches a monitor, or none for any other
    /// option.
    pub fn monitor_text(&self) -> Option<Vec<u8>> {
        // SAFETY: the entry is valid for the call, and the function only reads it.
        unsafe { hooks_monitor_to_bytes(std::ptr::from_ref(self).cast_mut()) }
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

        // SAFETY: the set is new and nothing else owns it.
        let Some(set) = (unsafe { OwnedOptions::from_raw(options_create(null_mut())) }) else {
            return true;
        };
        // SAFETY: the set is valid, and the table entry lives as long as the process.
        let entry = unsafe { options_default(set.as_ptr(), oe) };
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

macro_rules! options_set_string {
   ($oo:expr, $name:expr, $append:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::options_::options_set_string_($oo, $name, $append, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use options_set_string;

/// Set a string option from formatted text (adapter for old callers; see `options::set_string`).
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_set_string_(
    oo: *mut options,
    name: &str,
    append: bool,
    args: std::fmt::Arguments,
) -> *mut options_entry {
    // SAFETY: as the caller says.
    unsafe {
        let o = (*oo).set_string(name, append, args.to_string().as_bytes());
        o.map_or(null_mut(), NonNull::as_ptr)
    }
}

/// Set a number option (adapter for old callers; see `options::set_number`).
///
/// # Safety
/// `oo` points to valid options.
pub unsafe fn options_set_number(oo: *mut options, name: &str, value: i64) -> *mut options_entry {
    // SAFETY: as the caller says.
    unsafe {
        let o = (*oo).set_number(name, value);
        o.map_or(null_mut(), NonNull::as_ptr)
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

/// The options of the global server options.
fn options_global_server() -> *mut options {
    // SAFETY: the global options are set once at the start of the process and read in the server
    // thread only.
    unsafe { GLOBAL_OPTIONS }
}

/// The options of the global session options.
fn options_global_session() -> *mut options {
    // SAFETY: as for `options_global_server`.
    unsafe { GLOBAL_S_OPTIONS }
}

/// The options of the global window options.
fn options_global_window() -> *mut options {
    // SAFETY: as for `options_global_server`.
    unsafe { GLOBAL_W_OPTIONS }
}

/// The options of the session of a find state, or none if it has none.
fn options_of_state_session(fs: &cmd_find_state) -> Option<*mut options> {
    let s = fs.s?;
    with_state(|st| st.sessions.with_any(s, session::options_ptr))
}

/// The options of the window of the winlink of a find state, or none if it has none.
fn options_of_state_window(fs: &cmd_find_state) -> Option<*mut options> {
    let w = winlink_window(fs.wl?)?;
    with_state(|st| st.windows.with_any(w, window::options_ptr))
}

/// The options of the pane of a find state, or none if it has none.
fn options_of_state_pane(fs: &cmd_find_state) -> Option<*mut options> {
    let wp = fs.wp?;
    with_state(|st| st.panes.with_any(wp, window_pane::options_ptr))
}

/// The scope and the options of a window option, or the error text.
fn options_scope_of_window(
    flags: &OptionsScopeFlags,
    fs: &cmd_find_state,
) -> Result<(i32, *mut options), Vec<u8>> {
    if flags.global {
        return Ok((OPTIONS_TABLE_WINDOW, options_global_window()));
    }
    match options_of_state_window(fs) {
        Some(oo) => Ok((OPTIONS_TABLE_WINDOW, oo)),
        None => Err(options_scope_missing("window", flags.target.as_deref())),
    }
}

/// The scope and the options for an option of a name: where a command sets or shows it. A user
/// option goes by the flags (see `options_scope_from_flags_state`). The error is the text of
/// the cause.
pub fn options_scope_from_name_state(
    flags: &OptionsScopeFlags,
    window: bool,
    name: impl ByteName,
    fs: &cmd_find_state,
) -> Result<(i32, *mut options), Vec<u8>> {
    let name = name.byte_name();
    if is_user_option_name(name) {
        return options_scope_from_flags_state(flags, window, fs);
    }

    let Some(oe) = OPTIONS_TABLE.iter().find(|oe| oe.name.as_bytes() == name) else {
        return Err([b"unknown option: ", name].concat());
    };

    const OPTIONS_TABLE_WINDOW_AND_PANE: i32 = OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE;
    match oe.scope {
        OPTIONS_TABLE_SERVER => Ok((OPTIONS_TABLE_SERVER, options_global_server())),
        OPTIONS_TABLE_SESSION => {
            if flags.global {
                return Ok((OPTIONS_TABLE_SESSION, options_global_session()));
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

/// The scope and the options for the flags of a command: -s, -p, -w (or `window`, for the
/// commands of window options) and -g, and else the session. The error is the text of the cause.
pub fn options_scope_from_flags_state(
    flags: &OptionsScopeFlags,
    window: bool,
    fs: &cmd_find_state,
) -> Result<(i32, *mut options), Vec<u8>> {
    if flags.server {
        return Ok((OPTIONS_TABLE_SERVER, options_global_server()));
    }

    if flags.pane {
        match options_of_state_pane(fs) {
            Some(oo) => Ok((OPTIONS_TABLE_PANE, oo)),
            None => Err(options_scope_missing("pane", flags.target.as_deref())),
        }
    } else if window || flags.window {
        options_scope_of_window(flags, fs)
    } else if flags.global {
        Ok((OPTIONS_TABLE_SESSION, options_global_session()))
    } else {
        match options_of_state_session(fs) {
            Some(oo) => Ok((OPTIONS_TABLE_SESSION, oo)),
            None => Err(options_scope_missing("session", flags.target.as_deref())),
        }
    }
}

pub unsafe fn options_string_to_style(
    oo: *mut options,
    name: &str,
    ft: *mut format_tree,
) -> *mut style {
    let __func__ = c!("options_string_to_style");
    // SAFETY: the caller gives valid options and, if it is not null, a valid format tree. The
    // entry is valid and nothing frees it in this function. `s` is the C string of its value, and
    // `__func__` is a C string. `format_expand` gives a new C string that `free_` frees.
    unsafe {
        let o = options_get(&mut *oo, name);
        if o.is_null() || !OPTIONS_IS_STRING(o) {
            return null_mut();
        }

        if (*o).cached != 0 {
            return &mut (*o).style;
        }
        let s = (*o).value.string_ptr();
        let oe = (*o).tableentry;
        let is_colour = !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_COLOUR != 0;
        log_debug!("{}: {} is '{}'", _s(__func__), name, _s(s));

        style_set(&mut (*o).style, &GRID_DEFAULT_CELL);
        (*o).cached = !cstr_to_str(s).contains("#{") as i32;

        let parse = |text: *const u8| {
            let text = cstr_bytes(text).unwrap_or_default();
            if is_colour {
                style_parse_colour(&mut (*o).style, &GRID_DEFAULT_CELL, text)
            } else {
                style_parse(&mut (*o).style, &GRID_DEFAULT_CELL, text)
            }
        };
        if !ft.is_null() && (*o).cached == 0 {
            let expanded = format_expand(ft, s);
            let failed = parse(expanded).is_err();
            free_(expanded);
            if failed {
                return null_mut();
            }
        } else if parse(s).is_err() {
            return null_mut();
        }
        &mut (*o).style
    }
}

/// An error text as a C string.
fn options_error(text: String) -> CString {
    CString::new(text).unwrap_or_default()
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

/// The number of the choice of a choice option that has this text. The cause has the text of
/// the value as `_b` prints it, so it is valid UTF-8 for the commands that print it as a string.
pub fn options_find_choice(oe: &options_table_entry, value: &[u8]) -> Result<i32, CString> {
    options_choice_index(oe, value)
        .ok_or_else(|| options_error(format!("unknown value: {}", _b(until_nul(value)))))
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
/// characters U+FFFD in it.
pub fn options_from_string_bytes(
    oo: &mut options,
    oe: Option<&options_table_entry>,
    name: impl ByteName,
    value: Option<&[u8]>,
    append: bool,
) -> Result<(), Vec<u8>> {
    let name = name.byte_name();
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
            let old = oo.string(name).to_vec();
            oo.set_string(name, append, value);

            let new = oo.string(name).to_vec();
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
            match cmd_parse_bytes(value, None) {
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

pub unsafe fn options_push_changes(name: impl ByteName) {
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
                    tty_invalidate(&raw mut (*loop_).tty);
                }
                server_redraw_client(loop_);
            }
        }
    }

    if name == "automatic-rename" {
        for w in all_windows().map(NonNull::as_ptr) {
            // SAFETY: as above, `w` is a live window, and its active pane is null or live.
            unsafe {
                if (*w).active.is_null() {
                    continue;
                }
                if options_get_number((*w).options_ptr(), name) != 0 {
                    (*(*w).active).flags |= window_pane_flags::PANE_CHANGED;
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
        for w in all_windows() {
            // SAFETY: as above, `w` is a live window.
            unsafe { window_set_fill_cells(w.as_ptr()) };
        }
    }

    if name == "key-table" {
        for loop_ in all_clients().map(NonNull::as_ptr) {
            // SAFETY: as above, `loop_` is a live client.
            unsafe { server_client_set_key_table(loop_, null_mut()) };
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
        // SAFETY: the callee walks the windows of the table, which are live.
        unsafe { redraw_invalidate_all_scenes() };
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
            unsafe { colour_palette_from_option(Some(&mut (*wp).palette), (*wp).options_ptr()) };
        }
    }

    if name == "pane-border-status"
        || name == "pane-scrollbars"
        || name == "pane-scrollbars-position"
    {
        for w in all_windows() {
            // SAFETY: as above, `w` is a live window.
            unsafe {
                (*w.as_ptr()).sb =
                    options_get_number_((*w.as_ptr()).options_ptr(), "pane-scrollbars") as i32;
                (*w.as_ptr()).sb_pos =
                    options_get_number_((*w.as_ptr()).options_ptr(), "pane-scrollbars-position")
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
                style_set_scrollbar_style_from_option(
                    &raw mut (*wp).scrollbar_style,
                    (*wp).options_ptr(),
                );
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
        // SAFETY: `GLOBAL_OPTIONS` is set once at the start of the process, is not freed, and is
        // read in the server thread only.
        input_set_buffer_size(unsafe { options_get_number(GLOBAL_OPTIONS, name) } as usize);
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
            if !(*loop_).session.is_null() {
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
                options_default(oo, (*o).tableentry);
            } else {
                options_remove(o);
            }
            return Ok(());
        };
        options_array_set(o, key, None, false).map_err(CString::into_bytes)
    }
}

/// Unset an option (adapter for the modes; see `options_remove_or_default_name`).
///
/// # Safety
/// `o` points to a valid entry that nothing uses after the call.
pub unsafe fn options_remove_or_default(
    o: *mut options_entry,
    key: Option<&[u8]>,
) -> Result<(), CString> {
    // SAFETY: the caller gives a valid entry, and its owner has it.
    unsafe {
        let name = (*o).name.clone();
        options_remove_or_default_name(&mut *(*o).owner, name, key)
            .map_err(|text| CString::new(text).unwrap_or_default())
    }
}

/// Unset an option in the set that has its entry: these options, or the first of their parents
/// that has it (the entry that `options_get` finds). Nothing happens if no set has it. See
/// `options_remove_or_default_name`.
pub fn options_unset_found(
    set: &mut options,
    name: impl ByteName,
    key: Option<&[u8]>,
) -> Result<(), Vec<u8>> {
    let o = options_get(set, name);
    if o.is_null() {
        return Ok(());
    }
    // SAFETY: the entry is valid, and its owner is a set that is valid as long as `set` is (it is
    // `set` or a parent). The entry is not used after the call.
    unsafe {
        let name = (*o).name.clone();
        options_remove_or_default_name(&mut *(*o).owner, name, key)
    }
}

/// Unset an option in these options and in each of their parents (see
/// `options_remove_or_default_name`): a global set gets the default value.
pub fn options_unset_chain(set: &mut options, name: impl ByteName) {
    let name = name.byte_name();
    let mut oo: *mut options = set;
    while !oo.is_null() {
        // SAFETY: `oo` is valid: it is the reference at the start, or a parent, which is valid as long
        // as its children (see `options_create` and `options_set_parent`).
        unsafe {
            // The cause of an error does not matter here, as in C: only an array key gives one.
            _ = options_remove_or_default_name(&mut *oo, name, None);
            oo = options_get_parent(oo);
        }
    }
}

#[cfg(test)]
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
        assert_eq!(size_of::<Option<OwnedOptions>>(), size_of::<*mut options>());
        // SAFETY: null is allowed.
        assert!(unsafe { OwnedOptions::from_raw(null_mut()) }.is_none());
        // SAFETY: the sets come from `options_create` and nothing else owns them. The parent
        // lives longer than the child.
        let (mut parent, child) = unsafe {
            let parent = OwnedOptions::from_raw(options_create(null_mut())).unwrap();
            let child = OwnedOptions::from_raw(options_create(parent.as_ptr())).unwrap();
            (parent, child)
        };
        assert_eq!(child.get().parent, parent.as_ptr());
        assert!(parent.get_mut().tree.is_empty());
        drop(child);
        drop(parent);
    }

    #[test]
    fn the_holder_of_a_name_is_the_first_set_that_has_it() {
        // SAFETY: the sets come from `options_create` and nothing else owns them. The parent
        // lives longer than the child.
        let (mut parent, mut child) = unsafe {
            let parent = OwnedOptions::from_raw(options_create(null_mut())).unwrap();
            let child = OwnedOptions::from_raw(options_create(parent.as_ptr())).unwrap();
            (parent, child)
        };
        let (parent_ptr, child_ptr) = (parent.as_ptr(), child.as_ptr());
        assert!(child.get().holder("@x").is_none());
        parent.get_mut().set_string("@x", false, b"p");
        let at = |set: Option<&options>| set.map(|set| std::ptr::from_ref(set).cast_mut());
        assert_eq!(at(child.get().holder("@x")), Some(parent_ptr));
        assert_eq!(
            child.get_mut().holder_mut("@x").map(|set| &raw mut *set),
            Some(parent_ptr)
        );
        child.get_mut().set_string("@x", false, b"c");
        assert_eq!(at(child.get().holder("@x")), Some(child_ptr));
        assert_eq!(at(parent.get().holder("@x")), Some(parent_ptr));
        drop(child);
        drop(parent);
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

    /// The names of the entries in a walk of `options_first` and `options_next`.
    fn names(oo: *mut options) -> Vec<String> {
        let mut names = Vec::new();
        // SAFETY: oo is a set made by the test, and the walk changes nothing.
        unsafe {
            let mut o = options_first(oo);
            while !o.is_null() {
                names.push(String::from_utf8_lossy(options_name_bytes(o)).into_owned());
                o = options_next(o);
            }
        }
        names
    }

    #[test]
    fn an_option_differs_from_its_default_by_its_value() {
        // SAFETY: the set is made here and nothing else owns it.
        let mut set = unsafe { OwnedOptions::from_raw(options_create(null_mut())) }.unwrap();
        let oe = options_search("escape-time").unwrap();
        // SAFETY: the set is valid, and the table entry lives as long as the process.
        unsafe { options_default(set.as_ptr(), oe) };
        let o = |set: &OwnedOptions| {
            set.get()
                .find("escape-time")
                .unwrap()
                .differs_from_default(None)
        };

        assert!(!o(&set));
        set.get_mut().set_number("escape-time", 11);
        assert!(o(&set));
        set.get_mut().set_number("escape-time", 10);
        assert!(!o(&set));

        // A user option has no default.
        set.get_mut().set_string("@user", false, b"v");
        assert!(set.get().find("@user").unwrap().differs_from_default(None));
    }

    #[test]
    fn an_item_of_an_array_differs_from_its_default_by_its_value_or_its_key() {
        // SAFETY: as above.
        let mut set = unsafe { OwnedOptions::from_raw(options_create(null_mut())) }.unwrap();
        let oe = options_search("status-format").unwrap();
        // SAFETY: as above.
        unsafe { options_default(set.as_ptr(), oe) };
        let differs = |set: &OwnedOptions, key: Option<&str>| {
            set.get()
                .find("status-format")
                .unwrap()
                .differs_from_default(key.map(str::as_bytes))
        };

        assert!(!differs(&set, None));
        assert!(!differs(&set, Some("0")));
        set.get_mut()
            .set_array("status-format", Some(b"0"), b"changed", false)
            .unwrap();
        set.get_mut()
            .set_array("status-format", Some(b"5"), b"new", false)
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
            let parent = options_create(null_mut());
            let oo = options_create(parent);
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
            options_remove(options_get_only(oo, "status"));
            assert!(options_get_only(oo, "status").is_null());
            assert!(!options_get(&mut *oo, "status").is_null());

            // A new entry of a name takes the place of the old one.
            options_add(oo, b"@a");
            let o = options_add(oo, b"@a");
            assert_eq!(options_get_only(oo, "@a"), o);
            assert_eq!((*o).owner, oo);
            assert_eq!(
                names(oo),
                ["@a", "@b", "Zed", "cursor-colour", "exit-empty"]
            );

            options_free(oo);
            options_free(parent);
        }
    }

    #[test]
    fn the_getters_and_setters_work_on_references_and_parents() {
        // SAFETY: the sets are made here, nothing else uses them, and they are freed at the end.
        unsafe {
            let parent = options_create(null_mut());
            let oo = options_create(parent);
            options_default(parent, options_search("status-interval").unwrap());
            options_default(parent, options_search("status-left").unwrap());
            let (parent_ref, child) = (&mut *parent, &mut *oo);

            // A child reads the options of its parent.
            assert_eq!(child.number("status-interval"), 15);
            assert_eq!(child.string("status-left"), b"[#{session_name}] ");
            assert_eq!(options_get_number_(oo, "status-interval"), 15);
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
            let o = options_set_string!(oo, "@user", false, "{}", "new");
            assert!(!o.is_null());
            assert_eq!(child.string("@user"), b"new");

            options_free(oo);
            options_free(parent);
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
            let oo = options_create(null_mut());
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
            let oo = options_create(null_mut());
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
            let oo = options_create(null_mut());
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
                options_from_string_bytes(&mut *oo, options_search(name), name, value, append)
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
                options_from_string_bytes(&mut *oo, None, "@u", Some(b"x"), true),
                Ok(())
            );
            assert_eq!((*oo).string("@u"), b"ax");
            assert_eq!(
                options_from_string_bytes(&mut *oo, None, "u", Some(b"x"), false),
                err("bad option name")
            );
            assert_eq!(
                options_from_string_bytes(&mut *oo, None, "@u", None, false),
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
        let text = |r: Result<(i32, *mut options), Vec<u8>>| r.map(|(scope, _)| scope);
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
            let oo = options_create(null_mut());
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
            let parent = options_create(null_mut());
            let oo = options_create(parent);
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
            options_free(parent);
        }
    }

    #[test]
    fn the_entries_and_the_keys_of_a_set_come_in_order() {
        // SAFETY: the set is made here, nothing else uses it, and it is freed at the end.
        unsafe {
            let oo = options_create(null_mut());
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
            let oo = options_create(null_mut());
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
            let oo = options_create(null_mut());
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
            assert!(set.find("@x\u{fffd}y").is_none());
            // The walk with the pointers goes in the same order.
            let mut o = options_first(oo);
            let mut walk = Vec::new();
            while !o.is_null() {
                walk.push((*o).name());
                o = options_next(o);
            }
            assert_eq!(walk, names);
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
