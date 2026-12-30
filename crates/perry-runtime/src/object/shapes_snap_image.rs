use super::*;
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

/// Image run: the shape state at one point, for the exact begin-to-cut accounting
/// (`snap_image_shape_delta`): every present record's identity and state bytes in id
/// order, and the id and generation counters.
pub(crate) struct SnapShapeState {
    records: Vec<(u32, Vec<u8>)>,
    next: [u32; 4],
    exotic: [u32; 4],
    semantic: u64,
    /// The counters of the unique prototype identities and of the prototype serials.
    /// Only the image capture reads them.
    #[cfg_attr(
        not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")),
        allow(dead_code) // read only by the linux x86_64 gnu image capture
    )]
    unique: u64,
    #[cfg_attr(
        not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")),
        allow(dead_code) // read only by the linux x86_64 gnu image capture
    )]
    serial: u64,
}

/// What changed in the shape state between two [`SnapShapeState`]s. A record is minted
/// when its id is absent at begin, changed when it exists at both and its state bytes
/// differ, retired when it is absent at the cut.
#[cfg_attr(test, derive(Clone, Copy, Default, PartialEq, Eq, Debug))]
pub(crate) struct SnapShapeDelta {
    /// Minted records by id band: static (compile-time ids), ordinary, dictionary, exotic.
    pub minted: [u32; 4],
    pub changed: u32,
    pub retired: u32,
    /// Ids drawn from the ordinary and the exotic counters (a counter that moved to
    /// another kind granule counts from the granule start), and semantic generations.
    pub drawn: u32,
    pub generations: u32,
}

pub(crate) fn snap_image_delta_minted_total(d: &SnapShapeDelta) -> u32 {
    d.minted.iter().sum()
}

/// Any shape state changed: the image has no form for it.
pub(crate) fn snap_image_delta_any(d: &SnapShapeDelta) -> bool {
    snap_image_delta_minted_total(d) != 0
        || d.changed != 0
        || d.retired != 0
        || d.drawn != 0
        || d.generations != 0
}

fn snap_image_id_band(id: u32) -> usize {
    if id < STATIC_SHAPE_ID_END {
        0
    } else if id < SITE_SHAPE_ID_END {
        1
    } else if id < EXOTIC_SHAPE_ID_BASE {
        2
    } else {
        3
    }
}

pub(crate) fn snap_image_shape_state() -> SnapShapeState {
    use std::sync::atomic::Ordering::Relaxed;
    let slab = crate::state::state().shapes.slab();
    let mut records = Vec::with_capacity(slab.len());
    slab.for_each(|id, p| {
        // SAFETY: a present record of this agent's slab.
        records.push((id.0, unsafe { &*p }.snap_image_state()));
    });
    crate::cold_sort::sort_by_key(&mut records, |r| r.0);
    SnapShapeState {
        records,
        next: std::array::from_fn(|i| SHAPE_ID_NEXT[i].load(Relaxed)),
        exotic: std::array::from_fn(|i| EXOTIC_SHAPE_ID_NEXT[i].load(Relaxed)),
        semantic: SHAPE_SEMANTIC_NEXT.load(Relaxed),
        unique: PROTO_ID_UNIQUE_NEXT.load(Relaxed),
        serial: crate::object::proto_validity::snap_image_prototype_serial_next(),
    }
}

/// How a minted record was born, from its id band, its row and whether its word is a runtime layout's.
pub(crate) fn snap_image_mint_route_of(id: u32, row: u32, runtime: bool) -> u8 {
    use crate::snap_image::format as f;
    if snap_image_id_band(id) == 0 {
        return f::MINT_ROUTE_STATIC;
    }
    if row >= DYNAMIC_BASE_ROWS {
        return f::MINT_ROUTE_DYNAMIC;
    }
    if runtime {
        return f::MINT_ROUTE_RUNTIME;
    }
    f::MINT_ROUTE_LAZY
}

pub(crate) fn snap_image_mint_route(id: u32, word: u32) -> u8 {
    snap_image_mint_route_of(
        id,
        LayoutWord(word).row().0,
        crate::object::layout_desc::snap_image_runtime_layout_word(word),
    )
}

/// Whether two dynamic rows in mint order leave a gap: the next row follows, or a chunk ended
/// (rows are claimed in chunks that start at multiples of the chunk size from the first dynamic row).
pub(crate) fn snap_image_mint_row_jumps(prev: u32, row: u32) -> bool {
    row != prev + 1
        && !(row > prev
            && (prev + 1)
                .wrapping_sub(DYNAMIC_BASE_ROWS)
                .is_multiple_of(shapes_store::DYNAMIC_CHUNK_ROWS)
            && row
                .wrapping_sub(DYNAMIC_BASE_ROWS)
                .is_multiple_of(shapes_store::DYNAMIC_CHUNK_ROWS))
}

/// A record minted by a slot-list successor: it has holes, or the family of its key list is not
/// exactly the set of records that carry the keys (both sorted).
pub(crate) fn snap_image_mint_successor(holes: u32, family: &[u32], carriers: &[u32]) -> bool {
    holes != 0 || family != carriers
}

/// Per record of the mint record (`MINT_FLAG_*`): minted by a successor, keys a canonical list,
/// leaves a row gap behind the dynamic row before it.
pub(crate) fn snap_image_mint_replay_flags(recs: &[crate::snap_image::format::MintRec]) -> Vec<u8> {
    use crate::snap_image::format as f;
    let table = &crate::state::state().shapes;
    let mut carriers: Vec<(u64, u32)> = Vec::new();
    table.slab().for_each(|_, p| {
        // SAFETY: a present record of this agent's slab.
        let r = unsafe { &*p };
        carriers.push((
            shapes_store::list_identity(r.keys_node(), r.keys),
            r.layout_word.0,
        ));
    });
    carriers.sort_unstable();
    let inner = table.inner.borrow();
    let mut out = Vec::new();
    let mut prev: Option<u32> = None;
    for r in recs {
        let mut flags = 0u8;
        let identity = shapes_store::list_identity(r.node, r.keys);
        let mut family: Vec<u32> = Vec::new();
        snap_image_family_words(&inner, r.node, r.keys, &mut family);
        family.sort_unstable();
        let mut set: Vec<u32> = Vec::new();
        let mut j = carriers.partition_point(|c| c.0 < identity);
        while j < carriers.len() && carriers[j].0 == identity {
            set.push(carriers[j].1);
            j += 1;
        }
        if snap_image_mint_successor(r.holes, &family, &set) {
            flags |= f::MINT_FLAG_SUCCESSOR;
        }
        if r.node != NO_NODE {
            flags |= f::MINT_FLAG_CANONICAL;
        }
        if r.route == f::MINT_ROUTE_DYNAMIC {
            let row = LayoutWord(r.word).row().0;
            if prev.is_some_and(|p| snap_image_mint_row_jumps(p, row)) {
                flags |= f::MINT_FLAG_ROW_GAP;
            }
            prev = Some(row);
        }
        out.push(flags);
    }
    out
}

/// The words of the family of the list (node, keys), appended to out. A free function
/// beside ShapeTableInner::family_ids, so that method keeps its two callers.
#[inline(never)]
fn snap_image_family_words(inner: &ShapeTableInner, node: u32, keys: u64, out: &mut Vec<u32>) {
    if node != NO_NODE {
        if keys == 0 {
            for w in inner.keyless_family.as_slice() {
                out.push(w.0);
            }
            return;
        }
        let found = crate::object::canonical_keys::with_list_shapes(node, |l| {
            for w in l.family.as_slice() {
                out.push(w.0);
            }
        });
        if found.is_some() {
            return;
        }
    }
    if let Some(ids) = inner.owned_families.get(&keys) {
        for w in ids.as_slice() {
            out.push(w.0);
        }
    }
}

/// How far the unique-prototype and prototype-serial counters moved since `a`.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) fn snap_image_mint_counters_moved(a: &SnapShapeState) -> (u64, u64) {
    let now = snap_image_shape_state_counters();
    (now.0.wrapping_sub(a.unique), now.1.wrapping_sub(a.serial))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn snap_image_shape_state_counters() -> (u64, u64) {
    (
        PROTO_ID_UNIQUE_NEXT.load(std::sync::atomic::Ordering::Relaxed),
        crate::object::proto_validity::snap_image_prototype_serial_next(),
    )
}

/// Ids drawn between two readings of one counter (a counter that moved to another kind
/// granule counts from the granule start). Not inlined: the eight calls stay scalar, since
/// a vectorised form leaves 16-byte constants in the constant section of every binary that
/// links the runtime.
#[inline(never)]
fn snap_image_id_steps(old: u32, new: u32) -> u32 {
    if old >> SHAPE_ID_KIND_SHIFT == new >> SHAPE_ID_KIND_SHIFT {
        new.wrapping_sub(old)
    } else {
        new - (new >> SHAPE_ID_KIND_SHIFT << SHAPE_ID_KIND_SHIFT)
    }
}

pub(crate) fn snap_image_shape_delta(a: &SnapShapeState, b: &SnapShapeState) -> SnapShapeDelta {
    let mut d = SnapShapeDelta {
        minted: [0; 4],
        changed: 0,
        retired: 0,
        drawn: 0,
        generations: 0,
    };
    let (mut i, mut j) = (0, 0);
    while i < a.records.len() || j < b.records.len() {
        let ka = a.records.get(i).map(|r| r.0);
        let kb = b.records.get(j).map(|r| r.0);
        match (ka, kb) {
            (Some(x), Some(y)) if x == y => {
                d.changed += u32::from(a.records[i].1 != b.records[j].1);
                i += 1;
                j += 1;
            }
            (Some(x), Some(y)) if x < y => {
                d.retired += 1;
                i += 1;
            }
            (Some(_), None) => {
                d.retired += 1;
                i += 1;
            }
            (_, Some(y)) => {
                d.minted[snap_image_id_band(y)] += 1;
                j += 1;
            }
            (None, None) => break,
        }
    }
    d.drawn = snap_image_id_steps(a.next[0], b.next[0])
        + snap_image_id_steps(a.next[1], b.next[1])
        + snap_image_id_steps(a.next[2], b.next[2])
        + snap_image_id_steps(a.next[3], b.next[3])
        + snap_image_id_steps(a.exotic[0], b.exotic[0])
        + snap_image_id_steps(a.exotic[1], b.exotic[1])
        + snap_image_id_steps(a.exotic[2], b.exotic[2])
        + snap_image_id_steps(a.exotic[3], b.exotic[3]);
    d.generations = b.semantic.wrapping_sub(a.semantic) as u32;
    d
}

/// The records minted since `a`, in mint order: dynamic rows by row (rows only grow, so row
/// order is mint order), then static records by id.
pub(crate) fn snap_image_mint_collect(
    a: &SnapShapeState,
) -> Vec<crate::snap_image::format::MintRec> {
    let mut v = Vec::new();
    crate::state::state().shapes.slab().for_each(|id, p| {
        if a.records.binary_search_by_key(&id.0, |r| r.0).is_err() {
            // SAFETY: a present record of this agent's slab.
            v.push(unsafe { &*p }.snap_image_mint());
        }
    });
    let mut keys: Vec<(u32, u32)> = Vec::new();
    for m in &v {
        keys.push((m.id, LayoutWord(m.word).row().0));
    }
    let order = snap_image_mint_order(&keys);
    let mut slots: Vec<Option<crate::snap_image::format::MintRec>> =
        v.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(order.len());
    for i in order {
        if let Some(m) = slots[i].take() {
            out.push(m);
        }
    }
    out
}

/// The counter family of a non-static id: the ordinary kinds, then the exotic kinds.
fn snap_image_mint_family(id: u32) -> usize {
    (id & SHAPE_ID_KIND_MASK) as usize >> SHAPE_ID_KIND_SHIFT
        | usize::from(snap_image_id_band(id) == 3) << 2
}

/// Mint order of records given as (id, row). A record whose row comes from the dynamic
/// allocator (row at or above the first dynamic row) is placed by row. A lazy image row
/// (a lower row, taken from its descriptor) is placed by its draw: directly before the
/// first dynamic record of its own counter family with a larger id, or at the end of the
/// non-static records. Static-id records come last, by id.
fn snap_image_mint_order(keys: &[(u32, u32)]) -> Vec<usize> {
    let mut dynamic: Vec<usize> = Vec::new();
    let mut lazy: [Vec<usize>; 8] = Default::default();
    let mut statics: Vec<usize> = Vec::new();
    for (i, &(id, row)) in keys.iter().enumerate() {
        if snap_image_id_band(id) == 0 {
            statics.push(i);
        } else if row >= DYNAMIC_BASE_ROWS {
            dynamic.push(i);
        } else {
            lazy[snap_image_mint_family(id)].push(i);
        }
    }
    crate::cold_sort::sort_by_key(&mut dynamic, |&i| keys[i].1);
    crate::cold_sort::sort_by_key(&mut statics, |&i| keys[i].0);
    for l in lazy.iter_mut() {
        crate::cold_sort::sort_by_key(l, |&i| keys[i].0);
    }
    let mut cursor = [0usize; 8];
    let mut out = Vec::with_capacity(keys.len());
    for &d in &dynamic {
        let f = snap_image_mint_family(keys[d].0);
        while cursor[f] < lazy[f].len() && keys[lazy[f][cursor[f]]].0 < keys[d].0 {
            out.push(lazy[f][cursor[f]]);
            cursor[f] += 1;
        }
        out.push(d);
    }
    for f in 0..8 {
        while cursor[f] < lazy[f].len() {
            out.push(lazy[f][cursor[f]]);
            cursor[f] += 1;
        }
    }
    out.extend(statics);
    out
}

/// The first (id, row, descriptor names its word) in record order that breaks the mint
/// sequence: ids strictly increase within a counter family over every non-static record,
/// rows strictly increase over the dynamic-row records only, and a lazy image row's
/// descriptor must name its word. Returns the index and the reason.
fn snap_image_mint_sequence_bad(seq: &[(u32, u32, bool)]) -> Option<(usize, u32)> {
    use crate::snap_image::format as f;
    let mut last_row = 0u32;
    let mut last_id = [0u32; 8];
    for (i, &(id, row, named)) in seq.iter().enumerate() {
        let band = snap_image_id_band(id);
        if band == 0 || band == 2 {
            continue;
        }
        let family = snap_image_mint_family(id);
        if id <= last_id[family] {
            return Some((i, f::MINT_BAD_ORDER));
        }
        last_id[family] = id;
        if row >= DYNAMIC_BASE_ROWS {
            if row <= last_row {
                return Some((i, f::MINT_BAD_ORDER));
            }
            last_row = row;
        } else if !named {
            return Some((i, f::MINT_BAD_LAZY_ROW));
        }
    }
    None
}

/// Whether a table rebuilt from the mint record equals the live one: the first record that
/// differs and why (`format::MINT_BAD_*`), or `None`. A record is rebuilt through the
/// runtime's own identity lookup (the probe half of the mint: its facts reach the recorded
/// word) and its recorded state is read against the live record's.
pub(crate) fn snap_image_mint_check(
    recs: &[crate::snap_image::format::MintRec],
) -> Option<(usize, u32)> {
    use crate::snap_image::format as f;
    let slab = crate::state::state().shapes.slab();
    let mut seq: Vec<(u32, u32, bool)> = Vec::with_capacity(recs.len());
    for (i, r) in recs.iter().enumerate() {
        let band = snap_image_id_band(r.id);
        if band == 2 {
            return Some((i, f::MINT_BAD_DICTIONARY));
        }
        // A ConstFn lane is part of the lookup key the probe does not take.
        if r.constfn.is_empty() {
            let found = shape_descriptor_find_with_rep(
                r.keys as usize as *const ArrayHeader,
                LayoutFacts {
                    logical_key_count: r.logical,
                    live_inline_slot_count: r.live,
                    semantic_generation: r.generation,
                    object_kind: shapes_store::snap_image_kind_of_code(r.kind),
                    hole_count: r.holes,
                    proto_id: r.proto_id,
                },
                r.summary,
                r.rep,
                &r.brands,
                r.integrity,
            );
            if found != Some(LayoutWord(r.word)) {
                return Some((i, f::MINT_BAD_IDENTITY));
            }
        }
        let Some(p) = slab.record_ptr(ShapeId(r.id)) else {
            return Some((i, f::MINT_BAD_FIELDS));
        };
        // SAFETY: a present record of this agent's slab.
        let live = unsafe { &*p };
        if live.snap_image_mint() != *r {
            return Some((i, f::MINT_BAD_FIELDS));
        }
        let row = LayoutWord(r.word).row().0;
        let named = row >= DYNAMIC_BASE_ROWS
            || crate::object::layout_desc::snap_image_static_row_names_word(r.word);
        seq.push((r.id, row, named));
    }
    snap_image_mint_sequence_bad(&seq)
}

#[cfg(test)]
#[path = "shapes_snap_image_delta_tests.rs"]
mod snap_image_delta_tests;

/// Image replay (R1): position the id counter of `id`'s family so that its next draw is `id`.
#[cfg(test)]
pub(crate) fn snap_image_set_id_next(id: u32) -> bool {
    let f = snap_image_mint_family(id);
    let c = match f.checked_sub(4) {
        None => SHAPE_ID_NEXT.get(f),
        Some(e) => EXOTIC_SHAPE_ID_NEXT.get(e),
    };
    c.map(|c| c.store(id, std::sync::atomic::Ordering::Relaxed))
        .is_some()
}

/// Image replay (R1): position the semantic-generation counter so that its next draw is `generation`.
#[cfg(test)]
pub(crate) fn snap_image_set_semantic_next(generation: u64) {
    SHAPE_SEMANTIC_NEXT.store(generation, std::sync::atomic::Ordering::Relaxed);
}

/// Image replay (R1): whether this agent's table holds a record with id `id`.
#[cfg(test)]
pub(crate) fn snap_image_id_present(id: u32) -> bool {
    shape_descriptor_by_id(ShapeId(id)).is_some()
}

/// Image replay (R1): mint the dynamic (or, `requested`, static-id) record `r` on the key list at
/// `keys` through the runtime's mint; the word it returns.
#[cfg(test)]
pub(crate) fn snap_image_mint_dynamic(
    r: &crate::snap_image::format::MintRec,
    keys: usize,
    requested: Option<ShapeId>,
) -> Option<u32> {
    let kind = shapes_store::snap_image_kind_of_code(r.kind);
    let word = if r.constfn.is_empty() {
        shape_descriptor_ensure_with_rep(
            keys as *const ArrayHeader,
            LayoutFacts {
                logical_key_count: r.logical,
                live_inline_slot_count: r.live,
                semantic_generation: r.generation,
                object_kind: kind,
                hole_count: r.holes,
                proto_id: r.proto_id,
            },
            ReceiverFacts {
                integrity_flags: r.integrity,
                extra_summary: r.summary,
                brands: BrandList::copy_of(&r.brands),
            },
            r.rep,
            requested,
        )
    } else {
        let infos: Vec<shapes_store::ConstFnSlotInfo> = r
            .constfn
            .iter()
            .map(|&(slot, info)| shapes_store::ConstFnSlotInfo { slot, info })
            .collect();
        shape_descriptor_intern_with_special(
            keys as *const ArrayHeader,
            LayoutFacts {
                logical_key_count: r.logical,
                live_inline_slot_count: r.live,
                semantic_generation: r.generation,
                object_kind: kind,
                hole_count: r.holes,
                proto_id: r.proto_id,
            },
            LaneFacts {
                summary: r.summary,
                rep: r.rep,
                infos: &infos,
                brands: &r.brands,
            },
            requested,
            r.integrity,
        )
    };
    word.ok().map(|w| w.0)
}

/// Image replay (R1): the live record of `word` as a mint-record entry.
#[cfg(test)]
pub(crate) fn snap_image_mint_of_word(word: u32) -> Option<crate::snap_image::format::MintRec> {
    let rec = shape_record_for_word(LayoutWord(word))?;
    // SAFETY: a live record of this agent's slab.
    Some(unsafe { &*rec.0.as_ptr() }.snap_image_mint())
}

/// Image replay (R1, pass 2): set the six handles of the record of `word`; false when it is gone.
#[cfg(test)]
pub(crate) fn snap_image_set_handles(word: u32, handles: [u32; 6]) -> bool {
    let Some(rec) = shape_record_for_word(LayoutWord(word)) else {
        return false;
    };
    // SAFETY: a live record of this agent's slab; one agent, one thread.
    unsafe { (*rec.0.as_ptr()).snap_image_set_handles(handles.map(LayoutWord)) };
    true
}

/// Image replay (R1): write the prototype identity word of `proto_id`.
#[cfg(test)]
pub(crate) fn snap_image_write_identity_word(proto_id: u64, bits: u64) {
    shapes_prototype::write_identity_word(proto_id, bits);
}

/// Image replay (R1): the process counters the shape mints draw from, as (name, address, bytes).
/// The image's changed data words hold their values at the cut.
#[cfg(test)]
pub(crate) fn snap_image_counter_cells() -> Vec<(String, usize, usize)> {
    let mut v = Vec::new();
    for (i, c) in SHAPE_ID_NEXT.iter().enumerate() {
        v.push((format!("shape id next {i}"), c.as_ptr() as usize, 4));
    }
    for (i, c) in EXOTIC_SHAPE_ID_NEXT.iter().enumerate() {
        v.push((format!("exotic shape id next {i}"), c.as_ptr() as usize, 4));
    }
    v.push((
        "semantic generation next".to_string(),
        SHAPE_SEMANTIC_NEXT.as_ptr() as usize,
        8,
    ));
    v.push((
        "unique prototype id next".to_string(),
        PROTO_ID_UNIQUE_NEXT.as_ptr() as usize,
        8,
    ));
    v.push((
        "shape chunk next".to_string(),
        shapes_store::snap_image_chunks_next_cell(),
        4,
    ));
    v.push((
        "prototype serial next".to_string(),
        crate::object::proto_validity::snap_image_prototype_serial_cell(),
        8,
    ));
    v
}

/// Test: draw one id from the counter of `proto_id`'s kind and drop it (a gap).
#[cfg(test)]
pub(crate) fn snap_image_test_waste_id(proto_id: u64) -> u32 {
    alloc_shape_id(proto_id).map_or(0, |i| i.0)
}
