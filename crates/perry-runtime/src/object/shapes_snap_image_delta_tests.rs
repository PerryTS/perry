use super::*;

const DYN0: u32 = DYNAMIC_BASE_ROWS;
const ORD0: u32 = 0x8040_0000;

#[test]
fn snap_image_mint_order_places_a_lazy_row_by_its_draw() {
    // dynamic ids 3 and 0x61 with a lazy row (low row) whose id lies between them.
    let keys = [(ORD0 + 0x61, DYN0 + 1), (ORD0 + 3, DYN0), (ORD0 + 0x60, 12)];
    assert_eq!(snap_image_mint_order(&keys), vec![1, 2, 0]);
    // A lazy row above every dynamic id of its family goes last; another family does not move it.
    let keys = [
        (ORD0 + 3, DYN0),
        (0x8020_0009, DYN0 + 1),
        (ORD0 + 0x60, 12),
        (0x0000_0005, 7),
    ];
    assert_eq!(snap_image_mint_order(&keys), vec![0, 1, 2, 3]);
}

#[test]
fn snap_image_mint_check_exempts_lazy_rows_from_row_order() {
    let seq = [
        (ORD0 + 3, DYN0, true),
        (ORD0 + 0x60, 12, true),
        (ORD0 + 0x61, DYN0 + 1, true),
    ];
    assert_eq!(snap_image_mint_sequence_bad(&seq), None);
}

#[test]
fn snap_image_mint_check_names_a_lazy_row_out_of_draw_order() {
    let seq = [(ORD0 + 0xa4, 20, true), (ORD0 + 2, DYN0, true)];
    assert_eq!(
        snap_image_mint_sequence_bad(&seq),
        Some((1, crate::snap_image::format::MINT_BAD_ORDER))
    );
    // Dynamic rows still must grow.
    let seq = [(ORD0 + 2, DYN0 + 1, true), (ORD0 + 3, DYN0, true)];
    assert_eq!(
        snap_image_mint_sequence_bad(&seq),
        Some((1, crate::snap_image::format::MINT_BAD_ORDER))
    );
}

#[test]
fn snap_image_mint_check_names_a_lazy_row_with_a_foreign_word() {
    let seq = [(ORD0 + 2, DYN0, true), (ORD0 + 0x60, 12, false)];
    assert_eq!(
        snap_image_mint_sequence_bad(&seq),
        Some((1, crate::snap_image::format::MINT_BAD_LAZY_ROW))
    );
    // No descriptor at all names no word.
    assert!(!crate::object::layout_desc::snap_image_static_row_names_word(0x7fff_ffff));
}

fn st(recs: &[(u32, u8)]) -> SnapShapeState {
    SnapShapeState {
        records: recs.iter().map(|&(i, b)| (i, vec![b])).collect(),
        next: [0; 4],
        exotic: [0; 4],
        semantic: 0,
        unique: 0,
        serial: 0,
    }
}
const S: u32 = SHAPE_ID_BASE + 5;
const O: u32 = STATIC_SHAPE_ID_END + 7;
const D: u32 = SITE_SHAPE_ID_END + 3;
const X: u32 = EXOTIC_SHAPE_ID_BASE + 9;

#[test]
fn snap_image_delta_counts_records_per_band() {
    let a = st(&[(S, 0)]);
    let b = st(&[
        (S, 0),
        (S + 1, 0),
        (O, 0),
        (O + 1, 0),
        (O + 2, 0),
        (D, 0),
        (X, 0),
    ]);
    let d = snap_image_shape_delta(&a, &b);
    assert_eq!((d.minted, d.changed, d.retired), ([1, 3, 1, 1], 0, 0));
    assert_eq!(snap_image_delta_minted_total(&d), 6);
    assert!(snap_image_delta_any(&d));
    assert!(!snap_image_delta_any(&snap_image_shape_delta(&b, &b)));
}

#[test]
fn snap_image_delta_sees_a_changed_pre_existing_record() {
    let d = snap_image_shape_delta(&st(&[(O, 0), (O + 1, 0)]), &st(&[(O, 0), (O + 1, 1)]));
    assert_eq!(
        (snap_image_delta_minted_total(&d), d.changed, d.retired),
        (0, 1, 0)
    );
    assert!(snap_image_delta_any(&d));
}

#[test]
fn snap_image_delta_sees_a_retired_record() {
    let d = snap_image_shape_delta(&st(&[(O, 0), (O + 1, 0)]), &st(&[(O + 1, 0)]));
    assert_eq!(
        (snap_image_delta_minted_total(&d), d.changed, d.retired),
        (0, 0, 1)
    );
    assert!(snap_image_delta_any(&d));
}

#[test]
fn snap_image_delta_sees_a_static_id_birth_that_moves_no_counter() {
    let d = snap_image_shape_delta(&st(&[]), &st(&[(S, 0)]));
    assert_eq!((d.minted, d.drawn, d.generations), ([1, 0, 0, 0], 0, 0));
    assert!(snap_image_delta_any(&d));
}

#[test]
fn snap_image_delta_counts_exotic_band_records_and_counter() {
    let mut b = st(&[(X, 0)]);
    b.exotic[1] = 2;
    let d = snap_image_shape_delta(&st(&[]), &b);
    assert_eq!((d.minted, d.drawn), ([0, 0, 0, 1], 2));
    let mut c = st(&[]);
    c.exotic[3] = 4;
    assert_eq!(snap_image_shape_delta(&st(&[]), &c).drawn, 4);
}

#[test]
fn snap_image_delta_counts_an_id_space_jump_as_steps_not_the_granule() {
    let a = st(&[]);
    let mut a = a;
    a.next[2] = STATIC_SHAPE_ID_END;
    let mut b = st(&[]);
    b.next[2] = SHAPE_ID_BASE + (2 << SHAPE_ID_KIND_SHIFT) + 1;
    b.semantic = 3;
    let d = snap_image_shape_delta(&a, &b);
    assert_eq!((d.drawn, d.generations), (1, 3));
}

fn fresh_key(tag: &str) -> *const crate::StringHeader {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static N: AtomicU32 = AtomicU32::new(0);
    let s = format!("{tag}{}", N.fetch_add(1, Relaxed));
    crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32)
}

#[test]
fn snap_image_delta_live_mint_is_a_few_records_not_an_id_jump() {
    let o = crate::object::js_object_alloc(0, 0);
    let before = snap_image_shape_state();
    crate::object::js_object_set_field_by_name(o, fresh_key("snapimgmint"), 1.0);
    let d = snap_image_shape_delta(&before, &snap_image_shape_state());
    assert!(
        snap_image_delta_any(&d)
            && snap_image_delta_minted_total(&d) >= 1
            && snap_image_delta_minted_total(&d) < 8,
        "{d:?}"
    );
    assert!(d.drawn >= 1 && d.drawn < 100, "{d:?}");
}

#[test]
fn snap_image_delta_live_freeze_changes_the_existing_record() {
    let o = crate::object::js_object_alloc(0, 0);
    crate::object::js_object_set_field_by_name(o, fresh_key("snapimgfrz"), 1.0);
    let before = snap_image_shape_state();
    crate::object::js_object_freeze(crate::value::js_nanbox_pointer(o as i64));
    let d = snap_image_shape_delta(&before, &snap_image_shape_state());
    assert!(d.changed >= 1, "{d:?}");
}

/// Live shapes minted after a baseline, one of them with attached state (a freeze
/// leaves integrity targets in its extension).
fn live_mints(tag: &str) -> (SnapShapeState, Vec<crate::snap_image::format::MintRec>) {
    let before = snap_image_shape_state();
    let o = crate::object::js_object_alloc(0, 0);
    crate::object::js_object_set_field_by_name(o, fresh_key(tag), 1.0);
    crate::object::js_object_set_field_by_name(o, fresh_key(tag), 2.0);
    crate::object::js_object_freeze(crate::value::js_nanbox_pointer(o as i64));
    let recs = snap_image_mint_collect(&before);
    (before, recs)
}

fn through_the_file(
    recs: &[crate::snap_image::format::MintRec],
) -> Vec<crate::snap_image::format::MintRec> {
    let blob = crate::snap_image::format::mint_blob(recs);
    let (back, used) = crate::snap_image::format::parse_mint_blob(&blob).expect("parses");
    assert_eq!(used, blob.len());
    back
}

#[test]
fn snap_image_mint_record_holds_only_the_new_records_and_rebuilds_equal() {
    let (before, recs) = live_mints("snapmintrec");
    assert!(recs.len() >= 2, "{}", recs.len());
    assert!(
        recs.iter()
            .all(|r| before.records.binary_search_by_key(&r.id, |x| x.0).is_err())
    );
    let back = through_the_file(&recs);
    assert_eq!(back, recs);
    assert_eq!(snap_image_mint_check(&back), None);
}

#[test]
fn snap_image_mint_record_carries_the_attached_state_of_a_record() {
    let (_, recs) = live_mints("snapmintext");
    assert!(
        recs.iter().any(|r| r.handles.iter().any(|&h| h != 0)),
        "{recs:?}"
    );
    assert!(recs.iter().any(|r| !r.edges.is_empty()), "{recs:?}");
    // The state read back from the file is what the live record holds.
    assert_eq!(snap_image_mint_check(&through_the_file(&recs)), None);
}

#[test]
fn snap_image_mint_check_names_a_record_whose_recorded_field_differs() {
    use crate::snap_image::format::*;
    let (_, recs) = live_mints("snapmintfld");
    let mut back = through_the_file(&recs);
    let i = back
        .iter()
        .position(|r| r.handles.iter().any(|&h| h != 0))
        .expect("a record with a handle");
    let h = back[i].handles.iter().position(|&h| h != 0).unwrap_or(0);
    back[i].handles[h] ^= 1 << 8;
    assert_eq!(snap_image_mint_check(&back), Some((i, MINT_BAD_FIELDS)));
}

#[test]
fn snap_image_mint_route_names_each_birth() {
    use crate::snap_image::format::*;
    assert_eq!(
        snap_image_mint_route_of(S, DYN0 + 3, false),
        MINT_ROUTE_STATIC
    );
    assert_eq!(snap_image_mint_route_of(S, 12, true), MINT_ROUTE_STATIC);
    assert_eq!(
        snap_image_mint_route_of(O, DYN0 + 3, false),
        MINT_ROUTE_DYNAMIC
    );
    assert_eq!(snap_image_mint_route_of(O, 12, true), MINT_ROUTE_RUNTIME);
    assert_eq!(snap_image_mint_route_of(O, 12, false), MINT_ROUTE_LAZY);
    let (_, recs) = live_mints("snapmintroute");
    assert!(
        recs.iter().all(|r| r.route == MINT_ROUTE_DYNAMIC),
        "{recs:?}"
    );
}

#[test]
fn snap_image_mint_row_jumps_names_a_gap_and_allows_a_chunk_boundary() {
    let c = shapes_store::DYNAMIC_CHUNK_ROWS;
    assert!(!snap_image_mint_row_jumps(DYN0, DYN0 + 1));
    assert!(snap_image_mint_row_jumps(DYN0, DYN0 + 2));
    assert!(snap_image_mint_row_jumps(DYN0 + 5, DYN0 + 5));
    // A chunk ended: the next chunk starts at another multiple of the chunk size.
    assert!(!snap_image_mint_row_jumps(DYN0 + c - 1, DYN0 + 3 * c));
    assert!(snap_image_mint_row_jumps(DYN0 + c - 2, DYN0 + 3 * c));
    assert!(snap_image_mint_row_jumps(DYN0 + c - 1, DYN0 + 3 * c + 1));
    assert!(snap_image_mint_row_jumps(DYN0 + 2 * c - 1, DYN0 + c));
}

#[test]
fn snap_image_mint_successor_names_holes_and_a_family_that_is_not_the_carriers() {
    assert!(!snap_image_mint_successor(0, &[1, 2], &[1, 2]));
    assert!(snap_image_mint_successor(1, &[1, 2], &[1, 2]));
    assert!(snap_image_mint_successor(0, &[1], &[1, 2]));
    assert!(snap_image_mint_successor(0, &[1, 2], &[1]));
}

#[test]
fn snap_image_mint_flags_see_a_fresh_shape_as_plain() {
    use crate::snap_image::format::*;
    let (_, recs) = live_mints("snapmintflags");
    let flags = snap_image_mint_replay_flags(&recs);
    assert_eq!(flags.len(), recs.len());
    for (r, f) in recs.iter().zip(&flags) {
        assert_eq!(f & (MINT_FLAG_SUCCESSOR | MINT_FLAG_ROW_GAP), 0, "{r:?}");
        assert_eq!(f & MINT_FLAG_CANONICAL != 0, r.node != NO_NODE, "{r:?}");
    }
}

#[test]
fn snap_image_mint_flags_name_a_row_gap_and_the_node_of_a_live_record() {
    use crate::snap_image::format::*;
    let word = |row: u32| {
        LayoutWord::new(perry_abi::layouts::LayoutRow(row), 1, SHAPE_ID_KIND_PLAIN)
            .expect("a word")
            .0
    };
    let mk = |row: u32| MintRec {
        route: MINT_ROUTE_DYNAMIC,
        node: NO_NODE,
        keys: 0x1000_0000,
        word: word(row),
        ..MintRec::default()
    };
    let flags = snap_image_mint_replay_flags(&[mk(DYN0), mk(DYN0 + 1), mk(DYN0 + 3)]);
    assert_eq!(
        flags
            .iter()
            .map(|f| f & MINT_FLAG_ROW_GAP)
            .collect::<Vec<_>>(),
        vec![0, 0, MINT_FLAG_ROW_GAP]
    );
    // A static-id record leaves the row sequence alone.
    let mut s = mk(DYN0 + 9);
    s.route = MINT_ROUTE_STATIC;
    let flags = snap_image_mint_replay_flags(&[mk(DYN0), s, mk(DYN0 + 1)]);
    assert_eq!(flags[2] & MINT_FLAG_ROW_GAP, 0);
    let (_, recs) = live_mints("snapmintnode");
    let slab = crate::state::state().shapes.slab();
    for r in &recs {
        let p = slab.record_ptr(ShapeId(r.id)).expect("a present record");
        assert_eq!(r.node, unsafe { &*p }.keys_node());
    }
}

#[test]
fn snap_image_mint_check_names_a_record_whose_descriptor_index_differs() {
    use crate::snap_image::format::*;
    let (_, recs) = live_mints("snapmintdesc");
    let mut back = through_the_file(&recs);
    back[0].family_desc += 1;
    assert_eq!(snap_image_mint_check(&back), Some((0, MINT_BAD_FIELDS)));
}

#[test]
fn snap_image_mint_check_names_a_record_whose_facts_do_not_reach_its_word() {
    use crate::snap_image::format::*;
    let (_, recs) = live_mints("snapmintid");
    let mut back = through_the_file(&recs);
    let i = back.len() - 1;
    back[i].proto_cell ^= 8;
    back[i].generation += 1;
    assert_eq!(snap_image_mint_check(&back), Some((i, MINT_BAD_IDENTITY)));
}

#[test]
fn snap_image_mint_check_names_records_out_of_mint_order() {
    use crate::snap_image::format::*;
    let (_, recs) = live_mints("snapmintord");
    let mut back = through_the_file(&recs);
    back.reverse();
    let got = snap_image_mint_check(&back);
    assert!(matches!(got, Some((_, MINT_BAD_ORDER))), "{got:?}");
}

#[test]
fn snap_image_mint_check_refuses_a_dictionary_band_record() {
    use crate::snap_image::format::*;
    let (_, recs) = live_mints("snapmintdict");
    let mut back = through_the_file(&recs);
    back[0].id = SITE_SHAPE_ID_END + 1;
    assert_eq!(snap_image_mint_check(&back), Some((0, MINT_BAD_DICTIONARY)));
}
