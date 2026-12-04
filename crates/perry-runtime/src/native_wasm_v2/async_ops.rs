//! Genuine Promise/creation-realm continuations, not synchronous thenable shims.
//! Native Promise tasks own callback/result/next precisely. A disposed callback
//! realm therefore rejects its actual next promise before any Response provider.
use super::{
    bridge,
    common::*,
    surface::{self, Family},
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
};
use std::sync::atomic::{AtomicPtr, Ordering};
type ConsumeResponse = unsafe extern "C" fn(u64) -> crate::object::host_objects::HostObjectResult;
static RESPONSE_CONSUMER: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_wasm_response_consumer_install_v2(
    consumer: Option<ConsumeResponse>,
) -> bool {
    let Some(consumer) = consumer else {
        return false;
    };
    let pointer = consumer as *mut ();
    match RESPONSE_CONSUMER.compare_exchange(
        std::ptr::null_mut(),
        pointer,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => true,
        Err(old) => old == pointer,
    }
}
fn promise_prototype(promise: f64, owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise);
    let owner = scope.root_nanbox_f64(owner);
    let prototype = scope.root_nanbox_f64(prototype(owner.get_nanbox_f64(), 13));
    crate::object::prototype_chain::object_set_static_prototype(
        (promise.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        prototype.get_nanbox_u64(),
    );
    promise.get_nanbox_f64()
}
fn promise(owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let promise = scope.root_nanbox_f64(boxed(crate::promise::js_promise_new()));
    promise_prototype(promise.get_nanbox_f64(), owner.get_nanbox_f64())
}
fn fulfilled(owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise(owner));
    crate::promise::js_promise_resolve(
        crate::JSValue::from_bits(promise.get_nanbox_u64()).as_pointer::<crate::promise::Promise>()
            as *mut crate::promise::Promise,
        undefined(),
    );
    promise.get_nanbox_f64()
}
fn rejected(owner: f64, reason: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let reason = scope.root_nanbox_f64(reason);
    let promise = scope.root_nanbox_f64(promise(owner.get_nanbox_f64()));
    crate::promise::js_promise_reject(
        crate::JSValue::from_bits(promise.get_nanbox_u64()).as_pointer::<crate::promise::Promise>()
            as *mut crate::promise::Promise,
        reason.get_nanbox_f64(),
    );
    promise.get_nanbox_f64()
}
const FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
const fn work_info() -> &'static JsFunctionInfo {
    unsafe { &*crate::fn_info!(work,1;with_declared(1),with_flags(FLAGS)) }
}
const fn response_info() -> &'static JsFunctionInfo {
    unsafe { &*crate::fn_info!(response,1;with_declared(1),with_flags(FLAGS)) }
}
pub(crate) fn is_info(info: &JsFunctionInfo) -> bool {
    std::ptr::eq(info, work_info()) || std::ptr::eq(info, response_info())
}
unsafe fn continuation(owner: f64, source: f64, imports: f64, id: u8, stream: bool) -> f64 {
    let scope = RuntimeHandleScope::new();
    let values = scope.root_nanbox_f64_slice(&[owner, source, imports, id as f64]);
    let callback = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        if stream { response_info() } else { work_info() },
        4,
    ));
    for (i, value) in values.iter().enumerate() {
        callback.with_mut_ptr(|callback| {
            crate::closure::js_closure_set_capture_f64(callback, i as u32, value.get_nanbox_f64())
        })
    }
    let proto = prototype(values[0].get_nanbox_f64(), 1).to_bits();
    callback.with_mut_ptr::<ClosureHeader, _>(|callback| {
        crate::closure::closure_set_static_prototype(callback as usize, proto)
    });
    callback.with_mut_ptr::<ClosureHeader, _>(|callback| boxed(callback))
}
unsafe fn then(source: f64, callback: f64, owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let callback = scope.root_nanbox_f64(callback);
    let owner = scope.root_nanbox_f64(owner);
    assert_ne!(
        crate::promise::js_value_is_promise(source.get_nanbox_f64()),
        0
    );
    let result = scope.root_nanbox_f64(boxed(crate::promise::js_promise_then(
        crate::JSValue::from_bits(source.get_nanbox_u64()).as_pointer::<crate::promise::Promise>()
            as *mut crate::promise::Promise,
        crate::JSValue::from_bits(callback.get_nanbox_u64()).as_pointer(),
        std::ptr::null(),
    )));
    promise_prototype(result.get_nanbox_f64(), owner.get_nanbox_f64())
}
unsafe fn copy_source(source: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let bytes = native_bytes(source.get_nanbox_f64());
    let array = scope.root_raw_mut_ptr(crate::typedarray::typed_array_alloc(
        crate::typedarray::KIND_UINT8,
        bytes.len() as u32,
    ));
    let array = scope.root_nanbox_f64(
        array.with_mut_ptr::<crate::buffer::BufferHeader, _>(|array| boxed(array)),
    );
    crate::buffer::bytes::no_gc(|token| {
        crate::buffer::bytes::bytes_mut(array.get_nanbox_f64(), token)
            .expect("fresh owned byte copy")
            .copy_from_slice(&bytes)
    });
    array.get_nanbox_f64()
}
pub(super) unsafe fn start(id: u8, owner: f64, source: f64, imports: f64, _options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let source = scope.root_nanbox_f64(source);
    let imports = scope.root_nanbox_f64(imports);
    let setup = crate::object::global_this::host_core_intrinsics::protected(|| {
        if id == 3 || id == 4 {
            let constructor = scope.root_nanbox_f64(prototype(owner.get_nanbox_f64(), 113));
            let resolved = scope.root_nanbox_f64(crate::promise::js_promise_resolve_spec(
                constructor.get_nanbox_f64(),
                source.get_nanbox_f64(),
            ));
            let callback = scope.root_nanbox_f64(continuation(
                owner.get_nanbox_f64(),
                undefined(),
                imports.get_nanbox_f64(),
                id,
                true,
            ));
            return then(
                resolved.get_nanbox_f64(),
                callback.get_nanbox_f64(),
                owner.get_nanbox_f64(),
            );
        }
        let source = scope.root_nanbox_f64(
            if id == 1 && surface::family(source.get_nanbox_f64()) == Some(Family::Module) {
                source.get_nanbox_f64()
            } else {
                copy_source(source.get_nanbox_f64())
            },
        );
        let ready = scope.root_nanbox_f64(fulfilled(owner.get_nanbox_f64()));
        let callback = scope.root_nanbox_f64(continuation(
            owner.get_nanbox_f64(),
            source.get_nanbox_f64(),
            imports.get_nanbox_f64(),
            id,
            false,
        ));
        then(
            ready.get_nanbox_f64(),
            callback.get_nanbox_f64(),
            owner.get_nanbox_f64(),
        )
    });
    match setup {
        Ok(result) => result,
        Err(reason) => rejected(owner.get_nanbox_f64(), reason),
    }
}
extern "C" fn work(closure: *const ClosureHeader, _this: JsThis, body: f64) -> f64 {
    unsafe {
        let scope = RuntimeHandleScope::new();
        let closure = scope.root_raw_const_ptr(closure);
        let body = scope.root_nanbox_f64(body);
        let values: Vec<_> = (0..4)
            .map(|i| {
                scope.root_nanbox_f64(closure.with_const_ptr(|closure| {
                    crate::closure::js_closure_get_capture_f64(closure, i)
                }))
            })
            .collect();
        let owner = values[0].get_nanbox_f64();
        let id = values[3].get_nanbox_f64() as u8;
        let source = if id >= 3 {
            body.get_nanbox_f64()
        } else {
            values[1].get_nanbox_f64()
        };
        let source = scope.root_nanbox_f64(source);
        let is_module = surface::family(source.get_nanbox_f64()) == Some(Family::Module);
        let module = scope.root_nanbox_f64(if is_module {
            source.get_nanbox_f64()
        } else {
            bridge::module(source.get_nanbox_f64(), owner, prototype(owner, 30))
        });
        if id == 0 || id == 3 {
            return module.get_nanbox_f64();
        }
        let instance = scope.root_nanbox_f64(bridge::instance(
            module.get_nanbox_f64(),
            values[2].get_nanbox_f64(),
            owner,
            prototype(owner, 31),
        ));
        if is_module {
            return instance.get_nanbox_f64();
        }
        let result = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let result = scope
            .root_nanbox_f64(result.with_mut_ptr::<crate::ObjectHeader, _>(|result| boxed(result)));
        crate::object::js_object_set_prototype_of(result.get_nanbox_f64(), prototype(owner, 0));
        define(
            result.get_nanbox_f64(),
            "module",
            module.get_nanbox_f64(),
            true,
            true,
            true,
        );
        define(
            result.get_nanbox_f64(),
            "instance",
            instance.get_nanbox_f64(),
            true,
            true,
            true,
        );
        result.get_nanbox_f64()
    }
}
extern "C" fn response(closure: *const ClosureHeader, _this: JsThis, response: f64) -> f64 {
    unsafe {
        let scope = RuntimeHandleScope::new();
        let closure = scope.root_raw_const_ptr(closure);
        let response = scope.root_nanbox_f64(response);
        let values: Vec<_> = (0..4)
            .map(|i| {
                scope.root_nanbox_f64(closure.with_const_ptr(|closure| {
                    crate::closure::js_closure_get_capture_f64(closure, i)
                }))
            })
            .collect();
        let pointer = RESPONSE_CONSUMER.load(Ordering::Acquire);
        if pointer.is_null() {
            fail(b"Native WebAssembly Response consumer is not installed")
        }
        // The actual native Promise invocation provider entered this continuation's
        // immutable method realm A before this body; never infer it from Response B.
        let consume: ConsumeResponse = std::mem::transmute(pointer);
        let result = consume(response.get_nanbox_u64());
        assert_eq!(result.reserved, 0);
        let result_value = scope.root_nanbox_u64(result.bits);
        if result.status == 1 {
            crate::exception::throw_open(result_value.get_nanbox_f64())
        }
        assert_eq!(result.status, 0);
        let constructor = scope.root_nanbox_f64(prototype(values[0].get_nanbox_f64(), 113));
        let resolved = scope.root_nanbox_f64(crate::promise::js_promise_resolve_spec(
            constructor.get_nanbox_f64(),
            result_value.get_nanbox_f64(),
        ));
        let callback = scope.root_nanbox_f64(continuation(
            values[0].get_nanbox_f64(),
            undefined(),
            values[2].get_nanbox_f64(),
            values[3].get_nanbox_f64() as u8,
            false,
        ));
        then(
            resolved.get_nanbox_f64(),
            callback.get_nanbox_f64(),
            values[0].get_nanbox_f64(),
        )
    }
}
