use super::super::{open_array, with_shape_cache_frame};
use super::*;

fn state() -> (usize, String, bool, usize, usize) {
    (
        STRINGIFY_STACK.with(|s| s.borrow().len()),
        TO_JSON_KEY.with(|key| key.borrow().clone()),
        SUPPRESS_NEXT_TO_JSON.with(|c| c.get()),
        TO_JSON_RESOLVED_FOR.with(|c| c.get()),
        SHAPE_CACHE.with(|c| c.borrow().len()),
    )
}

/// What a walk leaves in the thread-locals when user code interrupts it.
fn write(object: usize, key: &str) {
    open_array(object);
    super::super::set_to_json_key_str(key);
    SUPPRESS_NEXT_TO_JSON.with(|c| c.set(true));
    TO_JSON_RESOLVED_FOR.with(|c| c.set(object));
}

fn is_open(object: usize) -> bool {
    STRINGIFY_STACK.with(|s| s.borrow().contains(&object))
}

/// A nested call starts empty and hands back what it found, also when a throw
/// closes it together with a call of its own.
#[test]
fn each_call_has_its_own_state() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_gc = crate::gc::GcSuppressScope::new();
    let arrays: [usize; 3] = std::array::from_fn(|_| crate::array::js_array_alloc(1) as usize);
    let [outer, inner, innermost] = arrays;
    let depth = stringify_calls_depth();
    assert_eq!(depth, 0);

    stringify_enter();
    write(outer, "outer");
    let found = (1, "outer".to_string(), true, 0, 1);

    stringify_enter();
    assert_eq!(state(), (1, String::new(), false, 0, 2));
    assert!(!is_open(outer), "an object of the caller closes no cycle");
    write(outer, "same object");
    assert!(is_open(outer));
    stringify_exit();
    assert_eq!(state(), found);
    assert!(is_open(outer));

    stringify_enter();
    write(inner, "inner");
    stringify_enter();
    write(innermost, "innermost");
    stringify_calls_restore_depth(1);
    assert_eq!(state(), found);
    assert!(is_open(outer) && !is_open(inner));

    stringify_calls_restore_depth(0);
    let (open, _, suppress, resolved, frames) = state();
    assert_eq!((open, suppress, resolved, frames), (0, false, 0, 1));
    with_shape_cache_frame(|frame| assert!(frame.is_empty()));
}
