// Copyright (c) 2026 retmux authors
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
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "used when the winlinks of a session are in an index"
    )
)]
//! An ordered map as a red-black tree in an arena.
//!
//! The tree has the shape that the tree of `compat/tree.rs` (C `tree.h`) has after the same
//! inserts and removes: the code of `insert` and `remove` follows `RB_INSERT_COLOR`, `RB_REMOVE`
//! and `RB_REMOVE_COLOR` step by step. So `root` is the node that C has at the root. The order of
//! that root is visible: tmux removes the winlinks of a killed session one by one from the root of
//! their tree, so the order of the `window-unlinked` hooks follows the shape of the tree, not the
//! order of the indexes. A `BTreeMap` has another shape.
//!
//! The nodes are in a `Vec` and refer to each other by position. A removed node goes in a list of
//! free positions. Nothing here is `unsafe`: a link is a position in the `Vec`, and a position
//! that is not in use is never followed.

/// The position of a node in the arena.
type Link = Option<usize>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Black,
    Red,
}

#[derive(Clone, Copy, Debug)]
struct Node<K, V> {
    key: K,
    value: V,
    left: Link,
    right: Link,
    parent: Link,
    color: Color,
}

/// A map from `K` to `V` in key order, in a red-black tree with the shape of C `tree.h`.
#[derive(Clone, Debug)]
pub struct RbIndex<K, V> {
    /// The arena. A position in `free` holds a node that is not in the tree.
    nodes: Vec<Node<K, V>>,
    free: Vec<usize>,
    root: Link,
    len: usize,
}

impl<K, V> Default for RbIndex<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> RbIndex<K, V> {
    pub const fn new() -> Self {
        Self {
            nodes: Vec::new(),
            free: Vec::new(),
            root: None,
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// Take the whole tree and leave an empty one (C: copy the head with `memcpy` and `RB_INIT`
    /// the old one).
    pub fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

impl<K: Ord + Copy, V: Copy> RbIndex<K, V> {
    // The links of the tree point at nodes that are in use: `insert` and `remove` keep that. So
    // an index into `nodes` never fails, and no code here panics on any key or value.

    fn node(&self, i: usize) -> &Node<K, V> {
        &self.nodes[i]
    }

    fn node_mut(&mut self, i: usize) -> &mut Node<K, V> {
        &mut self.nodes[i]
    }

    fn left(&self, i: usize) -> Link {
        self.node(i).left
    }

    fn right(&self, i: usize) -> Link {
        self.node(i).right
    }

    fn parent(&self, i: usize) -> Link {
        self.node(i).parent
    }

    fn color(&self, i: usize) -> Color {
        self.node(i).color
    }

    fn set_left(&mut self, i: usize, v: Link) {
        self.node_mut(i).left = v;
    }

    fn set_right(&mut self, i: usize, v: Link) {
        self.node_mut(i).right = v;
    }

    fn set_parent(&mut self, i: usize, v: Link) {
        self.node_mut(i).parent = v;
    }

    fn set_color(&mut self, i: usize, c: Color) {
        self.node_mut(i).color = c;
    }

    /// C: `elm == NULL || RB_COLOR(elm) == RB_BLACK`.
    fn is_black(&self, l: Link) -> bool {
        l.is_none_or(|i| self.color(i) == Color::Black)
    }

    /// C: `RB_SET_BLACKRED`.
    fn set_blackred(&mut self, black: usize, red: usize) {
        self.set_color(black, Color::Black);
        self.set_color(red, Color::Red);
    }

    /// Make `new` the child of the parent of `elm` that `elm` is, or the root if `elm` has no
    /// parent (the end of C `RB_ROTATE_LEFT` and `RB_ROTATE_RIGHT`, and of `RB_REMOVE`).
    fn replace_in_parent(&mut self, elm: usize, new: Link) {
        match self.parent(elm) {
            Some(p) => {
                if self.left(p) == Some(elm) {
                    self.set_left(p, new);
                } else {
                    self.set_right(p, new);
                }
            }
            None => self.root = new,
        }
    }

    /// C: `RB_ROTATE_LEFT(head, elm, tmp, field)`. `elm` has a right child.
    fn rotate_left(&mut self, elm: usize) {
        let Some(tmp) = self.right(elm) else {
            return;
        };
        let tmp_left = self.left(tmp);
        self.set_right(elm, tmp_left);
        if let Some(l) = tmp_left {
            self.set_parent(l, Some(elm));
        }
        let elm_parent = self.parent(elm);
        self.set_parent(tmp, elm_parent);
        // The parent of `tmp` is the old parent of `elm`, and `elm` is still its child there.
        self.replace_in_parent(elm, Some(tmp));
        self.set_left(tmp, Some(elm));
        self.set_parent(elm, Some(tmp));
    }

    /// C: `RB_ROTATE_RIGHT(head, elm, tmp, field)`. `elm` has a left child.
    fn rotate_right(&mut self, elm: usize) {
        let Some(tmp) = self.left(elm) else {
            return;
        };
        let tmp_right = self.right(tmp);
        self.set_left(elm, tmp_right);
        if let Some(r) = tmp_right {
            self.set_parent(r, Some(elm));
        }
        let elm_parent = self.parent(elm);
        self.set_parent(tmp, elm_parent);
        self.replace_in_parent(elm, Some(tmp));
        self.set_right(tmp, Some(elm));
        self.set_parent(elm, Some(tmp));
    }

    /// Put a node in the arena (a free position first) and give its position.
    fn alloc(&mut self, node: Node<K, V>) -> usize {
        if let Some(i) = self.free.pop() {
            self.nodes[i] = node;
            i
        } else {
            self.nodes.push(node);
            self.nodes.len() - 1
        }
    }

    /// The position of the node with this key.
    fn find(&self, key: &K) -> Link {
        let mut cur = self.root;
        while let Some(i) = cur {
            let n = self.node(i);
            cur = match key.cmp(&n.key) {
                std::cmp::Ordering::Less => n.left,
                std::cmp::Ordering::Greater => n.right,
                std::cmp::Ordering::Equal => return Some(i),
            };
        }
        None
    }

    fn pair(&self, i: Link) -> Option<(K, V)> {
        i.map(|i| (self.node(i).key, self.node(i).value))
    }

    /// The value for a key.
    pub fn get(&self, key: &K) -> Option<V> {
        self.find(key).map(|i| self.node(i).value)
    }

    /// The first entry in key order.
    pub fn first(&self) -> Option<(K, V)> {
        let mut cur = self.root?;
        while let Some(l) = self.left(cur) {
            cur = l;
        }
        self.pair(Some(cur))
    }

    /// The last entry in key order.
    pub fn last(&self) -> Option<(K, V)> {
        let mut cur = self.root?;
        while let Some(r) = self.right(cur) {
            cur = r;
        }
        self.pair(Some(cur))
    }

    /// The entry at the root of the tree. The order of the removes that tmux does one after the
    /// other from the root (`session_destroy`) is the order of this entry.
    pub fn root(&self) -> Option<(K, V)> {
        self.pair(self.root)
    }

    /// The entry with the smallest key greater than `key` (`key` need not be in the tree).
    pub fn next(&self, key: &K) -> Option<(K, V)> {
        let mut cur = self.root;
        let mut best = None;
        while let Some(i) = cur {
            if *key < self.node(i).key {
                best = Some(i);
                cur = self.left(i);
            } else {
                cur = self.right(i);
            }
        }
        self.pair(best)
    }

    /// The entry with the greatest key smaller than `key` (`key` need not be in the tree).
    pub fn prev(&self, key: &K) -> Option<(K, V)> {
        let mut cur = self.root;
        let mut best = None;
        while let Some(i) = cur {
            if *key > self.node(i).key {
                best = Some(i);
                cur = self.right(i);
            } else {
                cur = self.left(i);
            }
        }
        self.pair(best)
    }

    /// The entries in key order.
    pub fn iter(&self) -> Iter<'_, K, V> {
        let mut cur = self.root;
        while let Some(l) = cur.and_then(|i| self.left(i)) {
            cur = Some(l);
        }
        Iter { tree: self, cur }
    }

    /// Add an entry. If the key is in the tree already, change nothing and give the value that is
    /// there (C `RB_INSERT` gives the node that is there).
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let mut parent: Link = None;
        let mut less = false;
        let mut cur = self.root;
        while let Some(i) = cur {
            parent = Some(i);
            let n = self.node(i);
            cur = match key.cmp(&n.key) {
                std::cmp::Ordering::Less => {
                    less = true;
                    n.left
                }
                std::cmp::Ordering::Greater => {
                    less = false;
                    n.right
                }
                std::cmp::Ordering::Equal => return Some(n.value),
            };
        }
        // C `RB_SET`: a new node is red and has no children.
        let elm = self.alloc(Node {
            key,
            value,
            left: None,
            right: None,
            parent,
            color: Color::Red,
        });
        match parent {
            Some(p) if less => self.set_left(p, Some(elm)),
            Some(p) => self.set_right(p, Some(elm)),
            None => self.root = Some(elm),
        }
        self.len += 1;
        self.insert_color(elm);
        None
    }

    /// C `RB_INSERT_COLOR`.
    fn insert_color(&mut self, mut elm: usize) {
        while let Some(mut parent) = self.parent(elm)
            && self.color(parent) == Color::Red
        {
            // The root is black, so a red parent has a parent.
            let Some(gparent) = self.parent(parent) else {
                break;
            };
            if Some(parent) == self.left(gparent) {
                if let Some(tmp) = self.right(gparent)
                    && self.color(tmp) == Color::Red
                {
                    self.set_color(tmp, Color::Black);
                    self.set_blackred(parent, gparent);
                    elm = gparent;
                    continue;
                }
                if self.right(parent) == Some(elm) {
                    self.rotate_left(parent);
                    std::mem::swap(&mut parent, &mut elm);
                }
                self.set_blackred(parent, gparent);
                self.rotate_right(gparent);
            } else {
                if let Some(tmp) = self.left(gparent)
                    && self.color(tmp) == Color::Red
                {
                    self.set_color(tmp, Color::Black);
                    self.set_blackred(parent, gparent);
                    elm = gparent;
                    continue;
                }
                if self.left(parent) == Some(elm) {
                    self.rotate_right(parent);
                    std::mem::swap(&mut parent, &mut elm);
                }
                self.set_blackred(parent, gparent);
                self.rotate_left(gparent);
            }
        }
        if let Some(root) = self.root {
            self.set_color(root, Color::Black);
        }
    }

    /// Remove the entry with this key and give its value.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let old = self.find(key)?;
        let value = self.node(old).value;
        self.remove_node(old);
        self.free.push(old);
        self.len -= 1;
        Some(value)
    }

    /// C `RB_REMOVE`.
    fn remove_node(&mut self, old: usize) {
        let mut elm = old;
        let child: Link;
        let mut parent: Link;
        let color: Color;

        'color: {
            if self.left(elm).is_none() {
                child = self.right(elm);
            } else if self.right(elm).is_none() {
                child = self.left(elm);
            } else {
                // Two children: the node that follows `old` takes its place.
                elm = self.right(elm).unwrap_or(elm);
                while let Some(left) = self.left(elm) {
                    elm = left;
                }
                child = self.right(elm);
                parent = self.parent(elm);
                color = self.color(elm);
                if let Some(c) = child {
                    self.set_parent(c, parent);
                }
                match parent {
                    Some(p) => {
                        if self.left(p) == Some(elm) {
                            self.set_left(p, child);
                        } else {
                            self.set_right(p, child);
                        }
                    }
                    None => self.root = child,
                }
                if self.parent(elm) == Some(old) {
                    parent = Some(elm);
                }
                // C: `(elm)->field = (old)->field`.
                let (left, right, parent_of_old, color_of_old) = {
                    let n = self.node(old);
                    (n.left, n.right, n.parent, n.color)
                };
                let e = self.node_mut(elm);
                e.left = left;
                e.right = right;
                e.parent = parent_of_old;
                e.color = color_of_old;
                self.replace_in_parent(old, Some(elm));
                if let Some(l) = self.left(old) {
                    self.set_parent(l, Some(elm));
                }
                if let Some(r) = self.right(old) {
                    self.set_parent(r, Some(elm));
                }
                break 'color;
            }

            parent = self.parent(elm);
            color = self.color(elm);
            if let Some(c) = child {
                self.set_parent(c, parent);
            }
            match parent {
                Some(p) => {
                    if self.left(p) == Some(elm) {
                        self.set_left(p, child);
                    } else {
                        self.set_right(p, child);
                    }
                }
                None => self.root = child,
            }
        }
        if color == Color::Black {
            self.remove_color(parent, child);
        }
    }

    /// C `RB_REMOVE_COLOR`.
    fn remove_color(&mut self, mut parent: Link, mut elm: Link) {
        while self.is_black(elm) && elm != self.root {
            // A node that is not the root has a parent.
            let Some(p) = parent else {
                break;
            };
            if self.left(p) == elm {
                // Black height rules: the sibling of a node that is short by one black exists.
                let Some(mut tmp) = self.right(p) else {
                    break;
                };
                if self.color(tmp) == Color::Red {
                    self.set_blackred(tmp, p);
                    self.rotate_left(p);
                    let Some(t) = self.right(p) else {
                        break;
                    };
                    tmp = t;
                }
                if self.is_black(self.left(tmp)) && self.is_black(self.right(tmp)) {
                    self.set_color(tmp, Color::Red);
                    elm = Some(p);
                    parent = self.parent(p);
                } else {
                    if self.is_black(self.right(tmp)) {
                        if let Some(oleft) = self.left(tmp) {
                            self.set_color(oleft, Color::Black);
                        }
                        self.set_color(tmp, Color::Red);
                        self.rotate_right(tmp);
                        let Some(t) = self.right(p) else {
                            break;
                        };
                        tmp = t;
                    }
                    let pc = self.color(p);
                    self.set_color(tmp, pc);
                    self.set_color(p, Color::Black);
                    if let Some(r) = self.right(tmp) {
                        self.set_color(r, Color::Black);
                    }
                    self.rotate_left(p);
                    elm = self.root;
                    break;
                }
            } else {
                let Some(mut tmp) = self.left(p) else {
                    break;
                };
                if self.color(tmp) == Color::Red {
                    self.set_blackred(tmp, p);
                    self.rotate_right(p);
                    let Some(t) = self.left(p) else {
                        break;
                    };
                    tmp = t;
                }
                if self.is_black(self.left(tmp)) && self.is_black(self.right(tmp)) {
                    self.set_color(tmp, Color::Red);
                    elm = Some(p);
                    parent = self.parent(p);
                } else {
                    if self.is_black(self.left(tmp)) {
                        if let Some(oright) = self.right(tmp) {
                            self.set_color(oright, Color::Black);
                        }
                        self.set_color(tmp, Color::Red);
                        self.rotate_left(tmp);
                        let Some(t) = self.left(p) else {
                            break;
                        };
                        tmp = t;
                    }
                    let pc = self.color(p);
                    self.set_color(tmp, pc);
                    self.set_color(p, Color::Black);
                    if let Some(l) = self.left(tmp) {
                        self.set_color(l, Color::Black);
                    }
                    self.rotate_right(p);
                    elm = self.root;
                    break;
                }
            }
        }
        if let Some(e) = elm {
            self.set_color(e, Color::Black);
        }
    }

    /// The tree in pre-order as (key, is red): for the tests that compare the shape.
    #[cfg(test)]
    pub(crate) fn shape(&self) -> Vec<(K, bool)> {
        fn walk<K: Ord + Copy, V: Copy>(t: &RbIndex<K, V>, i: Link, out: &mut Vec<(K, bool)>) {
            if let Some(i) = i {
                out.push((t.node(i).key, t.color(i) == Color::Red));
                walk(t, t.left(i), out);
                walk(t, t.right(i), out);
            }
        }
        let mut out = Vec::new();
        walk(self, self.root, &mut out);
        out
    }

    /// Check the links, the colours and the black height of the tree (for the tests).
    #[cfg(test)]
    pub(crate) fn check(&self) {
        fn walk<K: Ord + Copy, V: Copy>(
            t: &RbIndex<K, V>,
            i: Link,
            parent: Link,
            lo: Option<K>,
            hi: Option<K>,
            count: &mut usize,
        ) -> u32 {
            let Some(i) = i else {
                return 1;
            };
            *count += 1;
            let n = t.node(i);
            assert_eq!(n.parent, parent, "parent link");
            assert!(
                lo.is_none_or(|lo| lo < n.key) && hi.is_none_or(|hi| n.key < hi),
                "order"
            );
            if n.color == Color::Red {
                assert!(
                    t.is_black(n.left) && t.is_black(n.right),
                    "red node, red child"
                );
            }
            let l = walk(t, n.left, Some(i), lo, Some(n.key), count);
            let r = walk(t, n.right, Some(i), Some(n.key), hi, count);
            assert_eq!(l, r, "black height");
            l + u32::from(n.color == Color::Black)
        }
        assert!(self.is_black(self.root), "red root");
        let mut count = 0;
        walk(self, self.root, None, None, None, &mut count);
        assert_eq!(count, self.len, "len");
        assert_eq!(self.nodes.len() - self.free.len(), self.len, "arena");
    }
}

/// The entries of an `RbIndex` in key order.
pub struct Iter<'a, K, V> {
    tree: &'a RbIndex<K, V>,
    cur: Link,
}

impl<K: Ord + Copy, V: Copy> Iterator for Iter<'_, K, V> {
    type Item = (K, V);

    /// C `RB_NEXT`.
    fn next(&mut self) -> Option<(K, V)> {
        let t = self.tree;
        let elm = self.cur?;
        self.cur = if let Some(r) = t.right(elm) {
            let mut e = r;
            while let Some(l) = t.left(e) {
                e = l;
            }
            Some(e)
        } else {
            let mut e = elm;
            loop {
                match t.parent(e) {
                    Some(p) if t.right(p) == Some(e) => e = p,
                    p => break p,
                }
            }
        };
        t.pair(Some(elm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(keys: &[i32]) -> RbIndex<i32, u32> {
        let mut t = RbIndex::new();
        for &k in keys {
            assert_eq!(t.insert(k, (k as u32).wrapping_add(100)), None);
            t.check();
        }
        t
    }

    /// The keys in the order that tmux removes them from a killed session: the root each time.
    fn drain_by_root(t: &mut RbIndex<i32, u32>) -> Vec<i32> {
        let mut out = Vec::new();
        while let Some((k, _)) = t.root() {
            assert!(t.remove(&k).is_some());
            t.check();
            out.push(k);
        }
        out
    }

    #[test]
    fn the_root_after_0_1_2_is_1_and_the_drain_order_is_1_2_0() {
        let mut t = tree(&[0, 1, 2]);
        assert_eq!(t.root().map(|e| e.0), Some(1));
        assert_eq!(drain_by_root(&mut t), [1, 2, 0]);
    }

    // The orders of tmux 3.8 (regress/kill-session-unlinked-order.sh).
    #[test]
    fn the_drain_order_of_windows_made_in_index_order() {
        assert_eq!(drain_by_root(&mut tree(&[0, 1, 2, 3, 4])), [1, 2, 3, 4, 0]);
        assert_eq!(
            drain_by_root(&mut tree(&[0, 1, 2, 3, 4, 5, 6, 7])),
            [3, 4, 5, 6, 1, 2, 7, 0]
        );
    }

    #[test]
    fn the_drain_order_after_removes_and_new_inserts() {
        let mut t = tree(&[0, 1, 2, 3, 4, 5, 6]);
        for k in [1, 3, 5] {
            assert_eq!(t.remove(&k), Some(k as u32 + 100));
            t.check();
        }
        for k in [1, 3, 9] {
            assert_eq!(t.insert(k, k as u32 + 100), None);
            t.check();
        }
        assert_eq!(drain_by_root(&mut t), [2, 3, 4, 6, 1, 9, 0]);
    }

    #[test]
    fn insert_of_a_key_that_is_there_changes_nothing() {
        let mut t = tree(&[2, 1, 3]);
        let shape = t.shape();
        assert_eq!(t.insert(1, 7), Some(101));
        assert_eq!(t.get(&1), Some(101));
        assert_eq!(t.shape(), shape);
        assert_eq!(t.len(), 3);
    }

    #[test]
    fn lookups_and_walks() {
        let mut t = tree(&[10, 30, 20, 50, 40]);
        assert_eq!(t.len(), 5);
        assert!(!t.is_empty());
        assert_eq!(t.get(&20), Some(120));
        assert_eq!(t.get(&25), None);
        assert_eq!(t.first(), Some((10, 110)));
        assert_eq!(t.last(), Some((50, 150)));
        assert_eq!(t.next(&10), Some((20, 120)));
        assert_eq!(t.next(&25), Some((30, 130)));
        assert_eq!(t.next(&50), None);
        assert_eq!(t.prev(&50), Some((40, 140)));
        assert_eq!(t.prev(&25), Some((20, 120)));
        assert_eq!(t.prev(&10), None);
        assert_eq!(t.prev(&99), Some((50, 150)));
        assert_eq!(t.next(&-5), Some((10, 110)));
        let keys: Vec<i32> = t.iter().map(|e| e.0).collect();
        assert_eq!(keys, [10, 20, 30, 40, 50]);
        // `take` leaves an empty tree, and the taken tree is whole.
        let old = t.take();
        assert!(t.is_empty());
        assert_eq!(t.len(), 0);
        assert_eq!(t.first(), None);
        assert_eq!(t.root(), None);
        assert_eq!(t.iter().count(), 0);
        assert_eq!(old.iter().count(), 5);
        old.check();
        // The empty tree takes entries again.
        assert_eq!(t.insert(1, 1), None);
        assert_eq!(t.iter().count(), 1);
    }

    #[test]
    fn an_empty_tree_has_nothing() {
        let mut t: RbIndex<i32, u32> = RbIndex::new();
        assert_eq!(t.remove(&1), None);
        assert_eq!(t.get(&1), None);
        assert_eq!(t.first(), None);
        assert_eq!(t.last(), None);
        assert_eq!(t.next(&1), None);
        assert_eq!(t.prev(&1), None);
        assert_eq!(t.iter().next(), None);
    }

    #[test]
    fn a_free_position_is_used_again() {
        let mut t = tree(&[1, 2, 3, 4]);
        assert_eq!(t.remove(&2), Some(102));
        assert_eq!(t.insert(9, 109), None);
        t.check();
        assert_eq!(t.nodes.len(), 4);
        let keys: Vec<i32> = t.iter().map(|e| e.0).collect();
        assert_eq!(keys, [1, 3, 4, 9]);
    }

    #[test]
    fn negative_and_extreme_keys_keep_their_order() {
        let t = tree(&[i32::MAX, i32::MIN, 0, -1, 1]);
        let keys: Vec<i32> = t.iter().map(|e| e.0).collect();
        assert_eq!(keys, [i32::MIN, -1, 0, 1, i32::MAX]);
        assert_eq!(t.next(&i32::MAX), None);
        assert_eq!(t.prev(&i32::MIN), None);
    }
}
