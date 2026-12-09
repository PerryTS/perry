//! Iterator helpers (ECMA-262 27.1.3 / 27.1.4, ES2025, plus `Iterator.concat`)
//! for a native host realm.
//!
//! The host graph allocates %Iterator.prototype% (family 9),
//! %IteratorHelperPrototype% (59), %WrapForValidIteratorPrototype% (60) and the
//! %Iterator% constructor (159, a native binding constructor). This module
//! populates them with the spec algorithms: every user callback, `next`,
//! `return` and property read goes through the realm's ordinary operations, an
//! abrupt completion closes the underlying iterator (IfAbruptCloseIterator),
//! and helper objects follow the generator state machine of
//! CreateIteratorFromClosure (running / completed, GeneratorValidate).
//!
//! Helper and wrapper objects carry their internal slots as private
//! runtime-symbol keys of their own layout (their first keys, read and written
//! by storage slot) on an object with a reserved class id: no program can read,
//! forge or overwrite them, and a program property added to a helper takes a
//! slot after them.
use super::host_core_intrinsics::{
    completion, define_data, factory_function, intrinsic_default_prototype, protected,
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    object::{
        host_objects::HostObjectResult, js_object_alloc, js_object_get_field, js_object_set_field,
        layout_desc::StaticAtom, runtime_layouts, ObjectHeader,
    },
    value::{JSValue, POINTER_MASK, TAG_FALSE, TAG_TRUE, TAG_UNDEFINED},
};

/// Reserved class ids of the two internal-slot object kinds (scanned by
/// scripts/class_id_collisions.py).
pub(crate) const HOST_ITERATOR_HELPER_CLASS_ID: u32 = 0xFFFF_00E0;
pub(crate) const HOST_WRAP_FOR_VALID_ITERATOR_CLASS_ID: u32 = 0xFFFF_00E1;

/// Host intrinsic families (NativeCorePrototypes::IntrinsicPrototype).
const FAMILY_ITERATOR_PROTOTYPE: u32 = 9;
const FAMILY_HELPER_PROTOTYPE: u32 = 59;
const FAMILY_WRAP_PROTOTYPE: u32 = 60;
const FAMILY_ITERATOR_CONSTRUCTOR: u32 = 159;

// Helper fields.
const F_ITERATOR: u32 = 0; // underlying iterator (concat: the item list array)
const F_NEXT: u32 = 1; // underlying [[NextMethod]]
const F_OP: u32 = 2;
const F_ARG: u32 = 3; // callback, or remaining count for take/drop
const F_COUNTER: u32 = 4;
const F_STATE: u32 = 5;
const F_INNER: u32 = 6; // flatMap / concat inner iterator (or undefined)
const F_INNER_NEXT: u32 = 7;
const F_INDEX: u32 = 8; // concat: next item index
const HELPER_FIELDS: u32 = 9;
/// The private keys of the helper slots, in field order.
const HELPER_SLOTS: [&StaticAtom; HELPER_FIELDS as usize] = [
    &runtime_layouts::NP_SYMBOL_UNDERLYING_ITERATOR,
    &runtime_layouts::NP_SYMBOL_UNDERLYING_NEXT_METHOD,
    &runtime_layouts::NP_SYMBOL_HELPER_OPERATION,
    &runtime_layouts::NP_SYMBOL_HELPER_ARGUMENT,
    &runtime_layouts::NP_SYMBOL_HELPER_COUNTER,
    &runtime_layouts::NP_SYMBOL_GENERATOR_STATE,
    &runtime_layouts::NP_SYMBOL_INNER_ITERATOR,
    &runtime_layouts::NP_SYMBOL_INNER_NEXT_METHOD,
    &runtime_layouts::NP_SYMBOL_CONCAT_INDEX,
];
/// The wrapper's [[Iterated]] record: `F_ITERATOR`, `F_NEXT`.
const WRAP_SLOTS: [&StaticAtom; 2] = [
    &runtime_layouts::NP_SYMBOL_UNDERLYING_ITERATOR,
    &runtime_layouts::NP_SYMBOL_UNDERLYING_NEXT_METHOD,
];

const OP_MAP: f64 = 0.0;
const OP_FILTER: f64 = 1.0;
const OP_TAKE: f64 = 2.0;
const OP_DROP: f64 = 3.0;
const OP_FLAT_MAP: f64 = 4.0;
const OP_CONCAT: f64 = 5.0;

const STATE_START: f64 = 0.0;
const STATE_YIELD: f64 = 1.0;
const STATE_RUNNING: f64 = 2.0;
const STATE_DONE: f64 = 3.0;

const FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}
fn boolean(value: bool) -> f64 {
    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}
fn is_undefined(value: f64) -> bool {
    value.to_bits() == TAG_UNDEFINED
}
fn is_nullish(value: f64) -> bool {
    matches!(value.to_bits(), TAG_UNDEFINED | crate::value::TAG_NULL)
}
fn is_object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
}
fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
fn symbol(name: &str) -> f64 {
    crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol(name) as i64)
}
fn type_error(message: &str) -> ! {
    crate::object::throw_object_type_error(message.as_bytes())
}
fn range_error(message: &str) -> ! {
    crate::typedarray::throw_range_error(message.as_bytes())
}
fn get(object: f64, key: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let key = scope.root_nanbox_f64(key);
    crate::value::js_dyn_index_get(object.get_nanbox_f64(), key.get_nanbox_f64())
}
fn get_named(object: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let key = scope.root_nanbox_f64(text(name));
    get(object.get_nanbox_f64(), key.get_nanbox_f64())
}
fn call(function: f64, receiver: f64, arguments: &[f64]) -> f64 {
    if !crate::object::value_is_callable(function) {
        type_error(&format!("{} is not a function", describe(function)));
    }
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    match crate::object::host_global::invoke_function(function, receiver, arguments) {
        Ok(value) => value,
        Err(reason) => crate::exception::throw_open(reason),
    }
}
fn catching(body: impl FnOnce() -> f64) -> Result<f64, f64> {
    crate::exception::js_call_catching(body)
}
fn to_string(value: f64) -> String {
    let s = crate::builtins::js_string_coerce(value);
    crate::string::string_as_str(s).to_string()
}
fn to_number(value: f64) -> f64 {
    super::host_language_intrinsics::to_number(value, false)
}

/// V8's rendering of a non-callable/non-object value in TypeError messages.
fn describe(value: f64) -> String {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        "undefined".to_string()
    } else if jv.is_null() {
        "null".to_string()
    } else if jv.is_bool() {
        format!("boolean {}", jv.as_bool())
    } else if jv.is_number() {
        format!("number {}", to_string(value))
    } else if jv.is_any_string() {
        format!("string \"{}\"", to_string(value))
    } else if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        "symbol".to_string()
    } else if jv.is_bigint() {
        format!("bigint {}", to_string(value))
    } else {
        let tag = unsafe { crate::object::js_object_to_string(value) };
        let tag = crate::string::string_as_str(crate::value::js_jsvalue_to_string(tag)).to_string();
        // "[object Object]" -> "#<Object>"
        format!(
            "#<{}>",
            tag.trim_start_matches("[object ").trim_end_matches(']')
        )
    }
}

fn field(object: f64, index: u32) -> f64 {
    let raw = (object.to_bits() & POINTER_MASK) as *const ObjectHeader;
    f64::from_bits(js_object_get_field(raw, index).bits())
}
fn set_field(object: f64, index: u32, value: f64) {
    let raw = (object.to_bits() & POINTER_MASK) as *mut ObjectHeader;
    js_object_set_field(raw, index, JSValue::from_bits(value.to_bits()));
}
fn has_class(value: f64, class_id: u32) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let addr = (value.to_bits() & POINTER_MASK) as usize;
    unsafe {
        crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|h| h.obj_type == crate::gc::GC_TYPE_OBJECT)
            && (*(addr as *const ObjectHeader)).class_id == class_id
    }
}

/// An internal-slot object of `class_id` whose [[Prototype]] is `family` of
/// the realm owning `owner`, its internal slots `slots` (field `i` is
/// `slots[i]`) holding `undefined`.
fn alloc_internal(owner: f64, class_id: u32, slots: &[&'static StaticAtom], family: u32) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let object = scope.root_raw_mut_ptr(js_object_alloc(class_id, slots.len() as u32));
    crate::object::shaped_symbols::define_internal_slots(&object, slots);
    let value = crate::value::js_nanbox_pointer(object.get_raw_mut_ptr::<ObjectHeader>() as i64);
    let prototype = intrinsic_default_prototype(owner.get_nanbox_f64(), family)
        .unwrap_or_else(|| type_error("Iterator helper lacks its realm prototype"));
    crate::object::prototype_chain::object_set_static_prototype(
        (value.to_bits() & POINTER_MASK) as usize,
        prototype.to_bits(),
    );
    crate::value::js_nanbox_pointer(object.get_raw_mut_ptr::<ObjectHeader>() as i64)
}

fn iter_result(value: f64, done: bool) -> f64 {
    unsafe { crate::iter_result::make_iter_result(JSValue::from_bits(value.to_bits()), done) }
}

/// IteratorStep: Call(next, iterator); the result must be an Object; `None`
/// when it is done, else the result object.
fn step(iterator: f64, next: f64) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let result = scope.root_nanbox_f64(call(next, iterator.get_nanbox_f64(), &[]));
    if !is_object(result.get_nanbox_f64()) {
        type_error(&format!(
            "Iterator result {} is not an object",
            to_string_safe(result.get_nanbox_f64())
        ));
    }
    let done = get_named(result.get_nanbox_f64(), "done");
    if crate::value::js_is_truthy(done) != 0 {
        None
    } else {
        Some(result.get_nanbox_f64())
    }
}
fn to_string_safe(value: f64) -> String {
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        "Symbol()".to_string()
    } else {
        to_string(value)
    }
}
/// IteratorStepValue.
fn step_value(iterator: f64, next: f64) -> Option<f64> {
    step(iterator, next).map(|result| get_named(result, "value"))
}

/// IteratorClose(iteratorRecord, completion). `thrown` is the abrupt
/// completion being propagated (Some) or a normal completion (None).
fn close(iterator: f64, thrown: Option<f64>) {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let thrown = thrown.map(|value| scope.root_nanbox_f64(value));
    // Ok(None): no `return` method, so the completion passes through unchanged.
    let mut present = false;
    let inner = catching(|| {
        let method = get_named(iterator.get_nanbox_f64(), "return");
        if is_nullish(method) {
            return undefined();
        }
        present = true;
        call(method, iterator.get_nanbox_f64(), &[])
    })
    .map(|result| present.then_some(result));
    if let Some(thrown) = thrown {
        crate::exception::throw_open(thrown.get_nanbox_f64());
    }
    match inner {
        Err(reason) => crate::exception::throw_open(reason),
        Ok(Some(result)) if !is_object(result) => type_error(&format!(
            "Iterator result {} is not an object",
            to_string_safe(result)
        )),
        Ok(_) => {}
    }
}

/// Run `body`; on an abrupt completion close `iterator` and rethrow
/// (IfAbruptCloseIterator).
fn or_close(iterator: f64, body: impl FnOnce() -> f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    match catching(body) {
        Ok(value) => value,
        Err(reason) => {
            close(iterator.get_nanbox_f64(), Some(reason));
            unreachable!()
        }
    }
}

/// GetIteratorDirect(obj).
fn direct_next(object: f64) -> f64 {
    get_named(object, "next")
}

/// GetIteratorFlattenable(obj, primitiveHandling) -> (iterator, next).
fn flattenable(value: f64, iterate_strings: bool, caller: &str) -> (f64, f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let is_string = JSValue::from_bits(value.get_nanbox_u64()).is_any_string();
    if !is_object(value.get_nanbox_f64()) && !(iterate_strings && is_string) {
        type_error(&format!("{caller} called on non-object"));
    }
    let method = scope.root_nanbox_f64(get(value.get_nanbox_f64(), symbol("iterator")));
    let iterator = if is_nullish(method.get_nanbox_f64()) {
        value.get_nanbox_f64()
    } else {
        call(method.get_nanbox_f64(), value.get_nanbox_f64(), &[])
    };
    let iterator = scope.root_nanbox_f64(iterator);
    if !is_object(iterator.get_nanbox_f64()) {
        type_error(&format!("{caller} called on non-object"));
    }
    let next = direct_next(iterator.get_nanbox_f64());
    (iterator.get_nanbox_f64(), next)
}

/// The `this` object check of every %Iterator.prototype% method.
fn this_object(this: f64, method: &str) -> f64 {
    if !is_object(this) {
        type_error(&format!("Iterator.prototype.{method} called on non-object"));
    }
    this
}

/// Argument `index` of a rest-argument array.
fn argument(arguments: f64, index: u32) -> f64 {
    let raw = (arguments.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader;
    if index >= crate::array::js_array_length(raw) {
        return undefined();
    }
    crate::array::js_array_get_f64(raw, index)
}
fn count(arguments: f64) -> u32 {
    crate::array::js_array_length(
        (arguments.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader,
    )
}

/// Create a helper over `iterator`/`next` for `op`.
fn helper(owner: f64, iterator: f64, next: f64, op: f64, arg: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let next = scope.root_nanbox_f64(next);
    let arg = scope.root_nanbox_f64(arg);
    let object = scope.root_nanbox_f64(alloc_internal(
        owner,
        HOST_ITERATOR_HELPER_CLASS_ID,
        &HELPER_SLOTS,
        FAMILY_HELPER_PROTOTYPE,
    ));
    let o = object.get_nanbox_f64();
    set_field(o, F_ITERATOR, iterator.get_nanbox_f64());
    set_field(o, F_NEXT, next.get_nanbox_f64());
    set_field(o, F_OP, op);
    set_field(o, F_ARG, arg.get_nanbox_f64());
    set_field(o, F_COUNTER, 0.0);
    set_field(o, F_STATE, STATE_START);
    set_field(o, F_INDEX, 0.0);
    object.get_nanbox_f64()
}

/// One step of a helper's closure; returns Some(value) to yield, None when the
/// helper completes normally.
fn helper_step(object: f64) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let o = || object.get_nanbox_f64();
    let iterator = scope.root_nanbox_f64(field(o(), F_ITERATOR));
    let next = scope.root_nanbox_f64(field(o(), F_NEXT));
    let arg = scope.root_nanbox_f64(field(o(), F_ARG));
    let op = field(o(), F_OP);
    let it = || iterator.get_nanbox_f64();
    if op == OP_CONCAT {
        loop {
            let inner = field(o(), F_INNER);
            if !is_undefined(inner) {
                let inner = scope.root_nanbox_f64(inner);
                let inner_next = field(o(), F_INNER_NEXT);
                match step_value(inner.get_nanbox_f64(), inner_next) {
                    Some(value) => return Some(value),
                    None => {
                        set_field(o(), F_INNER, undefined());
                        set_field(o(), F_INNER_NEXT, undefined());
                        continue;
                    }
                }
            }
            let index = field(o(), F_INDEX);
            let items = it();
            let raw = (items.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader;
            if index as u32 >= crate::array::js_array_length(raw) {
                return None;
            }
            set_field(o(), F_INDEX, index + 2.0);
            let item = scope.root_nanbox_f64(crate::array::js_array_get_f64(raw, index as u32));
            let method = crate::array::js_array_get_f64(raw, index as u32 + 1);
            let iter = scope.root_nanbox_f64(call(method, item.get_nanbox_f64(), &[]));
            if !is_object(iter.get_nanbox_f64()) {
                type_error("Iterator.concat iterator result is not an object");
            }
            let inner_next = direct_next(iter.get_nanbox_f64());
            set_field(o(), F_INNER, iter.get_nanbox_f64());
            set_field(o(), F_INNER_NEXT, inner_next);
        }
    }
    if op == OP_MAP {
        let value = scope.root_nanbox_f64(step_value(it(), next.get_nanbox_f64())?);
        let counter = field(o(), F_COUNTER);
        let mapped = or_close(it(), || {
            call(
                arg.get_nanbox_f64(),
                undefined(),
                &[value.get_nanbox_f64(), counter],
            )
        });
        set_field(o(), F_COUNTER, counter + 1.0);
        return Some(mapped);
    }
    if op == OP_FILTER {
        loop {
            let value = scope.root_nanbox_f64(step_value(it(), next.get_nanbox_f64())?);
            let counter = field(o(), F_COUNTER);
            let keep = or_close(it(), || {
                call(
                    arg.get_nanbox_f64(),
                    undefined(),
                    &[value.get_nanbox_f64(), counter],
                )
            });
            set_field(o(), F_COUNTER, counter + 1.0);
            if crate::value::js_is_truthy(keep) != 0 {
                return Some(value.get_nanbox_f64());
            }
        }
    }
    if op == OP_TAKE {
        let remaining = field(o(), F_ARG);
        if remaining == 0.0 {
            close(it(), None);
            return None;
        }
        if remaining != f64::INFINITY {
            set_field(o(), F_ARG, remaining - 1.0);
        }
        return step_value(it(), next.get_nanbox_f64());
    }
    if op == OP_DROP {
        loop {
            let remaining = field(o(), F_ARG);
            if remaining <= 0.0 {
                break;
            }
            if remaining != f64::INFINITY {
                set_field(o(), F_ARG, remaining - 1.0);
            }
            step(it(), next.get_nanbox_f64())?;
        }
        return step_value(it(), next.get_nanbox_f64());
    }
    debug_assert_eq!(op, OP_FLAT_MAP);
    loop {
        let inner = field(o(), F_INNER);
        if !is_undefined(inner) {
            let inner = scope.root_nanbox_f64(inner);
            let inner_next = field(o(), F_INNER_NEXT);
            let stepped = or_close(it(), || {
                match step_value(inner.get_nanbox_f64(), inner_next) {
                    Some(value) => value,
                    None => f64::from_bits(INNER_DONE),
                }
            });
            if stepped.to_bits() != INNER_DONE {
                return Some(stepped);
            }
            set_field(o(), F_INNER, undefined());
            set_field(o(), F_INNER_NEXT, undefined());
        }
        let value = scope.root_nanbox_f64(step_value(it(), next.get_nanbox_f64())?);
        let counter = field(o(), F_COUNTER);
        let mapped = scope.root_nanbox_f64(or_close(it(), || {
            call(
                arg.get_nanbox_f64(),
                undefined(),
                &[value.get_nanbox_f64(), counter],
            )
        }));
        set_field(o(), F_COUNTER, counter + 1.0);
        let pair = or_close(it(), || {
            let (iter, inner_next) =
                flattenable(mapped.get_nanbox_f64(), false, "Iterator.prototype.flatMap");
            set_field(o(), F_INNER_NEXT, inner_next);
            iter
        });
        set_field(o(), F_INNER, pair);
    }
}
/// Private sentinel for "inner iterator done" (a NaN payload no value has).
const INNER_DONE: u64 = 0x7FF8_DEAD_0000_0001;

/// %IteratorHelperPrototype%.next (GeneratorResume over the helper closure).
fn helper_next(this: f64) -> f64 {
    if !has_class(this, HOST_ITERATOR_HELPER_CLASS_ID) {
        type_error(&format!(
            "Method Iterator Helper.prototype.next called on incompatible receiver {}",
            to_string_safe(this)
        ));
    }
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let state = field(this.get_nanbox_f64(), F_STATE);
    if state == STATE_RUNNING {
        type_error("Generator is already running");
    }
    if state == STATE_DONE {
        return iter_result(undefined(), true);
    }
    set_field(this.get_nanbox_f64(), F_STATE, STATE_RUNNING);
    match catching(|| match helper_step(this.get_nanbox_f64()) {
        Some(value) => value,
        None => f64::from_bits(INNER_DONE),
    }) {
        Ok(value) if value.to_bits() == INNER_DONE => {
            set_field(this.get_nanbox_f64(), F_STATE, STATE_DONE);
            iter_result(undefined(), true)
        }
        Ok(value) => {
            let value = scope.root_nanbox_f64(value);
            set_field(this.get_nanbox_f64(), F_STATE, STATE_YIELD);
            iter_result(value.get_nanbox_f64(), false)
        }
        Err(reason) => {
            set_field(this.get_nanbox_f64(), F_STATE, STATE_DONE);
            crate::exception::throw_open(reason)
        }
    }
}

/// %IteratorHelperPrototype%.return.
fn helper_return(this: f64) -> f64 {
    if !has_class(this, HOST_ITERATOR_HELPER_CLASS_ID) {
        type_error(&format!(
            "Method Iterator Helper.prototype.return called on incompatible receiver {}",
            to_string_safe(this)
        ));
    }
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let t = || this.get_nanbox_f64();
    let state = field(t(), F_STATE);
    if state == STATE_RUNNING {
        type_error("Generator is already running");
    }
    if state == STATE_DONE {
        return iter_result(undefined(), true);
    }
    set_field(t(), F_STATE, STATE_DONE);
    if field(t(), F_OP) == OP_CONCAT {
        // Only a started inner iterator is open; the item list is not.
        let inner = field(t(), F_INNER);
        if !is_undefined(inner) {
            close(inner, None);
        }
        return iter_result(undefined(), true);
    }
    // A suspended flatMap closes its inner iterator first, then the outer.
    let inner = scope.root_nanbox_f64(field(t(), F_INNER));
    if !is_undefined(inner.get_nanbox_f64()) {
        let outer = scope.root_nanbox_f64(field(t(), F_ITERATOR));
        match catching(|| {
            close(inner.get_nanbox_f64(), None);
            undefined()
        }) {
            Ok(_) => {}
            Err(reason) => {
                close(outer.get_nanbox_f64(), Some(reason));
            }
        }
    }
    close(field(t(), F_ITERATOR), None);
    iter_result(undefined(), true)
}

/// ToIntegerOrInfinity(ToNumber(limit)) with the take/drop RangeError; closes
/// the receiver on any abrupt completion.
fn limit_argument(this: f64, limit: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let number = or_close(this.get_nanbox_f64(), || to_number(limit));
    if number.is_nan() {
        close(
            this.get_nanbox_f64(),
            Some(range_error_value(&format!(
                "{} must be positive",
                to_string(number)
            ))),
        );
    }
    let integer = if number.is_infinite() {
        number
    } else {
        number.trunc() + 0.0
    };
    if integer < 0.0 {
        close(
            this.get_nanbox_f64(),
            Some(range_error_value(&format!(
                "{} must be positive",
                to_string(number)
            ))),
        );
    }
    integer
}
fn range_error_value(message: &str) -> f64 {
    match catching(|| range_error(message)) {
        Err(error) => error,
        Ok(_) => unreachable!(),
    }
}
fn type_error_value(message: &str) -> f64 {
    match catching(|| type_error(message)) {
        Err(error) => error,
        Ok(_) => unreachable!(),
    }
}

/// The callable check of the callback-taking methods (closes the receiver).
fn require_callable(this: f64, function: f64) {
    if !crate::object::value_is_callable(function) {
        close(
            this,
            Some(type_error_value(&format!(
                "{} is not a function",
                describe(function)
            ))),
        );
    }
}

fn prototype_method(kind: u32, this: f64, arguments: f64, owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arguments = scope.root_nanbox_f64(arguments);
    let arg = |i| argument(arguments.get_nanbox_f64(), i);
    let name = [
        "map", "filter", "take", "drop", "flatMap", "reduce", "toArray", "forEach", "some",
        "every", "find",
    ][kind as usize];
    let this = scope.root_nanbox_f64(this_object(this, name));
    let o = || this.get_nanbox_f64();
    match kind {
        0 | 1 | 4 => {
            let function = scope.root_nanbox_f64(arg(0));
            require_callable(o(), function.get_nanbox_f64());
            let next = direct_next(o());
            let op = [OP_MAP, OP_FILTER, 0.0, 0.0, OP_FLAT_MAP][kind as usize];
            helper(owner, o(), next, op, function.get_nanbox_f64())
        }
        2 | 3 => {
            let limit = limit_argument(o(), arg(0));
            let next = direct_next(o());
            helper(
                owner,
                o(),
                next,
                if kind == 2 { OP_TAKE } else { OP_DROP },
                limit,
            )
        }
        5 => {
            let reducer = scope.root_nanbox_f64(arg(0));
            require_callable(o(), reducer.get_nanbox_f64());
            let next = scope.root_nanbox_f64(direct_next(o()));
            let (accumulator, mut counter) = if count(arguments.get_nanbox_f64()) < 2 {
                match step_value(o(), next.get_nanbox_f64()) {
                    None => type_error("Reduce of a done iterator with no initial value"),
                    Some(first) => (scope.root_nanbox_f64(first), 1.0),
                }
            } else {
                (scope.root_nanbox_f64(arg(1)), 0.0)
            };
            while let Some(value) = step_value(o(), next.get_nanbox_f64()) {
                let value = scope.root_nanbox_f64(value);
                let result = or_close(o(), || {
                    call(
                        reducer.get_nanbox_f64(),
                        undefined(),
                        &[
                            accumulator.get_nanbox_f64(),
                            value.get_nanbox_f64(),
                            counter,
                        ],
                    )
                });
                accumulator.set_nanbox_f64(result);
                counter += 1.0;
            }
            accumulator.get_nanbox_f64()
        }
        6 => {
            let next = scope.root_nanbox_f64(direct_next(o()));
            let items = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
            while let Some(value) = step_value(o(), next.get_nanbox_f64()) {
                items.set_raw_mut_ptr(crate::array::js_array_push_f64(
                    items.get_raw_mut_ptr(),
                    value,
                ));
            }
            f64::from_bits(JSValue::array_ptr(items.get_raw_mut_ptr()).bits())
        }
        _ => {
            // forEach / some / every / find
            let function = scope.root_nanbox_f64(arg(0));
            require_callable(o(), function.get_nanbox_f64());
            let next = scope.root_nanbox_f64(direct_next(o()));
            let mut counter = 0.0;
            while let Some(value) = step_value(o(), next.get_nanbox_f64()) {
                let value = scope.root_nanbox_f64(value);
                let result = or_close(o(), || {
                    call(
                        function.get_nanbox_f64(),
                        undefined(),
                        &[value.get_nanbox_f64(), counter],
                    )
                });
                counter += 1.0;
                let truthy = crate::value::js_is_truthy(result) != 0;
                match kind {
                    8 if truthy => {
                        close(o(), None);
                        return boolean(true);
                    }
                    9 if !truthy => {
                        close(o(), None);
                        return boolean(false);
                    }
                    10 if truthy => {
                        close(o(), None);
                        return value.get_nanbox_f64();
                    }
                    _ => {}
                }
            }
            match kind {
                8 => boolean(false),
                9 => boolean(true),
                _ => undefined(),
            }
        }
    }
}

/// `Iterator.from(O)`.
fn iterator_from(value: f64, owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let (iterator, next) = flattenable(value, true, "Iterator.from");
    let iterator = scope.root_nanbox_f64(iterator);
    let next = scope.root_nanbox_f64(next);
    // OrdinaryHasInstance(%Iterator%, iterator): %Iterator.prototype% on the chain.
    let prototype = intrinsic_default_prototype(owner, FAMILY_ITERATOR_PROTOTYPE)
        .unwrap_or_else(|| type_error("Iterator.from lacks its realm prototype"));
    let prototype = scope.root_nanbox_f64(prototype);
    let mut cursor = crate::proxy::js_reflect_get_prototype_of(iterator.get_nanbox_f64());
    while is_object(cursor) {
        if cursor.to_bits() == prototype.get_nanbox_u64() {
            return iterator.get_nanbox_f64();
        }
        cursor = crate::proxy::js_reflect_get_prototype_of(cursor);
    }
    let wrapper = alloc_internal(
        owner,
        HOST_WRAP_FOR_VALID_ITERATOR_CLASS_ID,
        &WRAP_SLOTS,
        FAMILY_WRAP_PROTOTYPE,
    );
    set_field(wrapper, F_ITERATOR, iterator.get_nanbox_f64());
    set_field(wrapper, F_NEXT, next.get_nanbox_f64());
    wrapper
}

/// `Iterator.concat(...items)`.
fn iterator_concat(arguments: f64, owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arguments = scope.root_nanbox_f64(arguments);
    let list = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    for index in 0..count(arguments.get_nanbox_f64()) {
        let item = scope.root_nanbox_f64(argument(arguments.get_nanbox_f64(), index));
        if !is_object(item.get_nanbox_f64()) {
            type_error(&format!(
                "{} is not an object",
                describe(item.get_nanbox_f64())
            ));
        }
        let method = scope.root_nanbox_f64(get(item.get_nanbox_f64(), symbol("iterator")));
        if !crate::object::value_is_callable(method.get_nanbox_f64()) {
            type_error(&format!(
                "{} is not iterable",
                describe(item.get_nanbox_f64())
            ));
        }
        list.set_raw_mut_ptr(crate::array::js_array_push_f64(
            list.get_raw_mut_ptr(),
            item.get_nanbox_f64(),
        ));
        list.set_raw_mut_ptr(crate::array::js_array_push_f64(
            list.get_raw_mut_ptr(),
            method.get_nanbox_f64(),
        ));
    }
    let items = f64::from_bits(JSValue::array_ptr(list.get_raw_mut_ptr()).bits());
    helper(owner, items, undefined(), OP_CONCAT, undefined())
}

/// %WrapForValidIteratorPrototype%.next / .return.
fn wrap_method(this: f64, is_return: bool) -> f64 {
    if !has_class(this, HOST_WRAP_FOR_VALID_ITERATOR_CLASS_ID) {
        type_error("Method called on incompatible receiver");
    }
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(field(this, F_ITERATOR));
    if !is_return {
        let next = field(this, F_NEXT);
        return call(next, iterator.get_nanbox_f64(), &[]);
    }
    let method = scope.root_nanbox_f64(get_named(iterator.get_nanbox_f64(), "return"));
    if is_nullish(method.get_nanbox_f64()) {
        return iter_result(undefined(), true);
    }
    call(method.get_nanbox_f64(), iterator.get_nanbox_f64(), &[])
}

/// SetterThatIgnoresPrototypeProperties(this, home, p, v).
fn ignoring_setter(this: f64, home_family: u32, owner: f64, key: f64, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    if !is_object(this.get_nanbox_f64()) {
        type_error("Iterator setter called on non-object");
    }
    let home = intrinsic_default_prototype(owner, home_family)
        .unwrap_or_else(|| type_error("Iterator setter lacks its realm prototype"));
    if home.to_bits() == this.get_nanbox_u64() {
        type_error("Cannot assign to read only property of Iterator.prototype");
    }
    let own = crate::proxy::js_reflect_get_own_property_descriptor(
        this.get_nanbox_f64(),
        key.get_nanbox_f64(),
    );
    if is_undefined(own) {
        let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let bits =
            crate::value::js_nanbox_pointer(descriptor.get_raw_mut_ptr::<ObjectHeader>() as i64)
                .to_bits();
        for (name, field) in [
            ("value", value.get_nanbox_u64()),
            ("writable", TAG_TRUE),
            ("enumerable", TAG_TRUE),
            ("configurable", TAG_TRUE),
        ] {
            define_data(bits, name, field, true, true, true);
        }
        if crate::proxy::js_reflect_define_property(
            this.get_nanbox_f64(),
            key.get_nanbox_f64(),
            f64::from_bits(bits),
        )
        .to_bits()
            != TAG_TRUE
        {
            type_error("Cannot define property on a non-extensible object");
        }
    } else if crate::proxy::js_reflect_set_with_explicit_receiver(
        this.get_nanbox_f64(),
        key.get_nanbox_f64(),
        value.get_nanbox_f64(),
        this.get_nanbox_f64(),
    )
    .to_bits()
        != TAG_TRUE
    {
        type_error("Cannot assign to read only property");
    }
    undefined()
}

fn owner_of(closure: *const ClosureHeader) -> f64 {
    crate::value::js_nanbox_pointer(closure as i64)
}

macro_rules! rest_methods {
    ($($entry:ident,$kind:literal;)*) => {
        $(extern "C" fn $entry(closure: *const ClosureHeader, this: JsThis, args: f64) -> f64 {
            prototype_method($kind, this.as_f64(), args, owner_of(closure))
        })*
    };
}
rest_methods! {
    proto_map,0; proto_filter,1; proto_take,2; proto_drop,3; proto_flat_map,4; proto_reduce,5;
    proto_to_array,6; proto_for_each,7; proto_some,8; proto_every,9; proto_find,10;
}
extern "C" fn helper_next_thunk(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    helper_next(this.as_f64())
}
extern "C" fn helper_return_thunk(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    helper_return(this.as_f64())
}
extern "C" fn wrap_next_thunk(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    wrap_method(this.as_f64(), false)
}
extern "C" fn wrap_return_thunk(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    wrap_method(this.as_f64(), true)
}
extern "C" fn from_thunk(closure: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    iterator_from(value, owner_of(closure))
}
extern "C" fn concat_thunk(closure: *const ClosureHeader, _this: JsThis, args: f64) -> f64 {
    iterator_concat(args, owner_of(closure))
}
extern "C" fn get_constructor_thunk(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    intrinsic_default_prototype(owner_of(closure), FAMILY_ITERATOR_CONSTRUCTOR)
        .unwrap_or_else(undefined)
}
extern "C" fn set_constructor_thunk(
    closure: *const ClosureHeader,
    this: JsThis,
    value: f64,
) -> f64 {
    ignoring_setter(
        this.as_f64(),
        FAMILY_ITERATOR_PROTOTYPE,
        owner_of(closure),
        text("constructor"),
        value,
    )
}
extern "C" fn get_tag_thunk(_closure: *const ClosureHeader, _this: JsThis) -> f64 {
    text("Iterator")
}
extern "C" fn set_tag_thunk(closure: *const ClosureHeader, this: JsThis, value: f64) -> f64 {
    ignoring_setter(
        this.as_f64(),
        FAMILY_ITERATOR_PROTOTYPE,
        owner_of(closure),
        symbol("toStringTag"),
        value,
    )
}

type Method = (&'static str, &'static JsFunctionInfo, u32);
fn prototype_methods() -> [Method; 11] {
    unsafe {
        [
            ("map", &*crate::fn_info!(proto_map, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("filter", &*crate::fn_info!(proto_filter, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("take", &*crate::fn_info!(proto_take, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("drop", &*crate::fn_info!(proto_drop, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("flatMap", &*crate::fn_info!(proto_flat_map, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("reduce", &*crate::fn_info!(proto_reduce, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("toArray", &*crate::fn_info!(proto_to_array, 1; with_rest(0), with_length(0), with_declared(0), with_flags(FLAGS)), 0),
            ("forEach", &*crate::fn_info!(proto_for_each, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("some", &*crate::fn_info!(proto_some, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("every", &*crate::fn_info!(proto_every, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
            ("find", &*crate::fn_info!(proto_find, 1; with_rest(0), with_length(1), with_declared(1), with_flags(FLAGS)), 1),
        ]
    }
}
fn other_infos() -> [&'static JsFunctionInfo; 10] {
    unsafe {
        [
            &*crate::fn_info!(helper_next_thunk, 0; with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(helper_return_thunk, 0; with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(wrap_next_thunk, 0; with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(wrap_return_thunk, 0; with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(from_thunk, 1; with_declared(1), with_flags(FLAGS)),
            &*crate::fn_info!(concat_thunk, 1; with_rest(0), with_length(0), with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(get_constructor_thunk, 0; with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(set_constructor_thunk, 1; with_declared(1), with_flags(FLAGS)),
            &*crate::fn_info!(get_tag_thunk, 0; with_declared(0), with_flags(FLAGS)),
            &*crate::fn_info!(set_tag_thunk, 1; with_declared(1), with_flags(FLAGS)),
        ]
    }
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    prototype_methods()
        .iter()
        .any(|entry| std::ptr::eq(entry.1, info))
        || other_infos().iter().any(|entry| std::ptr::eq(*entry, info))
}

fn define_accessor(target: f64, key: f64, getter: f64, setter: f64) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let getter = scope.root_nanbox_f64(getter);
    let setter = scope.root_nanbox_f64(setter);
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    let bits = crate::value::js_nanbox_pointer(descriptor.get_raw_mut_ptr::<ObjectHeader>() as i64)
        .to_bits();
    for (name, value) in [
        ("get", getter.get_nanbox_u64()),
        ("set", setter.get_nanbox_u64()),
        ("enumerable", TAG_FALSE),
        ("configurable", TAG_TRUE),
    ] {
        define_data(bits, name, value, true, true, true);
    }
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        f64::from_bits(bits),
    );
}

fn define_tag(target: u64, tag: &str) {
    let scope = RuntimeHandleScope::new();
    let tag = scope.root_nanbox_f64(text(tag));
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    let bits = crate::value::js_nanbox_pointer(descriptor.get_raw_mut_ptr::<ObjectHeader>() as i64)
        .to_bits();
    for (name, value) in [
        ("value", tag.get_nanbox_u64()),
        ("writable", TAG_FALSE),
        ("enumerable", TAG_FALSE),
        ("configurable", TAG_TRUE),
    ] {
        define_data(bits, name, value, true, true, true);
    }
    crate::object::js_object_define_property(
        f64::from_bits(target),
        symbol("toStringTag"),
        f64::from_bits(bits),
    );
}

/// Populate a realm's iterator intrinsics: %Iterator.prototype%'s helper
/// methods and accessors, %IteratorHelperPrototype%,
/// %WrapForValidIteratorPrototype% and the statics of %Iterator%
/// (`constructor`, a native binding constructor created by the host).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_iterator_intrinsics_install_v1(
    iterator_proto: u64,
    helper_proto: u64,
    wrap_proto: u64,
    constructor: u64,
    function_proto: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let iterator_proto = scope.root_nanbox_u64(iterator_proto);
    let helper_proto = scope.root_nanbox_u64(helper_proto);
    let wrap_proto = scope.root_nanbox_u64(wrap_proto);
    let constructor = scope.root_nanbox_u64(constructor);
    let function = scope.root_nanbox_u64(function_proto);
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let make = |name: &str, info: &'static JsFunctionInfo, length: u32| {
            factory_function(name, info, length, false, function.get_nanbox_u64())
        };
        for proto in [helper_proto.get_nanbox_f64(), wrap_proto.get_nanbox_f64()] {
            crate::object::js_object_set_prototype_of(proto, iterator_proto.get_nanbox_f64());
        }
        for (name, info, length) in prototype_methods() {
            let method = scope.root_nanbox_f64(make(name, info, length));
            define_data(
                iterator_proto.get_nanbox_u64(),
                name,
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        let infos = other_infos();
        let get_ctor = scope.root_nanbox_f64(make("get constructor", infos[6], 0));
        let set_ctor = scope.root_nanbox_f64(make("set constructor", infos[7], 1));
        define_accessor(
            iterator_proto.get_nanbox_f64(),
            text("constructor"),
            get_ctor.get_nanbox_f64(),
            set_ctor.get_nanbox_f64(),
        );
        let get_tag = scope.root_nanbox_f64(make("get [Symbol.toStringTag]", infos[8], 0));
        let set_tag = scope.root_nanbox_f64(make("set [Symbol.toStringTag]", infos[9], 1));
        define_accessor(
            iterator_proto.get_nanbox_f64(),
            symbol("toStringTag"),
            get_tag.get_nanbox_f64(),
            set_tag.get_nanbox_f64(),
        );
        for (target, name, index) in [
            (helper_proto.get_nanbox_u64(), "next", 0usize),
            (helper_proto.get_nanbox_u64(), "return", 1),
            (wrap_proto.get_nanbox_u64(), "next", 2),
            (wrap_proto.get_nanbox_u64(), "return", 3),
        ] {
            let method = scope.root_nanbox_f64(make(name, infos[index], 0));
            define_data(target, name, method.get_nanbox_u64(), true, false, true);
        }
        define_tag(helper_proto.get_nanbox_u64(), "Iterator Helper");
        let from = scope.root_nanbox_f64(make("from", infos[4], 1));
        define_data(
            constructor.get_nanbox_u64(),
            "from",
            from.get_nanbox_u64(),
            true,
            false,
            true,
        );
        let concat = scope.root_nanbox_f64(make("concat", infos[5], 0));
        define_data(
            constructor.get_nanbox_u64(),
            "concat",
            concat.get_nanbox_u64(),
            true,
            false,
            true,
        );
        undefined()
    }))
}

/// `Iterator.from` for code the compiler lowered to a direct runtime call:
/// the realm's own %Iterator%.from of the current global.
pub(crate) fn host_iterator_from(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let global = crate::object::host_global::current()
        .unwrap_or_else(|| type_error("Iterator.from requires an entered realm"));
    let constructor = scope.root_nanbox_f64(get_named(global, "Iterator"));
    let from = get_named(constructor.get_nanbox_f64(), "from");
    call(
        from,
        constructor.get_nanbox_f64(),
        &[value.get_nanbox_f64()],
    )
}

#[cfg(test)]
#[path = "host_iterator_close_tests.rs"]
mod close_tests;
