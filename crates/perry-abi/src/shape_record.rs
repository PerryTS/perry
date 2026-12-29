//! R-ROW-IMAGE: the shape record's field layout, ONE definition
//! the runtime and the driver share. The runtime's `ShapeRecord` has this
//! layout field for field (asserted beside it, so a record and its image row
//! are the same bytes; its methods hold the field rules); the driver writes
//! image rows of this type. Size and every offset
//! generated code or the driver names are asserted here.
use crate::{LayoutWord, ShapeId};
use alloc::boxed::Box;
use core::sync::atomic::AtomicU32;

/// Bit zero denotes an inline rollback edge. On pointers bit one denotes
/// primary-only image storage, including the three slices.
pub const IMAGE_EXTRAS: u64 = 2;
pub const LP64_BODY_BYTES: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConstFnSlotInfo {
    pub slot: u32,
    pub info: u64,
}

/// Explicit slice layout for the driver. Rust-created slices own their
/// allocation. An image row is borrowed forever and never runs Drop.
#[repr(C)]
#[derive(Debug)]
pub struct ShapeSlice<T> {
    data: *mut T,
    len: usize,
}

impl<T> From<Box<[T]>> for ShapeSlice<T> {
    fn from(slice: Box<[T]>) -> Self {
        let len = slice.len();
        Self {
            data: Box::into_raw(slice).cast(),
            len,
        }
    }
}

impl<T> core::ops::Deref for ShapeSlice<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: the owner holds the entire slice for this borrow.
        unsafe { core::slice::from_raw_parts(self.data, self.len) }
    }
}

impl<T> Drop for ShapeSlice<T> {
    fn drop(&mut self) {
        // SAFETY: only the Rust owner drops, with the original slice layout.
        unsafe {
            drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(
                self.data, self.len,
            )))
        }
    }
}

/// A record extension. S is the nullable pointer to runtime-owned weak
/// transitions. In an LP64 seed the immutable ConstFnStaticEntry array
/// precedes this header and the writable tail words follow it.
#[repr(C)]
#[derive(Debug)]
pub struct PerryShapeExtrasV1<S> {
    pub constfn_infos: ShapeSlice<ConstFnSlotInfo>,
    pub brands: ShapeSlice<u64>,
    pub tail_to_any: ShapeSlice<AtomicU32>,
    pub to_nopointer: AtomicU32,
    pub to_any: AtomicU32,
    pub rollback_parent: AtomicU32,
    pub created_birth_shape: AtomicU32,
    pub field_define_target: u32,
    pub integrity_targets: [u32; 3],
    pub integrity_flags: u16,
    pub steps: S,
}

pub const fn constfn_tail_words(last_slot: u32) -> usize {
    (last_slot / 32) as usize
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    type X = PerryShapeExtrasV1<Option<Box<u8>>>;
    assert!(size_of::<ConstFnSlotInfo>() == LP64_BODY_BYTES);
    assert!(size_of::<ConstFnSlotInfo>() == size_of::<crate::ConstFnStaticEntry>());
    assert!(offset_of!(ConstFnSlotInfo, info) == offset_of!(crate::ConstFnStaticEntry, info));
    assert!(size_of::<X>() == 96);
    assert!(offset_of!(X, constfn_infos) == 0);
    assert!(offset_of!(X, brands) == 16);
    assert!(offset_of!(X, tail_to_any) == 32);
    assert!(offset_of!(X, to_nopointer) == 48);
    assert!(offset_of!(X, to_any) == 52);
    assert!(offset_of!(X, rollback_parent) == 56);
    assert!(offset_of!(X, created_birth_shape) == 60);
    assert!(offset_of!(X, field_define_target) == 64);
    assert!(offset_of!(X, integrity_targets) == 68);
    assert!(offset_of!(X, integrity_flags) == 80);
    assert!(offset_of!(X, steps) == 88);
};

/// The table-owned record of one ShapeId (the runtime's `ShapeRecord` has
/// this layout: one layout authority for the runtime and the driver, which
/// writes records into the program image, R-ROW-IMAGE). `keys` is first and 8-aligned: it
/// is the word the collector marks through and rewrites in place.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryShapeRecordV1 {
    /// Raw ArrayHeader address in Perry's fixed-width heap-word ABI (0 for a
    /// keyless shape).
    pub keys: u64,
    pub semantic_generation: u64,
    /// The receiver's [[Prototype]] identity (`shapes::object_proto_id`). An
    /// identity fact like every other field here: two objects share a ShapeId
    /// only if they share their prototype, so anything a site learns about a
    /// ShapeId's inherited behaviour is keyed by the shape itself.
    pub proto_id: u64,
    pub logical_key_count: u32,
    pub live_inline_slot_count: u32,
    pub hole_count: u32,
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
    pub flags_and_kind: u32,
    /// POSBOUND: how many leading key positions ARE inline slots of every
    /// receiver carrying this shape — `min(logical_key_count,
    /// live_inline_slot_count)` when the shape answers by position
    /// (`Self::positional_by_facts`), 0 otherwise. A function of the
    /// record's facts, rewritten by `Self::refresh_positional` wherever an
    /// input changes, read by `Self::position_bound`.
    ///
    /// ONE field so the megamorphic read confirm (`js_object_read_confirm`)
    /// answers "is the guess a position of this shape" with one compare —
    /// `guess < position_bound` — instead of a flag test and a `min`.
    /// Offsets: bound 40, special mask 44, rep 48, extras 56, prototype cell 64.
    pub position_bound: u32,
    /// For a `REP_SPECIAL` lane, one means ConstFn and zero reserves the
    /// NoPointer interpretation for P5. This uses the padding at 44; with no special lanes it
    /// is zero and shape identity is unaffected.
    pub special_constfn_mask: u32,
    /// Charter step 5: the per-slot field representation, two bits per inline
    /// slot 0..32 (`field_rep`). An identity fact under
    /// `field_rep::identity`, folded into the
    /// facts key only when nonzero.
    pub rep: u64,
    /// Zero, an odd scalar rollback parent, or a ShapeExtras pointer
    /// with the IMAGE_EXTRAS bit set for image-owned storage.
    /// Fixed width keeps the slab layout identical on ILP32/LP64.
    pub extras: u64,
    /// Borrowed stable identity-word address; zero for DEFAULT/null/per-object.
    /// GC rewrites the word, not this derived address; no new identity fact.
    pub proto_cell: u64,
    /// Low byte: element properties described by this immutable key
    /// prefix: 0 plain, 1 indexed/length descriptors, 2 a per-object mutable
    /// key list. Bits 8-31: the canonical trie node of `keys` plus one, 0 for
    /// none (an owned list, no keys, or a holder that never learned it). The
    /// node is the list's identity in this agent (CKI S1), carried here so
    /// a receiver's keys reach the trie with no address lookup; it is a fact
    /// of the key list, never of shape identity (`facts_match` compares the
    /// `keys` word). Offset 72; codegen never reads it.
    pub keys_node_and_element_kind: u32,
    /// The class family layout (its ShapeId, `layout_desc`) this record is a
    /// class evaluation's copy of: the family's keys, slots, holes, kind,
    /// attributes and lanes at the identity `MIXED | class | serial` naming
    /// that evaluation's prototype (`shapes::shape_is_evaluation_layout_of`),
    /// or 0. Written once, by the prototype transition that reached the
    /// record from the family layout, after checking those facts; a function
    /// of the two records' immutable facts, never identity. Offset 76, in
    /// what was the high half of `element_kind`. Low 23 bits
    /// (`FAMILY_DESC_INDEX_MASK`, read through
    /// `ShapeRecord::family_desc_index_plus_one`); bit 23 is the key
    /// prefix's symbol-absence proof (`RECORD_KEYS_NO_SYMBOLS`, derived, not
    /// identity); the top 8 bits are the
    /// record's ENUM facts byte (`ShapeRecord::enum_facts`, DYNP2 step 3),
    /// derived when the record is minted (`refresh_enum_facts`).
    pub family_and_enum: u32,
    /// The key index of this record's key list for the unknown-receiver
    /// probe (`object/layout_probe.rs`): 0 until the first probe derives it
    /// from the record's immutable key list, then `PROBE_*` bits plus the
    /// address of an owned position table (0 for a list short enough to
    /// scan). A function of the list alone; never invalidated, released with
    /// the record. Offset 80.
    pub probe: u64,
    /// The coloured keys this record's receivers hold as inline data at
    /// their colour slot (OBJECT_MODEL §3.7 case 2c; bit = the key's colour
    /// bit, `perry-codegen` `layout_families`). Derived with `probe`; a read
    /// site of a coloured key tests its bit and loads the slot. Offset 88.
    pub colour_mask: [u64; 2],
    /// The coloured keys a store may write at their colour slot: the read
    /// bit, plus a writable `Any`- or `F64`-lane key of a store-admitted
    /// layout with no integrity level (never a `Special` lane). A store into
    /// an `F64` lane must be a plain double: the site tests the lane (`rep`,
    /// offset 48) unless it is. Offset 104.
    pub colour_store_mask: [u64; 2],
    pub shape_id: ShapeId,
    pub layout_word: LayoutWord,
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    type R = PerryShapeRecordV1;
    assert!(size_of::<R>() == crate::SHAPE_RECORD_SIZE);
    assert!(size_of::<R>() == 128 && align_of::<R>() == 8);
    assert!(offset_of!(R, keys) == 0);
    assert!(offset_of!(R, semantic_generation) == 8);
    assert!(offset_of!(R, proto_id) == 16);
    assert!(offset_of!(R, logical_key_count) == 24);
    assert!(offset_of!(R, live_inline_slot_count) == 28);
    assert!(offset_of!(R, hole_count) == 32);
    assert!(offset_of!(R, flags_and_kind) == 36);
    assert!(offset_of!(R, position_bound) == 40);
    assert!(offset_of!(R, special_constfn_mask) == 44);
    assert!(offset_of!(R, rep) == 48 && offset_of!(R, rep) == crate::SHAPE_RECORD_REP);
    assert!(offset_of!(R, extras) == 56);
    assert!(offset_of!(R, proto_cell) == 64);
    assert!(offset_of!(R, keys_node_and_element_kind) == 72);
    assert!(offset_of!(R, family_and_enum) == 76);
    assert!(offset_of!(R, probe) == 80);
    assert!(offset_of!(R, colour_mask) == 88 && 88 == crate::SHAPE_RECORD_COLOUR_MASK);
    assert!(
        offset_of!(R, colour_store_mask) == 104 && 104 == crate::SHAPE_RECORD_COLOUR_STORE_MASK
    );
    assert!(offset_of!(R, shape_id) == 120);
    assert!(offset_of!(R, layout_word) == 124);
};

impl PerryShapeRecordV1 {
    /// The vacant row: every field zero.
    pub const EMPTY: Self = Self {
        keys: 0,
        semantic_generation: 0,
        proto_id: 0,
        logical_key_count: 0,
        live_inline_slot_count: 0,
        hole_count: 0,
        flags_and_kind: 0,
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
}

/// R-ROW-IMAGE: `keys_node_and_element_kind` holds the record's key-list
/// node plus one from this bit up (bits 8-31); the low byte is the key-prefix
/// facts. The runtime's `set_keys_node` packs with this shift.
pub const RECORD_KEYS_NODE_SHIFT: u32 = 8;

/// R-ROW-IMAGE: the records every banded plain seed's row is stamped from,
/// indexed by whether every key has its inline slot (`count <= live`): an
/// `Ordinary` external carrier, generation 0, no hole, the default prototype,
/// summary 0, no special lane, with the key-list facts of a plain non-empty
/// image list derived. These are the runtime's
/// `ShapeRecord::plain_seed_list_templates()` (its field rules), asserted
/// equal by its unit test; verify mode compares every image row with the
/// record the runtime stamps.
pub const PLAIN_SEED_ROW_TEMPLATES: [PerryShapeRecordV1; 2] = [
    PerryShapeRecordV1 {
        flags_and_kind: PLAIN_SEED_FLAGS_AND_KIND,
        keys_node_and_element_kind: PLAIN_SEED_KEY_FACTS[0],
        family_and_enum: PLAIN_SEED_FAMILY_AND_ENUM[0],
        proto_id: crate::facts::PROTO_ID_DEFAULT,
        ..PerryShapeRecordV1::EMPTY
    },
    PerryShapeRecordV1 {
        flags_and_kind: PLAIN_SEED_FLAGS_AND_KIND,
        keys_node_and_element_kind: PLAIN_SEED_KEY_FACTS[1],
        family_and_enum: PLAIN_SEED_FAMILY_AND_ENUM[1],
        proto_id: crate::facts::PROTO_ID_DEFAULT,
        ..PerryShapeRecordV1::EMPTY
    },
];
/// The plain seed templates' flag word: present, facts-indexed, external
/// carrier, kind `Ordinary`, summary 0.
const PLAIN_SEED_FLAGS_AND_KIND: u32 = 0x83;
/// Their key-prefix facts byte (element kind, enumeration bits, symbol and
/// function-method absence), by `count <= live`.
const PLAIN_SEED_KEY_FACTS: [u32; 2] = [0x88, 0x88];
/// Their ENUM facts byte (top 8 bits; `EF_SLOTS` only when `count <= live`).
const PLAIN_SEED_FAMILY_AND_ENUM: [u32; 2] = [0x0780_0000, 0x0F80_0000];

/// A banded plain seed: its image list `keys` on band node `node`, `count`
/// keys, `live` inline slots, its representation, its static identity and word,
/// and its colour masks.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainSeed {
    pub keys: u64,
    pub count: u32,
    pub live: u32,
    pub rep: u64,
    pub node: u32,
    pub id: ShapeId,
    pub word: LayoutWord,
    pub colour_mask: [u64; 2],
    pub colour_store_mask: [u64; 2],
}

/// R-ROW-IMAGE: one banded plain seed's record, as the runtime stamps it
/// (`ShapeRecord::with_plain_row`).
pub const fn plain_seed_row(seed: PlainSeed) -> PerryShapeRecordV1 {
    let PlainSeed {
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
    let mut row = PLAIN_SEED_ROW_TEMPLATES[(count <= live) as usize];
    row.keys = keys;
    row.logical_key_count = count;
    row.live_inline_slot_count = live;
    row.rep = rep;
    row.keys_node_and_element_kind |= (node + 1) << RECORD_KEYS_NODE_SHIFT;
    row.shape_id = id;
    row.layout_word = word;
    row.position_bound = if count < live { count } else { live };
    row.colour_mask = colour_mask;
    row.colour_store_mask = colour_store_mask;
    row
}

/// R-CLASS-ROW: `row` (a [`plain_seed_row`] or a [`keyless_class_row`]) on
/// class `class_id`'s prototype identity. No key-list fact, positional bound
/// or colour depends on the prototype. `proto_cell` stays 0 here: it is an
/// address (the class's word in the program's static proto pages), which the
/// driver writes beside the record's own words.
pub const fn on_class(mut row: PerryShapeRecordV1, class_id: u32) -> PerryShapeRecordV1 {
    row.proto_id = crate::facts::PROTO_ID_CLASS | class_id as u64;
    row
}

/// R-CLASS-ROW: the record of a class content with no key, as the runtime
/// writes it for a birth without a keys array: `keys` 0 on the trie root,
/// `live` inline slots, no rep, no colour. A keyless record proves the
/// absence of symbols and function-method names and answers no position.
pub const fn keyless_class_row(
    class_id: u32,
    live: u32,
    id: ShapeId,
    word: LayoutWord,
) -> PerryShapeRecordV1 {
    on_class(
        PerryShapeRecordV1 {
            live_inline_slot_count: live,
            flags_and_kind: PLAIN_SEED_FLAGS_AND_KIND,
            keys_node_and_element_kind: (crate::facts::ROOT_NODE + 1) << RECORD_KEYS_NODE_SHIFT
                | 0x80,
            family_and_enum: 0x0080_0000,
            shape_id: id,
            layout_word: word,
            ..PerryShapeRecordV1::EMPTY
        },
        class_id,
    )
}

/// R-ROW-IMAGE (desc rows): the inputs of one band descriptor row's record
/// that the driver derived for its image list (`PerryBandDescRowV1`: the
/// summary, list facts and colour masks), plus the list's shape: whether a
/// key is stored off its position (`mapped`, the list's slot table) and
/// whether its optional keys trail (no required key after an optional one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescRowInputs {
    pub count: u32,
    pub slot_count: u32,
    pub rep: u64,
    /// The row's band node (the record's key-list node).
    pub node: u32,
    pub proto_id: u64,
    /// `crate::facts::attribute_word_summary` of the list.
    pub summary: u8,
    pub no_function_method: bool,
    pub element_descriptors: bool,
    /// The keys' enumeration bits (`crate::facts::ENUM_*`).
    pub enum_bits: u32,
    pub mapped: bool,
    pub optional_trail: bool,
    pub colour_mask: [u64; 2],
    pub colour_store_mask: [u64; 2],
}

/// R-ROW-IMAGE (desc rows): one band descriptor row's record as the runtime's
/// `birth_declared_row` writes it (`declared_record`, then the positional,
/// key-list and runtime-base refreshes over the image list's facts): an
/// `Ordinary` external carrier, generation 0, no hole, no integrity, its
/// rep with no ConstFn slot. The fields only the birth knows stay 0 and the
/// birth writes them: `keys` (the list its node published), `proto_cell`
/// (this agent's identity word of the prototype), the family descriptor
/// index, `shape_id` (the descriptor's section position) and `layout_word`.
/// The runtime base code is 0: a descriptor row's image list holds string
/// keys only, and every runtime base layout and the native payload prefix
/// name a symbol key. The runtime's unit test asserts this record equal to
/// the computed one; verify mode compares every born row with it.
pub const fn desc_seed_row(r: DescRowInputs) -> PerryShapeRecordV1 {
    use crate::facts::{ENUM_ANY, ENUM_INDEX_KEY, ENUM_INTERNAL_KEY};
    const SUMMARY_ACCESSOR: u8 = 0x01;
    const SUMMARY_NON_ENUMERABLE: u8 = 0x04;
    const SUMMARY_PRIVATE: u8 = 0x10;
    const SUMMARY_HOLES: u8 = 0x20;
    const EF_KEYS: u32 = 0x01;
    const EF_ALL_ENUM: u32 = 0x02;
    const EF_NO_HOLES: u32 = 0x04;
    const EF_SLOTS: u32 = 0x08;
    const EF_TRAIL: u32 = 0x10;
    let summary = r.summary & crate::facts::SUMMARY_KEY_BITS;
    // Positional: an ordinary layout of generation 0, no hole, keys, no
    // accessor or optional key, every key at its position.
    let position_bound = if summary & (SUMMARY_ACCESSOR | SUMMARY_HOLES) == 0 && !r.mapped {
        if r.count < r.slot_count {
            r.count
        } else {
            r.slot_count
        }
    } else {
        0
    };
    // Key-prefix facts: element kind (bits 0-1), E2 bits (2-4),
    // function-method absence (bit 7).
    let element_kind = if summary != 0 && r.element_descriptors {
        1
    } else {
        0
    };
    let enum_bits = if r.count == 0 {
        0
    } else {
        r.enum_bits & (ENUM_INDEX_KEY | ENUM_ANY | ENUM_INTERNAL_KEY)
    };
    let key_facts =
        element_kind | ((enum_bits >> 8) << 2) | if r.no_function_method { 0x80 } else { 0 };
    // ENUM facts byte (an immutable, symbol-free prefix of an `Ordinary`).
    let enum_facts = if r.count == 0
        || r.count >= 1 << 28
        || summary & SUMMARY_PRIVATE != 0
        || enum_bits & (ENUM_INDEX_KEY | ENUM_INTERNAL_KEY) != 0
    {
        0
    } else {
        let mut f = EF_KEYS;
        if summary & SUMMARY_NON_ENUMERABLE == 0 {
            f |= EF_ALL_ENUM;
        }
        if summary & SUMMARY_HOLES == 0 {
            f |= EF_NO_HOLES;
        }
        if r.count <= r.slot_count && !r.mapped {
            f |= EF_SLOTS;
            if summary & SUMMARY_HOLES != 0 && summary & SUMMARY_ACCESSOR == 0 && r.optional_trail {
                f |= EF_TRAIL;
            }
        }
        f
    };
    PerryShapeRecordV1 {
        logical_key_count: r.count,
        live_inline_slot_count: r.slot_count,
        // Present, facts-indexed, external carrier; kind `Ordinary` (code 0).
        flags_and_kind: 0x83 | (summary as u32) << 16,
        position_bound,
        rep: r.rep,
        proto_id: r.proto_id,
        keys_node_and_element_kind: key_facts | (r.node + 1) << RECORD_KEYS_NODE_SHIFT,
        // Symbol absence (bit 23) and the ENUM facts byte.
        family_and_enum: 1 << 23 | enum_facts << 24,
        colour_mask: r.colour_mask,
        colour_store_mask: r.colour_store_mask,
        ..PerryShapeRecordV1::EMPTY
    }
}
