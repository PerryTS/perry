use super::*;
use crate::codegen_abi::{LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN, NATIVE_LAYOUT_ROWS, WordSplit};

fn record() -> ShapeRecord {
    ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0)
}

#[test]
fn reservation_and_identity_absence_never_commit_records() {
    let mut slab = ShapeSlab::new();
    assert_eq!(slab.region.committed_bytes(), 0);
    assert!(slab.record_ptr(ShapeId(SHAPE_ID_BASE + 123)).is_none());
    assert!(
        slab.record_ptr(ShapeId(EXOTIC_SHAPE_ID_BASE + 17))
            .is_none()
    );
    assert_eq!(slab.region.committed_bytes(), 0);
    let id = ShapeId(EXOTIC_SHAPE_ID_BASE + 17);
    let word = LayoutWord::new(LayoutRow(1), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN).unwrap();
    let published = slab.publish_static(id, word, record()).unwrap();
    assert_eq!(published, PublishedShape { identity: id, word });
    assert_eq!(slab.region.committed_bytes(), slab.region.page);
    assert_eq!(slab.handle_by_identity(id), Some(word));
    assert_eq!(unsafe { (*slab.record_for_handle(word)).shape_id }, id);
    slab.remove(id).unwrap();
    assert!(slab.record_ptr(id).is_none());
    assert_eq!(slab.region.committed_bytes(), 0);
    // Recommit below the issued-row bound; Windows must not trust that bound.
    slab.publish_static(id, word, record()).unwrap();
    assert_eq!(slab.region.committed_bytes(), slab.region.page);
}

#[test]
fn page_boundary_keeps_partial_page_and_a_slab_without_generations_never_reuses_rows() {
    // No generation bits (this native target's split): a freed row has no
    // next occupant a held word could be told apart from, so it is retired.
    let mut slab = ShapeSlab::<0>::with_split();
    let first = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 5), record())
        .unwrap();
    let second = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 6), record())
        .unwrap();
    let start = first.word.row().0;
    assert!(start >= NATIVE_LAYOUT_ROWS && start.is_multiple_of(super::DYNAMIC_CHUNK_ROWS));
    assert_eq!(second.word.row().0, start + 1);
    slab.remove(first.identity).unwrap();
    assert!(slab.region.committed_bytes() != 0);
    assert_eq!(
        unsafe { (*slab.record_for_handle(second.word)).shape_id },
        second.identity
    );
    let third = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 7), record())
        .unwrap();
    assert_eq!(third.word.row().0, start + 2);
    assert!(slab.free_rows.is_empty());
    let boundary = (slab.region.page / 128) as u32;
    // A 16 KiB page can extend beyond the default native-layout prefix.
    // Declare both fixture rows as static before testing their page custody.
    slab.static_rows = slab.static_rows.max(boundary + 1);
    for row in [boundary - 1, boundary] {
        let identity = ShapeId(SHAPE_ID_BASE + 100 + row);
        let word = LayoutWord::new(LayoutRow(row), 0, 0).unwrap();
        slab.publish_static(identity, word, record()).unwrap();
    }
    let low = ShapeId(SHAPE_ID_BASE + 100 + boundary - 1);
    slab.remove(low).unwrap();
    assert!(slab.record_ptr(low).is_none());
    assert!(
        slab.record_ptr(ShapeId(SHAPE_ID_BASE + 100 + boundary))
            .is_some()
    );
}

#[test]
fn publication_checks_capacity_tags_and_identity_ownership() {
    let mut slab = ShapeSlab::new();
    let id = ShapeId(SHAPE_ID_BASE + 31);
    let word = LayoutWord::new(LayoutRow(0), 0, 0).unwrap();
    slab.publish_static(id, word, record()).unwrap();
    assert_eq!(slab.publish_static(id, word, record()).unwrap().word, word);
    assert_eq!(
        slab.publish_static(id, LayoutWord(word.0 + 1), record()),
        Err(PublishError::IdentityConflict)
    );
    assert_eq!(
        slab.publish_static(ShapeId(id.0 + 1), word, record()),
        Err(PublishError::RowConflict)
    );
    assert_eq!(
        slab.publish_static(ShapeId(id.0 + 1), LayoutWord(u32::MAX), record()),
        Err(PublishError::InvalidWord)
    );
    assert_eq!(
        super::ChunkAllocator::new().claim(super::DYNAMIC_BASE_ROWS as usize),
        Err(PublishError::Capacity)
    );
}

#[test]
fn record_abi_offsets_are_target_independent() {
    assert_eq!(std::mem::size_of::<ShapeRecord>(), 128);
    assert_eq!(std::mem::align_of::<ShapeRecord>(), 8);
    assert_eq!(std::mem::offset_of!(ShapeRecord, family_and_enum), 76);
    assert_eq!(std::mem::offset_of!(ShapeRecord, shape_id), 120);
    assert_eq!(std::mem::offset_of!(ShapeRecord, layout_word), 124);
}

#[test]
fn agents_never_receive_the_same_dynamic_row() {
    // Two agents publish dynamic rows concurrently; their rows are disjoint,
    // chunk-aligned and committed only in the owner's Region. Fails if the
    // chunk counter were per-agent (both would start at the same row).
    let rows = |n: u32| {
        std::thread::spawn(move || {
            let mut slab = ShapeSlab::new();
            let mut out = Vec::new();
            for i in 0..n {
                let id = ShapeId(SHAPE_ID_BASE + 1000 + i);
                out.push(slab.publish_dynamic(id, record()).unwrap().word.row().0);
            }
            // A row of the other agent's chunk is not committed here.
            let foreign = out[0] + super::DYNAMIC_CHUNK_ROWS * 1000;
            assert!(!slab.region.row_committed(foreign as usize));
            out
        })
    };
    let (a, b) = (rows(100), rows(100));
    let (a, b) = (a.join().unwrap(), b.join().unwrap());
    for r in &a {
        assert!(!b.contains(r), "row {r} handed to two agents");
    }
    let chunks: std::collections::HashSet<u32> = a
        .iter()
        .chain(&b)
        .map(|r| r / super::DYNAMIC_CHUNK_ROWS)
        .collect();
    assert_eq!(
        chunks.len(),
        2 * 100usize.div_ceil(super::DYNAMIC_CHUNK_ROWS as usize)
    );
}

#[test]
fn images_with_different_static_counts_never_share_a_chunk_row() {
    // F2 #4(b): the dynamic base is one process-wide value, independent of S.
    let mut a = ShapeSlab::new();
    a.static_rows = 130;
    a.next_row = 130;
    let mut b = ShapeSlab::new();
    b.static_rows = 500;
    b.next_row = 500;
    let mut rows = std::collections::HashSet::new();
    for i in 0..70u32 {
        for (slab, tag) in [(&mut a, 0), (&mut b, 1)] {
            let id = ShapeId(SHAPE_ID_BASE + 5000 + i * 2 + tag);
            let row = slab.publish_dynamic(id, record()).unwrap().word.row().0;
            assert!(
                row >= super::DYNAMIC_BASE_ROWS,
                "dynamic row {row} below the fixed base"
            );
            assert!(rows.insert(row), "row {row} handed to two images");
        }
    }
}

#[test]
fn dead_agents_chunks_are_never_handed_out_again() {
    use super::{ChunkAllocator, DYNAMIC_BASE_ROWS as BASE, DYNAMIC_CHUNK_ROWS as C};
    let alloc = ChunkAllocator::new();
    let cap = (BASE + 2 * C) as usize;
    let (x, y) = (alloc.claim(cap).unwrap(), alloc.claim(cap).unwrap());
    assert_eq!((x, y), (BASE, BASE + C));
    assert_eq!(
        alloc.claim(cap),
        Err(PublishError::Capacity),
        "exhausted with both live"
    );
    alloc.release(&[x], &[]);
    assert_eq!(
        alloc.claim(cap),
        Err(PublishError::Capacity),
        "a freed chunk is never reused: process-shared memos may still name its words \
         (rows are reused only inside the slab that owns them, at a new generation)"
    );
    assert_eq!(alloc.free_len(), 1, "the freed chunk stays on the list");
}

#[test]
fn a_dropped_slab_returns_its_chunks_to_the_process() {
    crate::test_isolation::in_own_process(|| {
        let before = super::CHUNKS.free_len();
        let mut slab = ShapeSlab::new();
        for i in 0..(super::DYNAMIC_CHUNK_ROWS + 1) {
            slab.publish_dynamic(ShapeId(SHAPE_ID_BASE + 9000 + i), record())
                .unwrap();
        }
        assert_eq!(slab.chunks.len(), 2);
        drop(slab);
        assert_eq!(super::CHUNKS.free_len(), before + 2);
    });
}

#[test]
fn region_bookkeeping_is_independent_of_process_history() {
    // Burn a long history of chunks (live elsewhere), then a late agent's
    // bookkeeping covers only its own chunk.
    let mut burned = ShapeSlab::new();
    for _ in 0..4000 {
        super::CHUNKS.claim(burned.region.capacity()).unwrap();
    }
    burned.chunks.clear();
    let mut late = ShapeSlab::new();
    late.publish_dynamic(ShapeId(SHAPE_ID_BASE + 12000), record())
        .unwrap();
    assert_eq!(late.region.leaf_count(), 1);
    assert_eq!(late.region.committed_bytes(), late.region.page);
}

// ---------------------------------------------------------------------------
// Row reuse. The test slabs mint words of a few generation bits, so reuse can
// be exercised on a target whose own words have none.
// ---------------------------------------------------------------------------

/// Three generation bits: eight occupants per row, 23 row bits.
type Gen3 = ShapeSlab<3>;

fn publish(slab: &mut Gen3, n: u32) -> PublishedShape {
    slab.publish_dynamic(ShapeId(SHAPE_ID_BASE + 20_000 + n), record())
        .unwrap()
}

/// The checked read of this agent's directory, aimed at `slab` instead.
fn checked<const GB: u32, const FAMILY: bool>(
    slab: &ShapeSlab<GB>,
    word: LayoutWord,
) -> Option<*mut ShapeRecord> {
    let dir = BandDir::empty(0);
    dir.flat_base
        .set(ShapeSlab::<GB>::flat_base_of(slab.region.base()));
    dir.flat_ids
        .set(ShapeSlab::<GB>::flat_ids_of(slab.row_bound));
    let (tops, len, shift) = slab.region.commit_view();
    let commit = (
        std::cell::Cell::new(tops),
        std::cell::Cell::new(len),
        std::cell::Cell::new(shift),
    );
    ShapeSlab::<GB>::record_for_word_in::<FAMILY>(&dir, &commit, word)
}

#[test]
fn a_freed_row_is_reused_with_its_next_generation() {
    let mut slab = Gen3::with_split();
    let a = publish(&mut slab, 1);
    let b = publish(&mut slab, 2);
    let row = ShapeSlab::<3>::row_of(a.word);
    assert_eq!(WordSplit::<3>::generation(a.word), 0);
    assert_eq!(ShapeSlab::<3>::row_of(b.word), row + 1);
    let bound = slab.row_bound;

    slab.remove(a.identity).unwrap();
    assert_eq!(slab.free_rows.len(), 1);
    // The next publication takes the freed row, not a fresh one.
    let c = publish(&mut slab, 3);
    assert!(slab.free_rows.is_empty());
    assert_eq!(ShapeSlab::<3>::row_of(c.word), row);
    assert_eq!(WordSplit::<3>::generation(c.word), 1);
    assert_ne!(c.word, a.word);
    assert_eq!(slab.row_bound, bound, "no fresh row was issued");
    assert_eq!(slab.next_row, bound);
    // The row holds the new occupant and only it.
    let record = unsafe { *slab.record_for_handle(c.word) };
    assert_eq!(record.shape_id, c.identity);
    assert_eq!(record.layout_word, c.word);
    assert!(slab.record_ptr(a.identity).is_none());
    // The neighbour is untouched.
    assert_eq!(slab.handle_by_identity(b.identity), Some(b.word));

    // Newest first, and each generation follows its row's last.
    slab.remove(c.identity).unwrap();
    slab.remove(b.identity).unwrap();
    let d = publish(&mut slab, 4);
    let e = publish(&mut slab, 5);
    assert_eq!(ShapeSlab::<3>::row_of(d.word), row + 1);
    assert_eq!(WordSplit::<3>::generation(d.word), 1);
    assert_eq!(ShapeSlab::<3>::row_of(e.word), row);
    assert_eq!(WordSplit::<3>::generation(e.word), 2);
    assert_eq!(slab.row_bound, bound);
}

#[test]
fn a_reused_row_is_reinitialised_and_recommitted() {
    let mut slab = Gen3::with_split();
    let mut dirty = record();
    dirty.hole_count = 7;
    let a = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 21_000), dirty)
        .unwrap();
    assert_eq!(slab.region.committed_bytes(), slab.region.page);
    slab.remove(a.identity).unwrap();
    // The only record of its page went: the page is given back, zeroed.
    assert_eq!(slab.region.committed_bytes(), 0);
    let b = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 21_001), record())
        .unwrap();
    assert_eq!(
        ShapeSlab::<3>::row_of(b.word),
        ShapeSlab::<3>::row_of(a.word)
    );
    assert_eq!(slab.region.committed_bytes(), slab.region.page);
    let reused = unsafe { *slab.record_for_handle(b.word) };
    assert!(reused.present());
    assert_eq!(reused.hole_count, 0, "nothing of the last occupant is left");
    assert_eq!(reused.shape_id, b.identity);
    assert_eq!(slab.len(), 1);
}

#[test]
fn a_stale_word_reads_absent_through_every_checked_reader() {
    let mut slab = Gen3::with_split();
    let a = publish(&mut slab, 1);
    assert!(slab.handle_record_ptr(a.word).is_some());
    assert!(checked::<3, false>(&slab, a.word).is_some());
    slab.remove(a.identity).unwrap();
    // Retired and not yet reused: absent, as before.
    assert!(slab.handle_record_ptr(a.word).is_none());
    assert!(checked::<3, false>(&slab, a.word).is_none());

    let b = publish(&mut slab, 2);
    assert_eq!(
        ShapeSlab::<3>::row_of(a.word),
        ShapeSlab::<3>::row_of(b.word)
    );
    // The row is occupied again: the stale word still names it, and still
    // reads absent; the new occupant's word reads it.
    assert!(slab.get_handle(a.word).is_none());
    assert!(slab.lift_handle(a.word).is_none());
    assert!(slab.handle_record_ptr(a.word).is_none());
    assert!(checked::<3, false>(&slab, a.word).is_none());
    assert!(checked::<3, true>(&slab, a.word).is_none());
    assert!(
        slab.remove_handle(a.word).is_none(),
        "a stale word removes nothing"
    );
    assert_eq!(slab.len(), 1);
    let live = slab.handle_record_ptr(b.word).unwrap();
    assert_eq!(checked::<3, false>(&slab, b.word), Some(live));
    assert_eq!(checked::<3, true>(&slab, b.word), Some(live));
    // The shadow bit is a fact of the receiver, not of the occupant.
    assert_eq!(checked::<3, false>(&slab, b.word.shadowed()), Some(live));
    assert!(checked::<3, false>(&slab, a.word.shadowed()).is_none());
    // The unchecked receiver read trusts the header; the checked one is what
    // a held word must use.
    let removed = slab.remove_handle(b.word).unwrap();
    assert_eq!(removed.shape_id, b.identity);
}

#[test]
fn a_word_held_in_a_memo_misses_once_its_row_has_a_new_occupant() {
    // Read-site memos, transition entries and inline caches compare the held
    // word with the receiver's header word. A reused row's words differ in
    // their generation, so the comparison misses where the row bits agree.
    let mut slab = Gen3::with_split();
    let a = publish(&mut slab, 1);
    let held = a.word;
    slab.remove(a.identity).unwrap();
    let b = publish(&mut slab, 2);
    assert_eq!(ShapeSlab::<3>::row_of(held), ShapeSlab::<3>::row_of(b.word));
    assert_eq!(
        WordSplit::<3>::row_bits(held),
        WordSplit::<3>::row_bits(b.word)
    );
    assert_ne!(held, b.word);
    assert_ne!(held.0 & WordSplit::<3>::INDEX_MASK, 0);
    let header = unsafe { (*slab.record_for_handle(b.word)).layout_word };
    assert_ne!(
        held, header,
        "the occupant's own word is the only one that hits"
    );
    assert_eq!(b.word, header);
}

#[test]
fn a_word_a_record_or_payload_holds_reads_absent_not_as_the_next_occupant() {
    // A weak edge (`field_define_target`), a proof payload (`unproven`) or a
    // word read before a collecting append is held by something that does not
    // carry the shape it names: the shape can retire and its row be reused.
    // Only a read that compares the generation tells the two occupants apart.
    let mut slab = Gen3::with_split();
    let held_shape = publish(&mut slab, 1);
    let held = held_shape.word;
    assert!(checked::<3, true>(&slab, held).is_some());
    slab.remove(held_shape.identity).unwrap();
    let next = publish(&mut slab, 2);
    assert_eq!(
        ShapeSlab::<3>::row_of(held),
        ShapeSlab::<3>::row_of(next.word)
    );

    // The row-only read a receiver's own header word may use resolves the
    // held word to the NEW occupant: a different shape, not an absent one.
    let by_row = unsafe { slab.record_for_handle(held) };
    assert_eq!(unsafe { (*by_row).shape_id }, next.identity);
    assert_ne!(unsafe { (*by_row).shape_id }, held_shape.identity);

    // The checked read behind `shape_record_for_word` and
    // `shape_descriptor_for_word` answers absent, with and without the
    // function family rows, and with the shadow bit a receiver may add.
    assert!(checked::<3, true>(&slab, held).is_none());
    assert!(checked::<3, false>(&slab, held).is_none());
    assert!(checked::<3, true>(&slab, held.shadowed()).is_none());
    assert!(slab.handle_record_ptr(held).is_none());
    // The occupant's own word still reads its record.
    assert_eq!(
        checked::<3, true>(&slab, next.word),
        Some(by_row),
        "the new occupant is read through its own word"
    );
}

/// A record as the runtime publishes the function family's.
fn family_record(kind: ShapeObjectKind, proto: u64, summary: u8) -> ShapeRecord {
    let mut record = ShapeRecord::new(0, 0, 0, 0, kind, 0)
        .with_proto_id(proto)
        .with_summary(summary)
        .with_special_facts(crate::object::field_rep::REP_ANY, &[], &[]);
    record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    record
}

fn family_rows() -> impl Iterator<Item = (ShapeId, LayoutWord, ShapeRecord)> {
    crate::closure::shape::intrinsic_shapes().map(|(id, kind, proto, summary)| {
        let index = if id == crate::codegen_abi::FUNCTION_DICTIONARY_SHAPE {
            4
        } else {
            id - crate::codegen_abi::FUNCTION_SHAPE_BASE
        };
        (
            ShapeId(id),
            LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(index)),
            family_record(kind, proto, summary),
        )
    })
}

#[test]
fn rows_the_image_names_are_never_recycled() {
    let mut slab = Gen3::with_split();
    // A static row of an image, and a function family row.
    let id = ShapeId(SHAPE_ID_BASE + 22_000);
    let word = LayoutWord::new(LayoutRow(NATIVE_LAYOUT_ROWS - 1), 0, 0).unwrap();
    slab.publish_static(id, word, record()).unwrap();
    let (family, family_word, family_record) = family_rows().next().unwrap();
    assert_eq!(
        slab.publish_static(family, family_word, family_record)
            .unwrap()
            .word,
        family_word
    );
    assert!(checked::<3, true>(&slab, family_word).is_some());
    slab.remove(id).unwrap();
    slab.remove(family).unwrap();
    assert!(
        slab.free_rows.is_empty(),
        "static rows are never offered again"
    );
    let fresh = publish(&mut slab, 1);
    assert!(ShapeSlab::<3>::row_of(fresh.word) >= super::DYNAMIC_BASE_ROWS);
    assert_eq!(WordSplit::<3>::generation(fresh.word), 0);
    // A dynamic row is.
    slab.remove(fresh.identity).unwrap();
    assert_eq!(slab.free_rows.len(), 1);
}

#[test]
fn the_function_family_words_keep_their_identity_at_any_split() {
    let mut slab = Gen3::with_split();
    let mut published = 0;
    for (id, word, record) in family_rows() {
        assert_eq!(slab.publish_static(id, word, record).unwrap().word, word);
        let live = slab.handle_record_ptr(word).unwrap();
        assert_eq!(checked::<3, true>(&slab, word), Some(live));
        // A word of the same row bits and another generation is not it.
        let other = LayoutWord(word.0 ^ (1 << WordSplit::<3>::ROW_BITS));
        assert!(slab.handle_record_ptr(other).is_none());
        assert!(checked::<3, true>(&slab, other).is_none());
        published += 1;
    }
    assert_eq!(published, crate::codegen_abi::FUNCTION_FAMILY_ROWS);
    // No minted word is a family word, at the newest generation of the
    // highest row either.
    let top = WordSplit::<3>::encode(
        LayoutRow(WordSplit::<3>::ROW_CAPACITY - 1),
        WordSplit::<3>::GEN_MAX,
        0,
        0,
    )
    .unwrap();
    assert!(slab.handle_record_ptr(top).is_none());
    assert!(checked::<3, true>(&slab, top).is_none());
}

#[test]
fn a_slab_with_no_generation_bits_reuses_nothing() {
    let mut slab = ShapeSlab::<0>::with_split();
    let a = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 23_000), record())
        .unwrap();
    slab.remove(a.identity).unwrap();
    assert!(slab.free_rows.is_empty());
    let b = slab
        .publish_dynamic(ShapeId(SHAPE_ID_BASE + 23_001), record())
        .unwrap();
    assert_eq!(
        ShapeSlab::<0>::row_of(b.word),
        ShapeSlab::<0>::row_of(a.word) + 1
    );
    // The slab the runtime uses on a 64-bit target is this one: all 26 bits
    // are row bits and nothing is reused. A 32-bit target splits the field.
    assert_eq!(
        crate::codegen_abi::LAYOUT_GEN_BITS == 0,
        cfg!(target_pointer_width = "64")
    );
}

#[test]
fn a_row_with_no_generation_left_is_retired_for_good() {
    // One generation bit: two occupants per row.
    let mut slab = ShapeSlab::<1>::with_split();
    let id = |n| ShapeId(SHAPE_ID_BASE + 24_000 + n);
    let a = slab.publish_dynamic(id(1), record()).unwrap();
    slab.remove(a.identity).unwrap();
    let b = slab.publish_dynamic(id(2), record()).unwrap();
    assert_eq!(
        ShapeSlab::<1>::row_of(b.word),
        ShapeSlab::<1>::row_of(a.word)
    );
    assert_eq!(WordSplit::<1>::generation(b.word), 1);
    slab.remove(b.identity).unwrap();
    assert!(
        slab.free_rows.is_empty(),
        "the newest generation is the last"
    );
    let c = slab.publish_dynamic(id(3), record()).unwrap();
    assert_eq!(
        ShapeSlab::<1>::row_of(c.word),
        ShapeSlab::<1>::row_of(a.word) + 1,
        "a fresh row, at generation 0"
    );
    assert_eq!(WordSplit::<1>::generation(c.word), 0);
    // Neither word of the spent row reads the new occupant.
    assert!(slab.handle_record_ptr(a.word).is_none());
    assert!(slab.handle_record_ptr(b.word).is_none());
}

#[test]
fn a_bounded_live_set_needs_a_bounded_number_of_rows() {
    // The wasm32 failure, at test scale: one live shape at a time, minted and
    // retired over and over. Rows used stay near the number of occupants a
    // row can have, not the number of mints.
    let mut slab = Gen3::with_split();
    let mints = 10_000u32;
    let mut last = None;
    for n in 0..mints {
        let published = publish(&mut slab, n);
        if let Some(previous) = last.replace(published) {
            slab.remove(previous.identity).unwrap();
            assert!(slab.handle_record_ptr(previous.word).is_none());
        }
    }
    // This slab's own chunks: the chunk allocator is process-wide, so where
    // its rows start depends on what other tests claimed before.
    let issued = slab.chunks.len() as u32 * super::DYNAMIC_CHUNK_ROWS;
    let occupants = WordSplit::<3>::GEN_MAX + 1;
    assert!(
        issued <= (mints / occupants + 2).next_multiple_of(super::DYNAMIC_CHUNK_ROWS),
        "{issued} rows issued for {mints} mints"
    );
    assert_eq!(slab.len(), 1);
}

#[test]
fn a_rekey_reuses_its_own_row_at_the_next_generation() {
    // The squeeze and delete rekeys remove the record by its word and publish
    // it again at once: the receiver is restamped with the new word.
    let mut slab = Gen3::with_split();
    let a = publish(&mut slab, 1);
    let mut moved = slab.remove_handle(a.word).unwrap();
    moved.hole_count = 3;
    let b = slab.publish_dynamic(a.identity, moved).unwrap();
    assert_eq!(
        ShapeSlab::<3>::row_of(b.word),
        ShapeSlab::<3>::row_of(a.word)
    );
    assert_eq!(WordSplit::<3>::generation(b.word), 1);
    assert!(slab.handle_record_ptr(a.word).is_none());
    assert_eq!(
        slab.handle_record_ptr(b.word)
            .map(|p| unsafe { (*p).shape_id }),
        Some(a.identity)
    );
}

#[test]
fn agents_reuse_only_their_own_rows() {
    // Each slab's free list holds rows of its own chunks: (row, generation)
    // stays unique across agents, which is what the process-shared memos
    // rely on.
    let mut a = Gen3::with_split();
    let mut b = Gen3::with_split();
    let a_words: Vec<_> = (0..4).map(|n| publish(&mut a, n)).collect();
    let b_words: Vec<_> = (0..4).map(|n| publish(&mut b, 100 + n)).collect();
    for p in &a_words {
        a.remove(p.identity).unwrap();
    }
    for p in &b_words {
        b.remove(p.identity).unwrap();
    }
    let a_again: Vec<_> = (0..4).map(|n| publish(&mut a, 200 + n)).collect();
    let b_again: Vec<_> = (0..4).map(|n| publish(&mut b, 300 + n)).collect();
    let mut seen = std::collections::HashSet::new();
    for p in a_words
        .iter()
        .chain(&b_words)
        .chain(&a_again)
        .chain(&b_again)
    {
        assert!(seen.insert(p.word.0), "word {:#x} minted twice", p.word.0);
    }
    for p in &a_again {
        let row = ShapeSlab::<3>::row_of(p.word);
        assert!(
            a_words
                .iter()
                .any(|q| ShapeSlab::<3>::row_of(q.word) == row)
        );
        assert!(
            b_words
                .iter()
                .all(|q| ShapeSlab::<3>::row_of(q.word) != row)
        );
    }
    // Another agent's word is no row of this one's: it is not issued here.
    assert!(a.handle_record_ptr(b_words[0].word).is_none());
}

#[test]
fn clear_offers_every_dynamic_row_again() {
    let mut slab = Gen3::with_split();
    for n in 0..5 {
        publish(&mut slab, n);
    }
    slab.clear();
    assert_eq!(slab.len(), 0);
    assert_eq!(slab.free_rows.len(), 5);
}

/// R-ROW-IMAGE: an image row at a static row that already holds a record (a
/// built-in's) is refused in every build, and the record is left as it was.
#[test]
fn an_image_row_at_a_present_static_row_is_refused() {
    let mut slab = ShapeSlab::new();
    let id = ShapeId(EXOTIC_SHAPE_ID_BASE + 17);
    let word = LayoutWord::new(LayoutRow(1), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN).unwrap();
    slab.publish_static(id, word, record()).unwrap();
    let builtin = unsafe { *slab.record_for_handle(word) };
    assert!(builtin.present());
    let mut image = builtin;
    image.shape_id = ShapeId(id.0 + 1);
    let refused = unsafe { slab.copy_static_rows(1, &[image]) };
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(unsafe { (*slab.record_for_handle(word)).shape_id }, id);
    // The twin: a vacant image row, or one at a vacant static row, copies.
    assert_eq!(
        unsafe { slab.copy_static_rows(1, &[ShapeRecord::EMPTY]) },
        Ok(0)
    );
}

#[test]
fn image_constfn_extras_survive_restart_retirement_and_reseeding() {
    let infos = [ConstFnSlotInfo {
        slot: 40,
        info: crate::builtins::fn_metadata_owner::test_registered_infos(1)[0],
    }];
    let id = ShapeId(EXOTIC_SHAPE_ID_BASE + 17);
    let word = LayoutWord::new(LayoutRow(1), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN).unwrap();
    let mut image = ShapeRecord::plain_seed_list_templates()[1].with_plain_row(
        perry_abi::shape_record::PlainSeed {
            keys: 0x1000,
            count: 41,
            live: 41,
            node: 1,
            id,
            word,
            ..Default::default()
        },
    );
    let fresh = image.with_special_facts(0, &infos, &[]);
    // A non-heap header with exactly the image lifetime. A Box free here
    // would be invalid even on the first retirement.
    let mut header =
        unsafe { *Box::from_raw(new_extras(&infos, &[]) as usize as *mut ShapeExtras) };
    image.extras = (&raw mut header) as usize as u64 | IMAGE_EXTRAS;
    for round in 0..3 {
        let mut slab = ShapeSlab::new();
        assert_eq!(unsafe { slab.copy_static_rows(1, &[image]) }, Ok(1));
        let p = slab.record_ptr(id).unwrap();
        let r = unsafe { &mut *p };
        assert!(fresh.same_but_extension(r));
        assert_eq!(r.lift(p).constfn_infos(), infos);
        r.deprecate_special_to_any(40);
        r.note_rollback_parent(word);
        r.key_add_edges_mut();
        crate::image_restart::perry_image_restart_v1();
        assert_eq!(r.tail_deprecation(0), 1 << 8);
        if round == 0 {
            slab.clear();
        }
        drop(slab);
        assert!(fresh.same_but_extension(&image));
    }
    unsafe { fresh.release_extras() };
}

#[test]
fn a_constfn_image_with_the_wrong_tail_word_count_differs() {
    let infos = [ConstFnSlotInfo {
        slot: 40,
        info: crate::builtins::fn_metadata_owner::test_registered_infos(1)[0],
    }];
    let fresh = ShapeRecord::new(0, 41, 41, 0, ShapeObjectKind::Ordinary, 0).with_special_facts(
        0,
        &infos,
        &[],
    );
    let mut header =
        unsafe { *Box::from_raw(new_extras(&infos, &[]) as usize as *mut ShapeExtras) };
    header.tail_to_any = Vec::new().into_boxed_slice().into();
    let mut bad = fresh;
    bad.extras = (&raw mut header) as usize as u64 | IMAGE_EXTRAS;
    assert!(!fresh.same_but_extension(&bad));
    unsafe { fresh.release_extras() };
}

/// Twins of the extension-owner check: a record copied with its extension
/// word, for an image header (which no allocator reports: the first
/// retirement would clear the survivor's learned bits) and for a heap box.
#[test]
fn a_copied_record_that_keeps_its_extension_word_is_caught() {
    let infos = [ConstFnSlotInfo {
        slot: 40,
        info: crate::builtins::fn_metadata_owner::test_registered_infos(1)[0],
    }];
    let row = |n: u32| {
        let id = ShapeId(EXOTIC_SHAPE_ID_BASE + 17 + n);
        let word =
            LayoutWord::new(LayoutRow(1 + n), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN).unwrap();
        ShapeRecord::plain_seed_list_templates()[1].with_plain_row(
            perry_abi::shape_record::PlainSeed {
                keys: 0x1000,
                count: 41,
                live: 41,
                node: 1,
                id,
                word,
                ..Default::default()
            },
        )
    };
    let boxed = || new_extras(&infos, &[]);
    let mut headers =
        [(); 2].map(|()| unsafe { *Box::from_raw(boxed() as usize as *mut ShapeExtras) });
    let [first, second] = headers
        .each_mut()
        .map(|header| (&raw mut *header) as usize as u64 | IMAGE_EXTRAS);
    let heap = [boxed(), boxed()];
    for (extras, owners) in [
        ([first, second], Some(2)),
        ([first, first], None),
        // The tag is no part of the owner.
        ([first, first & !IMAGE_EXTRAS], None),
        (heap, Some(0)),
        ([heap[0], heap[0]], None),
    ] {
        let mut slab = ShapeSlab::new();
        let mut rows = [row(0), row(1)];
        for (row, extras) in rows.iter_mut().zip(extras) {
            row.extras = extras;
        }
        assert_eq!(unsafe { slab.copy_static_rows(1, &rows) }, Ok(2));
        let words = rows.map(|row| row.layout_word);
        assert_eq!(
            slab.extras_owners(),
            owners.map(|image| (2, image)).ok_or(words)
        );
        // This fixture owns the extensions: the slab must release none.
        slab.for_each(|_, record| unsafe { (*record).extras = 0 });
    }
    for extras in heap {
        drop(unsafe { Box::from_raw(extras as usize as *mut ShapeExtras) });
    }
}

/// Two headers: retiring one record clears its own header only, and the
/// other record keeps what it learned.
#[test]
fn retiring_one_image_record_leaves_the_other_header_alone() {
    let infos = [ConstFnSlotInfo {
        slot: 40,
        info: crate::builtins::fn_metadata_owner::test_registered_infos(1)[0],
    }];
    let mut headers = [(); 2]
        .map(|()| unsafe { *Box::from_raw(new_extras(&infos, &[]) as usize as *mut ShapeExtras) });
    let mut n = 0;
    let rows = headers.each_mut().map(|header| {
        let id = ShapeId(EXOTIC_SHAPE_ID_BASE + 17 + n);
        let word =
            LayoutWord::new(LayoutRow(1 + n), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN).unwrap();
        n += 1;
        let mut row = ShapeRecord::plain_seed_list_templates()[1].with_plain_row(
            perry_abi::shape_record::PlainSeed {
                keys: 0x1000,
                count: 41,
                live: 41,
                node: 1,
                id,
                word,
                ..Default::default()
            },
        );
        row.extras = (&raw mut *header) as usize as u64 | IMAGE_EXTRAS;
        row
    });
    let mut slab = ShapeSlab::new();
    assert_eq!(unsafe { slab.copy_static_rows(1, &rows) }, Ok(2));
    for row in &rows {
        let live = unsafe { &*slab.record_ptr(row.shape_id).unwrap() };
        assert!(live.deprecate_special_to_any(40));
    }
    let gone = slab.remove(rows[0].shape_id).unwrap();
    unsafe { gone.release_extras() };
    assert_eq!(rows[0].tail_deprecation(0), 0);
    let kept = unsafe { &*slab.record_ptr(rows[1].shape_id).unwrap() };
    assert_eq!(kept.tail_deprecation(0), 1 << 8);
    assert_eq!(slab.extras_owners(), Ok((1, 1)));
    drop(slab);
    assert_eq!(rows[1].tail_deprecation(0), 0);
}
