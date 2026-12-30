//! Startup adoption of declared layouts into the existing shape table.
use super::*;
use crate::codegen_abi::{LayoutWord, ShapeId};
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

pub(crate) fn allocate_declared_layout_id(proto_id: u64) -> ShapeId {
    alloc_shape_id(proto_id).unwrap_or_else(|_| shape_id_exhausted_abort())
}

/// Lazy image rows use the same identity band as an equivalent heap birth.
pub(crate) fn allocate_declared_layout_for_kind(proto_id: u64, kind: ShapeObjectKind) -> ShapeId {
    (if kind.is_exotic() {
        alloc_exotic_shape_id(proto_id)
    } else {
        alloc_shape_id(proto_id)
    })
    .unwrap_or_else(|_| shape_id_exhausted_abort())
}

/// The facts a declared layout states of itself.
pub(crate) struct DeclaredFacts {
    pub(crate) key_count: u32,
    pub(crate) slot_count: u32,
    pub(crate) kind: ShapeObjectKind,
    pub(crate) proto_id: u64,
    pub(crate) summary: u8,
    pub(crate) rep: u64,
    pub(crate) integrity: u16,
}

pub(crate) unsafe fn install_declared_layout(
    id: ShapeId,
    word: LayoutWord,
    family_desc_index_plus_one: u32,
    list: crate::object::ObjectKeys,
    DeclaredFacts {
        key_count,
        slot_count,
        kind,
        proto_id,
        summary,
        rep,
        integrity,
    }: DeclaredFacts,
    generation: u64,
) {
    let table = &crate::state::state().shapes;
    let keys = list.arr();
    let keys_node = ShapeKeys::from(list).resolved_node(key_count);
    let record = declared_record(
        keys as u64,
        keys_node,
        DeclaredFacts {
            key_count,
            slot_count,
            kind,
            proto_id,
            summary,
            rep,
            integrity,
        },
        family_desc_index_plus_one,
        generation,
    );
    let facts = shapes_store::integrity_facts_key(
        shapes_store::facts_key_proto_with_special(
            shapes_store::list_identity(keys_node, keys as u64),
            LayoutFacts {
                logical_key_count: key_count,
                live_inline_slot_count: slot_count,
                semantic_generation: generation,
                object_kind: kind,
                hole_count: 0,
                proto_id,
            },
            LaneFacts {
                summary,
                rep,
                infos: &[],
                brands: &[],
            },
        ),
        integrity,
    );
    let _ = table;
    super::publish_static_record(
        crate::codegen_abi::PublishedShape { identity: id, word },
        record,
        facts,
    )
    .expect("declared layout publication");
}

/// The record [`install_declared_layout`] publishes, before the slab's
/// derivations (`ShapeSlab::write_record`).
#[inline(always)]
fn declared_record(
    keys: u64,
    keys_node: u32,
    DeclaredFacts {
        key_count,
        slot_count,
        kind,
        proto_id,
        summary,
        rep,
        integrity,
    }: DeclaredFacts,
    family_desc_index_plus_one: u32,
    generation: u64,
) -> ShapeRecord {
    let mut record = ShapeRecord::new(keys, key_count, slot_count, generation, kind, 0)
        .with_proto_id(proto_id)
        .with_summary(summary)
        .with_special_facts(rep, &[], &[])
        .with_keys_node(keys_node);
    record.set_integrity_flags(integrity);
    record.set_family_desc_index_plus_one(family_desc_index_plus_one);
    record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    record
}

// Test-only breakage of a descriptor row's birth (the sabotage twin of
// `a_desc_row_record_is_copied_not_derived`): the row's enumeration bits
// are dropped, so the born record differs from the computed one.
#[cfg(test)]
thread_local! {
    pub(crate) static DESC_ROW_SABOTAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The counts, prototype and lanes of the row.
pub(crate) struct DeclaredRow {
    pub(crate) key_count: u32,
    pub(crate) slot_count: u32,
    pub(crate) proto_id: u64,
    pub(crate) rep: u64,
}

/// R-STATIC-BAND S4.4 (R-RECORD-IMAGE): [`install_declared_layout`] of a band
/// descriptor row whose record facts the driver derived (`row`: summary,
/// list facts, exact-facts key, colour masks, prototype cell): the record is
/// copied from the declared fields and the row at its static word, with none
/// of the slab's list derivations (`ShapeSlab::written`: no list scan, no
/// colour mint, no prototype page allocation), and indexed under the row's
/// facts key. The colour masks are the row's under the driver's colouring;
/// otherwise they keep the bits whose key is this agent's coloured atom at
/// its storage slot (`layout_probe::born_row_colours`, the mint's per-key
/// rule). Generation 0, `Ordinary`, no integrity (the
/// caller checked). False, with nothing published, when the row's prototype
/// is not `proto_id`, its cell is not this agent's identity word of it, or
/// the slab refuses the birth: the caller then publishes it computed.
///
/// R-ROW-IMAGE (desc rows): with `image`, the row's record as the driver
/// wrote it whole (`perry_abi::shape_record::desc_seed_row`, these rules
/// applied to the row's facts), the birth copies it and writes only its list,
/// prototype cell, family descriptor index, identity, word and this agent's
/// colours; `birth_static`'s checks and the indexing are the same.
///
/// # Safety
/// `list` is the row's live image list on its band node; GC is suppressed.
#[inline(never)]
pub(crate) unsafe fn birth_declared_row(
    id: ShapeId,
    word: LayoutWord,
    family_desc_index_plus_one: u32,
    list: crate::object::ObjectKeys,
    DeclaredRow {
        key_count,
        slot_count,
        proto_id,
        rep,
    }: DeclaredRow,
    row: &crate::codegen_abi::PerryBandDescRowV1,
    image: Option<&perry_abi::shape_record::PerryShapeRecordV1>,
) -> bool {
    use crate::codegen_abi::{
        DESC_ROW_CLASS_PROTO, DESC_ROW_ELEMENT_DESCRIPTORS, DESC_ROW_NO_FUNCTION_METHOD,
        DESC_ROW_SUMMARY_MASK,
    };
    const _: () = assert!(perry_abi::facts::PROTO_ID_CLASS == PROTO_ID_CLASS);
    debug_assert!(crate::gc::gc_is_suppressed());
    // The row's prototype is the one the descriptor links to, and its cell
    // is this agent's word of that identity (the primary adopted the static
    // proto pages the driver addressed).
    let cell = row.proto_cell as usize as u64;
    let proto_held = if row.flags & DESC_ROW_CLASS_PROTO != 0 {
        proto_id >> 62 == PROTO_ID_CLASS >> 62
            && super::shapes_prototype::identity_word_slot(proto_id)
                .is_some_and(|slot| slot as usize as u64 == cell)
    } else {
        proto_id == PROTO_ID_DEFAULT && cell == 0
    };
    if !proto_held {
        return false;
    }
    let keys = list.arr();
    let keys_node = ShapeKeys::from(list).resolved_node(key_count);
    // R-ROW-IMAGE (desc rows): the driver wrote the row's record whole
    // (`perry_abi::shape_record::desc_seed_row`, the rules below); the birth
    // writes only what it alone knows. A record whose shape is not this
    // row's is computed instead.
    let image = image
        .filter(|image| {
            image.logical_key_count == key_count
                && image.live_inline_slot_count == slot_count
                && image.proto_id == proto_id
                && image.rep == rep
                && image.keys_node_and_element_kind
                    >> perry_abi::shape_record::RECORD_KEYS_NODE_SHIFT
                    == keys_node.wrapping_add(1)
        })
        .map(|image| ShapeRecord::from_abi(*image));
    if let Some(image) = image {
        let mut record = image;
        record.keys = keys as u64;
        record.proto_cell = cell;
        record.set_family_desc_index_plus_one(family_desc_index_plus_one);
        record.shape_id = id;
        record.layout_word = word;
        [record.colour_mask, record.colour_store_mask] =
            crate::object::layout_probe::born_row_colours(
                keys,
                key_count,
                true,
                [record.colour_mask, record.colour_store_mask],
            );
        crate::object::layout_probe::verify_row_colours(&record);
        debug_assert_eq!(row.facts, record.facts_key_with_keys(keys as u64));
        return declared_row_born(id, word, record, row.facts, keys_node, keys as u64);
    }
    let mut record = declared_record(
        keys as u64,
        keys_node,
        DeclaredFacts {
            key_count,
            slot_count,
            kind: ShapeObjectKind::Ordinary,
            proto_id,
            summary: (row.flags & DESC_ROW_SUMMARY_MASK) as u8,
            rep,
            integrity: 0,
        },
        family_desc_index_plus_one,
        0,
    );
    #[cfg(test)]
    let enum_bits = if DESC_ROW_SABOTAGE.with(|s| s.get()) {
        0
    } else {
        row.enum_bits
    };
    #[cfg(not(test))]
    let enum_bits = row.enum_bits;
    let facts = shapes_store::ListFacts::of_image_list(
        row.flags & DESC_ROW_NO_FUNCTION_METHOD != 0,
        row.flags & DESC_ROW_ELEMENT_DESCRIPTORS != 0,
        enum_bits,
    );
    record.proto_cell = cell;
    record.shape_id = id;
    record.layout_word = word;
    record.refresh_positional();
    record.refresh_key_list_facts(&facts);
    record.refresh_runtime_base(word);
    record.probe = 0;
    // R-ROW-COLOUR-FINAL: the row's masks, final under the driver's colouring.
    [record.colour_mask, record.colour_store_mask] = crate::object::layout_probe::born_row_colours(
        keys,
        key_count,
        true,
        [row.colour_mask, row.colour_store_mask],
    );
    crate::object::layout_probe::verify_row_colours(&record);
    debug_assert_eq!(row.facts, record.facts_key_with_keys(keys as u64));
    declared_row_born(id, word, record, row.facts, keys_node, keys as u64)
}

/// [`birth_declared_row`]'s placement: the record at its static word, then
/// indexed under its facts key and appended to its list's family. False,
/// with nothing published, when the slab refuses the birth.
///
/// # Safety
/// As [`birth_declared_row`].
#[inline(always)]
unsafe fn declared_row_born(
    id: ShapeId,
    word: LayoutWord,
    record: ShapeRecord,
    facts: u64,
    keys_node: u32,
    keys: u64,
) -> bool {
    let table = &crate::state::state().shapes;
    if table.slab_mut().birth_static(id, word, record).is_err() {
        return false;
    }
    let mut inner = table.inner.borrow_mut();
    inner.facts_push_front_fresh(facts, word);
    inner.family_append_fresh(keys_node, keys, word);
    true
}

/// `PERRY_SEED_IMAGE_VERIFY` (and tests): the record a band descriptor row
/// bore under `word` against the one [`install_declared_layout`] computes for
/// the same inputs (the summary read from the list, every list derivation by
/// `ShapeSlab::written`), and its presence under its facts key and in its
/// list's family. `None`: equal.
///
/// # Safety
/// As [`birth_declared_row`], for a row it bore.
#[cold]
#[inline(never)]
pub(crate) unsafe fn born_declared_row_differs(word: LayoutWord, facts: u64) -> Option<String> {
    let Some(born) = ShapeSlab::agent_record_for_word_present(word) else {
        return Some("no record under the word".into());
    };
    let born = *born;
    let fresh = declared_record(
        born.keys,
        born.keys_node(),
        DeclaredFacts {
            key_count: born.logical_key_count,
            slot_count: born.live_inline_slot_count,
            kind: born.object_kind(),
            proto_id: born.proto_id,
            summary: crate::object::key_attrs::keys_summary(
                born.keys as usize as *const crate::ArrayHeader,
                born.logical_key_count,
            ),
            rep: born.rep,
            integrity: born.integrity_flags(),
        },
        born.family_desc_index_plus_one(),
        born.semantic_generation,
    );
    let table = &crate::state::state().shapes;
    let computed = table
        .slab_mut()
        .written(born.shape_id.0, born.layout_word, fresh);
    if computed != born {
        return Some(format!("born {born:?}\ncomputed {computed:?}"));
    }
    if born.facts_key_with_keys(born.keys) != facts {
        return Some("facts key".into());
    }
    let inner = table.inner.borrow();
    if !inner
        .by_facts
        .get(&facts)
        .is_some_and(|ids| ids.as_slice().contains(&word))
    {
        return Some("exact-facts index".into());
    }
    drop(inner);
    if crate::object::canonical_keys::with_list_shapes(born.keys_node(), |l| {
        l.family.as_slice().contains(&word)
    }) != Some(true)
    {
        return Some("family".into());
    }
    None
}

/// A semantic generation no other shape carries: a carried prototype
/// layout's (`layout_desc::PROTOTYPE_IMAGE_VARIANT`), so that layout is
/// disjoint from every unmarked object's, as a prototype mark's transition
/// makes it.
pub(crate) fn fresh_semantic_generation() -> u64 {
    let generation = SHAPE_SEMANTIC_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if generation == 0 {
        shape_id_exhausted_abort();
    }
    generation
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F2 #8: repeated agreeing static requests keep one entry per word in
    /// by_facts and families.
    #[test]
    fn repeated_agreeing_static_requests_do_not_duplicate_index_entries() {
        crate::test_support::bootstrap_test_thread();
        let id = allocate_declared_layout_id(PROTO_ID_DEFAULT);
        let word = crate::codegen_abi::LayoutWord::new(crate::codegen_abi::LayoutRow(3001), 0, 0)
            .unwrap()
            .0;
        for _ in 0..3 {
            unsafe {
                install_declared_layout(
                    id,
                    crate::codegen_abi::LayoutWord(word),
                    0,
                    crate::object::ObjectKeys::NONE,
                    DeclaredFacts {
                        key_count: 0,
                        slot_count: 0,
                        kind: ShapeObjectKind::Ordinary,
                        proto_id: PROTO_ID_DEFAULT,
                        summary: 0,
                        rep: 0,
                        integrity: 0,
                    },
                    0,
                );
            }
        }
        let table = &crate::state::state().shapes;
        let inner = table.inner.borrow();
        let in_facts: usize = inner
            .by_facts
            .values()
            .map(|ids| {
                ids.as_slice()
                    .iter()
                    .filter(|&&w| w == crate::codegen_abi::LayoutWord(word))
                    .count()
            })
            .sum();
        let mut in_families: usize = inner
            .owned_families
            .values()
            .map(|ids| {
                ids.as_slice()
                    .iter()
                    .filter(|&&w| w == crate::codegen_abi::LayoutWord(word))
                    .count()
            })
            .sum();
        in_families += inner
            .keyless_family
            .as_slice()
            .iter()
            .filter(|&&w| w == crate::codegen_abi::LayoutWord(word))
            .count();
        crate::object::canonical_keys::for_each_list_shapes(|_, _, list| {
            in_families += list
                .family
                .as_slice()
                .iter()
                .filter(|&&w| w == crate::codegen_abi::LayoutWord(word))
                .count();
        });
        assert_eq!((in_facts, in_families), (1, 1));
    }

    /// R-ROW-IMAGE (desc rows): the driver's descriptor row record
    /// (`desc_seed_row`) is the record `birth_declared_row` derives, field
    /// for field, over summaries, list facts, widths, reps and prototypes.
    /// (`keys` is a word below the receiver floor, so the list reads answer
    /// "no slot table"; an optional key with every key inline would read the
    /// list and is left to `a_desc_image_row_is_the_computed_record`.)
    #[test]
    fn the_desc_row_image_record_is_the_derived_record() {
        use crate::object::key_attrs as ka;
        use perry_abi::facts::{ENUM_ANY, ENUM_INDEX_KEY, ENUM_INTERNAL_KEY};
        let keys = 0x1000u64;
        let mut checked = 0;
        for summary in [
            0,
            ka::SUMMARY_NON_WRITABLE,
            ka::SUMMARY_NON_ENUMERABLE,
            ka::SUMMARY_NON_CONFIGURABLE,
            ka::SUMMARY_NON_ENUMERABLE | ka::SUMMARY_NON_CONFIGURABLE,
            ka::SUMMARY_PRIVATE | ka::SUMMARY_NON_ENUMERABLE,
            ka::SUMMARY_ACCESSOR,
            ka::SUMMARY_HOLES,
        ] {
            for (count, slots) in [(2u32, 2u32), (3, 2), (1, 4), (5, 0)] {
                if summary & ka::SUMMARY_HOLES != 0 && count <= slots {
                    continue;
                }
                for enum_bits in [ENUM_ANY, 0, ENUM_ANY | ENUM_INDEX_KEY, ENUM_INTERNAL_KEY] {
                    for (no_fn, element) in [(true, false), (false, true), (false, false)] {
                        for rep in [0u64, 1, 2, 5]
                            .into_iter()
                            .filter(|&r| crate::object::field_rep::is_valid(r))
                        {
                            for proto in [PROTO_ID_DEFAULT, PROTO_ID_CLASS | 7] {
                                let node = 41;
                                let colours = [[1 << 3, 0], [1 << 3, 1]];
                                let mut derived = declared_record(
                                    keys,
                                    node,
                                    DeclaredFacts {
                                        key_count: count,
                                        slot_count: slots,
                                        kind: ShapeObjectKind::Ordinary,
                                        proto_id: proto,
                                        summary,
                                        rep,
                                        integrity: 0,
                                    },
                                    0,
                                    0,
                                );
                                derived.refresh_positional();
                                derived.refresh_key_list_facts(
                                    &shapes_store::ListFacts::of_image_list(
                                        no_fn, element, enum_bits,
                                    ),
                                );
                                derived.probe = 0;
                                [derived.colour_mask, derived.colour_store_mask] = colours;
                                let mut image =
                                    ShapeRecord::from_abi(perry_abi::shape_record::desc_seed_row(
                                        perry_abi::shape_record::DescRowInputs {
                                            count,
                                            slot_count: slots,
                                            rep,
                                            node,
                                            proto_id: proto,
                                            summary,
                                            no_function_method: no_fn,
                                            element_descriptors: element,
                                            enum_bits,
                                            mapped: false,
                                            optional_trail: false,
                                            colour_mask: colours[0],
                                            colour_store_mask: colours[1],
                                        },
                                    ));
                                image.keys = keys;
                                assert_eq!(
                                    image, derived,
                                    "summary {summary:#x} count {count} slots {slots} enum {enum_bits:#x} no_fn {no_fn} element {element} rep {rep} proto {proto:#x}"
                                );
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 500, "{checked}");
    }
}
