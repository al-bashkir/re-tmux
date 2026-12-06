// https://man.openbsd.org/tree.3
// probably best way define a generic struct
// make the macros call the generic struct
use ::core::cmp::Ordering;
use ::core::ptr::{NonNull, null_mut};

#[repr(C)]
#[derive(Copy, Clone)]
pub struct rb_head<T> {
    pub rbh_root: *mut T,
}

impl<T> Default for rb_head<T> {
    fn default() -> Self {
        Self {
            rbh_root: null_mut(),
        }
    }
}

impl<T> rb_head<T> {
    pub(crate) const fn rb_init() -> Self {
        Self {
            rbh_root: null_mut(),
        }
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum rb_color {
    #[default]
    RB_BLACK = 0,
    RB_RED = 1,
}

#[repr(C)]
pub struct rb_entry<T> {
    pub rbe_left: *mut T,
    pub rbe_right: *mut T,
    pub rbe_parent: *mut T,
    rbe_color: rb_color,
}

impl<T> std::fmt::Debug for rb_entry<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("rb_entry")
            .field("rbe_left", &self.rbe_left)
            .field("rbe_right", &self.rbe_right)
            .field("rbe_parent", &self.rbe_parent)
            .field("rbe_color", &self.rbe_color)
            .finish()
    }
}

impl<T> Default for rb_entry<T> {
    fn default() -> Self {
        Self {
            rbe_left: null_mut(),
            rbe_right: null_mut(),
            rbe_parent: null_mut(),
            rbe_color: rb_color::default(),
        }
    }
}

impl<T> Copy for rb_entry<T> {}
impl<T> Clone for rb_entry<T> {
    fn clone(&self) -> Self {
        *self
    }
}

pub trait GetEntry<T, D = ()> {
    unsafe fn entry_mut(this: *mut Self) -> *mut rb_entry<T>;
    unsafe fn entry_const(this: *const Self) -> *const rb_entry<T>;
    fn cmp(this: &Self, other: &Self) -> std::cmp::Ordering;
}

pub const unsafe fn rb_init<T>(head: *mut rb_head<T>) {
    unsafe {
        (*head).rbh_root = null_mut();
    }
}

pub const fn rb_initializer<T>() -> rb_head<T> {
    rb_head {
        rbh_root: null_mut(),
    }
}

unsafe fn rb_left<T, D>(this: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_mut(this)).rbe_left }
}

unsafe fn rb_left_const<T, D>(this: *const T) -> *const T
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_const(this)).rbe_left }
}

unsafe fn rb_set_left<T, D>(this: *mut T, value: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        (*T::entry_mut(this)).rbe_left = value;
    }
}

#[inline]
unsafe fn is_left_sibling<T, D>(this: *const T) -> bool
where
    T: GetEntry<T, D>,
{
    unsafe { this == rb_left_const(rb_parent_const(this)) }
}

#[inline]
unsafe fn is_right_sibling<T, D>(this: *const T) -> bool
where
    T: GetEntry<T, D>,
{
    unsafe { this == rb_right_const(rb_parent_const(this)) }
}

unsafe fn rb_right<T, D>(this: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_mut(this)).rbe_right }
}

unsafe fn rb_set_right<T, D>(this: *mut T, value: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        (*T::entry_mut(this)).rbe_right = value;
    }
}

unsafe fn rb_right_const<T, D>(this: *const T) -> *const T
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_const(this)).rbe_right }
}

unsafe fn rb_parent<T, D>(this: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_mut(this)).rbe_parent }
}

unsafe fn rb_set_parent<T, D>(this: *mut T, value: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        (*T::entry_mut(this)).rbe_parent = value;
    }
}

unsafe fn rb_parent_const<T, D>(this: *const T) -> *const T
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_const(this)).rbe_parent }
}

unsafe fn rb_color<T, D>(elm: *mut T) -> rb_color
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_mut(elm)).rbe_color }
}

unsafe fn rb_set_color<T, D>(elm: *mut T, color: rb_color)
where
    T: GetEntry<T, D>,
{
    unsafe { (*T::entry_mut(elm)).rbe_color = color }
}

pub unsafe fn rb_root<T>(head: *mut rb_head<T>) -> *mut T {
    unsafe { (*head).rbh_root }
}

unsafe fn rb_set_root<T>(head: *mut rb_head<T>, value: *mut T) {
    unsafe { (*head).rbh_root = value }
}

pub unsafe fn rb_empty<T>(head: *const rb_head<T>) -> bool {
    unsafe { (*head).rbh_root.is_null() }
}
unsafe fn rb_set<T, D>(elm: *mut T, parent: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        let ptr = T::entry_mut(elm);
        (*ptr).rbe_parent = parent;
        (*ptr).rbe_right = null_mut();
        (*ptr).rbe_left = null_mut();
        (*ptr).rbe_color = rb_color::RB_RED;
    }
}

unsafe fn rb_set_blackred<T, D>(black: *mut T, red: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        (*T::entry_mut(black)).rbe_color = rb_color::RB_BLACK;
        (*T::entry_mut(red)).rbe_color = rb_color::RB_RED;
    }
}

unsafe fn rb_rotate_left<T, D>(head: *mut rb_head<T>, elm: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        let tmp = rb_right(elm);
        rb_set_right(elm, rb_left(tmp));
        if !rb_right(elm).is_null() {
            rb_set_parent(rb_left(tmp), elm);
        }
        rb_set_parent(tmp, rb_parent(elm));
        if !rb_parent(tmp).is_null() {
            if is_left_sibling(elm) {
                rb_set_left(rb_parent(elm), tmp);
            } else {
                rb_set_right(rb_parent(elm), tmp);
            }
        } else {
            (*head).rbh_root = tmp;
        }

        rb_set_left(tmp, elm);
        rb_set_parent(elm, tmp);
    }
}

unsafe fn rb_rotate_right<T, D>(head: *mut rb_head<T>, elm: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        let tmp = rb_left(elm);
        rb_set_left(elm, rb_right(tmp));
        if !rb_left(elm).is_null() {
            rb_set_parent(rb_right(tmp), elm);
        }
        rb_set_parent(tmp, rb_parent(elm));
        if !rb_parent(tmp).is_null() {
            if is_left_sibling(elm) {
                rb_set_left(rb_parent(elm), tmp);
            } else {
                rb_set_right(rb_parent(elm), tmp);
            }
        } else {
            (*head).rbh_root = tmp;
        }
        rb_set_right(tmp, elm);
        rb_set_parent(elm, tmp);
    }
}

// RB_GENERATE_STATIC name, type, field, cmp
macro_rules! RB_GENERATE {
    ($head_ty:ty, $ty:ty, $entry_field:ident, $entry_field_discr:ty, $cmp_fn:ident) => {
        impl $crate::compat::tree::GetEntry<$ty, $entry_field_discr> for $ty {
            unsafe fn entry_const(this: *const Self) -> *const rb_entry<$ty> {
                unsafe { &raw const (*this).$entry_field }
            }
            unsafe fn entry_mut(this: *mut Self) -> *mut rb_entry<$ty> {
                unsafe { &raw mut (*this).$entry_field }
            }
            fn cmp(this: &Self, other: &Self) -> std::cmp::Ordering {
                $cmp_fn(this, other)
            }
        }
    };
}
pub(crate) use RB_GENERATE;

unsafe fn rb_minmax_const<T, D>(head: *const rb_head<T>, val: i32) -> *const T
where
    T: GetEntry<T, D>,
{
    unsafe {
        let mut tmp: *const T = (*head).rbh_root;
        let mut parent: *const T = null_mut();

        while !tmp.is_null() {
            parent = tmp;
            if val < 0 {
                tmp = rb_left_const(tmp);
            } else {
                tmp = rb_right_const(tmp);
            }
        }

        parent
    }
}

unsafe fn rb_minmax<T, D>(head: *mut rb_head<T>, val: i32) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe {
        let mut tmp: *mut T = (*head).rbh_root;
        let mut parent: *mut T = null_mut();

        while !tmp.is_null() {
            parent = tmp;
            if val < 0 {
                tmp = rb_left(tmp);
            } else {
                tmp = rb_right(tmp);
            }
        }

        parent
    }
}

pub unsafe fn rb_insert_color<T, D>(head: *mut rb_head<T>, mut elm: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        while let Some(parent) = NonNull::new(rb_parent(elm))
            && rb_color(parent.as_ptr()) == rb_color::RB_RED
        {
            #[expect(clippy::shadow_reuse)]
            let mut parent = parent.as_ptr();
            let gparent = rb_parent(parent);
            if parent == rb_left(gparent) {
                let mut tmp = rb_right(gparent);
                if !tmp.is_null() && rb_color(tmp) == rb_color::RB_RED {
                    rb_set_color(tmp, rb_color::RB_BLACK);
                    rb_set_blackred(parent, gparent);
                    elm = gparent;
                    continue;
                }
                if rb_right(parent) == elm {
                    rb_rotate_left(head, parent);
                    tmp = parent;
                    parent = elm;
                    elm = tmp;
                }
                rb_set_blackred(parent, gparent);
                rb_rotate_right(head, gparent);
            } else {
                let mut tmp = rb_left(gparent);
                if !tmp.is_null() && rb_color(tmp) == rb_color::RB_RED {
                    rb_set_color(tmp, rb_color::RB_BLACK);
                    rb_set_blackred(parent, gparent);
                    elm = gparent;
                    continue;
                }
                if rb_left(parent) == elm {
                    rb_rotate_right(head, parent);
                    tmp = parent;
                    parent = elm;
                    elm = tmp;
                }
                rb_set_blackred(parent, gparent);
                rb_rotate_left(head, gparent);
            }
        }
        (*T::entry_mut((*head).rbh_root)).rbe_color = rb_color::RB_BLACK;
    }
}

unsafe fn rb_remove_color<T, D>(head: *mut rb_head<T>, mut parent: *mut T, mut elm: *mut T)
where
    T: GetEntry<T, D>,
{
    unsafe {
        let mut tmp: *mut T;
        while (elm.is_null() || rb_color(elm) == rb_color::RB_BLACK) && elm != rb_root(head) {
            if rb_left(parent) == elm {
                tmp = rb_right(parent);

                if rb_color(tmp) == rb_color::RB_RED {
                    rb_set_blackred(tmp, parent);
                    rb_rotate_left(head, parent);
                    tmp = rb_right(parent);
                }
                if (rb_left(tmp).is_null() || rb_color(rb_left(tmp)) == rb_color::RB_BLACK)
                    && (rb_right(tmp).is_null() || rb_color(rb_right(tmp)) == rb_color::RB_BLACK)
                {
                    rb_set_color(tmp, rb_color::RB_RED);
                    elm = parent;
                    parent = rb_parent(elm);
                } else {
                    if rb_right(tmp).is_null() || rb_color(rb_right(tmp)) == rb_color::RB_BLACK {
                        let oleft = rb_left(tmp);
                        if !oleft.is_null() {
                            rb_set_color(oleft, rb_color::RB_BLACK);
                        }
                        rb_set_color(tmp, rb_color::RB_RED);
                        rb_rotate_right(head, tmp);
                        tmp = rb_right(parent);
                    }
                    rb_set_color(tmp, rb_color(parent));
                    rb_set_color(parent, rb_color::RB_BLACK);
                    if !rb_right(tmp).is_null() {
                        rb_set_color(rb_right(tmp), rb_color::RB_BLACK);
                    }
                    rb_rotate_left(head, parent);
                    elm = rb_root(head);
                    break;
                }
            } else {
                tmp = rb_left(parent);
                if rb_color(tmp) == rb_color::RB_RED {
                    rb_set_blackred(tmp, parent);
                    rb_rotate_right(head, parent);
                    tmp = rb_left(parent);
                }
                if (rb_left(tmp).is_null() || rb_color(rb_left(tmp)) == rb_color::RB_BLACK)
                    && (rb_right(tmp).is_null() || rb_color(rb_right(tmp)) == rb_color::RB_BLACK)
                {
                    rb_set_color(tmp, rb_color::RB_RED);
                    elm = parent;
                    parent = rb_parent(elm);
                } else {
                    if rb_left(tmp).is_null() || rb_color(rb_left(tmp)) == rb_color::RB_BLACK {
                        let oright = rb_right(tmp);
                        if !oright.is_null() {
                            rb_set_color(oright, rb_color::RB_BLACK);
                        }
                        rb_set_color(tmp, rb_color::RB_RED);
                        rb_rotate_left(head, tmp);
                        tmp = rb_left(parent);
                    }
                    rb_set_color(tmp, rb_color(parent));
                    rb_set_color(parent, rb_color::RB_BLACK);
                    if !rb_left(tmp).is_null() {
                        rb_set_color(rb_left(tmp), rb_color::RB_BLACK);
                    }
                    rb_rotate_right(head, parent);
                    elm = rb_root(head);
                    break;
                }
            }
        }

        if !elm.is_null() {
            rb_set_color(elm, rb_color::RB_BLACK);
        }
    }
}

pub unsafe fn rb_remove<T, D>(head: *mut rb_head<T>, mut elm: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe {
        let old: *mut T = elm;
        let child: *mut T;
        let mut parent: *mut T;
        let color: rb_color;

        'color: {
            if rb_left(elm).is_null() {
                child = rb_right(elm);
            } else if rb_right(elm).is_null() {
                child = rb_left(elm);
            } else {
                elm = rb_right(elm);
                let mut left: *mut T;
                while {
                    left = rb_left(elm);
                    !left.is_null()
                } {
                    elm = left;
                }
                child = rb_right(elm);
                parent = rb_parent(elm);
                color = rb_color(elm);
                if !child.is_null() {
                    rb_set_parent(child, parent);
                }
                if !parent.is_null() {
                    if rb_left(parent) == elm {
                        rb_set_left(parent, child);
                    } else {
                        rb_set_right(parent, child);
                    }
                } else {
                    rb_set_root(head, child);
                }
                if rb_parent(elm) == old {
                    parent = elm;
                }
                *GetEntry::entry_mut(elm) = *GetEntry::entry_mut(old);
                if !rb_parent(old).is_null() {
                    if is_left_sibling(old) {
                        rb_set_left(rb_parent(old), elm);
                    } else {
                        rb_set_right(rb_parent(old), elm);
                    }
                } else {
                    rb_set_root(head, elm);
                }
                rb_set_parent(rb_left(old), elm);
                if !rb_right(old).is_null() {
                    rb_set_parent(rb_right(old), elm);
                }
                if !parent.is_null() {
                    left = parent;

                    while {
                        left = rb_parent(left);
                        !left.is_null()
                    } {}
                }
                break 'color;
            }

            parent = rb_parent(elm);
            color = rb_color(elm);
            if !child.is_null() {
                rb_set_parent(child, parent);
            }
            if !parent.is_null() {
                if rb_left(parent) == elm {
                    rb_set_left(parent, child);
                } else {
                    rb_set_right(parent, child);
                }
            } else {
                rb_set_root(head, child);
            }
        }
        // color:
        if color == rb_color::RB_BLACK {
            rb_remove_color(head, parent, child);
        }
        old
    }
}

pub unsafe fn rb_insert<T, D>(head: *mut rb_head<T>, elm: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe {
        let mut parent = null_mut();
        let mut comp = Ordering::Equal;

        let mut tmp = rb_root(head);
        while !tmp.is_null() {
            parent = tmp;

            comp = T::cmp(&*elm, &*parent);
            tmp = match comp {
                Ordering::Less => rb_left(tmp),
                Ordering::Greater => rb_right(tmp),
                Ordering::Equal => return tmp,
            };
        }
        rb_set(elm, parent);
        if !parent.is_null() {
            if matches!(comp, Ordering::Less) {
                rb_set_left(parent, elm);
            } else {
                rb_set_right(parent, elm);
            }
        } else {
            rb_set_root(head, elm);
        }
        rb_insert_color(head, elm);
    }
    null_mut()
}

pub unsafe fn rb_find<T, D>(head: *mut rb_head<T>, elm: *const T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe {
        let mut tmp: *mut T = (*head).rbh_root;

        while !tmp.is_null() {
            tmp = match T::cmp(&*elm, &*tmp) {
                Ordering::Less => rb_left(tmp),
                Ordering::Greater => rb_right(tmp),
                Ordering::Equal => return tmp,
            };
        }
    }

    null_mut()
}

pub unsafe fn rb_min<T, D>(head: *mut rb_head<T>) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe { rb_minmax(head, -1) }
}

pub unsafe fn rb_max<T, D>(head: *mut rb_head<T>) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe { rb_minmax(head, 1) }
}

pub unsafe fn rb_foreach_const<T, D>(head: *const rb_head<T>) -> ConstRbForwardIterator<T, D>
where
    T: GetEntry<T, D>,
{
    ConstRbForwardIterator {
        // TODO being a bit lazy reusing NonNull
        curr: NonNull::new(unsafe { rb_minmax_const(head, -1).cast_mut() }),
        _phantom: std::marker::PhantomData,
    }
}
pub struct ConstRbForwardIterator<T, D> {
    curr: Option<NonNull<T>>,
    _phantom: std::marker::PhantomData<D>,
}

impl<T, D> Iterator for ConstRbForwardIterator<T, D>
where
    T: GetEntry<T, D>,
{
    type Item = NonNull<T>;
    fn next(&mut self) -> Option<Self::Item> {
        let curr = self.curr?.as_ptr();
        std::mem::replace(&mut self.curr, NonNull::new(unsafe { rb_next(curr) }))
    }
}

pub unsafe fn rb_foreach<T, D>(head: *mut rb_head<T>) -> RbForwardIterator<T, D>
where
    T: GetEntry<T, D>,
{
    RbForwardIterator {
        curr: NonNull::new(unsafe { rb_min(head) }),
        _phantom: std::marker::PhantomData,
    }
}
pub struct RbForwardIterator<T, D> {
    curr: Option<NonNull<T>>,
    _phantom: std::marker::PhantomData<D>,
}

impl<T, D> Iterator for RbForwardIterator<T, D>
where
    T: GetEntry<T, D>,
{
    type Item = NonNull<T>;
    fn next(&mut self) -> Option<Self::Item> {
        let curr = self.curr?.as_ptr();
        std::mem::replace(&mut self.curr, NonNull::new(unsafe { rb_next(curr) }))
    }
}

pub unsafe fn rb_next<T, D>(mut elm: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe {
        if !rb_right(elm).is_null() {
            elm = rb_right(elm);
            while !rb_left(elm).is_null() {
                elm = rb_left(elm);
            }
        } else if !rb_parent(elm).is_null() && is_left_sibling(elm) {
            elm = rb_parent(elm);
        } else {
            while !rb_parent(elm).is_null() && is_right_sibling(elm) {
                elm = rb_parent(elm);
            }
            elm = rb_parent(elm);
        }

        elm
    }
}

pub unsafe fn rb_prev<T, D>(mut elm: *mut T) -> *mut T
where
    T: GetEntry<T, D>,
{
    unsafe {
        if !rb_left(elm).is_null() {
            elm = rb_left(elm);
            while !rb_right(elm).is_null() {
                elm = rb_right(elm);
            }
        } else if !rb_parent(elm).is_null() && is_right_sibling(elm) {
            elm = rb_parent(elm);
        } else {
            while !rb_parent(elm).is_null() && is_left_sibling(elm) {
                elm = rb_parent(elm);
            }
            elm = rb_parent(elm);
        }

        elm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct node {
        key: u32,
        entry: rb_entry<node>,
    }
    fn node_cmp(a: &node, b: &node) -> Ordering {
        a.key.cmp(&b.key)
    }
    RB_GENERATE!(rb_head<node>, node, entry, (), node_cmp);

    /// Check the red-black rules below `n`; returns its black height.
    unsafe fn check(n: *mut node, parent: *mut node, lo: u32, hi: u32) -> u32 {
        unsafe {
            if n.is_null() {
                return 1;
            }
            assert_eq!(
                rb_parent::<node, ()>(n),
                parent,
                "parent link of {}",
                (*n).key
            );
            assert!((*n).key >= lo && (*n).key <= hi, "order at {}", (*n).key);
            let (l, r) = (rb_left::<node, ()>(n), rb_right::<node, ()>(n));
            if rb_color::<node, ()>(n) == rb_color::RB_RED {
                for c in [l, r] {
                    assert!(
                        c.is_null() || rb_color::<node, ()>(c) == rb_color::RB_BLACK,
                        "red-red at {}",
                        (*n).key
                    );
                }
            }
            let bl = check(l, n, lo, (*n).key.saturating_sub(1));
            let br = check(r, n, (*n).key + 1, hi);
            assert_eq!(bl, br, "black height at {}", (*n).key);
            bl + (rb_color::<node, ()>(n) == rb_color::RB_BLACK) as u32
        }
    }

    unsafe fn check_tree(head: *mut rb_head<node>, want: &[u32]) {
        unsafe {
            let root = rb_root(head);
            assert!(
                root.is_null() || rb_color::<node, ()>(root) == rb_color::RB_BLACK,
                "red root"
            );
            check(root, null_mut(), 0, u32::MAX);
            let got: Vec<u32> = rb_foreach::<node, ()>(head)
                .map(|n| (*n.as_ptr()).key)
                .collect();
            assert_eq!(got, want);
        }
    }

    /// The tree below `n` in pre-order, as (key, is red).
    unsafe fn shape(n: *mut node, out: &mut Vec<(u32, bool)>) {
        unsafe {
            if n.is_null() {
                return;
            }
            out.push(((*n).key, rb_color::<node, ()>(n) == rb_color::RB_RED));
            shape(rb_left::<node, ()>(n), out);
            shape(rb_right::<node, ()>(n), out);
        }
    }

    /// `RbIndex` has the tree of this file after the same inserts and removes: the same root, the
    /// same order and the same colours at each node, after each step. The order of the windows
    /// that tmux removes one by one from the root of a tree follows the shape of the tree.
    #[test]
    fn rb_index_has_the_shape_of_the_c_tree_after_each_step() {
        use crate::rb_index::RbIndex;

        // Few keys, so that a key is often in the tree and nodes with two children are removed.
        const KEYS: u32 = 40;
        for seed in 1..=24u32 {
            let mut x = seed;
            let mut next = move || {
                x = x.wrapping_mul(1103515245).wrapping_add(12345);
                x >> 8
            };
            let nodes: Vec<*mut node> = (0..KEYS)
                .map(|key| {
                    Box::into_raw(Box::new(node {
                        key,
                        entry: rb_entry::default(),
                    }))
                })
                .collect();
            unsafe {
                let mut head = rb_head::<node>::rb_init();
                let mut idx = RbIndex::<u32, u32>::new();
                let mut live: Vec<u32> = Vec::new();
                for step in 0..1500 {
                    let key = next() % KEYS;
                    // The tree grows for 100 steps, then shrinks for 100 steps.
                    let insert = if (step / 100) % 2 == 0 {
                        next() % 4 != 0
                    } else {
                        next() % 4 == 0
                    };
                    let present = live.binary_search(&key).is_ok();
                    if insert {
                        let c = rb_insert::<node, ()>(&raw mut head, nodes[key as usize]);
                        let r = idx.insert(key, key * 2);
                        assert_eq!(c.is_null(), r.is_none(), "insert {key}, step {step}");
                        if !present {
                            live.insert(live.binary_search(&key).unwrap_err(), key);
                        }
                    } else if present {
                        rb_remove::<node, ()>(&raw mut head, nodes[key as usize]);
                        assert_eq!(idx.remove(&key), Some(key * 2), "remove {key}");
                        live.remove(live.binary_search(&key).unwrap());
                    } else {
                        assert_eq!(idx.remove(&key), None, "remove {key}, not there");
                    }

                    let what = format!("seed {seed}, step {step}, key {key}");
                    let want: Vec<(u32, u32)> = rb_foreach::<node, ()>(&raw mut head)
                        .map(|n| ((*n.as_ptr()).key, (*n.as_ptr()).key * 2))
                        .collect();
                    assert_eq!(idx.iter().collect::<Vec<_>>(), want, "order, {what}");
                    assert_eq!(idx.len(), live.len(), "len, {what}");
                    let root = rb_root(&raw mut head);
                    assert_eq!(
                        idx.root().map(|e| e.0),
                        (!root.is_null()).then(|| (*root).key),
                        "root, {what}"
                    );
                    let mut want_shape = Vec::new();
                    shape(root, &mut want_shape);
                    assert_eq!(idx.shape(), want_shape, "shape, {what}");
                    idx.check();

                    // The lookups agree with the sorted keys.
                    let after = live.partition_point(|&k| k <= key);
                    assert_eq!(
                        idx.next(&key).map(|e| e.0),
                        live.get(after).copied(),
                        "next, {what}"
                    );
                    let before = live.partition_point(|&k| k < key);
                    assert_eq!(
                        idx.prev(&key).map(|e| e.0),
                        before.checked_sub(1).map(|i| live[i]),
                        "prev, {what}"
                    );
                    assert_eq!(
                        idx.get(&key),
                        live.binary_search(&key).is_ok().then_some(key * 2),
                        "get, {what}"
                    );
                    assert_eq!(idx.first().map(|e| e.0), live.first().copied());
                    assert_eq!(idx.last().map(|e| e.0), live.last().copied());
                }
                // Remove the rest from the root, as `session_destroy` does.
                while !rb_root(&raw mut head).is_null() {
                    let root = rb_root(&raw mut head);
                    let key = (*root).key;
                    assert_eq!(idx.root().map(|e| e.0), Some(key));
                    rb_remove::<node, ()>(&raw mut head, root);
                    assert_eq!(idx.remove(&key), Some(key * 2));
                    idx.check();
                }
                assert!(idx.is_empty());
                for n in nodes {
                    drop(Box::from_raw(n));
                }
            }
        }
    }

    #[test]
    fn insert_remove_keeps_red_black_rules() {
        const N: u32 = 300;
        // Fixed LCG shuffles, so insert and remove orders are mixed but repeatable.
        let order = |seed: u32| -> Vec<u32> {
            let mut v: Vec<u32> = (0..N).collect();
            let mut x = seed;
            for i in (1..v.len()).rev() {
                x = x.wrapping_mul(1103515245).wrapping_add(12345);
                v.swap(i, (x as usize >> 8) % (i + 1));
            }
            v
        };
        unsafe {
            let mut head = rb_head::<node>::rb_init();
            let nodes: Vec<*mut node> = (0..N)
                .map(|key| {
                    Box::into_raw(Box::new(node {
                        key,
                        entry: rb_entry::default(),
                    }))
                })
                .collect();
            let mut live: Vec<u32> = Vec::new();
            for k in order(1) {
                assert!(rb_insert::<node, ()>(&raw mut head, nodes[k as usize]).is_null());
                live.insert(live.binary_search(&k).unwrap_err(), k);
                check_tree(&raw mut head, &live);
            }
            for k in order(7) {
                rb_remove::<node, ()>(&raw mut head, nodes[k as usize]);
                live.remove(live.binary_search(&k).unwrap());
                check_tree(&raw mut head, &live);
            }
            for n in nodes {
                drop(Box::from_raw(n));
            }
        }
    }
}
