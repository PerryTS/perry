//! TLS-only programs do not load the HTTP provider. The prototype belongs
//! to TLS and the receiver selects the transport for its four native operations.
use super::{get_field, key, object_ptr, ptr_value, set_rooted_object_field, string_value};
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use crate::gc::RuntimeHandleScope;
use crate::object::{ObjectHeader, PropertyAttrs};
use crate::value::{JSValue, TAG_UNDEFINED};
use std::sync::atomic::Ordering;

pub(crate) fn install(proto: f64) {
    let scope = RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    let method =
        |name: &str, info: *const JsFunctionInfo, length| {
            let function_name = match name {
                "getTicketKeys" | "setTicketKeys" => name,
                _ => "",
            };
            let function = scope.root_raw_mut_ptr(
                crate::object::global_this::create_builtin_method(function_name, info, length),
            );
            let property = key(name);
            crate::object::define_builtin_data_property(
                crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64()) as *mut ObjectHeader,
                property,
                function.with_mut_ptr(|p: *mut ClosureHeader| ptr_value(p)),
                name.to_owned(),
                PropertyAttrs::new(true, true, true),
            );
        };
    method("setSecureContext", crate::fn_info!(#[realm("node:tls.Server.prototype.setSecureContext", effects = {
        reads(field(arg(0), minVersion), field(arg(0), maxVersion), field(arg(0), secureProtocol), field(arg(0), sigalgs),
            field(arg(0), ecdhCurve), field(arg(0), ciphers), field(arg(0), certificateCompression), field(arg(0), passphrase),
            field(arg(0), cert), field(arg(0), key), field(arg(0), ca), field(arg(0), pfx), field(arg(0), ALPNProtocols),
            field(arg(0), secureContext), field(field(arg(0), secureContext), minVersion), field(field(arg(0), secureContext), maxVersion),
            elems(field(arg(0), certificateCompression)), elems(field(arg(0), cert)), elems(field(arg(0), key)), elems(field(arg(0), ca)),
            field(elems(field(arg(0), key)), pem));
        coerce(field(arg(0), minVersion), ShallowInspect);
        coerce(field(arg(0), maxVersion), ShallowInspect);
        coerce(field(arg(0), sigalgs), ShallowInspect);
        coerce(field(arg(0), ecdhCurve), ShallowInspect);
        coerce(field(arg(0), ciphers), ShallowInspect);
        coerce(field(arg(0), certificateCompression), ShallowInspect);
        coerce(field(arg(0), passphrase), ShallowInspect);
        coerce(field(arg(0), cert), ShallowInspect);
        coerce(field(arg(0), key), ShallowInspect);
        coerce(field(arg(0), ca), ShallowInspect);
        reads(field(arg(0), ticketKeys), field(arg(0), sessionTimeout));
        stores(field(arg(0), key) -> field(this, key));
        stores(field(arg(0), cert) -> field(this, cert));
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | fresh(Error.prototype));
        returns(prim(undefined))
    })] export crate::tls::server_prototype::set_secure_context, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)), 1);
    method("_getServerData", crate::fn_info!(#[realm("node:tls.Server.prototype._getServerData", effects = {
        calls(field(this, getTicketKeys), this = this, args = []);
        calls(field(returned(0), toString), this = returned(0), args = [str("hex")]);
        throws(fresh(TypeError.prototype));
        returns(fresh(Object.prototype, fields = {ticketKeys: returned(1)}))
    })] export crate::tls::server_prototype::get_data, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)), 0);
    method("_setServerData", crate::fn_info!(#[realm("node:tls.Server.prototype._setServerData", effects = {
        reads(field(arg(0), ticketKeys));
        calls(native("Buffer.from"), this = prim(undefined), args = [field(arg(0), ticketKeys), str("hex")]);
        calls(field(this, setTicketKeys), this = this, args = [returned(0)]);
        throws(fresh(TypeError.prototype));
        returns(prim(undefined))
    })] export crate::tls::server_prototype::set_data, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)), 1);
    method("getTicketKeys", crate::fn_info!(#[realm("node:tls.Server.prototype.getTicketKeys", effects = {
        throws(fresh(TypeError.prototype) | fresh(Error.prototype));
        returns(fresh(Buffer.prototype))
    })] export crate::tls::server_prototype::get_ticket_keys, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)), 0);
    method("setTicketKeys", crate::fn_info!(#[realm("node:tls.Server.prototype.setTicketKeys", effects = {
        throws(fresh(TypeError.prototype) | fresh(Error.prototype));
        returns(prim(undefined))
    })] export crate::tls::server_prototype::set_ticket_keys, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)), 1);
    method("addContext", crate::fn_info!(#[realm("node:tls.Server.prototype.addContext", effects = {
        reads(field(arg(1), minVersion), field(arg(1), maxVersion), field(arg(1), secureProtocol), field(arg(1), sigalgs),
            field(arg(1), ecdhCurve), field(arg(1), ciphers), field(arg(1), certificateCompression), field(arg(1), passphrase),
            field(arg(1), cert), field(arg(1), key), field(arg(1), ca), field(arg(1), pfx), field(arg(1), ALPNProtocols),
            field(arg(1), secureContext), field(field(arg(1), secureContext), minVersion), field(field(arg(1), secureContext), maxVersion),
            elems(field(arg(1), certificateCompression)), elems(field(arg(1), cert)), elems(field(arg(1), key)), elems(field(arg(1), ca)),
            field(elems(field(arg(1), key)), pem));
        coerce(field(arg(1), minVersion), ShallowInspect);
        coerce(field(arg(1), maxVersion), ShallowInspect);
        coerce(field(arg(1), sigalgs), ShallowInspect);
        coerce(field(arg(1), ecdhCurve), ShallowInspect);
        coerce(field(arg(1), ciphers), ShallowInspect);
        coerce(field(arg(1), certificateCompression), ShallowInspect);
        coerce(field(arg(1), passphrase), ShallowInspect);
        coerce(field(arg(1), cert), ShallowInspect);
        coerce(field(arg(1), key), ShallowInspect);
        coerce(field(arg(1), ca), ShallowInspect);
        throws(fresh(TypeError.prototype) | fresh(Error.prototype));
        returns(prim(undefined))
    })] export crate::tls::server_prototype::add_context, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)), 2);
}

fn call(receiver: f64, name: &'static str, args: &[f64]) -> f64 {
    unsafe {
        crate::object::js_native_call_method(
            receiver,
            name.as_ptr().cast(),
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

fn operation(this: JsThis, method: &'static str, a: f64, b: f64) -> f64 {
    let receiver = this.as_f64();
    if JSValue::from_bits(receiver.to_bits()).is_handle() {
        return call(receiver, method, &[a, b]);
    }
    let provider = crate::value::JS_NATIVE_HTTP_DISPATCH.load(Ordering::SeqCst);
    if provider.is_null() || object_ptr(receiver).is_none() {
        crate::fs::validate::throw_type_error_with_code(
            "Expected a TLS server",
            "ERR_INVALID_THIS",
        );
    }
    let args = [receiver, a, b];
    unsafe {
        let dispatch: crate::value::JsNativeHttpDispatchFn = std::mem::transmute(provider);
        let module = b"#tls-server";
        dispatch(
            module.as_ptr(),
            module.len(),
            method.as_ptr(),
            method.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

extern "C" fn set_secure_context(_: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    if object_ptr(options).is_none() {
        crate::fs::validate::throw_type_error_with_code(
            "The options argument must be an object",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    operation(
        this,
        "setSecureContext",
        options,
        f64::from_bits(TAG_UNDEFINED),
    )
}
extern "C" fn add_context(_: *const ClosureHeader, this: JsThis, name: f64, context: f64) -> f64 {
    if crate::value::js_is_truthy(name) == 0 {
        super::throw_error_with_code("Must provide a server name", "ERR_TLS_REQUIRED_SERVER_NAME");
    }
    if !JSValue::from_bits(name.to_bits()).is_any_string() {
        let msg = key("servername.replace is not a function");
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }
    if object_ptr(context).is_none() {
        crate::fs::validate::throw_type_error_with_code(
            "The context argument must be an object",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    operation(this, "addContext", name, context)
}
extern "C" fn get_ticket_keys(_: *const ClosureHeader, this: JsThis) -> f64 {
    operation(
        this,
        "getTicketKeys",
        f64::from_bits(TAG_UNDEFINED),
        f64::from_bits(TAG_UNDEFINED),
    )
}
extern "C" fn set_ticket_keys(_: *const ClosureHeader, this: JsThis, keys: f64) -> f64 {
    operation(this, "setTicketKeys", keys, f64::from_bits(TAG_UNDEFINED))
}
extern "C" fn get_data(_: *const ClosureHeader, this: JsThis) -> f64 {
    get_server_data(this.as_f64())
}
extern "C" fn set_data(_: *const ClosureHeader, this: JsThis, data: f64) -> f64 {
    set_server_data(this.as_f64(), data)
}

pub fn get_server_data(receiver: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let keys = scope.root_nanbox_f64(call(receiver, "getTicketKeys", &[]));
    let hex = string_value("hex");
    let value = scope.root_nanbox_f64(call(keys.get_nanbox_f64(), "toString", &[hex]));
    let data = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    unsafe { set_rooted_object_field(&data, "ticketKeys", value.get_nanbox_f64()) };
    data.with_mut_ptr(|p: *mut ObjectHeader| ptr_value(p))
}

pub fn set_server_data(receiver: f64, data: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let hex = object_ptr(data)
        .map(|p| get_field(p, "ticketKeys"))
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    let keys = crate::buffer::js_buffer_from_value(hex.to_bits() as i64, 1);
    call(
        receiver.get_nanbox_f64(),
        "setTicketKeys",
        &[ptr_value(keys)],
    );
    f64::from_bits(TAG_UNDEFINED)
}
