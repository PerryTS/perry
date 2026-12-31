//! `WebAssembly.Table` support: the JS table object, its `get`/`set`/`grow`
//! methods, and funcref-entry wrapping. Split out of `webassembly.rs` to keep it
//! under the 2,000-line cap (#10750).
//!
//! Wasm code can replace every entry too, so each one is read from the host.

use super::*;

/// The length V8 lets a table grow to.
const MAX_TABLE_LEN: usize = 10_000_000;

/// Whether the table holds `externref`s.
fn holds_externrefs(external: *mut c_void) -> bool {
    unsafe { perry_wasm_host_table_is_externref(external) != 0 }
}

/// The host table `this` wraps; throws when `this` is no table wrapper this
/// runtime produced (its record holds no table handle).
fn table_external(this: f64, api: &str) -> *mut c_void {
    let receiver = JSValue::from_bits(this.to_bits());
    receiver
        .is_pointer()
        .then(|| {
            crate::object::registered_extern_handle(
                receiver.as_pointer::<crate::object::ObjectHeader>() as usize,
                b"table",
            )
        })
        .flatten()
        .unwrap_or_else(|| throw_type_error(api, "Receiver is not a WebAssembly.Table"))
        as *mut c_void
}

fn throw_type_error(api: &str, problem: &str) -> ! {
    crate::exception::throw_core(wasm_type_error(&format!(
        "WebAssembly.Table.{api}(): {problem}"
    )))
}

/// Argument 0 as WebIDL's `[EnforceRange] unsigned long`.
fn unsigned_long(value: f64, api: &str) -> usize {
    let number = crate::builtins::js_number_coerce(value);
    let number = JSValue::from_bits(number.to_bits()).to_number();
    let problem = if !number.is_finite() {
        "convertible to a valid number"
    } else if number < 0.0 {
        "non-negative"
    } else if number > u32::MAX as f64 {
        "in the unsigned long range"
    } else {
        return number as usize;
    };
    throw_type_error(api, &format!("Argument 0 must be {problem}"))
}

/// Throws when the table has no entry `index`.
fn check_address(external: *mut c_void, index: usize, api: &str) {
    let len = unsafe { perry_wasm_host_table_len(external) };
    if index >= len {
        let kind = if holds_externrefs(external) {
            "externref"
        } else {
            "funcref"
        };
        crate::iterator_helpers::range_error(&format!(
            "WebAssembly.Table.{api}(): invalid address {index} in {kind} table of size {len}"
        ));
    }
}

/// `value` as the payload, null flag and function the host stores in the
/// table; an absent one is the default of the element type.
fn table_element(
    external: *mut c_void,
    value: Option<f64>,
    api: &str,
    invalid: &str,
) -> (u64, i32, *mut c_void) {
    if holds_externrefs(external) {
        let payload = stored_externref(value.unwrap_or_else(nanbox_undefined));
        let is_null = (payload == crate::value::TAG_NULL) as i32;
        return (payload, is_null, std::ptr::null_mut());
    }
    let value = value.unwrap_or(f64::from_bits(crate::value::TAG_NULL));
    let function = wasm_function_external(value);
    if function.is_null() && value.to_bits() != crate::value::TAG_NULL {
        throw_type_error(
            api,
            &format!(
                "{invalid}: function-typed object must be null (if nullable) or a Wasm function object"
            ),
        );
    }
    (0, function.is_null() as i32, function)
}

pub(super) fn wasm_function_external(value: f64) -> *mut c_void {
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return std::ptr::null_mut();
    }
    let closure = value.as_pointer::<crate::closure::ClosureHeader>();
    let Some(header) = (unsafe { crate::value::addr_class::try_read_gc_header(closure as usize) })
    else {
        return std::ptr::null_mut();
    };
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE {
        return std::ptr::null_mut();
    }
    let fp = unsafe { (*closure).code() };
    if !is_wasm_export_call_shim(fp) {
        return std::ptr::null_mut();
    }
    crate::closure::wasm_funcref::external_from_capture(crate::closure::js_closure_get_capture_f64(
        closure, 6,
    ))
}

/// The context whose code a wasm function value runs, or undefined.
pub(super) fn wasm_function_context(value: f64) -> f64 {
    if wasm_function_external(value).is_null() {
        return nanbox_undefined();
    }
    let closure = JSValue::from_bits(value.to_bits()).as_pointer::<crate::closure::ClosureHeader>();
    crate::closure::js_closure_get_capture_f64(closure, 4)
}

/// A function JS stored in the table can now run for whoever calls through it.
fn link_table_function(table: f64, function: f64) {
    crate::wasm_instance_state::link(
        crate::wasm_instance_state::from_owner(table),
        wasm_function_context(function),
    );
}

/// `WebAssembly.Table.prototype.get` (reached through the engine hook).
pub(super) extern "C" fn js_webassembly_table_get(this: f64, index: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_nanbox_f64(this);
    let external = table_external(this, "get");
    let index = unsigned_long(index, "get");
    check_address(external, index, "get");
    let mut bits = 0u64;
    let mut is_null = 0i32;
    let mut function = std::ptr::null_mut();
    let read = unsafe {
        perry_wasm_host_table_get(external, index, &mut bits, &mut is_null, &mut function)
    };
    if read == 0 {
        nanbox_undefined()
    } else if is_null != 0 {
        f64::from_bits(crate::value::TAG_NULL)
    } else if function.is_null() {
        from_externref(bits)
    } else {
        table_function(
            function,
            crate::wasm_instance_state::from_owner(table.get_nanbox_f64()),
        )
    }
}

/// `WebAssembly.Table.prototype.set`; `value` is `None` when the call passed
/// no second argument.
pub(super) fn js_webassembly_table_set(this: f64, index: f64, value: Option<f64>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_nanbox_f64(this);
    let value = value.map(|value| scope.root_nanbox_f64(value));
    let external = table_external(this, "set");
    let index = unsigned_long(index, "set");
    check_address(external, index, "set");
    let (bits, is_null, function) = table_element(
        external,
        value.as_ref().map(|value| value.get_nanbox_f64()),
        "set",
        "Argument 1 is invalid for table",
    );
    let stored = unsafe { perry_wasm_host_table_set(external, index, bits, is_null, function) };
    if stored == 0 {
        throw_type_error("set", "Argument 1 is invalid for table");
    }
    if let Some(value) = value {
        link_table_function(table.get_nanbox_f64(), value.get_nanbox_f64());
    }
    nanbox_undefined()
}

/// `WebAssembly.Table.prototype.grow`; `value` as for `set`.
pub(super) fn js_webassembly_table_grow(this: f64, delta: f64, value: Option<f64>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_nanbox_f64(this);
    let value = value.map(|value| scope.root_nanbox_f64(value));
    let external = table_external(this, "grow");
    let delta = unsigned_long(delta, "grow");
    let (bits, is_null, function) = table_element(
        external,
        value.as_ref().map(|value| value.get_nanbox_f64()),
        "grow",
        "Argument 1 is invalid",
    );
    let len = unsafe { perry_wasm_host_table_len(external) };
    let mut old_len = 0usize;
    let grown = len.saturating_add(delta) <= MAX_TABLE_LEN
        && unsafe {
            perry_wasm_host_table_grow(external, delta, bits, is_null, function, &mut old_len)
        } != 0;
    if !grown {
        crate::iterator_helpers::range_error(&format!(
            "WebAssembly.Table.grow(): failed to grow table by {delta}"
        ));
    }
    if let Some(value) = value {
        link_table_function(table.get_nanbox_f64(), value.get_nanbox_f64());
    }
    old_len as f64
}

/// The `length` getter of `WebAssembly.Table.prototype`: the host table's
/// current size, read on every call (wasm code can grow the table too).
pub(super) extern "C" fn js_webassembly_table_length(this: f64) -> f64 {
    let external = table_external(this, "length");
    unsafe { perry_wasm_host_table_len(external) as f64 }
}

/// The one function object of the wasm function `external`, a handle this
/// takes over. `context` is that of the table it was read from.
fn table_function(external: *mut c_void, context: f64) -> f64 {
    let id = unsafe { perry_wasm_host_func_id(external) };
    if let Some(function) = crate::wasm_instance_state::function(context, id) {
        drop_host_extern_handle(external as usize);
        return function;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let context = scope.root_nanbox_f64(context);
    let function = scope.root_nanbox_f64(make_table_function(external, context.get_nanbox_f64()));
    crate::wasm_instance_state::set_function(
        context.get_nanbox_f64(),
        id,
        function.get_nanbox_f64(),
    );
    function.get_nanbox_f64()
}

fn make_table_function(external: *mut c_void, context: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let context = scope.root_nanbox_f64(context);
    let arity = unsafe { perry_wasm_host_func_arity(external) };
    if arity == usize::MAX {
        drop_host_extern_handle(external as usize);
        return nanbox_undefined();
    }
    let (info, _declared_arity) = wasm_export_call_shim_for_arity(arity);
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(info, 7));
    if closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| closure.is_null()) {
        drop_host_extern_handle(external as usize);
        return nanbox_undefined();
    }
    for index in 0..6 {
        closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
            crate::closure::js_closure_set_capture_f64(closure, index, nanbox_undefined())
        });
    }
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::closure::js_closure_set_capture_f64(closure, 0, 0.0)
    });
    let externref_params = unsafe { perry_wasm_host_func_externref_params(external) };
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::closure::js_closure_set_capture_f64(closure, 2, externref_params as f64)
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::closure::js_closure_set_capture_f64(closure, 4, context.get_nanbox_f64())
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::closure::js_closure_set_capture_f64(closure, 5, 0.0)
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::closure::js_closure_set_capture_f64(closure, 6, nanbox_undefined())
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::object::set_bound_native_closure_name(closure, "wasm-table-function")
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::closure::wasm_funcref::register_wasm_funcref_external(
            closure as usize,
            external as usize,
        );
        crate::value::js_nanbox_pointer(closure as i64)
    })
}

/// The Table object of a host table, born as an instance of
/// `WebAssembly.Table`; its members are `Table.prototype`'s.
pub(super) fn make_table_object(external: *mut c_void, receiver: f64) -> f64 {
    if external.is_null() {
        return nanbox_undefined();
    }
    let table = wrapper_birth(b"Table", receiver);
    let table_ptr = JSValue::from_bits(table.to_bits()).as_pointer::<crate::object::ObjectHeader>();
    crate::object::register_wasm_extern_wrapper(table_ptr as usize, b"table", external as usize);
    table
}

pub(super) fn make_export_table(inst: *mut c_void, name: &[u8]) -> f64 {
    let external =
        unsafe { perry_wasm_host_instance_export_extern(inst, name.as_ptr().cast(), name.len()) };
    make_table_object(external, nanbox_undefined())
}
