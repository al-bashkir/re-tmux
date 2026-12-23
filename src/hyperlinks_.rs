// Copyright (c) 2021 Will <author@will.party>
// Copyright (c) 2022 Jeff Chiang <pobomp@gmail.com>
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

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::num::NonZeroU64;
use std::rc::Rc;

use crate::server_state::{with_hyperlinks, with_hyperlinks_mut};
use crate::*;

/// All the sets together keep this many links less one: when a link is added and the number
/// is this, the oldest link of any set is deleted.
const MAX_HYPERLINKS: usize = 5000;
/// The longest URI of a hyperlink, as stored (after `utf8_stravis`), in bytes.
pub const MAX_HYPERLINK_URI: usize = 4096;
/// The most bytes of an internal ID, as stored.
const MAX_HYPERLINK_ID: usize = 4096;

/// A set of hyperlinks, which a screen or the styles hold. A screen that is copied shares its
/// set (see `hyperlinks_copy`). `Option<HyperlinksId>` is null when it is all zero bytes, so a
/// screen that is made from zeroed memory has no set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct HyperlinksId(NonZeroU64);

/// The strings of a link.
pub struct Link {
    pub uri: CString,
    pub internal_id: CString,
    /// The ID that the terminal gets, `tmux` and a number in hexadecimal.
    pub external_id: CString,
}

struct StoredLink {
    link: Rc<Link>,
    /// The number in the list of all links (`HyperlinkStore::all`).
    seq: u64,
}

struct LinkSet {
    by_inner: BTreeMap<u32, StoredLink>,
    /// The number of a link by its internal ID and its URI. A link with no internal ID is never
    /// found, so it is not here: each anonymous URI is a link of its own.
    by_uri: BTreeMap<(Vec<u8>, Vec<u8>), u32>,
    references: u32,
}

/// The hyperlinks of the server, in a field of `ServerState`. Nothing calls other code while
/// the store is borrowed (see `with_hyperlinks` and `with_hyperlinks_mut`).
pub struct HyperlinkStore {
    sets: BTreeMap<HyperlinksId, LinkSet>,
    next_set: u64,
    /// All the links of all the sets, the oldest first, by `seq`: the number of the adding.
    all: BTreeMap<u64, (HyperlinksId, u32)>,
    next_seq: u64,
    /// The number of the next link: one for all sets, not used again (0: none is left).
    next_inner: u32,
}

fn escape(bytes: &[u8]) -> Vec<u8> {
    utf8_stravis(
        until_nul(bytes),
        vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE,
    )
}

fn c_string(bytes: Vec<u8>) -> CString {
    CString::new(bytes).unwrap_or_default()
}

impl HyperlinkStore {
    pub const fn new() -> Self {
        Self {
            sets: BTreeMap::new(),
            next_set: 1,
            all: BTreeMap::new(),
            next_seq: 0,
            next_inner: 1,
        }
    }

    /// A new set, with one reference.
    fn init(&mut self) -> HyperlinksId {
        let id = HyperlinksId(NonZeroU64::new(self.next_set).unwrap_or(NonZeroU64::MIN));
        self.next_set = self.next_set.wrapping_add(1).max(1);
        self.sets.insert(
            id,
            LinkSet {
                by_inner: BTreeMap::new(),
                by_uri: BTreeMap::new(),
                references: 1,
            },
        );
        id
    }

    fn copy(&mut self, id: HyperlinksId) {
        if let Some(set) = self.sets.get_mut(&id) {
            set.references += 1;
        }
    }

    /// Delete the links of a set. The numbers of the new links go on from where they were.
    fn reset(&mut self, id: HyperlinksId) {
        let Some(set) = self.sets.get_mut(&id) else {
            return;
        };
        set.by_uri.clear();
        for stored in std::mem::take(&mut set.by_inner).into_values() {
            self.all.remove(&stored.seq);
        }
    }

    /// Give back a reference; the set goes with the last one.
    fn free(&mut self, id: HyperlinksId) {
        let Some(set) = self.sets.get_mut(&id) else {
            return;
        };
        set.references = set.references.wrapping_sub(1);
        if set.references == 0 {
            self.reset(id);
            self.sets.remove(&id);
        }
    }

    /// Delete one link, from its set and from the list of all.
    fn remove(&mut self, id: HyperlinksId, inner: u32) {
        let Some(set) = self.sets.get_mut(&id) else {
            return;
        };
        let Some(stored) = set.by_inner.remove(&inner) else {
            return;
        };
        self.all.remove(&stored.seq);
        set.by_uri.remove(&(
            stored.link.internal_id.to_bytes().to_vec(),
            stored.link.uri.to_bytes().to_vec(),
        ));
    }

    /// Add a link to a set and give its number, or 0 if the URI or the internal ID is too long
    /// (as stored). A link with an internal ID that the set has with the same URI is not added
    /// again.
    fn put(&mut self, id: HyperlinksId, uri: &[u8], internal_id: Option<&[u8]>) -> u32 {
        let uri = escape(uri);
        if uri.len() > MAX_HYPERLINK_URI {
            return 0;
        }
        let internal_id = escape(internal_id.unwrap_or_default());
        if internal_id.len() > MAX_HYPERLINK_ID {
            return 0;
        }

        let Some(set) = self.sets.get_mut(&id) else {
            return 0;
        };
        let key = (internal_id, uri);
        if !key.0.is_empty()
            && let Some(&inner) = set.by_uri.get(&key)
        {
            return inner;
        }

        let inner = self.next_inner;
        if inner == 0 {
            return 0;
        }
        self.next_inner = inner.wrapping_add(1);
        let external_id = format!("tmux{inner:X}");
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        let (internal_id, uri) = key;
        if !internal_id.is_empty() {
            set.by_uri.insert((internal_id.clone(), uri.clone()), inner);
        }
        set.by_inner.insert(
            inner,
            StoredLink {
                link: Rc::new(Link {
                    uri: c_string(uri),
                    internal_id: c_string(internal_id),
                    external_id: c_string(external_id.into_bytes()),
                }),
                seq,
            },
        );
        self.all.insert(seq, (id, inner));
        if self.all.len() == MAX_HYPERLINKS
            && let Some((&first, _)) = self.all.first_key_value()
            && let Some(&(first_id, first_inner)) = self.all.get(&first)
        {
            self.remove(first_id, first_inner);
        }

        inner
    }

    fn get(&self, id: HyperlinksId, inner: u32) -> Option<Rc<Link>> {
        let stored = self.sets.get(&id)?.by_inner.get(&inner)?;
        Some(Rc::clone(&stored.link))
    }
}

/// A new, empty set of hyperlinks, with one reference.
pub fn hyperlinks_init() -> HyperlinksId {
    with_hyperlinks_mut(HyperlinkStore::init)
}

/// Another reference to the set: the screen that gets it shares the links.
pub fn hyperlinks_copy(id: HyperlinksId) -> HyperlinksId {
    with_hyperlinks_mut(|store| store.copy(id));
    id
}

/// Delete all the links of the set. The set stays, and so do its references.
pub fn hyperlinks_reset(id: HyperlinksId) {
    with_hyperlinks_mut(|store| store.reset(id));
}

/// Give back a reference. The last one deletes the set and its links.
pub fn hyperlinks_free(id: HyperlinksId) {
    with_hyperlinks_mut(|store| store.free(id));
}

/// Add a URI to a set and give the number of the link, 0 if it is not kept. Without an internal
/// ID the link is not shared: each call makes a new link. The URI and the ID end at their first
/// NUL, as C strings.
pub fn hyperlinks_put(id: HyperlinksId, uri: &[u8], internal_id: Option<&[u8]>) -> u32 {
    with_hyperlinks_mut(|store| store.put(id, uri, internal_id))
}

/// The link of a number, if the set has it. It lives as long as the caller holds it, also when
/// the set deletes the link.
pub fn hyperlinks_get(id: HyperlinksId, inner: u32) -> Option<Rc<Link>> {
    with_hyperlinks(|store| store.get(id, inner))
}

thread_local! {
    /// The set that holds the URIs for `link=` in styles, so a style only needs to store a small
    /// number and not the URI. It is made at the first one and lives as long as the process.
    static STYLE_HYPERLINKS: Cell<Option<HyperlinksId>> = const { Cell::new(None) };
}

/// Add a URI to the set of the hyperlinks of the styles and give the number of the link. The
/// URI is also the internal ID, so the same URI gets the same number.
pub fn style_hyperlink_put(uri: &[u8]) -> u32 {
    let id = STYLE_HYPERLINKS.get().unwrap_or_else(|| {
        let id = hyperlinks_init();
        STYLE_HYPERLINKS.set(Some(id));
        id
    });
    hyperlinks_put(id, uri, Some(uri))
}

/// The link of a number in the set of the hyperlinks of the styles.
pub fn style_hyperlink_get(inner: u32) -> Option<Rc<Link>> {
    hyperlinks_get(STYLE_HYPERLINKS.get()?, inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Put a URI of `uri` into a new set of hyperlinks, with the URI as its own ID (as a style
    /// does), and give the number that comes back (0 if the URI is not stored).
    fn put(uri: &[u8]) -> u32 {
        let hl = hyperlinks_init();
        let n = hyperlinks_put(hl, uri, Some(uri));
        hyperlinks_free(hl);
        n
    }

    // One test: the list of all hyperlinks is a global that is not made for threads.
    #[test]
    fn a_uri_of_4096_bytes_is_kept_and_a_longer_one_is_not() {
        assert_ne!(put(&vec![b'a'; MAX_HYPERLINK_URI]), 0);
        assert_eq!(put(&vec![b'a'; MAX_HYPERLINK_URI + 1]), 0);
        assert_eq!(put(&vec![b'a'; 100_000]), 0);

        // The limit is on the URI as it is stored: a backslash is escaped, so it counts for two.
        assert_ne!(put(&vec![b'\\'; MAX_HYPERLINK_URI / 2]), 0);
        assert_eq!(put(&vec![b'\\'; MAX_HYPERLINK_URI / 2 + 1]), 0);
    }

    fn uri_of(hl: HyperlinksId, inner: u32) -> Option<Vec<u8>> {
        hyperlinks_get(hl, inner).map(|link| link.uri.to_bytes().to_vec())
    }

    #[test]
    fn a_link_with_an_id_is_shared_and_one_with_no_id_is_not() {
        let hl = hyperlinks_init();
        let a = hyperlinks_put(hl, b"http://a", Some(b"id"));
        assert_eq!(a, 1);
        assert_eq!(hyperlinks_put(hl, b"http://a", Some(b"id")), a);
        // Another URI, or another ID, is another link.
        assert_eq!(hyperlinks_put(hl, b"http://b", Some(b"id")), 2);
        assert_eq!(hyperlinks_put(hl, b"http://a", Some(b"other")), 3);
        // No ID, or an empty one: each call is a link of its own.
        assert_eq!(hyperlinks_put(hl, b"http://a", None), 4);
        assert_eq!(hyperlinks_put(hl, b"http://a", None), 5);
        assert_eq!(hyperlinks_put(hl, b"http://a", Some(b"")), 6);
        assert_eq!(uri_of(hl, 5), Some(b"http://a".to_vec()));
        assert_eq!(hyperlinks_get(hl, 5).unwrap().internal_id.to_bytes(), b"");
        // A number that was not given.
        assert!(hyperlinks_get(hl, 0).is_none());
        assert!(hyperlinks_get(hl, 7).is_none());
        hyperlinks_free(hl);
    }

    #[test]
    fn the_numbers_of_two_sets_are_of_one_count() {
        let a = hyperlinks_init();
        let b = hyperlinks_init();
        assert_eq!(hyperlinks_put(a, b"x", Some(b"1")), 1);
        assert_eq!(hyperlinks_put(b, b"x", Some(b"1")), 2);
        assert_eq!(hyperlinks_put(a, b"y", Some(b"2")), 3);
        let ids: Vec<CString> = [(a, 1), (b, 2), (a, 3)]
            .iter()
            .map(|&(set, inner)| hyperlinks_get(set, inner).unwrap().external_id.clone())
            .collect();
        assert_eq!(ids[0].to_bytes(), b"tmux1");
        assert_eq!(ids[1].to_bytes(), b"tmux2");
        assert_eq!(ids[2].to_bytes(), b"tmux3");
        hyperlinks_free(a);
        hyperlinks_free(b);
    }

    #[test]
    fn the_uri_and_the_id_are_stored_with_vis_escapes_and_end_at_a_nul() {
        let hl = hyperlinks_init();
        let n = hyperlinks_put(hl, b"a\\b\x01\0ignored", Some(b"i\td\0ignored"));
        let link = hyperlinks_get(hl, n).unwrap();
        assert_eq!(link.uri.to_bytes(), b"a\\\\b\\001");
        // A tab is not escaped: the flags have no VIS_TAB.
        assert_eq!(link.internal_id.to_bytes(), b"i\td");
        hyperlinks_free(hl);
    }

    #[test]
    fn reset_deletes_the_links_but_the_numbers_go_on() {
        let hl = hyperlinks_init();
        assert_eq!(hyperlinks_put(hl, b"x", Some(b"1")), 1);
        let held = hyperlinks_get(hl, 1).unwrap();
        hyperlinks_reset(hl);
        assert!(hyperlinks_get(hl, 1).is_none());
        // A link that the caller holds is still good.
        assert_eq!(held.uri.to_bytes(), b"x");
        // The same link is new, and has the next number.
        assert_eq!(hyperlinks_put(hl, b"x", Some(b"1")), 2);
        hyperlinks_free(hl);
    }

    #[test]
    fn a_set_with_references_lives_until_the_last_is_given_back() {
        let hl = hyperlinks_init();
        hyperlinks_put(hl, b"x", Some(b"1"));
        assert_eq!(hyperlinks_copy(hl), hl);
        hyperlinks_free(hl);
        assert!(hyperlinks_get(hl, 1).is_some());
        hyperlinks_free(hl);
        assert!(hyperlinks_get(hl, 1).is_none());
        // A set that is gone takes nothing.
        assert_eq!(hyperlinks_put(hl, b"x", Some(b"1")), 0);
        with_hyperlinks(|store| assert!(store.all.is_empty() && store.sets.is_empty()));
    }

    #[test]
    fn all_sets_share_the_limit_and_the_oldest_link_goes() {
        let a = hyperlinks_init();
        let b = hyperlinks_init();
        // One link in a, then the links of b until the 5000th link of all is added.
        assert_eq!(hyperlinks_put(a, b"first", Some(b"a")), 1);
        for i in 0..MAX_HYPERLINKS - 2 {
            let uri = format!("b{i}");
            assert_eq!(
                hyperlinks_put(b, uri.as_bytes(), Some(uri.as_bytes())),
                i as u32 + 2
            );
        }
        assert!(uri_of(a, 1).is_some());
        with_hyperlinks(|store| assert_eq!(store.all.len(), MAX_HYPERLINKS - 1));
        // This is the 5000th link: the oldest, of a, goes.
        let last = format!("b{}", MAX_HYPERLINKS - 2);
        hyperlinks_put(b, last.as_bytes(), Some(last.as_bytes()));
        assert!(uri_of(a, 1).is_none());
        assert_eq!(uri_of(b, 2), Some(b"b0".to_vec()));
        with_hyperlinks(|store| assert_eq!(store.all.len(), MAX_HYPERLINKS - 1));
        // The next one removes the oldest of b.
        hyperlinks_put(b, b"more", Some(b"more"));
        assert!(uri_of(b, 2).is_none());
        assert_eq!(uri_of(b, 3), Some(b"b1".to_vec()));
        // The link that went is not found by its URI any more: it is added again.
        let again = hyperlinks_put(a, b"first", Some(b"a"));
        assert_eq!(again, MAX_HYPERLINKS as u32 + 2);
        hyperlinks_free(a);
        hyperlinks_free(b);
        with_hyperlinks(|store| assert!(store.all.is_empty()));
    }

    #[test]
    fn the_hyperlinks_of_the_styles_are_one_set() {
        assert!(style_hyperlink_get(1).is_none());
        let a = style_hyperlink_put(b"http://a");
        let b = style_hyperlink_put(b"http://b");
        assert_eq!((a, style_hyperlink_put(b"http://a")), (1, 1));
        assert_eq!(b, 2);
        assert_eq!(style_hyperlink_get(b).unwrap().uri.to_bytes(), b"http://b");
        assert!(style_hyperlink_get(3).is_none());
    }
}
