//! Independent coverage oracles for a decoded word shared by full marking.
//! Marking and remembering have deliberately different acceptance domains.

use super::super::*;
use super::support::*;
use crate::gc::mark::full_mark_decode_sabotage;
use crate::value::{TAG_NULL, TAG_UNDEFINED};
use std::cell::Cell;
use std::ffi::c_void;

fn isolated(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        assert!(
            !crate::gc::full_trace::handle_trace_active(),
            "observer-free fast-path premise at fixture entry",
        );
        f();
        clear_marks();
        clear_mark_seeds();
    })
    .join()
    .expect("full-mark word fixture must not panic");
}

fn valid_set(_classifier: bool) -> ValidPointerSet {
    build_valid_pointer_set()
}

unsafe fn old_parent(bits: u64) -> (*mut GcHeader, GcMutableSlot) {
    let (parent, fields) = alloc_old_test_object(1);
    *fields = bits;
    layout_note_slot(parent as usize, 0, bits);
    js_shadow_slot_set(0, ptr_bits(parent as usize));
    let header = header_from_user_ptr(parent.cast());
    crate::gc::mark_state::set_marked(header);
    assert!(barrier_parent_needs_remembering(parent as usize));
    (header, GcMutableSlot::new(fields, None))
}

unsafe fn malloc_parent(bits: u64) -> (*mut GcHeader, GcMutableSlot) {
    let shape_id = crate::object::shapes::shape_descriptor_ensure(std::ptr::null(), 0, 1)
        .expect("fixture shape id");
    let payload =
        std::mem::size_of::<crate::object::ObjectHeader>() + crate::object::INLINE_SLOT_FLOOR * 8;
    let parent = gc_malloc(payload, GC_TYPE_OBJECT).cast::<crate::object::ObjectHeader>();
    std::ptr::write_bytes(parent.cast::<u8>(), 0, payload);
    crate::object::shapes::store_kind::premark_plain_ordinary(parent);
    (*parent).parent_class_id = shape_id.0;
    let fields = parent
        .cast::<u8>()
        .add(std::mem::size_of::<crate::object::ObjectHeader>())
        .cast::<u64>();
    *fields = bits;
    layout_note_slot(parent as usize, 0, bits);
    js_shadow_slot_set(0, ptr_bits(parent as usize));
    let header = header_from_user_ptr(parent.cast());
    crate::gc::mark_state::set_marked(header);
    assert!(matches!(
        crate::gc::barrier::barrier_remembering_parent(parent as usize),
        Some(crate::gc::barrier::RememberingParent::Malloc)
    ));
    (header, GcMutableSlot::new(fields, None))
}

fn malloc_coverage(drop_entry: bool) {
    for classifier in [false, true] {
        isolated(move || unsafe {
            let child = young_leaf();
            let (parent, _) = malloc_parent(string_bits(child));
            let valid = valid_set(classifier);
            let _drop = drop_entry.then(mark::remembered_mark_sabotage::Guard::arm);
            let sticky = fold(parent, &valid);
            assert_ne!(
                crate::gc::mark_state::flags(header_from_user_ptr(child as *const u8))
                    & GC_FLAG_MARKED,
                0
            );
            assert!(
                sticky.old_slots == 0,
                "malloc custody must be owner-qualified"
            );
            assert_coverage(&sticky, drop_entry);
        });
    }
}
#[test]
fn dropping_malloc_full_mark_coverage_is_detected_independently_of_liveness() {
    malloc_coverage(true);
}

#[test]
fn malloc_ephemeron_words_are_not_unconditional_remembered_edges() {
    isolated(|| unsafe {
        let child = young_leaf();
        let payload = std::mem::size_of::<crate::weakref::storage::WeakStorage>()
            + std::mem::size_of::<crate::weakref::storage::Entry>()
            + 3 * 4;
        let storage =
            gc_malloc(payload, GC_TYPE_WEAK_STORAGE).cast::<crate::weakref::storage::WeakStorage>();
        std::ptr::write_bytes(storage.cast::<u8>(), 0, payload);
        (*storage).capacity = 1;
        (*storage).len = 1;
        (*(*storage).entries()).key = string_bits(child);
        (*(*storage).entries()).value = string_bits(child);
        let header = header_from_user_ptr(storage.cast());
        crate::gc::mark_state::set_marked(header);
        let sticky = fold(header, &valid_set(false));
        assert_eq!(
            crate::gc::mark_state::flags(header_from_user_ptr(child as *const u8)) & GC_FLAG_MARKED,
            0
        );
        assert!(sticky.old_slots == 0 && sticky.external_pages.is_empty());
    });
}

unsafe fn fold(header: *mut GcHeader, valid: &ValidPointerSet) -> StickyRememberedSet {
    let mut sticky = StickyRememberedSet::default();
    let mut worklist = Vec::new();
    mark::trace_heap_rewrite_slots_remembering::<{ cfg!(test) }>(
        &mark::TraceFacts::read(),
        header,
        valid,
        &mut worklist,
        Some(&mut sticky),
    );
    sticky
}

fn assert_coverage(sticky: &StickyRememberedSet, expect_missing: bool) {
    sticky.restore();
    let stats = verify_old_to_young_edges_collect();
    assert!(
        stats.checked_old_to_young_edges > 0,
        "live coverage premise: {stats:?}"
    );
    if expect_missing {
        let red =
            crate::test_support::child_unwind(|| assert_eq!(stats.missing_edges, 0, "{stats:?}"));
        assert!(
            red.is_err(),
            "the independent coverage oracle must turn red"
        );
    } else {
        assert_eq!(stats.missing_edges, 0, "{stats:?}");
    }
}

fn rejected_raw(classifier: bool, sabotage: bool) {
    isolated(move || unsafe {
        let (young, fields) = alloc_nursery_test_object(2);
        *fields = 0;
        *fields.add(1) = 0;
        let raw = fields.add(1) as u64;
        js_shadow_slot_set(1, ptr_bits(young as usize));
        let (parent, slot) = old_parent(raw);
        let valid = valid_set(classifier);
        assert!(
            !valid.contains(&(raw as usize)),
            "the raw word is not an object start"
        );
        assert_eq!(decode_heap_addr(raw), raw as usize);
        assert!(barrier::remembered_child_needs_tracking(raw as usize));
        let _sabotage = full_mark_decode_sabotage::Guard::new(sabotage, false);
        assert_coverage(&fold(parent, &valid), sabotage);
        assert_eq!(
            slot.read(),
            raw,
            "full marking never rewrites the rejected word"
        );
    });
}
#[test]
fn scalar_null_old_and_longlived_words_do_not_fabricate_tracking() {
    isolated(|| unsafe {
        let old = alloc_old_test_object(0).0 as usize;
        let longlived = crate::arena::arena_alloc_gc_longlived(40, 8, GC_TYPE_OBJECT) as usize;
        for bits in [
            0,
            TAG_NULL,
            TAG_UNDEFINED,
            100.5f64.to_bits(),
            ptr_bits(old),
            old as u64,
            ptr_bits(longlived),
            longlived as u64,
            0x10001,
        ] {
            let (parent, _) = old_parent(bits);
            let sticky = fold(parent, &valid_set(false));
            assert!(sticky.old_slots == 0, "word {bits:#x}");
            assert!(sticky.external_pages.is_empty(), "word {bits:#x}");
        }
    });
}

thread_local! {
    static OBSERVER_SLOT: Cell<*mut u64> = const { Cell::new(std::ptr::null_mut()) };
    static OBSERVER_CHILD: Cell<u64> = const { Cell::new(0) };
    static OBSERVER_HITS: Cell<usize> = const { Cell::new(0) };
}
extern "C" fn observer_phase(_: u32) -> bool {
    true
}
extern "C" fn inert_phase(_: u32) -> bool {
    false
}
extern "C" fn observer(bits: u64, mark: extern "C" fn(u64, *mut c_void), ctx: *mut c_void) -> bool {
    assert_eq!(bits, ptr_bits(7));
    OBSERVER_HITS.with(|hits| hits.set(hits.get() + 1));
    let child = OBSERVER_CHILD.with(Cell::get);
    mark(child, ctx);
    OBSERVER_SLOT.with(|slot| unsafe {
        *slot.get() = child;
    });
    true
}
extern "C" fn non_mutating_observer(
    bits: u64,
    mark: extern "C" fn(u64, *mut c_void),
    ctx: *mut c_void,
) -> bool {
    assert_eq!(bits, ptr_bits(7));
    OBSERVER_HITS.with(|hits| hits.set(hits.get() + 1));
    mark(OBSERVER_CHILD.with(Cell::get), ctx);
    true
}
struct ObserverScope;
impl Drop for ObserverScope {
    fn drop(&mut self) {
        crate::gc::full_trace::abort_full_trace();
        crate::gc::full_trace::perry_ffi_gc_register_pool_handle_trace(inert_phase, observer);
        OBSERVER_SLOT.with(|slot| slot.set(std::ptr::null_mut()));
        OBSERVER_CHILD.with(|child| child.set(0));
    }
}
fn changing_observer_parent(sabotage: bool, malloc: bool) {
    isolated(move || unsafe {
        let child = young_leaf();
        let (parent, slot) = if malloc {
            malloc_parent(ptr_bits(7))
        } else {
            old_parent(ptr_bits(7))
        };
        OBSERVER_SLOT.with(|value| value.set(slot.slot));
        OBSERVER_CHILD.with(|value| value.set(string_bits(child)));
        OBSERVER_HITS.with(|value| value.set(0));
        crate::gc::full_trace::perry_ffi_gc_register_pool_handle_trace(observer_phase, observer);
        let _scope = ObserverScope;
        crate::gc::full_trace::begin_full_trace();
        assert!(crate::gc::full_trace::handle_trace_active());
        let valid = valid_set(false);
        let _sabotage = sabotage.then(full_mark_decode_sabotage::ObserverGuard::arm);
        let sticky = fold(parent, &valid);
        assert_eq!(
            OBSERVER_HITS.with(Cell::get),
            1,
            "observer subject must execute in both arms"
        );
        assert_eq!(slot.read(), string_bits(child));
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(child as *const u8)) & GC_FLAG_MARKED,
            0
        );
        assert_coverage(&sticky, sabotage);
    });
}

fn changing_observer(sabotage: bool) {
    changing_observer_parent(sabotage, false);
}
#[test]
fn a_foreign_handle_cannot_be_declared_shared_key_metadata() {
    isolated(|| unsafe {
        let array = crate::array::js_array_alloc_canonical_keys(1, false, false);
        *crate::array::array_elements_ptr(array) = ptr_bits(7);
        (*array).length = 1;
        let header = header_from_user_ptr(array.cast());
        let red = crate::test_support::child_unwind(std::panic::AssertUnwindSafe(|| {
            crate::gc::full_trace::object_words_may_name_handles(header);
        }));
        assert!(
            red.is_err(),
            "the shared-storage declaration must reject a handle word"
        );
    });
}

extern "C" fn passive_observer(
    _bits: u64,
    _mark: extern "C" fn(u64, *mut c_void),
    _ctx: *mut c_void,
) -> bool {
    false
}

/// One real full with the pool observer installed and `parent` as the only
/// root. Returns the observer's calls and whether the cell it names survived.
unsafe fn observed_full(parent: usize) -> (usize, bool) {
    let child = young_leaf();
    let dead = young_leaf();
    js_shadow_slot_set(0, ptr_bits(parent));
    js_shadow_slot_set(1, 0);
    OBSERVER_CHILD.with(|value| value.set(string_bits(child)));
    OBSERVER_HITS.with(|value| value.set(0));
    crate::gc::full_trace::perry_ffi_gc_register_pool_handle_trace(
        observer_phase,
        non_mutating_observer,
    );
    let _scope = ObserverScope;
    full_collection_precise();
    assert!(cell_generation(parent).is_some(), "the root lost its cell");
    assert!(
        cell_generation(dead).is_none(),
        "premise: a full collection ran and freed an unnamed cell"
    );
    (
        OBSERVER_HITS.with(Cell::get),
        cell_generation(child).is_some(),
    )
}

/// An old array whose layout says "no pointers", holding one pool handle.
unsafe fn pointer_free_array_with_handle() -> usize {
    let (array, slots) = alloc_old_test_array(1);
    *slots = ptr_bits(7);
    layout_init_pointer_free(array.cast());
    assert!(gc_object_yields_no_child_slots(header_from_user_ptr(
        array.cast()
    )));
    array as usize
}

/// A pointer-free payload has no heap edge, so the mark may skip it, unless a
/// handle observer is active: then its numeric words can name native handles.
/// The tag of the edge that reaches the array proves nothing about its class.
/// Red control: the armed twin below (the gate in `mark_decoded_field_edge`
/// ignored), which loses the cell the observer names.
#[test]
fn a_full_shows_a_pointer_free_arrays_handle_words_to_the_observer() {
    for tag in [ptr_bits as fn(usize) -> u64, string_bits] {
        for ignore_gate in [false, true] {
            isolated(move || unsafe {
                let array = pointer_free_array_with_handle();
                let (parent, fields) = alloc_old_test_object(1);
                *fields = tag(array);
                layout_note_slot(parent as usize, 0, tag(array));
                let _control = ignore_gate.then(mark::zero_slot_skip_sabotage::Guard::arm);
                assert_eq!(
                    observed_full(parent as usize),
                    if ignore_gate { (0, false) } else { (1, true) },
                    "gate ignored: {ignore_gate}"
                );
                assert!(cell_generation(array).is_some());
            });
        }
    }
}

/// Shared shape storage holds keys and scalar attributes, never a handle, so
/// an active observer is not called for it. Red control: return true from
/// `full_trace::object_words_may_name_handles`.
#[test]
fn a_full_does_not_show_shared_scalar_storage_to_the_observer() {
    isolated(|| unsafe {
        let array = crate::array::js_array_alloc_canonical_keys(8, false, false);
        *crate::array::array_elements_ptr(array) = crate::value::INTERNAL_WORD_TAG | 1;
        (*array).length = 1;
        let header = header_from_user_ptr(array.cast());
        assert_ne!((*header).gc_flags & GC_FLAG_SHAPE_SHARED, 0);
        assert!(!crate::gc::full_trace::object_words_may_name_handles(
            header
        ));
        assert_eq!(observed_full(array as usize), (0, false));
    });
}

/// The shared bit means "shape storage" on arrays only. Red control: drop the
/// `gc_type_is_not_array!` term of `full_trace::object_words_may_name_handles`.
#[test]
fn a_full_observes_an_object_that_carries_the_shared_bit() {
    isolated(|| unsafe {
        let (parent, fields) = alloc_old_test_object(1);
        *fields = ptr_bits(7);
        layout_note_slot(parent as usize, 0, ptr_bits(7));
        (*header_from_user_ptr(parent.cast())).gc_flags |= GC_FLAG_SHAPE_SHARED;
        assert_eq!(observed_full(parent as usize), (1, true));
    });
}

/// String words are heap edges, never handles: the observer is not asked and
/// the strings live. Red control: return true from
/// `full_trace::is_pool_handle_word` (the observer rejects any other word).
#[test]
fn a_full_keeps_string_words_and_does_not_show_them_to_the_observer() {
    for shared in [false, true] {
        isolated(move || unsafe {
            let array = if shared {
                let array = crate::array::js_array_alloc_canonical_keys(2, true, false);
                (*array).length = 2;
                array
            } else {
                alloc_old_test_array(2).0
            };
            js_shadow_slot_set(0, ptr_bits(array as usize));
            let kept = [young_leaf(), young_leaf()];
            for (index, &string) in kept.iter().enumerate() {
                let bits = string_bits(string);
                *crate::array::array_elements_ptr(array).add(index) = bits;
                crate::array::note_array_slot(array, index, bits);
                runtime_write_barrier_slot(
                    array as usize,
                    crate::array::array_elements_ptr(array).add(index) as usize,
                    bits,
                );
            }
            assert_eq!(observed_full(array as usize), (0, false));
            for string in kept {
                assert!(cell_generation(string).is_some(), "shared: {shared}");
            }
        });
    }
}
