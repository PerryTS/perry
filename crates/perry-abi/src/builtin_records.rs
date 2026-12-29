//! R-STATIC-BAND S4.6: the agent's built-in shape records, ONE table the
//! compiler and the runtime both read. Every agent starts with these
//! thirteen records: the ten function family records (the four body kinds,
//! the dictionary, the three bound layouts, the sticky class-constructor
//! layout, plain bodies without `prototype`), the WeakMap and WeakSet birth
//! layouts and the empty ordinary layout of `Object.prototype`. Each row is
//! the compiler-owned description of one record: its identity, its static
//! word, the facts the record carries, and its keyless exact-facts key,
//! folded here at build time with the shared fold ([`crate::facts`]).
//!
//! The runtime adopts the rows at table creation (the record from the row,
//! the row's key into the exact-facts index) instead of constructing and
//! folding them; its verify mode compares every adopted record and key with
//! the ones its own construction gives. The driver writes the rows' buckets
//! into the program's static band facts, so the primary agent that adopts
//! the band does not enter them a second time.
use crate::ShapeObjectKind;
use crate::facts::{
    PROTO_ID_CLASS, PROTO_ID_DEFAULT, ROOT_NODE, ScalarFacts, facts_finish, facts_fold_scalars,
    fold, list_identity,
};
use crate::intrinsic_serials::{
    INTRINSIC_SERIAL_ASYNC_FUNCTION, INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION,
    INTRINSIC_SERIAL_CLASS_CONSTRUCTOR_MARKER, INTRINSIC_SERIAL_FUNCTION,
    INTRINSIC_SERIAL_GENERATOR_FUNCTION,
};

/// The prototype identity "ask the object" (`shapes::PROTO_ID_UNIQUE`, the
/// function dictionary's `PROTO_ID_PER_OBJECT`).
pub const PROTO_ID_UNIQUE: u64 = 3 << 62;
/// `weakref::CLASS_ID_WEAKMAP` / `CLASS_ID_WEAKSET`: the brands of the two
/// native birth layouts. An instance header carries them, so they must differ
/// from every id `x instanceof Name` compiles to (`Promise` is `0xFFFF_0027`,
/// `Response` `0xFFFF_0028`).
pub const CLASS_ID_WEAKMAP: u32 = 0xFFFF_0066;
pub const CLASS_ID_WEAKSET: u32 = 0xFFFF_0067;
/// Shape summary bits (`key_attrs::SUMMARY_*`).
pub const SUMMARY_ACCESSOR: u8 = 0x01;
pub const SUMMARY_NON_WRITABLE: u8 = 0x02;
pub const SUMMARY_NON_ENUMERABLE: u8 = 0x04;
pub const SUMMARY_NON_CONFIGURABLE: u8 = 0x08;
/// The field representation of every built-in record (`field_rep::REP_ANY`).
pub const BUILTIN_REP: u64 = 0;

/// [`PerryBuiltinRecordV1::keys`]: the record stays keyless.
pub const BUILTIN_KEYS_NONE: u8 = 0;
/// A function family record keyed `[length, name]` at realm set-up.
pub const BUILTIN_KEYS_FAMILY: u8 = 1;
/// A constructing family record keyed `[length, name, prototype]`.
pub const BUILTIN_KEYS_FAMILY_CTOR: u8 = 2;

/// One built-in record.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryBuiltinRecordV1 {
    /// The record's ShapeId.
    pub identity: u32,
    /// Its static layout word (generation 0; compiled code names it).
    pub word: u32,
    /// [[Prototype]] identity.
    pub proto_id: u64,
    /// The keyless exact-facts key ([`builtin_facts`]).
    pub facts: u64,
    /// `ShapeObjectKind::code()`.
    pub kind_code: u8,
    /// Shape summary bits of the keyless record.
    pub summary: u8,
    /// `BUILTIN_KEYS_*`: the keys realm set-up gives the record.
    pub keys: u8,
    pub _pad: u8,
    /// Brand class id (0: none).
    pub brand: u32,
}

/// Rows of [`BUILTIN_RECORDS`]: the function family rows, then the native
/// birth layouts.
pub const BUILTIN_RECORD_COUNT: usize = crate::FUNCTION_FAMILY_ROWS as usize + 3;

/// The brand half of the exact-facts fold (#11791): domain-separated, so a
/// brandless shape keeps its key. The runtime's interner folds with it.
#[inline(always)]
pub const fn fold_brands(mut h: u64, brands: &[u64]) -> u64 {
    h = fold(h, 0x8_4252_4e44);
    let mut i = 0;
    while i < brands.len() {
        h = fold(h, brands[i]);
        i += 1;
    }
    h
}

/// The exact-facts key of a built-in record: no ConstFn body, no live slot,
/// no hole, generation 0, field representation [`BUILTIN_REP`], on the list
/// `(node, list)` of `count` keys. The runtime's
/// `shapes_store::facts_key_proto_with_special` gives the same key.
pub const fn builtin_facts(
    node: u32,
    list: u64,
    count: u32,
    kind_code: u8,
    proto_id: u64,
    summary: u8,
    brand: u32,
) -> u64 {
    let mut h = facts_fold_scalars(ScalarFacts {
        list: list_identity(node, list),
        logical_key_count: count,
        live_inline_slot_count: 0,
        semantic_generation: 0,
        kind_code: kind_code as u64,
        hole_count: 0,
        proto_id,
        summary,
        rep: BUILTIN_REP,
    });
    if brand != 0 {
        h = fold_brands(h, &[brand as u64]);
    }
    facts_finish(h)
}

/// The exact-facts key of a keyed family record: `row` on the list `(node,
/// list)` of `count` keys, its summary `keyed` (the keyless summary with the
/// list's).
pub const fn builtin_keyed_facts(
    row: &PerryBuiltinRecordV1,
    node: u32,
    list: u64,
    count: u32,
    keyed: u8,
) -> u64 {
    builtin_facts(
        node,
        list,
        count,
        row.kind_code,
        row.proto_id,
        keyed,
        row.brand,
    )
}

/// R-KEYED-BUILTINS: the summary bits a function family record's key list
/// gives it: the attributes of `[length, name]` (and `prototype` when
/// `constructing`, [`crate::FUNCTION_FAMILY_KEYS`]) folded as the runtime's
/// `key_attrs::keys_summary` folds a list's attribute words. A keyed family
/// record's summary is its row's `summary` with these bits.
pub const fn family_keys_summary(constructing: bool) -> u8 {
    let n = if constructing { 3 } else { 2 };
    let mut word = 0;
    let mut i = 0;
    while i < n {
        word = crate::canonical_key_attribute_word(word, crate::FUNCTION_FAMILY_KEYS[i].1, 0, None);
        i += 1;
    }
    crate::facts::attribute_word_summary(word)
}

const fn row(
    identity: u32,
    word: u32,
    kind: ShapeObjectKind,
    proto_id: u64,
    summary: u8,
    keys: u8,
    brand: u32,
) -> PerryBuiltinRecordV1 {
    let kind_code = kind.code() as u8;
    PerryBuiltinRecordV1 {
        identity,
        word,
        proto_id,
        facts: builtin_facts(ROOT_NODE, 0, 0, kind_code, proto_id, summary, brand),
        kind_code,
        summary,
        keys,
        _pad: 0,
        brand,
    }
}

const fn family_row(index: u32, kind: ShapeObjectKind, proto_id: u64) -> PerryBuiltinRecordV1 {
    let intrinsic = SUMMARY_NON_WRITABLE | SUMMARY_NON_ENUMERABLE | SUMMARY_NON_CONFIGURABLE;
    let summary = match kind {
        ShapeObjectKind::FunctionDictionary => intrinsic | SUMMARY_ACCESSOR,
        _ => intrinsic,
    };
    let identity = if index == 4 {
        crate::FUNCTION_DICTIONARY_SHAPE
    } else {
        crate::FUNCTION_SHAPE_BASE + index
    };
    // The body kinds that construct list `prototype` (closure::shape::family_lists_prototype).
    let keys = if matches!(index, 0 | 2 | 3) {
        BUILTIN_KEYS_FAMILY_CTOR
    } else {
        BUILTIN_KEYS_FAMILY
    };
    row(
        identity,
        crate::intrinsic_function_layout_word(index),
        kind,
        proto_id,
        summary,
        keys,
        0,
    )
}

/// The table. Row `i < FUNCTION_FAMILY_ROWS` is family index `i`.
pub const BUILTIN_RECORDS: [PerryBuiltinRecordV1; BUILTIN_RECORD_COUNT] = {
    use ShapeObjectKind::*;
    [
        family_row(0, Function, INTRINSIC_SERIAL_FUNCTION),
        family_row(1, Function, INTRINSIC_SERIAL_ASYNC_FUNCTION),
        family_row(2, Function, INTRINSIC_SERIAL_GENERATOR_FUNCTION),
        family_row(3, Function, INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION),
        family_row(4, FunctionDictionary, PROTO_ID_UNIQUE),
        family_row(5, FunctionBoundCall, INTRINSIC_SERIAL_FUNCTION),
        family_row(6, FunctionBoundApply, INTRINSIC_SERIAL_FUNCTION),
        family_row(7, FunctionBound, INTRINSIC_SERIAL_FUNCTION),
        family_row(
            8,
            FunctionDictionary,
            INTRINSIC_SERIAL_CLASS_CONSTRUCTOR_MARKER,
        ),
        // 9: plain bodies that cannot construct (no `prototype`).
        family_row(9, Function, INTRINSIC_SERIAL_FUNCTION),
        row(
            crate::WEAKMAP_BIRTH_LAYOUT,
            crate::WEAKMAP_BIRTH_LAYOUT_WORD,
            Ordinary,
            PROTO_ID_CLASS | CLASS_ID_WEAKMAP as u64,
            0,
            BUILTIN_KEYS_NONE,
            CLASS_ID_WEAKMAP,
        ),
        row(
            crate::WEAKSET_BIRTH_LAYOUT,
            crate::WEAKSET_BIRTH_LAYOUT_WORD,
            Ordinary,
            PROTO_ID_CLASS | CLASS_ID_WEAKSET as u64,
            0,
            BUILTIN_KEYS_NONE,
            CLASS_ID_WEAKSET,
        ),
        // The empty ordinary layout of Object.prototype.
        row(
            crate::WEAKSET_BIRTH_LAYOUT + 1,
            crate::EMPTY_ORDINARY_BIRTH_LAYOUT_WORD,
            Ordinary,
            PROTO_ID_DEFAULT,
            0,
            BUILTIN_KEYS_NONE,
            0,
        ),
    ]
};

/// Distinct keyless keys of [`BUILTIN_RECORDS`] (rows 0 and 9 share one):
/// the exact-facts buckets the table enters.
pub const BUILTIN_FACTS_BUCKETS: usize = {
    let mut n = 0;
    let mut i = 0;
    while i < BUILTIN_RECORD_COUNT {
        let mut j = 0;
        let mut seen = false;
        while j < i {
            seen |= BUILTIN_RECORDS[j].facts == BUILTIN_RECORDS[i].facts;
            j += 1;
        }
        if !seen {
            n += 1;
        }
        i += 1;
    }
    n
};

/// Distinct keys the keyed family records add at realm set-up (at most one
/// per family row).
pub const BUILTIN_KEYED_BUCKETS: usize = crate::FUNCTION_FAMILY_ROWS as usize;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_distinct_and_family_rows_lead() {
        for (i, r) in BUILTIN_RECORDS.iter().enumerate() {
            for s in &BUILTIN_RECORDS[..i] {
                assert_ne!(r.identity, s.identity);
                assert_ne!(r.word, s.word);
            }
            assert_eq!(
                r.keys != BUILTIN_KEYS_NONE,
                i < crate::FUNCTION_FAMILY_ROWS as usize
            );
        }
        assert_eq!(BUILTIN_FACTS_BUCKETS, BUILTIN_RECORD_COUNT - 1);
        assert_eq!(BUILTIN_RECORDS[0].facts, BUILTIN_RECORDS[9].facts);
    }

    #[test]
    fn keyed_key_folds_the_node() {
        let r = &BUILTIN_RECORDS[0];
        assert_ne!(
            builtin_keyed_facts(r, 5, 0, 3, r.summary),
            builtin_keyed_facts(r, 6, 0, 3, r.summary)
        );
        assert_eq!(builtin_keyed_facts(r, ROOT_NODE, 0, 0, r.summary), r.facts);
    }
}
