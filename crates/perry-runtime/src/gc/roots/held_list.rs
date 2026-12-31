//! Lists of values that name themselves to the collector, for a target whose
//! scan reads neither the runtime's locals nor its heap (wasm32).
//!
//! [`HeldList`] is the store of `HeldValues`, `PinnedValue(s)` and `HeldBuffer`
//! there. It is not a run of entries on the handle stack: a list is returned
//! out of the scope it was made in, grows while inner scopes are open and dies
//! in any order, and each of these would cut entries of a stack at the wrong
//! height. Every live list is linked into one chain per thread instead, newest
//! first, which the runtime-handle scanner walks.
//!
//! A throw runs no destructor on wasm. Each list carries its birth number, a
//! handler scope reads the next number when it is entered (`held_list_mark`),
//! and its landing pad unlinks every list born since
//! (`held_lists_restore_to`). An unlinked list is not freed: like every other
//! buffer of the frames a throw abandons it is leaked, and if an owner does
//! drop it after all, that still is right.
//!
//! The module is target-neutral and also built for the unit tests of a native
//! host, where a scan that reads no stack word stands for wasm.

use super::RuntimeRootVisitor;
use std::cell::Cell;
use std::ptr::NonNull;

struct Node {
    /// The words of a list that owns them.
    words: Vec<u64>,
    /// The words of a buffer someone else owns.
    lent: (*const u64, usize),
    born: u64,
    newer: Option<NonNull<Node>>,
    older: Option<NonNull<Node>>,
    linked: bool,
}

crate::perry_thread_local! {
    static NEWEST: Cell<Option<NonNull<Node>>> = const { Cell::new(None) };
    static BIRTHS: Cell<u64> = const { Cell::new(0) };
}

/// Words that are roots until the list is dropped. Bound to its thread: the
/// chain is the thread's, and `NonNull` is not `Send`.
pub(crate) struct HeldList(NonNull<Node>);

impl HeldList {
    fn link(words: Vec<u64>, lent: (*const u64, usize)) -> Self {
        let born = BIRTHS.with(|births| births.replace(births.get() + 1));
        let older = NEWEST.with(Cell::get);
        let node = NonNull::from(Box::leak(Box::new(Node {
            words,
            lent,
            born,
            newer: None,
            older,
            linked: true,
        })));
        if let Some(older) = older {
            // SAFETY: a linked node is alive, and no reference to it is held.
            unsafe { (*older.as_ptr()).newer = Some(node) };
        }
        NEWEST.with(|newest| newest.set(Some(node)));
        Self(node)
    }

    pub(crate) fn new() -> Self {
        Self::with_capacity(0)
    }

    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self::link(Vec::with_capacity(capacity), (std::ptr::null(), 0))
    }

    /// Name a buffer that stays its owner's. The collector reads its words
    /// when it runs.
    ///
    /// # Safety
    /// `first` names `len` initialized words that stay allocated until the
    /// list is dropped or a landing pad has unlinked it.
    pub(crate) unsafe fn over(first: *const u64, len: usize) -> Self {
        Self::link(Vec::new(), (first, len))
    }

    fn words_mut(&mut self) -> &mut Vec<u64> {
        // SAFETY: the node lives as long as `self`; the collector does not run
        // while the borrow lasts, because no method below calls into it.
        unsafe { &mut (*self.0.as_ptr()).words }
    }

    #[inline]
    pub(crate) fn push(&mut self, word: u64) {
        self.words_mut().push(word);
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<u64> {
        self.words_mut().pop()
    }

    #[inline]
    pub(crate) fn truncate(&mut self, len: usize) {
        self.words_mut().truncate(len);
    }
}

impl Default for HeldList {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for HeldList {
    type Target = [u64];

    #[inline]
    fn deref(&self) -> &[u64] {
        // SAFETY: the node lives as long as `self`; the collector only reads.
        unsafe { &(*self.0.as_ptr()).words }
    }
}

/// Take `node` out of the chain.
///
/// # Safety
/// `node` is alive.
unsafe fn unlink(node: NonNull<Node>) {
    let node = node.as_ptr();
    // SAFETY: the neighbours of a linked node are linked, so alive.
    unsafe {
        if !std::mem::replace(&mut (*node).linked, false) {
            return;
        }
        let (newer, older) = ((*node).newer.take(), (*node).older.take());
        match newer {
            Some(newer) => (*newer.as_ptr()).older = older,
            None => NEWEST.with(|newest| newest.set(older)),
        }
        if let Some(older) = older {
            (*older.as_ptr()).newer = newer;
        }
    }
}

impl Drop for HeldList {
    fn drop(&mut self) {
        // SAFETY: `link` made the node with `Box`, and this is its one owner.
        unsafe {
            unlink(self.0);
            drop(Box::from_raw(self.0.as_ptr()));
        }
    }
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
/// The birth number of the next list: what a handler scope reads on entry.
pub(crate) fn held_list_mark() -> u64 {
    BIRTHS.with(Cell::get)
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
/// Landing pad: unlink every list born since `mark` was read. Older lists
/// belong to the catching activation or to a caller of it.
pub(crate) fn held_lists_restore_to(mark: u64) {
    while let Some(node) = NEWEST.with(Cell::get) {
        // SAFETY: a linked node is alive.
        unsafe {
            if (*node.as_ptr()).born < mark {
                break;
            }
            unlink(node);
        }
    }
}

/// The scanner's visit of every linked list.
pub(super) fn visit(visitor: &mut RuntimeRootVisitor<'_>) {
    let mut next = NEWEST.with(Cell::get);
    while let Some(node) = next {
        // SAFETY: a linked node is alive, a lent buffer too (`over`), and the
        // visitor runs no code that makes, changes or drops a list.
        let node = unsafe { &*node.as_ptr() };
        for &word in &node.words {
            visitor.visit_held_word(word);
        }
        for index in 0..node.lent.1 {
            visitor.visit_held_word(unsafe { node.lent.0.add(index).read() });
        }
        next = node.older;
    }
}

#[cfg(test)]
#[path = "held_list_tests.rs"]
mod tests;
