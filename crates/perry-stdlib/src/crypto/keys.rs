use super::*;

/// `crypto.createSecretKey(key, encoding?)` — produce a key Buffer
/// that jose / jsonwebtoken / etc. can use as an HS* signing key.
///
/// In Node's surface this returns a `KeyObject`, but for the V8-fallback
/// JWT path that's where Perry's JS shim lives. From native Perry the
/// shortest correct value is a `BufferHeader` of the raw key bytes,
/// marked as a `Uint8Array` so that:
///   - jose's `key instanceof Uint8Array` check passes after the native
///     -> V8 marshal turns the BufferHeader into a real `v8::Uint8Array`
///     (`bridge.rs:native_object_to_v8`),
///   - `instanceof KeyObject` is not required for HS* algorithms (jose
///     accepts Uint8Array directly per `getSignVerifyKey`).
///
/// `key` is a string or bytes; any other value throws. `encoding` honors
/// Node/Buffer string decoding semantics (#2954): `hex`/`base64`/`base64url`
/// are lenient (hex stops at the first invalid/incomplete pair, base64 ignores
/// noise), `latin1`/`ascii`/`utf16le`/`ucs2` affect the bytes, and an unknown
/// name throws `TypeError [ERR_UNKNOWN_ENCODING]` — mirroring
/// `Buffer.from(string, encoding)`. It applies to a string key only, and a
/// value that is no string, or an empty one, means utf8.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_create_secret_key(
    key: f64,
    encoding: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    if !is_byte_source(key) {
        perry_runtime::validators::throw_invalid_arg_type(
            "key",
            "an instance of ArrayBuffer, Buffer, TypedArray, or DataView",
            key,
        );
    }
    let bytes = if JSValue::from_bits(key.to_bits()).is_any_string() {
        // Resolved before the key is copied: an unknown name throws.
        let named = name_bytes(encoding).is_some_and(|name| !name.is_empty());
        let tag = encoding_tag_from_arg(named.then_some(encoding)).unwrap_or(EncodingTag::Utf8);
        encoded_argument_bytes(key, Some(tag))
    } else {
        Zeroizing::new(argument_bytes(key))
    };
    crate::crypto::install_at_birth();
    let buf = perry_runtime::JSValue::from_bits(
        perry_runtime::buffer::bytes::from_slice(
            perry_runtime::buffer::bytes::Brand::SecretKey,
            &bytes,
        )
        .to_bits(),
    )
    .as_pointer::<perry_runtime::buffer::BufferHeader>()
    .cast_mut();
    buf
}

/// `crypto.generateKeySync("aes"|"hmac", { length })` -> secret KeyObject.
///
/// Node reports secret keys in bytes; AES requires 128/192/256-bit lengths
/// while HMAC accepts bit lengths and truncates to whole bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_sync(
    alg_ptr: i64,
    options_bits: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let alg = String::from_utf8(name_bytes_from_ptr(alg_ptr))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let aes = match alg.as_str() {
        "aes" => true,
        "hmac" => false,
        _ => return std::ptr::null_mut(),
    };
    drop(alg);
    perry_runtime::validators::validate_object(options_bits, "options");
    let value = object_field_value(options_bits.to_bits(), b"length");
    let length = f64::from_bits(value.bits());
    let bits = if !aes {
        perry_runtime::validators::validate_int32(length, "options.length", 8, i32::MAX)
    } else if value.is_number() && length.fract() == 0.0 {
        length as i32
    } else {
        0
    };
    if aes && !matches!(bits, 128 | 192 | 256) {
        perry_runtime::validators::throw_invalid_arg_value(
            "options.length",
            "must be one of: 128, 192, 256",
            &super::mac::inspected(length),
        );
    }
    let byte_len = (bits / 8) as usize;
    let mut bytes = vec![0u8; byte_len];
    getrandom::fill(&mut bytes).expect("OS RNG");
    crate::crypto::install_at_birth();
    let buf = perry_runtime::JSValue::from_bits(
        perry_runtime::buffer::bytes::from_slice(
            perry_runtime::buffer::bytes::Brand::SecretKey,
            &bytes,
        )
        .to_bits(),
    )
    .as_pointer::<perry_runtime::buffer::BufferHeader>()
    .cast_mut();
    buf
}

/// Calls `callback(err, value)` later on a request object, as node calls the
/// callbacks of its crypto jobs.
pub(super) unsafe fn schedule_node_style_callback2(
    callback_bits: f64,
    err: f64,
    value: f64,
    provider_type: &'static str,
) {
    let raw = callback_bits.to_bits() & 0x0000_FFFF_FFFF_FFFF;
    if !perry_runtime::closure::is_closure_ptr(raw as usize) {
        return;
    }
    perry_runtime::timer::schedule_native_job_callback(raw as i64, &[err, value], provider_type);
}

/// [`schedule_node_style_callback2`] for `generatePrime` and `randomInt`, whose
/// callbacks node calls from JS: `this` is undefined.
pub(super) unsafe fn schedule_plain_callback2(
    callback_bits: f64,
    err: f64,
    value: f64,
    provider_type: &'static str,
) {
    let raw = callback_bits.to_bits() & 0x0000_FFFF_FFFF_FFFF;
    if !perry_runtime::closure::is_closure_ptr(raw as usize) {
        return;
    }
    perry_runtime::timer::schedule_native_callback(raw as i64, &[err, value], provider_type);
}

pub(super) unsafe fn schedule_node_style_callback3(
    callback_bits: f64,
    err: f64,
    a: f64,
    b: f64,
    provider_type: &'static str,
) {
    let raw = callback_bits.to_bits() & 0x0000_FFFF_FFFF_FFFF;
    if !perry_runtime::closure::is_closure_ptr(raw as usize) {
        return;
    }
    perry_runtime::timer::schedule_native_job_callback(raw as i64, &[err, a, b], provider_type);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_async(
    alg_ptr: i64,
    options_bits: f64,
    callback_bits: f64,
) -> f64 {
    let key = js_crypto_generate_key_sync(alg_ptr, options_bits);
    let value = if key.is_null() {
        f64::from_bits(JSValue::undefined().bits())
    } else {
        f64::from_bits(JSValue::pointer(key as *const u8).bits())
    };
    schedule_node_style_callback2(
        callback_bits,
        f64::from_bits(JSValue::null().bits()),
        value,
        "KEYGENREQUEST",
    );
    f64::from_bits(JSValue::undefined().bits())
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_key_pair_async(
    key_type: f64,
    options_bits: f64,
    callback_bits: f64,
) -> f64 {
    // `generateKeyPair(type, callback)`.
    let (options_bits, callback_bits) = if js_is_function(options_bits) {
        (nanbox_undefined(), options_bits)
    } else {
        (options_bits, callback_bits)
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback_bits);
    let generated = super::sign::generate_named_key_pair(key_type, options_bits);
    let null = f64::from_bits(JSValue::null().bits());
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let pair = match generated {
        Ok(pair) => pair,
        Err(error) => {
            let error = error.into_error().value();
            schedule_node_style_callback3(
                callback.get_nanbox_f64(),
                error,
                undefined,
                undefined,
                "KEYPAIRGENREQUEST",
            );
            return undefined;
        }
    };
    if pair.is_null() {
        schedule_node_style_callback3(
            callback.get_nanbox_f64(),
            null,
            undefined,
            undefined,
            "KEYPAIRGENREQUEST",
        );
        return undefined;
    }
    let pair = scope.root_raw_mut_ptr(pair);
    let member = |name: &[u8]| {
        let name = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let value = js_object_get_field_by_name(pair.get_raw_mut_ptr(), name);
        scope.root_nanbox_f64(f64::from_bits(value.bits()))
    };
    let public_key = member(b"publicKey");
    let private_key = member(b"privateKey");
    schedule_node_style_callback3(
        callback.get_nanbox_f64(),
        null,
        public_key.get_nanbox_f64(),
        private_key.get_nanbox_f64(),
        "KEYPAIRGENREQUEST",
    );
    undefined
}
