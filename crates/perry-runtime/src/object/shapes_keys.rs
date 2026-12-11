//! `ShapeKeys` — the key list a shape mint receives, in a sibling file.

use crate::array::ArrayHeader;

/// A shape's key list as the mint receives it: the keys array and the
/// canonical trie node its holder carries (`canonical_keys::NO_NODE` for an
/// owned list or a holder without one). The node is recorded on a minted
/// record (`ShapeRecord::keys_node`); it never enters identity, which folds
/// and compares the array word.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapeKeys {
    arr: *const ArrayHeader,
    /// The count the node names; a node is recorded only for that count.
    count: u32,
    node: u32,
}

impl ShapeKeys {
    #[inline]
    pub(crate) fn arr(self) -> *const ArrayHeader {
        self.arr
    }

    /// The trie node of the list of `count` keys of this array, if the holder
    /// carried that list's node, else `canonical_keys::NO_NODE`.
    #[inline]
    pub(crate) fn node_for(self, count: u32) -> u32 {
        if self.count == count {
            self.node
        } else {
            crate::object::canonical_keys::NO_NODE
        }
    }

    /// The trie node of the list of `count` keys of this array (CKI S2): the
    /// node its holder carried or, for a holder that brought none, the node
    /// that publishes exactly this list, found from the list's content.
    /// `NO_NODE` for an owned list. The mint records it, and it is the list's
    /// word in the exact-facts fold and its family's home, so it must not
    /// depend on the holder: every spelling of one list answers the same
    /// node. A carried node is trusted: a holder keeps its array live, and a
    /// node is freed or rewitnessed only after its array dies
    /// (`canonical_keys::CanonicalKeys`'s invariant), so the node a live
    /// holder carries still publishes its list. Debug builds check it.
    #[inline]
    pub(crate) fn resolved_node(self, count: u32) -> u32 {
        let carried = self.node_for(count);
        if carried != crate::object::canonical_keys::NO_NODE {
            debug_assert!(
                crate::object::canonical_keys::node_publishes(self.arr, count, carried),
                "a live holder carried a node that no longer publishes its list"
            );
            return carried;
        }
        // SAFETY: a mint's keys array is live with at least `count` slots.
        unsafe { crate::object::canonical_keys::published_node_of(self.arr, count) }
    }
}

impl From<*const ArrayHeader> for ShapeKeys {
    #[inline]
    fn from(arr: *const ArrayHeader) -> Self {
        ShapeKeys {
            arr,
            count: u32::MAX,
            node: crate::object::canonical_keys::NO_NODE,
        }
    }
}

impl From<*mut ArrayHeader> for ShapeKeys {
    #[inline]
    fn from(arr: *mut ArrayHeader) -> Self {
        ShapeKeys::from(arr as *const ArrayHeader)
    }
}

impl From<crate::object::canonical_keys::CanonicalKeys> for ShapeKeys {
    #[inline]
    fn from(keys: crate::object::canonical_keys::CanonicalKeys) -> Self {
        ShapeKeys {
            arr: keys.as_const_ptr(),
            count: keys.len(),
            node: keys.node(),
        }
    }
}

impl From<crate::object::ObjectKeys> for ShapeKeys {
    #[inline]
    fn from(keys: crate::object::ObjectKeys) -> Self {
        ShapeKeys {
            arr: keys.arr(),
            count: keys.count(),
            node: keys.node(),
        }
    }
}
