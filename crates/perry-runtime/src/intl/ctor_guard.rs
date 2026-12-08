//! Shared `[[Construct]]`-only checks and `new.target`-aware prototype
//! resolution used by the Intl service constructors (#5835). Split out of
//! `intl.rs` to keep that file under the repository's 2,000-line gate.

use crate::closure::ClosureHeader;
use crate::object::{js_object_get_field_by_name_f64, ObjectHeader};
use crate::string::js_string_from_bytes;
use crate::value::JSValue;

const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

/// `new.target` of the activation of the constructor `closure` that is just
/// starting: `undefined` for a plain `[[Call]]`. A constructor reads it first,
/// before it runs user code, and once: the answer is spent by the read.
///
/// The runtime's `new.target` cell is the innermost construction's, so a plain
/// call made inside another constructor's body (`Intl.DateTimeFormat()`,
/// `Intl.Collator.call(this)`) reads that constructor there.
pub(super) fn own_new_target(closure: *const ClosureHeader) -> f64 {
    if crate::object::take_construct_callee(closure) {
        crate::object::js_new_target_get()
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }
}

/// `GetPrototypeFromConstructor(new.target, "%<Ctor>Prototype%")`: a
/// `Reflect.construct(Intl.X, args, CustomCtor)` call should install
/// `CustomCtor.prototype` on the result (test262 `ctor-custom-prototype.js`),
/// falling back to the invoked closure's own `"prototype"` when `new.target`
/// is absent (a plain call) or its `prototype` isn't an object. `new_target`
/// is the activation's [`own_new_target`].
pub(super) fn constructor_target_prototype(closure: *const ClosureHeader, new_target: f64) -> f64 {
    let bits = new_target.to_bits();
    if (bits & !POINTER_MASK) == POINTER_TAG {
        let raw = (bits & POINTER_MASK) as usize;
        if raw != 0 {
            let key = js_string_from_bytes(b"prototype".as_ptr(), b"prototype".len() as u32);
            let proto = js_object_get_field_by_name_f64(raw as *const ObjectHeader, key);
            if JSValue::from_bits(proto.to_bits()).is_pointer() {
                return proto;
            }
        }
    }
    crate::closure::closure_get_dynamic_prop(closure as usize, "prototype")
}

/// `Intl.<X>` is `[[Construct]]`-only per ECMA-402 (unlike the legacy
/// factory-pattern `NumberFormat`/`DateTimeFormat`/`Collator`): a bare call
/// or `.call(obj)` must throw a `TypeError` rather than silently `new`-ing.
/// `new_target` is the activation's [`own_new_target`].
pub(super) fn require_new_target(name: &str, new_target: f64) {
    if new_target.to_bits() == crate::value::TAG_UNDEFINED {
        super::throw_type_error(&format!("Constructor Intl.{name} requires 'new'"));
    }
}

/// True when `receiver`'s prototype chain contains `Ctor.prototype` — the
/// `OrdinaryHasInstance(constructor, receiver)` test used by ChainNumberFormat /
/// ChainDateTimeFormat. Walks the full runtime prototype chain via
/// `js_object_get_prototype_of` (covering declared subclass prototypes in
/// `CLASS_DECL_PROTOTYPE_OBJECTS`, `Object.create` prototypes, static
/// prototypes, and Proxy `getPrototypeOf` traps), bounded to avoid a
/// cyclic-proto hang and rooted across every step.
fn receiver_on_constructor_chain(
    scope: &crate::gc::RuntimeHandleScope,
    receiver: &crate::gc::RuntimeHandle<'_>,
    closure: *const ClosureHeader,
) -> bool {
    let ctor_proto = scope.root_nanbox_f64(crate::closure::closure_get_dynamic_prop(
        closure as usize,
        "prototype",
    ));
    if super::subclass::proto_identity_addr(ctor_proto.get_nanbox_f64()) == 0 {
        return false;
    }
    let cur = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
        receiver.get_nanbox_f64(),
    ));
    for _ in 0..64 {
        if JSValue::from_bits(cur.get_nanbox_u64()).is_null() {
            return false;
        }
        let cur_addr = super::subclass::proto_identity_addr(cur.get_nanbox_f64());
        if cur_addr == 0 {
            return false;
        }
        let target = super::subclass::proto_identity_addr(ctor_proto.get_nanbox_f64());
        if cur_addr == target {
            return true;
        }
        let next = crate::object::js_object_get_prototype_of(cur.get_nanbox_f64());
        cur.set_nanbox_f64(next);
    }
    false
}

/// ChainNumberFormat / ChainDateTimeFormat (ECMA-402 normative-optional): when a
/// legacy Intl service constructor is invoked as a *plain function* (no `new`)
/// whose `this` is an object on the constructor's prototype chain, define the
/// freshly-built internal `instance` under `%Intl%.[[FallbackSymbol]]` on `this`
/// via `DefinePropertyOrThrow` (non-writable / non-enumerable / non-configurable)
/// and return `this`. Returns `Some(this)` when the chain applied, else `None`
/// so the caller returns the plain instance.
///
/// V8/Node implement this for `NumberFormat` and `DateTimeFormat` only —
/// `Intl.Collator` ignores its this-value and always returns a fresh object
/// (test262 `Collator/this-value-ignored.js`), so the caller must not invoke
/// this for the Collator kind.
pub(super) fn chain_legacy_constructed(
    closure: *const ClosureHeader,
    this_value: f64,
    instance: f64,
    new_target: f64,
) -> Option<f64> {
    // Only the legacy path: a `new`-invocation (new.target present) always
    // returns the fresh instance.
    if new_target.to_bits() != crate::value::TAG_UNDEFINED {
        return None;
    }
    let jv = JSValue::from_bits(this_value.to_bits());
    // `this` must be an Object (OrdinaryHasInstance step 3).
    if jv.is_null()
        || jv.is_undefined()
        || jv.is_bool()
        || jv.is_any_string()
        || jv.is_bigint()
        || unsafe { crate::symbol::js_is_symbol(this_value) != 0 }
        || !jv.is_pointer()
    {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_handle = scope.root_nanbox_f64(this_value);
    let inst_handle = scope.root_nanbox_f64(instance);
    if !receiver_on_constructor_chain(&scope, &this_handle, closure) {
        return None;
    }
    let fallback_sym = scope.root_nanbox_f64(crate::symbol::intl_legacy_constructed_symbol());
    // Null-prototype descriptor: `decode_property_descriptor` reads inherited
    // fields, so an `Object.prototype.get`/`set` would otherwise leak in.
    // Not reachable today (built-in prototypes are add-locked in a compiled
    // program); this keeps the descriptor independent of that lock.
    let desc = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto_ordinary(4));
    desc.with_mut_ptr(|d| super::set_field(d, "value", inst_handle.get_nanbox_f64()));
    desc.with_mut_ptr(|d| super::set_field(d, "writable", super::bool_value(false)));
    desc.with_mut_ptr(|d| super::set_field(d, "enumerable", super::bool_value(false)));
    desc.with_mut_ptr(|d| super::set_field(d, "configurable", super::bool_value(false)));
    let desc_val =
        desc.with_mut_ptr(|d: *mut ObjectHeader| crate::value::js_nanbox_pointer(d as i64));
    crate::object::js_object_define_property(
        this_handle.get_nanbox_f64(),
        fallback_sym.get_nanbox_f64(),
        desc_val,
    );
    Some(this_handle.get_nanbox_f64())
}
