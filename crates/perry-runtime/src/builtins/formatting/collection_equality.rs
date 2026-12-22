use crate::object::assert::heap_value_type;

/// Whether each of the `len` members of one collection equals a different
/// member of the other. Comparing two members can run a getter that collects:
/// `left` and `right` are read through their roots, by index, each time.
fn members_match(len: u32, mut equal: impl FnMut(u32, u32) -> bool) -> bool {
    let mut matched = vec![false; len as usize];
    (0..len).all(|left_index| {
        let found = (0..len)
            .find(|&right_index| !matched[right_index as usize] && equal(left_index, right_index));
        if let Some(right_index) = found {
            matched[right_index as usize] = true;
        }
        found.is_some()
    })
}

fn deep_strict_map_equal(
    left: *const crate::map::MapHeader,
    right: *const crate::map::MapHeader,
    depth: usize,
    skip_prototype: bool,
) -> bool {
    let len = crate::map::js_map_size(left);
    if len != crate::map::js_map_size(right) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let left = scope.root_raw_const_ptr(left);
    let right = scope.root_raw_const_ptr(right);
    let equal = |read: extern "C" fn(*const crate::map::MapHeader, u32) -> f64, l, r| {
        super::js_util_deep_strict_equal_bool(
            left.with_const_ptr(|map| read(map, l)),
            right.with_const_ptr(|map| read(map, r)),
            depth + 1,
            skip_prototype,
        )
    };
    members_match(len, |l, r| {
        equal(crate::map::js_map_entry_key_at, l, r)
            && equal(crate::map::js_map_entry_value_at, l, r)
    })
}

fn deep_strict_set_equal(
    left: *const crate::set::SetHeader,
    right: *const crate::set::SetHeader,
    depth: usize,
    skip_prototype: bool,
) -> bool {
    let len = crate::set::js_set_size(left);
    if len != crate::set::js_set_size(right) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let left = scope.root_raw_const_ptr(left);
    let right = scope.root_raw_const_ptr(right);
    members_match(len, |l, r| {
        super::js_util_deep_strict_equal_bool(
            left.with_const_ptr(|set| crate::set::js_set_value_at(set, l)),
            right.with_const_ptr(|set| crate::set::js_set_value_at(set, r)),
            depth + 1,
            skip_prototype,
        )
    })
}

pub(super) fn deep_strict_collection_equal(
    left: f64,
    right: f64,
    depth: usize,
    skip_prototype: bool,
) -> Option<bool> {
    let left_heap = heap_value_type(left);
    let right_heap = heap_value_type(right);
    match (left_heap, right_heap) {
        (Some((left_ptr, crate::gc::GC_TYPE_MAP)), Some((right_ptr, crate::gc::GC_TYPE_MAP))) => {
            Some(deep_strict_map_equal(
                left_ptr as *const crate::map::MapHeader,
                right_ptr as *const crate::map::MapHeader,
                depth,
                skip_prototype,
            ))
        }
        (Some((left_ptr, crate::gc::GC_TYPE_SET)), Some((right_ptr, crate::gc::GC_TYPE_SET))) => {
            Some(deep_strict_set_equal(
                left_ptr as *const crate::set::SetHeader,
                right_ptr as *const crate::set::SetHeader,
                depth,
                skip_prototype,
            ))
        }
        (Some((_, crate::gc::GC_TYPE_MAP | crate::gc::GC_TYPE_SET)), _)
        | (_, Some((_, crate::gc::GC_TYPE_MAP | crate::gc::GC_TYPE_SET))) => Some(false),
        _ => None,
    }
}
