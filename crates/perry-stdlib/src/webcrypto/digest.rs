use super::*;

/// Native closure body: resolve the captured Promise (slot 0) with the
/// captured digest value (slot 1). Scheduled via `setImmediate` so
/// `crypto.subtle.digest()` settles on a later event-loop iteration, matching
/// Node — whose WebCrypto digest runs on the libuv threadpool (a macrotask),
/// not synchronously. Resolving it synchronously let an `await`ing caller
/// continue an event-loop iteration early: Auth.js hashes its CSRF token with
/// `subtle.digest`, so a Next.js Server Component's `await auth()` completed
/// ahead of Node and reordered the React Flight (RSC) rows of the response.
extern "C" fn webcrypto_digest_settle(
    closure: *const perry_runtime::ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    // Slot 2 holds the remaining macrotask hops (raw i64). Node's threadpool
    // WebCrypto digest observably yields TWO setImmediate iterations (submit +
    // completion), so re-arm one more time before resolving.
    let remaining = perry_runtime::closure::js_closure_get_capture_ptr(closure, 2);
    if remaining > 1 {
        // The same closure waits again, so its captures are never held raw
        // across an allocation.
        let closure = closure.cast_mut();
        perry_runtime::closure::closure_set_capture_word(closure, 2, remaining - 1);
        perry_runtime::timer::schedule_native_immediate(closure as i64, &[], "Immediate");
        return f64::from_bits(JSValue::undefined().bits());
    }
    let promise_bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, 0) as u64;
    let value_bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, 1) as u64;
    let promise = perry_runtime::value::js_nanbox_get_pointer(f64::from_bits(promise_bits))
        as *mut perry_runtime::promise::Promise;
    if !promise.is_null() {
        perry_runtime::promise::js_promise_resolve(promise, f64::from_bits(value_bits));
    }
    f64::from_bits(JSValue::undefined().bits())
}

/// `crypto.subtle.digest(algorithm, data)` → Promise<Uint8Array>
///
/// `algorithm` is "SHA-1" / "SHA-256" / "SHA-384" / "SHA-512" (string)
/// or `{ name: "SHA-256" }`. Unknown algorithms reject with a TypeError.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_webcrypto_digest(
    algo_bits: f64,
    data_bits: f64,
) -> *mut Promise {
    rejecting(|| digest(algo_bits, data_bits))
}

unsafe fn digest(algo_bits: f64, data_bits: f64) -> *mut Promise {
    let arguments = perry_runtime::gc::RuntimeHandleScope::new();
    let algo_bits = arguments.root_nanbox_f64(algo_bits);
    let data_bits = arguments.root_nanbox_f64(data_bits);
    if let Some(rejection) = reject_unless_bytes("digest", "2nd", data_bits.get_nanbox_f64()) {
        return rejection;
    }
    let algo = match extract_hash_algo(algo_bits.get_nanbox_u64()) {
        Some(a) => a,
        None => {
            return reject_with_dom_exception("NotSupportedError", "Unrecognized algorithm name");
        }
    };
    let bytes = bytes_from_jsvalue(data_bits.get_nanbox_u64());
    let digest = compute_digest(algo, &bytes);
    // The digest bytes are computed eagerly, but the Promise settles on the
    // next event-loop iteration (setImmediate) — Node runs the hash on the
    // threadpool, so `await subtle.digest(...)` observably yields a macrotask.
    let buf = alloc_uint8array_from_slice(&digest);
    if buf.is_null() {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(buf as *const u8).bits()));
    let promise = scope.root_raw_mut_ptr(perry_runtime::promise::js_promise_new());
    let cl = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(webcrypto_digest_settle, 0),
        3,
    );
    let cl = scope.root_raw_mut_ptr(cl);
    let promise_val = promise.with_mut_ptr(|promise: *mut Promise| {
        f64::from_bits(JSValue::pointer(promise as *const u8).bits())
    });
    perry_runtime::closure::js_closure_set_capture_ptr(
        cl.get_raw_mut_ptr(),
        0,
        promise_val.to_bits() as i64,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        cl.get_raw_mut_ptr(),
        1,
        value.get_nanbox_f64().to_bits() as i64,
    );
    // Remaining macrotask hops (Node's threadpool digest = 2 setImmediate ticks).
    perry_runtime::closure::closure_set_capture_word(cl.get_raw_mut_ptr(), 2, 2);
    perry_runtime::timer::schedule_native_callback(
        cl.get_raw_mut_ptr::<perry_runtime::ClosureHeader>() as i64,
        &[],
        "HASHREQUEST",
    );
    promise.get_raw_mut_ptr()
}
