use super::*;

#[test]
fn shift_queue_drain_keeps_survivors_at_their_original_addresses() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let arr = js_array_alloc(10_000);
    for i in 0..10_000 {
        assert_eq!(js_array_push_f64(arr, i as f64), arr);
    }
    let original = unsafe { array_elements_ptr(arr) };
    for i in 0..10_000 {
        assert_eq!(js_array_shift_f64(arr), i as f64);
        unsafe {
            assert_eq!(*original.add(i), crate::value::TAG_HOLE);
            if i < 9_999 {
                assert_eq!(array_elements_ptr(arr), original.add(i + 1));
                assert_eq!(js_array_get_f64(arr, 0), (i + 1) as f64);
            }
        }
    }
    assert_eq!(js_array_length(arr), 0);
    assert_eq!(
        js_array_shift_f64(arr).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    unsafe {
        assert_eq!(array_elements_ptr(arr), original);
        assert_eq!((*arr).capacity, 10_000);
    }
    assert_eq!(js_array_push_f64(arr, 42.0), arr);
    assert_eq!(js_array_pop_f64(arr), 42.0);
}

#[test]
fn shift_queue_aliases_growth_holes_and_refill() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let alias = js_array_alloc(16);
    let mut arr = alias;
    for cycle in 0..5 {
        for i in 0..16 {
            arr = js_array_push_f64(arr, (cycle * 16 + i) as f64);
        }
        for i in 0..8 {
            assert_eq!(js_array_shift_f64(alias), (cycle * 16 + i) as f64);
        }
        for i in 16..80 {
            arr = js_array_push_f64(arr, (cycle * 16 + i) as f64);
        }
        assert_eq!(clean_arr_ptr_mut(alias), arr);
        for i in 8..80 {
            assert_eq!(js_array_get_f64(alias, i - 8), (cycle * 16 + i) as f64);
        }
        while js_array_length(alias) > 0 {
            js_array_shift_f64(alias);
        }
    }
    arr = js_array_push_f64(arr, 1.0);
    arr = js_array_push_f64(arr, 2.0);
    arr = js_array_push_f64(arr, 3.0);
    assert_eq!(js_array_delete(arr, 1), 1);
    assert_eq!(js_array_shift_f64(arr), 1.0);
    assert_eq!(
        js_array_shift_f64(arr).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert_eq!(js_array_shift_f64(arr), 3.0);
}

#[test]
fn shift_queue_shared_mutators_use_the_logical_start() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let mut arr = js_array_alloc(16);
    for i in 0..6 {
        arr = js_array_push_f64(arr, i as f64);
    }
    assert_eq!(js_array_shift_f64(arr), 0.0);
    assert_eq!(js_array_shift_f64(arr), 1.0);
    arr = js_array_unshift_f64(arr, 9.0);
    assert_eq!(js_array_shift_f64(arr), 9.0);
    assert_eq!(js_array_pop_f64(arr), 5.0);
    assert_eq!(js_array_get_f64(arr, 0), 2.0);
    js_array_set_length(arr, 1.0);
    assert_eq!(js_array_get_f64(arr, 0), 2.0);
    js_array_set_length(arr, 3.0);
    assert_eq!(
        js_array_get_f64(arr, 1).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert_eq!(
        js_array_get_f64(arr, 2).to_bits(),
        crate::value::TAG_UNDEFINED
    );
}

/// Pushes and shifts a queue that always holds three elements, and returns the
/// arrays it went through.
fn walk_queue(push: impl Fn(*mut ArrayHeader, f64) -> *mut ArrayHeader) -> usize {
    let mut arr = js_array_alloc(16);
    for i in 0..3 {
        arr = push(arr, f64::from(i));
    }
    let mut arrays = 1;
    for i in 3..5_000 {
        let next = push(arr, f64::from(i));
        arrays += usize::from(next != arr);
        arr = next;
        assert_eq!(js_array_shift_f64(arr), f64::from(i - 3));
        assert_eq!(js_array_length(arr), 3);
        for at in 0..3 {
            assert_eq!(js_array_get_f64(arr, at), f64::from(i - 2) + f64::from(at));
        }
    }
    arrays
}

#[test]
fn a_queue_that_never_empties_keeps_its_array() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    assert_eq!(walk_queue(js_array_queue_push), 1);
    // The control: the same walk with an ordinary push leaves stubs behind.
    assert!(walk_queue(|arr, value| js_array_push_f64(arr, value)) > 100);
}

#[test]
fn queue_push_moves_objects_and_grows_when_the_front_is_short() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut arr = js_array_alloc(16);
    let queue = scope.root_raw_mut_ptr(arr);
    let text = |i: u32| format!("a chunk of the queue {i}");
    let push = |i: u32| {
        let text = text(i);
        let chunk = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        let chunk = crate::value::js_nanbox_string(chunk as i64);
        let arr = js_array_queue_push(queue.get_raw_mut_ptr(), chunk);
        queue.set_raw_mut_ptr(arr);
        arr
    };
    let (mut pushed, mut taken) = (0, 0);
    // Two in, one out grows the queue; one in, one out walks it.
    for step in 0..600 {
        for _ in 0..=u32::from(step < 100) {
            push(pushed);
            pushed += 1;
        }
        if step % 97 == 0 {
            crate::gc::gc_collect_minor();
        }
        arr = queue.get_raw_mut_ptr();
        let first = scope.root_nanbox_f64(js_array_shift_f64(arr));
        assert_eq!(
            crate::value::boxed_text::get_string_content(first.get_nanbox_f64()),
            text(taken)
        );
        taken += 1;
        assert_eq!(js_array_length(queue.get_raw_mut_ptr()), pushed - taken);
    }
}
