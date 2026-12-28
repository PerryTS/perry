//! R-DECL-CALL (`typed_array_chain::try_declared_chain_call`): which typed
//! arrays, chains, names and arguments take the builtin body straight from
//! the by-name call. A miss (`None`) is always safe; a hit must be exactly
//! what `Get(recv, name)` selects. Each written chain runs in a realm of its
//! own (a thread), and each test first proves that the same call hits on the
//! untouched chain. After the write the member the chain holds is called
//! (`typed_array_chain::written`). The faults of `PERRY_DECL_CALL_SABOTAGE`
//! are listed at `typed_array_chain::decl_call_sabotaged`; each must turn a
//! `written_*` test red.
use super::*;
use crate::object::native_call_method::class_holder::MethodKey;
use crate::object::typed_array_chain::try_declared_chain_call;
use crate::typedarray::{KIND_FLOAT64, KIND_UINT32};

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn key(name: &str) -> f64 {
    crate::value::js_nanbox_string(string(name) as i64)
}

fn object_ptr(value: f64) -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader
}

fn object() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
}

fn string(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn set(target: f64, name: &str, value: f64) {
    crate::object::js_object_set_field_by_name(object_ptr(target), string(name), value);
}

fn get(target: f64, name: &str) -> f64 {
    // SAFETY: a live object value.
    unsafe { crate::object::method_call::spec_get_value(target, name.as_bytes()) }
}

fn uint32(len: f64) -> f64 {
    crate::value::js_nanbox_pointer(
        crate::typedarray::js_typed_array_new(KIND_UINT32 as i32, len) as i64,
    )
}

fn uint8(len: i32) -> f64 {
    crate::value::js_nanbox_pointer(crate::buffer::js_uint8array_alloc(len) as i64)
}

fn call(recv: f64, name: &str, args: &[f64]) -> Option<f64> {
    let key = MethodKey::bytes(name.as_bytes());
    // SAFETY: a live value and its arguments.
    unsafe { try_declared_chain_call(recv, &key, name, args.as_ptr(), args.len()) }
}

fn typed_array_proto() -> f64 {
    crate::value::js_nanbox_pointer(super::typed_array::typed_array_intrinsic_proto_ptr() as i64)
}

/// Runs `body` in a fresh realm.
fn in_realm(body: impl FnOnce() + Send + 'static) {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            body();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// What `recv.fill(x)` does on a written chain.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    /// `fill` itself: it answers the receiver.
    Fill,
    /// `slice`, a builtin of another name: it answers another array.
    Slice,
    /// The member is not callable.
    Throws,
}

/// `write` runs on the born chain of both families; `fill` must be the builtin
/// before it and `then` after it, whatever the argument is.
fn written(write: impl Fn(f64) + Send + 'static, proto: fn(&str) -> f64, then: Then) {
    in_realm(move || {
        let scope = crate::gc::RuntimeHandleScope::new();
        let mut written_shared = false;
        for (name, recv) in [("Uint8Array", uint8(4)), ("Uint32Array", uint32(4.0))] {
            let recv = scope.root_nanbox_f64(recv);
            builtin_prototype_value(name);
            if !written_shared {
                assert_eq!(
                    call(recv.get_nanbox_f64(), "fill", &[1.0]).map(f64::to_bits),
                    Some(recv.get_nanbox_u64()),
                    "{name}: the born, unwritten chain answers"
                );
                write(proto(name));
                written_shared = proto(name).to_bits() == typed_array_proto().to_bits();
            }
            for arg in [|| 1.0, object, || key("a heap string argument")] {
                let arg = arg();
                let result = crate::exception::catch_js_throw(|| {
                    call(recv.get_nanbox_f64(), "fill", &[arg])
                });
                let got = match result {
                    Err(_) => Then::Throws,
                    Ok(None) => panic!("{name}: a written chain is answered"),
                    Ok(Some(v)) if v.to_bits() == recv.get_nanbox_u64() => Then::Fill,
                    Ok(Some(v)) => {
                        assert!(
                            crate::typedarray::lookup_typed_array_kind(object_ptr(v) as usize)
                                .is_some()
                        );
                        Then::Slice
                    }
                };
                assert!(got == then, "{name}: the member found is called");
            }
        }
    });
}

fn on_kind(name: &str) -> f64 {
    builtin_prototype_value(name)
}

fn on_typed_array(_: &str) -> f64 {
    typed_array_proto()
}

fn replace(proto: f64) {
    set(proto, "fill", get(proto, "slice"));
}

fn delete(proto: f64) {
    // The kind prototype declares no `fill`: its own `constructor` goes.
    for name in ["fill", "constructor"] {
        crate::object::js_object_delete_field(object_ptr(proto), string(name));
    }
}

fn accessor(proto: f64) {
    crate::object::js_object_define_accessor(proto, key("fill"), get(proto, "slice"), undefined());
}

#[test]
fn written_method_replaced_on_the_kind_prototype_is_called() {
    written(replace, on_kind, Then::Slice);
}

#[test]
fn written_method_replaced_on_typed_array_prototype_is_called() {
    written(replace, on_typed_array, Then::Slice);
}

#[test]
fn written_key_deleted_on_the_kind_prototype_keeps_the_builtin() {
    written(delete, on_kind, Then::Fill);
}

#[test]
fn written_method_deleted_on_typed_array_prototype_throws() {
    written(delete, on_typed_array, Then::Throws);
}

#[test]
fn written_accessor_on_the_kind_prototype_is_read() {
    written(accessor, on_kind, Then::Throws);
}

#[test]
fn written_accessor_on_typed_array_prototype_is_read() {
    written(accessor, on_typed_array, Then::Throws);
}

#[test]
fn written_kind_prototype_relinked_loses_the_method() {
    written(
        |proto| {
            crate::object::js_object_set_prototype_of(proto, object());
        },
        on_kind,
        Then::Throws,
    );
}

#[test]
fn written_undeclared_names_decline() {
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let bytes = scope.root_nanbox_f64(uint8(4));
        let words = scope.root_nanbox_f64(uint32(4.0));
        for name in [
            "push",
            "flat",
            "hasOwnProperty",
            "valueOf",
            "readUInt8",
            "constructor",
            "length",
            "buffer",
            "byteLength",
            "BYTES_PER_ELEMENT",
            "",
            "#<perry:private-member:x>",
        ] {
            assert!(
                call(bytes.get_nanbox_f64(), name, &[]).is_none(),
                "u8 {name}"
            );
            assert!(
                call(words.get_nanbox_f64(), name, &[]).is_none(),
                "u32 {name}"
            );
        }
        // Declared by `Uint8Array.prototype` alone.
        assert!(call(bytes.get_nanbox_f64(), "toHex", &[]).is_some());
        assert!(call(words.get_nanbox_f64(), "toHex", &[]).is_none());
    });
}

/// An own key and a `[[Prototype]]` of its own both live in the cell's bag: a
/// subclass instance is a cell born with the latter
/// (OrdinaryCreateFromConstructor).
#[test]
fn own_keys_and_own_prototypes_decline() {
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        for make in [|| uint8(4), || uint32(4.0)] {
            let own = scope.root_nanbox_f64(make());
            let relinked = scope.root_nanbox_f64(make());
            let plain = scope.root_nanbox_f64(make());
            for cell in [&own, &relinked, &plain] {
                assert!(call(cell.get_nanbox_f64(), "fill", &[1.0]).is_some());
            }
            set(own.get_nanbox_f64(), "fill", 1.0);
            crate::object::js_object_set_prototype_of(relinked.get_nanbox_f64(), object());
            assert!(call(own.get_nanbox_f64(), "fill", &[1.0]).is_none(), "own");
            assert!(
                call(relinked.get_nanbox_f64(), "fill", &[1.0]).is_none(),
                "own prototype"
            );
            assert!(call(plain.get_nanbox_f64(), "fill", &[1.0]).is_some());
        }
    });
}

#[test]
fn a_subclass_instance_declines() {
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        // `class X extends Uint32Array {}`: `new X(4)` is
        // `Reflect.construct(Uint32Array, [4], X)` with X.prototype.
        let target = scope.root_nanbox_f64(get(js_get_global_this(), "Uint32Array"));
        let newtarget = scope.root_nanbox_f64(get(js_get_global_this(), "Map"));
        let args = crate::array::js_array_push_f64(crate::array::js_array_alloc(1), 4.0);
        let instance = crate::object::property_ops::reflect_misc::js_reflect_construct(
            target.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(args as i64),
            newtarget.get_nanbox_f64(),
        );
        assert!(
            crate::typedarray::lookup_typed_array_kind(object_ptr(instance) as usize).is_some()
        );
        assert!(call(instance, "fill", &[1.0]).is_none());
    });
}

/// Receivers that are no typed array on a kind's chain, a Node `Buffer`
/// among them.
#[test]
fn other_receivers_decline() {
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let array = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::array::js_array_alloc(1) as i64,
        ));
        let buffer = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::buffer::js_buffer_alloc(4, 0) as i64,
        ));
        for value in [
            array.get_nanbox_f64(),
            buffer.get_nanbox_f64(),
            object(),
            key("fill"),
            1.0,
            undefined(),
            f64::from_bits(crate::value::TAG_NULL),
        ] {
            assert!(call(value, "fill", &[1.0]).is_none());
        }
    });
}

/// The argument buffer is no GC root: only values a collection cannot
/// invalidate are admitted.
#[test]
fn an_argument_the_buffer_cannot_hold_declines() {
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let recv = scope.root_nanbox_f64(uint32(4.0));
        let source = scope.root_nanbox_f64(uint8(2));
        let bagged = scope.root_nanbox_f64(uint8(2));
        set(bagged.get_nanbox_f64(), "x", 1.0);
        let recv = || recv.get_nanbox_f64();
        builtin_prototype_value("Uint32Array");
        for plain in [
            1.0,
            undefined(),
            f64::from_bits(crate::value::TAG_NULL),
            f64::from_bits(crate::value::TAG_TRUE),
        ] {
            assert!(call(recv(), "fill", &[plain]).is_some(), "{plain:?}");
            assert!(call(recv(), "at", &[plain]).is_some(), "{plain:?}");
        }
        assert!(call(recv(), "set", &[source.get_nanbox_f64(), 1.0]).is_some());
        for value in [object(), key("a longer heap string"), key("ab")] {
            assert!(call(recv(), "indexOf", &[value]).is_none());
            assert!(call(recv(), "indexOf", &[1.0, value]).is_none());
        }
        assert!(call(recv(), "set", &[bagged.get_nanbox_f64()]).is_none());
        let callback = get(typed_array_proto(), "fill");
        assert!(call(recv(), "map", &[callback]).is_none());
    });
}

/// A detached receiver keeps its chain: the body validates it, as the method
/// it is.
#[test]
fn a_detached_receiver_runs_the_body_and_throws() {
    in_realm(|| {
        let buffer = crate::buffer::js_array_buffer_new(8);
        let boxed = crate::value::js_nanbox_pointer(buffer as i64);
        let view = crate::typedarray_view::js_typed_array_view(
            KIND_FLOAT64 as i32,
            boxed,
            0.0,
            undefined(),
        );
        let view = crate::value::js_nanbox_pointer(view as i64);
        assert!(call(view, "fill", &[1.0]).is_some());
        crate::buffer::detach_array_buffer(buffer as usize);
        assert!(crate::exception::catch_js_throw(|| call(view, "fill", &[1.0])).is_err());
    });
}

/// The direct call reads the receiver's and the arguments' addresses without
/// reading a root back, so the cells of every kind must not move: a debug build
/// asserts it at each direct call, which this makes for every kind as receiver
/// and as argument.
#[test]
fn every_kind_is_called_in_non_moving_storage() {
    use crate::typedarray as k;
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        for kind in [
            k::KIND_INT8,
            k::KIND_UINT8,
            k::KIND_UINT8_CLAMPED,
            k::KIND_INT16,
            k::KIND_UINT16,
            k::KIND_INT32,
            k::KIND_UINT32,
            k::KIND_FLOAT16,
            k::KIND_FLOAT32,
            k::KIND_FLOAT64,
            k::KIND_BIGINT64,
            k::KIND_BIGUINT64,
        ] {
            builtin_prototype_value(crate::byte_cell_support::name_for_kind(kind));
            for len in [0.0, 4.0, 4096.0] {
                let make = || {
                    crate::value::js_nanbox_pointer(crate::typedarray::js_typed_array_new(
                        kind as i32,
                        len,
                    ) as i64)
                };
                let recv = scope.root_nanbox_f64(make());
                let source = scope.root_nanbox_f64(make());
                let source = source.get_nanbox_f64();
                let recv = recv.get_nanbox_f64();
                assert!(
                    call(recv, "set", &[source]).is_some(),
                    "kind {kind} len {len}"
                );
                // Sharing the bytes may give a cell its bag (the owner edge).
                let view = call(recv, "subarray", &[0.0]).expect("subarray");
                for cell in [recv, view] {
                    // SAFETY: both are live typed-array cells.
                    let bagless =
                        unsafe { crate::buffer::store::bag(object_ptr(cell) as usize).is_null() };
                    assert_eq!(
                        call(cell, "set", &[source, 0.0]).is_some(),
                        bagless,
                        "kind {kind} len {len}"
                    );
                }
            }
        }
    });
}

/// A method written over and then put back is the builtin again.
#[test]
fn written_and_restored_runs_the_body_again() {
    written(
        |proto| {
            let builtin = get(proto, "fill");
            replace(proto);
            set(proto, "fill", builtin);
        },
        on_typed_array,
        Then::Fill,
    );
}

/// The by-name call on receivers the plain path does not take: a Node Buffer
/// (an inherited name) and typed arrays with a property bag.
#[test]
fn written_chain_is_read_by_buffers_and_bagged_arrays() {
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let buffer = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::buffer::js_buffer_alloc(4, 0) as i64,
        ));
        let bagged = scope.root_nanbox_f64(uint32(4.0));
        set(bagged.get_nanbox_f64(), "x", 1.0);
        builtin_prototype_value("Uint32Array");
        let at = |recv: f64| {
            // SAFETY: a live receiver and one argument.
            unsafe { crate::object::js_native_call_method(recv, b"at".as_ptr().cast(), 2, &0.0, 1) }
        };
        assert_eq!(at(buffer.get_nanbox_f64()), 0.0);
        assert_eq!(at(bagged.get_nanbox_f64()), 0.0);
        let proto = typed_array_proto();
        // An own member under the name, on the chain as declared.
        let own = scope.root_nanbox_f64(uint32(4.0));
        set(own.get_nanbox_f64(), "at", get(proto, "slice"));
        let result = at(own.get_nanbox_f64());
        assert!(crate::value::JSValue::from_bits(result.to_bits()).is_pointer());
        set(proto, "at", get(proto, "slice"));
        for recv in [&buffer, &bagged] {
            let result = at(recv.get_nanbox_f64());
            assert!(crate::value::JSValue::from_bits(result.to_bits()).is_pointer());
        }
    });
}

/// The lookup comes before the arguments: a method that an argument replaces
/// is still the one that was read (ECMA-262 13.3.6.1). `fill` has a call half
/// that takes "by name"; `at` names an Array builtin too, whose call half looks
/// up again, so its lookup answers the function.
#[test]
fn written_by_an_argument_runs_the_method_read_before() {
    use crate::object::method_call::{
        METHOD_CALL_BY_NAME_DIRECT, js_method_call_split_text, js_method_prepare,
    };
    in_realm(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        for make in [|| uint8(4), || uint32(4.0)] {
            let recv = scope.root_nanbox_f64(make());
            let recv = || recv.get_nanbox_f64();
            builtin_prototype_value("Uint8Array");
            builtin_prototype_value("Uint32Array");
            let proto = typed_array_proto();
            let fill = scope.root_nanbox_f64(get(proto, "fill"));
            let name = scope.root_nanbox_f64(key("fill"));
            // SAFETY: a live receiver, its key and one argument.
            unsafe {
                let read = js_method_prepare(recv(), name.get_nanbox_u64() as i64);
                assert_eq!(read.to_bits(), fill.get_nanbox_u64(), "the function itself");
                replace(typed_array_proto());
                let result = js_method_call_split_text(
                    f64::from_bits(METHOD_CALL_BY_NAME_DIRECT),
                    0,
                    recv(),
                    name.get_nanbox_u64() as i64,
                    &1.0,
                    1,
                    std::ptr::null(),
                );
                assert_eq!(result.to_bits(), recv().to_bits(), "the body, not `slice`");
            }
            set(typed_array_proto(), "fill", fill.get_nanbox_f64());
        }
    });
}
