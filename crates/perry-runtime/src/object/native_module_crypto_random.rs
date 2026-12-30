use crate::JSValue;

fn number_arg(value: f64, name: &str) -> Option<f64> {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() {
        return None;
    }
    if !js.is_number() {
        let message = format!(
            "The \"{}\" argument must be of type number. Received {}",
            name,
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    Some(value)
}

fn range(total: usize, offset_bits: f64, size_bits: f64) -> (usize, usize) {
    let offset = match number_arg(offset_bits, "offset") {
        Some(n) if n.is_finite() && n >= 0.0 && n <= total as f64 => n as usize,
        Some(n) => {
            let message = format!(
                "The value of \"offset\" is out of range. It must be >= 0 && <= {}. Received {}",
                total, n
            );
            crate::fs::validate::throw_range_error_with_code(&message);
        }
        None => 0,
    };
    let size = match number_arg(size_bits, "size") {
        Some(n) if n.is_finite() && n >= 0.0 && n <= i32::MAX as f64 => n as usize,
        Some(n) => {
            let message = format!(
                "The value of \"size\" is out of range. It must be >= 0 && <= 2147483647. Received {}",
                n
            );
            crate::fs::validate::throw_range_error_with_code(&message);
        }
        None => total.saturating_sub(offset),
    };
    let end = offset.saturating_add(size);
    if end > total {
        let message = format!(
            "The value of \"size + offset\" is out of range. It must be <= {}. Received {}",
            total, end
        );
        crate::fs::validate::throw_range_error_with_code(&message);
    }
    (offset, size)
}

fn invalid_buf(value: f64) -> ! {
    let message = format!(
        "The \"buf\" argument must be an instance of ArrayBuffer or ArrayBufferView. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

pub(super) unsafe fn random_fill_sync(target: f64, offset_bits: f64, size_bits: f64) -> f64 {
    use rand::Rng;

    let addr = crate::buffer::object_address(target).unwrap_or_else(|| invalid_buf(target));
    let elem_size = if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(addr)
    {
        crate::typedarray_hook_slots::elem_size_for_kind(kind).max(1)
    } else if crate::buffer::is_registered_buffer(addr) {
        1
    } else {
        invalid_buf(target)
    };
    let value = crate::value::js_nanbox_pointer(addr as i64);
    let byte_len = crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope).map(<[u8]>::len)
    })
    .unwrap_or_else(|_| invalid_buf(target));
    let (start, count) = range(byte_len / elem_size, offset_bits, size_bits);
    let start = start.saturating_mul(elem_size);
    let count = count
        .saturating_mul(elem_size)
        .min(byte_len.saturating_sub(start));
    crate::buffer::bytes::no_gc(|scope| {
        let data = crate::buffer::bytes::bytes_mut(value, scope)?;
        rand::rng().fill_bytes(&mut data[start..start + count]);
        Ok::<_, crate::buffer::bytes::NotBytes>(())
    })
    .unwrap_or_else(|_| invalid_buf(target));
    target
}

/// Issue #2013: node's `crypto.randomBytes` size check. A non-number
/// (`{}`, `'abc'`, `true`) is `TypeError [ERR_INVALID_ARG_TYPE]` (no
/// conversion runs; the message describes the value, `describe_received`);
/// NaN, an infinity or a number outside `[0, 2^31 - 1]` is
/// `RangeError [ERR_OUT_OF_RANGE]`. A fraction truncates (`randomBytes(1.5)`
/// is one byte), as in node.
pub fn random_bytes_size(size: f64) -> usize {
    let jv = JSValue::from_bits(size.to_bits());
    if !jv.is_number() {
        let message = format!(
            "The \"size\" argument must be of type number. Received {}",
            crate::fs::validate::describe_received(size)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let n = size;
    if !n.is_finite() || n < 0.0 || n > i32::MAX as f64 {
        let received = if n.is_nan() {
            "NaN".to_string()
        } else if n.is_infinite() {
            if n.is_sign_negative() {
                "-Infinity".to_string()
            } else {
                "Infinity".to_string()
            }
        } else {
            format!("{}", n)
        };
        let message = format!(
            "The value of \"size\" is out of range. It must be >= 0 && <= 2147483647. Received {}",
            received
        );
        crate::fs::validate::throw_range_error_with_code(&message);
    }
    n as usize
}

fn random_bytes_fresh(size: f64) -> *mut crate::buffer::BufferHeader {
    use rand::Rng;

    crate::effect!(host_read, random);
    let size = random_bytes_size(size);
    let (value, pin) = crate::buffer::bytes::new_bytes(
        crate::buffer::bytes::Brand::Buffer,
        size,
        crate::buffer::bytes::Init::Uninit,
    );
    unsafe {
        rand::rng().fill_bytes(std::slice::from_raw_parts_mut(pin.as_mut_ptr(), pin.len()));
        crate::census_inputs! {
        crate::snap_census::record_input_value(
            "crypto.random.bytes",
            &std::slice::from_raw_parts(pin.as_ptr(), pin.len()).to_vec(),
        ); }
    }
    JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut()
}

/// `crypto.randomBytes(size)`: a fresh Buffer of `size` random bytes (the
/// size checked by `random_bytes_size`).
#[allow(unexpected_cfgs)]
pub fn random_bytes_buffer(size: f64) -> *mut crate::buffer::BufferHeader {
    crate::census_inputs! {
        return crate::snap_census::input_call(
            "random.crypto.bytes",
            &format!("{:?}", (size,)),
            || random_bytes_fresh(size),
        );
    }
    #[allow(unreachable_code)]
    random_bytes_fresh(size)
}

/// `crypto.randomBytes(size, callback)`, the callback form.
///
/// Node runs `randomBytes` on the libuv threadpool, so the `(err, buffer)`
/// callback fires on a LATER event-loop iteration (one macrotask hop), never
/// synchronously. Perry generates the bytes synchronously but keeps that
/// timing: the callback is scheduled, not called inline. Resolving it
/// synchronously let an `await`ing caller continue a macrotask early (Auth.js
/// generates its CSRF token with async `randomBytes`, so a Next.js Server
/// Component's `await auth()` completed one event-loop iteration ahead of
/// Node and reordered the React Flight rows of the streamed response).
///
/// Only a genuine closure is a schedulable callback: the timer queue calls
/// the pointer without validation, so a non-function value
/// (`randomBytes(n, {})`, which Node rejects with ERR_INVALID_CALLBACK) is a
/// no-op here rather than a miscast closure. `is_closure_ptr` rejects the
/// handle band and any non-heap address, primitives included.
///
/// # Safety
/// `callback_bits` must be a live JavaScript value.
pub unsafe fn random_bytes_async(size: f64, callback_bits: f64) -> f64 {
    crate::effect!(host_read, random);
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback_bits);
    let size = random_bytes_size(size) as f64;
    let is_sync = JSValue::from_bits(callback_bits.to_bits()).is_undefined();
    if !is_sync {
        crate::fs::validate::validate_required_callback("callback", callback_bits);
    }
    let buf = random_bytes_buffer(size);
    if is_sync {
        return f64::from_bits(JSValue::pointer(buf as *const u8).bits());
    }
    let value = if buf.is_null() {
        f64::from_bits(JSValue::undefined().bits())
    } else {
        f64::from_bits(JSValue::pointer(buf as *const u8).bits())
    };
    let err = f64::from_bits(JSValue::null().bits());
    let args = [err, value];
    // Node makes no request for zero bytes.
    let schedule = if size == 0.0 {
        crate::timer::schedule_native_callback
    } else {
        crate::timer::schedule_native_job_callback
    };
    let callback = crate::closure::extract_closure_ptr(callback.get_nanbox_f64());
    schedule(callback as i64, &args, "RANDOMBYTESREQUEST");
    f64::from_bits(JSValue::undefined().bits())
}

// node's crypto.randomBytes(size[, callback]) called as the module's value:
// the size is checked with no conversion (`random_bytes_size`: a
// non-number's TypeError message describes it, `describe_received`); the
// bytes are a fresh Buffer. One argument returns that Buffer; with a second
// the call returns undefined and, when the second is a function, calls it
// later with `(null, buffer)`. `this` is node's `RandomBytesJob` there
// (`schedule_native_job_callback`), an object declared `unknown`. It keeps
// nothing of the program's.
crate::realm_decl! { "node:crypto.randomBytes", effects = { coerce(arg(0), ShallowInspect); calls(arg(1), this = unknown, args = [prim(null), fresh(Buffer.prototype)]); stores(fresh); returns(prim(undefined) | fresh(Buffer.prototype)) } }
/// # Safety
/// `callback_bits` must be a live JavaScript value.
pub unsafe fn random_bytes_call(size: f64, callback_bits: f64, args_len: usize) -> f64 {
    if args_len >= 2 {
        return random_bytes_async(size, callback_bits);
    }
    let buf = random_bytes_buffer(size);
    f64::from_bits(JSValue::pointer(buf as *const u8).bits())
}

/// A crypto member perry-stdlib implements (it depends on this crate), called
/// through the dispatcher stdlib registers at startup
/// (`js_set_native_crypto_dispatch`). An export throws when stdlib isn't
/// linked; `setFips(false)` asks for what such a program has.
pub(crate) unsafe fn stdlib_crypto_call(
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let ptr = crate::value::JS_NATIVE_CRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        if method == "setFips" && (args_len == 0 || crate::value::js_is_truthy(*args_ptr) == 0) {
            return f64::from_bits(JSValue::undefined().bits());
        }
        return super::native_module_dispatch::missing_provider("crypto", method);
    }
    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
        std::mem::transmute(ptr);
    dispatch(method.as_ptr(), method.len(), args_ptr, args_len)
}

// R-TOP-HOLDS: node's crypto.createHash(algorithm[, options]) is
// `new Hash(algorithm, options)`: validateString(algorithm) (a TypeError
// that describes anything else), options.outputLength read and validated as
// a uint32, the hash object born on Hash.prototype with the options kept as
// its own `_options` (LazyTransform). It calls no program function.
crate::realm_decl! { "node:crypto.createHash", effects = { coerce(arg(0), ShallowInspect); reads(field(arg(1), outputLength)); coerce(field(arg(1), outputLength), ShallowInspect); stores(fresh); returns(fresh("node:crypto.Hash.prototype", fields = {_options: arg(1), allowHalfOpen: prim(bool | undefined)})) } }
pub(crate) unsafe fn create_hash_call(args_ptr: *const f64, args_len: usize) -> f64 {
    stdlib_crypto_call("createHash", args_ptr, args_len)
}

// R-TOP-HOLDS: node's crypto.createHmac(hmac, key[, options]) is
// `new Hmac(hmac, key, options)`: validateString(hmac), options.encoding
// read, the key a string, ArrayBufferView, KeyObject or CryptoKey (a
// TypeError that describes anything else), the object born on
// Hmac.prototype with the options kept as its own `_options` (LazyTransform).
// It calls no program function.
crate::realm_decl! { "node:crypto.createHmac", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); reads(field(arg(2), encoding)); stores(fresh); returns(fresh("node:crypto.Hmac.prototype", fields = {_options: arg(2), allowHalfOpen: prim(bool | undefined)})) } }
pub(crate) unsafe fn create_hmac_call(args_ptr: *const f64, args_len: usize) -> f64 {
    stdlib_crypto_call("createHmac", args_ptr, args_len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exception::catch_js_throw;

    #[test]
    fn random_bytes_go_into_buffers_only() {
        let _guard = crate::gc::global_side_table_test_lock();
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        use crate::buffer::bytes::{Brand, Init, new_bytes};
        let (buffer, _pin) = new_bytes(Brand::Buffer, 8, Init::Zero);
        let number = f64::from_bits(0x4010 << 48 | buffer.to_bits() & crate::value::POINTER_MASK);
        let short = f64::from_bits(JSValue::try_short_string(b"x").unwrap().bits());
        for value in [number, short, 1e300, undefined] {
            assert!(
                catch_js_throw(|| unsafe { random_fill_sync(value, undefined, undefined) })
                    .is_err()
            );
            assert!(
                catch_js_throw(|| unsafe {
                    super::super::native_module_crypto_key_object::key_object_from(value)
                })
                .is_err()
            );
        }
        let bytes = crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes(buffer, scope).map(<[u8]>::to_vec)
        });
        assert_eq!(bytes.ok(), Some(vec![0; 8]));
    }
}
