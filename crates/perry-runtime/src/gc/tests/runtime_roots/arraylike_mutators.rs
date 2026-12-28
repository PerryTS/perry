//! #15159: the generic `Array.prototype` mutators over a plain-object
//! receiver keep it rooted across its `length` getter. The getter runs a
//! copying minor, so a mutator that keeps the pre-call receiver writes into
//! retired from-space and the relocated object never sees the mutation.

use super::*;
use crate::closure::ClosureHeader;

extern "C" fn collecting_length(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    2.0
}

extern "C" fn accept_length(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn index(recv: u64, k: usize) -> f64 {
    crate::object::js_object_get_index_polymorphic(recv as i64, k as f64)
}

const HOLE: u64 = crate::value::TAG_UNDEFINED;

/// Defines a configurable accessor `name` on `receiver` with `getter` and an
/// accepting setter; `@@isConcatSpreadable` names the well-known symbol.
fn define_accessor(
    receiver: &crate::gc::RuntimeHandle<'_>,
    name: &[u8],
    getter: *mut ClosureHeader,
) {
    let scope = RuntimeHandleScope::new();
    let getter = scope.root_raw_mut_ptr(getter);
    let setter = crate::closure::js_closure_alloc(crate::fn_info!(accept_length, 1), 0);
    getter.with_mut_ptr(|getter| define_accessor_with_setter(receiver, name, getter, setter));
}

/// [`define_accessor`] with a caller-supplied `setter`.
fn define_accessor_with_setter(
    receiver: &crate::gc::RuntimeHandle<'_>,
    name: &[u8],
    getter: *mut ClosureHeader,
    setter: *mut ClosureHeader,
) {
    let scope = RuntimeHandleScope::new();
    let getter = scope.root_raw_mut_ptr(getter);
    let setter = scope.root_raw_mut_ptr(setter);
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    for (field, value) in [
        (&b"get"[..], Some(&getter)),
        (b"set", Some(&setter)),
        (b"configurable", None),
    ] {
        let key = crate::js_string_from_bytes(field.as_ptr(), field.len() as u32);
        let bits = match value {
            Some(function) => {
                function.with_const_ptr(|func: *const ClosureHeader| ptr_bits(func as usize))
            }
            None => crate::value::TAG_TRUE,
        };
        descriptor.with_mut_ptr(|desc| {
            crate::object::js_object_set_field_by_name(desc, key, f64::from_bits(bits));
        });
    }
    let key = match name {
        b"@@isConcatSpreadable" => {
            ptr_bits(crate::symbol::well_known_symbol("isConcatSpreadable") as usize)
        }
        _ => string_bits(crate::js_string_from_bytes(name.as_ptr(), name.len() as u32) as usize),
    };
    descriptor.with_const_ptr(|desc: *const u8| {
        crate::object::js_object_define_property(
            receiver.get_nanbox_f64(),
            f64::from_bits(key),
            f64::from_bits(ptr_bits(desc as usize)),
        );
    });
}

extern "C" fn collecting_index(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    7.0
}

/// `[first, <hole>, last, last]` whose own prototype carries a collecting
/// index-1 getter returning 7. The getter sits on the array's own prototype,
/// not `Array.prototype`, so these tests do not touch state shared with the
/// tests running beside them.
fn holey_array_with_collecting_hole<'s>(
    scope: &'s RuntimeHandleScope,
    first: &crate::gc::RuntimeHandle<'_>,
    last: &crate::gc::RuntimeHandle<'_>,
) -> crate::gc::RuntimeHandle<'s> {
    // Spare capacity: a test may grow the array in place by one element.
    let source = scope.root_raw_mut_ptr(crate::array::js_array_alloc(8));
    for value in [first, last, last, last] {
        let grown = source.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| {
            crate::array::js_array_push_f64(arr, value.get_nanbox_f64())
        });
        source.set_raw_mut_ptr(grown);
    }
    source.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| unsafe {
        let slots = crate::array::array_elements_ptr(arr as *const _) as *mut u64;
        slots.add(1).write(crate::value::TAG_HOLE);
        crate::array::rebuild_array_layout_exact(arr);
    });
    let proto = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    define_accessor(
        &proto,
        b"1",
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
    );
    crate::object::js_object_set_prototype_of(array_value(&source), proto.get_nanbox_f64());
    source
}

/// The live array held by a raw-pointer `handle`, as a JS value.
fn array_value(handle: &crate::gc::RuntimeHandle<'_>) -> f64 {
    f64::from_bits(ptr_bits(handle.get_raw_mut_ptr::<u8>() as usize))
}

/// Asserts `result` is `[first, 7, last, last]` at the live addresses.
fn assert_filled_hole(
    kind: &str,
    result: &crate::gc::RuntimeHandle<'_>,
    first: &crate::gc::RuntimeHandle<'_>,
    last: &crate::gc::RuntimeHandle<'_>,
) {
    assert_eq!(
        index(result.get_nanbox_u64(), 0).to_bits(),
        first.get_nanbox_u64(),
        "{kind}: index 0 must be the live element"
    );
    assert_eq!(
        index(result.get_nanbox_u64(), 1),
        7.0,
        "{kind}: the hole must read the inherited getter"
    );
    for k in [2, 3] {
        assert_eq!(
            index(result.get_nanbox_u64(), k).to_bits(),
            last.get_nanbox_u64(),
            "{kind}: index {k} must be the live element"
        );
    }
}

thread_local! {
    static SET_VALUE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A setter that records the value it was handed.
extern "C" fn recording_setter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    SET_VALUE.with(|slot| slot.set(value.to_bits()));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// A setter that runs a copying minor.
extern "C" fn collecting_setter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    gc_collect_minor();
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `valueOf` that runs a copying minor and answers 1.
extern "C" fn collecting_one(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    gc_collect_minor();
    1.0
}

thread_local! {
    static GROW_TARGET: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `valueOf` that appends `undefined` to the array in [`GROW_TARGET`] (in
/// place: the array has spare capacity) and answers 2.
extern "C" fn growing_two(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let arr = GROW_TARGET.with(|slot| slot.get()) as *mut crate::array::ArrayHeader;
    let grown = crate::array::js_array_push_f64(arr, f64::from_bits(crate::value::TAG_UNDEFINED));
    assert_eq!(grown, arr, "the push must not move the array");
    2.0
}

/// A plain object whose own `valueOf` is `method`: an index operand whose
/// ToNumber runs it.
fn number_operand<'s>(
    scope: &'s RuntimeHandleScope,
    method: *const crate::closure::JsFunctionInfo,
) -> crate::gc::RuntimeHandle<'s> {
    let operand = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    let function = scope.root_nanbox_u64(ptr_bits(
        crate::closure::js_closure_alloc(method, 0) as usize
    ));
    let key = crate::string::canonical_key(b"valueOf");
    assert!(crate::proxy::create_data_property(
        operand.get_nanbox_f64(),
        crate::value::js_nanbox_string(key as i64),
        function.get_nanbox_f64(),
    ));
    operand
}

/// A plain dense array of `values`, with spare capacity.
fn plain_array<'s>(
    scope: &'s RuntimeHandleScope,
    values: &[&crate::gc::RuntimeHandle<'_>],
) -> crate::gc::RuntimeHandle<'s> {
    let source = scope.root_raw_mut_ptr(crate::array::js_array_alloc(8));
    for value in values {
        let grown = source.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| {
            crate::array::js_array_push_f64(arr, value.get_nanbox_f64())
        });
        source.set_raw_mut_ptr(grown);
    }
    source
}

/// The collecting test window: a copying nursery, no automatic triggers,
/// forced evacuation and poisoned from-space. The realm intrinsics the
/// methods birth lazily inside the window are rewritten by the production
/// scanner set, as after program start.
struct CollectingWindow {
    _guard: CopyingNurseryTestGuard,
    _triggers: GcTriggerThresholdTestGuard,
    _evacuation: ForcedEvacuationTestGuard,
}

impl CollectingWindow {
    fn open() -> Self {
        let window = Self {
            _guard: CopyingNurseryTestGuard::new(0),
            _triggers: GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
            _evacuation: ForcedEvacuationTestGuard::on(),
        };
        crate::gc::gc_init();
        window
    }
}
