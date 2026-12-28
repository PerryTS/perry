//! Iterator helper locals must follow nursery relocation inside next/callbacks.
use super::*;
use crate::closure::{ClosureHeader, JsThis};
use crate::object::ObjectHeader;
use crate::value::{JSValue, TAG_UNDEFINED};

thread_local! {
    static COPIED: Cell<usize> = const { Cell::new(0) };
    static ORDER: Cell<u64> = const { Cell::new(0) };
}

fn record(event: u64) {
    ORDER.with(|order| {
        order.set(
            order
                .get()
                .checked_mul(10)
                .and_then(|value| value.checked_add(event))
                .expect("fixture callback order must fit its bounded sequence"),
        );
    });
}

fn move_nursery() {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert!(
        trace.copying_nursery.eligible,
        "the callback must run a copying minor"
    );
    COPIED.with(|count| count.set(count.get() + trace.copying_nursery.copied_objects));
}

fn prepare() {
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::gc::initialize_runtime_fixture();
    assert!(
        crate::object::iterator_prototype_for_class_id(
            crate::iterator_helpers::ITERATOR_HELPER_CLASS_ID
        )
        .is_some()
    );
    COPIED.with(|count| count.set(0));
    ORDER.with(|order| order.set(0));
}

fn boxed(obj: *mut ObjectHeader) -> f64 {
    crate::value::js_nanbox_pointer(obj as i64)
}

unsafe fn dispatch(value: f64, name: &str, args: &[f64]) -> f64 {
    crate::object::js_native_call_method(
        value,
        name.as_ptr() as *const i8,
        name.len(),
        args.as_ptr(),
        args.len(),
    )
}

unsafe fn result(value: f64) -> (f64, bool) {
    let obj = crate::value::js_nanbox_get_pointer(value) as *const ObjectHeader;
    assert!(!obj.is_null(), "next must return an object");
    let value = crate::object::js_object_get_field(obj, 0);
    let done = crate::object::js_object_get_field(obj, 1);
    (
        f64::from_bits(value.bits()),
        crate::value::js_is_truthy(f64::from_bits(done.bits())) != 0,
    )
}

extern "C" fn moving_next(_c: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    move_nursery();
    unsafe {
        let obj = crate::value::js_nanbox_get_pointer(this.get_nanbox_f64()) as *mut ObjectHeader;
        let index = crate::object::js_object_get_field(obj, 1).to_number();
        let length = crate::object::js_object_get_field(obj, 2).to_number();
        if index >= length {
            return crate::iter_result::make_iter_result(JSValue::undefined(), true);
        }
        crate::object::js_object_set_field(obj, 1, JSValue::number(index + 1.0));
        record(index as u64 + 1);
        let payload = crate::object::js_object_get_field(obj, 3);
        crate::iter_result::make_iter_result(
            if payload.is_undefined() {
                JSValue::number(index + 1.0)
            } else {
                payload
            },
            false,
        )
    }
}

unsafe fn source(length: f64, payload: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let payload = scope.root_nanbox_f64(payload);
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    let next = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::closure::js_closure_alloc(crate::fn_info!(moving_next, 0), 0) as i64,
    ));
    for name in [b"next".as_slice(), b"index", b"length", b"payload"] {
        let key = crate::string::intern_ascii_literal(name);
        let value = match name {
            b"next" => next.get_nanbox_f64(),
            b"index" => 0.0,
            b"length" => length,
            _ => payload.get_nanbox_f64(),
        };
        crate::object::js_object_set_field_by_name(obj.get_raw_mut_ptr(), key, value);
    }
    boxed(obj.get_raw_mut_ptr())
}

extern "C" fn moving_map(c: *const ClosureHeader, _this: JsThis, x: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let c = scope.root_raw_const_ptr(c);
    // Read a capture before collecting: a stale callback address from the
    // source step must not silently fall back to yielding x unchanged.
    let offset = crate::closure::js_closure_get_capture_f64(c.get_raw_const_ptr(), 0);
    record(7);
    move_nursery();
    x + offset
}

extern "C" fn moving_predicate(_c: *const ClosureHeader, _this: JsThis, _x: f64) -> f64 {
    record(7);
    move_nursery();
    f64::from_bits(crate::value::TAG_TRUE)
}

extern "C" fn moving_false(c: *const ClosureHeader, this: JsThis, x: f64) -> f64 {
    moving_predicate(c, this, x);
    f64::from_bits(crate::value::TAG_FALSE)
}

extern "C" fn moving_for_each(_c: *const ClosureHeader, _this: JsThis, x: f64, index: f64) -> f64 {
    assert_eq!(x, index + 1.0, "forEach index must retain its order");
    record(7);
    move_nursery();
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn moving_reduce(_c: *const ClosureHeader, _this: JsThis, acc: f64, x: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let acc = scope.root_nanbox_f64(acc);
    record(7);
    move_nursery();
    let old = crate::value::js_nanbox_get_pointer(acc.get_nanbox_f64()) as *const ObjectHeader;
    let sum = crate::object::js_object_get_field(old, 0).to_number() + x;
    // The new accumulator is owned only by reduce while the next source
    // step collects; the initial arg root cannot keep this result alive.
    let new = crate::object::js_object_alloc_null_proto(0, 1);
    crate::object::js_object_set_field(new, 0, JSValue::number(sum));
    boxed(new)
}

extern "C" fn moving_flat_map(_c: *const ClosureHeader, _this: JsThis, x: f64) -> f64 {
    record(7);
    move_nursery();
    unsafe {
        let scope = RuntimeHandleScope::new();
        let iterable = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let key = crate::string::intern_ascii_literal(b"payload");
        crate::object::js_object_set_field_by_name(iterable.get_raw_mut_ptr(), key, x * 10.0);
        let factory = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::closure::js_closure_alloc(crate::fn_info!(moving_iterator_factory, 0), 0) as i64,
        ));
        let symbol = crate::symbol::well_known_symbol("iterator");
        crate::symbol::js_object_set_symbol_property(
            boxed(iterable.get_raw_mut_ptr()),
            crate::value::js_nanbox_pointer(symbol as i64),
            factory.get_nanbox_f64(),
        );
        assert_eq!(
            crate::object::js_object_get_field(iterable.get_raw_mut_ptr(), 0).to_number(),
            x * 10.0,
            "named payload must survive the symbol-property install"
        );
        boxed(iterable.get_raw_mut_ptr())
    }
}

extern "C" fn moving_iterator_factory(_c: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    record(8);
    move_nursery();
    unsafe {
        let iterable =
            crate::value::js_nanbox_get_pointer(this.get_nanbox_f64()) as *const ObjectHeader;
        source(
            1.0,
            f64::from_bits(crate::object::js_object_get_field(iterable, 0).bits()),
        )
    }
}

unsafe fn map_callback() -> f64 {
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(moving_map, 1), 1);
    crate::closure::js_closure_set_capture_f64(callback, 0, 10.0);
    crate::value::js_nanbox_pointer(callback as i64)
}

fn current_helper() -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(f64::from_bits(js_shadow_slot_get(0))) as *mut ObjectHeader
}

fn assert_relocated(before: usize) {
    assert!(
        COPIED.with(Cell::get) > 0,
        "the tested calls must move live nursery objects"
    );
    assert_ne!(
        current_helper() as usize,
        before,
        "the helper itself must relocate inside the call"
    );
}

struct AllocPointRelocationGuard(Option<crate::gc::roots::ConservativeStackScanMode>);
impl AllocPointRelocationGuard {
    fn new() -> Self {
        Self(crate::gc::roots::set_conservative_stack_scan_override(
            Some(crate::gc::roots::ConservativeStackScanMode::Disabled),
        ))
    }
}
impl Drop for AllocPointRelocationGuard {
    fn drop(&mut self) {
        crate::gc::roots::set_conservative_stack_scan_override(self.0);
    }
}

extern "C" fn moving_iterator_getter(c: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let c = scope.root_raw_const_ptr(c);
    let this = scope.root_nanbox_f64(this.as_f64());
    record(6);
    move_nursery();
    assert_eq!(this.get_nanbox_f64().to_bits(), js_shadow_slot_get(0));
    crate::closure::js_closure_get_capture_f64(c.get_raw_const_ptr(), 0)
}

extern "C" fn moving_get_iterator_factory(_c: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    record(8);
    move_nursery();
    assert_eq!(
        this.get_nanbox_f64().to_bits(),
        js_shadow_slot_get(0),
        "factory must receive the original iterable after getter relocation"
    );
    unsafe {
        let iterable =
            crate::value::js_nanbox_get_pointer(this.get_nanbox_f64()) as *const ObjectHeader;
        source(
            1.0,
            f64::from_bits(crate::object::js_object_get_field(iterable, 0).bits()),
        )
    }
}

extern "C" fn moving_missing_iterator(c: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let event = crate::closure::js_closure_get_capture_f64(c, 0) as u64;
    record(event);
    move_nursery();
    assert_eq!(this.get_nanbox_f64().to_bits(), js_shadow_slot_get(0));
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn moving_array_record_next_getter(c: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let c = scope.root_raw_const_ptr(c);
    let this = scope.root_nanbox_f64(this.as_f64());
    record(9);
    move_nursery();
    assert_eq!(
        crate::object::js_object_get_field(
            crate::value::js_nanbox_get_pointer(this.get_nanbox_f64()) as *const ObjectHeader,
            3,
        )
        .to_number(),
        73.0
    );
    c.with_const_ptr(|c| crate::closure::js_closure_get_capture_f64(c, 0))
}

extern "C" fn moving_array_record_factory(_c: *const ClosureHeader, this: JsThis) -> f64 {
    // Root construction itself follows forwarding pointers. Check Call's
    // incoming receiver first so that rooting cannot conceal a stale value.
    assert_eq!(
        this.as_f64().to_bits(),
        js_shadow_slot_get(0),
        "Call must receive the current receiver before rooting it"
    );
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    record(8);
    move_nursery();
    assert_eq!(this.get_nanbox_f64().to_bits(), js_shadow_slot_get(0));
    unsafe {
        let arr = crate::value::js_nanbox_get_pointer(this.get_nanbox_f64())
            as *const crate::array::ArrayHeader;
        let payload = crate::array::js_array_get_f64(arr, 0);
        let iter = scope.root_nanbox_f64(source(1.0, payload));
        let key = crate::string::intern_ascii_literal(b"next");
        let next = crate::object::js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(iter.get_nanbox_f64()) as *const ObjectHeader,
            key,
        );
        let get = scope.root_raw_const_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(moving_array_record_next_getter, 0),
            1,
        ));
        get.with_const_ptr::<ClosureHeader, _>(|get| {
            crate::closure::js_closure_set_capture_f64(get.cast_mut(), 0, next);
        });
        get.with_const_ptr::<ClosureHeader, _>(|get| {
            crate::object::js_object_define_accessor(
                iter.get_nanbox_f64(),
                f64::from_bits(JSValue::string_ptr(key as *mut crate::StringHeader).bits()),
                crate::value::js_nanbox_pointer(get as i64),
                f64::from_bits(TAG_UNDEFINED),
            );
        });
        iter.get_nanbox_f64()
    }
}
