use super::*;

pub(super) fn assert_whole_heap_kinds() -> usize {
    let mut checked = 0;
    let mut inspect = |header: *mut GcHeader| unsafe {
        if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
            return;
        }
        let user = header.cast::<u8>().add(GC_HEADER_SIZE);
        let range = match (*header).obj_type {
            GC_TYPE_ARRAY => crate::array::gc_element_slot_range(user.cast()),
            GC_TYPE_CLOSURE => crate::closure::gc_capture_slot_range(user.cast()),
            _ => return,
        };
        let Some(range) = range else {
            return;
        };
        checked += 1;
        let flags = (*header)._reserved;
        for i in 0..range.slot_count() {
            let bits = *range.slot(i);
            let pointer = layout_pointer_bearing_bits(bits);
            if flags & GC_LAYOUT_STATE_MASK == GC_LAYOUT_POINTER_FREE {
                // RAW_F64's contract gives meaning to untagged bits, including
                // subnormal doubles whose bits happen to be a live address.
                let raw_number = (*header).obj_type == GC_TYPE_ARRAY
                    && flags & (GC_ARRAY_RAW_F64_LAYOUT | GC_ARRAY_RAW_F64_HOLES) != 0
                    && bits >> 48 < 0x7FF8;
                assert!(
                    !pointer || raw_number,
                    "NUMBERS owner {user:p}, slot {i}, bits={bits:#x}"
                );
            }
            if flags & GC_LAYOUT_STATE_MASK == GC_LAYOUT_SIDE_MASK
                && flags & GC_LAYOUT_ALL_POINTERS != 0
            {
                assert!(pointer, "POINTERS owner {user:p}, slot {i}, bits={bits:#x}");
            }
        }
    };
    crate::arena::arena_walk_objects(|header| inspect(header.cast()));
    crate::arena::old_arena_walk_objects(|header| inspect(header.cast()));
    MALLOC_STATE.with(|state| {
        for &header in &state.borrow().objects {
            inspect(header);
        }
    });
    checked
}
