//! A bound Buffer-method closure must not capture a pointer into the key
//! string, or into any other storage the caller owns.
//!
//! `js_class_method_bind` stores the method-name POINTER in the closure and
//! `dispatch_bound_method` re-reads it at CALL time. Its contract says so:
//! "Method-name pointer is expected to be stable for the closure's lifetime;
//! codegen emits it from the per-module `.str.N.bytes` rodata global." Two
//! runtime callers on the Buffer path did not honour it:
//!
//! * `get_field_by_name_tail` derived `key_ptr` as `key + size_of::<StringHeader>()`
//!   — the INTERIOR of a movable GC heap string — and passed it straight
//!   through `buffer_own_prop_or_method`. Every `typeof buf.readUInt8` /
//!   `const f = buf.readUInt8` read produced a closure pointing into the
//!   nursery. Once that string moved under a copying minor (or was reclaimed,
//!   the string being unreachable after the read), the closure named freed or
//!   relocated bytes and the call dispatched on garbage.
//! * `polymorphic_index`'s computed-key arm (`buf[k]`) bound
//!   `name.as_bytes().as_ptr()` where `name` is a local `String` — freed on
//!   return, so the closure dangled before any collection was involved.
//!
//! The failure is invisible on a host whose allocator happens to leave the old
//! bytes intact, which is why it surfaced as a conformance-smoke SIGSEGV on
//! Linux while the same tests passed locally. So the assertions here are
//! STRUCTURAL — the captured pointer must not alias the key string at all —
//! rather than "does it happen to still read correctly after a collection",
//! which is exactly the question a lucky allocator answers wrong.

use super::support::*;

/// A KeyObject byte cell: the receiver whose method reads still bind a
/// closure to the name. A Buffer or `Uint8Array` read is the prototype's own
/// function and captures nothing ([`a_byte_view_method_read_binds_no_name`]).
unsafe fn key_cell() -> *mut crate::buffer::BufferHeader {
    let cell = crate::buffer::store::alloc_test(crate::gc::GC_TYPE_BUFFER_SECRET_KEY, 8);
    crate::buffer::store::set_length(cell as usize, 8);
    cell
}

/// The name bytes a bound closure keeps, as raw parts.
unsafe fn captured_name(closure: *const crate::ClosureHeader) -> (*const u8, usize) {
    let ptr = crate::closure::js_closure_get_capture_ptr(closure, 1) as *const u8;
    let len = crate::closure::js_closure_get_capture_ptr(closure, 2) as usize;
    (ptr, len)
}

/// Names a KeyObject cell may still answer with a closure bound to the name.
const NAMES: [&[u8]; 10] = [
    b"readUInt8",
    b"writeUInt8",
    b"hasOwnProperty",
    b"toString",
    b"equals",
    b"slice",
    b"fill",
    b"indexOf",
    b"toJSON",
    b"copy",
];

/// The closure `read` is, when it is a closure bound to a name.
unsafe fn bound_closure(read: f64) -> Option<*const crate::ClosureHeader> {
    let value = crate::value::JSValue::from_bits(read.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let closure = crate::value::js_nanbox_get_pointer(read) as *const crate::ClosureHeader;
    (crate::closure::is_closure_ptr(closure as usize)
        && (*closure).code() == crate::closure::BOUND_METHOD_FUNC_PTR)
        .then_some(closure)
}

/// Every bound closure `read` yields for the names above captures the
/// `'static` literal: pointer IDENTITY, not merely "not the key string". The
/// broken versions captured the key string's interior (movable, unreachable
/// after the read) or a local `String`'s bytes (dangling on return), which
/// are neither the key's interior nor the literal; comparing the BYTES only
/// fails on a host where the freed memory was reused. With `must_bind`, at
/// least one name must bind, or the arm under test was not reached.
unsafe fn assert_bound_names_are_static(
    arm: &str,
    must_bind: bool,
    read: impl Fn(*mut crate::StringHeader) -> f64,
) {
    let mut bound = 0;
    for name in NAMES {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key_interior = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let Some(closure) = bound_closure(read(key)) else {
            continue;
        };
        bound += 1;
        let (name_ptr, name_len) = captured_name(closure);
        let text = std::str::from_utf8(name).unwrap();
        let static_name = crate::object::buffer_method_name_static(text)
            .expect("a bound name is in buffer_method_name_static");
        assert_eq!(
            name_ptr,
            static_name.as_ptr(),
            "{arm} {text}: the closure must capture the 'static literal"
        );
        assert_ne!(
            name_ptr, key_interior,
            "{arm} {text}: the closure captured the KEY STRING's interior"
        );
        assert_eq!(
            std::slice::from_raw_parts(name_ptr, name_len),
            name,
            "{arm} {text}: the captured name must spell the method"
        );
    }
    assert!(
        !must_bind || bound > 0,
        "{arm}: no name produced a bound closure"
    );
}

/// ★ The regression. A method read off a KeyObject cell that falls back to a
/// bound closure must not hand the closure the key string's interior.
#[test]
fn a_bound_buffer_method_never_captures_the_key_strings_interior() {
    let _guard = GcTestIsolationGuard::new();

    unsafe {
        let cell = key_cell();
        assert_bound_names_are_static("by name", true, |key| {
            f64::from_bits(
                crate::object::js_object_get_field_by_name(cell as *const crate::ObjectHeader, key)
                    .bits(),
            )
        });
    }
}

/// A Buffer reads `hasOwnProperty`, by name and by computed key, as the very
/// function its prototype chain holds: no closure, so no name to capture.
#[test]
fn a_byte_view_method_read_binds_no_name() {
    let _guard = GcTestIsolationGuard::new();

    unsafe {
        let buf = crate::buffer::buffer_alloc(8);
        let view = crate::value::js_nanbox_pointer(buf as i64);
        let key = crate::string::js_string_from_bytes(b"hasOwnProperty".as_ptr(), 14);
        let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
        let proto = crate::object::js_object_get_prototype_of(view);
        let held = crate::object::method_call::spec_get_value(proto, b"hasOwnProperty");
        let read =
            crate::object::js_object_get_field_by_name(buf as *const crate::ObjectHeader, key);
        assert_eq!(
            read.bits(),
            held.to_bits(),
            "a read by name is the chain's function"
        );
        let computed =
            crate::object::js_object_get_index_polymorphic(view.to_bits() as i64, key_value);
        assert_eq!(
            computed.to_bits(),
            held.to_bits(),
            "so is a computed-key read"
        );
        let addr = crate::value::js_nanbox_get_pointer(computed) as usize;
        assert_ne!(
            (*(addr as *const crate::ClosureHeader)).code(),
            crate::closure::BOUND_METHOD_FUNC_PTR,
            "and it is no closure bound to the name"
        );
    }
}

/// The same contract for the computed-key arm (`cell[k]`), whose name came
/// from a local `String`, dangling on return with no collection required.
/// A KeyObject cell's computed read answers before that arm in this setup,
/// so no bind is required here; a Buffer's computed read is the chain's
/// function ([`a_byte_view_method_read_binds_no_name`]).
#[test]
fn a_computed_key_buffer_method_never_captures_a_temporary() {
    let _guard = GcTestIsolationGuard::new();

    unsafe {
        let cell = key_cell();
        let handle = crate::value::js_nanbox_pointer(cell as i64).to_bits() as i64;
        assert_bound_names_are_static("computed key", false, |key| {
            let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
            crate::object::js_object_get_index_polymorphic(handle, key_value)
        });
    }
}

/// #10527: `Buffer.prototype` methods read off a Buffer instance (both dot
/// access and computed-key access) return the canonical `Buffer.prototype`
/// closure — identical across repeated reads and across instances, with no
/// per-read bound closure or captured key pointer.
#[test]
fn buffer_prototype_method_reads_return_canonical_prototype_closure() {
    crate::typedarray_hook_slots::install();
    let _guard = GcTestIsolationGuard::new();

    let b1 = crate::buffer::buffer_alloc(8);
    let b2 = crate::buffer::buffer_alloc(8);
    let key = crate::string::js_string_from_bytes(b"readUInt8".as_ptr(), 9);
    let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());

    let proto = crate::value::JSValue::from_bits(
        crate::object::native_module::buffer_original_prototype_value().to_bits(),
    )
    .as_pointer::<crate::ObjectHeader>();
    let proto_fn = crate::object::js_object_get_field_by_name(proto, key);

    let dot1 = crate::object::js_object_get_field_by_name(b1 as *const crate::ObjectHeader, key);
    let dot2 = crate::object::js_object_get_field_by_name(b2 as *const crate::ObjectHeader, key);
    let comp1 = crate::value::JSValue::from_bits(
        crate::object::js_object_get_index_polymorphic(
            crate::value::js_nanbox_pointer(b1 as i64).to_bits() as i64,
            key_value,
        )
        .to_bits(),
    );
    let comp2 = crate::value::JSValue::from_bits(
        crate::object::js_object_get_index_polymorphic(
            crate::value::js_nanbox_pointer(b2 as i64).to_bits() as i64,
            key_value,
        )
        .to_bits(),
    );

    assert!(proto_fn.is_pointer());
    assert_eq!(dot1.bits(), proto_fn.bits());
    assert_eq!(dot2.bits(), proto_fn.bits());
    assert_eq!(comp1.bits(), proto_fn.bits());
    assert_eq!(comp2.bits(), proto_fn.bits());
}

/// LIVENESS for the two above: they only mean something if the captured
/// pointer is genuinely stable, so pin the property the fix relies on — the
/// `'static` lookup returns the LITERAL out of its own list, never a borrow of
/// the caller's bytes. A future edit that "simplifies" it to `Some(name)`
/// compiles and passes every behavioural test on a lucky allocator; it fails
/// here.
#[test]
fn the_static_method_name_lookup_does_not_borrow_its_argument() {
    let owned = String::from("readUInt8");
    let found =
        crate::object::buffer_method_name_static(&owned).expect("readUInt8 is a Buffer method");

    assert_ne!(
        found.as_ptr(),
        owned.as_ptr(),
        "the lookup returned a borrow of its argument — the whole point is a \
         pointer that outlives the caller's storage"
    );
    assert_eq!(found, "readUInt8");
    assert_eq!(
        found.as_ptr(),
        crate::object::buffer_method_name_static("readUInt8")
            .unwrap()
            .as_ptr(),
        "every caller must get the SAME static literal, whatever storage its \
         own copy of the name lives in"
    );
    assert!(
        crate::object::buffer_method_name_static("notAMethod").is_none(),
        "and a non-method must not resolve"
    );
}
