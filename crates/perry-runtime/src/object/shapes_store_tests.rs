use super::*;
use crate::codegen_abi::{LayoutWord, ShapeId};
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

#[test]
fn scalar_reverse_edges_do_not_allocate_or_masquerade_as_owned_extensions() {
    let mut record = ShapeRecord::new(0x1000, 1, 1, 0, ShapeObjectKind::Ordinary, 0);
    for parent in [SHAPE_ID_BASE, u32::MAX, 0] {
        record.note_rollback_parent(LayoutWord(parent));
        assert_eq!(record.rollback_parent(), LayoutWord(parent));
        assert!(!record.has_boxed_extras());
        assert!(record.constfn_infos().is_empty());
        assert!(record.brands().is_empty());
        assert_eq!(record.deprecation_targets(), (0, 0));
        let at = std::ptr::addr_of_mut!(record);
        let descriptor = record.lift(at);
        assert_eq!(descriptor.extras, 0);
        assert!(descriptor.constfn_infos().is_empty());
        assert!(descriptor.brands().is_empty());
        assert_eq!(descriptor.deprecation_targets(), (0, 0));
    }
    // Retiring an integer edge must never try to free it as a pointer.
    unsafe { record.release_extras() };

    let mut branded = ShapeRecord::new(0x1000, 1, 1, 0, ShapeObjectKind::Ordinary, 0)
        .with_special_facts(0, &[], &[17]);
    branded.note_rollback_parent(LayoutWord(SHAPE_ID_BASE));
    assert!(branded.has_boxed_extras());
    assert_eq!(branded.rollback_parent(), LayoutWord(SHAPE_ID_BASE));
    assert_eq!(branded.brands(), &[17]);
    assert!(branded.constfn_infos().is_empty());
    let at = std::ptr::addr_of_mut!(branded);
    assert_eq!(branded.lift(at).brands(), &[17]);
    unsafe { branded.release_extras() };
}

/// Every kind survives the record field, and the two store-fact kinds
/// (charter step 3) occupy codes 5 and 6 — distinct values, so distinct
/// ShapeIds for otherwise identical facts.
#[test]
fn kind_codes_round_trip() {
    for kind in [
        ShapeObjectKind::Ordinary,
        ShapeObjectKind::Class,
        ShapeObjectKind::Function,
        ShapeObjectKind::FunctionDictionary,
        ShapeObjectKind::OrdinaryUnmarked,
        ShapeObjectKind::OrdinaryNumericProof,
        ShapeObjectKind::NativeNamespace,
        ShapeObjectKind::FunctionBoundCall,
        ShapeObjectKind::FunctionBoundApply,
        ShapeObjectKind::FunctionBound,
        ShapeObjectKind::OrdinaryNativeAlias,
        ShapeObjectKind::OrdinaryUnmarkedNativeAlias,
        ShapeObjectKind::CallableOrdinary,
    ] {
        assert_eq!(kind as u8, kind.code() as u8, "kind cache decoding ordinal");
        assert!(kind.code() as u32 <= RECORD_KIND_MAX_CODE);
        let mut r = ShapeRecord::new(0x1000, 1, 1, 0, kind, 0)
            .with_summary(crate::object::key_attrs::SUMMARY_KEY_BITS);
        assert_eq!(r.summary(), crate::object::key_attrs::SUMMARY_KEY_BITS);
        assert_eq!(r.object_kind(), kind);
        for births in [0, 1, 7, 8, 15, 16, u32::MAX] {
            r.set_tracked_births(births);
            assert_eq!(r.tracked_births(), births.min(15));
            assert_eq!(r.object_kind(), kind, "birth count overlaps kind");
            assert_eq!(
                r.summary(),
                crate::object::key_attrs::SUMMARY_KEY_BITS,
                "birth count overlaps summary"
            );
        }
        for other in [ShapeObjectKind::Ordinary, ShapeObjectKind::OrdinaryUnmarked] {
            if other != kind {
                assert!(!r.facts_match(0x1000, 1, 1, 0, other, 0));
                assert_ne!(
                    facts_key(0x1000, 1, 1, 0, kind, 0),
                    facts_key(0x1000, 1, 1, 0, other, 0)
                );
            }
        }
    }
}

/// `locate` agrees with the band constants at every boundary, and an id
/// outside the ShapeId range lands in the always-empty band 3.
#[test]
fn locate_names_the_band_and_index_at_every_boundary() {
    use super::super::SHAPE_ID_END;
    let cases = [
        (SHAPE_ID_BASE, 0, 0),
        (SITE_SHAPE_ID_END - 1, 0, (DICT_REL - 1) as usize),
        (SITE_SHAPE_ID_END, 1, 0),
        (
            EXOTIC_SHAPE_ID_BASE - 1,
            1,
            (EXOTIC_REL - DICT_REL - 1) as usize,
        ),
        (EXOTIC_SHAPE_ID_BASE, 2, 0),
        (SHAPE_ID_END - 1, 2, (END_REL - EXOTIC_REL - 1) as usize),
    ];
    for (id, band, index) in cases {
        assert_eq!(locate(id), (band, index), "{id:#x}");
    }
    for id in [0, 1, SHAPE_ID_BASE - 1] {
        assert_eq!(locate(id).0, 3, "{id:#x}");
    }
    // Bit 30 is the layout word's shadow bit; no ShapeId has it, so a word
    // that still carries it names no identity band.
    let shadow = crate::object::overflow::SHADOW_BIT;
    for (id, _, _) in cases {
        assert_eq!(locate(id | shadow).0, 3, "{id:#x} under the shadow bit");
    }
    assert_eq!(locate(SHAPE_ID_END - 1).0, 2);
}

/// The agent directory ([`AGENT_SHAPE_DIR_TLS`]) is the agent slab's, entry
/// for entry, in every band, and per agent; an id that names no record —
/// never minted, retired, past every page, in no band, or read before the
/// agent has any runtime state — reads the shared empty record: not
/// present, every lane `Any`, position bound 0. Runs on threads of its
/// own, each its own agent, so the records it installs are seen by
/// nothing else.
#[test]
fn the_agent_directory_is_the_agent_slab_and_an_absent_id_reads_empty() {
    use super::super::{
        SHAPE_ID_END, alloc_exotic_shape_id, alloc_shape_id, shape_record_by_id, shape_rep_by_id,
    };
    fn absent(id: u32) {
        // SAFETY: `agent_record` never returns null.
        let r = unsafe { &*ShapeSlab::agent_record(ShapeId(id)) };
        assert!(!r.present(), "{id:#x} reads a present record");
        assert_eq!(r.rep, 0, "{id:#x}: absent rep");
        assert_eq!(r.position_bound(), 0, "{id:#x}: absent position bound");
        assert!(shape_record_by_id(ShapeId(id)).is_none(), "{id:#x}");
        assert_eq!(shape_rep_by_id(ShapeId(id)), 0, "{id:#x}");
    }
    // Ids no counter reaches in a test process, in and around every band.
    const NEVER: [u32; 10] = [
        0,
        1,
        0x7FFF_FF00,
        SHAPE_ID_BASE - 1,
        SITE_SHAPE_ID_END - 1,
        EXOTIC_SHAPE_ID_BASE - 1,
        SHAPE_ID_END - 1,
        SHAPE_ID_END,
        0xF000_0000,
        u32::MAX,
    ];
    std::thread::spawn(|| {
        // No runtime state yet: the const directory answers.
        for id in NEVER {
            absent(id);
        }
        let table = &crate::state::state().shapes;
        let ids = [
            alloc_shape_id(super::super::PROTO_ID_DEFAULT).unwrap().0,
            alloc_exotic_shape_id(super::super::PROTO_ID_DEFAULT)
                .unwrap()
                .0,
        ];
        let reps = [0b01u64, 0b10 << 4];
        for (&id, &rep) in ids.iter().zip(&reps) {
            // Keyless: nothing here ever dereferences a keys word.
            let record = ShapeRecord::new(0, 0, 3, 0, ShapeObjectKind::Ordinary, 0).with_rep(rep);
            // SAFETY: no slab reference is held.
            unsafe { table.slab_mut().insert(ShapeId(id), record) };
        }
        let check = |ids: &[u32], reps: &[u64]| {
            for (&id, &rep) in ids.iter().zip(reps) {
                assert_eq!(
                    table.slab().record_ptr(ShapeId(id)),
                    Some(ShapeSlab::agent_record(ShapeId(id)))
                );
                assert_eq!(shape_rep_by_id(ShapeId(id)), rep, "{id:#x}");
                assert_eq!(
                    shape_record_by_id(ShapeId(id)).map(|r| r.live_inline_slot_count()),
                    Some(3)
                );
                // The id's chunk neighbour is allocated and absent, unless it
                // is a native birth layout seeded at agent creation.
                let native = super::super::shapes_branded_birth::WEAKMAP_BIRTH_LAYOUT
                    ..super::super::shapes_branded_birth::NATIVE_BIRTH_LAYOUT_END;
                if native.contains(&(id ^ 1)) {
                    assert!(
                        shape_record_by_id(ShapeId(id ^ 1)).is_some(),
                        "{:#x} seed",
                        id ^ 1
                    );
                } else {
                    absent(id ^ 1);
                }
            }
        };
        check(&ids, &reps);
        for id in NEVER {
            absent(id);
        }
        // Growing a band's page vector moves its buffer: the directory
        // follows, and the records already there are still found.
        // In the top group's plain-kind granule: the record has the default
        // identity.
        let far = SITE_SHAPE_ID_END - 3 * (1 << super::super::SHAPE_ID_KIND_SHIFT) - 2;
        let record = ShapeRecord::new(0, 0, 3, 0, ShapeObjectKind::Ordinary, 0).with_rep(0b01);
        // SAFETY: no slab reference is held.
        unsafe { table.slab_mut().insert(ShapeId(far), record) };
        check(&ids, &reps);
        check(&[far], &[0b01]);
        // Another agent sees none of this agent's records, before and
        // after it builds its own state.
        std::thread::spawn(move || {
            for id in ids {
                absent(id);
            }
            let _ = crate::state::state();
            for id in ids.into_iter().chain([far]) {
                absent(id);
            }
        })
        .join()
        .unwrap();
        // Retired, and its chunk and page released: absent again, and the
        // directory shrinks with the slab.
        for id in ids.into_iter().chain([far]) {
            // SAFETY: no slab reference is held.
            assert!(unsafe { table.slab_mut().remove(ShapeId(id)) }.is_some());
            absent(id);
        }
        // SAFETY: no slab reference is held.
        unsafe { table.slab_mut().release_empty_chunks() };
        for id in ids.into_iter().chain([far]).chain(NEVER) {
            absent(id);
        }
    })
    .join()
    .unwrap();
}

#[test]
fn slab_records_are_addressed_by_id_and_keep_their_address() {
    let mut slab = ShapeSlab::new();
    let id_a = ShapeId(SHAPE_ID_BASE + 5);
    let id_b = ShapeId(SHAPE_ID_BASE + 5 + (CHUNK_LEN * PAGE_LEN) as u32 * 3);
    assert_eq!(slab.get(id_a), None);
    assert_eq!(
        slab.insert(
            id_a,
            ShapeRecord::new(0x1000, 1, 1, 0, ShapeObjectKind::Ordinary, 0)
        )
        .map(|r| r.keys),
        None
    );
    let a_ptr = slab.record_ptr(id_a).expect("present");
    // A later insert into another chunk must not move the first record.
    slab.insert(
        id_b,
        ShapeRecord::new(0x2000, 2, 2, 7, ShapeObjectKind::Class, 1),
    );
    assert_eq!(slab.record_ptr(id_a), Some(a_ptr));
    assert_eq!(slab.len(), 2);
    assert_eq!(slab.chunk_count(), 2);
    let b = slab.get(id_b).unwrap();
    assert_eq!(b.object_kind(), ShapeObjectKind::Class);
    assert_eq!(b.semantic_generation, 7);
    assert_eq!(b.hole_count, 1);
    assert!(b.facts_match(0x2000, 2, 2, 7, ShapeObjectKind::Class, 1));
    assert!(!b.facts_match(0x2000, 2, 2, 7, ShapeObjectKind::Ordinary, 1));
    // Ids outside the range and never-minted ids resolve to nothing.
    assert_eq!(slab.get(ShapeId(0)), None);
    assert_eq!(slab.get(ShapeId(SHAPE_ID_BASE + 6)), None);
    assert_eq!(slab.get(ShapeId(super::super::SHAPE_ID_END - 1)), None);
    assert_eq!(slab.ids(), vec![id_a, id_b]);
    // Removal clears the record and, once a chunk is empty, the chunk.
    assert_eq!(slab.remove(id_a).map(|r| r.keys), Some(0x1000));
    assert_eq!(slab.remove(id_a), None);
    assert_eq!(slab.len(), 1);
    slab.release_empty_chunks();
    assert_eq!(slab.chunk_count(), 1);
    assert_eq!(slab.get(id_b).map(|r| r.keys), Some(0x2000));
    assert_eq!(slab.remove(id_b).map(|r| r.keys), Some(0x2000));
    slab.release_empty_chunks();
    assert_eq!(slab.chunk_count(), 0);
    assert_eq!(slab.estimated_bytes(), 0);
}

#[test]
fn lifted_descriptor_mirrors_the_record_and_names_its_address() {
    let mut slab = ShapeSlab::new();
    let id = ShapeId(SHAPE_ID_BASE + 42);
    let mut record = ShapeRecord::new(0x3000, 4, 6, 9, ShapeObjectKind::Ordinary, 2);
    record.set(RECORD_FLAG_OLD_CARRIER, true);
    record.set(RECORD_FLAG_CACHE_CARRIER, true);
    record.set(RECORD_FLAG_FACTS_INDEXED, false);
    slab.insert(id, record);
    let ptr = slab.record_ptr(id).unwrap();
    let lifted = slab.lift(id).unwrap();
    assert_eq!(lifted.record, ptr as usize);
    assert_eq!(lifted.keys, 0x3000);
    assert_eq!(lifted.logical_key_count, 4);
    assert_eq!(lifted.live_inline_slot_count, 6);
    assert_eq!(lifted.semantic_generation, 9);
    assert_eq!(lifted.hole_count, 2);
    assert!(lifted.old_carrier);
    assert!(lifted.cache_carrier);
    assert!(!slab.get(id).unwrap().has(RECORD_FLAG_FACTS_INDEXED));
    assert_eq!(lifted.keys_slot(), Some(ptr as *mut u64));
    // Writing through the slot is what an evacuating visitor does.
    unsafe { *lifted.keys_slot().unwrap() = 0x4000 };
    assert_eq!(slab.get(id).unwrap().keys, 0x4000);
}

/// The geometry that makes the object kind FREE, and the O(1) property of
/// the probe path, asserted together on purpose: the kind fits only
/// because it lives in bytes that were already padding, so a future field
/// that grows the record silently takes that away. Fail here rather than
/// discovering it as RSS. ConstFn's owned extension is the first explicit
/// growth since these earlier packed facts.
///
/// 32 -> 40 bytes is deliberate: [[Prototype]] is a shape fact
/// (`proto_id`), and a 64-bit prototype identity does not fit the padding.
/// 40 -> 48 is deliberate too: the per-slot field representation (charter
/// step 5, `rep`) is a shape fact with no free bits left to live in.
/// 48 -> 56 is deliberate: POSBOUND (`position_bound`, offset 40) is the
/// one-compare position fact the megamorphic read confirm needs; `rep`
/// moves to offset 48 behind it.
/// 56 -> 64 is the record-owned ConstFn extension pointer; no side table
/// or pointer to a heap closure participates in shape identity.
/// The [[Prototype]] itself is NOT in the record: it is one word per prototype
/// identity (`shapes_prototype`). 64 -> 72 borrows that stable cell address
/// to remove identity decoding and directory indexing from a prototype hop.
/// 80 -> 120 is object model step 5 (OBJECT_MODEL §3.7): the record owns the
/// unknown-receiver probe's key index word (`probe`, offset 80) and the
/// colour read/store masks of case 2c (`colour_mask` 88, `colour_store_mask`
/// 104), facts of the immutable key list computed at mint, not side tables.
#[test]
fn the_record_geometry_is_bounded_and_facts_key_is_o1() {
    assert_eq!(
        std::mem::size_of::<ShapeRecord>(),
        crate::codegen_abi::SHAPE_RECORD_SIZE,
        "record grew"
    );
    assert_eq!(std::mem::align_of::<ShapeRecord>(), 8, "record realigned");
    assert_eq!(
        std::mem::offset_of!(ShapeRecord, keys_node_and_element_kind),
        72
    );
    assert_eq!(std::mem::offset_of!(ShapeRecord, family_and_enum), 76);
    assert_eq!(std::mem::offset_of!(ShapeRecord, probe), 80);
    assert_eq!(std::mem::offset_of!(ShapeRecord, colour_mask), 88);
    assert_eq!(std::mem::offset_of!(ShapeRecord, colour_store_mask), 104);

    // `facts_key` folds the keys ADDRESS; it must never dereference it.
    // A wild, unmapped address must be folded, not read. If the probe
    // path is ever changed to walk key strings (an O(N) content fold),
    // this reads garbage and the test dies -- which is the assertion.
    let wild: u64 = 0xDEAD_BEEF_DEAD_BEEF;
    let a = facts_key(wild, 3, 4, 7, ShapeObjectKind::Ordinary, 0);
    let b = facts_key(wild, 3, 4, 7, ShapeObjectKind::Ordinary, 0);
    assert_eq!(a, b, "facts_key must be a pure fold of its arguments");
}

/// Every kind must reach the fold distinctly. The predecessor of this
/// test folded `object_kind == Class` as a BOOL, which gave Ordinary and
/// Dictionary the same contribution; `facts_match` re-checked the full
/// enum so it was never a wrong answer, but the two kinds differ in every
/// consumer and must not share a hash slot by construction.
#[test]
fn every_object_kind_reaches_the_facts_fold() {
    let w: u64 = 0x1234_5678;
    let o = facts_key(w, 3, 4, 7, ShapeObjectKind::Ordinary, 0);
    let c = facts_key(w, 3, 4, 7, ShapeObjectKind::Class, 0);
    let d = facts_key(w, 3, 4, 7, ShapeObjectKind::OrdinaryUnmarked, 0);
    assert_ne!(o, c, "Ordinary and Class collide");
    assert_ne!(
        o, d,
        "Ordinary and OrdinaryUnmarked collide -- the bool fold is back"
    );
    assert_ne!(c, d, "Class and OrdinaryUnmarked collide");
}

/// A record must report the kind it was built with. Storing the kind in a
/// single flag bit could represent only two, so a Dictionary record read
/// back as Ordinary -- and because `facts_match` compares the full enum,
/// that is a WRONG IDENTITY MATCH, not a hash collision.
#[test]
fn a_record_round_trips_all_three_kinds_beside_its_flags() {
    for kind in [
        ShapeObjectKind::Ordinary,
        ShapeObjectKind::Class,
        ShapeObjectKind::OrdinaryUnmarked,
    ] {
        let mut r = ShapeRecord::new(0x4000, 2, 2, 11, kind, 1);
        assert_eq!(r.object_kind(), kind, "kind did not round-trip");
        assert!(r.has(RECORD_FLAG_PRESENT));
        assert!(r.has(RECORD_FLAG_FACTS_INDEXED));
        // flags and kind share one word: moving a flag must not move the
        // kind, and vice versa.
        r.set(RECORD_FLAG_OLD_CARRIER, true);
        assert_eq!(r.object_kind(), kind, "setting a flag moved the kind");
        r.set(RECORD_FLAG_OLD_CARRIER, false);
        r.set(RECORD_FLAG_CACHE_CARRIER, true);
        assert_eq!(r.object_kind(), kind, "clearing a flag moved the kind");
        assert!(
            !r.has(RECORD_FLAG_OLD_CARRIER),
            "clear leaked into another flag"
        );
    }
}

#[test]
fn special_body_identity_uses_record_owned_extension() {
    let old = ShapeRecord::new(0x40, 1, 1, 0, ShapeObjectKind::Ordinary, 0);
    assert_eq!(old.special_constfn_mask(), 0);
    // A ConstFn slot names a live info record; the fold reads its identity.
    let bodies = crate::builtins::fn_metadata_owner::test_registered_infos(2);
    let a = [ConstFnSlotInfo {
        slot: 0,
        info: bodies[0],
    }];
    let b = [ConstFnSlotInfo {
        slot: 0,
        info: bodies[1],
    }];
    let rep = crate::object::field_rep::with_slot_rep(0, 0, crate::object::field_rep::REP_SPECIAL);
    let special = old.with_special_facts(rep, &a, &[]);
    assert_eq!(special.special_constfn_mask(), 1);
    assert_eq!(special.constfn_infos(), &a);
    assert_eq!(special.position_bound_raw(), old.position_bound_raw());
    // The ConstFn facts live in the record-owned extension: the record keeps
    // its geometry (see `the_record_geometry_is_bounded_and_facts_key_is_o1`).
    assert_eq!(
        std::mem::size_of::<ShapeRecord>(),
        crate::codegen_abi::SHAPE_RECORD_SIZE
    );
    assert!(special.facts_match_proto_with_special(
        0x40,
        LayoutFacts {
            logical_key_count: 1,
            live_inline_slot_count: 1,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0
        },
        LaneFacts {
            summary: 0,
            rep,
            infos: &a,
            brands: &[]
        }
    ));
    assert!(!special.facts_match_proto_with_special(
        0x40,
        LayoutFacts {
            logical_key_count: 1,
            live_inline_slot_count: 1,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0
        },
        LaneFacts {
            summary: 0,
            rep,
            infos: &b,
            brands: &[]
        }
    ));
    let hash_a = facts_key_proto_with_special(
        0x40,
        LayoutFacts {
            logical_key_count: 1,
            live_inline_slot_count: 1,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0,
        },
        LaneFacts {
            summary: 0,
            rep,
            infos: &a,
            brands: &[],
        },
    );
    let hash_b = facts_key_proto_with_special(
        0x40,
        LayoutFacts {
            logical_key_count: 1,
            live_inline_slot_count: 1,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0,
        },
        LaneFacts {
            summary: 0,
            rep,
            infos: &b,
            brands: &[],
        },
    );
    assert_ne!(hash_a, hash_b);
    // #11791: brands are identity too, and a brandless list keeps the old key.
    let branded = ShapeRecord::new(0x40, 1, 1, 0, ShapeObjectKind::Ordinary, 0).with_special_facts(
        0,
        &[],
        &[7, 1 << 63 | 3],
    );
    assert_eq!(branded.brands(), &[7, 1 << 63 | 3]);
    assert!(branded.facts_match_proto_with_special(
        0x40,
        LayoutFacts {
            logical_key_count: 1,
            live_inline_slot_count: 1,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0
        },
        LaneFacts {
            summary: 0,
            rep: 0,
            infos: &[],
            brands: &[7, 1 << 63 | 3]
        }
    ));
    assert!(!branded.facts_match_proto_with_special(
        0x40,
        LayoutFacts {
            logical_key_count: 1,
            live_inline_slot_count: 1,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0
        },
        LaneFacts {
            summary: 0,
            rep: 0,
            infos: &[],
            brands: &[7]
        }
    ));
    let key = |brands: &[u64]| {
        facts_key_proto_with_special(
            0x40,
            LayoutFacts {
                logical_key_count: 1,
                live_inline_slot_count: 1,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: 0,
            },
            LaneFacts {
                summary: 0,
                rep: 0,
                infos: &[],
                brands,
            },
        )
    };
    assert_ne!(key(&[7]), key(&[8]));
    assert_eq!(
        key(&[]),
        facts_key_proto(
            0x40,
            LayoutFacts {
                logical_key_count: 1,
                live_inline_slot_count: 1,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: 0
            },
            0,
            0
        )
    );
    assert!(!brands_are_sorted(&[3, 3]));
    // SAFETY: this synthetic record is the unique owner of its box.
    unsafe { branded.release_extras() };
    // SAFETY: this synthetic record is the unique owner of its box.
    unsafe { special.release_extras() };
}

/// Charter step 5, P1 is inert: an all-`Any` record's facts key is
/// EXACTLY the fold it had before the `rep` word existed (recomputed here
/// without it), so no existing shape changes bucket.
#[test]
fn an_all_any_rep_keeps_the_pre_rep_facts_key() {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let fold = |acc: u64, word: u64| (acc ^ word).wrapping_mul(FNV_PRIME);
    for kind in [ShapeObjectKind::Ordinary, ShapeObjectKind::Class] {
        let mut h = fold(FNV_OFFSET_BASIS, 0x1111_2222_3333_4444);
        for word in [7, 3, 9, 2, kind.code(), 0x77] {
            h = fold(h, word);
        }
        let pre_rep = h ^ (h >> 32);
        let key = facts_key_proto(
            0x1111_2222_3333_4444,
            LayoutFacts {
                logical_key_count: 7,
                live_inline_slot_count: 3,
                semantic_generation: 9,
                object_kind: kind,
                hole_count: 2,
                proto_id: 0x77,
            },
            0,
            0,
        );
        assert_eq!(key, pre_rep, "an all-Any shape must keep its key");
    }
}

/// `rep` is compared on every bucket hit, not only hashed: a 64-bit fold
/// collision must never hand an F64 shape to an all-`Any` request.
#[test]
fn facts_match_compares_the_rep_identity() {
    use crate::object::field_rep::{REP_F64, REP_F64_DEPRECATED, with_slot_rep};
    let f64_at_0 = with_slot_rep(0, 0, REP_F64);
    let record = ShapeRecord::new(0x40, 1, 1, 0, ShapeObjectKind::Ordinary, 0).with_rep(f64_at_0);
    let facts = |rep| {
        record.facts_match_proto(
            0x40,
            LayoutFacts {
                logical_key_count: 1,
                live_inline_slot_count: 1,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: 0,
            },
            0,
            rep,
        )
    };
    assert!(facts(f64_at_0));
    assert!(!facts(0), "same facts, all-Any rep: not this shape");
    assert!(
        facts(with_slot_rep(0, 0, REP_F64_DEPRECATED)),
        "deprecated is not identity"
    );
}

/// Varying any ONE fact must change the key: a fold that dropped a field
/// would send two different shapes to one bucket for every value of it.
#[test]
fn facts_key_folds_every_field() {
    let base = facts_key(0x1111_2222_3333_4444, 7, 3, 9, ShapeObjectKind::Ordinary, 0);
    let variants = [
        (
            "keys",
            facts_key(0x5555_6666_7777_8888, 7, 3, 9, ShapeObjectKind::Ordinary, 0),
        ),
        (
            "logical",
            facts_key(0x1111_2222_3333_4444, 8, 3, 9, ShapeObjectKind::Ordinary, 0),
        ),
        (
            "live",
            facts_key(0x1111_2222_3333_4444, 7, 4, 9, ShapeObjectKind::Ordinary, 0),
        ),
        (
            "generation",
            facts_key(
                0x1111_2222_3333_4444,
                7,
                3,
                10,
                ShapeObjectKind::Ordinary,
                0,
            ),
        ),
        (
            "kind",
            facts_key(0x1111_2222_3333_4444, 7, 3, 9, ShapeObjectKind::Class, 0),
        ),
        (
            "holes",
            facts_key(0x1111_2222_3333_4444, 7, 3, 9, ShapeObjectKind::Ordinary, 1),
        ),
    ];
    for (field, key) in variants {
        assert_ne!(
            key, base,
            "changing `{field}` alone must change the facts key"
        );
    }
    let rep = facts_key_proto(
        0x1111_2222_3333_4444,
        LayoutFacts {
            logical_key_count: 7,
            live_inline_slot_count: 3,
            semantic_generation: 9,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: 0,
        },
        0,
        crate::object::field_rep::REP_F64,
    );
    assert_ne!(rep, base, "changing `rep` alone must change the facts key");
    let record = ShapeRecord::new(0x1111_2222_3333_4444, 7, 3, 9, ShapeObjectKind::Ordinary, 0);
    assert_eq!(record.facts_key_with_keys(0x1111_2222_3333_4444), base);
    assert_eq!(
        record.facts_key_with_keys(0x5555_6666_7777_8888),
        variants[0].1
    );
}

#[test]
fn id_list_keeps_order_across_the_inline_to_spill_boundary() {
    let mut list = IdList::default();
    assert!(list.is_empty());
    list.push_back(LayoutWord(2));
    list.push_back(LayoutWord(3));
    list.push_front(LayoutWord(1));
    list.push_back(LayoutWord(2)); // duplicate ignored
    assert_eq!(
        list.as_slice(),
        &[LayoutWord(1), LayoutWord(2), LayoutWord(3)]
    );
    assert!(!list.is_spilled());
    list.push_back(LayoutWord(4));
    assert!(list.is_spilled());
    assert_eq!(
        list.as_slice(),
        &[LayoutWord(1), LayoutWord(2), LayoutWord(3), LayoutWord(4)]
    );
    list.push_front(LayoutWord(0));
    assert_eq!(
        list.as_slice(),
        &[
            LayoutWord(0),
            LayoutWord(1),
            LayoutWord(2),
            LayoutWord(3),
            LayoutWord(4)
        ]
    );
    // The ORDERED removal keeps this list's order, which is what
    // `by_facts` depends on.
    assert!(list.remove_ordered(LayoutWord(2)));
    assert!(!list.remove_ordered(LayoutWord(2)));
    assert_eq!(
        list.as_slice(),
        &[LayoutWord(0), LayoutWord(1), LayoutWord(3), LayoutWord(4)]
    );
    assert!(list.replace(LayoutWord(3), LayoutWord(30)));
    assert!(!list.replace(LayoutWord(3), LayoutWord(300)));
    assert_eq!(
        list.as_slice(),
        &[LayoutWord(0), LayoutWord(1), LayoutWord(30), LayoutWord(4)]
    );
    assert!(list.heap_bytes() >= 4 * 4);

    let mut inline = IdList::default();
    inline.push_back(LayoutWord(7));
    inline.push_back(LayoutWord(8));
    inline.push_back(LayoutWord(9));
    assert!(inline.remove_ordered(LayoutWord(8)));
    assert_eq!(inline.as_slice(), &[LayoutWord(7), LayoutWord(9)]);
    assert!(inline.replace(LayoutWord(9), LayoutWord(10)));
    assert_eq!(inline.as_slice(), &[LayoutWord(7), LayoutWord(10)]);
    assert!(inline.remove_ordered(LayoutWord(7)));
    assert!(inline.remove_ordered(LayoutWord(10)));
    assert!(inline.is_empty());
    assert_eq!(inline.heap_bytes(), 0);
}

/// THE GUARD for this change, and it is an asymmetric one: the unordered
/// removal must move O(1) elements per call, and the ordered one is
/// allowed to move O(n) because that is what preserving the order costs.
///
/// Front removal is the measured shape of the defect — removals sit at
/// position ~0.31 of a list up to 514,030 long — so the test removes from
/// the front, which is the worst case for `Vec::remove` and the best case
/// for nothing.
///
/// **Sabotage: point `remove_unordered` at `remove_ordered`.** The bound
/// below is `4 * N`; the O(n) path moves `N * (N - 1) / 2` = 1,999,000
/// elements for N = 2,000, i.e. 250x the bound, and this fails. A bound
/// expressed as a MULTIPLE of N rather than an absolute is what makes the
/// assertion about the complexity class instead of about one N.
#[test]
fn unordered_removal_moves_o1_elements_and_scans_o1_entries() {
    const N: u32 = 2_000;

    let baseline = ID_LIST_OP_STATS.with(std::cell::Cell::get);
    let mut list = IdList::default();
    for id in 1..=N {
        // The interning sites' entry point: no membership probe.
        list.append_unchecked(LayoutWord(id));
    }
    assert_eq!(list.len(), N as usize);
    assert!(list.is_spilled());

    // Remove every id from the FRONT of the list, in insertion order.
    for id in 1..=N {
        assert!(
            list.remove_unordered(LayoutWord(id)),
            "id {id} was not present"
        );
    }
    assert!(list.is_empty());

    let after = ID_LIST_OP_STATS.with(std::cell::Cell::get);
    let moved = after.elems_moved - baseline.elems_moved;
    let scanned = after.positions_scanned - baseline.positions_scanned;
    let removals = after.removals - baseline.removals;
    assert_eq!(removals, u64::from(N));

    // O(1) per removal, with room for the swap itself.
    assert!(
        moved <= 4 * u64::from(N),
        "unordered removal moved {moved} elements for {N} removals — that \
         is the O(n) tail shift this structure exists to remove \
         (the ordered path would move {})",
        u64::from(N) * (u64::from(N) - 1) / 2
    );
    // The index answers `position`, so no linear scan may be charged for
    // a list this long. Sabotage: raise SPILL_INDEX_MIN above N and this
    // fails with ~N*N/2 scanned entries.
    assert!(
        scanned <= 4 * u64::from(N),
        "unordered removal scanned {scanned} entries for {N} removals — \
         the spill index is not answering `position`"
    );
}

/// The index must agree with the vector after every operation, including
/// the swap that moves a third element nobody named. Checked exhaustively
/// against a plain `Vec` oracle, because an index that drifts is a wrong
/// ANSWER (a descriptor that cannot be found, or one found under the wrong
/// id), not a slow one.
///
/// Sabotage: drop the `self.pos.insert(self.ids[pos], pos as u32)` fixup
/// in `remove_unordered` — the element the swap relocated keeps a stale
/// index and the `contains` check below fails.
#[test]
fn the_spill_index_agrees_with_the_vector_after_every_operation() {
    let mut list = IdList::default();
    let mut oracle: Vec<u32> = Vec::new();
    for id in 1..=200u32 {
        list.append_unchecked(LayoutWord(id));
        oracle.push(id);
    }
    // Remove a scattered third of them, front, middle and back.
    for &id in &[1u32, 2, 3, 100, 101, 199, 200, 50, 150, 7] {
        assert!(list.remove_unordered(LayoutWord(id)));
        oracle.retain(|&x| x != id);
    }
    // Same SET, whatever the order.
    let mut got = list.as_slice().to_vec();
    got.sort_unstable();
    let mut want = oracle.clone();
    want.sort_unstable();
    assert_eq!(got.iter().map(|w| w.0).collect::<Vec<_>>(), want);
    // And every survivor is still findable through the index.
    for &id in &want {
        assert!(
            list.contains(LayoutWord(id)),
            "id {id} lost its index entry"
        );
    }
    for &id in &[1u32, 2, 3, 100, 101, 199, 200, 50, 150, 7] {
        assert!(
            !list.contains(LayoutWord(id)),
            "removed id {id} is still findable"
        );
    }
    // `replace` must keep the index coherent too.
    let survivor = want[0];
    assert!(list.replace(LayoutWord(survivor), LayoutWord(9_999)));
    assert!(!list.contains(LayoutWord(survivor)));
    assert!(list.contains(LayoutWord(9_999)));
}

/// A list that never reaches `SPILL_INDEX_MIN` must not allocate an index
/// — the map is the structure's memory cost and it is only worth paying
/// where the scan hurts. `by_facts` lists, measured at length 1 on cc,
/// live entirely in this regime.
#[test]
fn a_short_spilled_list_builds_no_index() {
    let mut list = IdList::default();
    for id in 1..=8u32 {
        list.append_unchecked(LayoutWord(id));
    }
    assert!(list.is_spilled());
    assert!(
        !list.spilled().expect("spilled").indexed(),
        "a list of 8 built an index; SPILL_INDEX_MIN is {SPILL_INDEX_MIN}"
    );
    // Still correct without one.
    assert!(list.remove_unordered(LayoutWord(4)));
    assert!(!list.contains(LayoutWord(4)));
    assert!(list.contains(LayoutWord(8)));
}

/// A dictionary-band id lives in its own directory: inserting one must not
/// grow the ordinary directory to the band's offset (~24,577 page slots),
/// which moved the GC arena's pages and cost tsc +2.3% instructions.
#[test]
fn a_dictionary_band_id_does_not_grow_the_ordinary_directory() {
    let mut slab = ShapeSlab::new();
    let ordinary = ShapeId(super::super::SHAPE_ID_BASE + 3);
    let dict = ShapeId(super::super::SITE_SHAPE_ID_END + 5);
    slab.insert(ordinary, ShapeRecord::EMPTY);
    slab.insert(dict, ShapeRecord::EMPTY);
    assert_eq!(
        slab.pages.len(),
        1,
        "one ordinary page slot, not the band offset"
    );
    assert_eq!(slab.dict_pages.len(), 1);
    assert!(slab.record_ptr(ordinary).is_some() && slab.record_ptr(dict).is_some());
    assert_eq!(slab.ids(), vec![ordinary, dict]);
    assert!(slab.remove(dict).is_some() && slab.record_ptr(dict).is_none());
}

#[test]
fn weak_collection_summary_agrees_with_shape_brands() {
    for brand in [
        17,
        crate::weakref::CLASS_ID_WEAKMAP as u64,
        crate::weakref::CLASS_ID_WEAKSET as u64,
    ] {
        for kind in [ShapeObjectKind::Ordinary, ShapeObjectKind::Class] {
            let mut record =
                ShapeRecord::new(0, 0, 0, 0, kind, 0).with_special_facts(0, &[], &[brand]);
            let expected = if brand == 17 {
                None
            } else {
                Some(brand as u32)
            };
            assert_eq!(record.weak_collection_brand(), expected);
            record.note_rollback_parent(LayoutWord(SHAPE_ID_BASE));
            record.set_tracked_births(8);
            record.note_descendant_width(64);
            assert_eq!(record.descendant_width(), 64);
            assert_eq!(record.tracked_births(), 8);
            // Every attribute-summary bit set must leave the brand intact.
            record = record.with_summary(crate::object::key_attrs::SUMMARY_KEY_BITS);
            assert_eq!(record.weak_collection_brand(), expected);
            unsafe {
                record.release_extras();
            }
        }
    }
    assert_eq!(ShapeRecord::EMPTY.weak_collection_brand(), None);
}

#[test]
fn weak_collection_header_brand_preserves_map_precedence() {
    let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0).with_special_facts(
        0,
        &[],
        &[
            u64::from(crate::weakref::CLASS_ID_WEAKMAP),
            u64::from(crate::weakref::CLASS_ID_WEAKSET),
        ],
    );
    assert_eq!(
        record.weak_collection_brand(),
        Some(crate::weakref::CLASS_ID_WEAKMAP)
    );
    record.note_descendant_width(u32::MAX);
    assert_eq!(record.descendant_width(), 64);
    assert_eq!(
        record.weak_collection_brand(),
        Some(crate::weakref::CLASS_ID_WEAKMAP)
    );
    unsafe {
        record.release_extras();
    }
}

#[test]
fn symbol_absence_follows_the_layout_and_the_overflow() {
    let _gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let object = crate::object::object_alloc_plain(0);
        let key = crate::string::js_string_from_bytes(b"present".as_ptr(), 7);
        crate::object::js_object_set_field_by_name(object, key, 1.0);
        let proof = || {
            super::super::shape_record_for_word(super::super::object_shape_stamp(object))
                .unwrap()
                .proves_no_symbols()
        };
        assert!(proof(), "the string-only prefix proves absence");
        let symbol =
            (crate::symbol::js_symbol_new_empty().to_bits() & crate::value::POINTER_MASK) as usize;
        assert!(crate::object::shaped_symbols::define(
            object as usize,
            symbol,
            2.0f64.to_bits(),
            0
        ));
        assert!(!proof(), "adding a symbol must replace the absence proof");
        assert!(crate::object::shaped_symbols::delete(
            object as usize,
            symbol
        ));
        // Object model step 4: the delete goes through the object's overflow;
        // the layout keeps naming the symbol, so it proves no absence, and the
        // symbol reads absent.
        assert!(crate::object::overflow::has_overflow(object));
        assert!(!proof(), "the layout still names the deleted symbol");
        assert_eq!(
            crate::object::shaped_symbols::get(object as usize, symbol),
            None
        );
    }
}

#[test]
fn created_birth_relationship_preserves_identity_and_rollback_edge() {
    let mut record = ShapeRecord::new(0, 0, 0, 7, ShapeObjectKind::Ordinary, 0);
    let parent = 0x8000_1245;
    record.note_rollback_parent(LayoutWord(parent));
    let facts = record.facts_key_with_keys(0);
    assert_eq!(record.created_birth_shape(), LayoutWord(0));
    record.note_created_birth_shape(LayoutWord(0x8000_3456));
    assert_eq!(record.created_birth_shape(), LayoutWord(0x8000_3456));
    assert_eq!(record.rollback_parent(), LayoutWord(parent));
    assert_eq!(
        record.facts_key_with_keys(0),
        facts,
        "a weak relationship is not identity"
    );
    assert!(record.constfn_infos().is_empty());
    assert!(record.brands().is_empty());
    record.note_created_birth_shape(LayoutWord(0x8000_789a));
    record.note_rollback_parent(LayoutWord(parent + 1));
    assert_eq!(record.created_birth_shape(), LayoutWord(0x8000_789a));
    assert_eq!(record.rollback_parent(), LayoutWord(parent + 1));
    unsafe { record.release_extras() };
}

#[test]
fn mutable_key_lists_cannot_publish_symbol_absence() {
    let _gc = crate::gc::GcSuppressScope::new();
    {
        let keys = crate::array::js_array_alloc(1);
        let text = crate::string::js_string_from_bytes(b"key".as_ptr(), 3);
        let keys = crate::array::js_array_push(keys, crate::JSValue::string_ptr(text));
        let mut record = ShapeRecord::new(keys as u64, 1, 1, 0, ShapeObjectKind::Ordinary, 0);
        record.refresh_symbol_presence();
        assert!(
            !record.proves_no_symbols(),
            "owned keys may be edited under the same id"
        );
        let mut empty = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0);
        empty.refresh_symbol_presence();
        assert!(empty.proves_no_symbols());
        empty.proto_id = super::super::PROTO_ID_PER_OBJECT;
        empty.refresh_symbol_presence();
        assert!(
            !empty.proves_no_symbols(),
            "exotic per-object surfaces are not described by this list"
        );
    }
}

/// Plain births combine presence and kind in one masked compare; neither
/// absent Ordinary-zero nor a different kind of the same width may pass.
#[test]
fn plain_birth_validation_checks_presence_kind_and_width() {
    let empty = ShapeRecord::EMPTY;
    assert!(
        !empty.admits_plain_birth(0),
        "an absent zero-slot record is not a birth"
    );
    for kind in [
        ShapeObjectKind::Ordinary,
        ShapeObjectKind::Class,
        ShapeObjectKind::Function,
        ShapeObjectKind::FunctionDictionary,
        ShapeObjectKind::OrdinaryUnmarked,
        ShapeObjectKind::OrdinaryNumericProof,
        ShapeObjectKind::NativeNamespace,
        ShapeObjectKind::FunctionBoundCall,
        ShapeObjectKind::FunctionBoundApply,
        ShapeObjectKind::FunctionBound,
        ShapeObjectKind::OrdinaryNativeAlias,
        ShapeObjectKind::OrdinaryUnmarkedNativeAlias,
    ] {
        let mut record = ShapeRecord::new(0, 0, 2, 0, kind, 0);
        assert_eq!(
            record.admits_plain_birth(2),
            kind == ShapeObjectKind::Ordinary
        );
        assert!(
            !record.admits_plain_birth(1),
            "a different live width must miss"
        );
        // Carrier and summary changes must not invalidate immutable birth facts.
        record.set(RECORD_FLAG_EXTERNAL_CARRIER, true);
        record.set(RECORD_FLAG_CARRIED_SEEN, true);
        assert_eq!(
            record.admits_plain_birth(2),
            kind == ShapeObjectKind::Ordinary
        );
    }
}

#[test]
fn plain_birth_validation_rejects_ids_outside_the_ordinary_directory() {
    for id in [
        0,
        SHAPE_ID_BASE - 1,
        SITE_SHAPE_ID_END,
        EXOTIC_SHAPE_ID_BASE,
        super::super::SHAPE_ID_END,
        u32::MAX,
    ] {
        assert!(
            super::super::plain_birth_rep_for_word(LayoutWord(id), 0).is_none(),
            "id {id:#x}"
        );
    }
}

#[test]
fn cold_integrity_preserves_packed_facts_and_existing_weak_relationships() {
    let mut record = ShapeRecord::new(0, 0, 0, 7, ShapeObjectKind::Ordinary, 0);
    let parent = 0x8000_1245;
    record.note_rollback_parent(LayoutWord(parent));
    assert!(!record.has_boxed_extras());
    assert_eq!(record.integrity_flags(), 0);
    let ordinary = record.facts_key_with_keys(0);
    record.set_integrity_flags(crate::gc::OBJ_FLAG_NO_EXTEND);
    assert_eq!(record.rollback_parent(), LayoutWord(parent));
    record.note_created_birth_shape(LayoutWord(0x8000_3456));
    record.note_descendant_width(33);
    record.note_integrity_target(1, LayoutWord(0x8000_4567));
    let flags = crate::gc::OBJ_FLAG_NO_EXTEND | crate::gc::OBJ_FLAG_SEALED;
    record.set_integrity_flags(flags);
    assert_eq!(record.integrity_flags(), flags);
    assert_eq!(record.object_kind(), ShapeObjectKind::Ordinary);
    assert_eq!(record.descendant_width(), 33);
    assert_eq!(record.created_birth_shape(), LayoutWord(0x8000_3456));
    assert_eq!(record.integrity_target(1), LayoutWord(0x8000_4567));
    assert_eq!(record.rollback_parent(), LayoutWord(parent));
    assert_ne!(record.facts_key_with_keys(0), ordinary);
    record.set_integrity_flags(0);
    assert_eq!(record.integrity_flags(), 0);
    assert_eq!(record.facts_key_with_keys(0), ordinary);
    assert_eq!(record.created_birth_shape(), LayoutWord(0x8000_3456));
    unsafe { record.release_extras() };
}

#[test]
fn empty_body_mask_proves_absence_and_nonempty_masks_keep_exact_identity() {
    use crate::object::field_rep::{REP_SPECIAL, with_slot_rep};
    for brands in [&[][..], &[7][..]] {
        let record = ShapeRecord::new(0x40, 32, 32, 0, ShapeObjectKind::Ordinary, 0)
            .with_special_facts(0, &[], brands);
        assert_eq!(record.special_constfn_mask(), 0);
        assert!(record.constfn_infos().is_empty());
        assert!(record.facts_match_proto_with_special(
            0x40,
            LayoutFacts {
                logical_key_count: 32,
                live_inline_slot_count: 32,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: 0
            },
            LaneFacts {
                summary: 0,
                rep: 0,
                infos: &[],
                brands
            },
        ));
        unsafe { record.release_extras() };
    }
    let bodies = crate::builtins::fn_metadata_owner::test_registered_infos(2);
    for slot in 0..32 {
        let infos = [ConstFnSlotInfo {
            slot,
            info: bodies[0],
        }];
        let other = [ConstFnSlotInfo {
            slot,
            info: bodies[1],
        }];
        let rep = with_slot_rep(0, slot, REP_SPECIAL);
        let record = ShapeRecord::new(0x40, 32, 32, 0, ShapeObjectKind::Ordinary, 0)
            .with_special_facts(rep, &infos, &[]);
        assert_ne!(record.special_constfn_mask(), 0);
        assert!(!record.constfn_infos().is_empty());
        let matches = |bodies: &[ConstFnSlotInfo]| {
            record.facts_match_proto_with_special(
                0x40,
                LayoutFacts {
                    logical_key_count: 32,
                    live_inline_slot_count: 32,
                    semantic_generation: 0,
                    object_kind: ShapeObjectKind::Ordinary,
                    hole_count: 0,
                    proto_id: 0,
                },
                LaneFacts {
                    summary: 0,
                    rep,
                    infos: bodies,
                    brands: &[],
                },
            )
        };
        assert!(matches(&infos));
        assert!(
            !matches(&[]),
            "stored nonempty mask refuses an empty request"
        );
        assert!(
            !matches(&other),
            "nonempty masks still compare exact body identity"
        );
        unsafe { record.release_extras() };
    }
}

/// THR4: a ConstFn body past the `rep` word's 32 lanes is shape identity (the
/// body list is the lane), even though both masks are zero; the lane
/// deprecates in its own tail word.
#[test]
fn constfn_lane_past_word_zero_is_identity_and_deprecates() {
    let bodies = crate::builtins::fn_metadata_owner::test_registered_infos(2);
    let at = |slot: u32, i: usize| ConstFnSlotInfo {
        slot,
        info: bodies[i],
    };
    let (a, b) = ([at(40, 0)], [at(40, 1)]);
    assert_eq!(constfn_mask(&a, 64), Some(0));
    assert_eq!(constfn_mask(&a, 40), None, "slot at the live bound");
    assert_eq!(constfn_mask(&[at(300, 0)], 301), Some(0));
    assert_eq!(constfn_mask(&[at(40, 0), at(3, 0)], 64), None, "unsorted");
    assert_eq!(constfn_mask(&[at(3, 0), at(40, 0)], 64), Some(1 << 3));
    let record = ShapeRecord::new(0x40, 64, 64, 0, ShapeObjectKind::Ordinary, 0)
        .with_special_facts(0, &a, &[]);
    assert_eq!(record.special_constfn_mask(), 0);
    assert!(record.has_tail_constfn() && record.has_constfn_lane());
    assert!(record.lane_is_constfn(40) && !record.lane_is_constfn(41));
    assert_eq!(record.lane(40), crate::object::field_rep::REP_SPECIAL);
    assert_eq!(record.lane(41), crate::object::field_rep::REP_ANY);
    let matches = |bodies: &[ConstFnSlotInfo]| {
        record.facts_match_proto_with_special(
            0x40,
            LayoutFacts {
                logical_key_count: 64,
                live_inline_slot_count: 64,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: 0,
            },
            LaneFacts {
                summary: 0,
                rep: 0,
                infos: bodies,
                brands: &[],
            },
        )
    };
    assert!(matches(&a));
    assert!(!matches(&b), "another body at slot 40 is another shape");
    assert!(!matches(&[]), "no body is another shape");
    let key_of = |bodies: &[ConstFnSlotInfo]| {
        facts_key_proto_with_special(
            0x40,
            LayoutFacts {
                logical_key_count: 64,
                live_inline_slot_count: 64,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: 0,
            },
            LaneFacts {
                summary: 0,
                rep: 0,
                infos: bodies,
                brands: &[],
            },
        )
    };
    assert_ne!(key_of(&a), key_of(&[]));
    assert_ne!(key_of(&a), key_of(&b));
    assert!(!record.deprecation_pending());
    assert!(record.deprecate_special_to_any(40));
    assert!(record.deprecation_pending());
    assert_eq!(record.tail_deprecation(0), 1 << 8);
    assert!(!record.deprecate_special_to_any(40), "learned once");
    unsafe { record.release_extras() };
    // Slot 300 needs tail word 8.
    let far = ShapeRecord::new(0x40, 301, 301, 0, ShapeObjectKind::Ordinary, 0).with_special_facts(
        0,
        &[at(300, 0)],
        &[],
    );
    assert!(far.deprecate_special_to_any(300));
    assert_eq!(far.tail_deprecation(8), 1 << (300 % 32));
    unsafe { far.release_extras() };
}

#[test]
fn family_index_write_keeps_the_enum_facts_byte() {
    let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0);
    record.set_enum_facts(0x5a);
    record.set_family_desc_index_plus_one(0x002b_cdef);
    assert_eq!(record.enum_facts(), 0x5a);
    assert_eq!(record.family_desc_index_plus_one(), 0x002b_cdef);
    record.set_enum_facts(0);
    assert_eq!(record.family_desc_index_plus_one(), 0x002b_cdef);
    record.set_enum_facts(0xff);
    record.set_family_desc_index_plus_one(1);
    assert_eq!(
        (record.enum_facts(), record.family_desc_index_plus_one()),
        (0xff, 1)
    );
}

#[test]
#[should_panic(expected = "family descriptor index out of range")]
fn family_index_write_asserts_its_range() {
    let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0);
    record.set_family_desc_index_plus_one(1 << 23);
}

/// The symbol-absence bit shares `family_and_enum` with the family index and
/// the ENUM facts byte; neither writer clears it, and it clears neither.
#[test]
fn symbol_absence_survives_family_and_enum_writes() {
    let mut record = ShapeRecord::new(0, 0, 0, 0, ShapeObjectKind::Ordinary, 0);
    record.refresh_symbol_presence();
    assert!(
        record.proves_no_symbols(),
        "the keyless ordinary list names no symbol"
    );
    record.set_enum_facts(0xff);
    record.set_family_desc_index_plus_one(FAMILY_DESC_INDEX_MASK);
    assert!(record.proves_no_symbols());
    assert_eq!(
        (record.enum_facts(), record.family_desc_index_plus_one()),
        (0xff, FAMILY_DESC_INDEX_MASK)
    );
    record.set_enum_facts(0);
    record.set_family_desc_index_plus_one(0);
    assert!(record.proves_no_symbols());
}

/// An embedder kind past the shared codes uses the kind's high bit; every
/// other field of the word stays independent of it.
#[cfg(feature = "native-host-objects")]
#[test]
fn native_host_kind_uses_the_high_kind_bit() {
    let kind = ShapeObjectKind::NativeHost;
    assert_eq!(kind.code(), 16);
    assert!(kind.code() as u32 <= RECORD_KIND_MAX_CODE);
    let mut r = ShapeRecord::new(0x1000, 1, 1, 0, kind, 0)
        .with_summary(crate::object::key_attrs::SUMMARY_KEY_BITS);
    assert_eq!(r.object_kind(), kind);
    assert!(r.kind_is(kind));
    assert!(!r.kind_is(ShapeObjectKind::Ordinary));
    assert!(!r.admits_plain_birth(1));
    for births in [0, 7, 8, 15, u32::MAX] {
        r.set_tracked_births(births);
        assert_eq!(r.tracked_births(), births.min(15));
        assert_eq!(r.object_kind(), kind, "birth count overlaps kind");
    }
    assert_eq!(r.summary(), crate::object::key_attrs::SUMMARY_KEY_BITS);
    let ordinary = ShapeRecord::new(0x1000, 1, 1, 0, ShapeObjectKind::Ordinary, 0);
    assert!(!r.same_kind_as(&ordinary));
    assert!(!r.facts_match(0x1000, 1, 1, 0, ShapeObjectKind::Ordinary, 0));
    assert_ne!(
        facts_key(0x1000, 1, 1, 0, kind, 0),
        facts_key(0x1000, 1, 1, 0, ShapeObjectKind::Ordinary, 0)
    );
    assert_eq!(snap_image_kind_of_code(16), kind);
    assert_eq!(
        snap_image_kind_of_code(15),
        ShapeObjectKind::OrdinaryIndexed
    );
}

/// R-SEED-IMAGE P3 identity: a list the driver calls plain
/// (`perry_abi::key_spelling_is_plain` on every key, no attributes) reads as
/// `ListFacts::PLAIN`, and the record facts derived from the image's answer
/// equal those derived from the read one. Index, internal and
/// `call`/`apply`/`bind` keys are not plain and do not read as plain.
#[test]
fn plain_seed_keys_read_as_the_plain_list_facts() {
    let _gc = crate::gc::GcSuppressScope::new();
    let cases: &[(&[&[u8]], bool)] = &[
        (&[b"a", b"bb"], true),
        (&[b"length", b"name", b"constructor"], true),
        (&[b"x", b"0"], false),
        (&[b"12"], false),
        (&[b"call"], false),
        (&[b"y", b"apply"], false),
        (&[b"bind", b"z"], false),
        (&[b"__perry_ctor_caps"], false),
        (&[b"__wasi_state"], false),
    ];
    for &(names, reads_plain) in cases {
        let keys = unsafe { crate::object::static_shapes::canonical_keys_for_names(names) };
        let n = names.len() as u32;
        let mut read = ShapeRecord::new(keys.arr() as u64, n, n, 0, ShapeObjectKind::Ordinary, 0);
        let facts = unsafe { ListFacts::of(&read) };
        let plain = names
            .iter()
            .all(|name| perry_abi::key_spelling_is_plain(name));
        assert_eq!(plain, reads_plain, "{names:?}: the plain rule");
        assert_eq!(
            facts == ListFacts::PLAIN,
            reads_plain,
            "{names:?}: {facts:?}"
        );
        if plain {
            let mut imaged = read;
            imaged.refresh_key_list_facts(&ListFacts::PLAIN);
            read.refresh_key_list_facts(&facts);
            assert_eq!(imaged, read, "{names:?}");
        }
    }
}

/// R-LEAF-NO-SCAN, the record's half: every live lane non-pointer, no ConstFn
/// lane, no boxed extras, and a keys edge the minor's table roots with the
/// old-carrier note a no-op (`holds_no_minor_edge`). Each condition alone
/// turns the answer to no.
#[test]
fn a_record_holds_no_minor_edge_only_when_every_condition_holds() {
    use crate::object::field_rep::{
        REP_ANY, REP_F64, REP_F64_DEPRECATED, REP_SPECIAL, with_slot_rep,
    };
    const NOTED: u8 = RECORD_FLAG_OLD_CARRIER | RECORD_FLAG_OLD_CARRIER_SEEN;
    let lanes =
        |n: u32, lane: u64| (0..n).fold(REP_ANY, |rep, slot| with_slot_rep(rep, slot, lane));
    let record = |n: u32, rep: u64, flags: u8| {
        let mut r = ShapeRecord::new(0x1000, n, n, 0, ShapeObjectKind::Ordinary, 0).with_rep(rep);
        r.set(flags, true);
        r
    };
    // (5): unflagged, nothing roots the keys edge.
    let bare = record(3, lanes(3, REP_F64), 0);
    assert!(!bare.holds_no_minor_edge(true) && !bare.holds_no_minor_edge(false));
    // A copy that stays young needs only the table root's gate.
    for flag in [
        RECORD_FLAG_EXTERNAL_CARRIER,
        RECORD_FLAG_CACHE_CARRIER,
        RECORD_FLAG_OLD_CARRIER,
    ] {
        let r = record(3, lanes(3, REP_F64), flag);
        assert!(
            r.holds_no_minor_edge(true),
            "flag {flag:#x} roots the keys of a young copy"
        );
        assert!(
            !r.holds_no_minor_edge(false),
            "flag {flag:#x} alone leaves the old-carrier note to make"
        );
    }
    // Any other receiver needs the note to be a no-op: both old-carrier flags.
    assert!(!record(3, lanes(3, REP_F64), RECORD_FLAG_OLD_CARRIER_SEEN).holds_no_minor_edge(false));
    let noted = record(3, lanes(3, REP_F64), NOTED);
    assert!(noted.holds_no_minor_edge(false) && noted.holds_no_minor_edge(true));
    // (2)-(3): lanes. Zero slots, deprecated F64 and NoPointer specials are leaves.
    assert!(record(0, 0, NOTED).holds_no_minor_edge(false));
    assert!(record(32, lanes(32, REP_F64), NOTED).holds_no_minor_edge(false));
    assert!(record(4, lanes(4, REP_F64_DEPRECATED), NOTED).holds_no_minor_edge(false));
    let mut special = ShapeRecord::new(0x1000, 2, 2, 0, ShapeObjectKind::Ordinary, 0)
        .with_special_facts(lanes(2, REP_SPECIAL), &[], &[]);
    special.set(NOTED, true);
    assert!(
        special.holds_no_minor_edge(false),
        "a NoPointer special lane holds no pointer"
    );
    // One Any lane anywhere, a slot past the 32 lanes, or a ConstFn lane: not a leaf.
    for any in 0..5 {
        let rep = with_slot_rep(lanes(5, REP_F64), any, REP_ANY);
        assert!(
            !record(5, rep, NOTED).holds_no_minor_edge(false),
            "Any lane {any}"
        );
    }
    assert!(!record(33, lanes(32, REP_F64), NOTED).holds_no_minor_edge(false));
    let mut constfn = ShapeRecord::new(0x1000, 2, 2, 0, ShapeObjectKind::Ordinary, 0)
        .with_special_facts(
            lanes(2, REP_SPECIAL),
            &[ConstFnSlotInfo { slot: 1, info: 1 }],
            &[],
        );
    constfn.set(NOTED, true);
    assert!(
        !constfn.holds_no_minor_edge(false),
        "a ConstFn lane holds a function"
    );
    unsafe { constfn.release_extras() };
    // (4): a tagged rollback parent is no holder; boxed extras (brands) may be.
    let mut tagged = record(3, lanes(3, REP_F64), NOTED);
    tagged.note_rollback_parent(LayoutWord(SHAPE_ID_BASE));
    assert!(!tagged.has_boxed_extras() && tagged.holds_no_minor_edge(false));
    let mut branded = ShapeRecord::new(0x1000, 3, 3, 0, ShapeObjectKind::Ordinary, 0)
        .with_special_facts(lanes(3, REP_F64), &[], &[17]);
    branded.set(NOTED, true);
    assert!(branded.has_boxed_extras() && !branded.holds_no_minor_edge(false));
    unsafe { branded.release_extras() };
}
