//! R-STATIC-BAND S4.6: the agent's built-in records are adopted from the
//! compiler-owned table `perry_abi::builtin_records::BUILTIN_RECORDS` (the
//! ten function family records, the WeakMap/WeakSet birth layouts and the
//! empty ordinary layout). Each row names its record's identity, static word
//! and facts, and carries its keyless exact-facts key folded at build time:
//! table creation writes the record from the row and enters the row's key,
//! with no publication checks and no fold. Verify mode
//! (`PERRY_SEED_IMAGE_VERIFY`) compares every adopted record and key with
//! the ones this module's construction gives ([`built_builtin_records`]).
//! These ids name immutable scalar facts and are retained by the layout
//! (external carrier); nothing is learned at use.
use super::*;
use crate::codegen_abi::{LayoutWord, ShapeId};
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;
use perry_abi::builtin_records::{self as table, BUILTIN_RECORDS, PerryBuiltinRecordV1};

const _: () = {
    use crate::object::key_attrs::*;
    assert!(table::PROTO_ID_UNIQUE == PROTO_ID_UNIQUE);
    assert!(table::PROTO_ID_UNIQUE == PROTO_ID_PER_OBJECT);
    assert!(perry_abi::facts::PROTO_ID_CLASS == PROTO_ID_CLASS);
    assert!(perry_abi::facts::PROTO_ID_DEFAULT == PROTO_ID_DEFAULT);
    assert!(table::CLASS_ID_WEAKMAP == crate::weakref::CLASS_ID_WEAKMAP);
    assert!(table::CLASS_ID_WEAKSET == crate::weakref::CLASS_ID_WEAKSET);
    assert!(table::SUMMARY_ACCESSOR == SUMMARY_ACCESSOR);
    assert!(table::SUMMARY_NON_WRITABLE == SUMMARY_NON_WRITABLE);
    assert!(table::SUMMARY_NON_ENUMERABLE == SUMMARY_NON_ENUMERABLE);
    assert!(table::SUMMARY_NON_CONFIGURABLE == SUMMARY_NON_CONFIGURABLE);
    assert!(table::BUILTIN_REP == crate::object::field_rep::REP_ANY);
    let mut i = 0;
    while i < crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize {
        assert!(
            (BUILTIN_RECORDS[i].keys == table::BUILTIN_KEYS_FAMILY_CTOR)
                == crate::closure::shape::family_lists_prototype(i as u32)
        );
        i += 1;
    }
    assert!(
        BUILTIN_RECORDS[table::BUILTIN_RECORD_COUNT - 3].identity
            == shapes_branded_birth::WEAKMAP_BIRTH_LAYOUT
    );
    assert!(
        BUILTIN_RECORDS[table::BUILTIN_RECORD_COUNT - 2].identity
            == shapes_branded_birth::WEAKSET_BIRTH_LAYOUT
    );
    assert!(
        BUILTIN_RECORDS[table::BUILTIN_RECORD_COUNT - 1].identity
            == shapes_branded_birth::EMPTY_ORDINARY_BIRTH_LAYOUT
    );
};

/// The exact-facts buckets the built-in records take: keyless at table
/// creation, keyed (the family records) at realm set-up. The index is
/// created at this size and these records never rehash it.
pub(super) const BUILTIN_FACTS_RECORDS: usize =
    table::BUILTIN_FACTS_BUCKETS + table::BUILTIN_KEYED_BUCKETS;

/// The record of `row` before the slab's derivations (`ShapeSlab::written`).
fn row_record(row: &PerryBuiltinRecordV1) -> ShapeRecord {
    let kind = ShapeObjectKind::from_shared_code(u64::from(row.kind_code))
        .expect("a built-in row names a shared kind");
    let brand = [u64::from(row.brand)];
    let brands: &[u64] = if row.brand == 0 { &[] } else { &brand };
    let mut record = ShapeRecord::new(0, 0, 0, 0, kind, 0)
        .with_proto_id(row.proto_id)
        .with_summary(row.summary)
        .with_special_facts(crate::object::field_rep::REP_ANY, &[], brands);
    if kind == ShapeObjectKind::Ordinary && row.brand == 0 {
        // The empty ordinary layout records its list node, the root.
        record.set_keys_node(crate::object::canonical_keys::ROOT_NODE);
    }
    record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    record
}

impl ShapeTable {
    /// Table creation: write every built-in row's record at its static word
    /// and enter the row's key (keyless family, exact-facts index).
    pub(super) fn adopt_builtin_records(&self) {
        self.adopt_builtin_rows(&BUILTIN_RECORDS);
    }

    /// [`Self::adopt_builtin_records`] from `rows` (a test adopts a wrong
    /// table through it).
    pub(super) fn adopt_builtin_rows(&self, rows: &[PerryBuiltinRecordV1]) {
        let mut inner = self.inner.borrow_mut();
        for row in rows {
            let (identity, word) = (ShapeId(row.identity), LayoutWord(row.word));
            // SAFETY: table creation: no reference into the slab is held, and
            // no built-in identity or row is present yet.
            unsafe {
                let slab = self.slab_mut();
                let record = slab.written(row.identity, word, row_record(row));
                slab.copy_static(identity, word, record)
                    .expect("built-in layout publication");
            }
            inner.facts_append_fresh(row.facts, word);
            inner.family_append_fresh(crate::object::canonical_keys::ROOT_NODE, 0, word);
        }
    }

    /// `PERRY_SEED_IMAGE_VERIFY`: where this agent's built-in records differ
    /// from `rows` as this module's construction builds them, both ways:
    /// every row's record and key against the built one, every built record
    /// against a row. Read before the family records take their keys.
    pub(crate) fn builtin_records_differ(&self, rows: &[PerryBuiltinRecordV1]) -> Option<String> {
        let built = built_builtin_records();
        for b in &built {
            if !rows.iter().any(|r| r.identity == b.0.0) {
                return Some(format!("no table row for built record {:#x}", b.0.0));
            }
        }
        let inner = self.inner.borrow();
        for row in rows {
            let Some(&(_, word, record, facts)) = built.iter().find(|b| b.0.0 == row.identity)
            else {
                return Some(format!("table row {:#x} is no built record", row.identity));
            };
            if row.word != word.0 {
                return Some(format!(
                    "row {:#x}: word {:#x}, built {:#x}",
                    row.identity, row.word, word.0
                ));
            }
            if row.facts != facts {
                return Some(format!(
                    "row {:#x}: facts key {:#x}, built {:#x}",
                    row.identity, row.facts, facts
                ));
            }
            let Some(adopted) = self.slab().record_ptr(ShapeId(row.identity)) else {
                return Some(format!("row {:#x}: no adopted record", row.identity));
            };
            // SAFETY: a present record of this agent's slab, copied out.
            let adopted = unsafe { *adopted };
            // The slab's own derivations, read the same way for both.
            // SAFETY: as above; nothing else holds the slab.
            let record = unsafe { self.slab_mut() }.written(row.identity, word, record);
            // The extras box is the record's own allocation: compare its brands.
            if adopted.brands() != record.brands() {
                return Some(format!("row {:#x}: brands differ", row.identity));
            }
            if adopted.without_extras() != record.without_extras() {
                return Some(format!(
                    "row {:#x}: record {adopted:?}, built {record:?}",
                    row.identity
                ));
            }
            if !inner
                .by_facts
                .get(&row.facts)
                .is_some_and(|ids| ids.as_slice().contains(&word))
            {
                return Some(format!(
                    "row {:#x}: not in its exact-facts bucket",
                    row.identity
                ));
            }
        }
        None
    }

    /// `PERRY_SEED_IMAGE_VERIFY` at seed install: the adopted built-in
    /// records are the built ones, or the image is broken.
    pub(crate) fn verify_builtin_records(&self) {
        if let Some(what) = self.builtin_records_differ(&BUILTIN_RECORDS) {
            crate::object::canonical_keys::broken_seed_image(&format!(
                "the adopted built-in records differ from the built ones: {what}"
            ));
        }
        eprintln!(
            "perry-builtin-records: verified ({} records, {} facts buckets)",
            BUILTIN_RECORDS.len(),
            table::BUILTIN_FACTS_BUCKETS
        );
    }
}

/// The built-in records as the runtime constructs them, with their keyless
/// exact-facts keys folded by the interner's fold: the verify reference of
/// [`BUILTIN_RECORDS`]. `(identity, word, record before derivations, key)`.
pub(crate) fn built_builtin_records() -> Vec<(ShapeId, LayoutWord, ShapeRecord, u64)> {
    let rep = crate::object::field_rep::REP_ANY;
    let facts = |kind, proto, summary, brands: &[u64]| {
        shapes_store::integrity_facts_key(
            shapes_store::facts_key_proto_with_special(
                shapes_store::list_identity(crate::object::canonical_keys::ROOT_NODE, 0),
                LayoutFacts {
                    logical_key_count: 0,
                    live_inline_slot_count: 0,
                    semantic_generation: 0,
                    object_kind: kind,
                    hole_count: 0,
                    proto_id: proto,
                },
                LaneFacts {
                    summary,
                    rep,
                    infos: &[],
                    brands,
                },
            ),
            0,
        )
    };
    let mut out = Vec::new();
    for (id, kind, proto, summary) in crate::closure::shape::intrinsic_shapes() {
        let index = if id == crate::codegen_abi::FUNCTION_DICTIONARY_SHAPE {
            4
        } else {
            id - crate::codegen_abi::FUNCTION_SHAPE_BASE
        };
        let mut record = ShapeRecord::new(0, 0, 0, 0, kind, 0)
            .with_proto_id(proto)
            .with_summary(summary)
            .with_special_facts(rep, &[], &[]);
        record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
        let word = LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(index));
        out.push((ShapeId(id), word, record, facts(kind, proto, summary, &[])));
    }
    for (id, word, class) in [
        (
            shapes_branded_birth::WEAKMAP_BIRTH_LAYOUT,
            crate::codegen_abi::WEAKMAP_BIRTH_LAYOUT_WORD,
            crate::weakref::CLASS_ID_WEAKMAP,
        ),
        (
            shapes_branded_birth::WEAKSET_BIRTH_LAYOUT,
            crate::codegen_abi::WEAKSET_BIRTH_LAYOUT_WORD,
            crate::weakref::CLASS_ID_WEAKSET,
        ),
    ] {
        let proto = PROTO_ID_CLASS | u64::from(class);
        let brands = [u64::from(class)];
        let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0)
            .with_proto_id(proto)
            .with_special_facts(rep, &[], &brands);
        record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
        let key = facts(ShapeObjectKind::Ordinary, proto, 0, &brands);
        out.push((ShapeId(id), LayoutWord(word), record, key));
    }
    // The empty ordinary layout of Object.prototype: the facts of a keyless
    // ordinary birth, so the ordinary intern finds this record and every
    // such object carries one declared word.
    let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0)
        .with_proto_id(PROTO_ID_DEFAULT)
        .with_special_facts(rep, &[], &[])
        .with_keys_node(crate::object::canonical_keys::ROOT_NODE);
    record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    out.push((
        ShapeId(shapes_branded_birth::EMPTY_ORDINARY_BIRTH_LAYOUT),
        LayoutWord(crate::codegen_abi::EMPTY_ORDINARY_BIRTH_LAYOUT_WORD),
        record,
        facts(ShapeObjectKind::Ordinary, PROTO_ID_DEFAULT, 0, &[]),
    ));
    out
}

#[cfg(test)]
#[path = "shapes_builtin_records_tests.rs"]
mod tests;
