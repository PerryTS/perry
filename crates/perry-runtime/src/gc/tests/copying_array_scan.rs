//! R-SLOT-LOOP (MINORCOST4): the copying drain scans a plain array with its
//! own straight loop (`gc/copying_array_scan.rs`) instead of the generic
//! walk's per-slot closure.
//!
//! Pinned by collections and what they leave in the heap: a young array's
//! young children are all evacuated and rewritten through the loop; an array
//! the minor PROMOTES keeps its young child remembered (the next minor finds
//! it through the sticky set), and a raw nursery word the copier rejects in
//! such an array is still remembered for the coverage walk (#11353). Each has
//! a sabotaged twin that must fail: the loop dropping the last element (the
//! generic-walk cross-check refuses it), and the loop forgetting the parent's
//! remembering fact (the drain's promoted-parent coverage check or the old-to-young
//! verifier refuses it).

use super::super::copying_array_scan::sabotage;
use super::super::*;
use super::support::*;

const CHILDREN: usize = 40;

fn string_bytes(addr: usize) -> Vec<u8> {
    unsafe {
        let s = addr as *const crate::StringHeader;
        std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize).to_vec()
    }
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

unsafe fn element(arr: usize, index: usize) -> u64 {
    *crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader).add(index)
}

/// A rooted young array of `CHILDREN` young strings, one minor. Returns how
/// many arrays the loop scanned and whether every element now names a moved
/// copy with the original bytes. `Err` is the collection thread's panic.
fn young_array_minor(drop_last: bool) -> Result<(u32, bool), String> {
    crate::test_support::thread_outcome(drop_last, move || {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let mut arr = crate::array::js_array_alloc(CHILDREN as u32);
        let mut children = Vec::new();
        for _ in 0..CHILDREN {
            let child = young_leaf();
            children.push((child, string_bytes(child)));
            arr = crate::array::js_array_push_f64(arr, f64::from_bits(ptr_bits(child)));
        }
        js_shadow_slot_set(0, ptr_bits(arr as usize));
        assert!(
            crate::arena::pointer_in_nursery(arr as usize)
                && children
                    .iter()
                    .all(|(c, _)| crate::arena::pointer_in_nursery(*c)),
            "premise: a young array of young children"
        );
        let before = sabotage::scans();
        {
            let _sabotage = drop_last.then(sabotage::DropLastElement::arm);
            let _ = gc_collect_minor();
        }
        let scans = sabotage::scans() - before;
        let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        assert_ne!(after, arr as usize, "premise: the rooted array moved");
        let all_moved = children.iter().enumerate().all(|(i, (old, bytes))| {
            let word = unsafe { element(after, i) };
            let addr = (word & POINTER_MASK) as usize;
            // Checked before any read through `word`: a stale word names from-space.
            addr != *old && string_bytes(addr) == *bytes
        });
        (scans, all_moved)
    })
    .map_err(panic_message)
}

#[test]
fn a_young_arrays_children_are_evacuated_through_the_slot_loop() {
    let (scans, all_moved) = young_array_minor(false).expect("minor must not panic");
    assert!(
        scans >= 1,
        "premise: the plain-array loop scanned the array"
    );
    assert!(
        all_moved,
        "every young child must be evacuated and its element rewritten"
    );
}

#[test]
fn sabotaged_loop_dropping_the_last_element_is_refused_by_the_generic_walk_check() {
    let outcome = young_array_minor(true);
    assert!(
        matches!(&outcome, Err(message) if message.contains("copying_array_scan")),
        "with the last element dropped, the generic-walk cross-check must refuse the plan; \
         got {outcome:?}"
    );
}

/// What the promoted array holds besides the anchor child it was born with.
#[derive(Clone, Copy)]
enum Second {
    /// A young string: the edge must be remembered and found by the next minor.
    YoungChild,
    /// #11353: a raw word inside a registered nursery range that names no
    /// object (it is preceded by a zero word, not a GC header). The copier
    /// rejects it; the coverage walk's `decode_heap_addr` does not.
    RejectedRawWord,
}

/// An array that survives one minor, then gains `second`, then is PROMOTED by
/// the next minor while that child stays young (promotion age 2). The array is
/// scanned by the loop as a fresh old copy, so its remembering fact is
/// `Always`. Returns whether the third minor still found the young child (for
/// `YoungChild`) or left the raw word as it was (for `RejectedRawWord`).
fn promoted_array_edge(second: Second, forget_remembering: bool) -> Result<bool, String> {
    crate::test_support::thread_outcome(forget_remembering, move || {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _tenuring = crate::gc::tenuring::set_survivals_for_test(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let arr = crate::array::js_array_alloc(4);
        let arr = crate::array::js_array_push_f64(arr, f64::from_bits(ptr_bits(young_leaf())));
        js_shadow_slot_set(0, ptr_bits(arr as usize));
        let _ = gc_collect_minor();
        let arr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        assert!(
            crate::arena::pointer_in_nursery(arr),
            "premise: one survival keeps the array young"
        );
        let (word, expected) = match second {
            Second::YoungChild => {
                let child = young_leaf();
                (ptr_bits(child), Some(string_bytes(child)))
            }
            Second::RejectedRawWord => {
                let (young, fields) = unsafe { alloc_nursery_test_object(2) };
                js_shadow_slot_set(1, ptr_bits(young as usize));
                unsafe {
                    *fields = 0;
                    *fields.add(1) = 0;
                }
                (unsafe { fields.add(1) } as u64, None)
            }
        };
        let pushed = crate::array::js_array_push_f64(
            arr as *mut crate::array::ArrayHeader,
            f64::from_bits(word),
        );
        assert_eq!(pushed as usize, arr, "premise: the push fits the capacity");
        assert_ne!(
            unsafe { (*header_from_user_ptr(arr as *const u8))._reserved }
                & crate::gc::GC_LAYOUT_STATE_MASK,
            crate::gc::GC_LAYOUT_POINTER_FREE,
            "premise: the array's elements are scanned"
        );
        let before = sabotage::scans();
        {
            let _sabotage = forget_remembering.then(sabotage::ForgetRemembering::arm);
            let _ = gc_collect_minor();
        }
        assert!(
            sabotage::scans() > before,
            "premise: the loop scanned arrays"
        );
        let arr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let first = unsafe { element(arr, 1) };
        assert!(
            crate::arena::pointer_in_old_gen(arr),
            "premise: the second minor promoted the array"
        );
        match expected {
            Some(bytes) => {
                let first_addr = (first & POINTER_MASK) as usize;
                assert!(
                    crate::arena::pointer_in_nursery(first_addr)
                        && string_bytes(first_addr) == bytes,
                    "premise: the child was copied within the nursery"
                );
                let _ = gc_collect_minor();
                let second_word = unsafe { element(arr, 1) };
                let addr = (second_word & POINTER_MASK) as usize;
                addr != first_addr && string_bytes(addr) == bytes
            }
            None => {
                let _ = gc_collect_minor();
                first == word && unsafe { element(arr, 1) } == word
            }
        }
    })
    .map_err(panic_message)
}

#[test]
fn an_array_promoted_by_the_minor_remembers_its_young_child() {
    assert_eq!(
        promoted_array_edge(Second::YoungChild, false),
        Ok(true),
        "the third minor must find and move the child through the remembered edge"
    );
}

#[test]
fn a_rejected_raw_word_in_a_promoted_array_is_still_remembered() {
    assert_eq!(
        promoted_array_edge(Second::RejectedRawWord, false),
        Ok(true),
        "the raw word is not a reference: nothing rewrites it, and the coverage walk agrees"
    );
}

#[test]
fn sabotaged_loop_forgetting_remembering_is_refused_by_a_post_minor_check() {
    for second in [Second::YoungChild, Second::RejectedRawWord] {
        let outcome = promoted_array_edge(second, true);
        assert!(
            matches!(&outcome, Err(message)
                if message.contains("old-young-edge-verifier failed")
                    || message.contains("promoted parents unremembered")),
            "with the array's remembering fact forgotten, a post-minor check (the drain's \
             promoted-parent coverage or the old-to-young verifier) must report the \
             unremembered slot; got {outcome:?}"
        );
    }
}
