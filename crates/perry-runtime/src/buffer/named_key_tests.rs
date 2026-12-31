//! `try_get` / `try_put`: a decline is always safe, an answer must be what the
//! complete `[[Get]]` / `[[Set]]` gives.
use super::{store, try_get, try_put};
use crate::value::JSValue;

thread_local! {
    static COLLECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The seam behind the mint of a key's atom: one moving minor, when armed.
pub(super) fn after_the_mint() {
    if COLLECT.with(|armed| armed.replace(false)) {
        crate::gc::gc_collect_minor();
    }
}

fn boxed<T>(ptr: *mut T) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *mut u8).bits())
}

/// `name` as a program's literal key: a property atom.
fn text(name: &str) -> f64 {
    let text = crate::value::js_nanbox_string(crate::string::js_string_from_str(name) as i64);
    f64::from_bits(unsafe { crate::string::property_atom_from_value(text.to_bits()) })
}

fn get(target: f64, name: &str) -> Option<f64> {
    unsafe { try_get(target, text(name)) }
}

fn put(target: f64, name: &str, value: f64) -> bool {
    unsafe { try_put(target, text(name), value) }.is_ok()
}

/// A Buffer in a process where `Buffer.prototype` exists.
fn buffer(len: i32) -> f64 {
    crate::typedarray_hook_slots::install();
    crate::object::native_module::buffer_intrinsic_prototype_value();
    assert!(super::buffer_prototype().is_some());
    boxed(crate::buffer::js_buffer_alloc(len, 0))
}

#[test]
fn a_method_is_shadowed_by_the_own_property_of_its_name() {
    let buf = buffer(4);
    let method = get(buf, "readUInt8").expect("a prototype method");
    assert!(JSValue::from_bits(method.to_bits()).is_pointer());
    assert!(put(buf, "readUInt8", 1.0));
    assert_eq!(get(buf, "readUInt8"), Some(1.0));
    assert!(put(buf, "readUInt8", 2.0));
    assert_eq!(get(buf, "readUInt8"), Some(2.0));
    // Another name of the same Buffer, and the same name of another one.
    assert!(get(buf, "readInt8").is_some());
    assert_eq!(
        get(buffer(4), "readUInt8").map(f64::to_bits),
        Some(method.to_bits())
    );
    assert_eq!(
        crate::buffer::buffer_get_own_prop(
            JSValue::from_bits(buf.to_bits()).as_pointer::<u8>() as usize,
            "readUInt8"
        ),
        Some(2.0)
    );
}

#[test]
fn names_of_elements_and_accessors_decline() {
    let buf = buffer(4);
    for name in ["0", "-1", "-0", "1.5", "NaN", "Infinity", "__proto__", ""] {
        assert_eq!(get(buf, name), None, "{name}");
        assert!(!put(buf, name, 1.0), "{name}");
    }
    for name in ["length", "byteLength", "byteOffset", "buffer", "parent"] {
        assert_eq!(get(buf, name), None, "{name}");
        assert!(!put(buf, name, 1.0), "{name}");
    }
    assert_eq!(get(buf, "absent"), None);
}

#[test]
fn a_locked_buffer_a_view_and_a_relinked_buffer_decline_the_store() {
    for flag in [
        crate::gc::OBJ_FLAG_NO_EXTEND,
        crate::gc::OBJ_FLAG_SEALED,
        crate::gc::OBJ_FLAG_FROZEN,
    ] {
        let buf = buffer(4);
        let addr = JSValue::from_bits(buf.to_bits()).as_pointer::<u8>() as usize;
        unsafe { (*store::header(addr))._reserved |= flag };
        assert!(!put(buf, "extra", 1.0));
    }
    let relinked = buffer(4);
    let addr = JSValue::from_bits(relinked.to_bits()).as_pointer::<u8>() as usize;
    let proto = boxed(crate::object::js_object_alloc(0, 0));
    unsafe { store::bag_set(addr, store::PROTOTYPE_KEY, proto, true) };
    assert!(!put(relinked, "extra", 1.0));
    assert_eq!(get(relinked, "readUInt8"), None);
    // A Uint8Array has no `Buffer.prototype`, and its own chain is not read.
    let u8 = boxed(crate::buffer::js_uint8array_alloc(4));
    assert_eq!(get(u8, "readUInt8"), None);
    assert!(!put(u8, "extra", 1.0));
}

/// A getter takes the Buffer as `this`, which only the complete `[[Get]]` gives
/// it: the bag that holds the pair must not reach program code.
#[test]
fn an_own_value_that_becomes_an_accessor_declines() {
    let buf = buffer(4);
    let addr = JSValue::from_bits(buf.to_bits()).as_pointer::<u8>() as usize;
    for name in ["was_data", "readUInt8", "third"] {
        assert!(put(buf, name, 1.0));
    }
    let accessor = crate::object::AccessorDescriptor { get: 0, set: 0 };
    crate::object::set_accessor_descriptor(addr, "readUInt8".to_string(), accessor);
    assert_eq!(get(buf, "readUInt8"), None);
    assert!(!put(buf, "readUInt8", 2.0));
    assert_eq!(get(buf, "was_data"), Some(1.0));
    assert_eq!(get(buf, "third"), Some(1.0));
}

/// A collection where `try_put` mints the atom moves the key and the value.
/// The caller goes on with the operands it gets back, whether the name was
/// stored or is left to the complete `[[Set]]`.
#[test]
fn the_operands_survive_a_collection_at_the_mint() {
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    let _poison =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::register_realm_prototype_scanners_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    crate::gc::gc_register_mutable_root_scanner(
        crate::object::scan_native_callable_export_roots_mut,
    );

    // A name in the bag's layout sends every other name to the complete path.
    for (listed, name) in [(false, "minted while stored"), (true, "minted while left")] {
        for whole in [false, true] {
            let name = format!("{name} {whole}");
            let scope = crate::gc::RuntimeHandleScope::new();
            let buf = scope.root_nanbox_f64(buffer(4));
            let addr = JSValue::from_bits(buf.get_nanbox_u64()).as_pointer::<u8>() as usize;
            if listed {
                unsafe { store::bag_set(addr, b"listed", 1.0, false) };
            }
            let raw_key =
                crate::value::js_nanbox_string(crate::string::js_string_from_str(&name) as i64);
            let key = scope.root_nanbox_f64(raw_key);
            let raw_value = boxed(crate::object::js_object_alloc(0, 0));
            let value = scope.root_nanbox_f64(raw_value);
            COLLECT.with(|armed| armed.set(true));
            if whole {
                let stored = crate::value::js_dyn_index_set_strict(
                    buf.get_nanbox_f64(),
                    raw_key,
                    raw_value,
                    1,
                );
                assert_eq!(stored.to_bits(), value.get_nanbox_u64(), "{name}");
                let own = crate::buffer::buffer_get_own_prop(addr, &name).map(f64::to_bits);
                assert_eq!(own, Some(value.get_nanbox_u64()), "{name}");
            } else {
                let bits = |v: (f64, f64, f64)| (v.0.to_bits(), v.1.to_bits(), v.2.to_bits());
                let result = unsafe { try_put(buf.get_nanbox_f64(), raw_key, raw_value) }
                    .map(f64::to_bits)
                    .map_err(bits);
                let now = (
                    buf.get_nanbox_u64(),
                    key.get_nanbox_u64(),
                    value.get_nanbox_u64(),
                );
                assert_eq!(result, if listed { Err(now) } else { Ok(now.2) }, "{name}");
            }
            assert!(!COLLECT.with(|armed| armed.get()), "{name}: no mint");
            assert_ne!(raw_key.to_bits(), key.get_nanbox_u64(), "the key moved");
            assert_ne!(
                raw_value.to_bits(),
                value.get_nanbox_u64(),
                "the value moved"
            );
        }
    }
}
