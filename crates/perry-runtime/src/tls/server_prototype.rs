//! The methods of `tls.Server.prototype`. They are here because a program without
//! `https` has no HTTP extension. The receiver selects who runs one: a server
//! handle its own provider, an `https.Server` object the HTTP extension.

use super::{key, object_ptr, ptr_value, rooted_field, set_rooted_object_field, string_value};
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
            // Node assigns the others without a name.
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
            field(arg(0), crl), field(arg(0), secureOptions), field(arg(0), allowPartialTrustChain),
            field(arg(0), ticketKeys), field(arg(0), sessionTimeout),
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
        reads(field(arg(0), honorCipherOrder));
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
            field(arg(1), crl), field(arg(1), secureOptions), field(arg(1), allowPartialTrustChain),
            field(arg(1), ticketKeys), field(arg(1), sessionTimeout),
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
    // SAFETY: the callee roots its operands, and `args` outlives the call.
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

fn operation(this: JsThis, method: &'static str, args: [f64; 2]) -> f64 {
    let receiver = this.as_f64();
    if JSValue::from_bits(receiver.to_bits()).is_handle() {
        return call(receiver, method, &args);
    }
    let provider = crate::value::JS_NATIVE_HTTP_DISPATCH.load(Ordering::SeqCst);
    if provider.is_null() || object_ptr(receiver).is_none() {
        crate::fs::validate::throw_type_error_with_code(
            "The receiver is not a TLS server",
            "ERR_INVALID_THIS",
        );
    }
    let args = [receiver, args[0], args[1]];
    // SAFETY: the pointer is the dispatcher that the HTTP extension installed.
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

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

extern "C" fn set_secure_context(_: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    operation(this, "setSecureContext", [options, UNDEFINED])
}

extern "C" fn add_context(_: *const ClosureHeader, this: JsThis, name: f64, context: f64) -> f64 {
    operation(this, "addContext", [name, context])
}

extern "C" fn get_ticket_keys(_: *const ClosureHeader, this: JsThis) -> f64 {
    operation(this, "getTicketKeys", [UNDEFINED; 2])
}

extern "C" fn set_ticket_keys(_: *const ClosureHeader, this: JsThis, keys: f64) -> f64 {
    operation(this, "setTicketKeys", [keys, UNDEFINED])
}

extern "C" fn get_data(_: *const ClosureHeader, this: JsThis) -> f64 {
    js_tls_server_get_data(this.as_f64())
}

extern "C" fn set_data(_: *const ClosureHeader, this: JsThis, data: f64) -> f64 {
    js_tls_server_set_data(this.as_f64(), data)
}

/// `server._getServerData()`, what a cluster sends to its workers. As in Node it
/// goes through the public methods, which the program can replace.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_server_get_data(server: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let keys = scope.root_nanbox_f64(call(server, "getTicketKeys", &[]));
    let hex = string_value("hex");
    let text = scope.root_nanbox_f64(call(keys.get_nanbox_f64(), "toString", &[hex]));
    let data = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    // SAFETY: both operands are rooted.
    unsafe { set_rooted_object_field(&data, "ticketKeys", text.get_nanbox_f64()) };
    data.with_mut_ptr(|data: *mut ObjectHeader| ptr_value(data))
}

/// `server._setServerData(data)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_server_set_data(server: f64, data: f64) -> f64 {
    const HEX: i32 = 1;
    let scope = RuntimeHandleScope::new();
    let server = scope.root_nanbox_f64(server);
    let keys = object_ptr(data).map_or(UNDEFINED, |data| {
        let data = scope.root_raw_mut_ptr(data);
        rooted_field(&data, "ticketKeys")
    });
    let keys = crate::buffer::js_buffer_from_value(keys.to_bits() as i64, HEX);
    call(server.get_nanbox_f64(), "setTicketKeys", &[ptr_value(keys)]);
    UNDEFINED
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_SERVER_GET_DATA: extern "C" fn(f64) -> f64 = js_tls_server_get_data;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_SERVER_SET_DATA: extern "C" fn(f64, f64) -> f64 = js_tls_server_set_data;
