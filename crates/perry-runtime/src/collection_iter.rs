//! Shared iterable-consumption + validation for the `Map`/`Set`/`WeakMap`/
//! `WeakSet` constructors (issues #2770/#2771/#2772).
//!
//! JS collection constructors run `AddEntriesFromIterable` / the Set
//! constructor's iterable loop. Both require the init argument to be a real
//! iterable: `null`/`undefined` mean "empty", and any other value that is
//! not iterable throws
//! `TypeError: <type> [<value> ]is not iterable (cannot read property
//! Symbol(Symbol.iterator))` — matching Node exactly.
//!
//! This module centralizes (a) the iterability classification + Node error
//! message, and (b) materializing the yielded values into a plain Array via
//! the existing [`crate::array::js_for_of_to_array`] machinery (which already
//! handles Array / String / Map / Set / custom `[Symbol.iterator]` objects).
//! The collection-specific runtime helpers (`js_map_from_iterable`,
//! `js_set_from_iterable`, `js_weakmap_init_iterable`, `js_weakset_init_iterable`)
//! call into here so the throw-vs-empty-vs-consume decision lives in one place.

use crate::value::{JSValue, TAG_NULL, TAG_UNDEFINED, js_jsvalue_to_string, js_nanbox_get_pointer};

/// `typeof`-style word for a non-iterable value, used to build the Node
/// "<type> is not iterable" message. `null`/`undefined` are handled by the
/// caller (they never throw), so they are not produced here.
fn typeof_word(value: f64) -> &'static str {
    let jsv = JSValue::from_bits(value.to_bits());
    if jsv.is_number() {
        "number"
    } else if jsv.is_bool() {
        "boolean"
    } else if jsv.is_bigint() {
        "bigint"
    } else if jsv.is_any_string() {
        // Strings are iterable; never reaches the throw path. Kept for
        // completeness.
        "string"
    } else {
        let raw = js_nanbox_get_pointer(value);
        if raw != 0 && crate::symbol::is_registered_symbol(raw as usize) {
            "symbol"
        } else if raw != 0 && crate::closure::is_closure_ptr(raw as usize) {
            "function"
        } else {
            "object"
        }
    }
}

/// Build the Node TypeError message prefix for a non-iterable value.
///
/// Node prints the *value* only for `number` and `boolean` (`number 5`,
/// `boolean true`); for `bigint`/`symbol`/`function`/`object` it prints just
/// the type word.
fn not_iterable_message(value: f64) -> String {
    let word = typeof_word(value);
    let with_value = match word {
        "number" | "boolean" => {
            let s_ptr = js_jsvalue_to_string(value);
            if s_ptr.is_null() {
                None
            } else {
                let s = unsafe {
                    let byte_len = (*s_ptr).byte_len as usize;
                    let data = (s_ptr as *const u8)
                        .add(std::mem::size_of::<crate::string::StringHeader>());
                    String::from_utf8_lossy(std::slice::from_raw_parts(data, byte_len)).into_owned()
                };
                Some(format!("{} {}", word, s))
            }
        }
        _ => None,
    };
    let head = with_value.unwrap_or_else(|| word.to_string());
    format!(
        "{} is not iterable (cannot read property Symbol(Symbol.iterator))",
        head
    )
}

/// Throw the Node `TypeError: <type> is not iterable (...)` for a
/// non-iterable constructor init value. Never returns.
pub(crate) fn throw_not_iterable(value: f64) -> ! {
    let msg = not_iterable_message(value);
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

/// True if `value` is a JS iterable (array, string, Map, Set, or any heap
/// object carrying a callable `[Symbol.iterator]`). `null`/`undefined` are
/// NOT iterable here (the caller handles them as empty before calling).
pub(crate) fn is_iterable(value: f64) -> bool {
    let jsv = JSValue::from_bits(value.to_bits());
    if jsv.is_any_string() {
        return true;
    }
    if crate::array::js_array_is_array(value).to_bits() == crate::value::TAG_TRUE {
        return true;
    }
    let raw = js_nanbox_get_pointer(value);
    if raw == 0 {
        return false;
    }
    let addr = raw as usize;
    if crate::map::is_registered_map(addr) || crate::set::is_registered_set(addr) {
        return true;
    }
    // A built-in iterator object — an array/map/set/string/buffer/iterator-
    // helper iterator — IS already an iterator and is therefore iterable
    // (`[Symbol.iterator]()` returns itself). Mirrors the equivalent
    // `is_builtin_iterator_class_id` arm in `js_get_iterator`.
    if crate::array::is_builtin_iterator_class_id(addr) {
        return true;
    }
    // A generator object (`g()` from `function* g(){}`) is lowered by Perry to a
    // plain object with own closure-valued `next`/`return`/`throw` methods and
    // NO `[Symbol.iterator]` symbol property, so the generic check below misses
    // it. Generators ARE iterable (`[Symbol.iterator]()` returns themselves), so
    // without this `js_array_like_to_array` — call / `new` / super spread of a
    // generator (`f(...g())`, `new C(...g())`) and `new Map/Set(g())` — fell
    // through to the array-reinterpret garbage path. `js_get_iterator` returns
    // the generator unchanged (its own `.next()` drives the state machine).
    if crate::object::js_util_types_is_generator_object(value).to_bits() == crate::value::TAG_TRUE {
        return true;
    }
    // Generic object: iterable iff it exposes a callable `[Symbol.iterator]`.
    if !crate::object::is_valid_obj_ptr(raw as *const u8) {
        return false;
    }
    let iter_wk = crate::symbol::well_known_symbol("iterator");
    if iter_wk.is_null() {
        return false;
    }
    let sym_f64 = f64::from_bits(JSValue::pointer(iter_wk as *const u8).bits());
    let iter_fn = unsafe { crate::symbol::js_object_get_symbol_property(value, sym_f64) };
    if iter_fn.to_bits() == TAG_UNDEFINED {
        return false;
    }
    let fn_raw = js_nanbox_get_pointer(iter_fn);
    fn_raw != 0 && crate::closure::is_closure_ptr(fn_raw as usize)
}

pub(crate) fn is_null_or_undefined(value: f64) -> bool {
    matches!(value.to_bits(), TAG_UNDEFINED | TAG_NULL)
}

pub(crate) fn throw_type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg));
}

pub(crate) fn is_callable(value: f64) -> bool {
    let raw = js_nanbox_get_pointer(value) & !0x7;
    if raw >= 0x10000 {
        return true;
    }
    crate::proxy_hooks::proxy_is_proxy(value) == 1
}

#[derive(Clone, Copy)]
pub(crate) enum MapInsert {
    Value(f64),
    Computed(f64),
}

impl MapInsert {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Value(_) => "getOrInsert",
            Self::Computed(_) => "getOrInsertComputed",
        }
    }

    // IsCallable runs even on a hit, after the receiver brand check.
    pub(crate) fn validate(self, message: &'static str) {
        if let Self::Computed(cb) = self
            && !crate::proxy_hooks::proxy_wraps_callable(cb)
        {
            throw_type_error(message);
        }
    }

    pub(crate) fn resolve(self, key: f64) -> f64 {
        match self {
            Self::Value(value) => value,
            Self::Computed(cb) => unsafe {
                crate::closure::call_value(cb, crate::closure::JsThis::UNDEFINED, &[key])
            },
        }
    }
}

pub(crate) fn require_callable(value: f64, name: &str) -> f64 {
    if is_callable(value) {
        return value;
    }
    throw_type_error(&format!("{name} is not a function"));
}

pub(crate) fn normalize_callable_value(value: f64) -> f64 {
    let raw = js_nanbox_get_pointer(value) & !0x7;
    if raw >= 0x10000 {
        return crate::value::js_nanbox_pointer(raw);
    }
    value
}

/// R-UNBORN-CALL for the collection constructors: whether the constructor's
/// `Get(receiver, adder)` is the declared builtin `adder` of `family`'s
/// UNBORN prototype (`%Map.prototype%` / `%Set.prototype%`), so the adder
/// runs natively without the `Get` (which would birth the family).
///
/// * `receiver` is fresh from the constructor (no code has run with it), so
///   it has no own key;
/// * it records no `[[Prototype]]` (a custom `new.target` records one,
///   `native_receiver::apply_prototype`), so its prototype is this realm's
///   `%Map.prototype%` / `%Set.prototype%`, the one the `Get` reads;
/// * that prototype is unborn: it holds exactly its declared keys
///   (`runtime_layouts::MAP_PROTOTYPE` / `SET_PROTOTYPE`), and `adder` is a
///   declared data METHOD there. A born prototype answers `false` (its `Get`
///   reads structure and births nothing; a patched adder is seen there).
///
/// GC leaf: allocates nothing and runs no code.
pub(crate) fn constructor_adder_declared(
    family: crate::object::BuiltinConstructorIdentity,
    receiver_addr: usize,
    adder: &[u8],
) -> bool {
    use crate::object::BuiltinConstructorIdentity as I;
    use crate::object::builtin_proto::{BuiltinProto, prototype_unwritten};
    use crate::object::runtime_layouts as rl;
    let (atoms, proto_family) = match family {
        I::Map => (rl::MAP_PROTOTYPE::ATOMS, BuiltinProto::Map),
        I::Set => (rl::SET_PROTOTYPE::ATOMS, BuiltinProto::Set),
        _ => return false,
    };
    // Unborn: its declaration. Born (on its declared layout, CHAINIMG) and
    // unwritten since the realm sealed it (its own shadow bit, one load): it
    // still holds the declared builtins, `adder` an own data method.
    (crate::array::intrinsic_prototype_addr_if_bound(family) == 0
        || prototype_unwritten(proto_family))
        && crate::object::prototype_chain::object_static_prototype(receiver_addr).is_none()
        && rl::declared_key(atoms, adder) == rl::DeclaredKey::Method
}

/// The constructor's spec Get(receiver, adder): its actual prototype,
/// including a subclass or custom new.target, decides the method.
pub(crate) fn constructor_adder(method_name: &str, receiver: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
    let obj = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64())
        as *const crate::object::ObjectHeader;
    f64::from_bits(crate::object::js_object_get_field_by_name(obj, key).bits())
}

pub(crate) fn builtin_prototype_method(builtin_name: &str, method_name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
    let proto = crate::object::builtin_prototype_value(builtin_name);
    let proto_ptr = js_nanbox_get_pointer(proto) as *const crate::object::ObjectHeader;
    if proto_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        crate::object::own_data_field_by_name(proto_ptr, key)
            .map(|value| f64::from_bits(value.bits()))
            .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
    }
}

/// # Safety
/// `builtin_ptr` must be readable for `builtin_len` bytes, and `method_ptr` must be
/// readable for `method_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_builtin_prototype_method_value(
    builtin_ptr: *const u8,
    builtin_len: usize,
    method_ptr: *const u8,
    method_len: usize,
) -> f64 {
    let builtin = match std::str::from_utf8(std::slice::from_raw_parts(builtin_ptr, builtin_len)) {
        Ok(value) => value,
        Err(_) => return f64::from_bits(TAG_UNDEFINED),
    };
    let method = match std::str::from_utf8(std::slice::from_raw_parts(method_ptr, method_len)) {
        Ok(value) => value,
        Err(_) => return f64::from_bits(TAG_UNDEFINED),
    };
    // Prefer the actual method object installed on the built-in prototype so a
    // folded `Number.prototype.toString` value-read resolves to the SAME
    // closure that a boxed wrapper reaches via its [[Prototype]] chain
    // (`(new Number()).toString === Number.prototype.toString`, test262
    // S15.7.5_A1_T0*). The primitive-wrapper prototypes install their real
    // thunks (`primitive_proto_thunks::install_primitive_proto_methods`), so
    // the proto field is authoritative; only synthesize a fresh closure when
    // the prototype carries no own method under that name.
    let installed = builtin_prototype_method(builtin, method);
    if installed.to_bits() != TAG_UNDEFINED {
        return installed;
    }
    crate::object::primitive_proto_method_value(builtin, method)
        .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}

pub(crate) enum ConstructorIter {
    Empty,
    Array(f64),
    Iterator(f64),
}

pub(crate) fn constructor_iter(value: f64) -> ConstructorIter {
    if is_null_or_undefined(value) {
        return ConstructorIter::Empty;
    }
    let jsv = JSValue::from_bits(value.to_bits());
    // Only the source can qualify for indexed iteration. Overrides and
    // proxies take GetIterator below, even if it returns another array.
    if unsafe { crate::array::js_array_record_needs_iterator(value) } == 0 {
        return ConstructorIter::Array(value);
    }
    if jsv.is_any_string() {
        let arr_f64 = crate::array::js_for_of_to_array(value);
        return ConstructorIter::Array(arr_f64);
    }
    let iter = crate::symbol::get_iterator_or_throw(value, throw_not_iterable);
    ConstructorIter::Iterator(iter)
}

pub(crate) fn call_capturing_throw(
    call: impl FnOnce() -> f64,
) -> Result<f64, crate::exception::Caught> {
    crate::exception::catch_thrown(call)
}

pub(crate) fn call_with_this_capturing_throw(
    callee: f64,
    this_value: f64,
    args: &[f64],
) -> Result<f64, crate::exception::Caught> {
    call_capturing_throw(|| unsafe {
        crate::closure::native_call_value_this(
            callee,
            crate::closure::JsThis::from_f64(this_value),
            args.as_ptr(),
            args.len(),
        )
    })
}

pub(crate) fn iterator_close(iter: f64) {
    let _ = call_capturing_throw(|| unsafe {
        crate::object::js_native_call_method(
            iter,
            b"return".as_ptr() as *const i8,
            "return".len(),
            std::ptr::null(),
            0,
        )
    });
}

/// IteratorClose with the throw completion `thrown`, then rethrow it. `iter` is
/// the value after the call that threw: the caller reads it from its root. The
/// iterator's `return` is user code that can collect, so the pending value is
/// held in a root and read back after the call.
pub(crate) fn iterator_close_and_rethrow(iter: f64, thrown: crate::exception::Caught) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let thrown = thrown.root(&scope);
    iterator_close(iter);
    crate::exception::rethrow_caught(thrown.caught())
}

/// The Map / WeakMap constructors' answer to a yielded value that is not an
/// object: IteratorClose, then the TypeError that names the value.
pub(crate) fn close_and_throw_not_entry_object(iter: Option<f64>, entry: f64) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let entry = scope.root_nanbox_f64(entry);
    if let Some(iter) = iter {
        iterator_close(iter);
    }
    throw_not_entry_object(entry.get_nanbox_f64())
}

/// `Get(entry, "0")`, then `Get(entry, "1")`: the entry is read from its root
/// for the second one, and the key from its own after it.
pub(crate) fn entry_key_value(entry: crate::gc::RuntimeHandle<'_>) -> (f64, f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let get = |index: f64| {
        crate::object::js_object_get_index_polymorphic(
            entry.get_nanbox_f64().to_bits() as i64,
            index,
        )
    };
    let key = scope.root_nanbox_f64(get(0.0));
    let value = get(1.0);
    (key.get_nanbox_f64(), value)
}

/// IteratorStepValue on the record `(iter, next)`: the one step
/// ([`crate::array::js_iterator_step`]). `next` was read once, at GetIterator
/// ([`iterator_next_method`]). `None` when done.
pub(crate) fn iterator_next_value(iter: f64, next: f64) -> Option<f64> {
    let mut value = f64::from_bits(crate::value::TAG_UNDEFINED);
    if unsafe { crate::array::js_iterator_step(iter, next, &mut value) } != 0 {
        return None;
    }
    Some(value)
}

/// One step of the array iterator over the source of an indexed
/// ([`ConstructorIter::Array`]) walk: the element at `index`, or `None` once
/// `index` reaches the length. The length is read again at every step, as
/// %ArrayIteratorPrototype%.next does, so an adder that grows or shortens the
/// source array is followed. The array is read from its root: the previous
/// step ran user code.
pub(crate) fn array_step_value(arr: &crate::gc::RuntimeHandle<'_>, index: u32) -> Option<f64> {
    crate::array::array_step_get(arr.get_nanbox_f64(), index)
}

/// The iterator record's `next` read: once per record, before any step.
pub(crate) fn iterator_next_method(iter: f64) -> f64 {
    unsafe { crate::array::js_iterator_next_method(iter) }
}

/// True if a yielded value is a JS *object* (array, plain object, function,
/// Map, Set, …) — i.e. anything `Type(v) === Object`. Primitives (number,
/// boolean, string, bigint, symbol, null, undefined) are NOT entry objects,
/// matching Node's `new Map([1])` / `new Map(['ab'])` throws.
pub(crate) fn is_entry_object(value: f64) -> bool {
    let jsv = JSValue::from_bits(value.to_bits());
    if jsv.is_number()
        || jsv.is_bool()
        || jsv.is_bigint()
        || jsv.is_any_string()
        || jsv.is_undefined()
        || jsv.is_null()
    {
        return false;
    }
    let raw = js_nanbox_get_pointer(value);
    if raw == 0 {
        return false;
    }
    // Symbols are primitives despite being pointer-tagged.
    !crate::symbol::is_registered_symbol(raw as usize)
}

/// Throw `TypeError: Iterator value <v> is not an entry object` (used by the
/// Map / WeakMap constructors when a yielded value is not an object). Never
/// returns.
pub(crate) fn throw_not_entry_object(value: f64) -> ! {
    let v_str = value_display(value);
    let msg = format!("Iterator value {} is not an entry object", v_str);
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

/// Node's display string for a value embedded in a TypeError message
/// (`Symbol(s)`, `5`, `ab`, `null`, `undefined`, `true`). Uses the standard
/// `js_jsvalue_to_string` for everything except symbols, which it renders as
/// `Symbol(<desc>)`.
fn value_display(value: f64) -> String {
    let raw = js_nanbox_get_pointer(value);
    let s_ptr = if raw != 0 && crate::symbol::is_registered_symbol(raw as usize) {
        // `js_symbol_to_string` already renders `Symbol(<desc>)`.
        unsafe { crate::symbol::js_symbol_to_string(value) as *mut crate::string::StringHeader }
    } else {
        js_jsvalue_to_string(value)
    };
    if s_ptr.is_null() {
        return String::new();
    }
    unsafe {
        let byte_len = (*s_ptr).byte_len as usize;
        let data = (s_ptr as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, byte_len)).into_owned()
    }
}

#[cfg(test)]
#[path = "collection_iter_rooting_tests.rs"]
mod rooting_tests;
