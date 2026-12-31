//! Annex B accessor methods (`__defineGetter__`/`__lookupSetter__` etc.) and
//! the raw own-field read `js_object_get_own_field_or_undef`.
use super::*;
// Disambiguate the two in-scope `value_is_callable` globs (object_ops'
// `descriptor_helpers` via `super::*` and `object`'s `instanceof` via
// `super::super::*`): this module wants the `descriptor_helpers` (unsafe)
// version, matching the pre-split object_ops-local resolution.
use super::descriptor_helpers::value_is_callable;

/// `Object.prototype.__defineGetter__(key, getter)` (Annex B §B.2.2.2).
/// Installs an accessor with the given getter and `enumerable: true,
/// configurable: true`. A non-callable getter throws a TypeError. Returns
/// `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_define_getter(this: f64, key: f64, getter: f64) -> f64 {
    unsafe { define_accessor_annexb(this, key, getter, true) }
}

/// `Object.prototype.__defineSetter__(key, setter)` (Annex B §B.2.2.3).
#[unsafe(no_mangle)]
pub extern "C" fn js_object_define_setter(this: f64, key: f64, setter: f64) -> f64 {
    unsafe { define_accessor_annexb(this, key, setter, false) }
}

/// Shared `__defineGetter__`/`__defineSetter__` body. Builds an accessor
/// descriptor `{ [get|set]: func, enumerable: true, configurable: true }` and
/// delegates to `js_object_define_property`, so the function's `this`-binding
/// and the closure/class-ref/symbol-key paths all behave like a normal
/// accessor define.
unsafe fn define_accessor_annexb(this: f64, key: f64, func: f64, is_getter: bool) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    if !value_is_callable(func) {
        let which = if is_getter {
            "__defineGetter__"
        } else {
            "__defineSetter__"
        };
        throw_object_type_error(format!("Object.prototype.{which}: Expecting function").as_bytes());
    }
    let desc = js_object_alloc(0, 3);
    if desc.is_null() {
        return undef;
    }
    let field = if is_getter { "get" } else { "set" };
    let fkey = crate::string::js_string_from_bytes(field.as_ptr(), field.len() as u32);
    js_object_set_field_by_name(desc, fkey, func);
    let true_v = f64::from_bits(crate::value::JSValue::bool(true).bits());
    let enum_key = crate::string::js_string_from_bytes(b"enumerable".as_ptr(), 10);
    js_object_set_field_by_name(desc, enum_key, true_v);
    let cfg_key = crate::string::js_string_from_bytes(b"configurable".as_ptr(), 12);
    js_object_set_field_by_name(desc, cfg_key, true_v);
    let desc_val = f64::from_bits(crate::value::JSValue::pointer(desc as *const u8).bits());
    js_object_define_property(this, key, desc_val);
    undef
}

/// `Object.prototype.__lookupGetter__(key)` (Annex B §B.2.2.4). Walks the
/// receiver's own + prototype chain; returns the getter of the first own
/// accessor property found (or `undefined`).
#[unsafe(no_mangle)]
pub extern "C" fn js_object_lookup_getter(this: f64, key: f64) -> f64 {
    unsafe { lookup_accessor_annexb(this, key, true) }
}

/// `Object.prototype.__lookupSetter__(key)` (Annex B §B.2.2.5).
#[unsafe(no_mangle)]
pub extern "C" fn js_object_lookup_setter(this: f64, key: f64) -> f64 {
    unsafe { lookup_accessor_annexb(this, key, false) }
}

/// Shared `__lookupGetter__`/`__lookupSetter__` body. Walks own + proto chain
/// via `getOwnPropertyDescriptor`/`getPrototypeOf`; the first own property
/// found stops the walk — its `get`/`set` field is returned (`undefined` for a
/// data property or the opposite-only accessor case).
unsafe fn lookup_accessor_annexb(this: f64, key: f64, want_getter: bool) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    // Every step below can allocate, and a proxy trap runs user code.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cur = scope.root_nanbox_f64(this);
    let key = scope.root_nanbox_f64(key);
    let desc = scope.root_nanbox_f64(undef);
    let field = if want_getter { "get" } else { "set" };
    // Cap the walk so a pathological/cyclic prototype can't spin forever.
    for _ in 0..100_000 {
        let jv = crate::value::JSValue::from_bits(cur.get_nanbox_u64());
        if jv.is_null() || jv.is_undefined() {
            return undef;
        }
        desc.set_nanbox_f64(js_object_get_own_property_descriptor(
            cur.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ));
        if desc.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
            let fkey = crate::string::js_string_from_bytes(field.as_ptr(), field.len() as u32);
            let desc_ptr = extract_obj_ptr(desc.get_nanbox_f64());
            if desc_ptr.is_null() {
                return undef;
            }
            let v = js_object_get_field_by_name(desc_ptr as *const ObjectHeader, fkey);
            return f64::from_bits(v.bits());
        }
        cur.set_nanbox_f64(js_object_get_prototype_of(cur.get_nanbox_f64()));
    }
    undef
}

/// Issue #620: returns the OWN-property value at `name` if one exists in the
/// receiver's own keys_array (a string-keyed data property), otherwise
/// returns TAG_UNDEFINED. Used by class-method dispatch to detect override
/// patterns like `this.method = X` (hono's SmartRouter.match rebinds itself
/// on first call). Distinct from `js_object_get_field_by_name` because it
/// does NOT walk the class vtable's getter chain — we only want a raw own
/// data-property read, not a side-effecting getter invocation.
///
/// # Perry-GC leaf contract (#9480)
///
/// Codegen keeps dispatch operands in SSA across this probe, so this helper
/// must not allocate in the Perry heap, poll the collector, throw, or re-enter
/// generated JavaScript. Keep the keys walk on the validated dense-array
/// representation below: the generic `js_array_length` / `js_array_get`
/// entry points have lazy/exotic/accessor paths and therefore cannot support
/// that call-effect certification. Shape-table and overflow-table reads may
/// initialize or consult Rust/TLS storage, but raw system allocation cannot
/// arm Perry's collector. This is `extern "C"` (not `C-unwind`) and contains no
/// explicit panic/throw path, so it cannot unwind back into generated code.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_own_field_or_undef(
    obj_value: f64,
    name_ptr: *const u8,
    name_len: usize,
) -> f64 {
    const TAG_UNDEF: u64 = 0x7FFC_0000_0000_0001;
    if name_ptr.is_null() {
        return f64::from_bits(TAG_UNDEF);
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        // Reject anything in the native / Web-Fetch small-handle band (see
        // `value::addr_class`). Headers/Request/Response/Blob and node:http
        // handles are NaN-boxed POINTER_TAG values holding a small registry
        // id, not heap object pointers. The old `< 0x10000` floor let a
        // Headers handle (first id = 0x40000) through; this fn then
        // dereferenced `[handle - GC_HEADER_SIZE]` as a GcHeader and
        // segfaulted. macOS's `is_valid_obj_ptr` floor (0x200_0000_0000)
        // masked this, but on Linux/Android/iOS the floor is 0x1000, so the
        // bad deref reached.
        if !crate::value::addr_class::is_plausible_heap_addr(obj as usize) {
            return f64::from_bits(TAG_UNDEF);
        }
        let gc_header =
            (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_object!((*gc_header).obj_type) {
            return f64::from_bits(TAG_UNDEF);
        }
        let keys_view = crate::object::object_keys(obj);
        let keys = keys_view.arr();
        if keys.is_null() {
            return f64::from_bits(TAG_UNDEF);
        }
        let keys_ptr = keys as usize;
        if (keys_ptr as u64) >> 48 != 0 || keys_ptr < 0x10000 {
            return f64::from_bits(TAG_UNDEF);
        }
        let keys_gc =
            (keys as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if !matches!(
            (*keys_gc).obj_type,
            crate::gc_array_type_pat!() | crate::gc::GC_TYPE_OVERFLOW
        ) || (*keys_gc).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return f64::from_bits(TAG_UNDEF);
        }
        let key_bytes = std::slice::from_raw_parts(name_ptr, name_len);
        // A shape descriptor's keys edge is a live, dense GC_TYPE_ARRAY. Read
        // its representation directly so this leaf never enters the generic
        // array accessors (which can materialize lazy arrays or dispatch an
        // accessor). A forwarded edge is rejected above rather than resolved:
        // the collector rewrites the descriptor's traced `keys` slot, so a
        // live descriptor never legitimately retains the old stub.
        let key_count = keys_view.count() as usize;
        if key_count > (*keys).capacity as usize {
            return f64::from_bits(TAG_UNDEF);
        }
        // A long list is asked through its index, and only the key found is
        // looked at: a scan per key takes quadratic time.
        let positions = if key_count >= crate::object::KEYS_INDEX_THRESHOLD as usize {
            match crate::object::keys_find_property_slot_by_bytes(
                keys_view,
                key_count as u32,
                key_bytes,
            ) {
                Some(slot) => slot as usize..slot as usize + 1,
                None => return f64::from_bits(TAG_UNDEF),
            }
        } else {
            0..key_count
        };
        let key_slots = crate::object::keys_array_dense_slots(keys).0;
        for i in positions {
            let key_val = crate::JSValue::from_bits((*key_slots.add(i)).to_bits());
            // #1781: SSO-aware match by byte slice — the
            // own-property-or-undef path was the route through which
            // hono's `c.req.X` dispatch decided to invoke the vtable
            // getter, and pre-fix a SSO-stored `X` was invisible here.
            if crate::string::js_string_key_matches_bytes(key_val, key_bytes) {
                // An accessor key's slot holds its accessor pair, never a
                // data value (`accessor_pair.rs`).
                if crate::object::key_attrs::key_is_accessor_at(keys, i as u32) {
                    return f64::from_bits(TAG_UNDEF);
                }
                let val = crate::object::field_get_set::js_object_get_key_field(obj, i as u32);
                // A slot holding the hole is an absent optional key.
                if val.bits() == crate::value::TAG_HOLE {
                    return f64::from_bits(TAG_UNDEF);
                }
                return f64::from_bits(val.bits());
            }
        }
        f64::from_bits(TAG_UNDEF)
    }
}
