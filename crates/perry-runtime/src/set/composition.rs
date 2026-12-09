//! ECMA-262 Set composition and predicate methods (§24.2.4).
use super::*;
use crate::collection_iter::throw_type_error;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

struct SetRecord<'a> {
    object: RuntimeHandle<'a>,
    has: RuntimeHandle<'a>,
    keys: RuntimeHandle<'a>,
    size: f64,
}

fn get(object: &RuntimeHandle<'_>, name: &'static [u8]) -> f64 {
    let key = crate::value::js_nanbox_string(crate::string::intern_ascii_literal(name) as i64);
    let obj = object.get_nanbox_f64();
    crate::object::property_ops::reflect::canonical_get(obj, key, obj)
}

fn call(method: &RuntimeHandle<'_>, object: &RuntimeHandle<'_>, args: &[f64]) -> f64 {
    unsafe {
        crate::object::native_call_method::call_function_with_explicit_this(
            method.get_nanbox_f64(),
            object.get_nanbox_f64(),
            args,
        )
    }
}

impl<'a> SetRecord<'a> {
    fn read(scope: &'a RuntimeHandleScope, other: f64) -> Self {
        if !crate::builtins::arithmetic::js_value_is_object(other) {
            throw_type_error("Set-like argument must be an object");
        }
        let object = scope.root_nanbox_f64(other);
        let size = crate::builtins::js_number_coerce(get(&object, b"size")).trunc();
        if size.is_nan() {
            throw_type_error("Set-like size is NaN");
        }
        if size < 0.0 {
            let msg = crate::string::intern_ascii_literal(b"Set-like size is negative");
            crate::exception::throw_core(crate::error::CoreError::range_error(msg.cast_mut()));
        }
        let method = |name| {
            let value = get(&object, name);
            if !crate::proxy::is_callable_function(value) {
                crate::closure::throw_not_callable();
            }
            scope.root_nanbox_f64(value)
        };
        let has = method(b"has");
        let keys = method(b"keys");
        Self {
            object,
            has,
            keys,
            size,
        }
    }

    fn has(&self, value: f64) -> bool {
        crate::value::js_is_truthy(call(&self.has, &self.object, &[value])) != 0
    }

    fn keys(&self, scope: &'a RuntimeHandleScope) -> Keys<'a> {
        let iter = call(&self.keys, &self.object, &[]);
        if !crate::builtins::arithmetic::js_value_is_object(iter) {
            throw_type_error("Set-like keys() must return an object");
        }
        let iter = scope.root_nanbox_f64(iter);
        let next = scope.root_nanbox_f64(get(&iter, b"next"));
        Keys { iter, next }
    }
}

struct Keys<'a> {
    iter: RuntimeHandle<'a>,
    next: RuntimeHandle<'a>,
}

impl Keys<'_> {
    fn next(&self) -> Option<f64> {
        let scope = RuntimeHandleScope::new();
        if !crate::proxy::is_callable_function(self.next.get_nanbox_f64()) {
            crate::closure::throw_not_callable();
        }
        let step = scope.root_nanbox_f64(crate::symbol::js_iterator_result_validate(call(
            &self.next,
            &self.iter,
            &[],
        )));
        (crate::value::js_is_truthy(get(&step, b"done")) == 0).then(|| get(&step, b"value"))
    }

    fn close(&self) {
        let scope = RuntimeHandleScope::new();
        let method = scope.root_nanbox_f64(get(&self.iter, b"return"));
        if crate::collection_iter::is_null_or_undefined(method.get_nanbox_f64()) {
            return;
        }
        if !crate::proxy::is_callable_function(method.get_nanbox_f64()) {
            crate::closure::throw_not_callable();
        }
        crate::symbol::js_iterator_result_validate(call(&method, &self.iter, &[]));
    }
}

#[derive(Default)]
struct Cursor {
    index: u32,
    epoch: u32,
}

impl Cursor {
    fn next(&mut self, root: &RuntimeHandle<'_>) -> Option<f64> {
        let set = root.get_raw_const_ptr::<SetHeader>();
        let index = unsafe { set_cursor_next_raw(set, self.index, self.epoch)? };
        self.index = index + 1;
        self.epoch = set_compaction_epoch(set);
        Some(js_set_value_raw_at(set, index))
    }
}

fn copy_set<'a>(scope: &'a RuntimeHandleScope, set: &RuntimeHandle<'_>) -> RuntimeHandle<'a> {
    let result = scope.root_raw_mut_ptr(js_set_alloc(js_set_size(set.get_raw_const_ptr())));
    let mut cursor = Cursor::default();
    while let Some(v) = cursor.next(set) {
        js_set_add(result.get_raw_mut_ptr(), v);
    }
    result
}

fn backing<'a>(scope: &'a RuntimeHandleScope, set: *const SetHeader) -> RuntimeHandle<'a> {
    let set = clean_set_ptr(set);
    if set.is_null() {
        throw_type_error("Set method called on incompatible receiver");
    }
    scope.root_raw_const_ptr(set)
}

/// Union in insertion order, including new keys from the other iterator.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_union(set: *const SetHeader, other: f64) -> *mut SetHeader {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    let keys = other.keys(&scope);
    let result = copy_set(&scope, &set);
    while let Some(value) = keys.next() {
        js_set_add(result.get_raw_mut_ptr(), value);
    }
    result.get_raw_mut_ptr()
}

/// Intersection in the iteration order of the smaller set-like operand.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_intersection(set: *const SetHeader, other: f64) -> *mut SetHeader {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    let result = scope.root_raw_mut_ptr(js_set_alloc(0));
    if f64::from(js_set_size(set.get_raw_const_ptr())) <= other.size {
        let mut cursor = Cursor::default();
        let entry = scope.root_nanbox_f64(0.0);
        while let Some(value) = cursor.next(&set) {
            entry.set_nanbox_f64(value);
            if other.has(value) {
                js_set_add(result.get_raw_mut_ptr(), entry.get_nanbox_f64());
            }
        }
    } else {
        let keys = other.keys(&scope);
        while let Some(value) = keys.next() {
            if js_set_has(set.get_raw_const_ptr(), value) != 0 {
                js_set_add(result.get_raw_mut_ptr(), value);
            }
        }
    }
    result.get_raw_mut_ptr()
}

/// Difference from a snapshot of the receiver taken after GetSetRecord.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_difference(set: *const SetHeader, other: f64) -> *mut SetHeader {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    let result = copy_set(&scope, &set);
    if f64::from(js_set_size(set.get_raw_const_ptr())) <= other.size {
        let mut cursor = Cursor::default();
        let entry = scope.root_nanbox_f64(0.0);
        while let Some(value) = cursor.next(&result) {
            entry.set_nanbox_f64(value);
            if other.has(value) {
                js_set_delete(result.get_raw_mut_ptr(), entry.get_nanbox_f64());
            }
        }
    } else {
        let keys = other.keys(&scope);
        while let Some(value) = keys.next() {
            js_set_delete(result.get_raw_mut_ptr(), value);
        }
    }
    result.get_raw_mut_ptr()
}

/// Symmetric difference, comparing each yielded key with the live receiver.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_symmetric_difference(
    set: *const SetHeader,
    other: f64,
) -> *mut SetHeader {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    let keys = other.keys(&scope);
    let result = copy_set(&scope, &set);
    while let Some(value) = keys.next() {
        if js_set_has(set.get_raw_const_ptr(), value) != 0 {
            js_set_delete(result.get_raw_mut_ptr(), value);
        } else {
            js_set_add(result.get_raw_mut_ptr(), value);
        }
    }
    result.get_raw_mut_ptr()
}

/// Whether the other set-like object contains each entry of the receiver.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_is_subset_of(set: *const SetHeader, other: f64) -> i32 {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    if f64::from(js_set_size(set.get_raw_const_ptr())) > other.size {
        return 0;
    }
    let mut cursor = Cursor::default();
    while let Some(value) = cursor.next(&set) {
        if !other.has(value) {
            return 0;
        }
    }
    1
}

/// Whether every key from the other set-like object belongs to the receiver.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_is_superset_of(set: *const SetHeader, other: f64) -> i32 {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    if f64::from(js_set_size(set.get_raw_const_ptr())) < other.size {
        return 0;
    }
    let keys = other.keys(&scope);
    while let Some(value) = keys.next() {
        if js_set_has(set.get_raw_const_ptr(), value) == 0 {
            keys.close();
            return 0;
        }
    }
    1
}

/// Whether the two operands have no common entry.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_set_is_disjoint_from(set: *const SetHeader, other: f64) -> i32 {
    let scope = RuntimeHandleScope::new();
    let set = backing(&scope, set);
    let other = SetRecord::read(&scope, other);
    if f64::from(js_set_size(set.get_raw_const_ptr())) <= other.size {
        let mut cursor = Cursor::default();
        while let Some(value) = cursor.next(&set) {
            if other.has(value) {
                return 0;
            }
        }
    } else {
        let keys = other.keys(&scope);
        while let Some(value) = keys.next() {
            if js_set_has(set.get_raw_const_ptr(), value) != 0 {
                keys.close();
                return 0;
            }
        }
    }
    1
}
