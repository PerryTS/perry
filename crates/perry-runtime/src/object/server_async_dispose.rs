//! `Server.prototype[Symbol.asyncDispose]` of `node:net` and `node:http`:
//! `await promisify(this.close).call(this)`.
use super::*;
use crate::closure::{ClosureHeader, JsThis};
use crate::promise::{self, Promise};
use crate::value::TAG_UNDEFINED;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn promise_ptr(value: f64) -> *mut Promise {
    crate::value::js_nanbox_get_pointer(value) as *mut Promise
}

/// The callback `close` gets: settles the promise in its capture.
extern "C" fn closed(closure: *const ClosureHeader, _this: JsThis, error: f64) -> f64 {
    let promise = promise_ptr(crate::closure::js_closure_get_capture_f64(closure, 0));
    if crate::value::js_is_truthy(error) != 0 {
        promise::js_promise_reject(promise, error);
    } else {
        promise::js_promise_resolve(promise, undefined());
    }
    undefined()
}

fn dispose(this: JsThis, resolves_when_not_listening: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let result = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        promise::js_promise_new() as i64
    ));
    let get = |name: &[u8]| unsafe {
        crate::value::js_dynamic_object_get_property(
            receiver.get_nanbox_f64(),
            name.as_ptr().cast(),
            name.len() as _,
        )
    };
    // The method is async: whatever it throws rejects its promise.
    let outcome = crate::exception::catch_js_throw(|| {
        if resolves_when_not_listening && crate::value::js_is_truthy(get(b"listening")) == 0 {
            promise::js_promise_resolve(promise_ptr(result.get_nanbox_f64()), undefined());
            return;
        }
        let close = scope.root_nanbox_f64(get(b"close"));
        let capture = [result.get_nanbox_u64()];
        let callback = crate::closure::js_closure_alloc_init(
            crate::fn_info!(closed, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            1,
            capture.as_ptr(),
        );
        let callback = crate::value::js_nanbox_pointer(callback as i64);
        unsafe {
            crate::closure::call_value(
                close.get_nanbox_f64(),
                JsThis::from_f64(receiver.get_nanbox_f64()),
                &[callback],
            )
        };
    });
    if let Err(reason) = outcome {
        promise::js_promise_reject(promise_ptr(result.get_nanbox_f64()), reason);
    }
    result.get_nanbox_f64()
}

pub(crate) extern "C" fn net_dispose(_: *const ClosureHeader, this: JsThis) -> f64 {
    dispose(this, true)
}

pub(crate) extern "C" fn http_dispose(_: *const ClosureHeader, this: JsThis) -> f64 {
    dispose(this, false)
}

/// # Safety
/// `proto` is the live `Server.prototype` of `node:http` (`http`) or `node:net`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_server_install_async_dispose(proto: f64, http: bool) {
    let (info, name) = if http {
        (
            crate::fn_info!(#[realm("node:http.Server.prototype[\"@@asyncDispose\"]")] export crate::object::server_async_dispose::http_dispose, 0; with_declared(0), with_flags(crate::closure::FN_ASYNC | crate::closure::FN_NON_CONSTRUCTOR)),
            "[Symbol.asyncDispose]",
        )
    } else {
        (
            crate::fn_info!(#[realm("node:net.Server.prototype[\"@@asyncDispose\"]")] export crate::object::server_async_dispose::net_dispose, 0; with_declared(0), with_flags(crate::closure::FN_ASYNC | crate::closure::FN_NON_CONSTRUCTOR)),
            "",
        )
    };
    crate::symbol::install_async_dispose(proto, info, name, true);
}
