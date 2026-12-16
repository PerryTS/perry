//! Iterator-protocol → array converter.
use super::*;

/// Materialize an arbitrary iterable into a plain Array, used by the
/// `for...of` desugar when the receiver's static type can NOT be proven
/// (an `any`-typed property, an untyped JS-source value, etc.). The HIR
/// loop iterates the returned array by index (`for (i=0; i<arr.length;
/// i++) item = arr[i]`), so this helper must hand back an Array whose
/// elements are exactly what `for...of` would yield in JS:
///
///   * Array / lazy-array  → returned unchanged (no copy; the index
///                           loop reads it directly).
///   * Map                 → array of `[key, value]` pair arrays
///                           (matches `map[Symbol.iterator]()` ===
///                           `map.entries()`), so `for (const [k,v] of
///                           m)` destructures correctly.
///   * Set                 → array of values.
///   * String              → array of code-point substrings (JS spreads
///                           a string by code point, not UTF-16 unit).
///   * anything else        → drive the iterator protocol: obtain the
///                           default iterator via `js_get_iterator`
///                           (custom `[Symbol.iterator]`, perry
///                           generator objects, …) and collect `.value`s
///                           with [`js_iterator_to_array`].
///
/// Returns a NaN-boxed (POINTER_TAG) Array JSValue. Returning the boxed
/// f64 (rather than a raw pointer) keeps the HIR `Stmt::Let` holder typed
/// as a normal array value so `.length` / `arr[i]` lower through the
/// usual array fast paths.
///
/// Refs #321 (effect Context/Layer iterate `for (const [tag, s] of
/// self.unsafeMap)` over an untyped Map).
/// The admission of a `for-of` whose source is annotated as a numeric typed
/// array (HIR `typedArrayForOfAdmits`): true when the value really is a typed
/// array of a numeric kind, so the loop may walk it by index and bind
/// Numbers. Anything else (an Array, a Set, a generator, a BigInt view, a
/// value that is not iterable) takes the loop's iterator-protocol arm, which
/// iterates it or throws node's TypeError.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_for_of_admits(value: f64) -> f64 {
    use crate::typedarray::{KIND_BIGINT64, KIND_BIGUINT64};
    let jsv = crate::value::JSValue::from_bits(value.to_bits());
    let numeric = jsv.is_pointer()
        && matches!(
            crate::byte_cell_support::lookup_typed_array_kind(
                (value.to_bits() & crate::value::POINTER_MASK) as usize
            ),
            Some(kind) if kind != KIND_BIGINT64 && kind != KIND_BIGUINT64
        );
    f64::from_bits(if numeric {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_for_of_to_array(val_f64: f64) -> f64 {
    use crate::gc::{GcHeader, GC_HEADER_SIZE, GC_TYPE_LAZY_ARRAY, GC_TYPE_MAP, GC_TYPE_SET};
    use crate::value::{js_nanbox_pointer, JSValue};

    let jsv = JSValue::from_bits(val_f64.to_bits());
    if let Some(entries) = entries_array_for_small_handle_value(val_f64) {
        return js_nanbox_pointer(entries as i64);
    }

    // `class X extends Map | Set` instance — iterate its hidden backing
    // collection (`for (const [k,v] of mapSubclass)` / `for (const v of
    // setSubclass)`). Map yields `[k, v]` pairs (=== `.entries()`), Set yields
    // values, matching the builtins' default `[Symbol.iterator]`. Skipped when
    // the subclass overrides `[Symbol.iterator]` so the override drives `for…of`.
    match crate::object::map_set_subclass::subclass_backing_for_default_iteration(val_f64) {
        Some(crate::object::map_set_subclass::CollectionBacking::Map(m)) => {
            let arr = js_map_entries_for_for_of(m as i64);
            return js_nanbox_pointer(arr as i64);
        }
        Some(crate::object::map_set_subclass::CollectionBacking::Set(s)) => {
            let arr = js_set_to_array_for_for_of(s as i64);
            return js_nanbox_pointer(arr as i64);
        }
        None => {}
    }

    // Strings: iterate by code point. `is_any_string` covers both heap
    // STRING_TAG and inline SSO short strings. `js_get_string_pointer_unified`
    // returns a real `*const StringHeader` for either representation
    // (materializing SSO onto the heap); re-box with STRING_TAG so
    // `js_string_to_char_array` (which masks POINTER_MASK off the bits)
    // reads it correctly. The resulting array yields single-char
    // substrings exactly like `for (const c of "abc")`.
    if jsv.is_any_string() {
        let str_ptr = crate::value::js_get_string_pointer_unified(val_f64);
        let str_bits = crate::value::STRING_TAG | (str_ptr as u64 & crate::value::POINTER_MASK);
        let arr_i64 = crate::string::js_string_to_char_array(str_bits as i64);
        return js_nanbox_pointer(arr_i64);
    }

    // #6454: a class DECLARATION is an INT32-tagged ClassRef whose low bits are
    // the class id — `js_nanbox_get_pointer` below would misread that id as a
    // heap address and the GC-header sniff would dereference `id - 8`. Resolve
    // its (possibly inherited, #36/#321) `[Symbol.iterator]` and drive it;
    // a class with none is not iterable, exactly like node
    // (`for (const x of Plain) {}` → TypeError). Must run BEFORE the raw-pointer
    // logic below.
    if crate::object::class_ref_id(val_f64).is_some() {
        if crate::symbol::class_ref_resolves_iterator(val_f64) {
            let iter = crate::symbol::js_get_iterator(val_f64);
            let arr = js_iterator_to_array(iter);
            return js_nanbox_pointer(arr as i64);
        }
        throw_not_iterable(val_f64);
    }

    // Non-pointer scalars (number/bool/null/undefined/symbol) are not
    // iterable. Per ECMA-262 §13.7.5.13 (ForIn/OfHeadEvaluation →
    // GetIterator → ToObject/GetMethod) these MUST throw a TypeError:
    // `for (x of null)`, `for (x of 37)`, `for (x of false)` all reject
    // (language/statements/for-of/head-expr-to-obj,
    // head-expr-primitive-iterator-method). Web Streams are async-iterable
    // only, so plain `for...of` rejects them here too.
    let raw_ptr = crate::value::js_nanbox_get_pointer(val_f64);
    if raw_ptr == 0 {
        throw_not_iterable(val_f64);
    }

    // Proxy ids are not heap headers. Use the same trapped iterator as spread.
    if let Some(proxy) = array_ptr_as_proxy(raw_ptr as *const ArrayHeader) {
        return js_nanbox_pointer(
            js_iterator_to_array(crate::symbol::js_get_iterator(proxy)) as i64
        );
    }

    // Inspect the GC header's object kind to dispatch Array / Map / Set
    // without consulting any static type.
    let obj_type = unsafe {
        let gc_header = (raw_ptr as *const u8).sub(GC_HEADER_SIZE) as *const GcHeader;
        (*gc_header).obj_type
    };

    match obj_type {
        // Already an array: return unchanged — the index loop reads it in
        // place, no allocation. Lazy arrays are arrays from the iterator's
        // perspective and `js_array_length` / indexing materialize lazily.
        t if crate::gc_type_is_array!(t) || t == GC_TYPE_LAZY_ARRAY => val_f64,
        // Map → `[k, v]` pair array (=== `map.entries()` spread).
        GC_TYPE_MAP => {
            let arr = js_map_entries_for_for_of(raw_ptr);
            js_nanbox_pointer(arr as i64)
        }
        // Set → values array.
        GC_TYPE_SET => {
            let arr = js_set_to_array_for_for_of(raw_ptr);
            js_nanbox_pointer(arr as i64)
        }
        // Generic objects / generator objects / anything carrying a
        // custom `[Symbol.iterator]` or a `.next()`: walk the synchronous
        // iterator protocol. `js_get_iterator` returns the operand's
        // `Symbol.iterator()` result when iterable, or the operand unchanged
        // when it already is an iterator (perry generators). Plain `for...of`
        // must not fall back to `Symbol.asyncIterator`; async-only stream
        // values belong to the dedicated `for await...of` lowering.
        _ => {
            let iter = crate::symbol::js_get_iterator(val_f64);
            let arr = if iter.to_bits() != val_f64.to_bits() {
                js_iterator_to_array(iter)
            } else if is_builtin_iterator_class_id(raw_ptr as usize) {
                js_iterator_to_array(iter)
            } else if has_named_next(iter) {
                js_iterator_to_array(iter)
            } else {
                throw_not_iterable(val_f64);
            };
            js_nanbox_pointer(arr as i64)
        }
    }
}

pub(crate) fn entries_array_for_small_handle_value(value: f64) -> Option<*mut ArrayHeader> {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::HANDLE_TAG {
        return None;
    }
    entries_array_for_small_handle_id((bits & crate::value::POINTER_MASK) as i64)
}

pub(crate) fn entries_array_for_small_handle_id(id: i64) -> Option<*mut ArrayHeader> {
    if id <= 0 || !crate::value::addr_class::is_small_handle(id as usize) {
        return None;
    }
    let dispatch = crate::object::handle_method_dispatch()?;
    let prop = b"entries";
    let entries = unsafe { dispatch(id, prop.as_ptr(), prop.len(), std::ptr::null(), 0) };
    if entries.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    if js_array_is_array(entries).to_bits() != crate::value::TAG_TRUE {
        return None;
    }
    let ptr = crate::value::js_nanbox_get_pointer(entries) as *mut ArrayHeader;
    (!ptr.is_null()).then_some(ptr)
}

/// Thin wrappers so this module can reach the Map/Set materializers
/// without importing their concrete header types (they live in sibling
/// runtime modules and take typed pointers). `raw_ptr` is the cleaned
/// payload pointer already extracted by `js_nanbox_get_pointer`.
#[inline]
fn js_map_entries_for_for_of(raw_ptr: i64) -> *mut ArrayHeader {
    crate::map::js_map_entries(raw_ptr as *const crate::map::MapHeader)
}

#[inline]
fn js_set_to_array_for_for_of(raw_ptr: i64) -> *mut ArrayHeader {
    crate::set::js_set_to_array(raw_ptr as *const crate::set::SetHeader)
}

fn is_callable_value(value: f64) -> bool {
    let raw = crate::value::js_nanbox_get_pointer(value);
    raw >= 0x10000 && crate::closure::is_closure_ptr(raw as usize)
}

fn named_field(value: f64, name: &[u8]) -> f64 {
    use crate::object::{js_object_get_field_by_name, ObjectHeader};
    use crate::string::js_string_from_bytes;
    use crate::value::{js_nanbox_get_pointer, TAG_UNDEFINED};

    let ptr = js_nanbox_get_pointer(value);
    if ptr == 0 {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let field = js_object_get_field_by_name(ptr as *const ObjectHeader, key);
    unsafe { f64::from_bits(std::mem::transmute::<_, u64>(field)) }
}

fn has_named_next(value: f64) -> bool {
    is_callable_value(named_field(value, b"next"))
}

fn boxed_promise_value(promise: *mut crate::promise::Promise) -> f64 {
    crate::value::js_nanbox_pointer(promise as i64)
}

/// PERRY_ITER_BT diagnostic: dump which throw site fired, the offending
/// value's decoded shape, and a native backtrace. Gated on env var so it has
/// zero cost in normal builds. Used to localize the bundle's
/// "Iterator result is not an object" wall.
pub(crate) fn iter_bt_dump(tag: &str, value: f64) {
    if !cfg!(perry_diagnostics) || std::env::var("PERRY_ITER_BT").is_err() {
        return;
    }
    let bits = value.to_bits();
    let jv = crate::value::JSValue::from_bits(bits);
    let raw = crate::value::js_nanbox_get_pointer(value) as usize;
    let kind = if jv.is_number() {
        "number"
    } else if jv.is_bool() {
        "bool"
    } else if jv.is_undefined() {
        "undefined"
    } else if jv.is_null() {
        "null"
    } else if jv.is_any_string() {
        "string"
    } else if jv.is_bigint() {
        "bigint"
    } else if jv.is_pointer() {
        "pointer"
    } else {
        "other"
    };
    let in_handle_band = crate::value::addr_class::is_handle_band(raw);
    eprintln!(
        "[PERRY_ITER_BT] site={tag} bits={bits:#018x} kind={kind} raw={raw:#x} handle_band={in_handle_band}",
    );
    let bt = crate::diagnostic_backtrace();
    eprintln!("{bt}");
}

fn async_from_sync_type_error(message: &[u8]) -> f64 {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = crate::error::js_typeerror_new(msg);
    crate::value::js_nanbox_pointer(err as i64)
}

fn async_from_sync_rejected(message: &[u8]) -> f64 {
    boxed_promise_value(crate::promise::js_promise_rejected(
        async_from_sync_type_error(message),
    ))
}

fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn async_from_sync_iter_result(value: f64, done: bool) -> f64 {
    unsafe {
        crate::iter_result::make_iter_result(
            crate::value::JSValue::from_bits(value.to_bits()),
            done,
        )
    }
}

extern "C" fn async_from_sync_fulfilled(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    // `async_from_sync_iter_result` allocates and can move the nursery `outer`
    // promise stored in capture slot 0 — and the closure itself. Root the
    // closure, build the result FIRST, then re-read the (GC-updated) capture so
    // we resolve through the live promise pointer, not a pre-move copy.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_h = scope.root_raw_const_ptr(closure);
    let done = crate::closure::js_closure_get_capture_f64(closure, 1) != 0.0;
    let result = async_from_sync_iter_result(value, done);
    let closure = closure_h.get_raw_const_ptr::<crate::closure::ClosureHeader>();
    let promise = crate::closure::closure_capture_ref(closure, 0) as *mut crate::promise::Promise;
    if !promise.is_null() {
        crate::promise::js_promise_resolve(promise, result);
    }
    0.0
}

extern "C" fn async_from_sync_rejected_value(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    // `async_from_sync_close` calls back into JS and allocates, which can move
    // the nursery `outer` promise in capture slot 0 and the closure itself.
    // Root the closure + reason and re-read the capture after the close so the
    // rejection targets the live promise pointer.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_h = scope.root_raw_const_ptr(closure);
    let reason_h = scope.root_nanbox_f64(reason);
    let iter = crate::closure::js_closure_get_capture_f64(closure, 1);
    let iter_h = scope.root_nanbox_f64(iter);
    let close_on_rejection = crate::closure::js_closure_get_capture_f64(closure, 2) != 0.0;
    if close_on_rejection {
        async_from_sync_close(iter_h.get_nanbox_f64());
    }
    let closure = closure_h.get_raw_const_ptr::<crate::closure::ClosureHeader>();
    let promise = crate::closure::closure_capture_ref(closure, 0) as *mut crate::promise::Promise;
    if !promise.is_null() {
        crate::promise::js_promise_reject(promise, reason_h.get_nanbox_f64());
    }
    0.0
}

fn async_from_sync_continue(iter: f64, step_result: f64, close_on_rejection: bool) -> f64 {
    let ptr = crate::value::js_nanbox_get_pointer(step_result);
    if ptr == 0 {
        iter_bt_dump("async_from_sync_continue", step_result);
        return async_from_sync_rejected(b"Iterator result is not an object");
    }

    // Everything below allocates repeatedly (closure allocs, the resolved
    // value promise, `js_promise_then`), and the default-on moving scavenge
    // evacuates young survivors on any of those safepoints. Cache every live
    // young value (the iterator, the step-result object, the extracted value,
    // the freshly-built `outer` promise and its two reaction closures) in a
    // handle scope and re-read each through its handle right before use, so no
    // raw pre-move pointer survives across an allocation. Property-name keys use
    // the long-lived allocator so they never move.
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter_h = scope.root_nanbox_f64(iter);
    let step_h = scope.root_nanbox_f64(step_result);
    let done_key = crate::string::js_string_from_bytes_longlived(b"done".as_ptr(), 4);
    let value_key = crate::string::js_string_from_bytes_longlived(b"value".as_ptr(), 5);
    let done = {
        let result_obj = crate::value::js_nanbox_get_pointer(step_h.get_nanbox_f64())
            as *const crate::object::ObjectHeader;
        let done_val = crate::object::js_object_get_field_by_name(result_obj, done_key);
        let done_f64 = f64::from_bits(done_val.bits());
        crate::value::js_is_truthy(done_f64) != 0
    };
    let value = {
        let result_obj = crate::value::js_nanbox_get_pointer(step_h.get_nanbox_f64())
            as *const crate::object::ObjectHeader;
        let value_val = crate::object::js_object_get_field_by_name(result_obj, value_key);
        f64::from_bits(value_val.bits())
    };
    let value_h = scope.root_nanbox_f64(value);

    let outer = crate::promise::js_promise_new();
    let outer_h = scope.root_raw_mut_ptr(outer);
    let on_fulfilled =
        crate::closure::js_closure_alloc(crate::fn_info!(async_from_sync_fulfilled, 1), 2);
    let on_fulfilled_h = scope.root_raw_mut_ptr(on_fulfilled);
    let on_rejected =
        crate::closure::js_closure_alloc(crate::fn_info!(async_from_sync_rejected_value, 1), 3);
    let on_rejected_h = scope.root_raw_mut_ptr(on_rejected);
    // All three allocations are done; re-read each through its handle before
    // wiring captures (no allocation happens between these stores).
    {
        let outer = outer_h.get_raw_mut_ptr::<crate::promise::Promise>();
        let on_fulfilled = on_fulfilled_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>();
        let on_rejected = on_rejected_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>();
        crate::closure::closure_set_capture_ref(on_fulfilled, 0, outer as i64);
        crate::closure::js_closure_set_capture_f64(on_fulfilled, 1, if done { 1.0 } else { 0.0 });
        crate::closure::closure_set_capture_ref(on_rejected, 0, outer as i64);
        crate::closure::js_closure_set_capture_f64(on_rejected, 1, iter_h.get_nanbox_f64());
        crate::closure::js_closure_set_capture_f64(
            on_rejected,
            2,
            if close_on_rejection { 1.0 } else { 0.0 },
        );
    }

    let value_promise = match crate::promise::js_promise_resolved_catching(value_h.get_nanbox_f64())
    {
        Ok(promise) => promise,
        Err(reason) => {
            let reason_h = scope.root_nanbox_f64(reason);
            if close_on_rejection {
                async_from_sync_close(iter_h.get_nanbox_f64());
            }
            let outer = outer_h.get_raw_mut_ptr::<crate::promise::Promise>();
            crate::promise::js_promise_reject(outer, reason_h.get_nanbox_f64());
            return boxed_promise_value(outer_h.get_raw_mut_ptr::<crate::promise::Promise>());
        }
    };
    let value_promise_h = scope.root_raw_mut_ptr(value_promise);
    crate::promise::js_promise_then(
        value_promise_h.get_raw_mut_ptr::<crate::promise::Promise>(),
        on_fulfilled_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>(),
        on_rejected_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>(),
    );
    boxed_promise_value(outer_h.get_raw_mut_ptr::<crate::promise::Promise>())
}

fn async_from_sync_rest_args(rest: f64) -> (usize, f64) {
    let ptr = crate::value::js_nanbox_get_pointer(rest) as *const crate::array::ArrayHeader;
    if ptr.is_null() {
        return (0, undefined_value());
    }
    let len = crate::array::js_array_length(ptr) as usize;
    let first = if len == 0 {
        undefined_value()
    } else {
        crate::array::js_array_get_f64(ptr, 0)
    };
    (len, first)
}

fn async_from_sync_call_raw(iter: f64, method: &[u8], args: &[f64]) -> Result<Option<f64>, f64> {
    // `named_field` allocates the method-name key and the invoked method runs
    // arbitrary JS — both are moving-scavenge safepoints that evacuate the young
    // sync iterator. Root `iter` and the fetched method value and re-read them
    // through handles so no stale copy is dereferenced (e.g. `named_field` /
    // `js_native_call_method` doing a property access on a moved `iter`, which
    // is where `shape_is_url_search_params` faulted on a poison receiver).
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter_h = scope.root_nanbox_f64(iter);
    let method_value = named_field(iter_h.get_nanbox_f64(), method);
    let method_value_h = scope.root_nanbox_f64(method_value);
    let iter = iter_h.get_nanbox_f64();
    let method_value = method_value_h.get_nanbox_f64();
    // Spec `%AsyncFromSyncIteratorPrototype%.{return,throw}` (and the sync
    // `yield *` close) do `GetMethod(syncIterator, name)` ONCE and then
    // `Call(method, syncIterator, args)` on that captured value. Re-dispatching
    // by NAME here re-read the property a second time, firing a `get return` /
    // `get throw` accessor twice and diverging from Node's operation order
    // (test262 yield-star-sync-return). So when a callable method was found,
    // invoke the already-fetched value with `this = iter`.
    let callable = if method_value.to_bits() == crate::value::TAG_UNDEFINED {
        let raw = crate::value::js_nanbox_get_pointer(iter) as usize;
        if method != b"next" || !is_builtin_iterator_class_id(raw) {
            return Ok(None);
        }
        // A builtin iterator that exposes no readable `next` property: fall back
        // to method dispatch (string/typed-array iterators tower their `next`
        // through the class-id method table).
        false
    } else if crate::JSValue::from_bits(method_value.to_bits()).is_null() {
        // ECMA-262 §27.1.4.2.2: GetMethod treats null the same as undefined —
        // a null `return`/`throw` method means the method is absent → Ok(None).
        return Ok(None);
    } else if !is_callable_value(method_value) {
        return Err(async_from_sync_type_error(
            b"Async-from-sync iterator method is not callable",
        ));
    } else {
        true
    };

    // Runs under the trap shim (`exception::trap`); everything after the
    // landing below is pure TLS bookkeeping.
    let outcome = crate::exception::trap(|| {
        let args_ptr = if args.is_empty() {
            std::ptr::null()
        } else {
            args.as_ptr()
        };
        if callable {
            unsafe {
                crate::closure::native_call_value_this(
                    method_value_h.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(iter_h.get_nanbox_f64()),
                    args_ptr,
                    args.len(),
                )
            }
        } else {
            unsafe {
                crate::object::js_native_call_method(
                    iter_h.get_nanbox_f64(),
                    method.as_ptr() as *const i8,
                    method.len(),
                    args_ptr,
                    args.len(),
                )
            }
        }
    });
    let result = match outcome {
        Some(value) => Ok(Some(value)),
        None => {
            let exc = crate::exception::js_get_exception();
            crate::exception::js_clear_exception();
            Err(exc)
        }
    };
    result
}

/// Invoke a pre-fetched method value with `this` = `iter`. Mirrors
/// [`async_from_sync_call_raw`] but skips the per-call property read — used for
/// the `next` method, whose `[[NextMethod]]` the spec captures ONCE at
/// CreateAsyncFromSyncIterator time and reuses for every step (ECMA-262
/// §27.1.4.2). Re-reading `next` per call re-ran the sync iterator's `get next`
/// accessor on every pull, diverging from Node's operation order
/// (test262 yield-star-sync-next).
fn async_from_sync_call_cached_raw(
    iter: f64,
    method_value: f64,
    args: &[f64],
) -> Result<Option<f64>, f64> {
    if !is_callable_value(method_value) {
        return Err(async_from_sync_type_error(
            b"Async-from-sync iterator method is not callable",
        ));
    }
    let outcome = crate::exception::trap(|| {
        let args_ptr = if args.is_empty() {
            std::ptr::null()
        } else {
            args.as_ptr()
        };
        unsafe {
            crate::closure::native_call_value_this(
                method_value,
                crate::closure::JsThis::from_f64(iter),
                args_ptr,
                args.len(),
            )
        }
    });
    let result = match outcome {
        Some(value) => Ok(Some(value)),
        None => {
            let exc = crate::exception::js_get_exception();
            crate::exception::js_clear_exception();
            Err(exc)
        }
    };
    result
}

fn async_from_sync_close(iter: f64) {
    let _ = async_from_sync_call_raw(iter, b"return", &[]);
}

fn async_from_sync_call(iter: f64, method: &[u8], args: &[f64], close_on_rejection: bool) -> f64 {
    // `async_from_sync_call_raw` runs JS (a moving-scavenge safepoint); re-read
    // `iter` from a handle before handing it to `async_from_sync_continue`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter_h = scope.root_nanbox_f64(iter);
    match async_from_sync_call_raw(iter_h.get_nanbox_f64(), method, args) {
        Ok(Some(step)) => {
            async_from_sync_continue(iter_h.get_nanbox_f64(), step, close_on_rejection)
        }
        Ok(None) => async_from_sync_rejected(b"Async-from-sync iterator method is not callable"),
        Err(reason) => boxed_promise_value(crate::promise::js_promise_rejected(reason)),
    }
}

extern "C" fn async_from_sync_next(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    // Root the captured sync iterator + its `[[NextMethod]]` across the sync
    // `next()` call (which runs JS and triggers the moving scavenge). Passing
    // the pre-move raw `iter` on to `async_from_sync_continue` /
    // `async_from_sync_call` was the layer-2 bug: a later `named_field(iter,…)`
    // property access dereferenced a poison (freed/moved) receiver.
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter = crate::closure::js_closure_get_capture_f64(closure, 0);
    let iter_h = scope.root_nanbox_f64(iter);
    let cached_next = crate::closure::js_closure_get_capture_f64(closure, 1);
    let cached_next_h = scope.root_nanbox_f64(cached_next);
    let (argc, first) = async_from_sync_rest_args(rest);
    let single = [first];
    let args: &[f64] = if argc == 0 { &[] } else { &single };
    // Use the captured `[[NextMethod]]` when it is a readable callable (the
    // observable-getter case). Builtin iterators (array/map/set/string) expose
    // no readable own `next` and dispatch through the class-id method tower, so
    // fall back to the by-name call for them.
    if is_callable_value(cached_next_h.get_nanbox_f64()) {
        return match async_from_sync_call_cached_raw(
            iter_h.get_nanbox_f64(),
            cached_next_h.get_nanbox_f64(),
            args,
        ) {
            Ok(Some(step)) => async_from_sync_continue(iter_h.get_nanbox_f64(), step, true),
            Ok(None) => async_from_sync_call(iter_h.get_nanbox_f64(), b"next", args, true),
            Err(reason) => boxed_promise_value(crate::promise::js_promise_rejected(reason)),
        };
    }
    async_from_sync_call(iter_h.get_nanbox_f64(), b"next", args, true)
}

extern "C" fn async_from_sync_return(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter = crate::closure::js_closure_get_capture_f64(closure, 0);
    let iter_h = scope.root_nanbox_f64(iter);
    let (argc, first) = async_from_sync_rest_args(rest);
    let first_h = scope.root_nanbox_f64(first);
    let single = [first];
    let args: &[f64] = if argc == 0 { &[] } else { &single };
    match async_from_sync_call_raw(iter_h.get_nanbox_f64(), b"return", args) {
        Ok(Some(step)) => async_from_sync_continue(iter_h.get_nanbox_f64(), step, false),
        Ok(None) => {
            let value = if argc == 0 {
                undefined_value()
            } else {
                first_h.get_nanbox_f64()
            };
            let done = async_from_sync_iter_result(value, true);
            boxed_promise_value(crate::promise::js_promise_resolved(done))
        }
        Err(reason) => boxed_promise_value(crate::promise::js_promise_rejected(reason)),
    }
}

extern "C" fn async_from_sync_throw(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter = crate::closure::js_closure_get_capture_f64(closure, 0);
    let iter_h = scope.root_nanbox_f64(iter);
    let (argc, first) = async_from_sync_rest_args(rest);
    let single = [first];
    let args: &[f64] = if argc == 0 { &[] } else { &single };
    match async_from_sync_call_raw(iter_h.get_nanbox_f64(), b"throw", args) {
        Ok(Some(step)) => async_from_sync_continue(iter_h.get_nanbox_f64(), step, true),
        Ok(None) => {
            async_from_sync_close(iter_h.get_nanbox_f64());
            async_from_sync_rejected(b"The iterator does not provide a 'throw' method.")
        }
        Err(reason) => boxed_promise_value(crate::promise::js_promise_rejected(reason)),
    }
}

extern "C" fn async_from_sync_async_iterator(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 0)
}

fn install_async_from_sync_method(
    obj: *mut crate::object::ObjectHeader,
    name: &[u8],
    info: *const crate::closure::JsFunctionInfo,
    iter: f64,
) -> f64 {
    // `obj`, `iter` and the freshly-allocated closure are live young objects
    // held across sibling allocations (the key string and the shape-growing
    // `set_field`). Root them so the moving scavenge cannot leave a stale
    // wrapper/closure behind. The key uses the long-lived allocator (immortal,
    // never moves).
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let iter_h = scope.root_nanbox_f64(iter);
    let closure = crate::closure::js_closure_alloc(info, 1);
    let closure_h = scope.root_raw_mut_ptr(closure);
    let key = crate::string::js_string_from_bytes_longlived(name.as_ptr(), name.len() as u32);
    crate::closure::js_closure_set_capture_f64(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>(),
        0,
        iter_h.get_nanbox_f64(),
    );
    let value = crate::value::js_nanbox_pointer(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64,
    );
    crate::object::js_object_set_field_by_name(
        obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        key,
        value,
    );
    crate::value::js_nanbox_pointer(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64
    )
}

/// Install the wrapper's `next` method with TWO captures: the sync iterator
/// (slot 0) and its pre-fetched `[[NextMethod]]` (slot 1, see
/// [`async_from_sync_call_cached_raw`]).
fn install_async_from_sync_next(
    obj: *mut crate::object::ObjectHeader,
    iter: f64,
    cached_next: f64,
) -> f64 {
    // Same rooting discipline as `install_async_from_sync_method`: obj, iter,
    // the cached next-method and the fresh closure are young values held across
    // the key allocation and the shape-growing `set_field`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let iter_h = scope.root_nanbox_f64(iter);
    let cached_next_h = scope.root_nanbox_f64(cached_next);
    let closure =
        crate::closure::js_closure_alloc(crate::fn_info!(async_from_sync_next, 1; with_rest(0)), 2);
    let closure_h = scope.root_raw_mut_ptr(closure);
    let key = crate::string::js_string_from_bytes_longlived(b"next".as_ptr(), 4);
    crate::closure::js_closure_set_capture_f64(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>(),
        0,
        iter_h.get_nanbox_f64(),
    );
    crate::closure::js_closure_set_capture_f64(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>(),
        1,
        cached_next_h.get_nanbox_f64(),
    );
    let value = crate::value::js_nanbox_pointer(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64,
    );
    crate::object::js_object_set_field_by_name(
        obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        key,
        value,
    );
    crate::value::js_nanbox_pointer(
        closure_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64
    )
}

pub(crate) fn async_from_sync_wrap_iterator(iter: f64) -> f64 {
    // The wrapper object and the sync iterator are live young values held
    // across a long series of allocations (three method installs plus the
    // async-iterator closure and the symbol-property store). Root them and
    // re-read through their handles before each use so the moving scavenge
    // cannot leave a stale wrapper/iter behind — otherwise every later `next()`
    // reads a stale captured iterator.
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter_h = scope.root_nanbox_f64(iter);
    let obj = crate::object::js_object_alloc(0, 0);
    let obj_h = scope.root_raw_mut_ptr(obj);
    // Spec (CreateAsyncFromSyncIterator): the sync iterator record's
    // `[[NextMethod]]` is read once, here, and reused for every `next()` step.
    let cached_next = named_field(iter_h.get_nanbox_f64(), b"next");
    let cached_next_h = scope.root_nanbox_f64(cached_next);
    install_async_from_sync_next(
        obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        iter_h.get_nanbox_f64(),
        cached_next_h.get_nanbox_f64(),
    );
    install_async_from_sync_method(
        obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        b"return",
        crate::fn_info!(async_from_sync_return, 1; with_rest(0)),
        iter_h.get_nanbox_f64(),
    );
    install_async_from_sync_method(
        obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        b"throw",
        crate::fn_info!(async_from_sync_throw, 1; with_rest(0)),
        iter_h.get_nanbox_f64(),
    );
    let async_iter = crate::closure::js_closure_alloc(
        crate::fn_info!(async_from_sync_async_iterator, 0; with_declared(0)),
        1,
    );
    let async_iter_h = scope.root_raw_mut_ptr(async_iter);
    let wrapper = crate::value::js_nanbox_pointer(
        obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64,
    );
    crate::closure::js_closure_set_capture_f64(
        async_iter_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>(),
        0,
        wrapper,
    );
    let sym = crate::symbol::well_known_symbol("asyncIterator");
    if !sym.is_null() {
        let wrapper = crate::value::js_nanbox_pointer(
            obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64,
        );
        unsafe {
            crate::symbol::js_object_set_symbol_property(
                wrapper,
                f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits()),
                crate::value::js_nanbox_pointer(
                    async_iter_h.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64,
                ),
            );
        }
    }
    crate::value::js_nanbox_pointer(obj_h.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_get_async_iterator(value: f64) -> f64 {
    // GetIterator(value, async) — ECMA-262 §7.4.3.
    //
    // Spec ordering matters (test262 yield-star-getiter-async-*): consult
    // @@asyncIterator with GetMethod semantics FIRST. A method that is present
    // but not callable is a TypeError; a callable method whose result is not an
    // Object is a TypeError. Only an ABSENT (undefined/null) @@asyncIterator
    // falls back to the sync iterator wrapped via CreateAsyncFromSyncIterator —
    // so e.g. `yield* { [Symbol.asyncIterator]() { return undefined } }` throws
    // instead of (wrongly) reaching the object's `[Symbol.iterator]`.
    let sym = crate::symbol::well_known_symbol("asyncIterator");
    if !sym.is_null() {
        let sym_f64 = f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits());
        let method = unsafe { crate::symbol::js_object_get_symbol_property(value, sym_f64) };
        let mb = method.to_bits();
        if mb != crate::value::TAG_UNDEFINED && mb != crate::value::TAG_NULL {
            // @@asyncIterator is present: GetMethod requires it be callable.
            if !is_callable_value(method) {
                throw_iterator_method_not_callable();
            }
            let iterator = unsafe {
                crate::closure::native_call_value_this(
                    method,
                    crate::closure::JsThis::from_f64(value),
                    std::ptr::null(),
                    0,
                )
            };
            // GetIterator step 5: the result must be an Object.
            if !is_async_iterator_object(iterator) {
                throw_iterator_result_not_object();
            }
            return iterator;
        }
        // @@asyncIterator absent → fall through to the sync-iterator path.
    }
    // #11620: a readable stream that is a bare handle (a zlib transform) has
    // no properties to hold @@asyncIterator.
    if let Some(iterator) = crate::stream_hooks::readable_handle_async_iterator(value) {
        return iterator;
    }

    let iter = crate::symbol::js_get_iterator(value);
    let raw = crate::value::js_nanbox_get_pointer(iter) as usize;
    if iter.to_bits() == value.to_bits()
        && !is_builtin_iterator_class_id(raw)
        && !has_named_next(iter)
    {
        throw_not_iterable(value);
    }

    async_from_sync_wrap_iterator(iter)
}

/// `Type(x) is Object` for the GetIterator(async) result check: heap
/// pointer-tagged values that are not registered Symbols (strings, numbers,
/// booleans, null/undefined, symbols are all NOT objects).
fn is_async_iterator_object(value: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    jv.is_pointer()
        && !crate::symbol::is_registered_symbol(crate::value::js_nanbox_get_pointer(value) as usize)
}

#[cold]
fn throw_not_iterable(value: f64) -> ! {
    let label = if value.to_bits() == crate::value::TAG_NULL {
        "null"
    } else if value.to_bits() == crate::value::TAG_UNDEFINED {
        "undefined"
    } else {
        "value"
    };
    let msg = format!("{label} is not iterable");
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

#[cold]
fn throw_iterator_method_not_callable() -> ! {
    let msg = b"object is not iterable";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

fn object_like_iterator_result(value: f64) -> bool {
    let raw = crate::value::js_nanbox_get_pointer(value) as usize;
    raw >= 0x10000
}

/// Is the builtin `%ArrayIteratorPrototype%` walk of an arguments object,
/// typed array or byte view unobservable? The program's array-iteration
/// facts prove no `Symbol.iterator` member was written and the iterator
/// prototype was never named; with either bit set only the canonical `next`
/// (and, for a member write, the protocol) keeps the element copy honest.
pub(crate) fn intrinsic_array_like_iteration(member_is_own_intrinsic: bool) -> bool {
    let facts = super::array_iteration_facts();
    (member_is_own_intrinsic || facts & super::ITERATION_MEMBER_WRITABLE == 0)
        && (facts & super::ITERATION_NEXT_REACHABLE == 0
            || crate::object::iterator_prototypes::array_iterator_next_is_canonical())
}

/// May the elements of arguments object `obj` be copied in place of its
/// iteration? Its own `@@iterator` is the one it was born with, and
/// `%ArrayIteratorPrototype%.next` is the builtin.
///
/// # Safety
/// `obj` is a live arguments object.
pub(super) unsafe fn arguments_walk_is_intrinsic(obj: *const crate::object::ObjectHeader) -> bool {
    crate::object::arguments_iterate_as_born(obj) && intrinsic_array_like_iteration(true)
}

pub(crate) fn array_from_spread_value(value: f64) -> *mut ArrayHeader {
    spread_values(value)
}

/// The one spread drain: `[...x]`, `f(...x)`, `new C(...x)`, `super(...x)`.
/// GetIterator semantics for every use: an operand without `@@iterator`
/// (nullish, a number, an array-like object) throws a TypeError.
pub(crate) fn spread_values(value: f64) -> *mut ArrayHeader {
    spread_values_into(value, None).0
}

/// [`spread_values`], and for an operand stepped through its `@@iterator`
/// protocol with `dest` given (the array a spread appends to, rooted by the
/// caller), the values drained straight onto `dest`: `(dest's head, true)`.
/// Every other operand answers `(its values, false)`, for the caller to append.
fn spread_values_into(
    value: f64,
    dest: Option<&crate::gc::RuntimeHandle<'_>>,
) -> (*mut ArrayHeader, bool) {
    use crate::value::{js_nanbox_get_pointer, JSValue, POINTER_MASK};

    // #7498: the spread receiver is a GC-managed value, and this function
    // carries it across a dozen classification probes AND the whole
    // `[Symbol.iterator]` prototype walk. That walk allocates a key string on
    // every hop (`array_prototype_property_value` →
    // `default_object_prototype_property_value` → `js_object_get_field_by_name`
    // is where `PERRY_GC_PROTECT_FROMSPACE=1` faults), so the copying minor can
    // move the receiver while it exists only in this bare `value` argument —
    // which the collector cannot see and therefore never rewrites.
    //
    // The uses AFTER the walk are the consequential ones:
    //   * `clone_closure_rebind_this(method, value)` would bind a from-space
    //     `this`, so a user `[Symbol.iterator]()` factory reads a dead
    //     receiver and yields nothing;
    //   * the `[Symbol.iterator]()` call's receiver would be the same dead
    //     object for the canonical bound-method path;
    //   * the `js_array_is_array(value)` fallback reads a recycled GcHeader
    //     and reports a live array as "not iterable".
    //
    // Root it FIRST — before anything here allocates — and SHADOW the argument
    // with readers, so the pre-collection address is not nameable below. Every
    // handle is NaN-boxed, so a read-back is `get_nanbox_f64` and this module
    // stays out of `scripts/raw_handle_debt.py`'s ledger.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_h = scope.root_nanbox_f64(value);
    let value = &value_h;
    // A word whose top 16 bits are clear is a Number (a denormal, or +0),
    // not a raw object pointer: it has no address.
    let raw_ptr = || {
        let value = value_h.get_nanbox_f64();
        if value.to_bits() >> 48 == 0 {
            0
        } else {
            js_nanbox_get_pointer(value) as usize
        }
    };

    let jsv = JSValue::from_bits((value.get_nanbox_f64()).to_bits());
    if jsv.is_null() || jsv.is_undefined() {
        throw_not_iterable(value.get_nanbox_f64());
    }
    if jsv.is_any_string() {
        // #9846: `[..."ab"]` is `GetIterator(str)` + drain per spec, and
        // `js_string_to_char_array` is an element cut that never calls
        // `%StringIteratorPrototype%.next`. That is unobservable — until the
        // prototype object escapes to user code, after which the cut would
        // silently ignore a patched `next`. Decline then, and run the protocol.
        if crate::object::iterator_prototypes::string_iteration_not_pristine() {
            return (
                js_iterator_to_array(crate::symbol::js_get_iterator(value.get_nanbox_f64())),
                false,
            );
        }
        let str_ptr = crate::value::js_get_string_pointer_unified(value.get_nanbox_f64());
        let str_bits = crate::value::STRING_TAG | (str_ptr as u64 & POINTER_MASK);
        return (
            crate::string::js_string_to_char_array(str_bits as i64) as *mut ArrayHeader,
            false,
        );
    }

    // #6454: `[...SomeClass]` / `fn(...SomeClass)` on a class DECLARATION — an
    // INT32-tagged ClassRef. Drive its (possibly inherited) `[Symbol.iterator]`;
    // with none it is not iterable, like node. Must run before the raw-pointer
    // reads below, which would misread the class id as a heap address.
    if crate::object::class_ref_id(value.get_nanbox_f64()).is_some() {
        if crate::symbol::class_ref_resolves_iterator(value.get_nanbox_f64()) {
            let iter = crate::symbol::js_get_iterator(value.get_nanbox_f64());
            return (js_iterator_to_array(iter), false);
        }
        throw_not_iterable(value.get_nanbox_f64());
    }

    if raw_ptr() == 0 {
        throw_not_iterable(value.get_nanbox_f64());
    }

    // An Array Proxy is a small registry id, not an `ArrayHeader`. Route it
    // through the full GetIterator path before any raw-address classifiers.
    // `array_values_iter` stores the proxy value as a dedicated live backing,
    // so the default Array iterator performs `Get(length)` / `Get(index)`
    // through traps instead of dereferencing the id or unwrapping the target.
    if crate::proxy_hooks::proxy_is_proxy(value.get_nanbox_f64()) != 0 {
        return (
            js_iterator_to_array(crate::symbol::js_get_iterator(value.get_nanbox_f64())),
            false,
        );
    }
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(iter) = crate::web_ffi::members::iterator(value.get_nanbox_f64()) {
        return (js_iterator_to_array(iter), false);
    }

    // #7533: the overwhelmingly common spread — an ordinary dense array — is a
    // straight element copy that nobody can observe as anything else. Take it
    // before the classification probes and long before the `@@iterator` walk
    // below: on the `object_deep_clone` app-pattern kernel that walk plus the
    // `.next()` drain it feeds was 90% of the whole process, and the identical
    // copy through `Array.from`'s memcpy was ~66x cheaper.
    //
    // `dense_spread_source` proves ordinariness (see its doc comment for each
    // gate); anything it cannot prove falls through to the unchanged protocol.
    // It runs before `entries_array_for_small_handle_id` / `is_registered_buffer`
    // only because it never dereferences an unvalidated address itself —
    // `try_read_gc_header` rejects the handle band and the header-less
    // small-buffer slab without touching memory.
    if crate::array::dense_spread_source(value.get_nanbox_f64()).is_some() {
        return (
            crate::array::dense_spread_copy(value.get_nanbox_f64()),
            false,
        );
    }

    // A compiled class instance whose `@@iterator` the ordinary [[Get]]
    // finds as a generator function on its declared prototype chain
    // (`class_instance_generator_symbol_method`: no own key, no recorded
    // prototype, a data property): GetIterator is that method, so no probe
    // below can claim the operand: each one serves a builtin receiver or
    // defers to a user `@@iterator` member, which this is.
    let iter_sym = crate::symbol::well_known_symbol("iterator");
    if !iter_sym.is_null() {
        let sym = f64::from_bits(crate::value::JSValue::pointer(iter_sym as *const u8).bits());
        if let Some(method) = unsafe {
            crate::symbol::class_instance_generator_symbol_method(value.get_nanbox_f64(), sym)
        } {
            let method_h = scope.root_nanbox_f64(method);
            return spread_through_iterator_method(value, &method_h, dest);
        }
    }

    // #7542: `Array.prototype[Symbol.iterator] = fn` must drive the spread, as
    // it already drives `for…of` over a literal and destructuring.
    //
    // This has to run BEFORE the generic `[Symbol.iterator]` walk below, not
    // after it. The walk does NOT miss for a plain array — contrary to how this
    // looked from the outside, `js_object_get_symbol_property` synthesizes the
    // BUILT-IN `Symbol.iterator` for an array receiver (a `js_class_method_bind`
    // by name) rather than reading the prototype slot, so the walk resolves the
    // builtin, calls it, and returns the element copy. A guard placed after the
    // walk is dead code: measured, it is never reached.
    //
    // `js_get_iterator` is the one implementation that consults the patched
    // prototype under this flag (per GetIterator: read the method off
    // `Array.prototype`, call it with `this === val`, TypeError when deleted or
    // non-callable). Delegate rather than restate it — two copies of a spec
    // sequence that must agree is how this diverged in the first place.
    //
    // Placed after the dense fast path, which already declines when the flag is
    // set (`flat_clone.rs`), and after the string/class-ref arms above, which
    // are not arrays. The unpatched path is untouched: the flag is sticky-false
    // until user code writes the prototype slot.
    // An OWN `arr[Symbol.iterator]` still wins over the prototype, so this must
    // not preempt the walk below for that case: `js_get_iterator`'s patched
    // branch reads the PROTOTYPE only, and would throw "not iterable" for an
    // array carrying its own method once the prototype slot has been deleted.
    if crate::array::js_array_is_array(value.get_nanbox_f64()).to_bits() == crate::value::TAG_TRUE
        && crate::array::array_iteration_facts() != 0
    {
        let array = crate::array::clean_arr_ptr(
            js_nanbox_get_pointer(value.get_nanbox_f64()) as *const ArrayHeader
        );
        if !array.is_null() && !unsafe { super::iterator_step::array_iteration_is_intrinsic(array) }
        {
            return (
                js_iterator_to_array(crate::symbol::js_get_iterator(value.get_nanbox_f64())),
                false,
            );
        }
    }

    if let Some(entries) = entries_array_for_small_handle_id(raw_ptr() as i64) {
        return (entries, false);
    }
    // Byte views iterate their bytes. An ArrayBuffer / DataView is not
    // iterable: it takes the protocol below, which throws. The byte copy is
    // the builtin walk only while the program's iteration facts prove it;
    // otherwise the view takes the protocol like any other iterable.
    if crate::buffer::is_byte_indexed_buffer(raw_ptr()) {
        if intrinsic_array_like_iteration(false) {
            return (
                crate::buffer::buffer_to_array(raw_ptr() as *const crate::buffer::BufferHeader),
                false,
            );
        }
        return (
            js_iterator_to_array(crate::symbol::js_get_iterator(value.get_nanbox_f64())),
            false,
        );
    }
    // #9846: the Set / Map arms below copy the backing store instead of
    // driving `%SetIteratorPrototype%.next` / `%MapIteratorPrototype%.next`.
    // Same trade as the array dense arm and the string cut above: free while
    // the family prototype has never escaped to user code, wrong the moment it
    // has, so decline on the escape signal and run the real protocol.
    // The copy also needs the collection's own `@@iterator` to be the
    // intrinsic one: `plain_collection_default_iteration` declines an own
    // `[Symbol.iterator]` write and a recorded (derived-class) prototype.
    match crate::object::map_set_subclass::plain_collection_default_iteration(
        value.get_nanbox_f64(),
    ) {
        Some(crate::object::map_set_subclass::CollectionBacking::Set(s))
            if !crate::object::iterator_prototypes::set_iteration_not_pristine() =>
        {
            return (
                crate::set::js_set_to_array(s as *const crate::set::SetHeader),
                false,
            );
        }
        Some(crate::object::map_set_subclass::CollectionBacking::Map(m))
            if !crate::object::iterator_prototypes::map_iteration_not_pristine() =>
        {
            return (
                crate::map::js_map_entries(m as *const crate::map::MapHeader),
                false,
            );
        }
        _ => {}
    }
    if crate::set::is_registered_set(raw_ptr()) || crate::map::is_registered_map(raw_ptr()) {
        return (
            js_iterator_to_array(crate::symbol::js_get_iterator(value.get_nanbox_f64())),
            false,
        );
    }
    // `class X extends Map | Set` instance — spread (`[...container]`,
    // `Array.from(container)`, `fn(...container)`) over the hidden backing
    // collection's default iterator (Map → entries, Set → values), matching
    // the builtins. The `is_registered_*` checks above only match a real
    // Map/Set value, so a subclass instance (a plain object with a backing
    // field) falls through to here. Skipped when the subclass overrides
    // `[Symbol.iterator]` so the override drives the spread.
    match crate::object::map_set_subclass::subclass_backing_for_default_iteration(
        value.get_nanbox_f64(),
    ) {
        Some(crate::object::map_set_subclass::CollectionBacking::Map(m)) => {
            return (
                crate::map::js_map_entries(m as *const crate::map::MapHeader),
                false,
            );
        }
        Some(crate::object::map_set_subclass::CollectionBacking::Set(s)) => {
            return (
                crate::set::js_set_to_array(s as *const crate::set::SetHeader),
                false,
            );
        }
        None => {}
    }
    // `class X extends Array` instance — object-backed; spread (`[...sub]`,
    // `fn(...sub)`) over a dense snapshot of its indexed elements. The generic
    // `[Symbol.iterator]` lookup below would resolve the inherited array
    // iterator, which misreads the plain object as a dense `ArrayHeader`.
    // Matches the Map/Set-subclass branch above. Skipped when the subclass
    // declared its own `[Symbol.iterator]`, so the override drives the spread
    // via the generic symbol lookup below.
    if crate::array::is_array_subclass_instance(value.get_nanbox_f64())
        && !crate::array::array_subclass_has_iterator_override(value.get_nanbox_f64())
    {
        let snap = crate::array::array_subclass_dense_snapshot(value.get_nanbox_f64());
        return (
            crate::value::js_nanbox_get_pointer(snap) as *mut ArrayHeader,
            false,
        );
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_ptr()).is_some()
        && intrinsic_array_like_iteration(false)
    {
        return (
            crate::typedarray_hook_slots::typed_array_to_array(
                raw_ptr() as *const crate::typedarray_hook_slots::TypedArrayHeader
            ),
            false,
        );
    }
    if raw_ptr() >= crate::gc::GC_HEADER_SIZE + 0x1000 {
        let obj_type = unsafe {
            let hdr = (raw_ptr() as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                as *const crate::gc::GcHeader;
            (*hdr).obj_type
        };
        if crate::gc_type_is_object!(obj_type) {
            // `try_read_as_search_params` interns its own key string, so the
            // receiver address is re-read from the root for the entries call
            // rather than reused from before that probe.
            if crate::url_hooks::try_read_as_search_params(
                raw_ptr() as *mut crate::object::ObjectHeader
            )
            .is_some()
            {
                let boxed = crate::url_hooks::url_search_params_entries_arr(
                    raw_ptr() as *mut crate::object::ObjectHeader
                );
                let ptr = crate::value::js_nanbox_get_pointer(boxed) as *mut ArrayHeader;
                if !ptr.is_null() {
                    return (ptr, false);
                }
            }
        }
    }
    // A built-in iterator object (`arr.values()`, `map.entries()`, a String
    // iterator, …) IS already an iterator: drive `.next()` via the class-id
    // tower directly. These now inherit `[Symbol.iterator]` from the shared
    // `%IteratorPrototype%`, so the symbol-method read below would resolve the
    // inherited thunk and call it WITHOUT binding `this` — which yields a bad
    // result. Short-circuit here to keep `Array.from(arr.values())` / `[...it]`
    // working.
    if is_builtin_iterator_class_id(raw_ptr()) {
        return (js_iterator_to_array(value.get_nanbox_f64()), false);
    }
    // Arguments objects spread like arrays while nothing can observe the
    // walk; otherwise the object's own `@@iterator` is stepped.
    if crate::object::is_arguments_object(raw_ptr() as *const crate::object::ObjectHeader) {
        let obj = raw_ptr() as *const crate::object::ObjectHeader;
        if unsafe { arguments_walk_is_intrinsic(obj) }
            && let Some(arr) = unsafe { crate::object::arguments_object_to_array(obj) }
        {
            return (arr, false);
        }
        return (
            js_iterator_to_array(crate::symbol::js_get_iterator(value.get_nanbox_f64())),
            false,
        );
    }

    let iter_wk = crate::symbol::well_known_symbol("iterator");
    if !iter_wk.is_null() {
        // The well-known symbol is itself a heap object, and the lookup it is
        // about to key can collect, so it gets a root of its own rather than a
        // raw `iter_wk` carried across the call.
        let sym_h = scope.root_nanbox_f64(f64::from_bits(
            crate::value::JSValue::pointer(iter_wk as *const u8).bits(),
        ));
        let method = unsafe {
            crate::symbol::js_object_get_symbol_property(
                value.get_nanbox_f64(),
                sym_h.get_nanbox_f64(),
            )
        };
        // The resolved method is a fresh closure value that must survive
        // `clone_closure_rebind_this` (an allocation) and the factory call.
        let method_h = scope.root_nanbox_f64(method);
        if method_h.get_nanbox_f64().to_bits() != crate::value::TAG_UNDEFINED {
            return spread_through_iterator_method(value, &method_h, dest);
        }
    }

    if crate::array::js_array_is_array(value.get_nanbox_f64()).to_bits() == crate::value::TAG_TRUE {
        return (
            js_iterator_to_array(crate::array::array_values_iter(value.get_nanbox_f64())),
            false,
        );
    }
    if has_named_next(value.get_nanbox_f64()) {
        return (js_iterator_to_array(value.get_nanbox_f64()), false);
    }
    throw_not_iterable(value.get_nanbox_f64());
}

/// The rest of GetIterator once the operand's `@@iterator` is `method_h`
/// (not undefined): IsCallable, `Call(method, value)`, the result checked,
/// then drained onto `dest` when there is one (`(dest's head, true)`), else
/// into a fresh array.
fn spread_through_iterator_method(
    value: &crate::gc::RuntimeHandle<'_>,
    method_h: &crate::gc::RuntimeHandle<'_>,
    dest: Option<&crate::gc::RuntimeHandle<'_>>,
) -> (*mut ArrayHeader, bool) {
    use crate::value::js_nanbox_get_pointer;
    let scope = crate::gc::RuntimeHandleScope::new();
    if !is_callable_value(method_h.get_nanbox_f64()) {
        throw_iterator_method_not_callable();
    }
    let rebound = crate::closure::clone_closure_rebind_this(
        method_h.get_nanbox_u64(),
        value.get_nanbox_f64(),
    );
    let rebound_h = scope.root_nanbox_u64(rebound);
    if js_nanbox_get_pointer(rebound_h.get_nanbox_f64()) == 0 {
        throw_iterator_method_not_callable();
    }
    // Spec `GetIterator(obj)` → `Call(method, obj)`: the
    // `[Symbol.iterator]()` factory runs with `this === obj`. A canonical
    // bound class method (#5128's `@@iterator` wrapper) takes its
    // receiver from the call, so pass it — mirroring `js_get_iterator`.
    // Without it the wrapper saw a stale `this` and the generator
    // yielded nothing (empty spread).
    // These roots belong to this frame, so the trap pad's restore
    // leaves them intact and reading them here is sound. Runs under
    // the trap shim (`exception::trap`); the rethrow below runs after
    // the trap returned, so it targets the enclosing handler.
    let outcome = crate::exception::trap(|| {
        crate::closure::js_closure_call0(
            js_nanbox_get_pointer(rebound_h.get_nanbox_f64())
                as *const crate::closure::ClosureHeader,
            crate::closure::JsThis::from_f64(value.get_nanbox_f64()),
        )
    });
    let iter = match outcome {
        Some(iter) => iter,
        None => {
            // Factory threw: re-propagate to the enclosing handler.
            let exc = crate::exception::pending_exception();
            crate::exception::js_clear_exception();
            crate::exception::rethrow_caught(exc)
        }
    };
    let iter_h = scope.root_nanbox_f64(iter);
    if crate::array::js_array_is_array(iter_h.get_nanbox_f64()).to_bits() == crate::value::TAG_TRUE
    {
        return (
            js_iterator_to_array(crate::array::array_values_iter(iter_h.get_nanbox_f64())),
            false,
        );
    }
    if !object_like_iterator_result(iter_h.get_nanbox_f64()) {
        let msg = b"Result of the Symbol.iterator method is not an object";
        let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
    }
    // The operand's own protocol: drained onto the spread's array
    // when there is one (no second array to copy from).
    if let Some(dest) = dest {
        return (
            drain_iterator_into(
                dest.get_raw_mut_ptr::<ArrayHeader>(),
                iter_h.get_nanbox_f64(),
            ),
            true,
        );
    }
    (js_iterator_to_array(iter_h.get_nanbox_f64()), false)
}

crate::cteval!(pure);
// This helper runs the user-observable iterator protocol and can therefore
// throw through the generated caller. Debug/test archives transport that
// throw with Rust unwinding, so their outer ABI must permit it. Production
// uses Perry's raw exception transport and must retain the plain C boundary;
// see closure/dispatch/value_call.rs (#8479).
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub extern "C" fn js_array_spread_append(dest: *mut ArrayHeader, source: f64) -> *mut ArrayHeader {
    js_array_spread_append_impl(dest, source)
}

crate::cteval!(pure);
#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_array_spread_append(
    dest: *mut ArrayHeader,
    source: f64,
) -> *mut ArrayHeader {
    js_array_spread_append_impl(dest, source)
}

fn js_array_spread_append_impl(dest: *mut ArrayHeader, source: f64) -> *mut ArrayHeader {
    // Materializing an intercepted iterator can allocate and move the
    // destination. Keep it rooted across that protocol walk and re-read it
    // before appending. Ordinary dense arrays need no temporary: the same
    // guard used by `[...array]` proves their iterator is unobservable.
    let scope = crate::gc::RuntimeHandleScope::new();
    let dest_handle = scope.root_raw_mut_ptr(dest);
    let ((arr, appended), dest) = dest_handle.across_mut::<ArrayHeader, _>(|| {
        match crate::array::dense_spread_source(source) {
            Some(arr) => (arr as *mut ArrayHeader, false),
            None => spread_values_into(source, Some(&dest_handle)),
        }
    });
    if appended {
        // An iterator operand drained its values onto `dest` itself.
        return arr;
    }
    js_array_concat(dest, arr)
}

/// `true` when `raw_ptr` is a heap `GC_TYPE_OBJECT` whose class id is one of the
/// built-in iterator families (array / map / set / string / buffer / iterator-
/// helper). These dispatch `.next()` via the class-id tower in
/// `js_native_call_method`, so they should be driven directly rather than via the
/// (now inherited) `[Symbol.iterator]` method.
pub(crate) fn is_builtin_iterator_class_id(raw_ptr: usize) -> bool {
    // Native handle ids (Web-Fetch Headers/Request/Response, streams, ws, DB,
    // …) are NaN-boxed POINTER values in the small-handle band (see
    // `value::addr_class`): registry indices, NOT heap pointers. Dereferencing
    // `raw_ptr - 8` as a GcHeader for one of them reads unmapped memory and
    // segfaults — e.g. `for (const [k, v] of response.headers)` (#4800), where
    // the lazy `for…of` protocol (#4786) routes the Headers handle
    // (id >= 0x40000) through `js_get_iterator`, which calls this check.
    // Reject the whole handle band, matching `Array.isArray` and
    // `try_dispatch_instance_method_value`. A real built-in iterator is always
    // a heap object well above this floor, so this never loses a true match.
    if crate::value::addr_class::is_handle_band(raw_ptr) {
        return false;
    }
    unsafe {
        let gc =
            (raw_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_object!((*gc).obj_type) {
            return false;
        }
        let class_id = (*(raw_ptr as *const crate::object::ObjectHeader)).class_id;
        matches!(
            class_id,
            crate::array::ARRAY_ITERATOR_CLASS_ID
                | crate::collection_iter_object::MAP_ITERATOR_CLASS_ID
                | crate::collection_iter_object::SET_ITERATOR_CLASS_ID
                | crate::buffer::BUFFER_ITERATOR_CLASS_ID
                | crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID
                | crate::iterator_helpers::ITERATOR_HELPER_CLASS_ID
                | crate::url::search_params_iter::URL_SEARCH_PARAMS_ITERATOR_CLASS_ID
        ) || class_id == crate::string::STRING_ITERATOR_CLASS_ID
    }
}

fn is_object_like_value(value: f64) -> bool {
    let bits = value.to_bits();
    if bits != 0 && bits <= 0x0000_FFFF_FFFF_FFFF {
        return bits > 0x10000 && crate::closure::is_closure_ptr(bits as usize);
    }
    crate::builtins::arithmetic::js_value_is_object(value)
}

/// #7562: the drain hit [`MAX_ITERATOR_DRAIN`] without the iterator finishing.
///
/// Throwing is the point. The previous behaviour was to fall out of the loop
/// and return whatever had accumulated, so `[...it]` handed back a short array
/// that looked entirely valid — a `RangeError` is recoverable and visible,
/// silent truncation is neither.
#[cold]
fn throw_iterator_too_long() -> ! {
    let msg = b"Iterator produced more than the maximum supported number of elements";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg_str))
}

#[cold]
fn throw_iterator_result_not_object() -> ! {
    iter_bt_dump(
        "array_throw_iterator_result_not_object",
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    let msg = b"Iterator result is not an object";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

/// `IteratorNext(iterator)` for assignment destructuring lowering.
#[unsafe(no_mangle)]
pub extern "C" fn js_iterator_next_result(iter_f64: f64) -> f64 {
    let next = named_field(iter_f64, b"next");
    let result = if is_callable_value(next) {
        unsafe {
            crate::closure::native_call_value_this(
                next,
                crate::closure::JsThis::from_f64(iter_f64),
                std::ptr::null(),
                0,
            )
        }
    } else if next.to_bits() == crate::value::TAG_UNDEFINED
        && is_builtin_iterator_class_id(crate::value::js_nanbox_get_pointer(iter_f64) as usize)
    {
        // Buffer iterators expose `next` through the native class-id tower,
        // rather than as a stored closure.  The general iterator drain uses
        // this same fallback; without it IteratorNext (and therefore
        // Uint8Array destructuring) treats an ordinary buffer iterator as if
        // it had no callable `next` at all.  Native dispatch still checks an
        // own `next` override before advancing the builtin iterator.
        unsafe {
            crate::object::js_native_call_method(
                iter_f64,
                b"next".as_ptr() as *const i8,
                4,
                std::ptr::null(),
                0,
            )
        }
    } else {
        crate::closure::throw_not_callable();
    };
    if !is_object_like_value(result) {
        iter_bt_dump("js_iterator_next_result", result);
        throw_iterator_result_not_object();
    }
    result
}

/// Convert any iterator-protocol object (has `.next()` method) to an array.
/// #7562: the drain loops below were bounded at a hardcoded 100,000 and
/// **silently returned a short array** when a longer iterator hit it —
/// `[...m.values()]` on a 250,000-entry Map produced 100,000 elements with no
/// error, no warning, and a plausible-looking result. Wrong data a caller
/// would ship, which is strictly worse than either hanging or throwing.
///
/// Node applies no such limit: `[...it]` runs until the iterator finishes or
/// the process runs out of memory. Matching that exactly would trade silent
/// truncation for an unbounded loop, so the bound stays — but it is raised to
/// JavaScript's own maximum array length and **throws** on exhaustion instead
/// of truncating. Every real workload is unaffected; a runaway iterator now
/// reports itself rather than corrupting a result.
const MAX_ITERATOR_DRAIN: usize = u32::MAX as usize - 1;

#[path = "iterator_close.rs"]
mod close;
pub use close::*;

/// Issue #1572 — same as `js_async_iterator_to_array` but reachable from
/// the node_stream crate path so flatMap can flatten an `async function*`
/// mapper result without duplicating the next()/done/value loop.
pub(crate) fn async_iterator_to_array_for_flat_map(iter_f64: f64) -> *mut ArrayHeader {
    js_async_iterator_to_array(iter_f64)
}

/// Issue #1572 — true when `value` is itself an iterator object (has a
/// callable `.next()` own field). Used by flatMap to recognise a bare
/// generator object that doesn't carry `[Symbol.asyncIterator]`.
pub(crate) fn has_iterator_next(value: f64) -> bool {
    has_named_next(value)
}

/// Resolve `Symbol.asyncIterator` and invoke it with the iterable as `this`.
pub(crate) fn call_symbol_async_iterator(value: f64) -> Option<f64> {
    let sym = crate::symbol::well_known_symbol("asyncIterator");
    if sym.is_null() {
        return None;
    }
    let sym_f64 = f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits());
    let method = unsafe { crate::symbol::js_object_get_symbol_property(value, sym_f64) };
    if !is_callable_value(method) {
        return None;
    }
    let iterator = unsafe {
        crate::closure::native_call_value_this(
            method,
            crate::closure::JsThis::from_f64(value),
            std::ptr::null(),
            0,
        )
    };
    if iterator.to_bits() == crate::value::TAG_UNDEFINED {
        None
    } else {
        Some(iterator)
    }
}

fn settled_promise_value(value: f64) -> Option<f64> {
    if crate::promise::js_value_is_promise(value) == 0 {
        return Some(value);
    }
    let promise = crate::value::js_nanbox_get_pointer(value) as *mut crate::promise::Promise;
    if promise.is_null() {
        return None;
    }
    for _ in 0..10_000 {
        if unsafe { (*promise).state } != crate::promise::PromiseState::Pending {
            break;
        }
        if crate::promise::js_promise_run_microtasks() == 0 {
            break;
        }
    }
    unsafe {
        match (*promise).state {
            crate::promise::PromiseState::Fulfilled => Some((*promise).value),
            crate::promise::PromiseState::Pending | crate::promise::PromiseState::Rejected => None,
        }
    }
}

/// Used by spread on generators, Array.from on generators, etc.
/// Calls `.next()` in a loop until `.done` is true, collecting `.value` entries.
// `.next()` is arbitrary user code. Match the conditional ABI on the dynamic
// call bridges so a debug/test archive can carry a catchable throw across this
// exported helper without rustc's abort-on-unwind guard.
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub extern "C" fn js_iterator_to_array(iter_f64: f64) -> *mut ArrayHeader {
    js_iterator_to_array_impl(iter_f64)
}

#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_iterator_to_array(iter_f64: f64) -> *mut ArrayHeader {
    js_iterator_to_array_impl(iter_f64)
}

fn js_iterator_to_array_impl(iter_f64: f64) -> *mut ArrayHeader {
    drain_iterator_into(std::ptr::null_mut(), iter_f64)
}

/// `js_array_spread_append_iterator(dest, iterator)`: the drain of a spread
/// operand whose `[Symbol.iterator]()` the call site already called (a class
/// instance whose prototype chain the site proved holds the declared
/// generator member, `proto_constants::emit_iterator_call`). GetIterator's
/// remaining step (the result must be an object), then IteratorStepValue until
/// done, each value appended to `dest` in place. Returns the (possibly moved)
/// `dest`.
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub extern "C" fn js_array_spread_append_iterator(
    dest: *mut ArrayHeader,
    iter: f64,
) -> *mut ArrayHeader {
    spread_append_iterator(dest, iter)
}

#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_array_spread_append_iterator(
    dest: *mut ArrayHeader,
    iter: f64,
) -> *mut ArrayHeader {
    spread_append_iterator(dest, iter)
}

fn spread_append_iterator(dest: *mut ArrayHeader, iter: f64) -> *mut ArrayHeader {
    if !object_like_iterator_result(iter) {
        let msg = b"Result of the Symbol.iterator method is not an object";
        let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
    }
    drain_iterator_into(dest, iter)
}

/// Append every value `iter` produces to `dest` (IteratorStepValue until
/// done) and return the (possibly moved) `dest`; a null `dest` drains into a
/// fresh array. The one drain behind `js_iterator_to_array` and
/// `js_array_spread_append_iterator`.
fn drain_iterator_into(dest: *mut ArrayHeader, iter_f64: f64) -> *mut ArrayHeader {
    use crate::value::js_nanbox_get_pointer;

    // #7475: EVERY value this loop carries across a `.next()` call is a
    // GC-managed object, and `.next()` allocates the `{ value, done }` result
    // — so any of the four can be moved by the copying minor that allocation
    // triggers. Before this scope they lived in bare Rust locals, which the
    // collector cannot see and therefore never rewrites:
    //
    //   * the iterator object itself. A moved iterator leaves the pre-move
    //     copy in retired from-space; the next `.next()` dispatch reads its
    //     STALE field 0 (an array iterator's backing array), and
    //     `dispatch_array_iterator_method` then calls `js_array_length` on a
    //     from-space address. That is the exact fault
    //     `PERRY_GC_PROTECT_FROMSPACE=1` reports for `[...arr]` at scale.
    //   * the accumulator array, re-read on every push.
    //   * the `next` closure (non-movable, but sweepable while unreferenced).
    //   * the two interned property keys.
    //
    // The per-iteration result object gets ONE reusable scratch slot rather
    // than a fresh handle each turn — the loop runs up to 100k times and a
    // push-per-iteration would grow the handle stack without bound.
    //
    // Every handle here is NaN-boxed rather than `root_raw_*_ptr`, so reading
    // one back is a `get_nanbox_f64` at the point of use and the module stays
    // out of `scripts/raw_handle_debt.py`'s ledger.
    let scope = crate::gc::RuntimeHandleScope::new();

    // The iterator is rooted FIRST, before anything in this function allocates:
    // `js_array_alloc` below can trigger a copying minor, and until the value is
    // in a scope slot the collector has nothing to rewrite. Rooting a
    // non-pointer (`undefined`/`null`) is harmless — the visitor ignores it —
    // so the null check reads back through the handle rather than gating it.
    let iter_h = scope.root_nanbox_f64(iter_f64);

    let arr = if dest.is_null() {
        js_array_alloc(8)
    } else {
        dest
    }; // a fresh array starts with capacity 8
    let result_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(arr as i64));
    let read_result = || js_nanbox_get_pointer(result_h.get_nanbox_f64()) as *mut ArrayHeader;

    // Get the iterator object pointer
    if js_nanbox_get_pointer(iter_h.get_nanbox_f64()) == 0 {
        return read_result();
    }

    // GetIterator's record: [[NextMethod]] is read once, before any step
    // (a getter on `next` runs once), and each step is IteratorStepValue
    // through the protocol `for…of` uses: the builtin families step natively,
    // a sync generator with its intrinsic `next` resumes directly (no
    // `{ value, done }` object), anything else is Call(next, iterator) with
    // the result validated and read by ordinary [[Get]].
    let next_h = scope
        .root_nanbox_f64(unsafe { super::iterator_step::iterator_next_method_rooted(&iter_h) });
    for drained in 0..MAX_ITERATOR_DRAIN {
        if drained == MAX_ITERATOR_DRAIN - 1 {
            // Reached the cap with the iterator still producing: refuse rather
            // than return a short array (#7562).
            throw_iterator_too_long();
        }
        let mut value = f64::from_bits(crate::value::TAG_UNDEFINED);
        let done = unsafe {
            super::iterator_step::js_iterator_step(
                iter_h.get_nanbox_f64(),
                next_h.get_nanbox_f64(),
                &mut value,
            )
        };
        if done != 0 {
            break;
        }
        // The push can grow (allocate) before it stores the value.
        let item_scope = crate::gc::RuntimeHandleScope::new();
        let value_h = item_scope.root_nanbox_f64(value);
        let pushed = js_array_push_f64(read_result(), value_h.get_nanbox_f64());
        result_h.set_nanbox_f64(crate::value::js_nanbox_pointer(pushed as i64));
    }

    read_result()
}

/// `BindingRestElement` / `AssignmentRestElement` iterator drain for
/// destructuring (`let [...rest] = src`, `method([...rest]) {}`). Spec §8.5.3
/// ArrayBindingPattern step for a rest element: if the iterator is already
/// done, the rest is an empty array; otherwise drain the remaining values into
/// a fresh array (which leaves the iterator exhausted). `done_f64` carries the
/// destructuring `[[Done]]` flag so a rest after an exhausted iterator
/// (`let [a, b, ...r] = [1]`) yields `[]` without re-invoking `next()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_iterator_rest_to_array(iter_f64: f64, done_f64: f64) -> f64 {
    if crate::value::js_is_truthy(done_f64) != 0 {
        let arr = js_array_alloc(0);
        return crate::value::js_nanbox_pointer(arr as i64);
    }
    let arr = js_iterator_to_array(iter_f64);
    crate::value::js_nanbox_pointer(arr as i64)
}

fn js_async_iterator_to_array(iter_f64: f64) -> *mut ArrayHeader {
    use crate::closure;
    use crate::object::{js_object_get_field_by_name, ObjectHeader};
    use crate::string::js_string_from_bytes;
    use crate::value::{js_nanbox_get_pointer, TAG_TRUE, TAG_UNDEFINED};

    let arr = js_array_alloc(8);
    let iter_ptr = js_nanbox_get_pointer(iter_f64);
    if iter_ptr == 0 {
        return arr;
    }
    let _ = iter_ptr;
    // OWN-field only (see sync variant): inherited built-in `.next` needs the
    // class-id method tower to bind `this`.
    let next_val = crate::object::js_object_get_own_field_or_undef(iter_f64, b"next".as_ptr(), 4);
    let next_val = crate::value::JSValue::from_bits(next_val.to_bits());
    let next_f64 = unsafe { f64::from_bits(std::mem::transmute::<_, u64>(next_val)) };
    let next_ptr = if next_val.is_undefined() {
        std::ptr::null::<closure::ClosureHeader>()
    } else {
        // #9019: same non-callable own `next` guard as `js_iterator_to_array`.
        if !is_callable_value(next_f64) {
            crate::closure::throw_not_callable();
        }
        js_nanbox_get_pointer(next_f64) as *const closure::ClosureHeader
    };
    let use_method_dispatch = next_ptr.is_null();
    let done_key = js_string_from_bytes(b"done".as_ptr(), 4);
    let value_key = js_string_from_bytes(b"value".as_ptr(), 5);
    let mut result = arr;

    for drained in 0..MAX_ITERATOR_DRAIN {
        if drained == MAX_ITERATOR_DRAIN - 1 {
            // Reached the cap with the iterator still producing: refuse rather
            // than return a short array (#7562).
            throw_iterator_too_long();
        }
        let step = if use_method_dispatch {
            unsafe {
                crate::object::js_native_call_method(
                    iter_f64,
                    b"next".as_ptr() as *const i8,
                    4,
                    std::ptr::null(),
                    0,
                )
            }
        } else {
            // Call(next, iterator) — bind `this` for the stored-closure path
            // (#9019), mirroring `js_iterator_to_array`.
            closure::js_closure_call1(
                next_ptr,
                closure::JsThis::from_f64(iter_f64),
                f64::from_bits(TAG_UNDEFINED),
            )
        };
        let Some(step_result) = settled_promise_value(step) else {
            break;
        };
        let result_ptr = js_nanbox_get_pointer(step_result);
        if result_ptr == 0 {
            break;
        }
        let result_obj = result_ptr as *const ObjectHeader;
        let done_val = js_object_get_field_by_name(result_obj, done_key);
        let done_bits = unsafe { std::mem::transmute::<_, u64>(done_val) };
        if done_bits == TAG_TRUE {
            break;
        }
        let val = js_object_get_field_by_name(result_obj, value_key);
        let val_f64 = unsafe { f64::from_bits(std::mem::transmute::<_, u64>(val)) };
        result = js_array_push_f64(result, val_f64);
    }

    result
}

/// The %AsyncFromSyncIteratorPrototype% reactions this module parks on a
/// value promise are runtime-internal Promise continuations; under a host job
/// queue they are authenticated by exact code and capture count.
#[cfg(feature = "native-host-jobs")]
pub(crate) fn native_promise_internal_shape(code: *const u8, captures: u32) -> bool {
    (code == async_from_sync_fulfilled as *const u8 && captures == 2)
        || (code == async_from_sync_rejected_value as *const u8 && captures == 3)
}

/// The wrapper's own `next`/`return`/`throw`/`[Symbol.asyncIterator]`
/// closures (CreateAsyncFromSyncIterator): runtime algorithms over captured
/// iterator state, callable by authored code like any built-in method.
#[cfg(feature = "native-host-objects")]
pub(crate) fn is_async_from_sync_method(code: *const u8, captures: u32) -> bool {
    (code == async_from_sync_next as *const u8 && captures == 2)
        || (captures == 1
            && (code == async_from_sync_return as *const u8
                || code == async_from_sync_throw as *const u8
                || code == async_from_sync_async_iterator as *const u8))
}
