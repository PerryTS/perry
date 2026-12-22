//! R-DECL-CALL (`typed_array_chain::try_declared_chain_call`): which typed
//! arrays, chains, names and arguments take the builtin body straight from
//! the by-name call. A miss (`None`) is always safe; a hit must be exactly
//! what `Get(recv, name)` selects. Each written chain runs in a realm of its
//! own (a thread), and each test first proves that the same call hits on the
//! untouched chain. `PERRY_DECL_CALL_SABOTAGE=chain` answers every chain as
//! declared and must turn every `written_*` test red.
use super::*;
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
    // SAFETY: a live value and its arguments.
    unsafe { try_declared_chain_call(recv, name, args.as_ptr(), args.len()) }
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

/// `write` runs on the born chain of both families; `fill` (and, on the kind
/// prototype's own chain, every name) must answer before it and not after.
fn written(write: impl Fn(f64) + Send + 'static, proto: fn(&str) -> f64) {
    in_realm(move || {
        let scope = crate::gc::RuntimeHandleScope::new();
        for (name, recv) in [("Uint8Array", uint8(4)), ("Uint32Array", uint32(4.0))] {
            let recv = scope.root_nanbox_f64(recv);
            builtin_prototype_value(name);
            let shared = proto(name).to_bits() == typed_array_proto().to_bits();
            if !(shared && name == "Uint32Array") {
                assert!(
                    call(recv.get_nanbox_f64(), "fill", &[1.0]).is_some(),
                    "{name}: the born, unwritten chain answers"
                );
                write(proto(name));
            }
            assert!(
                call(recv.get_nanbox_f64(), "fill", &[1.0]).is_none(),
                "{name}: a written chain declines"
            );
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
fn written_method_replaced_on_the_kind_prototype_declines() {
    written(replace, on_kind);
}

#[test]
fn written_method_replaced_on_typed_array_prototype_declines() {
    written(replace, on_typed_array);
}

#[test]
fn written_key_deleted_on_the_kind_prototype_declines() {
    written(delete, on_kind);
}

#[test]
fn written_method_deleted_on_typed_array_prototype_declines() {
    written(delete, on_typed_array);
}

#[test]
fn written_accessor_on_the_kind_prototype_declines() {
    written(accessor, on_kind);
}

#[test]
fn written_accessor_on_typed_array_prototype_declines() {
    written(accessor, on_typed_array);
}

#[test]
fn written_kind_prototype_relinked_declines() {
    written(
        |proto| {
            crate::object::js_object_set_prototype_of(proto, object());
        },
        on_kind,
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
