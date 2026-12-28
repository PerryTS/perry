//! A native method body reads argument `k` from its root when it converts it,
//! not from a buffer copied before argument `k - 1`'s `valueOf` collected.
//! Every case runs twice: as built, and with the sabotage arm, where
//! `RootedArgs` answers the values it was given at the entry (what a raw
//! argument slice holds). The second run must be wrong.

use crate::gc::{RuntimeHandle, RuntimeHandleScope};

const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);

/// `valueOf`: one moving minor, then the closure's captured number.
extern "C" fn collecting_value_of(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let value = crate::closure::js_closure_get_capture_f64(closure, 0);
    crate::gc::gc_collect_minor();
    value
}

struct MovingGc {
    _nursery: crate::gc::CopyingNurseryTestGuard,
    _triggers: crate::gc::GcTriggerThresholdTestGuard,
    _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard,
}

fn moving_gc() -> MovingGc {
    let guards = MovingGc {
        _nursery: crate::gc::CopyingNurseryTestGuard::new(0),
        _triggers: crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
        _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard::on(),
    };
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::gc::gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    // The realm's memoized intrinsics (`%TypedArray%` among them): a realm that is
    // built between two collections of a test keeps their addresses here.
    crate::gc::gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    guards
}

fn pointer(addr: usize) -> f64 {
    crate::value::js_nanbox_pointer(addr as i64)
}

/// A fresh `{ valueOf }` that collects and answers `number`.
fn operand<'s>(scope: &'s RuntimeHandleScope, number: f64) -> RuntimeHandle<'s> {
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_value_of, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(closure, 0, number);
    let value_of = scope.root_nanbox_f64(pointer(closure as usize));
    let object = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
    let key = crate::string::js_string_from_bytes(b"valueOf".as_ptr(), 7);
    crate::object::js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut _,
        key,
        value_of.get_nanbox_f64(),
    );
    object
}

fn array(values: &[f64]) -> *mut crate::array::ArrayHeader {
    crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32)
}

const DIGITS: [f64; 8] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];

fn uint8() -> f64 {
    pointer(crate::buffer::js_uint8array_from_array(array(&DIGITS)) as usize)
}

fn node_buffer() -> f64 {
    pointer(crate::buffer::js_buffer_from_array(array(&DIGITS)) as usize)
}

fn uint32() -> f64 {
    let ta = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_UINT32, 8);
    for (i, v) in DIGITS.iter().enumerate() {
        crate::typedarray::js_typed_array_set(ta, i as i32, *v);
    }
    pointer(ta as usize)
}

fn plain_array() -> f64 {
    pointer(array(&DIGITS) as usize)
}

fn join(value: f64) -> String {
    let addr = crate::value::js_nanbox_get_pointer(value) as usize;
    let items: Vec<String> = if crate::buffer::is_registered_buffer(addr) {
        (0..unsafe { crate::buffer::store::length(addr) } as i32)
            .map(|i| crate::buffer::js_buffer_get(addr as *const _, i).to_string())
            .collect()
    } else if crate::typedarray::lookup_typed_array_kind(addr).is_some() {
        (0..unsafe { crate::buffer::store::length(addr) } as i32)
            .map(|i| crate::typedarray::js_typed_array_get(addr as *const _, i).to_string())
            .collect()
    } else {
        let arr = addr as *const crate::array::ArrayHeader;
        (0..crate::array::js_array_length(arr))
            .map(|i| crate::array::js_array_get_f64(arr, i).to_string())
            .collect()
    };
    items.join(",")
}

/// `receiver.name(...numbers)`, every operand a collecting object.
fn run(receiver: fn() -> f64, name: &str, numbers: &[f64]) -> String {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver());
    let operands: Vec<_> = numbers.iter().map(|n| operand(&scope, *n)).collect();
    let args: Vec<f64> = operands.iter().map(|h| h.get_nanbox_f64()).collect();
    let call = crate::exception::catch_js_throw(|| unsafe {
        crate::object::js_native_call_method(
            receiver.get_nanbox_f64(),
            name.as_ptr() as *const i8,
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    });
    match call {
        Ok(value) => join(value),
        Err(_) => "threw".to_string(),
    }
}

fn check(receiver: fn() -> f64, name: &str, numbers: &[f64], want: &str) {
    let _gc = moving_gc();
    assert_eq!(run(receiver, name, numbers), want, "{name}");
    let sabotaged = {
        let _raw = crate::gc::RawArgsSabotage::on();
        // A debug build can also refuse the poisoned address it reads.
        std::panic::catch_unwind(|| run(receiver, name, numbers))
    };
    assert_ne!(
        sabotaged.as_deref().ok(),
        Some(want),
        "{name}: the raw slice must be wrong here"
    );
}

#[test]
fn copy_within_reads_each_index_from_its_root() {
    for receiver in [uint8, node_buffer, uint32, plain_array] {
        check(receiver, "copyWithin", &[0.0, 4.0, 6.0], "4,5,2,3,4,5,6,7");
    }
}

#[test]
fn slice_reads_end_from_its_root() {
    for receiver in [uint8, node_buffer] {
        check(receiver, "slice", &[1.0, 4.0], "1,2,3");
    }
    // The raw read of this body aborts a debug build on the poisoned address,
    // so it has no sabotage run here.
    let _gc = moving_gc();
    assert_eq!(run(uint32, "slice", &[1.0, 4.0]), "1,2,3");
}

#[test]
fn subarray_reads_end_from_its_root() {
    for receiver in [uint8, node_buffer] {
        check(receiver, "subarray", &[1.0, 4.0], "1,2,3");
    }
    // The typed-array entry roots `end` by itself, not through the view.
    let _gc = moving_gc();
    assert_eq!(run(uint32, "subarray", &[1.0, 4.0]), "1,2,3");
}

#[test]
fn with_reads_the_value_from_its_root() {
    check(uint8, "with", &[1.0, 9.0], "0,9,2,3,4,5,6,7");
    // The typed-array entry roots the value by itself, not through the view.
    let _gc = moving_gc();
    assert_eq!(run(uint32, "with", &[1.0, 9.0]), "0,9,2,3,4,5,6,7");
}

#[test]
fn fill_reads_the_range_from_its_roots() {
    let _gc = moving_gc();
    for receiver in [uint8, uint32] {
        assert_eq!(run(receiver, "fill", &[9.0, 1.0, 3.0]), "0,9,9,3,4,5,6,7");
    }
}

#[test]
fn to_spliced_reads_the_delete_count_from_its_root() {
    check(plain_array, "toSpliced", &[1.0, 2.0], "0,3,4,5,6,7");
}

#[test]
fn data_view_set_reads_the_value_from_its_root() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let buffer = pointer(crate::buffer::js_array_buffer_new(8) as usize);
    let view = scope.root_nanbox_f64(crate::buffer::js_data_view_new(buffer, 0.0, UNDEFINED));
    let (at, value) = (operand(&scope, 1.0), operand(&scope, 5.0));
    let kind = crate::buffer::DataViewKind::Uint8;
    crate::buffer::js_data_view_set(
        view.get_nanbox_f64(),
        at.get_nanbox_f64(),
        value.get_nanbox_f64(),
        kind,
        false,
    );
    let kind = crate::buffer::DataViewKind::Uint8;
    assert_eq!(
        crate::buffer::js_data_view_get(view.get_nanbox_f64(), 1.0, kind, false),
        5.0
    );
}

#[test]
fn date_setter_reads_every_field_from_its_root() {
    let _gc = moving_gc();
    let set = || {
        let scope = RuntimeHandleScope::new();
        let date = scope.root_nanbox_f64(crate::date::js_date_new_from_timestamp(0.0));
        let args: Vec<_> = [1.0, 2.0, 3.0, 4.0]
            .iter()
            .map(|n| operand(&scope, *n))
            .collect();
        let args: Vec<f64> = args.iter().map(|h| h.get_nanbox_f64()).collect();
        let call = crate::exception::catch_js_throw(|| {
            crate::date::js_date_apply_setter(date.get_nanbox_f64(), 1, 3, args.as_ptr(), 4)
        });
        (
            call.ok(),
            crate::date::date_cell_timestamp(date.get_nanbox_f64()),
        )
    };
    assert_eq!(set(), (Some(3723004.0), 3723004.0));
    let _raw = crate::gc::RawArgsSabotage::on();
    assert_ne!(set(), (Some(3723004.0), 3723004.0));
}

#[test]
fn a_throw_out_of_a_body_drops_its_roots() {
    let _gc = moving_gc();
    let before = RuntimeHandleScope::active_len_for_tests();
    // A Symbol index: ToNumber throws below the entry's scope.
    let key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
    let symbol =
        unsafe { crate::symbol::js_symbol_for(crate::value::js_nanbox_string(key as i64)) };
    let args = [symbol, 1.0];
    let threw = crate::exception::catch_js_throw(|| unsafe {
        let addr = crate::value::js_nanbox_get_pointer(uint8()) as usize;
        crate::object::dispatch_buffer_method(addr, "slice", args.as_ptr(), 2)
    });
    assert!(threw.is_err());
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);
    crate::gc::gc_collect_minor();
}

#[test]
fn the_view_indexes_its_own_roots() {
    let scope = RuntimeHandleScope::new();
    scope.root_nanbox_f64(99.0);
    let args = scope.root_args(&[1.0, 2.0, 3.0]);
    scope.root_nanbox_f64(98.0);
    assert_eq!((args.len(), args.get(2), args.get(3)), (3, Some(3.0), None));
    assert_eq!(args.at(3).to_bits(), crate::value::TAG_UNDEFINED);
    assert_eq!(args.tail(1).to_vec(), [2.0, 3.0]);
    assert!(args.tail(7).is_empty());
    assert_eq!(
        crate::gc::RootedArgs::of(&args.handles()).to_vec(),
        [1.0, 2.0, 3.0]
    );
    assert!(crate::gc::RootedArgs::of(&[]).first().is_none());
}

#[test]
fn compiled_array_calls_read_every_operand_from_its_root() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let arr = scope.root_nanbox_f64(plain_array());
    let (start, count) = (operand(&scope, 1.0), operand(&scope, 2.0));
    let items = [crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(b"a long item string".as_ptr(), 18) as i64,
    )];
    let mut out = std::ptr::null_mut();
    let removed = crate::array::js_array_splice_values(
        arr.get_nanbox_f64(),
        start.get_nanbox_f64(),
        count.get_nanbox_f64(),
        items.as_ptr(),
        1,
        &mut out,
    );
    assert_eq!(join(pointer(removed as usize)), "1,2");
    assert_eq!(crate::array::js_array_length(out), 7);
    let item = crate::value::js_get_string_pointer_unified(crate::array::js_array_get_f64(out, 1));
    let item = item as *const crate::StringHeader;
    assert_eq!(unsafe { (*item).byte_len }, 18);

    let arr = scope.root_nanbox_f64(plain_array());
    let addr = || crate::value::js_nanbox_get_pointer(arr.get_nanbox_f64()) as *const _;
    let from = || operand(&scope, 1.0).get_nanbox_f64();
    let found = from();
    assert_eq!(
        crate::array::js_array_indexOf_jsvalue(addr(), 5.0, found, 1),
        5
    );
    let found = from();
    assert_eq!(
        crate::array::js_array_includes_jsvalue(addr(), 5.0, found, 1),
        1
    );
    let (index, value) = (from(), operand(&scope, 9.0));
    let copy = crate::array::js_array_with(addr(), index, value.get_nanbox_f64());
    assert_eq!(
        crate::array::js_array_get_f64(copy, 1).to_bits(),
        value.get_nanbox_f64().to_bits()
    );
}

/// Longer than an inline string: the conversion's result is already a string,
/// so the receiver's tag view is not taken again after it.
const HEAP_KEY: &[u8] = b"a_key_on_the_heap";

/// A key's `toString`: one moving minor, then [`HEAP_KEY`].
extern "C" fn collecting_to_string(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::gc::gc_collect_minor();
    let key = crate::string::js_string_from_bytes(HEAP_KEY.as_ptr(), HEAP_KEY.len() as u32);
    crate::value::js_nanbox_string(key as i64)
}

#[test]
fn property_is_enumerable_reads_the_receiver_after_the_key_conversion() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let set = |object: &RuntimeHandle<'_>, name: &[u8], value: &RuntimeHandle<'_>| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut _,
            key,
            value.get_nanbox_f64(),
        );
    };
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_to_string, 0; with_declared(0)),
        0,
    );
    let to_string = scope.root_nanbox_f64(pointer(closure as usize));
    let key = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
    set(&key, b"toString", &to_string);
    // A function: its own properties are found only by the closure arm, which
    // reads the cell kind at the receiver's address.
    let function = crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_to_string, 0; with_declared(0)),
        0,
    );
    let receiver = scope.root_nanbox_f64(pointer(function as usize));
    set(&receiver, HEAP_KEY, &scope.root_nanbox_f64(1.0));
    let before = receiver.get_nanbox_f64().to_bits();
    let answer = crate::object::js_object_property_is_enumerable(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
    );
    assert!(
        crate::gc::kept_in_place(receiver.get_nanbox_f64().to_bits(), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(answer.to_bits(), crate::value::TAG_TRUE);
}

/// `f()` as built and with the sabotage arm (a raw argument buffer). A raw
/// read can also abort a debug build on the poisoned address.
fn sabotaged<T>(f: impl Fn() -> T) -> Option<T> {
    let _raw = crate::gc::RawArgsSabotage::on();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

#[test]
fn date_utc_reads_every_field_from_its_root() {
    let _gc = moving_gc();
    let numbers = [2020.0, 1.0, 3.0, 4.0, 5.0];
    let want = crate::date::js_date_utc(numbers.as_ptr(), numbers.len() as i32);
    let utc = || {
        let scope = RuntimeHandleScope::new();
        let args: Vec<_> = numbers.iter().map(|n| operand(&scope, *n)).collect();
        let args: Vec<f64> = args.iter().map(|h| h.get_nanbox_f64()).collect();
        crate::exception::catch_js_throw(|| {
            crate::date::js_date_utc(args.as_ptr(), args.len() as i32)
        })
        .ok()
    };
    assert_eq!(utc(), Some(want));
    assert_ne!(sabotaged(utc).flatten(), Some(want));
}

#[test]
fn date_local_components_read_every_field_from_its_root() {
    let _gc = moving_gc();
    let n = [2020.0, 1.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let want = crate::date::date_cell_timestamp(crate::date::js_date_new_local_components(
        n[0], n[1], n[2], n[3], n[4], n[5], n[6],
    ));
    let local = || {
        let scope = RuntimeHandleScope::new();
        let a: Vec<_> = n.iter().map(|v| operand(&scope, *v)).collect();
        let a: Vec<f64> = a.iter().map(|h| h.get_nanbox_f64()).collect();
        crate::exception::catch_js_throw(|| {
            crate::date::date_cell_timestamp(crate::date::js_date_new_local_components(
                a[0], a[1], a[2], a[3], a[4], a[5], a[6],
            ))
        })
        .ok()
    };
    assert_eq!(local(), Some(want));
    assert_ne!(sabotaged(local).flatten(), Some(want));
}

#[test]
fn error_cause_is_read_after_the_message_conversion() {
    let _gc = moving_gc();
    // `new Error(message, { cause })`: the message's `toString` collects.
    let build = || {
        let scope = RuntimeHandleScope::new();
        let closure = crate::closure::js_closure_alloc(
            crate::fn_info!(collecting_to_string, 0; with_declared(0)),
            0,
        );
        let to_string = scope.root_nanbox_f64(pointer(closure as usize));
        let message = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
        let key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(message.get_nanbox_f64()) as *mut _,
            key,
            to_string.get_nanbox_f64(),
        );
        let cause = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
        let before = cause.get_nanbox_f64().to_bits();
        let error = crate::error::js_error_new_with_cause_from_value(
            message.get_nanbox_f64(),
            cause.get_nanbox_f64(),
        );
        let now = cause.get_nanbox_f64().to_bits();
        assert!(
            crate::gc::kept_in_place(now, before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        crate::error::js_error_get_cause(error).to_bits() == now
    };
    assert!(build(), "the error holds the cause where it is now");
    assert_eq!(
        sabotaged(build),
        Some(false),
        "the raw value must be stale here"
    );
}

#[test]
fn performance_mark_reads_its_options_after_the_name_conversion() {
    let _gc = moving_gc();
    // `new PerformanceMark(name, { detail })`: the name's `toString` collects.
    let build = || {
        let scope = RuntimeHandleScope::new();
        let set = |object: &RuntimeHandle<'_>, name: &[u8], value: f64| {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            crate::object::js_object_set_field_by_name(
                crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut _,
                key,
                value,
            );
        };
        let closure = crate::closure::js_closure_alloc(
            crate::fn_info!(collecting_to_string, 0; with_declared(0)),
            0,
        );
        let to_string = scope.root_nanbox_f64(pointer(closure as usize));
        let name = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
        set(&name, b"toString", to_string.get_nanbox_f64());
        let options = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
        set(&options, b"detail", 42.0);
        let before = options.get_nanbox_f64().to_bits();
        let mark = scope.root_nanbox_f64(crate::perf_hooks::js_perf_mark_constructor(
            name.get_nanbox_f64(),
            options.get_nanbox_f64(),
        ));
        assert!(
            crate::gc::kept_in_place(options.get_nanbox_f64().to_bits(), before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        let key = crate::string::js_string_from_bytes(b"detail".as_ptr(), 6);
        crate::object::js_object_get_field_by_name(
            crate::value::js_nanbox_get_pointer(mark.get_nanbox_f64()) as *const _,
            key,
        )
        .bits()
            == 42.0f64.to_bits()
    };
    assert!(
        build(),
        "the mark holds the detail of the options where they are now"
    );
    assert_eq!(
        sabotaged(build),
        Some(false),
        "the raw value must be stale here"
    );
}

#[test]
fn performance_options_are_read_from_their_root_after_the_key_allocation() {
    // The collection is inside the allocation of the first option's key.
    let _gc = moving_gc();
    type Entry = fn(f64) -> f64;
    let mark: Entry = |options| {
        let name = crate::string::js_string_from_bytes(b"option-mark".as_ptr(), 11);
        crate::perf_hooks::js_perf_mark_constructor(
            crate::value::js_nanbox_string(name as i64),
            options,
        )
    };
    let measure: Entry = |options| {
        let name = crate::string::js_string_from_bytes(b"option-measure".as_ptr(), 14);
        let name = crate::value::js_nanbox_string(name as i64);
        crate::perf_hooks::js_perf_measure(name, options, UNDEFINED)
    };
    let fields: [(&[u8], f64); 4] = [
        (b"startTime", 2.0),
        (b"start", 2.0),
        (b"end", 7.0),
        (b"detail", 42.0),
    ];
    for (entry, want) in [(mark, [2.0, 0.0, 42.0]), (measure, [2.0, 5.0, 42.0])] {
        let build = || {
            let scope = RuntimeHandleScope::new();
            let object = |value: &RuntimeHandle<'_>| {
                crate::value::js_nanbox_get_pointer(value.get_nanbox_f64())
                    as *mut crate::object::ObjectHeader
            };
            let options =
                scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
            for (name, value) in fields {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                crate::object::js_object_set_field_by_name(object(&options), key, value);
            }
            let before = options.get_nanbox_f64().to_bits();
            crate::gc::arm_collection_point("perf_hooks.option_key.alloc");
            let made = crate::exception::catch_js_throw(|| entry(options.get_nanbox_f64())).ok()?;
            let made = scope.root_nanbox_f64(made);
            assert!(
                crate::gc::kept_in_place(options.get_nanbox_f64().to_bits(), before),
                "page heap: the value must name the same cell after the call, and a collection must have reached it"
            );
            Some([&b"startTime"[..], b"duration", b"detail"].map(|name| {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                let value = crate::object::js_object_get_field_by_name(object(&made), key);
                f64::from_bits(value.bits())
            }))
        };
        assert_eq!(
            build(),
            Some(want),
            "every option is read where the object is now"
        );
        assert_ne!(
            sabotaged(build).flatten(),
            Some(want),
            "the raw value must be stale here"
        );
    }
}

thread_local! {
    static GETTER_RUNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A getter: one moving minor, then the closure's captured value.
extern "C" fn collecting_getter(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    GETTER_RUNS.with(|runs| runs.set(runs.get() + 1));
    crate::gc::gc_collect_minor();
    value.get_nanbox_f64()
}

/// A method: `this.k * 10 + Number(operand)`.
extern "C" fn reads_this_and_operand(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    operand: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let operand = scope.root_nanbox_f64(operand);
    let this = scope.root_nanbox_f64(this.as_f64());
    let key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
    let k = crate::object::js_object_get_field_by_name(
        crate::value::js_nanbox_get_pointer(this.get_nanbox_f64()) as *const _,
        key,
    );
    f64::from_bits(k.bits()) * 10.0 + crate::builtins::js_number_coerce(operand.get_nanbox_f64())
}

fn text(name: &[u8]) -> f64 {
    let string = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::value::js_nanbox_string(string as i64)
}

/// `{ k: 7, get [name]() { collect; return value } }`; no `value` is the
/// method [`reads_this_and_operand`].
fn with_collecting_getter<'s>(
    scope: &'s RuntimeHandleScope,
    name: &[u8],
    value: Option<f64>,
) -> RuntimeHandle<'s> {
    crate::gc::gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    let value = scope.root_nanbox_f64(value.unwrap_or_else(|| {
        let method = crate::closure::js_closure_alloc(
            crate::fn_info!(reads_this_and_operand, 1; with_declared(1)),
            0,
        );
        pointer(method as usize)
    }));
    let getter = crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_getter, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(getter, 0, value.get_nanbox_f64());
    let getter = scope.root_nanbox_f64(pointer(getter as usize));
    let object = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
    let key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
    crate::object::js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut _,
        key,
        7.0,
    );
    let key = scope.root_nanbox_f64(text(name));
    crate::object::object_ops::js_object_define_get_accessor(
        object.get_nanbox_f64(),
        key.get_nanbox_f64(),
        getter.get_nanbox_f64(),
    );
    object
}

/// The getter of a by-name call runs before the call: the receiver and the
/// arguments the method gets are read from their roots after it.
#[test]
fn a_named_member_call_reads_its_operands_after_the_getter() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let object = with_collecting_getter(&scope, b"m", None);
    let operand = operand(&scope, 5.0);
    let (before, args) = (
        object.get_nanbox_f64().to_bits(),
        [operand.get_nanbox_f64()],
    );
    let answer = unsafe {
        crate::object::js_native_call_method(
            object.get_nanbox_f64(),
            b"m".as_ptr() as *const i8,
            1,
            args.as_ptr(),
            1,
        )
    };
    assert!(
        crate::gc::kept_in_place(object.get_nanbox_f64().to_bits(), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(answer, 75.0);
}

/// As above for `object[3](operand)`, whose element read runs the getter.
#[test]
fn an_index_member_call_reads_its_operands_after_the_getter() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let object = with_collecting_getter(&scope, b"3", None);
    let operand = operand(&scope, 5.0);
    let (before, args) = (
        object.get_nanbox_f64().to_bits(),
        [operand.get_nanbox_f64()],
    );
    let answer = unsafe {
        crate::object::js_native_call_method_value(object.get_nanbox_f64(), 3.0, args.as_ptr(), 1)
    };
    assert!(
        crate::gc::kept_in_place(object.get_nanbox_f64().to_bits(), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(answer, 75.0);
}

/// An index getter that answers `undefined` is asked for on the receiver as it
/// is after the collection: the call throws, and the getter ran once.
#[test]
fn an_index_member_call_of_undefined_throws_after_the_getter() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let object = with_collecting_getter(&scope, b"3", Some(UNDEFINED));
    GETTER_RUNS.with(|runs| runs.set(0));
    let call = crate::exception::catch_js_throw(|| unsafe {
        crate::object::js_native_call_method_value(
            object.get_nanbox_f64(),
            3.0,
            std::ptr::null(),
            0,
        )
    });
    assert!(call.is_err(), "undefined was called");
    assert_eq!(GETTER_RUNS.with(std::cell::Cell::get), 1);
}

/// `setFromBase64(text, options)`: a getter of the options collects after the
/// text and the receiver were taken.
#[test]
fn set_from_base64_reads_its_receiver_after_the_options_getter() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let options = with_collecting_getter(&scope, b"alphabet", Some(UNDEFINED));
    let view = scope.root_nanbox_f64(uint8());
    let input = scope.root_nanbox_f64(text(b"CQkJCQkJCQk="));
    let args = [input.get_nanbox_f64(), options.get_nanbox_f64()];
    let before = options.get_nanbox_f64().to_bits();
    unsafe {
        crate::object::js_native_call_method(
            view.get_nanbox_f64(),
            b"setFromBase64".as_ptr() as *const i8,
            13,
            args.as_ptr(),
            2,
        );
    }
    assert!(
        crate::gc::kept_in_place(options.get_nanbox_f64().to_bits(), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(join(view.get_nanbox_f64()), "9,9,9,9,9,9,9,9");
}

/// `valueOf`: the captured array (capture 1) loses its elements, a moving
/// minor runs, then the captured number.
extern "C" fn emptying_value_of(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let value = crate::closure::js_closure_get_capture_f64(closure, 0);
    let array = crate::closure::js_closure_get_capture_f64(closure, 1);
    let array = crate::value::js_nanbox_get_pointer(array) as *mut crate::array::ArrayHeader;
    for i in 0..crate::array::js_array_length(array) {
        crate::array::js_array_set_f64(array, i, 0.0);
    }
    crate::gc::gc_collect_minor();
    value
}

/// `[7, { valueOf }, 5, 3]`, whose conversion answers 6 after a collection,
/// and with `empties` after zeroing every element of the array.
fn converting_array<'s>(scope: &'s RuntimeHandleScope, empties: bool) -> RuntimeHandle<'s> {
    let object = operand(scope, 6.0);
    let array = scope.root_nanbox_f64(pointer(array(&[7.0, 0.0, 5.0, 3.0]) as usize));
    if empties {
        let closure = crate::closure::js_closure_alloc(
            crate::fn_info!(emptying_value_of, 0; with_declared(0)),
            2,
        );
        crate::closure::js_closure_set_capture_f64(closure, 0, 6.0);
        crate::closure::js_closure_set_capture_f64(closure, 1, array.get_nanbox_f64());
        let value_of = scope.root_nanbox_f64(pointer(closure as usize));
        let key = crate::string::js_string_from_bytes(b"valueOf".as_ptr(), 7);
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut _,
            key,
            value_of.get_nanbox_f64(),
        );
    }
    crate::array::js_array_set_f64(
        crate::value::js_nanbox_get_pointer(array.get_nanbox_f64()) as *mut _,
        1,
        object.get_nanbox_f64(),
    );
    array
}

#[test]
fn an_array_argument_is_read_from_its_root_after_a_conversion() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let addr = |empties| {
        let array = converting_array(&scope, empties);
        crate::value::js_nanbox_get_pointer(array.get_nanbox_f64())
    };
    // The constructor and a spread list every element before the first
    // conversion; `Buffer.from` reads each element when it converts it.
    for (empties, in_turn) in [(false, "7,6,5,3"), (true, "7,6,0,0")] {
        let bytes = crate::buffer::js_uint8array_from_array(addr(empties) as *const _);
        assert_eq!(join(pointer(bytes as usize)), "7,6,5,3");
        let bytes = crate::buffer::js_uint8array_new(pointer(addr(empties) as usize));
        assert_eq!(join(pointer(bytes as usize)), "7,6,5,3");
        let bytes = crate::buffer::js_buffer_from_array(addr(empties) as *const _);
        assert_eq!(join(pointer(bytes as usize)), in_turn);
        let list = |empties| pointer(addr(empties) as usize);
        assert_eq!(crate::math::js_math_minmax_spread(list(empties), 1), 3.0);
        assert_eq!(crate::math::js_math_minmax_spread(list(empties), 0), 7.0);
    }
}

/// The setter that goes with [`collecting_getter`]: one moving minor.
extern "C" fn collecting_setter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    crate::gc::gc_collect_minor();
    UNDEFINED
}

/// `method` on `{ get length() { collect; return 2 }, set length(v) { collect
/// } }` returns the object where it is after the call, for a tagged receiver
/// and for a raw one.
fn returns_the_receiver_from_its_root(
    index: &[u8],
    method: fn(*mut crate::array::ArrayHeader, f64) -> *mut crate::array::ArrayHeader,
) {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    for mask in [u64::MAX, crate::value::POINTER_MASK] {
        let object = scope.root_nanbox_f64(pointer(crate::object::js_object_alloc(0, 0) as usize));
        let closure = |info, captures| {
            scope.root_nanbox_f64(pointer(
                crate::closure::js_closure_alloc(info, captures) as usize
            ))
        };
        let getter = closure(crate::fn_info!(collecting_getter, 0; with_declared(0)), 1);
        crate::closure::js_closure_set_capture_f64(
            crate::value::js_nanbox_get_pointer(getter.get_nanbox_f64()) as *mut _,
            0,
            2.0,
        );
        let setter = closure(crate::fn_info!(collecting_setter, 1; with_declared(1)), 0);
        let length = text(b"length");
        crate::object::js_object_define_accessor(
            object.get_nanbox_f64(),
            length,
            getter.get_nanbox_f64(),
            setter.get_nanbox_f64(),
        );
        let received = object.get_nanbox_f64().to_bits() & mask;
        let returned = method(received as *mut _, 5.0) as u64;
        let now = object.get_nanbox_f64().to_bits() & mask;
        assert!(
            crate::gc::kept_in_place(now, received),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(returned, now);
        let key = crate::string::js_string_from_bytes(index.as_ptr(), index.len() as u32);
        let element = crate::object::js_object_get_field_by_name(
            crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *const _,
            key,
        );
        assert_eq!(f64::from_bits(element.bits()), 5.0);
    }
}

#[test]
fn push_returns_an_array_like_receiver_from_its_root() {
    returns_the_receiver_from_its_root(b"2", |arr, value| {
        crate::array::js_array_push_f64(arr, value)
    });
    returns_the_receiver_from_its_root(b"2", |arr, value| {
        crate::array::js_array_push_f64_spec(arr, value)
    });
}

#[test]
fn unshift_returns_an_array_like_receiver_from_its_root() {
    returns_the_receiver_from_its_root(b"0", |arr, value| {
        crate::array::js_array_unshift_f64(arr, value)
    });
    returns_the_receiver_from_its_root(b"0", |arr, value| {
        crate::array::js_array_unshift_variadic(arr, &value, 1)
    });
}
