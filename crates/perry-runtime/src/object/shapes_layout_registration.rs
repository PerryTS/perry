//! Startup adoption of declared layouts into the existing shape table.
use super::*;
use crate::codegen_abi::{LayoutWord, ShapeId};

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

pub(crate) unsafe fn install_declared_layout(
    id: ShapeId,
    word: LayoutWord,
    family_desc_index_plus_one: u32,
    list: crate::object::ObjectKeys,
    key_count: u32,
    slot_count: u32,
    kind: ShapeObjectKind,
    proto_id: u64,
    summary: u8,
    rep: u64,
    integrity: u16,
    generation: u64,
) {
    let table = &crate::state::state().shapes;
    let keys = list.arr();
    let keys_node = ShapeKeys::from(list).resolved_node(key_count);
    let record = declared_record(
        keys as u64,
        keys_node,
        key_count,
        slot_count,
        kind,
        proto_id,
        summary,
        rep,
        integrity,
        family_desc_index_plus_one,
        generation,
    );
    let facts = shapes_store::integrity_facts_key(
        shapes_store::facts_key_proto_with_special(
            shapes_store::list_identity(keys_node, keys as u64),
            key_count,
            slot_count,
            generation,
            kind,
            0,
            proto_id,
            summary,
            rep,
            &[],
            &[],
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
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn declared_record(
    keys: u64,
    keys_node: u32,
    key_count: u32,
    slot_count: u32,
    kind: ShapeObjectKind,
    proto_id: u64,
    summary: u8,
    rep: u64,
    integrity: u16,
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
/// # Safety
/// `list` is the row's live image list on its band node; GC is suppressed.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(crate) unsafe fn birth_declared_row(
    id: ShapeId,
    word: LayoutWord,
    family_desc_index_plus_one: u32,
    list: crate::object::ObjectKeys,
    key_count: u32,
    slot_count: u32,
    proto_id: u64,
    rep: u64,
    row: &crate::codegen_abi::PerryBandDescRowV1,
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
    let mut record = declared_record(
        keys as u64,
        keys_node,
        key_count,
        slot_count,
        ShapeObjectKind::Ordinary,
        proto_id,
        (row.flags & DESC_ROW_SUMMARY_MASK) as u8,
        rep,
        0,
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
    let table = &crate::state::state().shapes;
    if table.slab_mut().birth_static(id, word, record).is_err() {
        return false;
    }
    let mut inner = table.inner.borrow_mut();
    inner.facts_push_front_fresh(row.facts, word);
    inner.family_append_fresh(keys_node, keys as u64, word);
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
        born.logical_key_count,
        born.live_inline_slot_count,
        born.object_kind(),
        born.proto_id,
        crate::object::key_attrs::keys_summary(
            born.keys as usize as *const crate::ArrayHeader,
            born.logical_key_count,
        ),
        born.rep,
        born.integrity_flags(),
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
                    0,
                    0,
                    ShapeObjectKind::Ordinary,
                    PROTO_ID_DEFAULT,
                    0,
                    0,
                    0,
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
}
