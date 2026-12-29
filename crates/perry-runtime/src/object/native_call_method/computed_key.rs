//! `obj[key](args)` with a runtime key: the entries of the computed-key
//! method call, plain and spread. The member is read by the key's kind
//! (index, name, Symbol); a name goes on to the by-name tower.

use super::*;

/// The numeric property key of an `obj[key](...)` call, as the raw `f64` index
/// `js_object_get_index_polymorphic` consumes, or `None` when `key` is not a
/// number. Both representations a numeric key can arrive in are accepted: a
/// plain IEEE double (what a boxed `Any` capture reads back as — the #6328
/// async-loop shape) and a NaN-boxed INT32 (the i32 loop-counter lowering).
#[inline]
fn numeric_index_key(key: JSValue) -> Option<f64> {
    // `is_number` accepts every non-Perry-tagged bit pattern, NaN included; a
    // NaN key is not an index and would only make the polymorphic read return
    // `undefined`, so screen it out here rather than paying for the probe.
    let raw = f64::from_bits(key.bits());
    (key.is_number() && !raw.is_nan()).then_some(raw)
}

/// Dispatch `obj[key](args)` where `key` is a *runtime value* whose static type
/// is not provably a string (`cur._op`, `arr[i]`, a `let`-rebound key, etc.).
///
/// JS binds `this = obj` for any `obj[k](...)` call regardless of how `k` is
/// computed. The static-string fast path (`js_native_call_method_str_key`)
/// covers literal/typed-string keys; this is the dynamic-key sibling. Without
/// it, codegen fell through to a plain closure-call that dropped `this`, so a
/// method stored as a class *field* (or any property closure) reached via a
/// dynamic key read `this === undefined`. This is the dispatch half of #321 —
/// effect's `FiberRuntime` op loop is exactly `this[(cur)._op](cur)`.
///
/// String keys delegate to the full `js_native_call_method` dispatch tower
/// (own-field scan + prototype/class-id chain, all `this`-binding). Symbol
/// keys read the symbol property; other keys go through the polymorphic index
/// read. In every case the resolved callable is invoked with `this` bound.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value(
    object: f64,
    key: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    native_call_method_value_inner(object, key, args_ptr, args_len, std::ptr::null())
}

/// [`js_native_call_method_value`] for a call site that names its callee
/// (`o[1]`): `callee_text` is null or a static NUL-terminated string the
/// not-a-function TypeError prints.
///
/// # Safety
/// As [`js_native_call_method_value`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value_text(
    object: f64,
    key: f64,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    native_call_method_value_inner(object, key, args_ptr, args_len, callee_text)
}

/// Call `field` with `object` as its `this`; a site that names its callee
/// throws with that name when `field` is not callable.
///
/// # Safety
/// As [`js_native_call_method_value`].
pub(super) unsafe fn call_field_this(
    field: f64,
    object: f64,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if !callee_text.is_null()
        && !crate::object::value_is_callable(field)
        && !crate::proxy_hooks::proxy_wraps_callable(field)
    {
        crate::closure::throw_not_callable_named(callee_text);
    }
    crate::closure::native_call_value_this(
        field,
        crate::closure::JsThis::from_f64(object),
        args_ptr,
        args_len,
    )
}

/// The buffer of the arguments `args` roots, after code that can have
/// collected: the caller's own while no argument moved, else `moved`, filled
/// with the current values.
///
/// # Safety
/// `args_ptr` is the buffer `args` was made from.
unsafe fn current_args(
    args: crate::gc::RootedArgs<'_>,
    args_ptr: *const f64,
    moved: &mut Vec<f64>,
) -> *const f64 {
    if (0..args.len()).all(|i| args.at(i).to_bits() == (*args_ptr.add(i)).to_bits()) {
        return args_ptr;
    }
    *moved = args.to_vec();
    moved.as_ptr()
}

/// Is `object` an ordinary Array (GC header kind), not a Proxy or array-like?
fn receiver_is_plain_array(object: f64) -> bool {
    let v = JSValue::from_bits(object.to_bits());
    v.is_pointer()
        // SAFETY: `try_read_gc_header` validates the address before reading.
        && unsafe { crate::value::addr_class::try_read_gc_header(v.as_pointer::<u8>() as usize) }
            .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
}

/// The body of [`js_native_call_method_value`]; `callee_text` as
/// [`js_native_call_method_value_text`].
///
/// # Safety
/// As [`js_native_call_method_value`].
unsafe fn native_call_method_value_inner(
    object: f64,
    key: f64,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let key_jsval = JSValue::from_bits(key.to_bits());
    let is_symbol_key = crate::symbol::js_is_symbol(key) != 0;

    // #6328: NUMERIC key — `fns[i](x)`, `resolvers[i](i)`. `js_to_property_key`
    // canonicalizes the index to the string `"i"`, and the string branch below
    // hands that to `js_native_call_method`, which dispatches by *method name*:
    // own-field scan + prototype/class-id chain. An Array's ELEMENT storage is
    // none of those, so the lookup misses, the tower returns `undefined`, and
    // the call SILENTLY EVAPORATES — no throw, no diagnostic, exit code 0.
    //
    // Codegen only routes an `arr[i](...)` call here when it cannot prove `i`
    // numeric (`try_lower_index_get_call` bails to the array element-call
    // lowering when `is_numeric_expr` holds). Inside an async function it never
    // can: the async-to-generator transform turns every body local into a
    // boxed mutable capture typed `Any`, so `i` reads back as an untyped value
    // and the call lands here. That is why `await Promise.all(ps)` evaporated —
    // the `for (…) resolvers[i](i)` loop resolved nothing (#6328).
    //
    // Per spec `obj[k](...)` is Get(obj, k) then Call — the property READ wins.
    // Resolve the element/own value first and invoke it when the key names
    // something; only fall through to the name tower when it names nothing, so
    // a numerically-named vtable method (`class C { 3() {} }`) keeps working.
    if !is_symbol_key {
        if let Some(index) = numeric_index_key(key_jsval) {
            // The index entry takes a receiver HANDLE (clear top 16 bits =
            // a raw pointer); a Number receiver with that shape is handed
            // over as a Number the entry cannot read as an address.
            let receiver = crate::value::addr_class::number_receiver_for_dispatch(object);
            // The read can run a getter or a trap, and the name's string is
            // allocated: either can collect.
            let scope = crate::gc::RuntimeHandleScope::new();
            let object_handle = scope.root_nanbox_f64(object);
            let _buffer = unsafe { scope.hold_buffer(args_ptr, args_len) };
            let args = scope.root_args_raw(args_ptr, args_len);
            let field =
                crate::object::js_object_get_index_polymorphic(receiver.to_bits() as i64, index);
            let fv = JSValue::from_bits(field.to_bits());
            // An undefined answer may still name a numerically-named vtable
            // method below; an array has none, so its element read is the
            // whole [[Get]] and calling it throws the TypeError (#6328).
            if fv.is_undefined() || fv.is_null() {
                if receiver_is_plain_array(object_handle.get_nanbox_f64())
                    || crate::object::method_call::index_read_ran_code(
                        object_handle.get_nanbox_f64(),
                        key,
                    )
                {
                    crate::closure::throw_not_callable_named(callee_text);
                }
            } else {
                let mut moved = Vec::new();
                let args_ptr = current_args(args, args_ptr, &mut moved);
                let object = object_handle.get_nanbox_f64();
                return call_field_this(field, object, args_ptr, args_len, callee_text);
            }
            // A Number's property key is a string; its bytes are copied, since
            // the tower may collect.
            let name = JSValue::from_bits(crate::object::js_to_property_key(key).to_bits());
            let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            if let Some(bytes) = crate::string::js_string_key_bytes(name, &mut scratch) {
                let name = crate::string::OwnedStringBytes::copy_from_slice(bytes);
                let mut moved = Vec::new();
                let args_ptr = current_args(args, args_ptr, &mut moved);
                return native_call_method_tower(
                    object_handle.get_nanbox_f64(),
                    name.as_bytes().as_ptr() as *const i8,
                    name.as_bytes().len(),
                    args_ptr,
                    args_len,
                    callee_text,
                );
            }
        }
    }

    // #6935: on the non-symbol path `js_to_property_key` runs a user
    // `Symbol.toPrimitive` / `toString` / `valueOf` (and allocates for every
    // primitive key), so it can trigger a GC that **evacuates** the receiver.
    // `object` is a raw NaN-boxed Rust local held across it and is dereferenced
    // by every dispatch arm below. Root it and read it back through the handle.
    // The inert case (an already-heap string key) keeps the pre-fix shape so
    // the hot `obj[strKey](...)` dispatch pays nothing.
    let (property_key, object) =
        if is_symbol_key || crate::object::property_key_coercion_is_inert(key) {
            // A heap string is its own property key — `js_to_property_key`
            // returns the identical NaN-boxed bits without allocating — so the
            // pre-fix shape is preserved verbatim for the hot path.
            (key, object)
        } else {
            let scope = crate::gc::RuntimeHandleScope::new();
            let object_handle = scope.root_nanbox_u64(object.to_bits());
            let property_key = crate::object::js_to_property_key(key);
            (property_key, f64::from_bits(object_handle.get_nanbox_u64()))
        };
    if !is_symbol_key && crate::symbol::js_is_symbol(property_key) != 0 {
        return native_call_method_value_inner(
            object,
            property_key,
            args_ptr,
            args_len,
            callee_text,
        );
    }

    // String key (incl. SSO short strings): forward to the dispatch tower,
    // which both finds own-field closures and binds `this`.
    let property_key_jsval = JSValue::from_bits(property_key.to_bits());
    if property_key_jsval.is_any_string() {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if let Some(bytes) = crate::string::js_string_key_bytes(property_key_jsval, &mut scratch) {
            return native_call_method_tower(
                object,
                bytes.as_ptr() as *const i8,
                bytes.len(),
                args_ptr,
                args_len,
                callee_text,
            );
        }
    }

    // `str[Symbol.iterator]()` — a primitive string carries no symbol property
    // slot, so the symbol-property read below would return undefined. Route the
    // well-known iterator symbol on a string receiver to the string method
    // dispatcher, which builds a real String iterator object.
    if is_symbol_key {
        let iter_wk = crate::symbol::well_known_symbol("iterator");
        let is_iterator_symbol = !iter_wk.is_null() && {
            let iter_f64 = f64::from_bits(JSValue::pointer(iter_wk as *const u8).bits());
            crate::symbol::sym_key_from_f64(key) == crate::symbol::sym_key_from_f64(iter_f64)
        };
        if is_iterator_symbol {
            let obj_val = JSValue::from_bits(object.to_bits());
            if obj_val.is_any_string() {
                // `str[Symbol.iterator]()` — a primitive string carries no symbol
                // property slot, so route to the string method dispatcher which
                // builds a real String iterator object.
                let name = b"Symbol.iterator";
                return js_native_call_method(
                    object,
                    name.as_ptr() as *const i8,
                    name.len(),
                    args_ptr,
                    args_len,
                );
            }
            if obj_val.is_pointer() {
                let obj = obj_val.as_pointer::<ObjectHeader>();
                // `arguments[Symbol.iterator]()` with the member the object
                // was born with; any other member is called below.
                if !obj.is_null()
                    && crate::object::is_arguments_object(obj)
                    && crate::object::arguments_iterate_as_born(obj)
                {
                    return crate::symbol::js_get_iterator(object);
                }
            }
        }
    }

    // Non-string key: read the property value, then invoke it with the
    // receiver as its `this`. The read can run a getter and the rebind below
    // allocates: either can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = scope.root_nanbox_f64(object);
    let key_handle = scope.root_nanbox_f64(key);
    let _buffer = unsafe { scope.hold_buffer(args_ptr, args_len) };
    let args = scope.root_args_raw(args_ptr, args_len);
    let field = if is_symbol_key {
        // A string or Symbol receiver reads its constructor's prototype.
        if JSValue::from_bits(object.to_bits()).is_any_string()
            || crate::symbol::js_is_symbol(object) != 0
        {
            crate::value::js_dyn_index_get(object, key)
        } else {
            crate::symbol::js_object_get_symbol_property(object, key)
        }
    } else {
        crate::object::js_object_get_index_polymorphic(object.to_bits() as i64, property_key)
    };
    let fv = JSValue::from_bits(field.to_bits());
    if fv.is_undefined() || fv.is_null() {
        crate::closure::throw_not_callable_named(callee_text);
    }

    // #321 (effect Context/Layer): a symbol-keyed method INHERITED via
    // `Object.create(proto)` is stored under the *prototype's* identity, and
    // object-literal computed-key methods bake their receiver into a reserved
    // `this` capture slot at construction time (see
    // `symbol.rs::js_object_set_symbol_method` /
    // `dynamic_props.rs::clone_closure_rebind_this`). So when `o = Object.create(P)`
    // resolves `o[SYM]()`, the closure we get back carries `this === P`, not
    // `this === o`, and the receiver argument alone can't override the baked-in slot.
    // When the symbol method is NOT an OWN property of the receiver (i.e. it was
    // inherited through the prototype chain), rebind its `this` slot to the
    // receiver before invoking. `clone_closure_rebind_this` is a no-op for
    // non-`captures_this` closures and for non-closure values, so own methods
    // (whose slot is already the receiver), effect's Tag-class symbol *statics*
    // (plain data values), and any closure that doesn't read `this` are all left
    // untouched — keeping the #1758/#36/#321 closure-proto-chain paths intact.
    let field = if is_symbol_key
        && !crate::symbol::has_own_symbol_property(
            object_handle.get_nanbox_f64(),
            key_handle.get_nanbox_f64(),
        ) {
        f64::from_bits(crate::closure::clone_closure_rebind_this(
            field.to_bits(),
            object_handle.get_nanbox_f64(),
        ))
    } else {
        field
    };

    let mut moved = Vec::new();
    let args_ptr = current_args(args, args_ptr, &mut moved);
    let object = object_handle.get_nanbox_f64();
    call_field_this(field, object, args_ptr, args_len, callee_text)
}

/// Apply form of `obj[key](...args)` — the spread-call sibling of
/// `js_native_call_method_value`. `key` is a *runtime value* (computed member
/// access, e.g. `receiver[prop](...args)`) and `args_array_handle` is a JS
/// array holding every regular + spread arg already concatenated by codegen.
///
/// Without this, a CallSpread whose callee is a computed member (`IndexGet`)
/// fell through to the plain closure-spread path (`js_closure_call_apply_with_spread`)
/// which dropped `this`, so the invoked method saw `this` = a field-less
/// prototype stub instead of `obj` (NestJS `receiver[prop](...args)` inside its
/// exception-zone proxy — the instance's data fields and inherited methods all
/// read as `undefined`). Materialise the array to a temp buffer and forward to
/// `js_native_call_method_value`, which resolves the method by key and binds
/// `this = obj`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value_apply(
    object: f64,
    key: f64,
    args_array_handle: i64,
) -> f64 {
    js_native_call_method_value_apply_text(object, key, args_array_handle, std::ptr::null())
}

/// [`js_native_call_method_value_apply`] for a call site that names its
/// callee, as [`js_native_call_method_value_text`].
///
/// # Safety
/// As [`js_native_call_method_value_apply`]; `callee_text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value_apply_text(
    object: f64,
    key: f64,
    args_array_handle: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let arr = args_array_handle as *const crate::array::ArrayHeader;
    let len = if arr.is_null() {
        0
    } else {
        crate::array::js_array_length(arr) as usize
    };
    let buf: crate::gc::HeldValues = (0..len)
        .map(|i| crate::array::js_array_get_f64(arr, i as u32))
        .collect();
    let (args_ptr, args_len) = if buf.is_empty() {
        (std::ptr::null::<f64>(), 0_usize)
    } else {
        (buf.as_ptr(), buf.len())
    };
    native_call_method_value_inner(object, key, args_ptr, args_len, callee_text)
}
