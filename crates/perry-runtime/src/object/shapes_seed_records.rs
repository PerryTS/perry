//! SEEDLINK S3 (R-SEED-BORN): the program's plain seed records born from the
//! seed image's rows. A row carries what the driver computes with the shared
//! rules (`perry_abi::facts`): the record's exact-facts key and its colour
//! masks. The shape id and word are the seed's request cell (the static band
//! the driver assigned by content), the keys its image list on its born node.
//! Birth writes the record from a PLAIN template, places it in the slab and
//! indexes it, with none of `write_record`'s derivations from the list: the
//! image proved the list plain, the prototype is the default (no identity
//! cell), and a plain list has no runtime base.
use super::*;
use crate::codegen_abi::{PerrySeedImageEntryV2, PerryStaticSeedV1};

/// Test-only breakages of record birth, each with a test that must fail
/// under it (the sabotage twins). Never set outside tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SeedRecordSabotage {
    /// The born record is not entered in the exact-facts index.
    SkipFactsIndex,
    /// The row's colour masks are kept whole, bits no key of the list holds
    /// in this agent included.
    UnmaskedColours,
    /// The record is indexed under another facts key than its own.
    WrongFactsKey,
    /// The copied record carries one inline slot more than its row.
    CopiedWrongLive,
}

#[cfg(test)]
thread_local! {
    static SABOTAGE: std::cell::Cell<Option<SeedRecordSabotage>> =
        const { std::cell::Cell::new(None) };
}

/// Run `f` with record birth broken as `which`.
#[cfg(test)]
pub(crate) fn with_seed_record_sabotage<R>(which: SeedRecordSabotage, f: impl FnOnce() -> R) -> R {
    SABOTAGE.with(|s| s.set(Some(which)));
    let out = f();
    SABOTAGE.with(|s| s.set(None));
    out
}

#[cfg(test)]
fn sabotaged(which: SeedRecordSabotage) -> bool {
    SABOTAGE.with(|s| s.get()) == Some(which)
}
#[cfg(not(test))]
#[inline(always)]
fn sabotaged(_: SeedRecordSabotage) -> bool {
    false
}

/// Birth the record of every imaged row (`SEED_RECORD_IMAGED`) of the
/// program's seeds into this agent's slab and indexes; bit `i` of `born` is
/// set for each seed `i` born here. A row birth cannot take (its identity or
/// row already present, its list not the canonical one) is left to
/// `install_seed`, which publishes it as before. Returns the number born.
///
/// # Safety
/// `seeds` and `entries` are the program's seeds and their image entries;
/// the agent's trie was born from the same image (`birth_seed_nodes`); GC is
/// suppressed.
///
/// R-STATIC-BAND S1: with `adopted` (the primary adopted the program's band),
/// the exact-facts buckets and the node families of every imaged row are
/// already the band's (laid out by the driver with the same rules), so birth
/// only stamps and places the record; a row that cannot be born is then a
/// broken image (the band already indexes it).
/// R-ROW-IMAGE: the adopted band's image rows
/// (`PerryStaticBandV1::rows`): the static rows from `first`, as whole
/// records, and the seeds (one bit each) whose records they are.
#[derive(Clone, Copy)]
pub(crate) struct BandRows<'a> {
    pub(crate) first: u32,
    pub(crate) rows: &'a [ShapeRecord],
    pub(crate) seeds: &'a [u64],
}

impl BandRows<'static> {
    /// The image rows of `band`, a program band of `seeds` seeds; `None`
    /// when the driver wrote none.
    ///
    /// # Safety
    /// `band` is the program's static band.
    pub(crate) unsafe fn of(
        band: &'static crate::codegen_abi::PerryStaticBandV1,
        seeds: usize,
    ) -> Option<Self> {
        if band.rows.is_null() || band.row_seeds.is_null() {
            return None;
        }
        // SAFETY: the driver's arrays; a record and its image row are one
        // layout (`ShapeRecord::from_abi`).
        Some(BandRows {
            first: band.row_first,
            rows: std::slice::from_raw_parts(
                band.rows.cast::<ShapeRecord>(),
                band.row_count as usize,
            ),
            seeds: std::slice::from_raw_parts(band.row_seeds, seeds.div_ceil(64)),
        })
    }
}

/// `PERRY_SEED_IMAGE_VERIFY` (R-ROW-IMAGE): the copied record of seed
/// `seed` (`copied`, the slab's) against the record birth stamps for it
/// (`stamped`); the seed must be one of the image rows' (`seeds`).
pub(crate) fn image_row_differs(
    seeds: &[u64],
    seed: usize,
    copied: Option<ShapeRecord>,
    stamped: &ShapeRecord,
) -> Option<&'static str> {
    if seeds
        .get(seed / 64)
        .is_none_or(|word| word >> (seed % 64) & 1 == 0)
    {
        return Some("the seed is not one of the image rows");
    }
    match copied {
        None => Some("no record was copied"),
        Some(copied) if copied != *stamped => {
            eprintln!("copied   {copied:?}\nstamped  {stamped:?}");
            Some("record fields")
        }
        Some(_) => None,
    }
}

/// R-CLASS-ROW: the prototype identity a seed's record names: the default
/// one, or its class's. The driver gives a class its rows only when this is
/// the identity `class_proto_id` answers for it (one declaring module, not a
/// specialization).
#[inline(always)]
pub(crate) fn seed_proto_id(seed: &PerryStaticSeedV1) -> u64 {
    match seed.class_id {
        0 => PROTO_ID_DEFAULT,
        class_id => PROTO_ID_CLASS | u64::from(class_id),
    }
}

/// R-CLASS-ROW: `record`, stamped from a plain template, on its seed's
/// prototype identity, with this agent's word of it.
#[inline(always)]
fn on_seed_proto(record: &mut ShapeRecord, seed: &PerryStaticSeedV1, slab: &mut ShapeSlab) {
    if seed.class_id != 0 {
        record.proto_id = seed_proto_id(seed);
        record.proto_cell = slab.identity_cell(record.proto_id);
    }
}

/// R-CLASS-ROW: index the keyless class record [`birth_seed_records`] copied
/// (no trie node carries it, so the band names it nowhere): its exact-facts
/// bucket and this agent's keyless family.
///
/// # Safety
/// As [`birth_unbanded_row`]; the seed's record is present and not indexed.
pub(crate) unsafe fn index_keyless_class_row(
    seed: &PerryStaticSeedV1,
    entry: &PerrySeedImageEntryV2,
) {
    let word = LayoutWord((*seed.request).layout_word);
    let mut inner = crate::state::state().shapes.inner.borrow_mut();
    inner.facts_push_front_fresh(entry.facts, word);
    inner.family_append_fresh(crate::object::canonical_keys::ROOT_NODE, 0, word);
}

/// R-CLASS-ROW: [`birth_unbanded_row`] of a keyless class content.
unsafe fn birth_keyless_class_row(seed: &PerryStaticSeedV1, entry: &PerrySeedImageEntryV2) -> bool {
    let (id, word) = request_cell(seed);
    let mut record = ShapeRecord::from_abi(perry_abi::shape_record::keyless_class_row(
        seed.class_id,
        seed.live,
        id,
        word,
    ));
    let table = &crate::state::state().shapes;
    let slab = table.slab_mut();
    record.proto_cell = slab.identity_cell(record.proto_id);
    if slab.birth_static(id, word, record).is_err() {
        return false;
    }
    index_keyless_class_row(seed, entry);
    if crate::object::canonical_keys::seed_image_verifies()
        && let Some(what) = seed_record_mint_differs(seed, word)
    {
        crate::object::canonical_keys::broken_seed_image(&format!(
            "a keyless class record differs: {what}"
        ));
    }
    true
}

pub(crate) unsafe fn birth_seed_records(
    seeds: &[PerryStaticSeedV1],
    entries: &[PerrySeedImageEntryV2],
    born: &mut [u64],
    adopted: bool,
    rows: Option<BandRows<'_>>,
) -> u32 {
    use crate::codegen_abi::{
        LAYOUT_KIND_PLAIN, SEED_IMAGE_NO_NODE, SEED_KEYS_PLAIN, SEED_RECORD_IMAGED,
    };
    use crate::object::canonical_keys as ck;
    debug_assert!(crate::gc::gc_is_suppressed());
    let templates = ShapeRecord::plain_seed_list_templates();
    #[cfg(debug_assertions)]
    let slow_template = ShapeRecord::plain_seed_template();
    let table = &crate::state::state().shapes;
    let verify = ck::seed_image_verifies();
    let proof = ck::SharedLayout::shape_cache_entry();
    let mut count = 0;
    // R-STATIC-BAND S4.5 (R-RECORD-IMAGE): the primary that adopted the band
    // copies each row (`copy_row`): the band is the driver's, so none of the
    // proofs below run for it; verify mode runs them on every copied row.
    let copy_row = adopted && !verify;
    let driver_colours = crate::object::layout_probe::driver_colouring().is_some();
    // R-ROW-IMAGE: under the driver's colouring the adopted band's image rows
    // ARE these records: one stride pass copies and places them all, and the
    // loop below runs only in verify mode, as the check of every copied row.
    let rows = rows.filter(|_| adopted && driver_colours);
    let mut placed = 0;
    if let Some(rows) = rows {
        if verify && let Some(what) = table.slab().static_rows_refused(rows.first, rows.rows) {
            eprintln!(
                "Perry internal error: an adopted band's image rows cannot be copied: {what}"
            );
            ck::broken_seed_image("the adopted band's image rows cannot be copied");
        }
        placed = match table.slab_mut().copy_static_rows(rows.first, rows.rows) {
            Ok(placed) => placed,
            Err(what) => ck::broken_seed_image(what),
        };
        for (word, image) in born.iter_mut().zip(rows.seeds) {
            *word |= image;
        }
        if !verify {
            return placed;
        }
    }
    // Verify after an adoption: the buckets and families birth would have
    // written, by the computed rules, to diff against the band's.
    let mut expected_facts: Vec<(u64, IdList)> = Vec::new();
    let mut expected_families: Vec<(u32, IdList)> = Vec::new();
    let mut constfn_count = 0;
    // The band's families append the plain rows before the ConstFn rows.
    let all = seeds.iter().zip(entries).enumerate();
    let plain = all.clone().filter(|(_, (seed, _))| seed.constfn_count == 0);
    for (i, (seed, entry)) in plain.chain(all.filter(|(_, (seed, _))| seed.constfn_count != 0)) {
        if entry.flags & SEED_RECORD_IMAGED == 0
            || entry.flags & crate::codegen_abi::SEED_RECORD_UNBANDED != 0
        {
            // R-CLASS-ROW, verify mode: a keyless class row was copied with
            // the band's (its indexes follow in seed order).
            if seed.key_count == 0 && born[i / 64] >> (i % 64) & 1 != 0 {
                if let Some(what) = seed_record_mint_differs(seed, request_cell(seed).1) {
                    ck::broken_seed_image(&format!("a keyless class image row differs: {what}"));
                }
                count += 1;
            }
            continue;
        }
        let n = seed.key_count;
        let Some(infos) = seed_bodies(seed) else {
            if adopted {
                ck::broken_seed_image("invalid ConstFn image bodies");
            }
            continue;
        };
        // The request cell holds the id the driver gave this content in the
        // static band, and its word; no counter is touched.
        let (id, word) = request_cell(seed);
        let node = if copy_row {
            // The adopted band published the row's node (image ordinal + 1)
            // on its list, run 0: the proof below would return them as is.
            entry.node.wrapping_add(1)
        } else {
            if n == 0
                || seed.list.is_null()
                || seed.request.is_null()
                || entry.flags & SEED_KEYS_PLAIN == 0
                || entry.node == SEED_IMAGE_NO_NODE
            {
                ck::broken_seed_image("an imaged record is not a plain list seed");
            }
            if !is_static_shape_id(id) || word.kind() != LAYOUT_KIND_PLAIN {
                ck::broken_seed_image("an imaged record is outside the static band or not PLAIN");
            }
            if !crate::object::field_rep::is_valid_with_special(seed.rep, 0) {
                ck::broken_seed_image("an imaged record's rep is not a plain seed's");
            }
            let keys = ck::seed_image_node_keys(
                &proof,
                entry.node,
                seed.list as *mut ArrayHeader,
                n,
                true,
            );
            if !std::ptr::eq(keys.view().arr().cast(), seed.list) {
                if adopted {
                    ck::broken_seed_image(
                        "an adopted band's imaged seed list is not its canonical list",
                    );
                }
                continue;
            }
            if adopted && keys.node() != entry.node.wrapping_add(1) {
                ck::broken_seed_image("an adopted band's imaged seed is not on its image node");
            }
            keys.node()
        };
        #[cfg(debug_assertions)]
        debug_assert_row_keys_are_image_strings(seed.list, n);
        // R-ROW-COLOUR-FINAL: the row's masks are the driver's for the
        // colouring it decided (birth takes them as they are); without it a
        // bit stays only for a key of the list that is the bit's agent atom at
        // its colour slot, the per-key rule the mint applies.
        let [colour, store] = if driver_colours || sabotaged(SeedRecordSabotage::UnmaskedColours) {
            [entry.colour_mask, entry.colour_store_mask]
        } else {
            crate::object::layout_probe::born_row_colours(
                seed.list as *const ArrayHeader,
                n,
                false,
                [entry.colour_mask, entry.colour_store_mask],
            )
        };
        let live = seed_live(seed) + u32::from(sabotaged(SeedRecordSabotage::CopiedWrongLive));
        let mut record =
            templates[usize::from(n <= live)].with_plain_row(perry_abi::shape_record::PlainSeed {
                keys: seed.list as u64,
                count: n,
                live,
                rep: seed.rep,
                node,
                id,
                word,
                colour_mask: colour,
                colour_store_mask: store,
            });
        #[cfg(debug_assertions)]
        debug_assert_eq!(
            record,
            slow_template.with_seed_row(perry_abi::shape_record::PlainSeed {
                keys: seed.list as u64,
                count: n,
                live,
                rep: seed.rep,
                node,
                id,
                word,
                colour_mask: colour,
                colour_store_mask: store
            }),
            "the plain row differs from the derived one"
        );
        on_seed_proto(&mut record, seed, table.slab_mut());
        let record = with_seed_bodies(record, seed, &infos, adopted);
        if let Some(rows) = rows {
            // Verify mode: the row was copied above.
            crate::object::layout_probe::verify_row_colours(&record);
            if let Some(what) = image_row_differs(
                rows.seeds,
                i,
                table.slab().record_ptr(id).map(|copied| *copied),
                &record,
            ) {
                eprintln!(
                    "Perry internal error: an adopted band's image row differs from the stamped record: {what} (word {:#x})",
                    word.0
                );
                ck::broken_seed_image("an adopted band's image row differs");
            }
        } else if adopted {
            if verify {
                crate::object::layout_probe::verify_row_colours(&record);
                if let Some(what) = table.slab_mut().static_copy_refused(id, word, &record) {
                    eprintln!(
                        "Perry internal error: an adopted band's row cannot be copied: {what} (word {:#x})",
                        word.0
                    );
                    ck::broken_seed_image("an adopted band's imaged record cannot be born");
                }
            }
            if table.slab_mut().copy_static(id, word, record).is_err() {
                ck::broken_seed_image("an adopted band's imaged record cannot be born");
            }
        } else {
            crate::object::layout_probe::verify_row_colours(&record);
            if table.slab_mut().birth_static(id, word, record).is_err() {
                record.release_extras();
                continue;
            }
        }
        if adopted {
            if verify {
                let facts = entry.facts;
                match expected_facts.iter_mut().find(|(k, _)| *k == facts) {
                    Some((_, ids)) => ids.push_front_fresh(word),
                    None => {
                        let mut ids = IdList::default();
                        ids.push_front_fresh(word);
                        expected_facts.push((facts, ids));
                    }
                }
                match expected_families.iter_mut().find(|(k, _)| *k == node) {
                    Some((_, ids)) => ids.append_unchecked(word),
                    None => {
                        let mut ids = IdList::default();
                        ids.append_unchecked(word);
                        expected_families.push((node, ids));
                    }
                }
            }
        } else {
            let mut inner = table.inner.borrow_mut();
            if !sabotaged(SeedRecordSabotage::SkipFactsIndex) {
                let facts = if !infos.is_empty() {
                    record.facts_key_with_keys(seed.list as u64)
                } else if sabotaged(SeedRecordSabotage::WrongFactsKey) {
                    entry.facts ^ 1
                } else {
                    entry.facts
                };
                inner.facts_push_front_fresh(facts, word);
            }
            inner.family_append_fresh(node, seed.list as u64, word);
        }
        if !infos.is_empty() {
            constfn_count += 1;
        }
        if verify
            && (!adopted || !infos.is_empty())
            && let Some(what) = born_record_differs(seed, entry, word, &infos)
        {
            eprintln!(
                "Perry internal error: a born seed record differs from the computed one: {what} (word {:#x})",
                word.0
            );
            ck::broken_seed_image("a born seed record differs");
        }
        born[i / 64] |= 1 << (i % 64);
        count += 1;
    }
    if adopted
        && verify
        && let Some(what) =
            adopted_band_index_differs(seeds, entries, &expected_facts, &expected_families)
    {
        eprintln!(
            "Perry internal error: the adopted static band differs from the computed records: {what}"
        );
        ck::broken_seed_image("the adopted band's facts or families differ");
    }
    if rows.is_some() && count != placed {
        eprintln!("Perry internal error: {placed} image rows copied, {count} banded seeds");
        ck::broken_seed_image("an adopted band's image row is no banded seed's");
    }
    if adopted && verify {
        COPIED_VERIFIED.set(COPIED_VERIFIED.get() + count - constfn_count);
        COPIED_CONSTFN_VERIFIED.set(COPIED_CONSTFN_VERIFIED.get() + constfn_count);
    }
    count
}

/// `PERRY_SEED_IMAGE_VERIFY`: records the adopted copy path born and verify
/// mode checked against their mint, plain and ConstFn.
#[thread_local]
static COPIED_VERIFIED: std::cell::Cell<u32> = std::cell::Cell::new(0);
#[thread_local]
static COPIED_CONSTFN_VERIFIED: std::cell::Cell<u32> = std::cell::Cell::new(0);

/// `PERRY_SEED_IMAGE_VERIFY`, and debug builds at adoption: no two live
/// records of this agent hold one extension (`ShapeSlab::extras_owners`).
/// The records with an extension and those of them in the image.
pub(crate) fn verify_extras_owners() -> (u32, u32) {
    match crate::state::state().shapes.slab().extras_owners() {
        Ok(owners) => owners,
        Err([a, b]) => {
            // Through `raw_stderr`, not `eprintln!`: adoption runs under GC-leaf
            // helpers, as the first touch of the shape table does.
            crate::raw_stderr::Line::new()
                .str("Perry internal error: two live shape records hold one extension (words ")
                .hex(a.0 as u64)
                .str(", ")
                .hex(b.0 as u64)
                .str(")")
                .emit();
            #[cfg(test)]
            panic!("broken seed image: two live shape records hold one extension");
            #[cfg(not(test))]
            std::process::abort();
        }
    }
}

/// `PERRY_SEED_IMAGE_VERIFY`: (plain, ConstFn) records copied from the
/// adopted band's rows and checked against their mint.
pub(crate) fn copied_records_verified() -> (u32, u32) {
    (COPIED_VERIFIED.get(), COPIED_CONSTFN_VERIFIED.get())
}

/// The id and word the driver gave a seed's content in the static band: its
/// request cell.
///
/// # Safety
/// `seed.request` is the seed's request cell.
#[inline(always)]
unsafe fn request_cell(seed: &PerryStaticSeedV1) -> (ShapeId, LayoutWord) {
    let id = ShapeId(
        std::sync::atomic::AtomicU32::from_ptr(
            std::ptr::addr_of!((*seed.request).shape_id).cast_mut(),
        )
        .load(std::sync::atomic::Ordering::Acquire),
    );
    (id, LayoutWord((*seed.request).layout_word))
}

/// R-STATIC-BAND S4.4 (R-RECORD-IMAGE): birth the record of an UNBANDED
/// imaged row (`perry_abi::SEED_RECORD_UNBANDED`: a plain row past its band
/// node's or bucket's capacity, or an index-key row), at its place in seed
/// order among the seeds `install_seed` publishes, so every bucket and family
/// keeps the order that publication gave it. The record is the row's (a
/// template stamped with the seed's fields, as a plain row's; an index-key
/// list's facts are the plain ones with `ENUM_INDEX_KEY`); birth indexes it
/// itself (the band holds no word of it). False, with nothing changed, when
/// the row cannot be born (its list not the canonical one, its identity or
/// row present): `install_seed` then publishes it as before.
///
/// # Safety
/// As [`birth_seed_records`], after it: the agent's trie holds the image's
/// nodes; GC is suppressed.
pub(crate) unsafe fn birth_unbanded_row(
    seed: &PerryStaticSeedV1,
    entry: &PerrySeedImageEntryV2,
    adopted: bool,
) -> bool {
    use crate::codegen_abi::{
        LAYOUT_KIND_PLAIN, SEED_IMAGE_NO_NODE, SEED_KEYS_PLAIN, SEED_RECORD_INDEX_KEYS,
    };
    use crate::object::canonical_keys as ck;
    const _: () = assert!(
        perry_abi::facts::ENUM_INDEX_KEY == crate::object::key_attrs::ENUM_INDEX_KEY
            && perry_abi::facts::ENUM_ANY == crate::object::key_attrs::ENUM_ANY
            && perry_abi::facts::ENUM_INTERNAL_KEY == crate::object::key_attrs::ENUM_INTERNAL_KEY
    );
    debug_assert!(crate::gc::gc_is_suppressed());
    let n = seed.key_count;
    if n == 0 && seed.class_id != 0 {
        return birth_keyless_class_row(seed, entry);
    }
    let index_keys = entry.flags & SEED_RECORD_INDEX_KEYS != 0;
    let plain = entry.flags & SEED_KEYS_PLAIN != 0;
    if n == 0
        || seed.list.is_null()
        || seed.request.is_null()
        || (seed.constfn_count != 0 && !plain)
        || entry.node == SEED_IMAGE_NO_NODE
        || plain == index_keys
    {
        ck::broken_seed_image("an unbanded record is not a plain or index-key list seed");
    }
    let id = ShapeId(
        std::sync::atomic::AtomicU32::from_ptr(
            std::ptr::addr_of!((*seed.request).shape_id).cast_mut(),
        )
        .load(std::sync::atomic::Ordering::Acquire),
    );
    let word = LayoutWord((*seed.request).layout_word);
    if !is_static_shape_id(id)
        || word.kind() != LAYOUT_KIND_PLAIN
        || !crate::object::field_rep::is_valid_with_special(seed.rep, 0)
    {
        ck::broken_seed_image(
            "an unbanded record is outside the static band, not PLAIN or not plain-rep",
        );
    }
    let proof = ck::SharedLayout::shape_cache_entry();
    let keys =
        ck::seed_image_node_keys(&proof, entry.node, seed.list as *mut ArrayHeader, n, plain);
    if ck::seed_image_verifies() {
        verify_unbanded_link(seed, keys);
    }
    if !std::ptr::eq(keys.view().arr().cast(), seed.list) {
        return false;
    }
    let node = keys.node();
    let facts = if index_keys {
        shapes_store::ListFacts::of_image_list(
            true,
            false,
            crate::object::key_attrs::ENUM_ANY | crate::object::key_attrs::ENUM_INDEX_KEY,
        )
    } else {
        shapes_store::ListFacts::PLAIN
    };
    let [colour, store] = crate::object::layout_probe::born_row_colours(
        seed.list as *const ArrayHeader,
        n,
        false,
        [entry.colour_mask, entry.colour_store_mask],
    );
    let Some(infos) = seed_bodies(seed) else {
        return false;
    };
    let mut record =
        ShapeRecord::plain_seed_template().with_seed_row(perry_abi::shape_record::PlainSeed {
            keys: seed.list as u64,
            count: n,
            live: seed_live(seed),
            rep: seed.rep,
            node,
            id,
            word,
            colour_mask: colour,
            colour_store_mask: store,
        });
    record = with_seed_bodies(record, seed, &infos, adopted);
    if index_keys {
        record.refresh_key_list_facts(&facts);
    }
    let table = &crate::state::state().shapes;
    on_seed_proto(&mut record, seed, table.slab_mut());
    crate::object::layout_probe::verify_row_colours(&record);
    if table.slab_mut().birth_static(id, word, record).is_err() {
        if !adopted || cfg!(target_pointer_width = "32") {
            record.release_extras();
        }
        return false;
    }
    {
        let mut inner = table.inner.borrow_mut();
        if !sabotaged(SeedRecordSabotage::SkipFactsIndex) {
            let key = if !adopted && !infos.is_empty() {
                record.facts_key_with_keys(seed.list as u64)
            } else {
                entry.facts
            };
            inner.facts_push_front_fresh(key, word);
        }
        inner.family_append_fresh(node, seed.list as u64, word);
    }
    if ck::seed_image_verifies()
        && let Some(what) = born_record_differs(seed, entry, word, &infos)
    {
        eprintln!(
            "Perry internal error: a born unbanded seed record differs from the computed one: {what} (word {:#x})",
            word.0
        );
        ck::broken_seed_image("a born unbanded seed record differs");
    }
    true
}

/// `PERRY_SEED_IMAGE_VERIFY`: an unbanded row's computed link reaches the
/// list its node holds.
#[cold]
#[inline(never)]
unsafe fn verify_unbanded_link(
    seed: &PerryStaticSeedV1,
    imaged: crate::object::canonical_keys::CanonicalKeys,
) {
    use crate::object::canonical_keys as ck;
    let keys = std::slice::from_raw_parts(
        seed.keys as *const crate::object::layout_desc::PerryLayoutKey,
        seed.key_count as usize,
    );
    let computed = ck::link_image_list(
        &ck::SharedLayout::shape_cache_entry(),
        keys,
        seed.list as *mut ArrayHeader,
    );
    if !computed.is_some_and(|c| c.node() == imaged.node()) {
        ck::broken_seed_image("the computed link of an unbanded seed differs");
    }
}

fn seed_live(seed: &PerryStaticSeedV1) -> u32 {
    if seed.constfn_count == 0 {
        seed.live
    } else {
        seed.live.max(seed.key_count)
    }
}

fn seed_bodies(seed: &PerryStaticSeedV1) -> Option<Vec<shapes_store::ConstFnSlotInfo>> {
    use crate::object::field_rep;
    if seed.constfn_count == 0 {
        return Some(Vec::new());
    }
    let infos = crate::object::static_shapes::parse_constfn_static_entries(
        seed.constfn,
        seed.constfn_count,
    )?;
    let mask = shapes_store::constfn_mask(&infos, seed_live(seed))?;
    let n = seed.key_count;
    if (n < field_rep::REP_SLOTS && seed.rep & !field_rep::lanes_below(n) != 0)
        || !field_rep::is_valid_with_special(seed.rep, mask)
    {
        return None;
    }
    Some(infos)
}

unsafe fn with_seed_bodies(
    record: ShapeRecord,
    seed: &PerryStaticSeedV1,
    infos: &[shapes_store::ConstFnSlotInfo],
    adopted: bool,
) -> ShapeRecord {
    if infos.is_empty() {
        return record;
    }
    if adopted && cfg!(target_pointer_width = "64") {
        record.with_image_extras(
            seed,
            shapes_store::constfn_mask(infos, seed_live(seed)).unwrap(),
        )
    } else {
        record.with_special_facts(seed.rep, infos, &[])
    }
}

unsafe fn born_record_differs(
    seed: &PerryStaticSeedV1,
    entry: &PerrySeedImageEntryV2,
    word: LayoutWord,
    infos: &[shapes_store::ConstFnSlotInfo],
) -> Option<&'static str> {
    if infos.is_empty() {
        born_seed_record_differs(seed, entry, word)
    } else {
        born_constfn_record_differs(seed, word, infos, entry.facts)
    }
}

/// `record` against the record `final_layout_constfn` publishes for the
/// same facts (`write_record`'s derivations over the fresh record with the
/// same body list). All extension contents must agree. `None`:
/// equal.
///
/// # Safety
/// `record`'s keys are a live image list.
unsafe fn constfn_record_differs(
    record: &ShapeRecord,
    infos: &[shapes_store::ConstFnSlotInfo],
) -> Option<&'static str> {
    let mut fresh = ShapeRecord::new(
        record.keys,
        record.logical_key_count,
        record.live_inline_slot_count,
        0,
        ShapeObjectKind::Ordinary,
        0,
    )
    .with_proto_id(PROTO_ID_DEFAULT)
    .with_summary(0)
    .with_special_facts(record.rep, infos, &[])
    .with_keys_node(record.keys_node());
    fresh.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    let table = &crate::state::state().shapes;
    let computed = table
        .slab_mut()
        .written(record.shape_id.0, record.layout_word, fresh);
    let same = computed.same_but_extension(record);
    if !same {
        eprintln!("born     {record:?}\ncomputed {computed:?}");
    }
    computed.release_extras();
    (!same).then_some("record fields or body list")
}

/// `PERRY_SEED_IMAGE_VERIFY`: a born ConstFn record against the computed
/// one, and its presence under its facts key and in its list's family.
///
/// # Safety
/// As [`birth_seed_records`], for a newly born row.
pub(crate) unsafe fn born_constfn_record_differs(
    seed: &PerryStaticSeedV1,
    word: LayoutWord,
    infos: &[shapes_store::ConstFnSlotInfo],
    image_key: u64,
) -> Option<&'static str> {
    let Some(born) = ShapeSlab::agent_record_for_word_present(word) else {
        return Some("no record under the word");
    };
    let born = *born;
    if born.keys != seed.list as u64 {
        return Some("keys");
    }
    if let Some(what) = constfn_record_differs(&born, infos) {
        return Some(what);
    }
    let facts = born.facts_key_with_keys(born.keys);
    if facts != image_key {
        return Some("ConstFn link-time facts key");
    }
    let table = &crate::state::state().shapes;
    let inner = table.inner.borrow();
    if !inner
        .by_facts
        .get(&facts)
        .is_some_and(|ids| ids.as_slice().contains(&word))
    {
        return Some("exact-facts index");
    }
    drop(inner);
    if crate::object::canonical_keys::with_list_shapes(born.keys_node(), |l| {
        l.family.as_slice().contains(&word)
    }) != Some(true)
    {
        return Some("family");
    }
    None
}

/// `PERRY_SEED_IMAGE_VERIFY` after an adoption: every born record against
/// the computed one (`born_seed_record_differs`), the band's exact-facts
/// buckets against the buckets birth would have written (same keys, same
/// first-wins order, nothing else), and every band node's family against
/// the words its imaged seeds were born with (in seed order).
unsafe fn adopted_band_index_differs(
    seeds: &[PerryStaticSeedV1],
    entries: &[PerrySeedImageEntryV2],
    facts: &[(u64, IdList)],
    families: &[(u32, IdList)],
) -> Option<String> {
    use crate::codegen_abi::{SEED_RECORD_IMAGED, SEED_RECORD_UNBANDED};
    use crate::object::canonical_keys as ck;
    for (seed, entry) in seeds.iter().zip(entries) {
        // An unbanded row is born later (`birth_unbanded_row`, verified there).
        if entry.flags & SEED_RECORD_IMAGED == 0
            || seed.constfn_count != 0
            || entry.flags & SEED_RECORD_UNBANDED != 0
        {
            continue;
        }
        let word = LayoutWord((*seed.request).layout_word);
        if let Some(what) = born_seed_record_differs(seed, entry, word) {
            return Some(format!("record {:#x}: {what}", word.0));
        }
    }
    // Each computed bucket leads its band bucket (anything behind it is a
    // native record indexed before the seeds), and no imaged word is
    // indexed anywhere else.
    let table = &crate::state::state().shapes;
    let inner = table.inner.borrow();
    let imaged: Vec<LayoutWord> = facts
        .iter()
        .flat_map(|(_, ids)| ids.as_slice().iter().copied())
        .collect();
    for (key, ids) in facts {
        let got = inner.by_facts.get(key).map(IdList::as_slice).unwrap_or(&[]);
        let n = ids.len();
        if got.len() < n
            || got[..n] != *ids.as_slice()
            || got[n..].iter().any(|w| imaged.contains(w))
        {
            return Some(format!(
                "exact-facts bucket {key:#x}: {got:?}, computed {:?} first",
                ids.as_slice()
            ));
        }
    }
    let indexed = inner
        .by_facts
        .values()
        .flat_map(|ids| ids.as_slice().iter())
        .filter(|w| imaged.contains(w))
        .count();
    if indexed != imaged.len() {
        return Some(format!(
            "{indexed} imaged words indexed, computed {}",
            imaged.len()
        ));
    }
    drop(inner);
    for id in 0..=ck::band::band_nodes() {
        let want = families
            .iter()
            .find(|(node, _)| *node == id)
            .map_or(&[][..], |(_, ids)| ids.as_slice());
        let got = ck::with_list_shapes(id, |l| l.family.as_slice().to_vec()).unwrap_or_default();
        if got != want {
            return Some(format!("node {id}'s family: {got:?}, computed {want:?}"));
        }
    }
    None
}

/// GC review (S3): a born row holds no GC heap pointer. Its keys word is the
/// seed's list, an immortal image cell, and every key that list holds is an
/// image string, never a run-time atom (a heap string an agent interned and
/// stored in a claimed atom slot), which a moving collection could relocate
/// under the row.
///
/// # Safety
/// `list` is the seed's image list cell of `count` keys.
#[cfg(debug_assertions)]
unsafe fn debug_assert_row_keys_are_image_strings(list: *const u8, count: u32) {
    use crate::value::POINTER_MASK;
    assert!(
        crate::value::addr_class::realm::is_image_object(list as usize),
        "a born seed row's keys are not an image cell"
    );
    let words = crate::array::array_elements_ptr(list as *mut ArrayHeader) as *const u64;
    for i in 0..count as usize {
        let bits = *words.add(i);
        assert!(
            crate::value::is_heap_string_bits(bits)
                && crate::value::addr_class::is_static_string_address(
                    (bits & POINTER_MASK) as usize
                ),
            "a born seed row's key {i} is not an image string ({bits:#x})"
        );
    }
}

/// `PERRY_SEED_IMAGE_VERIFY`: the born record of `seed` under `word` against
/// the record `install_seed` would publish (the same facts through
/// `write_record`'s derivations), its facts key against the row's, and its
/// presence in the exact-facts index and its list's family. `None`: equal.
///
/// # Safety
/// As [`birth_seed_records`], for a row it just born.
pub(crate) unsafe fn born_seed_record_differs(
    seed: &PerryStaticSeedV1,
    entry: &PerrySeedImageEntryV2,
    word: LayoutWord,
) -> Option<&'static str> {
    let table = &crate::state::state().shapes;
    if let Some(what) = seed_record_mint_differs(seed, word) {
        return Some(what);
    }
    let born = *ShapeSlab::agent_record_for_word_present(word).expect("checked above");
    let node = born.keys_node();
    // Equal to the mint's record (checked above): its facts key is the mint's.
    let facts = born.facts_key_with_keys(born.keys);
    if facts != entry.facts {
        return Some("the row's facts key");
    }
    let inner = table.inner.borrow();
    if !inner
        .by_facts
        .get(&facts)
        .is_some_and(|ids| ids.as_slice().contains(&word))
    {
        return Some("exact-facts index");
    }
    drop(inner);
    if crate::object::canonical_keys::with_list_shapes(node, |l| {
        l.family.as_slice().contains(&word)
    }) != Some(true)
    {
        return Some("family");
    }
    None
}

/// The plain seed record present under `word` against the record the mint
/// writes for the seed's facts (`write_record`'s derivations over a fresh
/// record), field by field. `None`: equal.
///
/// # Safety
/// As [`born_seed_record_differs`].
pub(crate) unsafe fn seed_record_mint_differs(
    seed: &PerryStaticSeedV1,
    word: LayoutWord,
) -> Option<&'static str> {
    let table = &crate::state::state().shapes;
    let Some(born) = ShapeSlab::agent_record_for_word_present(word) else {
        return Some("no record under the word");
    };
    let born = *born;
    let node = born.keys_node();
    let mut fresh = ShapeRecord::new(
        seed.list as u64,
        seed.key_count,
        seed.live,
        0,
        ShapeObjectKind::Ordinary,
        0,
    )
    .with_proto_id(seed_proto_id(seed))
    .with_summary(0)
    .with_special_facts(seed.rep, &[], &[])
    .with_keys_node(node);
    fresh.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    let computed = table.slab_mut().written(born.shape_id.0, word, fresh);
    if born != computed {
        eprintln!("born     {born:?}\ncomputed {computed:?}");
        return Some("record fields");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SEEDLINK S3: the PLAIN template carrying a row is, field by field,
    /// the record `write_record` derives from the same facts (prototype
    /// cell, positional bound, key-list facts, runtime base 0, colour masks),
    /// and its facts key is the shared fold the driver writes into the row.
    /// Lists of plain names read key by key (`ListFacts::of`), so this also
    /// holds `ListFacts::PLAIN` to the lists it stands for.
    #[test]
    fn template_and_row_are_the_written_record() {
        crate::test_support::bootstrap_test_thread();
        let names: Vec<Vec<u8>> = (0..40).map(|i| format!("k{i}").into_bytes()).collect();
        let table = &crate::state::state().shapes;
        let word = LayoutWord(crate::object::static_shapes::fixtures::fixture_word(0x3b0));
        let id = ShapeId(word.0.wrapping_add(0x10000));
        let template = ShapeRecord::plain_seed_template();
        let mut checked = 0u32;
        for n in 1..=40u32 {
            let refs: Vec<&[u8]> = names[..n as usize].iter().map(|v| v.as_slice()).collect();
            let keys = unsafe { crate::object::static_shapes::canonical_keys_for_names(&refs) };
            let _no_gc = crate::gc::GcSuppressScope::new();
            let list = keys.arr() as u64;
            let node = keys.node();
            for live in [n, n + 3] {
                for rep in [0u64, 0b01, 0b11 << 2, 0b01 | (0b11 << 2), 0b10 << 4] {
                    if live < 32 && rep >> (2 * live) != 0 {
                        continue;
                    }
                    if !crate::object::field_rep::is_valid_with_special(rep, 0) {
                        continue;
                    }
                    let born = template.with_seed_row(perry_abi::shape_record::PlainSeed {
                        keys: list,
                        count: n,
                        live,
                        rep,
                        node,
                        id,
                        word,
                        ..Default::default()
                    });
                    let stamped = ShapeRecord::plain_seed_list_templates()[usize::from(n <= live)]
                        .with_plain_row(perry_abi::shape_record::PlainSeed {
                            keys: list,
                            count: n,
                            live,
                            rep,
                            node,
                            id,
                            word,
                            ..Default::default()
                        });
                    assert_eq!(stamped, born, "plain row n={n} live={live} rep={rep:#x}");
                    // R-ROW-IMAGE: the driver's image row is the stamped record.
                    let image = ShapeRecord::from_abi(perry_abi::shape_record::plain_seed_row(
                        perry_abi::shape_record::PlainSeed {
                            keys: list,
                            count: n,
                            live,
                            rep,
                            node,
                            id,
                            word,
                            ..Default::default()
                        },
                    ));
                    assert_eq!(image, stamped, "image row n={n} live={live} rep={rep:#x}");
                    let mut fresh =
                        ShapeRecord::new(list, n, live, 0, ShapeObjectKind::Ordinary, 0)
                            .with_proto_id(PROTO_ID_DEFAULT)
                            .with_summary(0)
                            .with_special_facts(rep, &[], &[])
                            .with_keys_node(node);
                    fresh.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
                    let computed = unsafe { table.slab_mut().written(id.0, word, fresh) };
                    assert_eq!(born, computed, "n={n} live={live} rep={rep:#x}");
                    use perry_abi::facts as f;
                    let row = f::integrity_facts_key(
                        f::facts_finish(f::facts_fold_scalars(f::ScalarFacts {
                            list: f::list_identity(node, list),
                            logical_key_count: n,
                            live_inline_slot_count: live,
                            kind_code: ShapeObjectKind::Ordinary.code(),
                            proto_id: f::PROTO_ID_DEFAULT,
                            rep,
                            ..Default::default()
                        })),
                        0,
                    );
                    assert_eq!(
                        computed.facts_key_with_keys(list),
                        row,
                        "n={n} live={live} rep={rep:#x}"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked >= 200, "{checked}");
    }

    /// R-CLASS-ROW: a class content's image record, keyed and keyless, is the
    /// record its class's mint writes, and its facts key the mint's; on
    /// another class's identity it is not (twin).
    #[test]
    fn a_class_row_is_the_record_its_mint_writes() {
        crate::test_support::bootstrap_test_thread();
        const CID: u32 = 0x5133;
        let pid = PROTO_ID_CLASS | u64::from(CID);
        let table = &crate::state::state().shapes;
        let word = LayoutWord(crate::object::static_shapes::fixtures::fixture_word(0x3b1));
        let id = ShapeId(word.0.wrapping_add(0x10000));
        let keys =
            unsafe { crate::object::static_shapes::canonical_keys_for_names(&[b"k0", b"k1"]) };
        let _no_gc = crate::gc::GcSuppressScope::new();
        let (list, node) = (keys.arr() as u64, keys.node());
        let root = crate::object::canonical_keys::ROOT_NODE;
        for (list, n, node, live, rep) in [
            (list, 2, node, 2, 0b01u64),
            (list, 2, node, 5, 0),
            (0, 0, root, 0, 0),
            (0, 0, root, 5, 0),
            (0, 0, root, 42, 0),
        ] {
            let mut fresh = ShapeRecord::new(list, n, live, 0, ShapeObjectKind::Ordinary, 0)
                .with_proto_id(pid)
                .with_summary(0)
                .with_special_facts(rep, &[], &[])
                .with_keys_node(node);
            fresh.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
            let computed = unsafe { table.slab_mut().written(id.0, word, fresh) };
            let image = |class_id| {
                use perry_abi::shape_record as row;
                let mut record = ShapeRecord::from_abi(if n == 0 {
                    row::keyless_class_row(class_id, live, id, word)
                } else {
                    row::on_class(
                        row::plain_seed_row(perry_abi::shape_record::PlainSeed {
                            keys: list,
                            count: n,
                            live,
                            rep,
                            node,
                            id,
                            word,
                            ..Default::default()
                        }),
                        class_id,
                    )
                });
                record.proto_cell = unsafe { table.slab_mut() }.identity_cell(record.proto_id);
                record
            };
            assert_eq!(image(CID), computed, "n={n} live={live}");
            assert_ne!(image(CID + 1), computed, "n={n} live={live}: another class");
            use perry_abi::facts as f;
            let facts = f::integrity_facts_key(
                f::facts_finish(f::facts_fold_scalars(f::ScalarFacts {
                    list: f::list_identity(node, list),
                    logical_key_count: n,
                    live_inline_slot_count: live,
                    kind_code: ShapeObjectKind::Ordinary.code(),
                    proto_id: pid,
                    rep,
                    ..Default::default()
                })),
                0,
            );
            assert_eq!(
                computed.facts_key_with_keys(list),
                facts,
                "n={n} live={live}"
            );
        }
    }

    /// Birth the class rows of class `cid` on the path an agent that did not
    /// adopt the program's proto pages takes (its own identity cell): one
    /// keyed image row and one keyless one, at fixture contents `first` and
    /// `first + 1`. Returns their words and the keyed row's key list (a
    /// program's is an immortal image cell; a test roots this one).
    unsafe fn birth_unadopted_class_rows(cid: u32, first: u32) -> ([LayoutWord; 2], u64) {
        let table = &crate::state::state().shapes;
        let keys = crate::object::static_shapes::canonical_keys_for_names(&[b"k0", b"k1"]);
        let (list, node) = (keys.arr() as u64, keys.node());
        let mut words = [LayoutWord(0); 2];
        for (i, keyed) in [true, false].into_iter().enumerate() {
            let word = LayoutWord(crate::object::static_shapes::fixtures::fixture_word(
                first + i as u32,
            ));
            let id = ShapeId(word.0.wrapping_add(0x10000));
            use perry_abi::shape_record as row;
            let mut record = ShapeRecord::from_abi(if keyed {
                row::on_class(
                    row::plain_seed_row(perry_abi::shape_record::PlainSeed {
                        keys: list,
                        count: 2,
                        live: 2,
                        node,
                        id,
                        word,
                        ..Default::default()
                    }),
                    cid,
                )
            } else {
                row::keyless_class_row(cid, 3, id, word)
            });
            let slab = table.slab_mut();
            record.proto_cell = slab.identity_cell(record.proto_id);
            assert!(slab.birth_static(id, word, record).is_ok(), "row {i} born");
            words[i] = word;
        }
        (words, list)
    }

    /// Each class row's cell is its class's identity word, and reads it.
    fn assert_rows_agree(words: &[LayoutWord; 2], pid: u64, what: &str) {
        let slot = crate::object::shapes::identity_word_slot(pid).expect("a class word");
        for word in words {
            // SAFETY: a static row of this agent (row 0 absent = the empty record).
            let record = unsafe { &*ShapeSlab::agent_record_for_word(*word) };
            assert_eq!(record.proto_id, pid, "{what}: row {word:?} on its class");
            assert_eq!(
                record.proto_cell, slot as usize as u64,
                "{what}: row {word:?} cell"
            );
            assert_eq!(
                crate::object::shapes::shape_prototype_word(*word),
                crate::object::shapes::identity_prototype_word(pid),
                "{what}: row {word:?} reads its class word"
            );
        }
    }

    fn prototype_bits() -> u64 {
        let proto = crate::object::js_object_alloc(0, 0);
        crate::value::js_nanbox_pointer(proto as i64).to_bits()
    }

    /// R-CLASS-ROW (gc ask): an image restart (`perry_image_restart_v1`) and
    /// the collection after it leave a keyed and a keyless class row on the
    /// class's word: the rows stay (static rows are never retired), their
    /// cells are still the class word, and the next run's class word is what
    /// they read.
    #[test]
    fn a_restart_leaves_class_rows_on_their_class_word() {
        crate::pheap::scan::test_force_scan();
        crate::test_support::bootstrap_test_thread();
        const CID: u32 = 0x5134;
        let pid = PROTO_ID_CLASS | u64::from(CID);
        let scope = crate::gc::RuntimeHandleScope::new();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let (words, list) = unsafe { birth_unadopted_class_rows(CID, 0x3b2) };
        let _keys = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(list as i64));
        crate::object::shapes::write_identity_word(pid, prototype_bits());
        drop(_no_gc);
        assert_rows_agree(&words, pid, "first run");
        crate::image_restart::perry_image_restart_v1();
        assert_rows_agree(&words, pid, "after restart");
        crate::gc::js_gc_collect();
        assert_rows_agree(&words, pid, "after restart and collection");
        let next = prototype_bits();
        crate::object::shapes::write_identity_word(pid, next);
        assert_eq!(crate::object::shapes::identity_prototype_word(pid), next);
        assert_rows_agree(&words, pid, "next run");
    }

    /// R-CLASS-ROW (gc ask): an agent with a class page already allocated
    /// refuses the program's proto pages (nothing adopted, the fixture pages
    /// untouched), and its class rows are still born on its own class word.
    #[test]
    fn an_allocated_class_page_refuses_the_proto_pages_and_the_class_still_builds() {
        crate::test_support::bootstrap_test_thread();
        // A class id on the first page, the one the fixture's pages cover.
        const CID: u32 = 7;
        let pid = PROTO_ID_CLASS | u64::from(CID);
        // An unbuilt holder published before the claim allocates the page.
        crate::object::shapes::write_identity_word(pid, crate::value::TAG_UNDEFINED);
        let page: &'static mut perry_abi::PerryProtoWordPageV1 =
            Box::leak(unsafe { Box::new_zeroed().assume_init() });
        let page_ptr: *mut perry_abi::PerryProtoWordPageV1 = page;
        let pages = perry_abi::PerryProtoPagesV1 {
            page_count: 1,
            _pad: 0,
            pages: page_ptr,
        };
        assert!(
            !unsafe { crate::object::shapes::adopt_program_proto_pages(&pages) },
            "an allocated class page refuses the proto pages"
        );
        let slot = crate::object::shapes::identity_word_slot(pid).unwrap() as usize;
        let start = page_ptr as usize;
        assert!(
            !(start..start + std::mem::size_of::<perry_abi::PerryProtoWordPageV1>())
                .contains(&slot),
            "the class word stays in the agent's own page"
        );
        let words = {
            let _no_gc = crate::gc::GcSuppressScope::new();
            let (words, _) = unsafe { birth_unadopted_class_rows(CID, 0x3b4) };
            crate::object::shapes::write_identity_word(pid, prototype_bits());
            words
        };
        assert_rows_agree(&words, pid, "refused pages");
        // SAFETY: the leaked fixture page, never adopted.
        let untouched = unsafe { (*page_ptr).words.iter().all(|&w| w == 0) };
        assert!(untouched, "nothing was written into the refused pages");
    }

    /// R-ROW-IMAGE: the driver's templates are the runtime's, field by field.
    #[test]
    fn the_image_row_templates_are_the_plain_seed_templates() {
        assert_eq!(
            perry_abi::shape_record::PLAIN_SEED_ROW_TEMPLATES.map(ShapeRecord::from_abi),
            ShapeRecord::plain_seed_list_templates()
        );
    }

    /// R-ROW-IMAGE verify: a copied image row equal to the stamped record
    /// passes. Twin: the driver writing one inline slot more (live + 1)
    /// trips, as does a seed the image rows do not name.
    #[test]
    fn an_image_row_with_a_wrong_live_count_differs_from_the_stamped_record() {
        let word = LayoutWord(crate::object::static_shapes::fixtures::fixture_word(0x3b0));
        let id = ShapeId(word.0.wrapping_add(0x10000));
        let image = |live| {
            ShapeRecord::from_abi(perry_abi::shape_record::plain_seed_row(
                perry_abi::shape_record::PlainSeed {
                    keys: 0x1000,
                    count: 2,
                    live,
                    node: 5,
                    id,
                    word,
                    ..Default::default()
                },
            ))
        };
        let stamped = ShapeRecord::plain_seed_list_templates()[1].with_plain_row(
            perry_abi::shape_record::PlainSeed {
                keys: 0x1000,
                count: 2,
                live: 2,
                node: 5,
                id,
                word,
                ..Default::default()
            },
        );
        assert_eq!(image_row_differs(&[1], 0, Some(image(2)), &stamped), None);
        assert_eq!(
            image_row_differs(&[1], 0, Some(image(3)), &stamped),
            Some("record fields"),
            "the twin must go red"
        );
        assert_eq!(
            image_row_differs(&[0], 0, Some(image(2)), &stamped),
            Some("the seed is not one of the image rows")
        );
    }
}
