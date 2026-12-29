use super::*;
use crate::gc::RuntimeHandleScope;
use std::cell::Cell;

thread_local! {
    static VALUE_OF_CALLS: Cell<u32> = const { Cell::new(0) };
    static COLLECT: Cell<bool> = const { Cell::new(false) };
    static BIGINT_RESULT: Cell<bool> = const { Cell::new(false) };
}

/// `valueOf`: counts its calls, runs one moving minor when `COLLECT` is set,
/// and returns 3 (a BigInt `3n` when `BIGINT_RESULT` is set).
extern "C" fn counting_value_of(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    VALUE_OF_CALLS.with(|calls| calls.set(calls.get() + 1));
    if COLLECT.with(|collect| collect.replace(false)) {
        crate::gc::gc_collect_minor();
    }
    if BIGINT_RESULT.with(Cell::get) {
        return crate::value::js_nanbox_bigint(crate::bigint::js_bigint_from_i64(3) as i64);
    }
    3.0
}

/// A moving minor: objects born now move when one runs, and from-space is
/// poisoned so a stale address does not read as the live object.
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
    guards
}

/// A fresh `{ valueOf }`, rooted in `scope`.
fn value_with_value_of(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    let value_of = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::closure::js_closure_alloc(crate::fn_info!(counting_value_of, 0; with_declared(0)), 0)
            as i64,
    ));
    let value = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(b"valueOf".as_ptr(), 7) as i64,
    ));
    value.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::object::js_object_set_field_by_name(
            obj,
            crate::value::js_nanbox_get_pointer(key.get_nanbox_f64()) as *const _,
            value_of.get_nanbox_f64(),
        )
    });
    scope.root_nanbox_f64(
        value.with_const_ptr::<crate::object::ObjectHeader, _>(|obj| {
            crate::value::js_nanbox_pointer(obj as i64)
        }),
    )
}

fn string_key(text: &[u8]) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ) as i64)
}

#[test]
fn a_non_finite_number_key_store_still_converts_the_value() {
    // TypedArraySetElement runs ToNumber(value) before IsValidIntegerIndex:
    // `ta[NaN] = { valueOf }` calls valueOf once and stores nothing.
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    let ta = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_INT16, 2);
    let value = value_with_value_of(&scope);
    for key in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.5] {
        VALUE_OF_CALLS.with(|calls| calls.set(0));
        js_typed_array_index_set_dynamic(ta, key, value.get_nanbox_f64());
        assert_eq!(VALUE_OF_CALLS.with(Cell::get), 1, "key {key}");
    }
    assert_eq!(crate::typedarray::js_typed_array_get(ta, 0), 0.0);
    assert_eq!(crate::typedarray::js_typed_array_get(ta, 1), 0.0);
}

#[test]
fn a_store_returns_its_value_after_the_conversion_moved_it() {
    // The store expression's result is the value, and its ToNumber / ToBigInt
    // (or an object key's ToPropertyKey) can move it: every key arm returns
    // the value at its new address, on a Number view and a BigInt view.
    // `moving_gc` holds the global side-table lock through its guards.
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    for kind in [
        crate::typedarray::KIND_INT16,
        crate::typedarray::KIND_BIGINT64,
    ] {
        BIGINT_RESULT.with(|b| b.set(kind == crate::typedarray::KIND_BIGINT64));
        let ta = crate::typedarray::typed_array_alloc(kind, 2);
        // A key is born right before its store: a collection in an earlier
        // store would leave a string key born ahead of it stale.
        let keys: [fn() -> f64; 6] = [
            || f64::NAN,
            || 0.0,
            || 9.0,
            || string_key(b"1"),
            || string_key(b"1.5"),
            || string_key(b"named"),
        ];
        for (slot, key) in keys.iter().enumerate() {
            let value = value_with_value_of(&scope);
            let key = key();
            let before = value.get_nanbox_f64().to_bits();
            VALUE_OF_CALLS.with(|calls| calls.set(0));
            COLLECT.with(|collect| collect.set(true));
            let returned = js_typed_array_index_set_dynamic(ta, key, value.get_nanbox_f64());
            let calls = VALUE_OF_CALLS.with(Cell::get);
            COLLECT.with(|collect| collect.set(false));
            let named = slot == 5;
            assert_eq!(calls, u32::from(!named), "kind {kind} key {slot}");
            if !named {
                assert!(
                    crate::gc::kept_in_place(value.get_nanbox_f64().to_bits(), before),
                    "page heap: the value must name the same cell after the call, and a collection must have reached it"
                );
            }
            assert_eq!(
                returned.to_bits(),
                value.get_nanbox_f64().to_bits(),
                "kind {kind}: the store returns the value at its current address"
            );
        }
        let stored = crate::typedarray::js_typed_array_get(ta, 0);
        if kind == crate::typedarray::KIND_INT16 {
            assert_eq!(stored, 3.0);
        }
    }
    BIGINT_RESULT.with(|b| b.set(false));
}

// R-ONE-PROBE: a generic element store or load asks the byte-cell ownership
// proof once, at its entry, and carries the answer down as a `TypedArrayCell`.
// The count is `byte_cell_is_owned` calls on this thread.

fn proofs_of<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let before = crate::buffer::header::test_byte_cell_proofs();
    let result = f();
    (
        result,
        crate::buffer::header::test_byte_cell_proofs() - before,
    )
}

fn boxed_cell(addr: usize) -> f64 {
    crate::value::js_nanbox_pointer(addr as i64)
}

fn f64_view(source: usize, offset: u32, length: u32, tracking: bool) -> usize {
    crate::buffer::store::new_view(
        crate::typedarray::type_for_kind(crate::typedarray::KIND_FLOAT64),
        source,
        offset,
        length,
        tracking,
    ) as usize
}

fn is_undefined(v: f64) -> bool {
    v.to_bits() == crate::value::TAG_UNDEFINED
}

/// Every generic store entry and load entry on `ta` (a Float64Array cell or
/// view of `len` elements): one proof each, the element lands, an
/// out-of-range store is dropped and an out-of-range load is `undefined`.
fn assert_one_proof_per_element_op(ta: usize, len: u32, what: &str) {
    let ptr = ta as *mut crate::typedarray::TypedArrayHeader;
    let boxed = boxed_cell(ta);
    let last = f64::from(len - 1);
    let stores: [(&str, Box<dyn Fn(f64, f64)>); 3] = [
        (
            "[[Set]] number key",
            Box::new(|i, v| assert!(typed_array_set_number_key(ta, i, v))),
        ),
        (
            "js_typed_array_set",
            Box::new(|i, v| crate::typedarray::js_typed_array_set(ptr, i as i32, v)),
        ),
        (
            "js_dyn_index_set_strict",
            Box::new(|i, v| {
                crate::value::js_dyn_index_set_strict(boxed, i, v, 1);
            }),
        ),
    ];
    for (n, (entry, store)) in stores.iter().enumerate() {
        let v = 10.5 + n as f64;
        let ((), asked) = proofs_of(|| store(last, v));
        assert_eq!(asked, 1, "{what}: {entry} in range");
        let ((), asked) = proofs_of(|| store(f64::from(len) + 3.0, v));
        assert_eq!(asked, 1, "{what}: {entry} out of range");
        let (got, asked) = proofs_of(|| crate::typedarray::js_typed_array_get(ptr, last as i32));
        assert_eq!(
            (got, asked),
            (v, 1),
            "{what}: {entry} then js_typed_array_get"
        );
        let (got, asked) = proofs_of(|| crate::value::js_dyn_index_get(boxed, last));
        assert_eq!((got, asked), (v, 1), "{what}: js_dyn_index_get");
    }
    let (got, asked) = proofs_of(|| crate::typedarray::js_typed_array_get(ptr, len as i32));
    assert!(is_undefined(got), "{what}: out-of-range load");
    assert_eq!(asked, 1, "{what}: out-of-range load");
    let (got, asked) = proofs_of(|| crate::value::js_dyn_index_get(boxed, f64::from(len)));
    assert!(is_undefined(got), "{what}: out-of-range dynamic load");
    assert_eq!(asked, 1, "{what}: out-of-range dynamic load");
}

#[test]
fn a_generic_element_op_asks_ownership_once_on_every_shape() {
    let _lock = crate::gc::global_side_table_test_lock();
    let kind = crate::typedarray::KIND_FLOAT64;
    // An owner cell whose kind nothing proved at the site.
    let owner = crate::typedarray::typed_array_alloc(kind, 4) as usize;
    assert_one_proof_per_element_op(owner, 4, "owner");
    // A subarray view onto that owner.
    let view = f64_view(owner, 8, 2, false);
    assert_one_proof_per_element_op(view, 2, "subarray view");
    assert_eq!(
        crate::typedarray::js_typed_array_get(owner as *const _, 2),
        12.5
    );
    // A length-tracking view of a resizable ArrayBuffer, before and after a shrink.
    let resizable = crate::buffer::alloc_resizable_array_buffer(32, 64) as usize;
    let tracking = f64_view(resizable, 0, 0, true);
    assert_one_proof_per_element_op(tracking, 4, "length-tracking");
    crate::buffer::array_buffer_resize(resizable, &[16.0]);
    assert_one_proof_per_element_op(tracking, 2, "length-tracking, shrunk");
    // A view of a SharedArrayBuffer.
    let shared = crate::buffer::js_shared_array_buffer_new(32) as usize;
    let on_shared = f64_view(shared, 0, 4, false);
    assert!(crate::typedarray::typed_array_has_shared_backing(
        on_shared as *const _
    ));
    assert_one_proof_per_element_op(on_shared, 4, "shared");
}

#[test]
fn a_detached_owner_drops_the_store_after_one_proof() {
    let _lock = crate::gc::global_side_table_test_lock();
    let ta = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_FLOAT64, 2);
    crate::buffer::detach_array_buffer(ta as usize);
    let (handled, asked) = proofs_of(|| typed_array_set_number_key(ta as usize, 0.0, 1.0));
    assert!(handled);
    assert_eq!(asked, 1);
    let (got, asked) = proofs_of(|| crate::typedarray::js_typed_array_get(ta, 0));
    assert!(is_undefined(got));
    assert_eq!(asked, 1);
}

thread_local! {
    static MUTATE_ON_VALUE_OF: Cell<Option<fn()>> = const { Cell::new(None) };
    static MUTATED_CELL: Cell<usize> = const { Cell::new(0) };
    static USER_CODE_PROOFS: Cell<u64> = const { Cell::new(0) };
}

/// `valueOf` that runs `MUTATE_ON_VALUE_OF` (a detach or a resize) and
/// returns 9.
extern "C" fn mutating_value_of(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    VALUE_OF_CALLS.with(|calls| calls.set(calls.get() + 1));
    if let Some(mutate) = MUTATE_ON_VALUE_OF.with(Cell::get) {
        // The detach / resize asks its own proofs: user code, not the store.
        let ((), asked) = proofs_of(mutate);
        USER_CODE_PROOFS.with(|p| p.set(p.get() + asked));
    }
    9.0
}

fn value_with_mutating_value_of(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    let value_of = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::closure::js_closure_alloc(crate::fn_info!(mutating_value_of, 0; with_declared(0)), 0)
            as i64,
    ));
    let value = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let key = scope.root_nanbox_f64(string_key(b"valueOf"));
    value.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::object::js_object_set_field_by_name(
            obj,
            crate::value::js_nanbox_get_pointer(key.get_nanbox_f64()) as *const _,
            value_of.get_nanbox_f64(),
        )
    });
    scope.root_nanbox_f64(
        value.with_const_ptr::<crate::object::ObjectHeader, _>(|obj| {
            crate::value::js_nanbox_pointer(obj as i64)
        }),
    )
}

#[test]
fn a_value_of_that_detaches_or_shrinks_is_seen_by_the_bound() {
    // TypedArraySetElement converts BEFORE it validates the index, and the
    // conversion is user code: the admission taken at entry is not carried
    // past it. The bound is read on the cell admitted again afterwards, so a
    // detach or a shrink inside valueOf drops the store.
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    let value = value_with_mutating_value_of(&scope);
    let entries: [(&str, fn(usize, f64, f64)); 2] = [
        ("[[Set]] number key", |ta, i, v| {
            assert!(typed_array_set_number_key(ta, i, v));
        }),
        ("js_typed_array_set", |ta, i, v| {
            crate::typedarray::js_typed_array_set(ta as *mut _, i as i32, v)
        }),
    ];
    for (entry, store) in entries {
        // Detach the owner.
        let ta = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_FLOAT64, 2) as usize;
        MUTATED_CELL.with(|c| c.set(ta));
        MUTATE_ON_VALUE_OF.with(|m| {
            m.set(Some(|| {
                crate::buffer::detach_array_buffer(MUTATED_CELL.with(Cell::get))
            }))
        });
        VALUE_OF_CALLS.with(|calls| calls.set(0));
        USER_CODE_PROOFS.with(|p| p.set(0));
        let ((), asked) = proofs_of(|| store(ta, 1.0, value.get_nanbox_f64()));
        let asked = asked - USER_CODE_PROOFS.with(Cell::get);
        assert_eq!(VALUE_OF_CALLS.with(Cell::get), 1, "{entry}: detach");
        // The entry's admission plus the one after the conversion.
        assert_eq!(asked, 2, "{entry}: detach");
        assert!(is_undefined(crate::typedarray::js_typed_array_get(
            ta as *const _,
            1
        )));

        // Shrink a resizable buffer under a length-tracking view: index 1
        // leaves the view, index 0 stays.
        let buf = crate::buffer::alloc_resizable_array_buffer(16, 64) as usize;
        let view = f64_view(buf, 0, 0, true);
        MUTATED_CELL.with(|c| c.set(buf));
        MUTATE_ON_VALUE_OF.with(|m| {
            m.set(Some(|| {
                crate::buffer::array_buffer_resize(MUTATED_CELL.with(Cell::get), &[8.0]);
            }))
        });
        USER_CODE_PROOFS.with(|p| p.set(0));
        let ((), asked) = proofs_of(|| store(view, 1.0, value.get_nanbox_f64()));
        let asked = asked - USER_CODE_PROOFS.with(Cell::get);
        assert_eq!(asked, 2, "{entry}: shrink");
        MUTATE_ON_VALUE_OF.with(|m| m.set(None));
        assert_eq!(
            crate::typedarray::js_typed_array_length(view as *const _),
            1
        );
        assert!(is_undefined(crate::typedarray::js_typed_array_get(
            view as *const _,
            1
        )));
        store(view, 0.0, value.get_nanbox_f64());
        assert_eq!(
            crate::typedarray::js_typed_array_get(view as *const _, 0),
            9.0
        );
    }
    MUTATE_ON_VALUE_OF.with(|m| m.set(None));
}

#[test]
fn native_memory_fill_writes_only_what_the_conversion_left() {
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    let value = value_with_mutating_value_of(&scope);
    let buf = crate::buffer::alloc_resizable_array_buffer(16, 16) as usize;
    let view = crate::typedarray_view::js_typed_array_view(
        crate::typedarray::KIND_UINT32 as i32,
        crate::value::js_nanbox_pointer(buf as i64),
        0.0,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    MUTATED_CELL.with(|c| c.set(buf));
    MUTATE_ON_VALUE_OF.with(|m| {
        m.set(Some(|| {
            crate::buffer::array_buffer_resize(MUTATED_CELL.with(Cell::get), &[8.0]);
        }))
    });
    crate::typedarray::js_native_memory_fill_u32(view as u64, value.get_nanbox_f64());
    MUTATE_ON_VALUE_OF.with(|m| m.set(None));
    let words = unsafe {
        std::slice::from_raw_parts(crate::buffer::store::owner_data(buf) as *const u32, 4)
    };
    assert_eq!(words, [9, 9, 0, 0]);
}

#[test]
fn native_memory_fill_writes_the_whole_view_after_a_collection() {
    // The view is read after the conversion, which can collect. The caller holds
    // the view and the value in roots, as compiled code does.
    crate::pheap::scan::test_force_scan();
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    // 16 bytes in the cell, and 8192 bytes outside it.
    for len in [4, 2048] {
        // A value born for this length: the page heap ages a cell in place, so
        // it is new until a collection reaches it.
        let value = value_with_value_of(&scope);
        let view = scope.root_raw_mut_ptr(crate::typedarray::typed_array_alloc(
            crate::typedarray::KIND_UINT32,
            len,
        ));
        let generation = || {
            let value = crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize;
            crate::pheap::cell_of(value).map(|cell| cell.generation)
        };
        assert_eq!(generation(), Some(crate::pheap::Gen::New));
        COLLECT.with(|collect| collect.set(true));
        view.with_mut_ptr::<crate::typedarray::TypedArrayHeader, _>(|view| {
            crate::typedarray::js_native_memory_fill_u32(view as u64, value.get_nanbox_f64())
        });
        assert!(
            matches!(
                generation(),
                Some(crate::pheap::Gen::Survivor | crate::pheap::Gen::Old)
            ),
            "the conversion must collect"
        );
        view.with_const_ptr::<crate::typedarray::TypedArrayHeader, _>(|view| {
            for i in 0..len as i32 {
                assert_eq!(crate::typedarray::js_typed_array_get(view, i), 3.0);
            }
        });
    }
}

thread_local! {
    static MOVED_BUFFER: Cell<f64> = const { Cell::new(0.0) };
}

#[test]
fn native_memory_fill_leaves_the_buffer_that_took_the_bytes_alone() {
    // A transfer moves bytes that live outside the cell without a copy: the
    // address from before the conversion belongs to the new buffer after it.
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    let value = value_with_mutating_value_of(&scope);
    let buf = crate::buffer::alloc_resizable_array_buffer(8192, 8192) as usize;
    let before = unsafe { crate::buffer::store::owner_data(buf) };
    let view = crate::typedarray_view::js_typed_array_view(
        crate::typedarray::KIND_UINT32 as i32,
        crate::value::js_nanbox_pointer(buf as i64),
        16.0,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    MUTATED_CELL.with(|c| c.set(buf));
    MUTATE_ON_VALUE_OF.with(|m| {
        m.set(Some(|| {
            let moved =
                crate::buffer::array_buffer_transfer(MUTATED_CELL.with(Cell::get), &[], true);
            MOVED_BUFFER.with(|m| m.set(moved));
        }))
    });
    crate::typedarray::js_native_memory_fill_u32(view as u64, value.get_nanbox_f64());
    MUTATE_ON_VALUE_OF.with(|m| m.set(None));
    let moved = crate::value::js_nanbox_get_pointer(MOVED_BUFFER.with(Cell::get)) as usize;
    let after = unsafe { crate::buffer::store::owner_data(moved) };
    assert_eq!(after, before, "the transfer must move the bytes");
    let words = unsafe { std::slice::from_raw_parts(after as *const u32, 2048) };
    assert!(words.iter().all(|&word| word == 0));
}

#[test]
fn a_native_arena_disposed_in_the_conversion_is_a_type_error() {
    // Every access through a view of a disposed arena throws: a search does not
    // answer -1, and a fill does not end as if it had nothing to write.
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    let operand = value_with_mutating_value_of(&scope);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    type Run = fn(*const crate::array::ArrayHeader, f64, f64);
    let runs: [(&str, Run); 4] = [
        ("indexOf", |view, needle, from| {
            crate::array::js_array_indexOf_jsvalue(view, needle, from, 1);
        }),
        ("lastIndexOf", |view, needle, from| {
            crate::array::js_array_last_index_of_jsvalue(view, needle, from, 1);
        }),
        ("includes", |view, needle, from| {
            crate::array::js_array_includes_jsvalue(view, needle, from, 1);
        }),
        ("fillU32", |view, _, value| {
            crate::typedarray::js_native_memory_fill_u32(view as u64, value);
        }),
    ];
    for (name, run) in runs {
        let owner = crate::native_arena::js_native_arena_alloc(64);
        let view = crate::native_arena::js_native_arena_view(
            owner as u64,
            crate::typedarray::KIND_UINT32 as i32,
            4,
            12,
        );
        MUTATED_CELL.with(|c| c.set(owner as usize));
        MUTATE_ON_VALUE_OF.with(|m| {
            m.set(Some(|| {
                crate::native_arena::js_native_arena_dispose(MUTATED_CELL.with(Cell::get) as u64)
            }))
        });
        let error = crate::exception::catch_js_throw(|| {
            run(view.cast(), undefined, operand.get_nanbox_f64())
        })
        .expect_err(name);
        MUTATE_ON_VALUE_OF.with(|m| m.set(None));
        let error = crate::value::js_nanbox_get_pointer(error) as *const crate::error::ErrorHeader;
        assert_eq!(
            unsafe { (*error).error_kind },
            crate::error::ERROR_KIND_TYPE_ERROR,
            "{name}"
        );
    }
}

#[test]
fn a_data_view_is_checked_against_the_buffer_that_the_conversion_left() {
    // `mutating_value_of` answers 9: the view of 9 bytes fits the 64 bytes from
    // before the conversion of byteLength.
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    let length = value_with_mutating_value_of(&scope);
    let construct = |offset: f64, mutate: fn()| {
        let buf = crate::buffer::alloc_resizable_array_buffer(64, 64) as usize;
        MUTATED_CELL.with(|c| c.set(buf));
        MUTATE_ON_VALUE_OF.with(|m| m.set(Some(mutate)));
        let made = crate::exception::catch_js_throw(|| {
            crate::buffer::js_data_view_new(
                crate::value::js_nanbox_pointer(buf as i64),
                offset,
                length.get_nanbox_f64(),
            )
        });
        MUTATE_ON_VALUE_OF.with(|m| m.set(None));
        made.map(|_| "a view").unwrap_or_else(|error| {
            let error =
                crate::value::js_nanbox_get_pointer(error) as *const crate::error::ErrorHeader;
            crate::error::error_kind_constructor_name(unsafe { (*error).error_kind })
        })
    };
    let shrink: fn() = || {
        crate::buffer::array_buffer_resize(MUTATED_CELL.with(Cell::get), &[16.0]);
    };
    let detach: fn() = || crate::buffer::detach_array_buffer(MUTATED_CELL.with(Cell::get));

    assert_eq!(construct(0.0, shrink), "a view", "9 bytes at 0 fit in 16");
    assert_eq!(construct(8.0, shrink), "RangeError", "the end is past 16");
    assert_eq!(
        construct(17.0, shrink),
        "RangeError",
        "the start is past 16"
    );
    assert_eq!(
        construct(0.0, detach),
        "TypeError",
        "the buffer is detached"
    );
}

#[test]
fn a_collection_between_two_element_stores_moves_nothing_the_witness_names() {
    // A moving collection inside the first store's valueOf: the cell is
    // rooted across the conversion and admitted again at its post-collection
    // address, and the next (primitive) store admits on its own.
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let ta = scope.root_raw_mut_ptr(crate::typedarray::typed_array_alloc(
        crate::typedarray::KIND_FLOAT64,
        2,
    ));
    let value = value_with_value_of(&scope);
    COLLECT.with(|collect| collect.set(true));
    VALUE_OF_CALLS.with(|calls| calls.set(0));
    let handled = ta.with_mut_ptr::<crate::typedarray::TypedArrayHeader, _>(|ta| {
        typed_array_set_number_key(ta as usize, 0.0, value.get_nanbox_f64())
    });
    assert!(handled);
    assert_eq!(VALUE_OF_CALLS.with(Cell::get), 1);
    COLLECT.with(|collect| collect.set(false));
    let handled = ta.with_mut_ptr::<crate::typedarray::TypedArrayHeader, _>(|ta| {
        typed_array_set_number_key(ta as usize, 1.0, 4.5)
    });
    assert!(handled);
    ta.with_const_ptr::<crate::typedarray::TypedArrayHeader, _>(|ta| {
        assert_eq!(crate::typedarray::js_typed_array_get(ta, 0), 3.0);
        assert_eq!(crate::typedarray::js_typed_array_get(ta, 1), 4.5);
    });
}

#[test]
fn numeric_put_value_returns_the_object_moved_by_conversion() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    for dynamic in [false, true] {
        let view = scope.root_raw_mut_ptr(crate::typedarray::typed_array_alloc(
            crate::typedarray::KIND_INT16,
            1,
        ));
        let value = value_with_value_of(&scope);
        let before = value.get_nanbox_f64().to_bits();
        let receiver = crate::value::js_nanbox_pointer(
            view.get_raw_mut_ptr::<crate::typedarray::TypedArrayHeader>() as i64,
        );
        COLLECT.with(|collect| collect.set(true));
        VALUE_OF_CALLS.with(|calls| calls.set(0));
        let result = if dynamic {
            unsafe {
                crate::object::property_ops::put_value::js_put_value_set_dynamic(
                    crate::object::shapes::ordinary_dir_addr(),
                    receiver,
                    0.0,
                    value.get_nanbox_f64(),
                    1,
                )
            }
        } else {
            crate::proxy::js_put_value_set(receiver, 0.0, value.get_nanbox_f64(), receiver, 1)
        };
        COLLECT.with(|collect| collect.set(false));
        assert_eq!(VALUE_OF_CALLS.with(Cell::get), 1);
        assert!(
            crate::gc::kept_in_place(before, value.get_nanbox_f64().to_bits()),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(
            result.to_bits(),
            value.get_nanbox_f64().to_bits(),
            "dynamic={dynamic}"
        );
        view.with_const_ptr::<crate::typedarray::TypedArrayHeader, _>(|ta| {
            assert_eq!(crate::typedarray::js_typed_array_get(ta, 0), 3.0);
        });
    }
}
