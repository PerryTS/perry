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
    ctor: f64,
    this_value: f64,
    instance: f64,
    new_target: f64,
) -> Option<f64> {
    // Only the legacy path: a `new`-invocation (new.target present) always
    // returns the fresh instance.
    if new_target.to_bits() != crate::value::TAG_UNDEFINED {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_handle = scope.root_nanbox_f64(this_value);
    let inst_handle = scope.root_nanbox_f64(instance);
    // `? OrdinaryHasInstance(ctor, this)`: false for a non-Object `this`.
    if !crate::object::instanceof::ordinary_has_instance_prototype_walk(
        this_handle.get_nanbox_f64(),
        ctor,
    ) {
        return None;
    }
    let fallback_sym = scope.root_nanbox_f64(crate::symbol::intl_legacy_constructed_symbol());
    let desc = crate::object::object_ops::DescView::data(
        &scope,
        inst_handle.get_nanbox_f64(),
        false,
        false,
        false,
    );
    unsafe {
        if !crate::object::object_ops::define_own_property_decoded(
            &scope,
            &this_handle,
            &fallback_sym,
            &desc,
        ) {
            crate::object::object_ops::throw_definition_rejected(
                &scope,
                &this_handle,
                &fallback_sym,
            );
        }
    }
    Some(this_handle.get_nanbox_f64())
}
