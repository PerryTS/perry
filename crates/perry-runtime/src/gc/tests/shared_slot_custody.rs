//! Shared descriptor words have one remembering authority: their root scanner.
//! Ordinary external buffers still need their individual owner's descriptor.

use super::super::*;
use super::support::*;
use crate::codegen_abi::LayoutWord;
use crate::object::shapes;

const SIBLINGS: usize = 4096;

/// Old carriers of one YOUNG keys array. Numeric fields make the shared word
/// the only tracking edge, so per-parent pollution cannot hide in other work.
unsafe fn old_siblings(count: usize) -> (*mut crate::ArrayHeader, Vec<*mut GcHeader>, u32) {
    let keys = crate::array::js_array_alloc(2);
    js_shadow_slot_set(1, ptr_bits(keys as usize));
    for name in ["shared_slot_first_key", "shared_slot_second_key"] {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let keys = (js_shadow_slot_get(1) & POINTER_MASK) as *mut crate::ArrayHeader;
        let next = crate::array::js_array_push(keys, crate::JSValue::string_ptr(key));
        js_shadow_slot_set(1, ptr_bits(next as usize));
    }
    let keys = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::ArrayHeader;
    assert!(crate::arena::pointer_in_nursery(keys as usize));
    let id = shapes::shape_descriptor_ensure(keys, 2, 2).expect("published shape");
    let (root, elements) = alloc_old_test_array(count as u32);
    js_shadow_slot_set(0, ptr_bits(root as usize));
    let mut headers = Vec::new();
    for i in 0..count {
        let (obj, fields) = alloc_old_test_object(2);
        shapes::stamp_object_shape_id_with_carrier_note(obj, id);
        *fields = (i as f64).to_bits();
        *fields.add(1) = 17.0f64.to_bits();
        *elements.add(i) = ptr_bits(obj as usize);
        layout_note_slot(root as usize, i, *elements.add(i));
        headers.push(header_from_user_ptr(obj.cast()));
    }
    js_shadow_slot_set(1, crate::value::TAG_UNDEFINED);
    assert!(
        shapes::test_descriptor_for_retained_word(id)
            .unwrap()
            .old_carrier
    );
    (root, headers, id.0)
}

#[test]
fn full_mark_does_not_remember_one_shared_keys_word_for_every_carrier() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    unsafe {
        let (_, headers, id) = old_siblings(SIBLINGS);
        let keys = shapes::test_descriptor_for_retained_word(LayoutWord(id))
            .unwrap()
            .keys;
        let keys_slot = shapes::test_descriptor_for_retained_word(LayoutWord(id))
            .unwrap()
            .keys_slot()
            .unwrap();
        let mut shared_words = 0;
        let mut sticky = StickyRememberedSet::default();
        let valid = build_valid_pointer_set();
        let mut worklist = Vec::new();
        for header in headers {
            visit_gc_rewrite_slots::<{ cfg!(test) }>(header, |slot| {
                if slot.slot == keys_slot {
                    shared_words += 1;
                }
            });
            mark::trace_heap_rewrite_slots_remembering::<{ cfg!(test) }>(
                &mark::TraceFacts::read(),
                header,
                &valid,
                &mut worklist,
                Some(&mut sticky),
            );
        }
        assert_eq!(
            shared_words, SIBLINGS,
            "every receiver reaches exactly the same word"
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(keys as *const u8)) & GC_FLAG_MARKED,
            0,
            "custody must not suppress tracing the shared edge"
        );
        assert!(
            sticky.external_pages.is_empty(),
            "the shared keys word acquired {} redundant parent entries",
            sticky.external_pages.len()
        );
        assert!(sticky.old_slots == 0, "numeric fields need no remembering");
        clear_marks();
        clear_mark_seeds();
    }
}
