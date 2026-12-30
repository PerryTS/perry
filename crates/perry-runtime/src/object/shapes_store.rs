//! Storage for the agent-local shape descriptor table (#9706).
//!
//! Two structures, both owned by [`super::ShapeTable`]:
//!
//! * [`ShapeSlab`] — the by-id store. A ShapeId is a process-global monotonic
//!   counter (`SHAPE_ID_BASE + n`), so `n` indexes a chunked slab directly: no
//!   hash, no per-record heap allocation, and a record address that never
//!   moves for the record's lifetime — the property the collector relies on
//!   when it enumerates a descriptor's `keys` word as a rewritable slot
//!   (#8112) and retains that address across budgeted resumptions. Chunks
//!   (32 records) hang off a two-level page directory, are allocated lazily
//!   (a worker's ids interleave with the main thread's), and an all-dead chunk
//!   is released by [`ShapeSlab::release_empty_chunks`] at the same cadence as
//!   the reverse-index shrink (once per major collection).
//!
//! * [`IdList`] — the value of the per-keys-address family index
//!   (`ShapeTableInner::families`). One entry per keys array names every
//!   descriptor id currently indexed under that address. Exact-facts interning
//!   does not walk it: it scans the `by_facts` bucket. A family is small by
//!   construction — a SHARED keys array is immutable, so its descriptors differ only in the
//!   birth bound or a semantic generation, and an OWNED array retires its growth history
//!   eagerly (`retire_owned_shape_siblings`).

use super::{
    EXOTIC_SHAPE_ID_BASE, SHAPE_ID_BASE, SITE_SHAPE_ID_END, ShapeDescriptor, ShapeObjectKind,
};
use crate::codegen_abi::{LayoutRow, LayoutWord, PublishedShape, ShapeId};
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;
use std::cell::UnsafeCell;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PublishError {
    Capacity,
    Commit,
    InvalidWord,
    IdentityConflict,
    RowConflict,
}

#[path = "shapes_store/extras.rs"]
mod extras;
#[path = "key_add_edge.rs"]
pub(crate) mod key_add_edge;
pub(super) use extras::ShapeExtras;
pub(crate) use extras::{SpreadKeys, SpreadNames, SpreadStep, SpreadTarget};

pub(crate) use perry_abi::shape_record::ConstFnSlotInfo;
use perry_abi::shape_record::IMAGE_EXTRAS;
const _: () = assert!(std::mem::align_of::<ShapeExtras>() >= 4);
// Birth/store facts and weak integrity edges share the same record extension.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<ShapeExtras>() == 96);

/// A brand list is strictly ascending: sorted with no duplicate, so equal
/// sets are equal slices.
pub(crate) fn brands_are_sorted(brands: &[u64]) -> bool {
    brands.windows(2).all(|pair| pair[0] < pair[1])
}

/// The exact word-0 mask of a sorted body list (the ConstFn bodies at slots
/// 0..32; the `rep` word's SPECIAL lanes), or `None` for a duplicate, absent
/// body, or slot at or past the shape's live inline bound. A body at slot >=
/// 32 has no bit in the mask: its lane is the list entry itself
/// (`ShapeRecord::lane_is_constfn`), so the list is the one source of truth.
pub(crate) fn constfn_mask(infos: &[ConstFnSlotInfo], live_inline: u32) -> Option<u32> {
    let mut mask = 0u32;
    let mut previous = None;
    for entry in infos {
        if entry.slot >= live_inline
            || entry.info == 0
            || previous.is_some_and(|slot| entry.slot <= slot)
        {
            return None;
        }
        if entry.slot < crate::object::field_rep::REP_SLOTS {
            mask |= 1 << entry.slot;
        }
        previous = Some(entry.slot);
    }
    Some(mask)
}

/// Is `slot` (>= 32) named by the sorted body list? Out of line: no hot path
/// reaches it, and it keeps every accessor of the three record views small.
#[inline(never)]
#[optimize(size)]
pub(crate) fn tail_constfn_slot(infos: &[ConstFnSlotInfo], slot: u32) -> bool {
    infos
        .binary_search_by_key(&slot, |entry| entry.slot)
        .is_ok()
}

/// Does the sorted body list reach a slot >= 32?
#[inline(never)]
#[optimize(size)]
pub(crate) fn has_tail_infos(infos: &[ConstFnSlotInfo]) -> bool {
    infos
        .last()
        .is_some_and(|entry| entry.slot >= crate::object::field_rep::REP_SLOTS)
}

/// Lane words past word 0 a body list needs: the learned-deprecation words
/// of `ShapeExtras::tail_to_any`.
pub(crate) fn tail_words(infos: &[ConstFnSlotInfo]) -> usize {
    infos.last().map_or(0, |entry| {
        perry_abi::shape_record::constfn_tail_words(entry.slot)
    })
}

pub(super) const RECORD_FLAG_PRESENT: u8 = 1 << 0;
pub(super) const RECORD_FLAG_FACTS_INDEXED: u8 = 1 << 1;
pub(super) const RECORD_FLAG_OLD_CARRIER: u8 = 1 << 2;
pub(super) const RECORD_FLAG_OLD_CARRIER_SEEN: u8 = 1 << 3;
pub(super) const RECORD_FLAG_CACHE_CARRIER: u8 = 1 << 4;
// Bit 5 was `RECORD_FLAG_KIND_CLASS` until the object kind became a 2-bit
// field in `flags_and_kind` (#10868), a flag byte having no room for a third
// value.
/// #10905: a keyless birth shape an allocation consulted during the current
/// full-collection epoch (`shapes_birth_width`). Keeps the record, and so the
/// width it learned, through the next synchronous full prune; the epoch
/// rotation clears it.
pub(super) const RECORD_FLAG_BIRTH_OWNER: u8 = 1 << 5;
pub(super) const RECORD_FLAG_CARRIED_SEEN: u8 = 1 << 6;
pub(super) const RECORD_FLAG_EXTERNAL_CARRIER: u8 = 1 << 7;

#[path = "shapes_store/flat.rs"]
mod flat;
#[path = "shapes_store/kind.rs"]
mod kind;

/// The table-owned record of one ShapeId. `keys` is first and 8-aligned: it
/// is the word the collector marks through and rewrites in place.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShapeRecord {
    /// Raw ArrayHeader address in Perry's fixed-width heap-word ABI (0 for a
    /// keyless shape).
    pub(super) keys: u64,
    pub(super) semantic_generation: u64,
    /// The receiver's [[Prototype]] identity (`shapes::object_proto_id`). An
    /// identity fact like every other field here: two objects share a ShapeId
    /// only if they share their prototype, so anything a site learns about a
    /// ShapeId's inherited behaviour is keyed by the shape itself.
    pub(super) proto_id: u64,
    pub(super) logical_key_count: u32,
    pub(super) live_inline_slot_count: u32,
    pub(super) hole_count: u32,
    /// Low 8 bits: the `RECORD_FLAG_*` set. Bits 8-11 and 22: `ShapeObjectKind`
    /// (code bits 0-3 and 4, `record_kind_bits`).
    /// Bits 12-14 and 30: births a keyless birth shape served while tracking its
    /// width (#10905). Bit 15: a weak-collection brand; bit 31 distinguishes WeakSet.
    /// Bit 23: immutable integrity facts are present in the cold extension.
    /// attribute SUMMARY bits 16-21 (`key_attrs::SUMMARY_*`), an identity fact.
    /// Bits 24-29: the inline width a keyless birth shape's descendants grow
    /// to (#10905), stored minus one. The two #10905 fields are learned facts of the record,
    /// never identity.
    ///
    /// This word replaces the old `flags: u8` plus `_pad: [u8; 3]`. It is the
    /// same four bytes in the same place, so the record stays 32 bytes and
    /// 8-aligned (asserted below) and the slab geometry is unchanged — the
    /// kind field is free, it lives in padding that was already paid for.
    flags_and_kind: u32,
    /// POSBOUND: how many leading key positions ARE inline slots of every
    /// receiver carrying this shape — `min(logical_key_count,
    /// live_inline_slot_count)` when the shape answers by position
    /// ([`Self::positional_by_facts`]), 0 otherwise. A function of the
    /// record's facts, rewritten by [`Self::refresh_positional`] wherever an
    /// input changes, read by [`Self::position_bound`].
    ///
    /// ONE field so the megamorphic read confirm (`js_object_read_confirm`)
    /// answers "is the guess a position of this shape" with one compare —
    /// `guess < position_bound` — instead of a flag test and a `min`.
    /// Offsets: bound 40, special mask 44, rep 48, extras 56, prototype cell 64.
    position_bound: u32,
    /// For a `REP_SPECIAL` lane, one means ConstFn and zero reserves the
    /// NoPointer interpretation for P5. This uses the padding at 44; with no special lanes it
    /// is zero and shape identity is unaffected.
    special_constfn_mask: u32,
    /// Charter step 5: the per-slot field representation, two bits per inline
    /// slot 0..32 (`field_rep`). An identity fact under
    /// `field_rep::identity`, folded into the
    /// facts key only when nonzero.
    pub(super) rep: u64,
    /// Zero, an odd scalar rollback parent, or a ShapeExtras pointer
    /// with the IMAGE_EXTRAS bit set for image-owned storage.
    /// Fixed width keeps the slab layout identical on ILP32/LP64.
    extras: u64,
    /// Borrowed stable identity-word address; zero for DEFAULT/null/per-object.
    /// GC rewrites the word, not this derived address; no new identity fact.
    pub(super) proto_cell: u64,
    /// Low byte: element properties described by this immutable key
    /// prefix: 0 plain, 1 indexed/length descriptors, 2 a per-object mutable
    /// key list. Bits 8-31: the canonical trie node of `keys` plus one, 0 for
    /// none (an owned list, no keys, or a holder that never learned it). The
    /// node is the list's identity in this agent (CKI S1), carried here so
    /// a receiver's keys reach the trie with no address lookup; it is a fact
    /// of the key list, never of shape identity (`facts_match` compares the
    /// `keys` word). Offset 72; codegen never reads it.
    keys_node_and_element_kind: u32,
    /// The class family layout (its ShapeId, `layout_desc`) this record is a
    /// class evaluation's copy of: the family's keys, slots, holes, kind,
    /// attributes and lanes at the identity `MIXED | class | serial` naming
    /// that evaluation's prototype (`shapes::shape_is_evaluation_layout_of`),
    /// or 0. Written once, by the prototype transition that reached the
    /// record from the family layout, after checking those facts; a function
    /// of the two records' immutable facts, never identity. Offset 76, in
    /// what was the high half of `element_kind`. Low 23 bits
    /// ([`FAMILY_DESC_INDEX_MASK`], read through
    /// [`ShapeRecord::family_desc_index_plus_one`]); bit 23 is the key
    /// prefix's symbol-absence proof (`RECORD_KEYS_NO_SYMBOLS`, derived, not
    /// identity); the top 8 bits are the
    /// record's ENUM facts byte ([`ShapeRecord::enum_facts`], DYNP2 step 3),
    /// derived when the record is minted (`refresh_enum_facts`).
    pub(super) family_and_enum: u32,
    /// The key index of this record's key list for the unknown-receiver
    /// probe (`object/layout_probe.rs`): 0 until the first probe derives it
    /// from the record's immutable key list, then `PROBE_*` bits plus the
    /// address of an owned position table (0 for a list short enough to
    /// scan). A function of the list alone; never invalidated, released with
    /// the record. Offset 80.
    pub(crate) probe: u64,
    /// The coloured keys this record's receivers hold as inline data at
    /// their colour slot (OBJECT_MODEL §3.7 case 2c; bit = the key's colour
    /// bit, `perry-codegen` `layout_families`). Derived with `probe`; a read
    /// site of a coloured key tests its bit and loads the slot. Offset 88.
    pub(crate) colour_mask: [u64; 2],
    /// The coloured keys a store may write at their colour slot: the read
    /// bit, plus a writable `Any`- or `F64`-lane key of a store-admitted
    /// layout with no integrity level (never a `Special` lane). A store into
    /// an `F64` lane must be a plain double: the site tests the lane (`rep`,
    /// offset 48) unless it is. Offset 104.
    pub(crate) colour_store_mask: [u64; 2],
    pub(crate) shape_id: ShapeId,
    pub(crate) layout_word: LayoutWord,
}

// Bit 22 is the kind's code bit 4 (`RECORD_KIND_HIGH`). The symbol-absence
// fact that lived here is bit 23 of `family_and_enum` (`RECORD_KEYS_NO_SYMBOLS`).
/// Immutable integrity exists only in the record-owned cold extension.
const RECORD_HAS_INTEGRITY: u32 = 1 << 23;
const RECORD_WEAK_COLLECTION: u32 = 1 << 15;
const RECORD_WEAK_SET: u32 = 1 << 31;
const RECORD_KIND_SHIFT: u32 = 8;
/// The kind's code bits 0-3 (bits 8-11 of the word).
const RECORD_KIND_LOW_MASK: u32 = 0xF << RECORD_KIND_SHIFT;
/// The kind's code bit 4 (bit 22 of the word): the codes past the shared 0-15,
/// which an embedder appends (perry-abi `define_shape_object_kind!` `extra`).
/// The field is split like the birth count (bits 12-14 and 30); every test of
/// the kind is still one masked compare on the word.
const RECORD_KIND_HIGH: u32 = 1 << 22;
const RECORD_KIND_HIGH_SHIFT: u32 = 22 - 4;
/// The largest kind code this build stores (`ShapeObjectKind::code`).
#[cfg(not(feature = "native-host-objects"))]
const RECORD_KIND_MAX_CODE: u32 = 15;
/// `ShapeObjectKind::NativeHost` (16) follows the shared codes.
#[cfg(feature = "native-host-objects")]
const RECORD_KIND_MAX_CODE: u32 = 16;
const _: () = assert!(RECORD_KIND_MAX_CODE <= 31);
/// The kind field. Bit 22 is part of it only in a build with a code past 15,
/// so a build without embedder kinds tests and decodes exactly bits 8-11.
const RECORD_KIND_MASK: u32 = RECORD_KIND_LOW_MASK
    | if RECORD_KIND_MAX_CODE > 15 {
        RECORD_KIND_HIGH
    } else {
        0
    };
/// `kind_codes_round_trip` pins the encoding independently of record width.
#[inline(always)]
const fn record_kind_bits(code: u32) -> u32 {
    ((code & 0xF) << RECORD_KIND_SHIFT) | ((code & 0x10) << RECORD_KIND_HIGH_SHIFT)
}
/// The kind code stored in `word` (inverse of [`record_kind_bits`]).
#[inline(always)]
const fn record_kind_code(word: u32) -> u32 {
    let low = (word & RECORD_KIND_LOW_MASK) >> RECORD_KIND_SHIFT;
    if RECORD_KIND_MAX_CODE > 15 {
        low | ((word & RECORD_KIND_HIGH) >> RECORD_KIND_HIGH_SHIFT)
    } else {
        low
    }
}
const _: () = assert!(record_kind_bits(RECORD_KIND_MAX_CODE) & !RECORD_KIND_MASK == 0);
const _: () =
    assert!(record_kind_code(record_kind_bits(RECORD_KIND_MAX_CODE)) == RECORD_KIND_MAX_CODE);
/// Charter step 3: the summary of the attributes the shape's keys carry —
/// what the chain store check and every per-key reader ask FIRST, so a shape
/// whose keys are all default answers without touching its keys. Derived
/// from `(keys, logical_key_count)` for a shape that publishes keys, which is
/// why folding it into identity costs no precision; a dictionary receiver's
/// shape publishes no keys and carries its private list's conservative
/// summary here instead.
const RECORD_SUMMARY_SHIFT: u32 = 16;
const RECORD_SUMMARY_MASK: u32 = 0x3F << RECORD_SUMMARY_SHIFT;
const _: () = assert!(crate::object::key_attrs::SUMMARY_KEY_BITS == 0x3F);
const _: () = assert!(RECORD_KIND_MASK & RECORD_SUMMARY_MASK == 0);
const _: () = assert!(RECORD_KIND_MASK & 0xFF == 0);

/// #10905: births served while tracking, low bits 12-14 and high bit 30.
/// This count is decoded while tracking a keyless birth shape; move its
/// high bit rather than making every shape-kind decode merge two fields.
const RECORD_BIRTHS_SHIFT: u32 = 12;
const RECORD_BIRTHS_HIGH: u32 = 1 << 30;
const RECORD_BIRTHS_MASK: u32 = (7 << RECORD_BIRTHS_SHIFT) | RECORD_BIRTHS_HIGH;
const RECORD_BIRTHS_MAX: u32 = 15;
/// #10905 (`shapes_birth_width`): the learned descendant width, bits 24-29
/// (maximum 64), stored minus one: a learned width is always above the
/// inline floor, so 0 still reads as "nothing learned".
const RECORD_WIDTH_SHIFT: u32 = 24;
const RECORD_WIDTH_MASK: u32 = 0x3F << RECORD_WIDTH_SHIFT;
const _: () = assert!(
    super::shapes_birth_width::LEARNED_WIDTH_MAX <= (RECORD_WIDTH_MASK >> RECORD_WIDTH_SHIFT) + 1
);
const _: () = assert!(crate::object::INLINE_SLOT_FLOOR >= 1);
// The fields of `flags_and_kind` are pairwise disjoint.
const _: () = {
    let fields = [
        0xFF,
        RECORD_KIND_LOW_MASK,
        RECORD_BIRTHS_MASK,
        RECORD_WEAK_COLLECTION,
        RECORD_WEAK_SET,
        RECORD_KIND_HIGH,
        RECORD_HAS_INTEGRITY,
        RECORD_SUMMARY_MASK,
        RECORD_WIDTH_MASK,
    ];
    let mut i = 0;
    while i < fields.len() {
        let mut j = i + 1;
        while j < fields.len() {
            assert!(fields[i] & fields[j] == 0);
            j += 1;
        }
        i += 1;
    }
};
const _: () = assert!(super::shapes_birth_width::TRACKING_BIRTHS <= RECORD_BIRTHS_MAX);

// R-ROW-IMAGE: the record's layout is the shared
// `perry_abi::shape_record::PerryShapeRecordV1` (the driver writes image rows
// of it): every field at the same offset, the same size and alignment, so a
// record and its image row are the same bytes.
const _: () = {
    use perry_abi::shape_record::PerryShapeRecordV1 as Abi;
    use std::mem::{align_of, offset_of, size_of};
    assert!(size_of::<ShapeRecord>() == size_of::<Abi>());
    assert!(align_of::<ShapeRecord>() == align_of::<Abi>());
    assert!(offset_of!(ShapeRecord, keys) == offset_of!(Abi, keys));
    assert!(offset_of!(ShapeRecord, semantic_generation) == offset_of!(Abi, semantic_generation));
    assert!(offset_of!(ShapeRecord, proto_id) == offset_of!(Abi, proto_id));
    assert!(offset_of!(ShapeRecord, logical_key_count) == offset_of!(Abi, logical_key_count));
    assert!(
        offset_of!(ShapeRecord, live_inline_slot_count) == offset_of!(Abi, live_inline_slot_count)
    );
    assert!(offset_of!(ShapeRecord, hole_count) == offset_of!(Abi, hole_count));
    assert!(offset_of!(ShapeRecord, flags_and_kind) == offset_of!(Abi, flags_and_kind));
    assert!(offset_of!(ShapeRecord, position_bound) == offset_of!(Abi, position_bound));
    assert!(offset_of!(ShapeRecord, special_constfn_mask) == offset_of!(Abi, special_constfn_mask));
    assert!(offset_of!(ShapeRecord, rep) == offset_of!(Abi, rep));
    assert!(offset_of!(ShapeRecord, extras) == offset_of!(Abi, extras));
    assert!(offset_of!(ShapeRecord, proto_cell) == offset_of!(Abi, proto_cell));
    assert!(
        offset_of!(ShapeRecord, keys_node_and_element_kind)
            == offset_of!(Abi, keys_node_and_element_kind)
    );
    assert!(offset_of!(ShapeRecord, family_and_enum) == offset_of!(Abi, family_and_enum));
    assert!(offset_of!(ShapeRecord, probe) == offset_of!(Abi, probe));
    assert!(offset_of!(ShapeRecord, colour_mask) == offset_of!(Abi, colour_mask));
    assert!(offset_of!(ShapeRecord, colour_store_mask) == offset_of!(Abi, colour_store_mask));
    assert!(offset_of!(ShapeRecord, shape_id) == offset_of!(Abi, shape_id));
    assert!(offset_of!(ShapeRecord, layout_word) == offset_of!(Abi, layout_word));
};

impl ShapeRecord {
    /// The record an image row of the shared layout holds (the same bytes).
    #[inline(always)]
    pub(crate) const fn from_abi(row: perry_abi::shape_record::PerryShapeRecordV1) -> ShapeRecord {
        // SAFETY: the two types have one layout (asserted above), and every
        // field is a plain integer.
        unsafe { std::mem::transmute(row) }
    }
}

const _: () = assert!(std::mem::size_of::<ShapeRecord>() == crate::codegen_abi::SHAPE_RECORD_SIZE);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, probe) == 80);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, family_and_enum) == 76);

/// The family descriptor index (plus one) in `family_and_enum`: the low 23
/// bits. The descriptor section of one program is far below 2^23 entries;
/// the setter asserts it.
pub(crate) const FAMILY_DESC_INDEX_MASK: u32 = (1 << 23) - 1;
/// Bit 23 of `family_and_enum`: the immutable key prefix proves symbol
/// absence. Derived once from the prefix on slab publication, beside the ENUM
/// facts byte; owned mutable lists carry no absence proof. Not shape identity.
const RECORD_KEYS_NO_SYMBOLS: u32 = 1 << 23;
const _: () = assert!(RECORD_KEYS_NO_SYMBOLS & FAMILY_DESC_INDEX_MASK == 0);
const _: () = assert!(RECORD_KEYS_NO_SYMBOLS >> ENUM_FACTS_SHIFT == 0);
const ENUM_FACTS_SHIFT: u32 = 24;

/// ENUM facts byte (DYNP2 step 3, R1): derived from the record's immutable
/// key prefix when the record is minted (`refresh_enum_facts`), never on a
/// read; a mutation that changes an input publishes a new record with its
/// own byte.
///
/// The record's key list `K0[0..n]` is its own string key sequence in place:
/// an ordinary layout kind, an immutable key prefix of `0 < n < 2^28` keys
/// (the for-in loop fact's `n` field, `ordinary_keys::FACT_N_LIMIT`),
/// no private, index-like, runtime-internal or symbol key.
pub(crate) const EF_KEYS: u8 = 0x01;
/// No key of the prefix is non-enumerable (`SUMMARY_NON_ENUMERABLE` clear).
pub(crate) const EF_ALL_ENUM: u8 = 0x02;
/// No key of the prefix is optional (`SUMMARY_HOLES` clear): every key is
/// present on every receiver of the record.
pub(crate) const EF_NO_HOLES: u8 = 0x04;
/// With [`EF_KEYS`]: key position `p < n` is storage slot `p` (no key keeps
/// its own storage slot in the attribute words) and `n` is at most the
/// record's live inline slot count.
pub(crate) const EF_SLOTS: u8 = 0x08;
/// With [`EF_KEYS`] and [`EF_SLOTS`]: the list is TRAILING (R-HOLES-TRAIL,
/// object model §3.2): it has optional keys, every required key precedes
/// every optional one, no key is an accessor and no position is a
/// tombstone. Every object on such a record keeps its present optional keys
/// a prefix of the optional positions, so the fill of absent position `p` is
/// in order iff `p` is 0 or slot `p - 1` is not the hole
/// (`layout_desc::fill_out_of_order`).
pub(crate) const EF_TRAIL: u8 = 0x10;
/// `K0[0..n]` is the own enumerable key sequence verbatim.
pub(crate) const EF_PLAIN: u8 = EF_KEYS | EF_ALL_ENUM | EF_NO_HOLES;
impl super::ShapeRecordRef {
    /// The record's ENUM facts byte (`EF_*`, DYNP2 step 3): derived when it
    /// was minted.
    #[inline(always)]
    pub(crate) fn enum_facts(self) -> u8 {
        // SAFETY: a live slab record (type docs).
        unsafe { (*self.0.as_ptr()).enum_facts() }
    }
}
const _: () = assert!(
    std::mem::offset_of!(ShapeRecord, colour_mask) == crate::codegen_abi::SHAPE_RECORD_COLOUR_MASK
);
const _: () = assert!(
    std::mem::offset_of!(ShapeRecord, colour_store_mask)
        == crate::codegen_abi::SHAPE_RECORD_COLOUR_STORE_MASK
);
const _: () =
    assert!(std::mem::offset_of!(ShapeRecord, rep) == crate::codegen_abi::SHAPE_RECORD_REP);
const _: () = assert!(crate::object::field_rep::REP_SLOTS == crate::codegen_abi::SHAPE_REP_SLOTS);
const _: () = assert!(std::mem::align_of::<ShapeRecord>() == 8);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, position_bound) == 40);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, special_constfn_mask) == 44);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, rep) == 48);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, extras) == 56);
const _: () = assert!(std::mem::offset_of!(ShapeRecord, proto_cell) == 64);

/// R-LEAF-NO-SCAN: for `n` live inline slots (`n <= 32`), the low bit of each
/// of the `n` two-bit `rep` lanes. A lane is non-pointer iff either of its
/// bits is set (`field_rep::non_pointer_slot_bits`), so `n` lanes are all
/// non-pointer iff `rep | rep >> 1` covers `LEAF_LANES[n]`. A constant of the
/// lane encoding, indexed by the record's own slot count.
const LEAF_LANES: [u64; 33] = {
    let mut masks = [0u64; 33];
    let mut n = 1;
    while n <= 32 {
        masks[n] = (masks[n - 1] << 2) | 1;
        n += 1;
    }
    masks
};
const _: () = assert!(LEAF_LANES[32] == 0x5555_5555_5555_5555);
const _: () = assert!(crate::object::field_rep::REP_SLOTS as usize + 1 == LEAF_LANES.len());

impl ShapeRecord {
    /// R-LEAF-NO-SCAN (MINORCOST1 S1), the record's half: would a copying
    /// minor's scan of a receiver carrying this record visit no slot and make
    /// no note? True iff
    /// * every one of its `n <= 32` live inline lanes is non-pointer and no
    ///   lane is a ConstFn (the payload selection is pointer-free);
    /// * it names no evaluation holder (`extras` is 0 or a tagged rollback
    ///   parent: no boxed brands);
    /// * its keys edge is rooted by the shape table for this minor and the
    ///   old-carrier note would change nothing. A copy that stays young
    ///   (`copy_young`: the scan makes no note for a nursery receiver) needs
    ///   only the gate of the minor's table root, `OLD_CARRIER || cache_carrier`
    ///   (`family_has_root_carrier`); every other receiver needs the note to
    ///   be a no-op, both old-carrier flags set
    ///   (`old_generation_carrier_already_noted`), which also roots the keys.
    ///
    /// The header and meta conditions are the collector's half
    /// (`gc::copying_parent_facts::object_is_minor_leaf`).
    #[inline(always)]
    pub(crate) fn holds_no_minor_edge(&self, copy_young: bool) -> bool {
        let Some(&lanes) = LEAF_LANES.get(self.live_inline_slot_count as usize) else {
            return false;
        };
        #[cfg(test)]
        let lanes = leaf_sabotage::lanes(lanes);
        const NOTED: u8 = RECORD_FLAG_OLD_CARRIER | RECORD_FLAG_OLD_CARRIER_SEEN;
        const ROOTED: u8 =
            RECORD_FLAG_OLD_CARRIER | RECORD_FLAG_CACHE_CARRIER | RECORD_FLAG_EXTERNAL_CARRIER;
        let flags = self.flags();
        let rooted = if copy_young {
            flags & ROOTED != 0
        } else {
            flags & NOTED == NOTED
        };
        #[cfg(test)]
        let rooted = rooted || leaf_sabotage::claims_rooted();
        (self.rep | self.rep >> 1) & lanes == lanes
            && self.special_constfn_mask == 0
            && (self.extras == 0 || self.extras & 1 != 0)
            && rooted
    }

    /// The class family descriptor index plus one (see `family_and_enum`).
    #[inline(always)]
    pub(crate) fn family_desc_index_plus_one(&self) -> u32 {
        self.family_and_enum & FAMILY_DESC_INDEX_MASK
    }

    /// Write the family descriptor index plus one; the ENUM facts byte is
    /// kept.
    #[inline]
    pub(crate) fn set_family_desc_index_plus_one(&mut self, value: u32) {
        assert!(
            value <= FAMILY_DESC_INDEX_MASK,
            "family descriptor index out of range"
        );
        self.family_and_enum = (self.family_and_enum & !FAMILY_DESC_INDEX_MASK) | value;
    }

    /// The ENUM facts byte (`EF_*`).
    #[inline(always)]
    pub(crate) fn enum_facts(&self) -> u8 {
        (self.family_and_enum >> ENUM_FACTS_SHIFT) as u8
    }

    #[inline]
    pub(super) fn set_enum_facts(&mut self, facts: u8) {
        self.family_and_enum = (self.family_and_enum
            & (FAMILY_DESC_INDEX_MASK | RECORD_KEYS_NO_SYMBOLS))
            | (u32::from(facts) << ENUM_FACTS_SHIFT);
    }

    pub(super) const EMPTY: ShapeRecord =
        ShapeRecord::from_abi(perry_abi::shape_record::PerryShapeRecordV1::EMPTY);

    #[inline]
    pub(super) fn present(&self) -> bool {
        self.flags() & RECORD_FLAG_PRESENT != 0
    }

    /// The `RECORD_FLAG_*` byte. Storage state only, never identity.
    #[inline]
    pub(super) fn flags(&self) -> u8 {
        (self.flags_and_kind & 0xFF) as u8
    }

    #[inline]
    pub(super) fn has(&self, flag: u8) -> bool {
        self.flags() & flag != 0
    }

    #[inline]
    pub(super) fn set(&mut self, flag: u8, on: bool) {
        if on {
            self.flags_and_kind |= u32::from(flag);
        } else {
            self.flags_and_kind &= !u32::from(flag);
        }
    }

    /// A runtime table or process-lifetime generated-code global may reinstall
    /// this id even while no object currently carries it.
    #[inline]
    pub(super) fn cache_carrier(&self) -> bool {
        self.has(RECORD_FLAG_CACHE_CARRIER | RECORD_FLAG_EXTERNAL_CARRIER)
    }

    /// Survives the uncarried prune after a full trace: carried this trace,
    /// a keyless birth owner, or armed by a cache or external owner.
    #[inline]
    pub(super) fn survives_full_trace(&self) -> bool {
        self.has(RECORD_FLAG_CARRIED_SEEN | RECORD_FLAG_BIRTH_OWNER) || self.cache_carrier()
    }

    /// The attribute summary byte (see [`RECORD_SUMMARY_SHIFT`]).
    #[inline]
    pub(super) fn summary(&self) -> u8 {
        ((self.flags_and_kind & RECORD_SUMMARY_MASK) >> RECORD_SUMMARY_SHIFT) as u8
    }

    /// The same record carrying attribute summary `summary`.
    #[inline(always)]
    pub(super) fn with_summary(mut self, summary: u8) -> ShapeRecord {
        debug_assert_eq!(summary & !crate::object::key_attrs::SUMMARY_KEY_BITS, 0);
        self.flags_and_kind = (self.flags_and_kind & !RECORD_SUMMARY_MASK)
            | ((u32::from(summary) << RECORD_SUMMARY_SHIFT) & RECORD_SUMMARY_MASK);
        // The summary is an input of the positional bit (an accessor key).
        self.refresh_positional();
        self
    }

    /// The inline width this keyless birth shape's descendants grow to
    /// (#10905), or 0 when nothing was learned.
    #[inline]
    pub(super) fn descendant_width(&self) -> u32 {
        match (self.flags_and_kind & RECORD_WIDTH_MASK) >> RECORD_WIDTH_SHIFT {
            0 => 0,
            stored => stored + 1,
        }
    }

    /// Raise [`ShapeRecord::descendant_width`] to `width` (monotone,
    /// saturating at the field's maximum, 64). A width of 1 or less teaches
    /// nothing (it is below the inline floor).
    #[inline]
    pub(super) fn note_descendant_width(&mut self, width: u32) {
        let width = width.min((RECORD_WIDTH_MASK >> RECORD_WIDTH_SHIFT) + 1);
        if width > 1 && width > self.descendant_width() {
            self.flags_and_kind =
                (self.flags_and_kind & !RECORD_WIDTH_MASK) | ((width - 1) << RECORD_WIDTH_SHIFT);
        }
    }

    /// Births this keyless birth shape served while tracking (#10905).
    #[inline]
    pub(super) fn tracked_births(&self) -> u32 {
        ((self.flags_and_kind >> RECORD_BIRTHS_SHIFT) & 7) | ((self.flags_and_kind >> 27) & 8)
    }

    #[inline]
    pub(super) fn set_tracked_births(&mut self, births: u32) {
        let births = births.min(RECORD_BIRTHS_MAX);
        let bits = ((births & 7) << RECORD_BIRTHS_SHIFT) | ((births & 8) << 27);
        self.flags_and_kind = (self.flags_and_kind & !RECORD_BIRTHS_MASK) | bits;
    }

    /// SEEDLINK S3: the record every plain seed is born from: `Ordinary`,
    /// generation 0, no hole, the default prototype (no identity cell),
    /// summary 0, no special lane, an external carrier as a static
    /// publication is (`ShapeSlab::publish_static`).
    pub(super) fn plain_seed_template() -> ShapeRecord {
        let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0)
            .with_proto_id(super::PROTO_ID_DEFAULT)
            .with_summary(0);
        record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
        record
    }

    /// R-STATIC-BAND S1: [`Self::plain_seed_template`] with the key-list
    /// facts of a plain non-empty image list already derived
    /// (`refresh_key_list_facts(&ListFacts::PLAIN)`), indexed by whether
    /// every key has its inline slot (`count <= live`, the one input of
    /// those facts a plain seed varies: `EF_SLOTS`). Every other key-list
    /// fact is a function of the PLAIN facts, the kind, the prototype and the
    /// summary only (a non-empty list below 2^28 keys), so an agent derives
    /// the pair once and [`Self::with_plain_row`] stamps each seed's own
    /// fields on a copy of one.
    pub(super) fn plain_seed_list_templates() -> [ShapeRecord; 2] {
        [0, 1].map(|live| {
            let mut record = Self::plain_seed_template();
            // A one-key list: the refreshes read the facts and the counts,
            // not the keys (a plain list keeps no slots of its own).
            record.keys = 1;
            record.logical_key_count = 1;
            record.live_inline_slot_count = live;
            record.refresh_key_list_facts(&ListFacts::PLAIN);
            record.keys = 0;
            record.logical_key_count = 0;
            record.live_inline_slot_count = 0;
            record.position_bound = 0;
            record
        })
    }

    /// R-STATIC-BAND S1: `plain_seed_list_templates()[(count <= live) as
    /// usize]` carrying one imaged seed (the arguments of [`Self::with_seed_row`]). The positional
    /// bound of a PLAIN list record is `min(count, live)`: an ordinary
    /// layout, generation 0, no hole, a keys array, summary 0, and a plain
    /// list keeps no slots of its own. Equal to [`Self::with_seed_row`] field
    /// for field (asserted in debug builds and by
    /// `template_and_row_are_the_written_record`).
    #[inline(always)]
    pub(super) fn with_plain_row(
        mut self,
        seed: perry_abi::shape_record::PlainSeed,
    ) -> ShapeRecord {
        let perry_abi::shape_record::PlainSeed {
            keys,
            count,
            live,
            rep,
            node,
            id,
            word,
            colour_mask,
            colour_store_mask,
        } = seed;
        debug_assert!(count != 0 && count < 1 << 28 && keys != 0);
        self.keys = keys;
        self.logical_key_count = count;
        self.live_inline_slot_count = live;
        self.rep = rep;
        self.set_keys_node(node);
        self.shape_id = id;
        self.layout_word = word;
        self.position_bound = count.min(live);
        self.colour_mask = colour_mask;
        self.colour_store_mask = colour_store_mask;
        self
    }

    /// R-STATIC-BAND S4.6 verify: this record with no extras box (two
    /// records' boxes are separate allocations; their brands compare apart).
    pub(in crate::object) fn without_extras(mut self) -> ShapeRecord {
        self.extras = 0;
        self
    }

    /// SEEDLINK S3: [`Self::plain_seed_template`] carrying one imaged seed:
    /// its image list `keys` (proved plain, `ListFacts::PLAIN`) on `node`,
    /// `count` keys, `live` inline slots, `rep`, the static `id` and `word`
    /// of its request, and its colour masks. Every field `write_record`
    /// derives from the list is derived here by the record's own refreshes;
    /// the prototype cell and runtime base stay 0 (a default prototype, a
    /// list with no symbol key).
    #[inline(always)]
    pub(super) fn with_seed_row(mut self, seed: perry_abi::shape_record::PlainSeed) -> ShapeRecord {
        let perry_abi::shape_record::PlainSeed {
            keys,
            count,
            live,
            rep,
            node,
            id,
            word,
            colour_mask,
            colour_store_mask,
        } = seed;
        self.keys = keys;
        self.logical_key_count = count;
        self.live_inline_slot_count = live;
        self.rep = rep;
        self.set_keys_node(node);
        self.shape_id = id;
        self.layout_word = word;
        self.refresh_positional();
        self.refresh_key_list_facts(&ListFacts::PLAIN);
        self.colour_mask = colour_mask;
        self.colour_store_mask = colour_store_mask;
        self
    }

    /// A fresh, facts-indexed record with every liveness bit clear.
    pub(super) fn new(
        keys: u64,
        logical_key_count: u32,
        live_inline_slot_count: u32,
        semantic_generation: u64,
        object_kind: ShapeObjectKind,
        hole_count: u32,
    ) -> ShapeRecord {
        let flags = RECORD_FLAG_PRESENT | RECORD_FLAG_FACTS_INDEXED;
        // The kind is a FIELD, not a flag: it has three values, and a record
        // that reported the wrong one would be a wrong identity match,
        // because `facts_match` compares the full enum.
        let kind_code = object_kind.code() as u32;
        debug_assert!(
            kind_code <= RECORD_KIND_MAX_CODE,
            "kind has no packed decoder"
        );
        let kind_bits = record_kind_bits(kind_code);
        debug_assert!(kind_bits & !RECORD_KIND_MASK == 0, "kind does not fit");
        let mut record = ShapeRecord {
            keys,
            semantic_generation,
            proto_id: 0,
            logical_key_count,
            live_inline_slot_count,
            hole_count,
            flags_and_kind: u32::from(flags) | kind_bits,
            position_bound: 0,
            special_constfn_mask: 0,
            rep: 0,
            extras: 0,
            proto_cell: 0,
            keys_node_and_element_kind: 0,
            family_and_enum: 0,
            probe: 0,
            colour_mask: [0; 2],
            colour_store_mask: [0; 2],
            shape_id: ShapeId(0),
            layout_word: LayoutWord(0),
        };
        record.refresh_positional();
        record
    }

    /// How many leading keys of this shape's list sit AT their own inline
    /// slot: logical key position `i < bound` IS inline slot `i` of every
    /// receiver carrying the shape. 0 when the shape cannot answer by position
    /// at all.
    ///
    /// It is a FACT OF THE RECORD, stored in the `position_bound` field
    /// (POSBOUND) and read here with one load: the megamorphic read confirm
    /// compares a site's slot guess against it on every latched read.
    /// [`Self::position_bound_by_facts`] is its definition; every write of one
    /// of its inputs is followed by [`Self::refresh_positional`]
    /// (construction, `with_summary`, slab insert, the in-place
    /// stable-tombstone update), and debug builds assert the stored bound
    /// against the definition on every read.
    #[cfg(test)]
    #[inline]
    pub(crate) fn position_bound(&self) -> u32 {
        debug_assert_eq!(
            self.position_bound,
            self.position_bound_by_facts(),
            "the position bound disagrees with the record's facts: {self:?}"
        );
        self.position_bound
    }

    /// The definition of POSBOUND: `min(logical_key_count,
    /// live_inline_slot_count)` for a shape that answers by position, else 0.
    /// A key past the key count is another list's (canonical backings are
    /// shared by a growth chain), and one past the live inline count is
    /// spilled.
    #[inline]
    /// Published records own live key arrays; record-only unit tests also
    /// use synthetic addresses, so there the header read is checked.
    unsafe fn keys_have_slots(&self) -> bool {
        let keys = self.keys as usize as *const crate::ArrayHeader;
        #[cfg(test)]
        return crate::object::key_attrs::keys_have_slots_checked(keys, self.logical_key_count);
        #[cfg(not(test))]
        return crate::object::key_attrs::keys_have_slots(keys, self.logical_key_count);
    }

    pub(super) fn position_bound_by_facts(&self) -> u32 {
        // Keys that keep their own storage slots are not positional.
        if !self.positional_by_facts() || unsafe { self.keys_have_slots() } {
            return 0;
        }
        self.logical_key_count.min(self.live_inline_slot_count)
    }

    /// The definition of the positional bit. The conjuncts are
    /// `js_shape_ordinary_inline_slot_for_key`'s:
    ///
    /// * an ordinary LAYOUT (`Ordinary`, and the store facts F-A/F-B that
    ///   share its layout) — a class shape's slots are its class layout, and a
    ///   DICTIONARY shape keeps its id across layout changes, so a dictionary
    ///   receiver must never be matched by position;
    /// * generation 0 — a descriptor/prototype mutation minted this layout;
    /// * no tombstones — the answer is only claimed for hole-free lists;
    /// * no ACCESSOR key in the attribute summary — an accessor key's slot
    ///   holds its accessor pair, not a value;
    /// * no key whose slot may hold the hole (`SUMMARY_HOLES`): such a key
    ///   is absent while its slot holds it (`key_view`);
    /// * a keys array at all.
    ///
    /// The field representation (`rep`) is deliberately NOT an input: an
    /// `F64` slot holds a JS Number as raw IEEE bits outside the tag band,
    /// which is itself a valid NaN-boxed value, so key position `i` is inline
    /// slot `i` whatever the slot's representation. A shape minted with a
    /// non-`Any` rep is its own record and gets its own bound from these
    /// facts at construction and slab insert, like every other shape, and
    /// deprecating a lane in place (`deprecate_rep_slot`) leaves the bound
    /// as it is, correctly.
    #[inline]
    pub(super) fn positional_by_facts(&self) -> bool {
        self.object_kind().is_ordinary_layout()
            && super::complete_layout_generation(self.semantic_generation)
            && self.hole_count == 0
            && self.keys != 0
            && self.summary()
                & (crate::object::key_attrs::SUMMARY_ACCESSOR
                    | crate::object::key_attrs::SUMMARY_HOLES)
                == 0
    }

    /// Rewrite POSBOUND from the record's facts.
    #[inline]
    pub(super) fn refresh_positional(&mut self) {
        self.position_bound = self.position_bound_by_facts();
    }

    /// The stored POSBOUND without the debug agreement assert, for the
    /// agreement test.
    #[cfg(test)]
    pub(super) fn stored_position_bound(&self) -> u32 {
        self.position_bound
    }

    /// The stored POSBOUND for the megamorphic read confirm, which must stay
    /// a GC leaf with no formatting path: the agreement is asserted by
    /// [`Self::position_bound`] everywhere else and by the census test.
    #[inline(always)]
    pub(crate) fn position_bound_raw(&self) -> u32 {
        self.position_bound
    }

    /// The same record carrying field representation `rep` (`field_rep`).
    #[cfg(test)]
    #[inline]
    pub(super) fn with_rep(mut self, rep: u64) -> ShapeRecord {
        debug_assert!(crate::object::field_rep::is_valid(rep), "reserved rep lane");
        self.rep = rep;
        self
    }

    /// ConstFn slots; a `REP_SPECIAL` slot outside this mask is the reserved
    /// NoPointer representation. GC must visit ConstFn slots.
    #[inline]
    pub(crate) fn special_constfn_mask(&self) -> u32 {
        self.special_constfn_mask
    }

    #[inline]
    pub(crate) fn constfn_infos(&self) -> &[ConstFnSlotInfo] {
        if !self.has_boxed_extras() {
            &[]
        } else {
            // SAFETY: the live slab record owns this allocation; copies of
            // the record borrow it and a rekey transfers its ownership.
            unsafe { &(*self.extras_ptr()).constfn_infos }
        }
    }

    /// The private brands every receiver of this shape carries (#11791).
    #[inline]
    pub(crate) fn brands(&self) -> &[u64] {
        if !self.has_boxed_extras() {
            &[]
        } else {
            // SAFETY: the live slab record owns this allocation.
            unsafe { &(*self.extras_ptr()).brands }
        }
    }

    /// The I32 lanes (I32 at rest, PR C; `field_rep::i32_lane_slots`).
    #[inline]
    pub(crate) fn i32_lanes(&self) -> u32 {
        crate::object::field_rep::i32_lane_slots(self.rep, self.special_constfn_mask)
    }

    /// Is `slot` a ConstFn lane? Slots 0..32 are the `rep` word's SPECIAL lanes
    /// gated by the mask; a slot past it has the lane exactly when the
    /// record's own body list names it (the list is identity).
    #[inline]
    pub(crate) fn lane_is_constfn(&self, slot: u32) -> bool {
        if slot < crate::object::field_rep::REP_SLOTS {
            self.special_constfn_mask & (1u32 << slot) != 0
        } else {
            tail_constfn_slot(self.constfn_infos(), slot)
        }
    }

    /// The 2-bit lane of `slot`, any slot: word 0 below 32; past it SPECIAL
    /// exactly for a body-list entry.
    #[inline]
    pub(crate) fn lane(&self, slot: u32) -> u64 {
        if slot < crate::object::field_rep::REP_SLOTS {
            self.word0_lane(slot)
        } else if tail_constfn_slot(self.constfn_infos(), slot) {
            crate::object::field_rep::REP_SPECIAL
        } else {
            crate::object::field_rep::REP_ANY
        }
    }

    /// The lane of `slot` below [`crate::object::field_rep::REP_SLOTS`]:
    /// word 0 alone, no call (the store probe's leaf, DESIGN_R §3).
    #[inline(always)]
    pub(crate) fn word0_lane(&self, slot: u32) -> u64 {
        debug_assert!(slot < crate::object::field_rep::REP_SLOTS);
        crate::object::field_rep::slot_rep(self.rep, slot)
    }

    /// Does the record carry a ConstFn lane at slot >= 32?
    #[inline]
    pub(crate) fn has_tail_constfn(&self) -> bool {
        self.has_boxed_extras() && has_tail_infos(self.constfn_infos())
    }

    /// Any ConstFn lane at all (word 0 or tail).
    #[inline]
    pub(crate) fn has_constfn_lane(&self) -> bool {
        self.special_constfn_mask != 0 || self.has_tail_constfn()
    }

    /// Learned deprecation words past word 0 (bit n of word k = slot
    /// 32 * (k + 1) + n), as plain values.
    #[cfg(test)]
    pub(crate) fn tail_deprecation(&self, word: usize) -> u32 {
        if !self.has_boxed_extras() {
            return 0;
        }
        // SAFETY: the extension is owned by this live record.
        let extras = unsafe { &*self.extras_ptr() };
        extras
            .tail_to_any
            .get(word)
            .map_or(0, |w| w.load(std::sync::atomic::Ordering::Acquire))
    }

    /// Any learned deprecation, word 0 or tail, is pending.
    #[inline]
    pub(crate) fn deprecation_pending(&self) -> bool {
        self.deprecation_targets() != (0, 0) || self.tail_deprecation_pending()
    }

    #[inline(never)]
    fn tail_deprecation_pending(&self) -> bool {
        if !self.has_boxed_extras() {
            return false;
        }
        // SAFETY: the extension is owned by this live record.
        let extras = unsafe { &*self.extras_ptr() };
        extras
            .tail_to_any
            .iter()
            .any(|w| w.load(std::sync::atomic::Ordering::Acquire) != 0)
    }

    #[inline]
    pub(crate) fn deprecation_targets(&self) -> (u32, u32) {
        if !self.has_boxed_extras() {
            (0, 0)
        } else {
            // SAFETY: the extension is owned by this live record.
            let extras = unsafe { &*self.extras_ptr() };
            (
                extras
                    .to_nopointer
                    .load(std::sync::atomic::Ordering::Acquire),
                extras.to_any.load(std::sync::atomic::Ordering::Acquire),
            )
        }
    }

    /// A ConstFn lineage learned a different function or a nonfunction. It
    /// keeps its old body invariant for existing carriers, but migrates them
    /// to an Any successor on miss. NoPointer can use the same target later.
    #[optimize(size)]
    #[inline(never)]
    pub(crate) fn deprecate_special_to_any(&self, slot: u32) -> bool {
        assert!(self.lane_is_constfn(slot));
        assert!(self.has_boxed_extras());
        let bit = 1u32 << (slot % crate::object::field_rep::REP_SLOTS);
        // SAFETY: the record owns the extension for its entire live span.
        let extras = unsafe { &*self.extras_ptr() };
        let word = match (slot / crate::object::field_rep::REP_SLOTS) as usize {
            0 => &extras.to_any,
            k => &extras.tail_to_any[k - 1],
        };
        word.fetch_or(bit, std::sync::atomic::Ordering::AcqRel) & bit == 0
    }

    #[inline]
    fn extras_ptr(&self) -> *mut ShapeExtras {
        debug_assert!(self.has_boxed_extras());
        (self.extras & !IMAGE_EXTRAS) as usize as *mut ShapeExtras
    }

    /// # Safety
    /// The adopted LP64 seed owns a writable header after the body array.
    pub(super) unsafe fn with_image_extras(
        mut self,
        seed: &crate::codegen_abi::PerryStaticSeedV1,
        mask: u32,
    ) -> Self {
        let header = seed.constfn.add(seed.constfn_count as usize);
        self.extras = header as usize as u64 | IMAGE_EXTRAS;
        self.special_constfn_mask = mask;
        self
    }

    pub(super) fn same_but_extension(&self, other: &ShapeRecord) -> bool {
        let mut this = *self;
        this.extras = other.extras;
        if this != *other || !self.has_boxed_extras() || !other.has_boxed_extras() {
            return false;
        }
        // SAFETY: both records are live during birth verification.
        let (a, b) = unsafe { (&*self.extras_ptr(), &*other.extras_ptr()) };
        use std::sync::atomic::Ordering::Relaxed;
        a.constfn_infos[..] == b.constfn_infos[..]
            && a.brands[..] == b.brands[..]
            && a.tail_to_any.len() == b.tail_to_any.len()
            && a.tail_to_any
                .iter()
                .zip(b.tail_to_any.iter())
                .all(|(x, y)| x.load(Relaxed) == y.load(Relaxed))
            && a.to_nopointer.load(Relaxed) == b.to_nopointer.load(Relaxed)
            && a.to_any.load(Relaxed) == b.to_any.load(Relaxed)
            && a.rollback_parent.load(Relaxed) == b.rollback_parent.load(Relaxed)
            && a.created_birth_shape.load(Relaxed) == b.created_birth_shape.load(Relaxed)
            && a.field_define_target == b.field_define_target
            && a.integrity_targets == b.integrity_targets
            && a.integrity_flags == b.integrity_flags
            && a.steps.is_none()
            && b.steps.is_none()
    }

    /// Retire the only live owner. Image storage survives, including all
    /// slices. Only the optional steps were allocated by this agent.
    ///
    /// Clearing the learned bits of an image header is sound where freeing a
    /// heap extension is, by the same two proofs:
    /// - Retirement (`remove_descriptor_indexed_under`): no receiver carries
    ///   the shape, and no cache or generated global can stamp it again.
    ///   A lost `to_any` bit has no reader left.
    /// - Slab destruction (`ShapeSlab::drop`): the agent's state dies with
    ///   its thread. Receivers may still exist then, but a header is read
    ///   only through a record, and the records go with the slab.
    ///
    /// A cleared header is not adopted again in this process. Only the agent
    /// `static_shapes::claim_static_band` admits takes image headers, and its
    /// `BAND_CLAIMED` is never reset, so a later record of the same seed
    /// (a second primary, a host restart) has a heap extension.
    pub(super) unsafe fn release_extras(self) {
        if !self.has_boxed_extras() {
            return;
        }
        if self.extras & IMAGE_EXTRAS == 0 {
            drop(Box::from_raw(self.extras_ptr()));
            return;
        }
        let x = &mut *self.extras_ptr();
        x.steps = None;
        x.field_define_target = 0;
        x.integrity_targets = [0; 3];
        x.integrity_flags = 0;
        *x.to_nopointer.get_mut() = 0;
        *x.to_any.get_mut() = 0;
        *x.rollback_parent.get_mut() = 0;
        *x.created_birth_shape.get_mut() = 0;
        for word in x.tail_to_any.iter() {
            word.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// The same record for a receiver whose [[Prototype]] identity is
    /// `proto_id` (see [`ShapeRecord::proto_id`]).
    #[inline(always)]
    pub(super) fn with_proto_id(mut self, proto_id: u64) -> ShapeRecord {
        self.proto_id = proto_id;
        self.proto_cell = 0;
        self
    }

    /// [`ShapeRecord::facts_match`] including the prototype identity — the
    /// test every production interning path uses.
    #[inline]
    pub(super) fn facts_match_proto(
        &self,
        keys: u64,
        LayoutFacts {
            logical_key_count,
            live_inline_slot_count,
            semantic_generation,
            object_kind,
            hole_count,
            proto_id,
        }: LayoutFacts,
        summary: u8,
        rep: u64,
    ) -> bool {
        self.facts_match_proto_with_special(
            keys,
            LayoutFacts {
                logical_key_count,
                live_inline_slot_count,
                semantic_generation,
                object_kind,
                hole_count,
                proto_id,
            },
            LaneFacts {
                summary,
                rep,
                infos: &[],
                brands: &[],
            },
        )
    }

    #[inline(always)]
    pub(super) fn facts_match_proto_with_special(
        &self,
        keys: u64,
        LayoutFacts {
            logical_key_count,
            live_inline_slot_count,
            semantic_generation,
            object_kind,
            hole_count,
            proto_id,
        }: LayoutFacts,
        LaneFacts {
            summary,
            rep,
            infos,
            brands,
        }: LaneFacts<'_>,
    ) -> bool {
        let Some(mask) = constfn_mask(infos, live_inline_slot_count) else {
            return false;
        };
        self.proto_id == proto_id
            && self.summary() == summary
            && crate::object::field_rep::identity_with_special(self.rep)
                == crate::object::field_rep::identity_with_special(rep)
            && self.special_constfn_mask == mask
            // The body list is identity at every slot, including the ones past
            // word 0 that have no bit in either mask. No extension is touched
            // when both lists are empty.
            && (infos.is_empty() && !self.has_boxed_extras() || self.constfn_infos() == infos)
            && brand_lists_equal(self.brands(), brands)
            && self.facts_match(
                keys,
                logical_key_count,
                live_inline_slot_count,
                semantic_generation,
                object_kind,
                hole_count,
            )
    }

    /// Exact-facts identity test (#8067): keys edge, both counts, generation,
    /// kind, tombstones. Liveness bits and the facts-indexed bit are storage
    /// state, never identity.
    #[inline(always)]
    pub(super) fn facts_match(
        &self,
        keys: u64,
        logical_key_count: u32,
        live_inline_slot_count: u32,
        semantic_generation: u64,
        object_kind: ShapeObjectKind,
        hole_count: u32,
    ) -> bool {
        self.keys == keys
            && self.logical_key_count == logical_key_count
            && self.live_inline_slot_count == live_inline_slot_count
            && self.semantic_generation == semantic_generation
            && self.hole_count == hole_count
            && self.kind_is(object_kind)
    }

    /// The 64-bit fold of the six identity facts, with `keys` supplied by
    /// the caller: the collector rewrites a record's `keys` in place, so the
    /// address the record was INDEXED under (its family key) is what the
    /// exact-facts accelerator must be probed with until the metadata scan
    /// re-indexes it. A canonical list folds as its node (CKI S2), which no
    /// rewrite changes, so `keys` matters only for an owned list.
    #[inline]
    pub(super) fn facts_key_with_keys(&self, keys: u64) -> u64 {
        integrity_facts_key(
            facts_key_proto_with_special(
                list_identity(self.keys_node(), keys),
                LayoutFacts {
                    logical_key_count: self.logical_key_count,
                    live_inline_slot_count: self.live_inline_slot_count,
                    semantic_generation: self.semantic_generation,
                    object_kind: self.object_kind(),
                    hole_count: self.hole_count,
                    proto_id: self.proto_id,
                },
                LaneFacts {
                    summary: self.summary(),
                    rep: self.rep,
                    infos: self.constfn_infos(),
                    brands: self.brands(),
                },
            ),
            self.integrity_flags(),
        )
    }

    /// Copy the record out as the by-value [`ShapeDescriptor`] the rest of the
    /// runtime consumes. `record` is the slab address of THIS record, which is
    /// what `keys_slot()` and the tombstone fast paths hand back to the table.
    #[inline]
    pub(super) fn lift(&self, record: *mut ShapeRecord) -> ShapeDescriptor {
        ShapeDescriptor {
            keys: self.keys,
            record: record as usize,
            old_carrier: self.has(RECORD_FLAG_OLD_CARRIER),
            cache_carrier: self.cache_carrier(),
            logical_key_count: self.logical_key_count,
            live_inline_slot_count: self.live_inline_slot_count,
            semantic_generation: self.semantic_generation,
            integrity_flags: self.integrity_flags(),
            proto_id: self.proto_id,
            object_kind: self.object_kind(),
            hole_count: self.hole_count,
            summary: self.summary(),
            rep: self.rep,
            special_constfn_mask: self.special_constfn_mask,
            // A descriptor borrows only extension metadata. The scalar
            // reverse edge stays on its record and is never a pointer.
            extras: if self.has_boxed_extras() {
                self.extras & !IMAGE_EXTRAS
            } else {
                0
            },
        }
    }
}

/// FNV-1a fold of the six identity facts into the single word the
/// exact-facts accelerator is keyed by. Every field reaches the accumulator
/// (fold, never overwrite — the property `PtrHasher` lacks and the reason the
/// old `ShapeFacts` map could not use it); a 64-bit collision between two
/// live shapes is resolved by the per-hit `facts_match` on the record, so a
/// collision only costs a second record read, never a wrong answer.
/// [`facts_key`] for a record at the DEFAULT prototype identity (0).
#[cfg(test)]
#[inline]
pub(super) fn facts_key(
    keys: u64,
    logical_key_count: u32,
    live_inline_slot_count: u32,
    semantic_generation: u64,
    object_kind: ShapeObjectKind,
    hole_count: u32,
) -> u64 {
    facts_key_proto(
        keys,
        LayoutFacts {
            logical_key_count,
            live_inline_slot_count,
            semantic_generation,
            object_kind,
            hole_count,
            proto_id: 0,
        },
        0,
        0,
    )
}

/// The identity facts, the prototype identity, the attribute summary and the
/// field representation included.
#[inline]
pub(super) fn facts_key_proto(
    keys: u64,
    LayoutFacts {
        logical_key_count,
        live_inline_slot_count,
        semantic_generation,
        object_kind,
        hole_count,
        proto_id,
    }: LayoutFacts,
    summary: u8,
    rep: u64,
) -> u64 {
    facts_key_proto_with_special(
        keys,
        LayoutFacts {
            logical_key_count,
            live_inline_slot_count,
            semantic_generation,
            object_kind,
            hole_count,
            proto_id,
        },
        LaneFacts {
            summary,
            rep,
            infos: &[],
            brands: &[],
        },
    )
}

/// The extension record of a shape with ConstFn slots or private brands, out
/// of line: almost every mint has neither.
#[cold]
#[inline(never)]
#[optimize(size)]
fn new_extras(infos: &[ConstFnSlotInfo], brands: &[u64]) -> u64 {
    let extras = Box::new(ShapeExtras {
        constfn_infos: Box::<[ConstFnSlotInfo]>::from(infos).into(),
        tail_to_any: (0..tail_words(infos))
            .map(|_| std::sync::atomic::AtomicU32::new(0))
            .collect::<Box<[_]>>()
            .into(),
        brands: Box::<[u64]>::from(brands).into(),
        to_nopointer: std::sync::atomic::AtomicU32::new(0),
        to_any: std::sync::atomic::AtomicU32::new(0),
        rollback_parent: std::sync::atomic::AtomicU32::new(0),
        created_birth_shape: std::sync::atomic::AtomicU32::new(0),
        field_define_target: 0,
        integrity_targets: [0; 3],
        integrity_flags: 0,
        steps: None,
    });
    Box::into_raw(extras) as usize as u64
}

/// Image run: the object kind a mint record's kind code names, decoded by the record's own
/// decoder.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
))]
pub(in crate::object) fn snap_image_kind_of_code(code: u8) -> ShapeObjectKind {
    let mut r = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0);
    r.flags_and_kind = r.flags_and_kind & !RECORD_KIND_MASK | record_kind_bits(u32::from(code));
    r.object_kind()
}

/// Brand-list identity. Nearly every shape has none, and slice equality calls
/// `memcmp` even for two empty lists, which the shape intern's hit path paid
/// on every lookup (#11791).
#[inline(always)]
pub(crate) fn brand_lists_equal(a: &[u64], b: &[u64]) -> bool {
    a.len() == b.len() && (a.is_empty() || a == b)
}

/// The word a key list contributes to the exact-facts fold (CKI S2): its
/// canonical trie node under a domain tag, or an owned list's heap address.
/// Never an image address, so the accelerator's buckets, and with them every
/// intern's probe cost, do not depend on where the link put the image. Heap
/// addresses are below 2^48, so the two domains cannot meet. Exact matching
/// still compares the record's keys word (`facts_match_*`).
///
/// The empty list (the trie root) is 0, as a keyless shape always folded.
#[inline(always)]
pub(super) fn list_identity(node: u32, keys: u64) -> u64 {
    perry_abi::facts::list_identity(node, keys)
}

/// Extended exact-facts hash. Old shapes take the wrapper above and get the
/// exact old fold; ConstFn adds a domain-separated ordered body list. Every
/// word folded is an ordinal or a heap address ([`list_identity`]; a ConstFn
/// body as its metadata owner and entry ordinal), never an image address.
#[inline(always)]
pub(super) fn facts_key_proto_with_special(
    list: u64,
    LayoutFacts {
        logical_key_count,
        live_inline_slot_count,
        semantic_generation,
        object_kind,
        hole_count,
        proto_id,
    }: LayoutFacts,
    LaneFacts {
        summary,
        rep,
        infos,
        brands,
    }: LaneFacts<'_>,
) -> u64 {
    // SEEDLINK S3: the scalar facts fold with the driver's seed image rows
    // (`perry_abi::facts`); the kind folds as its DISCRIMINANT (`code`), so
    // every kind hashes apart, and `facts_match` re-checks the enum anyway.
    let mut h = perry_abi::facts::facts_fold_scalars(perry_abi::facts::ScalarFacts {
        list,
        logical_key_count,
        live_inline_slot_count,
        semantic_generation,
        kind_code: object_kind.code(),
        hole_count,
        proto_id,
        summary,
        rep,
    });
    if !infos.is_empty() {
        h = fold_constfn_infos(h, infos);
    }
    // Brands (#11791) are domain-separated the same way; a brandless shape
    // keeps the key it had before brands existed.
    if !brands.is_empty() {
        h = fold_brands(h, brands);
    }
    perry_abi::facts::facts_finish(h)
}

#[cold]
#[inline(never)]
fn fold_constfn_infos(h: u64, infos: &[ConstFnSlotInfo]) -> u64 {
    perry_abi::facts::facts_fold_constfn(
        h,
        infos.iter().map(|entry| {
            (
                entry.slot,
                crate::builtins::fn_metadata_owner::info_identity_word(entry.info),
            )
        }),
    )
}

/// The brand half of [`facts_key_proto_with_special`], out of line: almost
/// no shape carries a brand, and the hash runs on every intern.
#[cold]
#[inline(never)]
fn fold_brands(h: u64, brands: &[u64]) -> u64 {
    // One fold with the built-in table's keys (`perry_abi::builtin_records`).
    perry_abi::builtin_records::fold_brands(h, brands)
}

/// Records per chunk. Ids are minted far faster than they survive — the
/// compiled claude-code TUI mints ~1.05 M ShapeIds during startup and keeps
/// ~44 k, scattered over the whole range — so a chunk is deliberately SMALL
/// (32 records, 1 KB): an all-dead chunk is released whole, and the smaller
/// the chunk the less of a survivor's neighbourhood it drags along. Measured
/// on that TUI, 256-record chunks held 7.15 MB for those 44 k records and
/// 32-record chunks 4.0 MB.
const CHUNK_SHIFT: usize = 5;
const CHUNK_LEN: usize = 1 << CHUNK_SHIFT;
const CHUNK_MASK: usize = CHUNK_LEN - 1;

/// Chunk pointers per directory page. The directory is two-level so its
/// size follows the LIVE id range, not the minted one: a long-running server
/// minting a billion ids over its life would otherwise carry a flat
/// `Vec<Option<Chunk>>` of 250 MB at 32 records per chunk. A page is 8 KB and
/// covers 32 K ids; a page whose chunks have all been released is dropped.
const PAGE_SHIFT: usize = 10;
const PAGE_LEN: usize = 1 << PAGE_SHIFT;
const PAGE_MASK: usize = PAGE_LEN - 1;

/// One lazily allocated run of `CHUNK_LEN` consecutive ids. The cells give
/// the table interior mutability through a shared slab reference: the
/// collector writes liveness bits and the `keys` word through raw record
/// pointers while other code holds only copies (`ShapeDescriptor`).
type ChunkCells = [UnsafeCell<*mut ShapeRecord>; CHUNK_LEN];

/// One directory page: `PAGE_LEN` chunk slots.
type PageSlots = [Slot<ChunkCells>; PAGE_LEN];

/// A directory or page entry: an allocation this slab owns, or the SHARED
/// all-empty one of its level ([`EMPTY_CHUNK`], [`EMPTY_PAGE`]) — never null.
/// An absent run therefore reads exactly like a present run of absent
/// records (`ShapeRecord::EMPTY`: not present, position bound 0, every lane
/// `Any`), so a reader walks page → chunk → record with no null test at
/// either level ([`ShapeSlab::agent_record`], [`ShapeSlab::ordinary_record_in`]).
/// Nothing is ever written
/// through a shared empty: every writer asks [`Slot::is_shared`] first and
/// allocates. The slab frees what it owns ([`ShapeSlab::free_dir`]).
#[repr(transparent)]
struct Slot<T>(std::ptr::NonNull<T>);

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Slot<T> {}

/// A shared all-empty allocation. Never written (see [`Slot`]).
#[repr(transparent)]
pub struct SharedEmpty<T>(T);
// SAFETY: nothing ever writes a shared empty; every reader only loads.
unsafe impl<T> Sync for SharedEmpty<T> {}

static EMPTY_CHUNK: SharedEmpty<ChunkCells> =
    SharedEmpty([const { UnsafeCell::new(std::ptr::null_mut()) }; CHUNK_LEN]);
static EMPTY_RECORD: SharedEmpty<ShapeRecord> = SharedEmpty(ShapeRecord::EMPTY);
static EMPTY_PAGE: SharedEmpty<PageSlots> = SharedEmpty(
    // SAFETY: the address of a static is never null.
    [Slot(unsafe {
        std::ptr::NonNull::new_unchecked(std::ptr::addr_of!(EMPTY_CHUNK.0) as *mut ChunkCells)
    }); PAGE_LEN],
);
trait Level: Sized + 'static {
    fn shared() -> std::ptr::NonNull<Self>;
    fn fresh() -> Box<Self>;
}

impl Level for ChunkCells {
    fn shared() -> std::ptr::NonNull<Self> {
        std::ptr::NonNull::from(&EMPTY_CHUNK.0)
    }
    fn fresh() -> Box<Self> {
        let mut v: Vec<UnsafeCell<*mut ShapeRecord>> = Vec::with_capacity(CHUNK_LEN);
        v.resize_with(CHUNK_LEN, || UnsafeCell::new(std::ptr::null_mut()));
        // Exact length by construction; the conversion moves the allocation.
        v.into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!("chunk vector has CHUNK_LEN cells"))
    }
}

impl Level for PageSlots {
    fn shared() -> std::ptr::NonNull<Self> {
        std::ptr::NonNull::from(&EMPTY_PAGE.0)
    }
    fn fresh() -> Box<Self> {
        let mut v: Vec<Slot<ChunkCells>> = Vec::with_capacity(PAGE_LEN);
        v.resize_with(PAGE_LEN, Slot::empty);
        v.into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!("page vector has PAGE_LEN slots"))
    }
}

impl<T: Level> Slot<T> {
    #[inline]
    fn empty() -> Self {
        Slot(T::shared())
    }
    #[inline]
    fn is_shared(self) -> bool {
        self.0 == T::shared()
    }
    /// The owned allocation, or `None` for the shared empty.
    #[inline]
    fn owned(&self) -> Option<&T> {
        // SAFETY: an owned slot points at a live allocation of this slab.
        if self.is_shared() {
            // No reference to the shared empty, not even an unused one.
            None
        } else {
            Some(unsafe { self.0.as_ref() })
        }
    }
    #[inline]
    fn owned_mut(&mut self) -> Option<&mut T> {
        // SAFETY: as `owned`; `&mut self` is the slab's exclusive borrow.
        if self.is_shared() {
            None
        } else {
            Some(unsafe { self.0.as_mut() })
        }
    }
    /// The owned allocation, allocating it first if this is the shared empty.
    #[inline]
    fn owned_or_alloc(&mut self) -> &mut T {
        if self.is_shared() {
            self.0 = std::ptr::NonNull::from(Box::leak(T::fresh()));
        }
        // SAFETY: owned now.
        unsafe { self.0.as_mut() }
    }
    /// Free an owned allocation (not its children) and become the shared
    /// empty.
    fn release(&mut self) {
        if !self.is_shared() {
            // SAFETY: allocated by `owned_or_alloc`, freed once: the slot is
            // the shared empty afterwards.
            drop(unsafe { Box::from_raw(self.0.as_ptr()) });
            self.0 = T::shared();
        }
    }
}

type Page = Slot<PageSlots>;

/// Band-relative starts: the dictionary band, the exotic band, and the end of
/// the ShapeId range, each relative to `SHAPE_ID_BASE`.
const DICT_REL: u32 = SITE_SHAPE_ID_END - SHAPE_ID_BASE;
const EXOTIC_REL: u32 = EXOTIC_SHAPE_ID_BASE - SHAPE_ID_BASE;
const END_REL: u32 = super::SHAPE_ID_END - SHAPE_ID_BASE;

/// The band boundaries are multiples of `1 << BAND_SHIFT` (relative to
/// `SHAPE_ID_BASE`): the ordinary band is segments 0-5, the dictionary band
/// segment 6, the exotic band segment 7, and segment 8 on is not a ShapeId.
const BAND_SHIFT: u32 = 27;
const _: () = assert!(DICT_REL == 6 << BAND_SHIFT);
const _: () = assert!(EXOTIC_REL == 7 << BAND_SHIFT);
const _: () = assert!(END_REL == 8 << BAND_SHIFT);
/// Each band's first id, relative to `SHAPE_ID_BASE`, by band.
const BAND_BASE_REL: [u32; 4] = [0, DICT_REL, EXOTIC_REL, END_REL];

/// The band of `rel = id - SHAPE_ID_BASE` (wrapping): 0 ordinary, 1
/// dictionary, 2 exotic receivers, and 3 "not a ShapeId" (an id below
/// `SHAPE_ID_BASE` wraps past `END_REL`), whose directory is always empty.
/// A shift, a saturating subtract and a min: no branch, because every
/// lookup starts here.
#[inline(always)]
fn band_of(rel: u32) -> usize {
    (rel >> BAND_SHIFT).saturating_sub(5).min(3) as usize
}

/// Where `id` lives: `(band, index within that band's directory)`. Total:
/// band 3's index is meaningless and its directory empty.
#[inline(always)]
fn locate(id: u32) -> (usize, usize) {
    // A header word may carry the shadow bit; the record is the layout's.
    let rel = id.wrapping_sub(SHAPE_ID_BASE);
    let band = band_of(rel);
    (band, rel.wrapping_sub(BAND_BASE_REL[band]) as usize)
}

/// One band's directory as published for [`ShapeSlab::agent_record`]: the
/// element pointer and length of that band's `Vec<Page>`, and the band's
/// first id relative to `SHAPE_ID_BASE` (a constant, kept beside the pair so
/// the lookup reads it from the same line). 32 bytes, so the band indexes
/// the directory with a shift. The ordinary band's entry is also what the
/// megamorphic read confirm reads through its address
/// ([`ShapeSlab::ordinary_dir_addr`]).
#[repr(C, align(64))]
pub(crate) struct BandDir {
    pages: std::cell::Cell<*const Page>,
    #[cfg(target_pointer_width = "32")]
    _pages_high: u32,
    len: std::cell::Cell<usize>,
    #[cfg(target_pointer_width = "32")]
    _len_high: u32,
    base_rel: u32,
    #[cfg(target_pointer_width = "32")]
    _base_rel_pad: u32,
    /// The ordinary band's records at fixed addresses (`flat.rs`): record
    /// `rel` is `flat_base + rel` for every `rel < flat_ids`; null and 0 for
    /// every other band, every target without the reservation, and a slab
    /// that publishes nothing. Offsets 24 and 32 (`FLAT_BASE_OFFSET`).
    flat_base: std::cell::Cell<*mut ShapeRecord>,
    #[cfg(target_pointer_width = "32")]
    _flat_base_high: u32,
    flat_ids: std::cell::Cell<usize>,
    #[cfg(target_pointer_width = "32")]
    _flat_ids_high: u32,
    /// This agent's `Object.prototype` cell (`array::prototype_addr`), for
    /// the probe's prototype walk; null when not published. Offset 40.
    pub(crate) proto_cell: std::cell::Cell<*const usize>,
    #[cfg(target_pointer_width = "32")]
    _proto_cell_high: u32,
    /// This agent's identity-word directory (`shapes_prototype`), for the
    /// probe's class-holder hop; null when not published. Offset 48.
    pub(crate) word_dir: std::cell::Cell<*const u8>,
    #[cfg(target_pointer_width = "32")]
    _word_dir_high: u32,
    /// This agent's property-atom index (`string::intern::AtomTable`), for
    /// the keyed probe's key resolution; null until the agent's first atom
    /// and after its table is dropped. Offset 56.
    atoms: std::cell::Cell<*const u8>,
    #[cfg(target_pointer_width = "32")]
    _atoms_high: u32,
}

const _: () = assert!(std::mem::size_of::<BandDir>() == 64);

/// `BandDir.atoms`' offset: the keyed probe reads the atom index out of the
/// directory it was handed (`shapes::dir_atoms`).
pub(crate) const DIR_ATOMS_OFFSET: usize = std::mem::offset_of!(BandDir, atoms);
const _: () = assert!(DIR_ATOMS_OFFSET == 56);

/// `BandDir.flat_base`'s offset; `flat_ids` follows at +8.
pub(crate) const FLAT_BASE_OFFSET: usize = crate::codegen_abi::SHAPE_DIR_FLAT_BASE;
const _: () = assert!(std::mem::offset_of!(BandDir, flat_base) == FLAT_BASE_OFFSET);
const _: () = assert!(std::mem::offset_of!(BandDir, flat_ids) == FLAT_BASE_OFFSET + 8);
const _: () = assert!(std::mem::offset_of!(BandDir, proto_cell) == FLAT_BASE_OFFSET + 16);
const _: () = assert!(std::mem::offset_of!(BandDir, word_dir) == FLAT_BASE_OFFSET + 24);

impl BandDir {
    const fn empty(band: usize) -> BandDir {
        BandDir {
            pages: std::cell::Cell::new(std::ptr::null()),
            #[cfg(target_pointer_width = "32")]
            _pages_high: 0,
            len: std::cell::Cell::new(0),
            #[cfg(target_pointer_width = "32")]
            _len_high: 0,
            base_rel: BAND_BASE_REL[band],
            #[cfg(target_pointer_width = "32")]
            _base_rel_pad: 0,
            flat_base: std::cell::Cell::new(std::ptr::null_mut()),
            #[cfg(target_pointer_width = "32")]
            _flat_base_high: 0,
            flat_ids: std::cell::Cell::new(0),
            #[cfg(target_pointer_width = "32")]
            _flat_ids_high: 0,
            proto_cell: std::cell::Cell::new(std::ptr::null()),
            #[cfg(target_pointer_width = "32")]
            _proto_cell_high: 0,
            word_dir: std::cell::Cell::new(std::ptr::null()),
            #[cfg(target_pointer_width = "32")]
            _word_dir_high: 0,
            atoms: std::cell::Cell::new(std::ptr::null()),
            #[cfg(target_pointer_width = "32")]
            _atoms_high: 0,
        }
    }
}

/// THIS agent's shape directory: the page pointers and page count of each
/// band of its slab (the `RuntimeState` shape table's), republished by the
/// slab after every change to a band's page vector and reset to all-empty
/// when the slab is dropped. Band 3 ("not a ShapeId") is never written.
///
/// It is what makes the by-id lookup free of the runtime state: a const
/// `#[thread_local]` with no destructor is valid from the thread's first
/// instruction, so [`ShapeSlab::agent_record`] reads an always-valid
/// directory with one thread-pointer-relative load — no `state()` fetch, no
/// lazy-init branch. An agent that has not built its runtime state yet has
/// no shapes, and its all-empty directory says exactly that. Per agent by
/// construction: every agent is its own thread with its own directory.
///
/// Named only by [`agent_shape_dir`] and [`agent_shape_dir_hot_addr`]: every
/// reader goes through the first, which on Darwin reads the published
/// `HotTls` address instead of calling `_tlv_get_addr`.
#[thread_local]
static AGENT_SHAPE_DIR_TLS: [BandDir; 4] = [
    BandDir::empty(0),
    BandDir::empty(1),
    BandDir::empty(2),
    BandDir::empty(3),
];

/// This agent's commit view of its Region (top vector of live-page leaves,
/// its length, the page shift), published beside [`AGENT_SHAPE_DIR_TLS`] so a
/// held-word read proves its row is committed without reaching the slab.
#[thread_local]
static AGENT_COMMIT_TLS: AgentCommit = (
    std::cell::Cell::new(std::ptr::null()),
    std::cell::Cell::new(0),
    std::cell::Cell::new(0),
);

/// [`AGENT_COMMIT_TLS`]'s type: (top vector of live-page leaves, its length,
/// the page shift).
pub(super) type AgentCommit = (
    std::cell::Cell<*const ()>,
    std::cell::Cell<usize>,
    std::cell::Cell<u32>,
);

/// THIS thread's shape directory ([`AGENT_SHAPE_DIR_TLS`]), without a TLV
/// call on Darwin ([`crate::native_tls_addr`]).
#[inline(always)]
pub(super) fn agent_shape_dir() -> &'static [BandDir; 4] {
    let addr =
        crate::native_tls_addr!(AGENT_SHAPE_DIR_TLS, [BandDir; 4], |hot| hot.agent_shape_dir);
    // SAFETY: this thread's const-initialised, non-dropping static (or the
    // cache's copy of its address), valid for the thread's life.
    unsafe { &*addr }
}

/// THIS thread's commit view ([`AGENT_COMMIT_TLS`]), as [`agent_shape_dir`].
#[inline(always)]
pub(super) fn agent_commit() -> &'static AgentCommit {
    let addr = crate::native_tls_addr!(AGENT_COMMIT_TLS, AgentCommit, |hot| hot.agent_commit);
    // SAFETY: as in `agent_shape_dir`.
    unsafe { &*addr }
}

/// [`AGENT_SHAPE_DIR_TLS`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn agent_shape_dir_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(AGENT_SHAPE_DIR_TLS) as *mut u8
}

/// [`AGENT_COMMIT_TLS`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn agent_commit_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(AGENT_COMMIT_TLS) as *mut u8
}

/// An ordinary-band directory of no pages, never written: the value of the
/// agent's shape-directory pointer slot until the agent publishes its own
/// (`agent_ptrs::PERRY_AGENT_PTRS`), and what a `length` read site passes
/// (`perry-codegen` `generic_dispatch.rs`). Every id indexes past its length
/// and reads the shared empty record, so a reader never needs a null test for
/// the directory itself.
#[unsafe(no_mangle)]
pub static PERRY_EMPTY_SHAPE_DIR: SharedEmpty<BandDir> = SharedEmpty(BandDir::empty(0));

/// The by-id descriptor store. See the module docs.
/// Two page directories: ordinary ShapeIds index from `SHAPE_ID_BASE`, and the
/// dictionary band (`shapes::SITE_SHAPE_ID_END`) from its own base. One
/// directory indexed from `SHAPE_ID_BASE` would grow to ~24,577 page slots the
/// moment the first dictionary id is minted; measured on `ts.transpileModule`,
/// that one ~196 KB allocation moved the GC arena's pages relative to the
/// page-class table window and cost +2.3% instructions (1.65 M vs 0.20 M
/// registered-page misses in `classify_heap_generation`).
///
/// `GB` is the number of generation bits of the words it mints
/// ([`crate::codegen_abi::WordSplit`]): this target's own by default, a
/// narrower or wider split in tests, which can then exercise row reuse on a
/// target whose own split has no generation.
pub(crate) struct ShapeSlab<const GB: u32 = { crate::codegen_abi::LAYOUT_GEN_BITS }> {
    pages: Vec<Page>,
    dict_pages: Vec<Page>,
    /// The exotic-receiver band (`shapes::EXOTIC_SHAPE_ID_BASE`).
    exotic_pages: Vec<Page>,
    /// The ordinary band's chunks live here (`flat.rs`).
    region: flat::Region,
    static_rows: u32,
    /// Next free dynamic row inside this agent's current chunk (the static
    /// row count before the first claim). Also the high-water bound readers use.
    next_row: u32,
    /// One past the highest row this agent ever issued: the bound readers use
    /// (`flat_ids`). Chunks need not arrive in increasing order.
    row_bound: u32,
    /// Starts of the chunks this agent owns; returned to the process
    /// allocator when the slab drops.
    chunks: OwnedChunks,
    /// End (exclusive) of the current chunk; reaching it claims another.
    chunk_end: u32,
    /// Present records.
    len: usize,
    /// Dynamic rows this slab freed, each packed as its next generation above
    /// its row bits (the row field of the word it will mint): the next
    /// publication takes the newest first, so a row is reused before a fresh
    /// one is claimed. Only this slab's own chunks ever appear here, which
    /// keeps `(row, generation)` unique across agents. A row whose
    /// generations are spent never enters (so with no generation bits,
    /// nothing does).
    free_rows: Vec<u32>,
    /// Dynamic publications so far, fresh and reused rows alike (the
    /// `PERRY_GC_LOG` row line: [`Self::dynamic_row_usage`]).
    minted: u64,
    /// This is the agent's slab (the runtime state's shape table), so it
    /// publishes its directories into [`AGENT_SHAPE_DIR_TLS`]. A slab a test
    /// builds on its own does not.
    agent: bool,
    /// The agent's identity -> [[Prototype]] words (`shapes_prototype`).
    pub(super) protos: super::shapes_prototype::ProtoWords,
}

impl<const GB: u32> Drop for ShapeSlab<GB> {
    fn drop(&mut self) {
        if self.agent {
            for band in &agent_shape_dir()[..3] {
                band.pages.set(std::ptr::null());
                band.len.set(0);
                band.flat_base.set(std::ptr::null_mut());
                band.flat_ids.set(0);
                band.proto_cell.set(std::ptr::null());
                band.word_dir.set(std::ptr::null());
            }
            agent_commit().0.set(std::ptr::null());
            agent_commit().1.set(0);
            self.protos.unpublish();
        }
        // Retired records release on removal; live records release at agent
        // teardown. Rekeys transfer one pointer, never duplicate ownership.
        self.for_each(|_, ptr| unsafe {
            (*ptr).release_extras();
            crate::object::layout_probe::release_probe((*ptr).probe);
            (*ptr).probe = 0;
        });
        for band in [0u8, 1, 2] {
            Self::free_dir(self.dir_mut(band), band);
        }
        // The Region unmaps with the slab; its chunks go back to the process.
        CHUNKS.release(self.chunks.inline(), &self.chunks.more);
    }
}

#[path = "shapes_store/slab.rs"]
mod slab;
#[cfg(test)]
pub(crate) use slab::written_calls;

/// MEASUREMENT that this structure is judged on, and the test's instrument.
///
/// Two counters on the id-list mutation path, kept unconditionally because the
/// rig falsifier and the unit guard both read them and a `cfg(test)` counter
/// can only prove the test's own arithmetic. Deliberately a THREE-field struct
/// in one `Cell`: a thread-local `Cell<T>` get/set copies `T` on every
/// operation, and this path runs millions of times per turn, so the width of
/// this type is itself a cost.
#[derive(Default, Clone, Copy)]
pub(crate) struct IdListOpStats {
    /// Removals that found their id.
    pub(crate) removals: u64,
    /// Elements shifted by a removal. Bytes = this x 4. Swap-remove moves
    /// none; `Vec::remove` moves the whole tail past the removed position.
    pub(crate) elems_moved: u64,
    /// Entries touched by a linear membership or position scan. The other
    /// half of the same defect: the index removes this too.
    pub(crate) positions_scanned: u64,
}

crate::perry_thread_local! {
    pub(crate) static ID_LIST_OP_STATS: std::cell::Cell<IdListOpStats> =
        const {
            std::cell::Cell::new(IdListOpStats {
                removals: 0,
                elems_moved: 0,
                positions_scanned: 0,
            })
        };
}

#[inline]
fn note_scan(entries: usize) {
    ID_LIST_OP_STATS.with(|c| {
        let mut st = c.get();
        st.positions_scanned += entries as u64;
        c.set(st);
    });
}

#[inline]
fn note_removal(elems_moved: usize) {
    ID_LIST_OP_STATS.with(|c| {
        let mut st = c.get();
        st.removals += 1;
        st.elems_moved += elems_moved as u64;
        c.set(st);
    });
}

/// One `[gc-idlist]` line per copying minor under `PERRY_GC_DIAG=1`,
/// cumulative. `elems_moved` is the rig falsifier for this change.
pub(crate) fn id_list_report() {
    if !crate::gc::diagnostic_hooks::enabled() {
        return;
    }
    let st = ID_LIST_OP_STATS.with(std::cell::Cell::get);
    if st.removals == 0 {
        return;
    }
    eprintln!(
        "[gc-idlist] removals={} elems_moved={} bytes_moved={} positions_scanned={}",
        st.removals,
        st.elems_moved,
        st.elems_moved * 4,
        st.positions_scanned,
    );
}

/// A spilled id list: the ids, plus an `id -> index` map built once the list
/// is large enough for a linear scan to cost more than a hash probe.
///
/// The index is what makes `remove_unordered`, `contains` and `position` O(1)
/// on the lists that actually get long. Below [`SPILL_INDEX_MIN`] it stays
/// empty and every operation is the linear scan it always was, because for a
/// handful of entries the scan is a single cache line and the map is not.
#[derive(Clone, Debug, Default)]
pub(super) struct SpillList {
    ids: Vec<LayoutWord>,
    /// Empty while `ids.len() < SPILL_INDEX_MIN`; complete above it.
    ///
    /// `PtrHasher` (#8125) is the right hasher here for the same reason it is
    /// on the maps around it: shape ids come from a monotonic counter, so the
    /// key is a small dense integer and the avalanche step is what keeps every
    /// one of them off bucket 0.
    pos: crate::fast_hash::PtrHashMap<u32, u32>,
}

/// Where the index starts paying. Measured shape of the problem: `families`
/// lists reach 514,030 entries on a claude-code reply while `by_facts` lists
/// are length 1, so anything in the low tens is far below the case that hurts
/// and far above the case where the map would be pure overhead.
const SPILL_INDEX_MIN: usize = 32;

impl SpillList {
    #[inline]
    fn indexed(&self) -> bool {
        !self.pos.is_empty()
    }

    /// Build the index if the list has just crossed the threshold. Called
    /// after every growth, so the map exists from the first entry past it.
    #[inline]
    fn maybe_build_index(&mut self) {
        if self.pos.is_empty() && self.ids.len() >= SPILL_INDEX_MIN {
            self.pos.reserve(self.ids.len());
            for (i, &id) in self.ids.iter().enumerate() {
                self.pos.insert(id.0, i as u32);
            }
        }
    }

    /// Position of `id`, O(1) when indexed and a counted linear scan below the
    /// threshold.
    #[inline]
    fn position(&self, id: LayoutWord) -> Option<usize> {
        if self.indexed() {
            return self.pos.get(&id.0).map(|&i| i as usize);
        }
        note_scan(self.ids.len());
        self.ids.iter().position(|&x| x == id)
    }

    #[inline]
    fn push(&mut self, id: LayoutWord) {
        let i = self.ids.len();
        self.ids.push(id);
        if self.indexed() {
            self.pos.insert(id.0, i as u32);
        } else {
            self.maybe_build_index();
        }
    }

    /// ORDER-PRESERVING removal, for a list whose order is load-bearing.
    /// O(n) in the tail by construction — that is what "preserve the order"
    /// costs — and it reindexes the shifted suffix.
    fn remove_ordered(&mut self, id: LayoutWord) -> Option<usize> {
        let pos = self.position(id)?;
        let moved = self.ids.len() - 1 - pos;
        note_removal(moved);
        self.ids.remove(pos);
        if self.indexed() {
            self.pos.remove(&id.0);
            for (i, &other) in self.ids.iter().enumerate().skip(pos) {
                self.pos.insert(other.0, i as u32);
            }
        }
        Some(pos)
    }

    /// UNORDERED removal: the last element takes the removed one's slot.
    /// Moves ONE element regardless of position, which is the whole point —
    /// the measured removals sit at position ~0.31 of a list up to 514,030
    /// long, so `Vec::remove` was shifting essentially the entire list every
    /// time.
    ///
    /// What this does NOT claim: that the memmove explains the bimodal turn
    /// CPU. On perrymaster one draw moved 335 GB and was as fast as a draw
    /// that moved 16 GB, so bytes moved is necessary but not sufficient for
    /// the slow mode. This removes work that is unambiguously wasted; how much
    /// TIME it removes is the A/B's to say.
    fn remove_unordered(&mut self, id: LayoutWord) -> Option<usize> {
        let pos = self.position(id)?;
        note_removal(if pos + 1 == self.ids.len() { 0 } else { 1 });
        let last = self.ids.len() - 1;
        self.ids.swap_remove(pos);
        if self.indexed() {
            self.pos.remove(&id.0);
            if pos != last {
                // The element that was last now lives at `pos`.
                self.pos.insert(self.ids[pos].0, pos as u32);
            }
        }
        Some(pos)
    }

    #[inline]
    fn replace(&mut self, old: LayoutWord, new: LayoutWord) -> bool {
        let Some(pos) = self.position(old) else {
            return false;
        };
        self.ids[pos] = new;
        if self.indexed() {
            self.pos.remove(&old.0);
            self.pos.insert(new.0, pos as u32);
        }
        true
    }
}

/// A compact list of descriptor ids: up to three inline, then a spilled
/// `Vec` with an `id -> index` map (see [`SpillList`]). Sized so a family-index
/// bucket is `(u64, IdList)` = 24 bytes.
///
/// # Order
/// Order is meaningful **for `by_facts` only**: [`IdList::push_front`] is how
/// an installed process-global id becomes the canonical answer for exact-facts
/// interning ahead of an equivalent local id (`install_external_shape_id`), and
/// that list is read first-wins. `families` is NOT order-sensitive: its only
/// order-touching reader is the "one descriptor stands for the family" choice
/// in the two rekey walks, which breaks on the first carrier and otherwise
/// takes any present member — and the chosen descriptor feeds exactly one
/// expression, `old_carrier || cache_carrier`, whose value is the same for
/// every carrier and the same for every non-carrier. The outcome is a function
/// of the SET, not of the order.
///
/// That asymmetry is why removal comes in two flavours:
/// [`IdList::remove_ordered`] for `by_facts` and [`IdList::remove_unordered`]
/// for `families`. **The caller declares the contract**, because the caller is
/// the one that knows whether its order is load-bearing; a single `remove` that
/// guessed would be the bug.
///
/// R-STATIC-BAND S1: `repr(C)`, the band's list (`perry_abi::PerryBandIdListV1`,
/// asserted): `len` inline words, or `len == SPILLED` with the spill's box in
/// the bytes of `ids[1..]` (8-aligned). The band writes inline lists only.
#[repr(C, align(8))]
pub(super) struct IdList {
    len: u32,
    // The `Box` is the point: an inline `SpillList` is far wider and would make
    // every bucket pay for it; the spill is the rare case, so its extra
    // indirection is cheaper than those bytes on every family.
    ids: [LayoutWord; 3],
}

const SPILLED: u32 = u32::MAX;

const _: () = {
    use std::mem::{align_of, offset_of, size_of};
    assert!(size_of::<IdList>() == 16);
    assert!(size_of::<IdList>() == size_of::<perry_abi::PerryBandIdListV1>());
    assert!(align_of::<IdList>() == align_of::<perry_abi::PerryBandIdListV1>());
    assert!(offset_of!(IdList, len) == offset_of!(perry_abi::PerryBandIdListV1, len));
    assert!(offset_of!(IdList, ids) == offset_of!(perry_abi::PerryBandIdListV1, ids));
    assert!(size_of::<LayoutWord>() == 4);
    assert!(size_of::<*mut SpillList>() <= 8);
};

impl Default for IdList {
    fn default() -> Self {
        IdList {
            len: 0,
            ids: [LayoutWord(0); 3],
        }
    }
}

impl Clone for IdList {
    fn clone(&self) -> Self {
        match self.spilled() {
            None => IdList {
                len: self.len,
                ids: self.ids,
            },
            Some(v) => {
                let mut out = IdList {
                    len: SPILLED,
                    ids: [LayoutWord(0); 3],
                };
                out.set_spill_ptr(Box::into_raw(Box::new(v.clone())));
                out
            }
        }
    }
}

impl std::fmt::Debug for IdList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdList")
            .field("spilled", &self.is_spilled())
            .field("ids", &self.as_slice())
            .finish()
    }
}

impl Drop for IdList {
    fn drop(&mut self) {
        if self.len == SPILLED {
            // SAFETY: a spilled list owns the box it names.
            drop(unsafe { Box::from_raw(self.spill_ptr()) });
        }
    }
}

impl IdList {
    #[inline(always)]
    fn spill_ptr(&self) -> *mut SpillList {
        // SAFETY: bytes 8..16 of an 8-aligned 16-byte list.
        unsafe {
            (self as *const Self)
                .cast::<u8>()
                .add(8)
                .cast::<*mut SpillList>()
                .read()
        }
    }

    #[inline(always)]
    fn set_spill_ptr(&mut self, p: *mut SpillList) {
        // SAFETY: bytes 8..16 of an 8-aligned 16-byte list.
        unsafe {
            (self as *mut Self)
                .cast::<u8>()
                .add(8)
                .cast::<*mut SpillList>()
                // GC_STORE_AUDIT(POINTER_FREE): the spill is a Rust `Box`, and
                // an `IdList` lives in Rust or band memory: no GC heap edge.
                .write(p)
        }
    }

    /// Is this list in its spilled form?
    #[inline]
    pub(super) fn is_spilled(&self) -> bool {
        self.len == SPILLED
    }

    #[inline]
    pub(super) fn spilled(&self) -> Option<&SpillList> {
        // SAFETY: a spilled list owns a live box.
        (self.len == SPILLED).then(|| unsafe { &*self.spill_ptr() })
    }

    #[inline]
    fn spilled_mut(&mut self) -> Option<&mut SpillList> {
        // SAFETY: a spilled list owns a live box.
        (self.len == SPILLED).then(|| unsafe { &mut *self.spill_ptr() })
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[LayoutWord] {
        match self.spilled() {
            None => &self.ids[..self.len as usize],
            Some(v) => v.ids.as_slice(),
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.as_slice().len()
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The inline empty list (no word, no spill): an open-addressed table's
    /// vacant slot (`shapes_facts_index`). A spilled list is never vacant,
    /// even emptied.
    #[inline(always)]
    pub(super) fn is_vacant(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub(super) fn contains(&self, id: LayoutWord) -> bool {
        match self.spilled() {
            None => self.ids[..self.len as usize].contains(&id),
            Some(v) => v.position(id).is_some(),
        }
    }

    fn spill(&mut self) -> &mut SpillList {
        if self.len != SPILLED {
            let v = SpillList {
                ids: self.ids[..self.len as usize].to_vec(),
                pos: crate::fast_hash::new_ptr_hash_map(),
            };
            self.len = SPILLED;
            self.set_spill_ptr(Box::into_raw(Box::new(v)));
        }
        self.spilled_mut().expect("a spilled list")
    }

    /// Append `id` unless already present.
    pub(super) fn push_back(&mut self, id: LayoutWord) {
        if self.contains(id) {
            return;
        }
        self.append_unchecked(id);
    }

    /// Append an id the caller knows is not in this list.
    ///
    /// `alloc_shape_id` hands out a strictly increasing counter that is never
    /// reused (it parks at `SHAPE_ID_END` rather than wrapping), so an id that
    /// was allocated after this list was built cannot be in it, in this family
    /// or in any other. The membership scan in [`push_back`] is therefore dead
    /// work at the two interning sites, and it is not O(1) dead work: a family
    /// holds every descriptor ever created for one keys array, so the scan is
    /// linear in the history of that keys array and interning the *n*-th
    /// descriptor for it costs O(n) — quadratic over a render that keeps
    /// bumping a shape's semantic generation. `IdList::contains` was 6.2 % of
    /// main-thread leaf samples on a claude-code streamed reply, 95 % of it
    /// under `ShapeTableInner::family_push_back`.
    ///
    /// The spill index now removes that scan for the callers that cannot use
    /// this entry point, which is why `contains` is O(1) above
    /// [`SPILL_INDEX_MIN`]. This function stays because skipping the probe
    /// entirely is still cheaper than performing it.
    ///
    /// Callers that re-file an EXISTING id (the metadata rekey when a keys
    /// array moves) must keep using [`push_back`]: those ids can already be in
    /// the destination list.
    pub(super) fn append_unchecked(&mut self, id: LayoutWord) {
        // `SPILLED` is above every inline length.
        if (self.len as usize) < self.ids.len() {
            self.ids[self.len as usize] = id;
            self.len += 1;
        } else {
            self.spill().push(id);
        }
    }

    /// Prepend `id` unless already present. Order-preserving by definition, so
    /// it stays O(n) on a spilled list; only `by_facts` and the external-id
    /// install use it, and neither is on a hot path.
    pub(super) fn push_front(&mut self, id: LayoutWord) {
        if self.contains(id) {
            return;
        }
        if (self.len as usize) < self.ids.len() {
            self.ids.copy_within(0..self.len as usize, 1);
            self.ids[0] = id;
            self.len += 1;
        } else {
            let v = self.spill();
            v.ids.insert(0, id);
            if v.indexed() {
                v.pos.clear();
            }
            v.maybe_build_index();
        }
    }

    /// [`Self::push_front`] for an id the caller knows is in no list: a
    /// freshly published word (rows are never reissued, see
    /// [`Self::append_unchecked`]). An empty list is the common case.
    pub(super) fn push_front_fresh(&mut self, id: LayoutWord) {
        if self.len == 0 {
            self.ids[0] = id;
            self.len = 1;
            return;
        }
        self.push_front(id);
    }

    /// Drop `id` if present, PRESERVING the order of what remains; returns
    /// whether it was there. For a list whose order is load-bearing —
    /// `by_facts`, where the first entry is the canonical answer.
    pub(super) fn remove_ordered(&mut self, id: LayoutWord) -> bool {
        match self.spilled_mut() {
            None => Self::remove_inline(&mut self.len, &mut self.ids, id),
            Some(v) => v.remove_ordered(id).is_some(),
        }
    }

    /// Drop `id` if present, WITHOUT preserving order; returns whether it was
    /// there. For `families`, whose readers are set-valued (see the type doc).
    ///
    /// This is the change: on a spilled list it moves ONE element instead of
    /// the whole tail.
    pub(super) fn remove_unordered(&mut self, id: LayoutWord) -> bool {
        match self.spilled_mut() {
            // Three entries: the inline shift is a single register move and
            // there is nothing to gain from disturbing the order.
            None => Self::remove_inline(&mut self.len, &mut self.ids, id),
            Some(v) => v.remove_unordered(id).is_some(),
        }
    }

    #[inline]
    fn remove_inline(len: &mut u32, ids: &mut [LayoutWord; 3], id: LayoutWord) -> bool {
        let n = *len as usize;
        note_scan(n);
        let Some(pos) = ids[..n].iter().position(|&x| x == id) else {
            return false;
        };
        note_removal(n - 1 - pos);
        ids.copy_within(pos + 1..n, pos);
        ids[n - 1] = LayoutWord(0);
        *len -= 1;
        true
    }

    /// Replace `old` with `new` in place (keeps its position); returns
    /// whether `old` was present.
    pub(super) fn replace(&mut self, old: LayoutWord, new: LayoutWord) -> bool {
        match self.spilled_mut() {
            None => {
                let n = self.len as usize;
                note_scan(n);
                match self.ids[..n].iter().position(|&x| x == old) {
                    Some(pos) => {
                        self.ids[pos] = new;
                        true
                    }
                    None => false,
                }
            }
            Some(v) => v.replace(old, new),
        }
    }

    pub(super) fn heap_bytes(&self) -> usize {
        match self.spilled() {
            None => 0,
            Some(v) => {
                std::mem::size_of::<SpillList>()
                    + v.ids.capacity() * 4
                    // The index is the structure's memory cost and is reported
                    // rather than hidden: it exists only above SPILL_INDEX_MIN.
                    + v.pos.capacity() * (std::mem::size_of::<(u32, u32)>() + 1)
            }
        }
    }
}

#[cfg(test)]
#[path = "shapes_store_tests.rs"]
mod tests;

#[path = "shapes_store_special.rs"]
mod special;

#[path = "shapes_store_symbol_presence.rs"]
mod symbol_presence;
pub(super) use symbol_presence::ListFacts;

#[path = "shapes_store/transitions.rs"]
mod transitions;
pub(super) use transitions::integrity_facts_key;

#[cfg(test)]
#[path = "shapes_store/dense_tests.rs"]
mod dense_tests;
#[cfg(test)]
#[path = "shapes_store/facts_fold_tests.rs"]
mod facts_fold_tests;

/// Dynamic rows per chunk: one 4 KiB page of 128-byte records.
pub(crate) const DYNAMIC_CHUNK_ROWS: u32 = 4096 / 128;
/// First dynamic row of the process: one fixed value, independent of any
/// image's static row count S (an image needs S <= this, which the compiler
/// checks against the same definition), so a dynamic LayoutWord names one
/// shape in the whole process whatever image an agent runs.
pub(crate) const DYNAMIC_BASE_ROWS: u32 =
    crate::codegen_abi::static_layout_rows_limit(cfg!(not(target_pointer_width = "64")));

/// The process-wide chunk space. Allocator state, not a cache: `next` hands
/// out never-used chunks (one atomic per 32 rows); `free` records the chunks
/// of dead agents but is never handed out (see `claim`): a word keeps naming
/// one shape for the life of the process, or the claim fails cleanly.
pub(super) struct ChunkAllocator {
    next: std::sync::atomic::AtomicU32,
    free: std::sync::Mutex<Vec<u32>>,
}
impl ChunkAllocator {
    pub(super) const fn new() -> Self {
        Self {
            next: std::sync::atomic::AtomicU32::new(0),
            free: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Claim a chunk; returns its first row. `capacity` is the rows the
    /// caller can name: its Region's, and those a word can encode.
    pub(super) fn claim(&self, capacity: usize) -> Result<u32, PublishError> {
        use std::sync::atomic::Ordering::Relaxed;
        let fresh = self.next.try_update(Relaxed, Relaxed, |k| {
            let end =
                u64::from(DYNAMIC_BASE_ROWS) + (u64::from(k) + 1) * u64::from(DYNAMIC_CHUNK_ROWS);
            (end <= capacity as u64).then_some(k + 1)
        });
        // A freed chunk is NEVER handed out again. Process-shared memos (the
        // runtime's read-site memos, compiled PIC tokens) key on the layout
        // word, so a reused chunk would give a dead agent's word to a new
        // shape and a stale (word, slot) proof could answer for it: a wrong
        // answer is worse than the clean fatal error raised when fresh chunk
        // space is exhausted. Freed chunks stay on the list for bookkeeping.
        // (Rows are reused only inside the slab that owns their chunk, at a
        // new generation: see `ShapeSlab::free_rows`.)
        match fresh {
            Ok(k) => Ok(DYNAMIC_BASE_ROWS + k * DYNAMIC_CHUNK_ROWS),
            Err(_) => Err(PublishError::Capacity),
        }
    }

    pub(super) fn release(&self, first: &[u32], more: &[u32]) {
        if !first.is_empty() {
            let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
            free.extend_from_slice(first);
            free.extend_from_slice(more);
        }
    }

    #[cfg(test)]
    pub(super) fn free_len(&self) -> usize {
        self.free.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}
pub(super) static CHUNKS: ChunkAllocator = ChunkAllocator::new();

/// Chunks the process claimed so far (never handed out twice): the
/// `PERRY_GC_LOG` row line.
pub(crate) fn dynamic_chunks_claimed() -> u32 {
    CHUNKS.next.load(std::sync::atomic::Ordering::Relaxed)
}

/// The chunks one agent owns. The first few live inline, so a typical agent
/// (one or two chunks) allocates nothing for the list.
struct OwnedChunks {
    n: usize,
    first: [u32; 4],
    more: Vec<u32>,
}
impl OwnedChunks {
    const fn new() -> Self {
        Self {
            n: 0,
            first: [0; 4],
            more: Vec::new(),
        }
    }
    fn push(&mut self, start: u32) {
        if self.n < self.first.len() {
            self.first[self.n] = start;
            self.n += 1;
        } else {
            self.more.push(start);
        }
    }
    fn inline(&self) -> &[u32] {
        &self.first[..self.n]
    }
    #[cfg(test)]
    fn len(&self) -> usize {
        self.n + self.more.len()
    }
    #[cfg(test)]
    fn clear(&mut self) {
        self.n = 0;
        self.more.clear();
    }
}

/// Image replay (R1): the address of the shape chunk counter.
#[cfg(test)]
pub(super) fn snap_image_chunks_next_cell() -> usize {
    CHUNKS.next.as_ptr() as usize
}

/// Test-only sabotage of [`ShapeRecord::holds_no_minor_edge`]. Witness:
/// `gc::tests::copying_leaf_queue`.
#[cfg(test)]
pub(crate) mod leaf_sabotage {
    use std::cell::Cell;

    thread_local! {
        static IGNORE_TOP_LANE: Cell<bool> = const { Cell::new(false) };
        static CLAIM_ROOTED: Cell<bool> = const { Cell::new(false) };
    }

    /// The lane mask, minus its top lane when sabotaged: a pointer lane at
    /// the end of the object reads as non-pointer.
    pub(super) fn lanes(lanes: u64) -> u64 {
        if IGNORE_TOP_LANE.with(Cell::get) && lanes != 0 {
            lanes & !(1u64 << (63 - lanes.leading_zeros()))
        } else {
            lanes
        }
    }

    /// Every record reads as rooted and noted.
    pub(super) fn claims_rooted() -> bool {
        CLAIM_ROOTED.with(Cell::get)
    }

    pub(crate) struct IgnoreTopLane(bool);

    impl IgnoreTopLane {
        pub(crate) fn arm() -> Self {
            Self(IGNORE_TOP_LANE.with(|c| c.replace(true)))
        }
    }

    impl Drop for IgnoreTopLane {
        fn drop(&mut self) {
            IGNORE_TOP_LANE.with(|c| c.set(self.0));
        }
    }

    pub(crate) struct ClaimRooted(bool);

    impl ClaimRooted {
        pub(crate) fn arm() -> Self {
            Self(CLAIM_ROOTED.with(|c| c.replace(true)))
        }
    }

    impl Drop for ClaimRooted {
        fn drop(&mut self) {
            CLAIM_ROOTED.with(|c| c.set(self.0));
        }
    }
}
