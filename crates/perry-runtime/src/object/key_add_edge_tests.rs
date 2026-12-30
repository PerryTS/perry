//! The store probe's named add by the predecessor record's own edge.

use super::*;
use crate::object::shapes::LayoutFacts;
use crate::object::shapes::{
    TEST_CACHED_TRANSITION_STAMPS, TEST_CACHED_TRANSITION_WATCH, object_shape_stamp,
};

/// `(key word, stored hash, atom)` of the property atom spelled `s`.
unsafe fn atom(s: &str) -> (u64, u64, *const crate::StringHeader) {
    let a = crate::string::property_atom_from_bytes(s.as_bytes());
    (
        crate::value::STRING_TAG | a as u64,
        crate::string::property_atom_hash(a),
        a,
    )
}

/// The emitted named store's probe: 1 stored, 0 the complete `[[Set]]`'s.
unsafe fn probe_store(
    obj: *mut ObjectHeader,
    key: (u64, u64, *const crate::StringHeader),
    v: f64,
) -> i32 {
    crate::object::layout_probe::perry_probe_set(
        crate::object::shapes::ordinary_dir_addr(),
        crate::js_nanbox_pointer(obj as i64).to_bits(),
        key.0,
        key.1,
        v,
    )
}

/// The probe store, else the complete `[[Set]]` (which mints and publishes).
unsafe fn store(obj: *mut ObjectHeader, key: (u64, u64, *const crate::StringHeader), v: f64) {
    if probe_store(obj, key, v) != 1 {
        crate::object::js_object_set_field_by_name(obj, key.2, v);
    }
}

unsafe fn record(obj: *mut ObjectHeader) -> *mut ShapeRecord {
    ShapeSlab::agent_record_for_word_present(object_shape_stamp(obj)).expect("a present record")
}

unsafe fn edge(r: *const ShapeRecord, hash: u64) -> Option<Edge> {
    (*r).key_add_edges()?.find((*r).layout_word.0, hash as u32)
}

/// Cached-transition stamps on `obj` while `f` runs.
unsafe fn cache_stamps(obj: *mut ObjectHeader, f: impl FnOnce()) -> u64 {
    TEST_CACHED_TRANSITION_WATCH.with(|w| w.set(obj as usize));
    TEST_CACHED_TRANSITION_STAMPS.with(|s| s.set(0));
    f();
    TEST_CACHED_TRANSITION_WATCH.with(|w| w.set(0));
    TEST_CACHED_TRANSITION_STAMPS.with(|s| s.get())
}

/// `Object.create(Object.prototype)` given `base`: an ordinary layout every
/// such receiver shares (the compiled `Object.create` birth).
unsafe fn plain(base: (u64, u64, *const crate::StringHeader)) -> *mut ObjectHeader {
    let _ = crate::object::js_get_global_this();
    let proto = crate::array::object_prototype_addr() as u64;
    let o = crate::value::js_nanbox_get_pointer(crate::object::js_object_create(f64::from_bits(
        crate::value::POINTER_TAG | proto,
    ))) as *mut ObjectHeader;
    crate::object::js_object_set_field_by_name(o, base.2, 0.0);
    o
}

fn fixture() -> crate::gc::RuntimeHandleScope {
    crate::gc::initialize_runtime_fixture();
    crate::object::ensure_object_intrinsics();
    crate::gc::RuntimeHandleScope::new()
}

#[test]
fn the_named_add_follows_the_predecessor_edge() {
    let scope = fixture();
    let a = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    let b = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    unsafe {
        let k = atom("kae_follow_k");
        let (a, b) = (
            a.get_raw_mut_ptr::<ObjectHeader>(),
            b.get_raw_mut_ptr::<ObjectHeader>(),
        );
        let s = record(a);
        assert_eq!(record(b), s, "both receivers start on one layout");
        store(a, k, 1.0);
        let e = edge(s, k.1).expect("the owned successor's publication writes S's edge");
        assert_eq!(e.target, object_shape_stamp(a).0);
        let stamps = cache_stamps(b, || assert_eq!(probe_store(b, k, 2.0), 1));
        assert_eq!(stamps, 0, "the step takes S's edge, not the global cache");
        assert_eq!(object_shape_stamp(b), object_shape_stamp(a));
        assert_eq!(crate::object::js_object_get_field_by_name_f64(b, k.2), 2.0);
    }
}

#[test]
fn an_f64_lane_declines_a_string_value() {
    let scope = fixture();
    let a = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    let b = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    unsafe {
        let k = atom("kae_lane_k");
        let (a, b) = (
            a.get_raw_mut_ptr::<ObjectHeader>(),
            b.get_raw_mut_ptr::<ObjectHeader>(),
        );
        let s = record(a);
        store(a, k, 1.5);
        let t = record(a);
        assert_eq!(
            field_rep::slot_rep((*t).rep, (*s).logical_key_count),
            field_rep::REP_F64,
            "an inline Number add mints an F64 lane"
        );
        assert!(edge(s, k.1).is_some());
        let text = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);
        let v = f64::from_bits(crate::value::STRING_TAG | text as u64);
        assert_eq!(
            probe_store(b, k, v),
            0,
            "the F64 lane does not take a string"
        );
        assert_eq!(
            object_shape_stamp(b).0,
            (*s).layout_word.0,
            "nothing changed"
        );
    }
}

#[test]
fn an_edge_is_proved_by_the_target_list() {
    let scope = fixture();
    let a = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    let b = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    unsafe {
        let (ka, kb) = (atom("kae_proof_a"), atom("kae_proof_b"));
        let (a, b) = (
            a.get_raw_mut_ptr::<ObjectHeader>(),
            b.get_raw_mut_ptr::<ObjectHeader>(),
        );
        let s = record(a);
        store(a, ka, 1.0);
        // Two atoms with one hash: an edge selected by `kb`'s hash whose target
        // appends `ka` is not `kb`'s step.
        let owner = (*s).layout_word.0;
        let forged = Edge {
            hash: kb.1 as u32,
            target: object_shape_stamp(a).0,
            flags: SHADOW_CLEAR_CLASS | SHADOW_CLEAR_ANY,
        };
        (*s).key_add_edges_mut().insert(owner, forged);
        assert_eq!(probe_store(b, kb, 2.0), 0);
        assert_eq!(object_shape_stamp(b).0, owner, "nothing changed");
        crate::object::js_object_set_field_by_name(b, kb.2, 2.0);
        let e = edge(s, kb.1).expect("kb's own publication");
        assert_eq!(
            e.target,
            object_shape_stamp(b).0,
            "the later edge wins its hash"
        );
    }
}

#[test]
fn an_absent_target_is_no_step() {
    let scope = fixture();
    let a = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    let b = scope.root_raw_mut_ptr(unsafe { plain(atom("kae_base")) });
    unsafe {
        let k = atom("kae_absent_k");
        let (a, b) = (
            a.get_raw_mut_ptr::<ObjectHeader>(),
            b.get_raw_mut_ptr::<ObjectHeader>(),
        );
        let s = record(a);
        store(a, k, 1.0);
        let t = object_shape_stamp(a);
        // A word no present record names (a retired row is never reissued).
        let absent = (1..1u32 << 16)
            .map(|d| t.0.wrapping_add(d))
            .find(|&w| ShapeSlab::agent_record_for_word_present(LayoutWord(w)).is_none())
            .expect("an absent layout word");
        let owner = (*s).layout_word.0;
        let e = edge(s, k.1).expect("k's edge");
        (*s).key_add_edges_mut().insert(
            owner,
            Edge {
                target: absent,
                ..e
            },
        );
        let stamps = cache_stamps(b, || assert_eq!(probe_store(b, k, 2.0), 1));
        assert_eq!(
            stamps, 1,
            "the edge declined; the previous path took the add"
        );
        assert_eq!(object_shape_stamp(b), t);
    }
}

#[test]
fn edges_belong_to_their_owner() {
    let mut edges = KeyAddEdges::default();
    edges.insert(
        7,
        Edge {
            hash: 3,
            target: 9,
            flags: 0,
        },
    );
    assert!(edges.find(7, 3).is_some());
    assert!(
        edges.find(8, 3).is_none(),
        "another record's word sees no edge"
    );
    edges.insert(
        8,
        Edge {
            hash: 4,
            target: 10,
            flags: 0,
        },
    );
    assert!(edges.find(8, 3).is_none(), "a new owner starts empty");
    assert_eq!(edges.len(), 1);
}

/// A literal-born receiver with `width` declared inline slots (`width` 0:
/// the two-slot floor, whose records count only the filled slots live).
unsafe fn literal(width: u32) -> *mut ObjectHeader {
    crate::object::js_object_alloc_plain(width)
}

/// Give `obj` the keys `{prefix}0`, `{prefix}1`.
unsafe fn two_keys(obj: *mut ObjectHeader, prefix: &str) {
    for i in 0..2 {
        let k = atom(&format!("{prefix}{i}"));
        crate::object::js_object_set_field_by_name(obj, k.2, f64::from(i));
    }
}

/// Point `s`'s edge for `k` at `target` (the edge a record could hold for
/// another receiver width: the step must check that T fits this receiver).
unsafe fn forge(s: *mut ShapeRecord, k: (u64, u64, *const crate::StringHeader), target: u32) {
    let owner = (*s).layout_word.0;
    (*s).key_add_edges_mut().insert(
        owner,
        Edge {
            hash: k.1 as u32,
            target,
            flags: SHADOW_CLEAR_CLASS | SHADOW_CLEAR_ANY,
        },
    );
}

#[test]
fn an_overflow_slot_of_the_target_is_no_step() {
    let scope = fixture();
    let floor = scope.root_raw_mut_ptr(unsafe { literal(0) });
    let wide = scope.root_raw_mut_ptr(unsafe { literal(6) });
    unsafe {
        let (floor, wide) = (
            floor.get_raw_mut_ptr::<ObjectHeader>(),
            wide.get_raw_mut_ptr::<ObjectHeader>(),
        );
        two_keys(floor, "kae_live_");
        two_keys(wide, "kae_live_");
        let k = atom("kae_live_k");
        // The floor receiver's T keeps slot 2 out of line.
        crate::object::js_object_set_field_by_name(floor, k.2, 1.0);
        let t = record(floor);
        assert!(
            (*t).live_inline_slot_count <= 2,
            "T names slot 2 an overflow slot"
        );
        let s = record(wide);
        assert!(crate::object::object_inline_capacity(wide) > 2);
        forge(s, k, (*t).layout_word.0);
        let before = object_shape_stamp(wide);
        assert_ne!(probe_store(wide, k, 2.0), 1, "T is no step for slot 2");
        assert_eq!(object_shape_stamp(wide), before, "nothing changed");
    }
}

#[test]
fn a_slot_past_the_receiver_is_no_step() {
    let scope = fixture();
    let floor = scope.root_raw_mut_ptr(unsafe { literal(0) });
    let wide = scope.root_raw_mut_ptr(unsafe { literal(6) });
    unsafe {
        let (floor, wide) = (
            floor.get_raw_mut_ptr::<ObjectHeader>(),
            wide.get_raw_mut_ptr::<ObjectHeader>(),
        );
        two_keys(floor, "kae_cap_");
        two_keys(wide, "kae_cap_");
        let k = atom("kae_cap_k");
        // The wide receiver's T holds slot 2 inline.
        crate::object::js_object_set_field_by_name(wide, k.2, 1.0);
        let t = record(wide);
        assert!((*t).live_inline_slot_count > 2, "T names slot 2 inline");
        let s = record(floor);
        assert_eq!(crate::object::object_inline_capacity(floor), 2);
        forge(s, k, (*t).layout_word.0);
        let before = object_shape_stamp(floor);
        assert_ne!(
            probe_store(floor, k, 2.0),
            1,
            "slot 2 is past the receiver's inline capacity"
        );
        assert_eq!(object_shape_stamp(floor), before, "nothing changed");
    }
}

#[test]
fn an_add_on_an_old_receiver_notes_its_old_carrier() {
    use super::super::{RECORD_FLAG_OLD_CARRIER, RECORD_FLAG_OLD_CARRIER_SEEN};
    let scope = fixture();
    // An old-generation literal birth shares the young literal's layouts.
    let old = scope.root_raw_mut_ptr(crate::value::js_nanbox_get_pointer(
        crate::object::alloc_basic::js_object_literal_prototype_birth(),
    ) as *mut ObjectHeader);
    let young = scope.root_raw_mut_ptr(unsafe { literal(0) });
    unsafe {
        let (old, young) = (
            old.get_raw_mut_ptr::<ObjectHeader>(),
            young.get_raw_mut_ptr::<ObjectHeader>(),
        );
        assert!(!crate::arena::pointer_in_nursery(old as usize));
        assert!(crate::arena::pointer_in_nursery(young as usize));
        let base = atom("kae_oldgen_base");
        crate::object::js_object_set_field_by_name(old, base.2, 0.0);
        crate::object::js_object_set_field_by_name(young, base.2, 0.0);
        let s = record(old);
        assert_eq!(record(young), s, "one layout");
        let k = atom("kae_oldgen_k");
        store(young, k, 1.0);
        let t = record(young);
        assert!(edge(s, k.1).is_some());
        (*t).set(
            RECORD_FLAG_OLD_CARRIER | RECORD_FLAG_OLD_CARRIER_SEEN,
            false,
        );
        assert_eq!(probe_store(old, k, 2.0), 1, "the step takes the add");
        assert_eq!(object_shape_stamp(old), object_shape_stamp(young));
        assert!(
            (*t).has(RECORD_FLAG_OLD_CARRIER),
            "the old receiver's stamp makes T an old-generation carrier"
        );
    }
}

/// An edge to a layout that does not fit the object is not followed: the
/// object keeps its layout and its values.
#[test]
fn an_edge_to_a_layout_that_does_not_fit_is_declined() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        use crate::object::shapes;
        let build = |i: f64| {
            let obj = crate::object::js_object_alloc_null_proto(0, 3);
            for (at, name) in ["edgew_a", "edgew_b"].iter().enumerate() {
                crate::object::js_object_set_field_by_name(obj, atom(name).2, i + at as f64);
            }
            obj
        };
        let (obj, other) = (build(1.0), build(5.0));
        let from = object_shape_stamp(obj);
        assert_eq!(object_shape_stamp(other), from, "premise");
        let (word, hash, name) = atom("edgew_c");
        crate::object::js_object_set_field_by_name(other, name, 7.0);
        let fits = object_shape_stamp(other);
        let d = shapes::shape_descriptor_for_word(fits).unwrap();
        let room = crate::object::object_inline_capacity(obj);
        assert_eq!((d.logical_key_count, room), (3, 3), "premise");
        let wide = shapes::publish_shape_result(shapes::shape_descriptor_ensure_with_rep(
            d.keys_view(),
            LayoutFacts {
                logical_key_count: d.logical_key_count,
                live_inline_slot_count: room + 1,
                semantic_generation: d.semantic_generation,
                object_kind: d.object_kind,
                hole_count: 0,
                proto_id: d.proto_id,
            },
            shapes::receiver_facts_of_current(other, &d),
            field_rep::REP_ANY,
            None,
        ));
        let r = ShapeSlab::agent_record_for_word_present(from).unwrap();
        let follow = |target: LayoutWord| {
            (*r).key_add_edges_mut().insert(
                (*r).layout_word.0,
                Edge {
                    hash: hash as u32,
                    target: target.0,
                    flags: 0,
                },
            );
            step(obj, r, word, hash, 9.0f64.to_bits())
        };
        let slots = std::slice::from_raw_parts(
            (obj as *const u8)
                .add(std::mem::size_of::<ObjectHeader>())
                .cast::<u64>(),
            room as usize,
        );
        let before = slots.to_vec();
        assert!(!follow(wide));
        assert_eq!(object_shape_stamp(obj), from, "unchanged");
        assert_eq!(slots, before, "unchanged");
        assert!(follow(fits));
        assert_eq!(object_shape_stamp(obj), fits);
    }
}
