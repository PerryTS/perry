//! SEEDLINK S3: the exact-facts fold and the per-position colour rule, ONE
//! definition the runtime's interner and the driver's seed image both call.
//! The runtime folds a record's facts with these to index it
//! (`shapes_store::facts_key_proto_with_special`); the driver folds an imaged
//! seed's facts with the same functions to write its image row
//! ([`crate::PerrySeedImageEntryV2`]), so the row's key is the key the
//! runtime would compute, by construction. Values are unchanged from the
//! runtime's former private fold.

/// No trie node: an owned (dictionary) list, or a list whose holder never
/// learned one (the runtime's `canonical_keys::NO_NODE`).
pub const NO_NODE: u32 = u32::MAX;
/// The permanent empty node, the trie root (`canonical_keys::ROOT_NODE`).
pub const ROOT_NODE: u32 = 0;

/// R-STATIC-BAND S1: the home-slot hash of a trie edge `(parent node,
/// appended-slot hash)` in the open-addressed edge index (masked by the
/// power-of-two capacity, linear probe). The driver places the band's edges
/// with it; the runtime probes with it.
#[inline]
pub const fn edge_slot_hash(parent: u32, edge_hash: u64) -> u64 {
    let x = edge_hash ^ (parent as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let x = (x ^ (x >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 29)
}
/// The edge token of a key appended to a canonical list: its attribute
/// entry, and its storage slot + 1 when the list keeps a slot permutation
/// (`mapped`). A default key of an unmapped list is 0.
#[inline]
pub const fn edge_entry(attrs: u8, slot: u32, mapped: bool) -> u64 {
    attrs as u64 | if mapped { (slot as u64 + 1) << 8 } else { 0 }
}

/// R-STATIC-BAND S3: the edge hash of a trie edge: the appended slot's hash
/// with its [`edge_entry`] folded in. A default entry (0) hashes exactly as
/// the slot alone, so every attribute-free layout keeps its edges. The
/// runtime's trie and the driver's band edges both hash with it.
#[inline]
pub const fn edge_hash_with_entry(hash: u64, entry: u64) -> u64 {
    if entry == 0 {
        hash
    } else {
        (hash ^ entry.wrapping_mul(0x9E37_79B9_7F4A_7C15)).rotate_left(29)
    }
}

/// The appended slot's own hash, taken back out of its edge hash: the inverse
/// of [`edge_hash_with_entry`] for the same `entry`.
#[inline]
pub const fn slot_hash_of_edge(edge_hash: u64, entry: u64) -> u64 {
    if entry == 0 {
        edge_hash
    } else {
        edge_hash.rotate_right(29) ^ entry.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
}

/// The per-key shape summary bits of a cumulative attribute word
/// ([`crate::canonical_key_attribute_word`]): accessor, non-writable,
/// non-enumerable, non-configurable, private, holes
/// (`key_attrs::SUMMARY_KEY_BITS`).
pub const SUMMARY_KEY_BITS: u8 = 0x3f;

/// The shape summary of a key list whose last cumulative attribute word is
/// `word` (`key_attrs::keys_summary`): the driver folds an attributed row's
/// summary with it, the runtime reads a list's summary with it.
#[inline]
pub const fn attribute_word_summary(word: u64) -> u8 {
    (word >> 8) as u8 & SUMMARY_KEY_BITS
}

/// The default [[Prototype]] identity (`shapes::PROTO_ID_DEFAULT`): answered
/// from the realm, never a word a record carries.
pub const PROTO_ID_DEFAULT: u64 = 0;
/// The tag of a class prototype identity (`shapes::PROTO_ID_CLASS`): class
/// `c`'s instances' prototype identity is `PROTO_ID_CLASS | c`.
pub const PROTO_ID_CLASS: u64 = 1 << 62;
/// The enumeration bit "some key is a canonical array index"
/// (`key_attrs::ENUM_INDEX_KEY`).
pub const ENUM_INDEX_KEY: u32 = 1 << 8;
/// The enumeration bit "some own string key may be enumerable"
/// (`key_attrs::ENUM_ANY`).
pub const ENUM_ANY: u32 = 1 << 9;
/// The enumeration bit "some key is a runtime-internal name"
/// (`key_attrs::ENUM_INTERNAL_KEY`).
pub const ENUM_INTERNAL_KEY: u32 = 1 << 10;
/// The domain tag of a list folded as its trie node.
pub const LIST_NODE_DOMAIN: u64 = 0x4c4e_4f44 << 32;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// The high bit of every 2-bit field-representation lane.
pub const LANE_HIGH: u64 = 0xAAAA_AAAA_AAAA_AAAA;
/// The SPECIAL lane (`11`): a ConstFn body or an I32 lane.
pub const LANE_SPECIAL: u64 = 0b11;
/// Colour bits a record's masks carry (`[u64; 2]`, the last bit unused).
pub const COLOUR_BITS: u32 = 127;
/// Colour slots a coloured key may name.
pub const COLOUR_SLOTS: u32 = 256;

/// One FNV step of the exact-facts fold.
#[inline(always)]
pub const fn fold(acc: u64, word: u64) -> u64 {
    (acc ^ word).wrapping_mul(FNV_PRIME)
}

/// The word a key list contributes to the exact-facts fold (CKI S2): its
/// canonical trie node under a domain tag, or an owned list's heap address.
/// Never an image address. Heap addresses are below 2^48, so the two domains
/// cannot meet. The empty list (the trie root) is 0.
#[inline(always)]
pub const fn list_identity(node: u32, keys: u64) -> u64 {
    if node == NO_NODE {
        keys
    } else if node == ROOT_NODE {
        0
    } else {
        LIST_NODE_DOMAIN | node as u64
    }
}

/// A field representation word as shape identity: the deprecated `10` state
/// folds to `01`, `11` (SPECIAL) is kept.
#[inline(always)]
pub const fn identity_with_special(rep: u64) -> u64 {
    let deprecated = rep & LANE_HIGH & !(rep << 1);
    (rep & !deprecated) | (deprecated >> 1)
}

/// The scalar facts of a shape record. The default is the empty record of the
/// default prototype.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScalarFacts {
    /// [`list_identity`] of the key list.
    pub list: u64,
    pub logical_key_count: u32,
    pub live_inline_slot_count: u32,
    pub semantic_generation: u64,
    /// `ShapeObjectKind::code()`.
    pub kind_code: u64,
    pub hole_count: u32,
    pub proto_id: u64,
    pub summary: u8,
    pub rep: u64,
}

/// The scalar half of the exact-facts fold: every fact but the ConstFn body
/// list and the brands, which the runtime folds after it (out of line) before
/// [`facts_finish`].
#[inline(always)]
pub const fn facts_fold_scalars(facts: ScalarFacts) -> u64 {
    let ScalarFacts {
        list,
        logical_key_count,
        live_inline_slot_count,
        semantic_generation,
        kind_code,
        hole_count,
        proto_id,
        summary,
        rep,
    } = facts;
    let mut h = fold(FNV_OFFSET_BASIS, list);
    h = fold(h, logical_key_count as u64);
    h = fold(h, live_inline_slot_count as u64);
    h = fold(h, semantic_generation);
    h = fold(h, hole_count as u64);
    // The discriminant, not a class bit: every kind folds apart.
    h = fold(h, kind_code);
    h = fold(h, proto_id);
    // Folded only when nonzero: an attribute-free shape keeps its old key.
    if summary != 0 {
        h = fold(h, 0x5_0000 | summary as u64);
    }
    // The same rule for the field representation (an all-`Any` shape keeps
    // its key); the deprecated state is not identity.
    let rep = identity_with_special(rep);
    if rep != 0 {
        h = fold(h, 0x6_0000);
        h = fold(h, rep);
    }
    h
}

/// The defining module and the seed unit both name this exact linker symbol.
/// Module-local metadata ordinals alone cannot distinguish different modules.
pub fn info_shape_key(symbol: &str) -> u32 {
    symbol.bytes().fold(0x811c9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x01000193)
    })
}

/// Nonempty body list in ascending slot order.
pub fn facts_fold_constfn(h: u64, bodies: impl Iterator<Item = (u32, u64)>) -> u64 {
    bodies.fold(fold(h, 0x0743_464e), |h, (slot, key)| {
        fold(fold(h, u64::from(slot)), key)
    })
}

/// The final avalanche of the exact-facts fold: FNV keeps most of its entropy
/// in the high bits and hashbrown's probe sequence starts from the low bits.
#[inline(always)]
pub const fn facts_finish(h: u64) -> u64 {
    h ^ (h >> 32)
}

/// Integrity is exact shape identity; an integrity-free key is unchanged.
#[inline]
pub const fn integrity_facts_key(facts: u64, flags: u16) -> u64 {
    if flags == 0 {
        facts
    } else {
        (facts ^ (0x494e_5445_4752_0000 | flags as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }
}

/// A key position, for a key the agent coloured `(bit, slot)` that no later
/// position repeats.
#[derive(Clone, Copy, Debug)]
pub struct KeyPosition {
    pub bit: u32,
    pub slot: u32,
    /// The key's storage slot.
    pub storage: u32,
    /// The record's live inline slot count.
    pub inline: u32,
    /// The 2-bit lane of `storage`.
    pub lane: u64,
    /// Its SPECIAL lane is a ConstFn body.
    pub lane_constfn: bool,
    /// The key is no accessor and not private.
    pub data: bool,
    /// The key is not non-writable.
    pub writable: bool,
    /// The record admits stores by shape: an ordinary layout with no integrity
    /// level.
    pub store_layout: bool,
}

/// The colour rule of one key position (object model step 5, case 2c):
/// `(read, store)`, whether the record's colour mask and colour store mask
/// carry the key's `bit`.
#[inline(always)]
pub const fn colour_position(position: KeyPosition) -> (bool, bool) {
    let KeyPosition {
        bit,
        slot,
        storage,
        inline,
        lane,
        lane_constfn,
        data,
        writable,
        store_layout,
    } = position;
    // The colour names the key stored at the colour slot inline.
    if bit >= COLOUR_BITS || slot >= COLOUR_SLOTS || storage != slot || storage >= inline || !data {
        return (false, false);
    }
    // An I32 lane's word is no JS value: a 2c arm never reads it.
    if lane == LANE_SPECIAL && !lane_constfn {
        return (false, false);
    }
    (true, store_layout && writable && lane != LANE_SPECIAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_position_truth_table() {
        // A data key at its slot, inline, Any lane.
        let key = KeyPosition {
            bit: 3,
            slot: 2,
            storage: 2,
            inline: 4,
            lane: 0,
            lane_constfn: false,
            data: true,
            writable: true,
            store_layout: true,
        };
        let special = KeyPosition {
            lane: LANE_SPECIAL,
            ..key
        };
        for (position, want) in [
            (key, (true, true)),
            // Not stored by shape: read only.
            (
                KeyPosition {
                    store_layout: false,
                    ..key
                },
                (true, false),
            ),
            (
                KeyPosition {
                    writable: false,
                    ..key
                },
                (true, false),
            ),
            // F64 lane: read and store.
            (KeyPosition { lane: 0b01, ..key }, (true, true)),
            // ConstFn lane: read, no store.
            (
                KeyPosition {
                    lane_constfn: true,
                    ..special
                },
                (true, false),
            ),
            // I32 lane: nothing.
            (special, (false, false)),
            // Wrong slot, spilled, accessor/private, bit or slot out of range.
            (KeyPosition { storage: 1, ..key }, (false, false)),
            (
                KeyPosition {
                    slot: 4,
                    storage: 4,
                    ..key
                },
                (false, false),
            ),
            (KeyPosition { data: false, ..key }, (false, false)),
            (KeyPosition { bit: 127, ..key }, (false, false)),
            (
                KeyPosition {
                    slot: 256,
                    storage: 256,
                    inline: 300,
                    ..key
                },
                (false, false),
            ),
        ] {
            assert_eq!(colour_position(position), want, "{position:?}");
        }
    }

    #[test]
    fn list_identity_domains() {
        assert_eq!(list_identity(NO_NODE, 0x1234), 0x1234);
        assert_eq!(list_identity(ROOT_NODE, 0x1234), 0);
        assert_eq!(list_identity(7, 0x1234), LIST_NODE_DOMAIN | 7);
    }

    #[test]
    fn identity_with_special_folds_deprecated_only() {
        assert_eq!(identity_with_special(0b10), 0b01);
        assert_eq!(identity_with_special(0b11), 0b11);
        assert_eq!(identity_with_special(0b01), 0b01);
        assert_eq!(identity_with_special(0b10_00), 0b01_00);
    }
}
