//! The store helpers that take a receiver of any kind record an old receiver's
//! young value themselves; compiled code adds no barrier after the call.
use super::support::*;
use crate::gc::*;
use crate::typed_feedback::{
    js_typed_feedback_array_index_set_fallback_boxed, js_typed_feedback_array_set_index_or_string,
    js_typed_feedback_array_set_string_key, js_typed_feedback_object_set_index_polymorphic,
};

fn receiver() -> f64 {
    f64::from_bits(js_shadow_slot_get(0))
}

fn atom(text: &str) -> *mut crate::StringHeader {
    unsafe {
        crate::string::property_atom(crate::string::js_string_from_bytes(
            text.as_ptr(),
            text.len() as u32,
        )) as *mut _
    }
}

fn atom_value(text: &str) -> f64 {
    crate::value::js_nanbox_string(atom(text) as i64)
}

type Store = fn(f64, &str, f64);

fn payload(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize
}

fn read(key: &str) -> usize {
    let value = crate::value::js_dyn_index_get(receiver(), atom_value(key));
    payload(value.to_bits())
}

/// Stores a young string into the old receiver and collects. The slot must
/// name the moved string. Collects on until the string is old, so that no
/// record of this store covers the next one.
fn young_value_survives(key: &str, store: Store, placed: &dyn Fn(usize) -> bool) -> bool {
    let child = young_leaf();
    let text = crate::string::string_as_str(child as *const _).into_owned();
    store(receiver(), key, f64::from_bits(string_bits(child)));
    assert!(
        !holders(child).is_empty() && placed(child),
        "{key}: the store went to the old container"
    );
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    // The page heap ages a cell in place: the value is where it was, and the
    // young collection reached it only through the old container's record.
    if read(key) != child || !collection_reached(child) {
        return false;
    }
    unsafe { assert_string_bytes(read(key) as *const _, text.as_bytes()) };
    for _ in 0..16 {
        if crate::arena::pointer_in_old_gen(read(key)) {
            return true;
        }
        let _ = collect_minor_trace(GcTriggerKind::Direct);
    }
    panic!("{key}: the value did not become old");
}

const STRING_KEY: Store = |r, k, v| js_typed_feedback_array_set_string_key(0, r, atom(k), v);
const ANY_KEY: Store = |r, k, v| {
    js_typed_feedback_array_set_index_or_string(0, r, atom_value(k), v, 0);
};
const NAMED: [(&str, Store); 2] = [("seed0", STRING_KEY), ("seed1", ANY_KEY)];
const INDEXED: [(&str, Store); 4] = [
    ("1", STRING_KEY),
    ("2", |r, k, v| {
        js_typed_feedback_array_set_index_or_string(0, r, k.parse().unwrap(), v, 0);
    }),
    ("3", |r, k, v| {
        js_typed_feedback_object_set_index_polymorphic(0, r, k.parse().unwrap(), v)
    }),
    ("4", |r, k, v| {
        js_typed_feedback_array_index_set_fallback_boxed(0, r, k.parse().unwrap(), v, 0);
    }),
];

/// The arena cells one of whose words is the string `value`.
fn holders(value: usize) -> Vec<usize> {
    let mut found = Vec::new();
    crate::arena::arena_walk_objects(|header| unsafe {
        let words = (*(header as *const GcHeader)).size as usize / 8;
        let cell = header as *const u64;
        if (GC_HEADER_SIZE / 8..words).any(|i| *cell.add(i) == string_bits(value)) {
            found.push(header as usize + GC_HEADER_SIZE);
        }
    });
    found
}

fn all_old(cells: &[usize]) -> bool {
    !cells.is_empty() && cells.iter().all(|c| crate::arena::pointer_in_old_gen(*c))
}

/// Gives `address` its named properties (and elements), collects until the
/// cells that hold them are old, then overwrites each through a helper: an
/// old container receives a young value. New keys follow, more than any
/// receiver has room for.
fn young_values_survive(address: usize, indices: bool) {
    js_shadow_slot_set(0, ptr_bits(address));
    let indexed: &[(&str, Store)] = if indices { &INDEXED } else { &[] };
    let stores = || NAMED.iter().chain(indexed);
    for (key, _) in stores() {
        STRING_KEY(receiver(), key, f64::from_bits(string_bits(young_leaf())));
    }
    for _ in 0..16 {
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        if stores().all(|(key, _)| all_old(&[read(key)]) && all_old(&holders(read(key)))) {
            break;
        }
    }
    assert!(all_old(&[payload(js_shadow_slot_get(0))]));
    let mut lost: Vec<String> = Vec::new();
    for (key, store) in stores() {
        let containers = holders(read(key));
        assert!(all_old(&containers), "{key}: its container is old");
        let old_container = |child: usize| holders(child).iter().all(|c| containers.contains(c));
        if !young_value_survives(key, *store, &old_container) {
            lost.push((*key).to_string());
        }
    }
    for i in 0..24 {
        for (name, store) in [("string", STRING_KEY), ("any", ANY_KEY)] {
            let key = format!("{name}{i}");
            if !young_value_survives(&key, store, &|_| true) {
                lost.push(key);
            }
        }
    }
    assert!(lost.is_empty(), "values lost: {lost:?}");
}

fn with_guards(run: impl FnOnce()) {
    let _guard = CopyingNurseryTestGuard::new(1);
    // The stack must not name the young value: only the old container does.
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    clear_marks();
    run();
}

#[test]
fn an_old_array_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| {
        let mut arr = crate::array::js_array_alloc(8);
        for i in 0..8 {
            arr = crate::array::js_array_push_f64(arr, f64::from(i));
        }
        young_values_survive(arr as usize, true);
    });
}

#[test]
fn an_old_object_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| young_values_survive(crate::object::js_object_alloc_plain(0) as usize, true));
}

/// More keys than the object's layout takes: its entries are in its
/// overflow table.
#[test]
fn an_old_overflow_table_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| {
        js_shadow_slot_set(
            0,
            ptr_bits(crate::object::js_object_alloc_plain(0) as usize),
        );
        for i in 0..1100 {
            STRING_KEY(receiver(), &format!("filler{i}"), f64::from(i));
        }
        let object = payload(js_shadow_slot_get(0));
        assert!(unsafe { crate::object::overflow::has_overflow(object as *const _) });
        young_values_survive(object, true);
    });
}

#[test]
fn an_old_map_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| young_values_survive(crate::map::js_map_alloc(4) as usize, true));
}

#[test]
fn an_old_byte_buffer_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| young_values_survive(crate::buffer::js_buffer_alloc(4, 0) as usize, false));
}

#[test]
fn an_old_class_instance_keeps_young_values_stored_through_the_helpers() {
    const CLASS: u32 = 0x5a21;
    with_guards(|| {
        unsafe { crate::object::js_register_class_id(CLASS) };
        let keys = b"x\0y\0";
        let instance = crate::object::js_object_alloc_class_with_keys(
            CLASS,
            0,
            2,
            keys.as_ptr(),
            keys.len() as u32,
        );
        young_values_survive(instance as usize, true);
    });
}

#[test]
fn an_old_function_keeps_young_values_stored_through_the_helpers() {
    extern "C" fn body(_: *const crate::closure::ClosureHeader, _: perry_abi::JsThis) -> f64 {
        0.0
    }
    with_guards(|| {
        let function = crate::closure::js_closure_alloc(crate::fn_info!(body, 0), 0);
        young_values_survive(function as usize, true);
    });
}

#[test]
fn an_old_error_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| young_values_survive(crate::error::js_error_new() as usize, true));
}

#[test]
fn an_old_set_keeps_young_values_stored_through_the_helpers() {
    with_guards(|| young_values_survive(crate::set::js_set_alloc(4) as usize, true));
}
