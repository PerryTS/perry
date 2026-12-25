//! The operations of `Request.prototype`, `Response.prototype` and
//! `FormData.prototype`, each its own function. The receiver is the call's
//! `this`: a native object, or an instance of a class that extends one (its
//! native object is found from the instance). The runtime installs them when it
//! builds the prototype (`fetch_prototypes`), so a program that links no fetch
//! links none of them.
use super::*;
use perry_runtime::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use perry_runtime::gc::RuntimeHandleScope;

/// The native object of `this` when `known` holds it.
fn native_receiver(this: JsThis, known: fn(usize) -> bool) -> Option<f64> {
    let handle = perry_runtime::object::js_fetch_unwrap_handle(this.as_f64());
    known(handle_id(handle)).then_some(handle)
}

fn is_request(id: usize) -> bool {
    REQUEST_REGISTRY.lock().unwrap().contains_key(&id)
}

fn is_response(id: usize) -> bool {
    FETCH_RESPONSES.lock().unwrap().contains_key(&id)
}

/// WebIDL: an operation that returns a promise rejects on a wrong receiver.
fn illegal_invocation_promise() -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    unsafe { reject_fetch_type_error(promise, "Illegal invocation") };
    promise
}

/// `name`: read the whole body of `this` as `read` does.
macro_rules! body_reader {
    ($name:ident, $known:path, $read:path) => {
        extern "C" fn $name(_: *const ClosureHeader, this: JsThis) -> f64 {
            let promise = match native_receiver(this, $known) {
                Some(handle) => unsafe { $read(handle) },
                None => illegal_invocation_promise(),
            };
            perry_runtime::js_nanbox_pointer(promise as i64)
        }
    };
}

body_reader!(request_blob, is_request, js_request_blob);
body_reader!(request_array_buffer, is_request, js_request_array_buffer);
body_reader!(request_text, is_request, js_request_text);
body_reader!(request_json, is_request, js_request_json);
body_reader!(request_form_data, is_request, js_request_form_data);
body_reader!(request_bytes, is_request, js_request_bytes);
body_reader!(response_blob, is_response, js_response_blob);
body_reader!(response_array_buffer, is_response, js_response_array_buffer);
body_reader!(response_text, is_response, js_fetch_response_text);
body_reader!(response_json, is_response, js_fetch_response_json);
body_reader!(response_form_data, is_response, js_response_form_data);
body_reader!(response_bytes, is_response, js_response_bytes);

/// The native object of `this`, or WebIDL's TypeError.
fn checked_receiver(this: JsThis, known: fn(usize) -> bool) -> f64 {
    native_receiver(this, known)
        .unwrap_or_else(|| unsafe { throw_fetch_type_error("Illegal invocation") })
}

extern "C" fn request_clone(_: *const ClosureHeader, this: JsThis) -> f64 {
    js_request_clone(checked_receiver(this, is_request))
}

extern "C" fn response_clone(_: *const ClosureHeader, this: JsThis) -> f64 {
    js_response_clone(checked_receiver(this, is_response))
}

extern "C" fn response_text_stream(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_response_text_stream(checked_receiver(this, is_response)) }
}

// ----------------- FormData -----------------

/// One FormData call: the native form and the arguments, kept alive by the
/// body itself (the caller does not keep them after the call).
struct FormCall<'a> {
    form: f64,
    this: perry_runtime::gc::RuntimeHandle<'a>,
    args: Vec<perry_runtime::gc::RuntimeHandle<'a>>,
}

impl<'a> FormCall<'a> {
    /// Checks the receiver, then that `required` arguments were passed.
    ///
    /// # Safety
    /// `args` holds `argc` values, or is null when `argc` is 0.
    unsafe fn new(
        scope: &'a RuntimeHandleScope,
        this: JsThis,
        args: *const f64,
        argc: usize,
        method: &str,
        required: usize,
    ) -> Self {
        let given: &[f64] = if args.is_null() || argc == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(args, argc)
        };
        let args = given.iter().map(|&a| scope.root_nanbox_f64(a)).collect();
        let this_root = scope.root_nanbox_f64(this.as_f64());
        let form = checked_receiver(this, form_data_contains_handle);
        if argc < required {
            let plural = if required == 1 { "" } else { "s" };
            let only = if argc == 0 { "" } else { "only " };
            throw_fetch_type_error(&format!(
                "FormData.{method}: {required} argument{plural} required, but {only}{argc} found."
            ));
        }
        FormCall {
            form,
            this: this_root,
            args,
        }
    }

    fn arg(&self, i: usize) -> f64 {
        self.args
            .get(i)
            .map_or(f64::from_bits(TAG_UNDEFINED), |a| a.get_nanbox_f64())
    }
}

/// `name`: check the receiver and the argument count, then run `$run`.
macro_rules! form_operation {
    ($name:ident, $method:literal, $required:literal, $call:ident => $run:expr) => {
        extern "C" fn $name(
            _: *const ClosureHeader,
            this: JsThis,
            args: *const f64,
            argc: usize,
        ) -> f64 {
            let scope = RuntimeHandleScope::new();
            unsafe {
                let $call = FormCall::new(&scope, this, args, argc, $method, $required);
                $run
            }
        }
    };
}

form_operation!(form_append, "append", 2, c => js_form_data_append(c.form, c.arg(0), c.arg(1), c.arg(2)));
form_operation!(form_set, "set", 2, c => js_form_data_set(c.form, c.arg(0), c.arg(1), c.arg(2)));
form_operation!(form_delete, "delete", 1, c => js_form_data_delete(c.form, c.arg(0)));
form_operation!(form_get, "get", 1, c => js_form_data_get(c.form, c.arg(0)));
form_operation!(form_get_all, "getAll", 1, c => js_form_data_get_all(c.form, c.arg(0)));
form_operation!(form_has, "has", 1, c => js_form_data_has(c.form, c.arg(0)));
form_operation!(form_for_each, "forEach", 1, c => form_data_for_each_with(c.form, c.this.get_nanbox_f64(), c.arg(0), c.arg(1)));

/// `name`: an iterator over the array `list` makes of the form.
macro_rules! form_iterator {
    ($name:ident, $list:path) => {
        extern "C" fn $name(_: *const ClosureHeader, this: JsThis) -> f64 {
            let form = checked_receiver(this, form_data_contains_handle);
            $list(form)
        }
    };
}

form_iterator!(form_entries, js_form_data_entries);
form_iterator!(form_keys, js_form_data_keys);
form_iterator!(form_values, js_form_data_values);

fn define_all(
    proto: *mut perry_runtime::ObjectHeader,
    methods: &[(&str, *const JsFunctionInfo, u32)],
) {
    for &(name, info, length) in methods {
        headers::define(proto, name, info, length);
    }
}

/// Every operation of `interface`, in node v26's own-key order.
pub(crate) fn install_prototype(interface: &str, proto: *mut perry_runtime::ObjectHeader) {
    match interface {
        "Request" => define_all(proto, &[
            ("clone", perry_runtime::fn_info!(#[realm(Request.prototype.clone)] export crate::fetch::prototypes::request_clone, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("blob", perry_runtime::fn_info!(#[realm(Request.prototype.blob)] export crate::fetch::prototypes::request_blob, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("arrayBuffer", perry_runtime::fn_info!(#[realm(Request.prototype.arrayBuffer)] export crate::fetch::prototypes::request_array_buffer, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("text", perry_runtime::fn_info!(#[realm(Request.prototype.text)] export crate::fetch::prototypes::request_text, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("json", perry_runtime::fn_info!(#[realm(Request.prototype.json)] export crate::fetch::prototypes::request_json, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("formData", perry_runtime::fn_info!(#[realm(Request.prototype.formData)] export crate::fetch::prototypes::request_form_data, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("bytes", perry_runtime::fn_info!(#[realm(Request.prototype.bytes)] export crate::fetch::prototypes::request_bytes, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
        ]),
        "Response" => define_all(proto, &[
            ("clone", perry_runtime::fn_info!(#[realm(Response.prototype.clone, effects = { stores(fresh); returns(fresh(Response.prototype, slots = {body: islot(this, body), bodyError: islot(this, bodyError)})) })] export crate::fetch::prototypes::response_clone, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("blob", perry_runtime::fn_info!(#[realm(Response.prototype.blob, effects = { stores(fresh); returns(promise(fresh(Blob.prototype), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(this, bodyError))) })] export crate::fetch::prototypes::response_blob, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("arrayBuffer", perry_runtime::fn_info!(#[realm(Response.prototype.arrayBuffer, effects = { stores(fresh); returns(promise(fresh(ArrayBuffer.prototype), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(this, bodyError))) })] export crate::fetch::prototypes::response_array_buffer, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("text", perry_runtime::fn_info!(#[realm(Response.prototype.text, effects = { stores(fresh); returns(promise(prim(str), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(this, bodyError))) })] export crate::fetch::prototypes::response_text, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("json", perry_runtime::fn_info!(#[realm(Response.prototype.json, effects = { stores(fresh); returns(promise(json, reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(this, bodyError) | fresh(SyntaxError.prototype))) })] export crate::fetch::prototypes::response_json, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("formData", perry_runtime::fn_info!(#[realm(Response.prototype.formData, effects = { stores(fresh); returns(promise(fresh(FormData.prototype), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(this, bodyError))) })] export crate::fetch::prototypes::response_form_data, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("bytes", perry_runtime::fn_info!(#[realm(Response.prototype.bytes, effects = { stores(fresh); returns(promise(fresh(Uint8Array.prototype), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype) | islot(this, bodyError))) })] export crate::fetch::prototypes::response_bytes, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("textStream", perry_runtime::fn_info!(#[realm(Response.prototype.textStream, effects = { stores(fresh); returns(fresh(ReadableStream.prototype)) })] export crate::fetch::prototypes::response_text_stream, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
        ]),
        "FormData" => {
            define_all(proto, &[
            ("append", perry_runtime::fn_info!(#[realm(FormData.prototype.append, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); coerce(arg(2), ToPrimitive); stores(arg(1) -> islot(this, entries)); stores(fresh); returns(prim(undefined)) })] export native_args crate::fetch::prototypes::form_append, 2; with_declared(2), with_flags(perry_runtime::closure::FN_BUILTIN)), 2),
            ("delete", perry_runtime::fn_info!(#[realm(FormData.prototype.delete, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(undefined)) })] export native_args crate::fetch::prototypes::form_delete, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1),
            ("get", perry_runtime::fn_info!(#[realm(FormData.prototype.get, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str) | islot(this, entries) | fresh(File.prototype) | prim(null)) })] export native_args crate::fetch::prototypes::form_get, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1),
            ("getAll", perry_runtime::fn_info!(#[realm(FormData.prototype.getAll, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(fresh(Array.prototype, elems = [prim(str) | islot(this, entries) | fresh(File.prototype)])) })] export native_args crate::fetch::prototypes::form_get_all, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1),
            ("has", perry_runtime::fn_info!(#[realm(FormData.prototype.has, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(bool)) })] export native_args crate::fetch::prototypes::form_has, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1),
            ("set", perry_runtime::fn_info!(#[realm(FormData.prototype.set, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); coerce(arg(2), ToPrimitive); stores(arg(1) -> islot(this, entries)); stores(fresh); returns(prim(undefined)) })] export native_args crate::fetch::prototypes::form_set, 2; with_declared(2), with_flags(perry_runtime::closure::FN_BUILTIN)), 2),
            ("keys", perry_runtime::fn_info!(#[realm(FormData.prototype.keys, effects = { stores(fresh); returns(fresh("%ArrayIteratorPrototype%", elems = [prim(str)])) })] export crate::fetch::prototypes::form_keys, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ("values", perry_runtime::fn_info!(#[realm(FormData.prototype.values, effects = { stores(fresh); returns(fresh("%ArrayIteratorPrototype%", elems = [prim(str) | islot(this, entries) | fresh(File.prototype)])) })] export crate::fetch::prototypes::form_values, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0),
            ]);
            // WebIDL: `[Symbol.iterator]` is the same function as `entries`.
            let entries = headers::define(proto, "entries", perry_runtime::fn_info!(#[realm(FormData.prototype.entries, effects = { stores(fresh); returns(fresh("%ArrayIteratorPrototype%", elems = [array(prim(str), prim(str) | islot(this, entries) | fresh(File.prototype))])) })] export crate::fetch::prototypes::form_entries, 0; with_declared(0), with_flags(perry_runtime::closure::FN_BUILTIN)), 0);
            define_all(proto, &[
            ("forEach", perry_runtime::fn_info!(#[realm(FormData.prototype.forEach, effects = { calls(arg(0), this = arg(1), args = [prim(str) | islot(this, entries) | fresh(File.prototype), prim(str), this]); stores(fresh); returns(prim(undefined)) })] export native_args crate::fetch::prototypes::form_for_each, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1),
            ]);
            headers::define_iterator(proto, entries);
        }
        _ => {}
    }
}
