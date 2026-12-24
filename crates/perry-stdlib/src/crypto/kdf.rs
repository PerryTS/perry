use super::*;

/// PBKDF2-HMAC returning a Buffer. Counterpart of
/// `crypto.pbkdf2Sync(password, salt, iterations, keylen, digest)`.
/// Accepts string or Buffer for both password and salt.
///
/// `digest_ptr` is the NaN-unboxed pointer to the digest-algorithm string
/// (`'sha256'`, `'sha512'`, …). The name must be one Perry implements;
/// anything else (including the empty string) throws node's
/// `TypeError [ERR_CRYPTO_INVALID_DIGEST]` (#1355).
/// A null/sentinel pointer means no digest argument was supplied at all: the
/// async `pbkdf2` callback form still tolerates that and derives with SHA-256.
/// The derivation itself: owned bytes in, owned bytes out, no JS heap.
///
/// Split out of [`js_crypto_pbkdf2_bytes`] so the async entry point can hand
/// exactly this to turnloop's blocking pool (turnloop P4); the sync entry
/// point calls it on the caller's thread. Everything that reads or
/// allocates a JS value stays on the callers' side of this line.
pub(super) fn pbkdf2_derive(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    keylen: usize,
    digest: &str,
) -> Zeroizing<Vec<u8>> {
    use pbkdf2::pbkdf2_hmac;
    use sha2::{Sha224, Sha384};
    let mut out = Zeroizing::new(vec![0u8; keylen]);
    match digest {
        "md5" => pbkdf2_hmac::<Md5>(password, salt, iterations, &mut out),
        "sha1" => pbkdf2_hmac::<Sha1>(password, salt, iterations, &mut out),
        "sha224" => pbkdf2_hmac::<Sha224>(password, salt, iterations, &mut out),
        "sha384" => pbkdf2_hmac::<Sha384>(password, salt, iterations, &mut out),
        "sha512" => pbkdf2_hmac::<Sha512>(password, salt, iterations, &mut out),
        // After the `replace('-', "")` normalization, "sha512-256" comes
        // through as "sha512256".
        "sha512256" => pbkdf2_hmac::<Sha512_256>(password, salt, iterations, &mut out),
        // "sha256", and no digest argument at all (the async callback form's
        // tolerated case, see `kdf_digest_name`).
        _ => pbkdf2_hmac::<Sha256>(password, salt, iterations, &mut out),
    }
    out
}

/// The digests Perry derives keys with, under the spellings node accepts, all
/// in lower case. node's remaining set (sha3-*, shake*, blake2*, ripemd160,
/// sha512-224, …) is `None`, so that no caller gets another digest.
pub(super) fn digest_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "md5" | "rsa-md5" | "ssl3-md5" => "md5",
        "sha1" | "sha-1" | "rsa-sha1" | "rsa-sha1-2" | "ssl3-sha1" => "sha1",
        "sha224" | "sha-224" | "sha2-224" | "rsa-sha224" => "sha224",
        "sha256" | "sha-256" | "sha2-256" | "rsa-sha256" => "sha256",
        "sha384" | "sha-384" | "sha2-384" | "rsa-sha384" => "sha384",
        "sha512" | "sha-512" | "sha2-512" | "rsa-sha512" => "sha512",
        "sha512-256" | "sha2-512/256" | "sha-512/256" | "rsa-sha512/256" => "sha512256",
        _ => return None,
    })
}

/// Normalize and validate the digest-name argument. `undefined` (no argument
/// passed at all) selects SHA-256 for the async callback form, which node
/// itself rejects.
///
/// OpenSSL registers a fixed set of spellings per digest and node accepts
/// exactly those, case-insensitively. Stripping every hyphen instead (the
/// first version of this check) accepted names node rejects — `m-d5` became
/// `md5`, `sha-512-256` became `sha512256` — so match the registered
/// spellings. A name Perry does not implement throws node's
/// `TypeError [ERR_CRYPTO_INVALID_DIGEST]` instead of deriving a SHA-256 key
/// the caller never asked for; the message names the value as the caller wrote
/// it, like `createHmac` does.
unsafe fn kdf_digest_name(digest: f64) -> String {
    let Some(raw) = name_bytes(digest) else {
        return String::new();
    };
    let raw = String::from_utf8_lossy(&raw).to_string();
    match digest_name(&raw.to_ascii_lowercase()) {
        Some(name) => name.to_string(),
        None => perry_runtime::fs::validate::throw_type_error_with_code(
            &format!("Invalid digest: {raw}"),
            "ERR_CRYPTO_INVALID_DIGEST",
        ),
    }
}

/// node's checks of the arguments after the digest. They copy nothing, so a
/// throw leaves no password behind.
unsafe fn pbkdf2_lengths(password: f64, salt: f64, iterations: f64, keylen: f64) -> (u32, usize) {
    use perry_runtime::validators::validate_int32;
    check_bytes_argument(password, "password");
    check_bytes_argument(salt, "salt");
    let iterations = validate_int32(iterations, "iterations", 1, i32::MAX);
    let keylen = validate_int32(keylen, "keylen", 0, i32::MAX);
    (iterations as u32, keylen as usize)
}

/// # Safety
/// The arguments must be live NaN-boxed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_pbkdf2_bytes(
    password: f64,
    salt: f64,
    iterations: f64,
    keylen: f64,
    digest: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    perry_runtime::validators::validate_string(digest, "digest");
    let (iterations, keylen) = pbkdf2_lengths(password, salt, iterations, keylen);
    let digest = kdf_digest_name(digest);
    let password = Zeroizing::new(argument_bytes(password));
    let salt = argument_bytes(salt);
    let out = pbkdf2_derive(&password, &salt, iterations, keylen, &digest);
    alloc_buffer_from_slice(&out)
}

/// # Safety
/// The arguments must be live NaN-boxed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_pbkdf2_async_alg(
    password: f64,
    salt: f64,
    iterations: f64,
    keylen: f64,
    digest: f64,
    callback_bits: f64,
) -> f64 {
    // turnloop P4: the derivation runs on turnloop's shared blocking pool,
    // which is where Node runs it (libuv's threadpool). Perry derived inline on
    // the thread that owns the JS heap and deferred only the callback, so
    // `crypto.pbkdf2(..., 2_000_000, ...)` froze every timer, socket and
    // immediate for a second or more while still looking asynchronous from JS.
    //
    // Reading the arguments and allocating the result Buffer stay on this
    // thread; only the owned bytes cross.
    if !JSValue::from_bits(digest.to_bits()).is_undefined() {
        perry_runtime::validators::validate_string(digest, "digest");
    }
    let (iterations, keylen) = pbkdf2_lengths(password, salt, iterations, keylen);
    let digest = kdf_digest_name(digest);
    let password = Zeroizing::new(argument_bytes(password));
    let salt = argument_bytes(salt);
    submit_with_callback(
        callback_bits,
        move || pbkdf2_derive(&password, &salt, iterations, keylen, &digest),
        |delivery, callback| unsafe {
            deliver_kdf_callback(delivery, callback, "PBKDF2REQUEST");
        },
    );
    f64::from_bits(JSValue::undefined().bits())
}

/// Runs `work` on the pool, then `deliver` with `callback` on this thread, in
/// the async context of this call.
pub(super) fn submit_with_callback<T: Send + 'static>(
    callback: f64,
    work: impl FnOnce() -> T + Send + 'static,
    deliver: impl FnOnce(perry_runtime::turnloop_pool::Delivery<T>, f64) + 'static,
) {
    // Park both the callback and its GC-owned submission snapshot in the
    // job roots; owner-thread delivery receives their rewritten values.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let snapshot = perry_runtime::async_hook_slots::async_local_storage_static_snapshot_value();
    perry_runtime::turnloop_pool::submit_or_run_inline_rooted(
        vec![callback.get_nanbox_f64().to_bits(), snapshot.to_bits()],
        work,
        move |delivery, roots| {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let callback = scope.root_nanbox_f64(f64::from_bits(roots[0]));
            let snapshot = perry_runtime::value::js_nanbox_get_pointer(f64::from_bits(roots[1]))
                as *const perry_runtime::closure::ClosureHeader;
            perry_runtime::async_hook_slots::run_with_context_snapshot(snapshot, || {
                deliver(delivery, callback.get_nanbox_f64());
                f64::from_bits(JSValue::undefined().bits())
            });
        },
    );
}

/// Settle one pool-derived key: allocate its Buffer on this thread and hand it
/// to the Node-style `(err, derivedKey)` callback.
///
/// A cancelled or failed job still calls the callback, with an Error — leaving
/// it uncalled is the one outcome a caller cannot recover from (turnloop
/// DESIGN D4).
unsafe fn deliver_kdf_callback(
    delivery: perry_runtime::turnloop_pool::Delivery<Zeroizing<Vec<u8>>>,
    callback_bits: f64,
    provider_type: &'static str,
) {
    use perry_runtime::turnloop_pool::Delivery;
    let null = f64::from_bits(JSValue::null().bits());
    let undefined = f64::from_bits(JSValue::undefined().bits());
    match delivery {
        Delivery::Done(out) => {
            let buf = alloc_buffer_from_slice(&out);
            let value = if buf.is_null() {
                undefined
            } else {
                f64::from_bits(JSValue::pointer(buf as *const u8).bits())
            };
            schedule_node_style_callback2(callback_bits, null, value, provider_type);
        }
        Delivery::Cancelled | Delivery::Failed(_) => {
            const MESSAGE: &str = "key derivation failed";
            const CODE: &str = "ERR_CRYPTO_OPERATION_FAILED";
            let error = perry_runtime::error::js_error_value_with_code(
                MESSAGE.as_ptr(),
                MESSAGE.len(),
                CODE.as_ptr(),
                CODE.len(),
                0,
            );
            schedule_node_style_callback2(callback_bits, error, undefined, provider_type);
        }
    }
}

/// node's checks of `hkdf`'s inputs. Only `ikm` may be a key, and a secret one.
unsafe fn check_hkdf_inputs(ikm: f64, salt: f64, info: f64) {
    use perry_runtime::validators::{is_key, throw_invalid_arg_type};
    const BYTES: &str = "ArrayBuffer, TypedArray, DataView, or Buffer";
    let ikm_addr = perry_runtime::js_nanbox_get_pointer(ikm) as usize;
    if perry_runtime::string::asymmetric_key_meta(ikm).is_some() {
        perry_runtime::validators::js_runtime_validate_crypto_key_arg(ikm, b"ikm".as_ptr(), 3);
    } else if !is_byte_source(ikm) || perry_runtime::buffer::crypto_key_meta(ikm_addr).is_some() {
        let expected = format!("of type string or an instance of SecretKeyObject, {BYTES}");
        throw_invalid_arg_type("ikm", &expected, ikm);
    }
    for (value, name) in [(salt, "salt"), (info, "info")] {
        if !is_byte_source(value) || is_key(value) {
            let expected = format!("of type string or an instance of {BYTES}");
            throw_invalid_arg_type(name, &expected, value);
        }
    }
}

/// node's checks of `hkdf`, then the derived key. `None` for a length of 0,
/// which the derivation refuses.
unsafe fn hkdf_checked(
    digest: f64,
    ikm: f64,
    salt: f64,
    info: f64,
    keylen: f64,
    callback: Option<f64>,
) -> Option<Zeroizing<Vec<u8>>> {
    use perry_runtime::validators;
    const MAX_SAFE_INTEGER: f64 = 9007199254740991.0;
    validators::validate_string(digest, "digest");
    check_hkdf_inputs(ikm, salt, info);
    let keylen = validators::validate_integer(keylen, "length", 0.0, MAX_SAFE_INTEGER) as usize;
    if let Some(callback) = callback {
        validators::validate_function(callback, "callback");
    }
    let digest = kdf_digest_name(digest);
    let digest_len = match digest.as_str() {
        "md5" => 16,
        "sha1" => 20,
        "sha224" => 28,
        "sha384" => 48,
        "sha512" => 64,
        _ => 32,
    };
    // RFC 5869: at most 255 blocks.
    if keylen > 255 * digest_len {
        perry_runtime::fs::validate::throw_range_error_named(
            "Invalid key length",
            "ERR_CRYPTO_INVALID_KEYLEN",
        );
    }
    if keylen == 0 {
        return None;
    }
    let ikm = Zeroizing::new(argument_bytes(ikm));
    let salt = argument_bytes(salt);
    let info = argument_bytes(info);
    let mut out = Zeroizing::new(vec![0u8; keylen]);
    let expanded = match digest.as_str() {
        "md5" => Hkdf::<Md5>::new(Some(&salt), &ikm).expand(&info, &mut out),
        "sha1" => Hkdf::<Sha1>::new(Some(&salt), &ikm).expand(&info, &mut out),
        "sha224" => Hkdf::<Sha224>::new(Some(&salt), &ikm).expand(&info, &mut out),
        "sha384" => Hkdf::<Sha384>::new(Some(&salt), &ikm).expand(&info, &mut out),
        "sha512" => Hkdf::<Sha512>::new(Some(&salt), &ikm).expand(&info, &mut out),
        "sha512256" => Hkdf::<Sha512_256>::new(Some(&salt), &ikm).expand(&info, &mut out),
        _ => Hkdf::<Sha256>::new(Some(&salt), &ikm).expand(&info, &mut out),
    };
    expanded.ok().map(|()| out)
}

fn hkdf_failure() -> *mut StringHeader {
    let message = "HKDF derivation failed";
    js_string_from_bytes(message.as_ptr(), message.len() as u32)
}

/// Node-compatible `crypto.hkdfSync(digest, ikm, salt, info, keylen)`.
/// Returns bytes as a Buffer.
///
/// # Safety
/// The arguments must be live NaN-boxed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_hkdf_bytes_alg(
    digest: f64,
    ikm: f64,
    salt: f64,
    info: f64,
    keylen: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    match hkdf_checked(digest, ikm, salt, info, keylen, None) {
        Some(out) => alloc_buffer_from_slice(&out),
        None => perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(
            hkdf_failure(),
        )),
    }
}

/// `crypto.hkdf(digest, ikm, salt, info, keylen, callback)`. Bad arguments
/// throw; only a failed derivation reaches the callback as an error.
///
/// # Safety
/// The arguments must be live NaN-boxed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_hkdf_async_alg(
    digest: f64,
    ikm: f64,
    salt: f64,
    info: f64,
    keylen: f64,
    callback_bits: f64,
) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback_bits);
    let (error, value) = match hkdf_checked(digest, ikm, salt, info, keylen, Some(callback_bits)) {
        Some(out) => {
            let buf = alloc_buffer_from_slice(&out);
            let value = f64::from_bits(JSValue::pointer(buf as *const u8).bits());
            (f64::from_bits(JSValue::null().bits()), value)
        }
        None => {
            let error = perry_runtime::error::js_error_new_with_message(hkdf_failure());
            let error = f64::from_bits(JSValue::pointer(error as *const u8).bits());
            (error, undefined)
        }
    };
    schedule_node_style_callback2(callback.get_nanbox_f64(), error, value, "DERIVEBITSREQUEST");
    undefined
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_scrypt_async(
    password_ptr: i64,
    salt_ptr: i64,
    keylen: f64,
    options_bits: f64,
    callback_bits: f64,
) -> f64 {
    // turnloop P4: same move as `pbkdf2` above, and scrypt is the more
    // expensive of the two — it is memory-hard by construction. Argument
    // validation (which throws) and the result Buffer stay on this thread.
    let password = secret_bytes_from_ptr(password_ptr);
    let salt = utf8_bytes_from_ptr(salt_ptr);
    let keylen_value = JSValue::from_bits(keylen.to_bits());
    let klen = scrypt_numeric_value(keylen_value, "keylen", i32::MAX as u64) as usize;
    let (n, r, p, maxmem) = read_scrypt_options(options_bits);
    let params = checked_scrypt_params(n, r, p, maxmem)
        .unwrap_or_else(|error| throw_scrypt_param_error(error));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback_bits);
    let snapshot = perry_runtime::async_hook_slots::async_local_storage_static_snapshot_value();
    perry_runtime::turnloop_pool::submit_or_run_inline_rooted(
        vec![callback.get_nanbox_f64().to_bits(), snapshot.to_bits()],
        move || {
            if klen == 0 {
                return Zeroizing::default();
            }
            let mut out = Zeroizing::new(vec![0u8; klen]);
            match scrypt::scrypt(&password, &salt, &params, &mut out) {
                Ok(()) => out,
                // The parameters were already validated above, so this cannot
                // be a parameter error; report it as a failed derivation
                // rather than throwing from a pool thread.
                Err(_) => Zeroizing::default(),
            }
        },
        move |delivery, roots| {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let callback = scope.root_nanbox_f64(f64::from_bits(roots[0]));
            let snapshot = perry_runtime::value::js_nanbox_get_pointer(f64::from_bits(roots[1]))
                as *const perry_runtime::closure::ClosureHeader;
            perry_runtime::async_hook_slots::run_with_context_snapshot(snapshot, || {
                deliver_kdf_callback(delivery, callback.get_nanbox_f64(), "SCRYPTREQUEST");
                f64::from_bits(JSValue::undefined().bits())
            });
        },
    );
    f64::from_bits(JSValue::undefined().bits())
}

struct NodeArgon2Params {
    message: Zeroizing<Vec<u8>>,
    nonce: Vec<u8>,
    secret: Zeroizing<Vec<u8>>,
    associated_data: Vec<u8>,
    parallelism: u32,
    tag_length: usize,
    memory: u32,
    passes: u32,
}

fn argon2_invalid_algorithm(algorithm: &str) -> ! {
    let message = format!(
        "The argument 'algorithm' must be one of: 'argon2d', 'argon2i', 'argon2id'. Received '{}'",
        algorithm
    );
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
}

fn argon2_range_error(name: &str, min: u64, max: u64, received: u64) -> ! {
    let message = format!(
        "The value of \"parameters.{name}\" is out of range. It must be >= {min} && <= {max}. Received {received}"
    );
    perry_runtime::fs::validate::throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
}

unsafe fn argon2_type_error(name: &str, value: JSValue) -> ! {
    throw_not_bytes(f64::from_bits(value.bits()), &format!("parameters.{name}"))
}

unsafe fn argon2_value_bytes(bits: u64) -> Option<Vec<u8>> {
    if let Some(text) = js_string_bytes(bits).map(Zeroizing::new) {
        return Some(decode_string_bytes_with_tag(&text, EncodingTag::Utf8));
    }
    let addr = if (bits >> 48) >= 0x7FF8 {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        bits as usize
    };
    if addr < 0x1000 {
        return None;
    }
    if perry_runtime::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return perry_runtime::buffer::bytes::no_gc(|scope| {
            let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
            perry_runtime::buffer::bytes::bytes(value, scope)
                .ok()
                .map(<[u8]>::to_vec)
        });
    }
    if perry_runtime::buffer::is_registered_buffer(addr) {
        return Some(bytes_from_ptr(addr as i64));
    }
    None
}

unsafe fn argon2_bytes_field(params_bits: u64, name: &[u8], display_name: &str) -> Vec<u8> {
    let value = object_field_value(params_bits, name);
    argon2_value_bytes(value.bits()).unwrap_or_else(|| argon2_type_error(display_name, value))
}

unsafe fn argon2_optional_bytes_field(
    params_bits: u64,
    name: &[u8],
    display_name: &str,
) -> Vec<u8> {
    let object = JSValue::from_bits(params_bits).as_pointer::<ObjectHeader>();
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = js_object_get_field_by_name(object, key);
    // Only undefined omits an optional input.
    if value.is_undefined() {
        return Vec::new();
    }
    argon2_value_bytes(value.bits()).unwrap_or_else(|| argon2_type_error(display_name, value))
}

unsafe fn argon2_u32_field(
    params_bits: u64,
    name: &[u8],
    display_name: &str,
    min: u64,
    max: u64,
) -> u32 {
    let value = f64::from_bits(object_field_value(params_bits, name).bits());
    let name = format!("parameters.{display_name}");
    perry_runtime::validators::validate_integer(value, &name, min as f64, max as f64) as u32
}

unsafe fn parse_node_argon2_params(params_bits: f64) -> NodeArgon2Params {
    let bits = params_bits.to_bits();
    let message = Zeroizing::new(argon2_bytes_field(bits, b"message", "message"));
    let nonce = argon2_bytes_field(bits, b"nonce", "nonce");
    if nonce.len() < 8 {
        argon2_range_error("nonce.byteLength", 8, u32::MAX as u64, nonce.len() as u64);
    }
    let parallelism = argon2_u32_field(bits, b"parallelism", "parallelism", 1, 0xFF_FFFF);
    let memory_min = (parallelism as u64).saturating_mul(8).max(8);
    let memory = argon2_u32_field(bits, b"memory", "memory", memory_min, u32::MAX as u64);
    let passes = argon2_u32_field(bits, b"passes", "passes", 1, u32::MAX as u64);
    let tag_length = argon2_u32_field(bits, b"tagLength", "tagLength", 4, u32::MAX as u64) as usize;

    let secret = Zeroizing::new(argon2_optional_bytes_field(bits, b"secret", "secret"));
    if secret.len() > u32::MAX as usize {
        argon2_range_error("secret.byteLength", 0, u32::MAX as u64, secret.len() as u64);
    }
    let associated_data = argon2_optional_bytes_field(bits, b"associatedData", "associatedData");

    NodeArgon2Params {
        message,
        nonce,
        secret,
        associated_data,
        parallelism,
        tag_length,
        memory,
        passes,
    }
}

/// Read and validate the arguments, and return everything the derivation needs
/// as owned data. Validation throws, so it stays on the calling thread; the
/// derivation itself is [`node_argon2_derive`] and may run anywhere.
unsafe fn node_argon2_plan(
    algorithm_ptr: i64,
    params_bits: f64,
) -> (argon2::Algorithm, argon2::Params, NodeArgon2Params) {
    use argon2::{Algorithm, AssociatedData, Params, ParamsBuilder};

    let algorithm = String::from_utf8_lossy(&name_argument(algorithm_ptr, "algorithm")).to_string();
    let algorithm_kind = match algorithm.as_str() {
        "argon2d" => Algorithm::Argon2d,
        "argon2i" => Algorithm::Argon2i,
        "argon2id" => Algorithm::Argon2id,
        _ => argon2_invalid_algorithm(&algorithm),
    };

    let params = parse_node_argon2_params(params_bits);
    let data = AssociatedData::new(&params.associated_data).unwrap_or_else(|_| {
        argon2_range_error(
            "associatedData.byteLength",
            0,
            Params::MAX_DATA_LEN as u64,
            params.associated_data.len() as u64,
        )
    });
    let argon_params = ParamsBuilder::new()
        .m_cost(params.memory)
        .t_cost(params.passes)
        .p_cost(params.parallelism)
        .output_len(params.tag_length)
        .data(data)
        .build()
        .unwrap_or_else(|_| {
            argon2_range_error(
                "memory",
                (params.parallelism as u64).saturating_mul(8).max(8),
                u32::MAX as u64,
                params.memory as u64,
            )
        });
    (algorithm_kind, argon_params, params)
}

/// The derivation itself: owned data in, owned bytes out, no JS heap. An empty
/// result is Node's "the derivation failed", which the callers turn into an
/// empty Buffer exactly as before.
fn node_argon2_derive(
    algorithm: argon2::Algorithm,
    argon_params: argon2::Params,
    params: &NodeArgon2Params,
) -> Zeroizing<Vec<u8>> {
    // Borrow the owned secret only while deriving, on whichever thread runs
    // this job. Neither a leaked secret nor a JS heap pointer crosses threads.
    let argon = argon2::Argon2::new_with_secret(
        &params.secret,
        algorithm,
        argon2::Version::V0x13,
        argon_params,
    )
    .expect("secret length was validated on the calling thread");
    let mut out = Zeroizing::new(vec![0u8; params.tag_length]);
    if argon
        .hash_password_into(&params.message, &params.nonce, &mut out)
        .is_err()
    {
        return Zeroizing::default();
    }
    out
}

unsafe fn node_argon2_key(
    algorithm_ptr: i64,
    params_bits: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let (algorithm, argon_params, params) = node_argon2_plan(algorithm_ptr, params_bits);
    alloc_buffer_from_slice(&node_argon2_derive(algorithm, argon_params, &params))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_argon2_sync(
    algorithm_ptr: i64,
    params_bits: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    node_argon2_key(algorithm_ptr, params_bits)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_argon2_async(
    algorithm_ptr: i64,
    params_bits: f64,
    callback_bits: f64,
) -> f64 {
    // turnloop P4: argon2 is memory-hard by design, so it is the most expensive
    // thing in this file to run on the thread that owns the JS heap. Argument
    // validation throws and stays here; the derivation goes to the pool.
    let (algorithm, argon_params, params) = node_argon2_plan(algorithm_ptr, params_bits);
    perry_runtime::turnloop_pool::submit_or_run_inline_rooted(
        vec![callback_bits.to_bits()],
        move || node_argon2_derive(algorithm, argon_params, &params),
        move |delivery, roots| {
            let callback = roots
                .first()
                .map(|bits| f64::from_bits(*bits))
                .unwrap_or(0.0);
            deliver_kdf_callback(delivery, callback, "ARGON2REQUEST");
        },
    );
    f64::from_bits(JSValue::undefined().bits())
}

/// Constant-time equality for equal-length byte inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_timing_safe_equal(a_bits: f64, b_bits: f64) -> f64 {
    let a = validate_timing_safe_equal_buffer_source(a_bits, "buf1");
    let b = validate_timing_safe_equal_buffer_source(b_bits, "buf2");
    if a.len() != b.len() {
        perry_runtime::fs::validate::throw_range_error_named(
            "Input buffers must have the same byte length",
            "ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH",
        );
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    f64::from_bits(JSValue::bool(diff == 0).bits())
}

unsafe fn validate_timing_safe_equal_buffer_source(value: f64, arg_name: &str) -> Vec<u8> {
    let addr = {
        let bits = value.to_bits();
        if (bits >> 48) >= 0x7FF8 {
            (bits & 0x0000_FFFF_FFFF_FFFF) as usize
        } else {
            bits as usize
        }
    };
    let is_key = perry_runtime::validators::is_key(value);
    if let Some(bytes) = perry_runtime::buffer::bytes::no_gc(|scope| {
        let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
        perry_runtime::buffer::bytes::bytes(value, scope)
            .ok()
            .filter(|_| !is_key)
            .map(<[u8]>::to_vec)
    }) {
        return bytes;
    }
    let message = format!(
        "The \"{}\" argument must be an instance of ArrayBuffer, Buffer, TypedArray, or DataView.",
        arg_name
    );
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

/// Only names `new_hash_state_or_throw` accepts, in node's sorted order.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_get_hashes() -> *mut perry_runtime::array::ArrayHeader {
    string_array(&[
        "RSA-MD5",
        "RSA-RIPEMD160",
        "RSA-SHA1",
        "RSA-SHA224",
        "RSA-SHA256",
        "RSA-SHA384",
        "RSA-SHA512",
        "md5",
        "ripemd160",
        "sha1",
        "sha224",
        "sha256",
        "sha384",
        "sha512",
        "sha512-256",
        "shake128",
        "shake256",
    ])
}

/// Exactly the names `CipherKind::parse` accepts, in node's sorted order.
pub(super) const CIPHER_NAMES: &[&str] = &[
    "aes-128-cbc",
    "aes-128-ecb",
    "aes-128-gcm",
    "aes-128-wrap",
    "aes-192-cbc",
    "aes-192-ecb",
    "aes-192-gcm",
    "aes-192-wrap",
    "aes-256-cbc",
    "aes-256-ecb",
    "aes-256-gcm",
    "aes-256-wrap",
    "aes128",
    "aes128-wrap",
    "aes192",
    "aes192-wrap",
    "aes256",
    "aes256-wrap",
    "chacha20-poly1305",
    "id-aes128-gcm",
    "id-aes128-wrap",
    "id-aes192-gcm",
    "id-aes192-wrap",
    "id-aes256-gcm",
    "id-aes256-wrap",
];

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_get_ciphers() -> *mut perry_runtime::array::ArrayHeader {
    string_array(CIPHER_NAMES)
}

pub(super) struct CipherInfo {
    name: &'static str,
    nid: f64,
    /// `None` for a stream cipher: node reports `blockSize: undefined`.
    block_size: Option<f64>,
    iv_len: Option<f64>,
    key_len: f64,
    mode: &'static str,
}

pub(super) fn cipher_info_for_name(name: &str) -> Option<CipherInfo> {
    match name.to_ascii_lowercase().as_str() {
        "aes-128-cbc" | "aes128" => Some(CipherInfo {
            name: "aes-128-cbc",
            nid: 419.0,
            block_size: Some(16.0),
            iv_len: Some(16.0),
            key_len: 16.0,
            mode: "cbc",
        }),
        "aes-192-cbc" | "aes192" => Some(CipherInfo {
            name: "aes-192-cbc",
            nid: 423.0,
            block_size: Some(16.0),
            iv_len: Some(16.0),
            key_len: 24.0,
            mode: "cbc",
        }),
        "aes-256-cbc" | "aes256" => Some(CipherInfo {
            name: "aes-256-cbc",
            nid: 427.0,
            block_size: Some(16.0),
            iv_len: Some(16.0),
            key_len: 32.0,
            mode: "cbc",
        }),
        "aes-128-ecb" => Some(CipherInfo {
            name: "aes-128-ecb",
            nid: 418.0,
            block_size: Some(16.0),
            iv_len: None,
            key_len: 16.0,
            mode: "ecb",
        }),
        "aes-192-ecb" => Some(CipherInfo {
            name: "aes-192-ecb",
            nid: 422.0,
            block_size: Some(16.0),
            iv_len: None,
            key_len: 24.0,
            mode: "ecb",
        }),
        "aes-256-ecb" => Some(CipherInfo {
            name: "aes-256-ecb",
            nid: 426.0,
            block_size: Some(16.0),
            iv_len: None,
            key_len: 32.0,
            mode: "ecb",
        }),
        "id-aes128-wrap" | "aes128-wrap" | "aes-128-wrap" => Some(CipherInfo {
            name: "id-aes128-wrap",
            nid: 788.0,
            block_size: Some(8.0),
            iv_len: Some(8.0),
            key_len: 16.0,
            mode: "wrap",
        }),
        "id-aes192-wrap" | "aes192-wrap" | "aes-192-wrap" => Some(CipherInfo {
            name: "id-aes192-wrap",
            nid: 789.0,
            block_size: Some(8.0),
            iv_len: Some(8.0),
            key_len: 24.0,
            mode: "wrap",
        }),
        "id-aes256-wrap" | "aes256-wrap" | "aes-256-wrap" => Some(CipherInfo {
            name: "id-aes256-wrap",
            nid: 790.0,
            block_size: Some(8.0),
            iv_len: Some(8.0),
            key_len: 32.0,
            mode: "wrap",
        }),
        "aes-128-gcm" | "id-aes128-gcm" => Some(CipherInfo {
            name: "id-aes128-gcm",
            nid: 895.0,
            block_size: Some(1.0),
            iv_len: Some(12.0),
            key_len: 16.0,
            mode: "gcm",
        }),
        "aes-192-gcm" | "id-aes192-gcm" => Some(CipherInfo {
            name: "id-aes192-gcm",
            nid: 898.0,
            block_size: Some(1.0),
            iv_len: Some(12.0),
            key_len: 24.0,
            mode: "gcm",
        }),
        "aes-256-gcm" | "id-aes256-gcm" => Some(CipherInfo {
            name: "id-aes256-gcm",
            nid: 901.0,
            block_size: Some(1.0),
            iv_len: Some(12.0),
            key_len: 32.0,
            mode: "gcm",
        }),
        "chacha20-poly1305" => Some(CipherInfo {
            name: "chacha20-poly1305",
            nid: 1018.0,
            block_size: None,
            iv_len: Some(12.0),
            key_len: 32.0,
            mode: "stream",
        }),
        _ => None,
    }
}

pub(super) fn cipher_info_for_nid(nid: i32) -> Option<CipherInfo> {
    match nid {
        419 => cipher_info_for_name("aes-128-cbc"),
        418 => cipher_info_for_name("aes-128-ecb"),
        423 => cipher_info_for_name("aes-192-cbc"),
        422 => cipher_info_for_name("aes-192-ecb"),
        427 => cipher_info_for_name("aes-256-cbc"),
        426 => cipher_info_for_name("aes-256-ecb"),
        788 => cipher_info_for_name("id-aes128-wrap"),
        789 => cipher_info_for_name("id-aes192-wrap"),
        790 => cipher_info_for_name("id-aes256-wrap"),
        895 => cipher_info_for_name("aes-128-gcm"),
        898 => cipher_info_for_name("aes-192-gcm"),
        901 => cipher_info_for_name("aes-256-gcm"),
        1018 => cipher_info_for_name("chacha20-poly1305"),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_get_cipher_info(alg_bits: f64, options_bits: f64) -> f64 {
    let info = if let Some(name) = string_from_jsvalue(alg_bits.to_bits()) {
        cipher_info_for_name(&name)
    } else if alg_bits.is_finite() {
        cipher_info_for_nid(alg_bits as i32)
    } else {
        None
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options_bits);
    let key_length = uint32_option(options.get_nanbox_f64(), b"keyLength", "options.keyLength");
    let iv_length = uint32_option(options.get_nanbox_f64(), b"ivLength", "options.ivLength");
    let Some(info) = info else {
        return f64::from_bits(JSValue::undefined().bits());
    };

    if key_length.is_some_and(|length| length as f64 != info.key_len as f64) {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let mut iv_len = info.iv_len;
    if let Some(requested) = iv_length {
        if info.mode == "gcm" && requested > 0 {
            iv_len = Some(requested as f64);
        } else if Some(requested as f64) != info.iv_len {
            return f64::from_bits(JSValue::undefined().bits());
        }
    }

    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 6));
    set_object_string_field(obj.get_raw_mut_ptr(), b"name", info.name);
    set_object_value_field(obj.get_raw_mut_ptr(), b"nid", info.nid);
    set_object_value_field(
        obj.get_raw_mut_ptr(),
        b"blockSize",
        info.block_size
            .unwrap_or(f64::from_bits(JSValue::undefined().bits())),
    );
    if let Some(iv_len) = iv_len {
        set_object_value_field(obj.get_raw_mut_ptr(), b"ivLength", iv_len);
    }
    set_object_value_field(obj.get_raw_mut_ptr(), b"keyLength", info.key_len);
    set_object_string_field(obj.get_raw_mut_ptr(), b"mode", info.mode);
    f64::from_bits(JSValue::pointer(obj.get_raw_mut_ptr::<u8>()).bits())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_get_curves() -> *mut perry_runtime::array::ArrayHeader {
    string_array(&["prime256v1", "secp256k1", "secp384r1", "secp521r1"])
}

/// `crypto.secureHeapUsed()` — Perry does not use OpenSSL's secure heap,
/// so mirror Node's default process state without `--secure-heap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_secure_heap_used() -> *mut ObjectHeader {
    let obj = js_object_alloc(0, 4);
    if obj.is_null() {
        return std::ptr::null_mut();
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    set_object_value_field(obj.get_raw_mut_ptr(), b"total", 0.0);
    set_object_value_field(obj.get_raw_mut_ptr(), b"used", 0.0);
    set_object_value_field(obj.get_raw_mut_ptr(), b"utilization", f64::NAN);
    set_object_value_field(obj.get_raw_mut_ptr(), b"min", 2.0);
    obj.get_raw_mut_ptr()
}

// Type aliases for AES-256-CBC
pub(super) type Aes256CbcEnc = Encryptor<Aes256>;
pub(super) type Aes256CbcDec = Decryptor<Aes256>;

/// AES-256-CBC encryption
/// crypto.createCipheriv('aes-256-cbc', key, iv) -> string (base64)
///
/// # Safety
/// All pointers must be valid StringHeader pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_aes256_encrypt(
    data_ptr: *const StringHeader,
    key_ptr: *const StringHeader,
    iv_ptr: *const StringHeader,
) -> *mut StringHeader {
    let data = match string_from_header(data_ptr) {
        Some(d) => d,
        None => return std::ptr::null_mut(),
    };

    let key = match string_from_header(key_ptr) {
        Some(k) => Zeroizing::new(k),
        None => return std::ptr::null_mut(),
    };

    let iv = match string_from_header(iv_ptr) {
        Some(i) => i,
        None => return std::ptr::null_mut(),
    };

    // Key must be 32 bytes for AES-256
    if key.len() != 32 {
        return std::ptr::null_mut();
    }

    // IV must be 16 bytes
    if iv.len() != 16 {
        return std::ptr::null_mut();
    }

    // Create encryptor
    let cipher = Aes256CbcEnc::new_from_slices(&key, &iv);
    let cipher = match cipher {
        Ok(c) => c,
        Err(_) => return std::ptr::null_mut(),
    };

    // Calculate padded buffer size (next multiple of 16)
    let block_size = 16;
    let padded_len = ((data.len() / block_size) + 1) * block_size;
    let mut buf = vec![0u8; padded_len];
    buf[..data.len()].copy_from_slice(&data);

    // Encrypt with PKCS7 padding
    let ciphertext = match cipher.encrypt_padded::<Pkcs7>(&mut buf, data.len()) {
        Ok(ct) => ct,
        Err(_) => return std::ptr::null_mut(),
    };
    let b64 = perry_base64::engine::general_purpose::STANDARD.encode(ciphertext);

    js_string_from_bytes(b64.as_ptr(), b64.len() as u32)
}

/// AES-256-CBC decryption
/// crypto.createDecipheriv('aes-256-cbc', key, iv) -> string
///
/// # Safety
/// All pointers must be valid StringHeader pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_aes256_decrypt(
    data_ptr: *const StringHeader, // base64 encoded ciphertext
    key_ptr: *const StringHeader,
    iv_ptr: *const StringHeader,
) -> *mut StringHeader {
    let data_b64 = match string_from_header(data_ptr) {
        Some(d) => d,
        None => return std::ptr::null_mut(),
    };

    let key = match string_from_header(key_ptr) {
        Some(k) => Zeroizing::new(k),
        None => return std::ptr::null_mut(),
    };

    let iv = match string_from_header(iv_ptr) {
        Some(i) => i,
        None => return std::ptr::null_mut(),
    };

    // Key must be 32 bytes for AES-256
    if key.len() != 32 {
        return std::ptr::null_mut();
    }

    // IV must be 16 bytes
    if iv.len() != 16 {
        return std::ptr::null_mut();
    }

    // Decode base64 ciphertext
    let mut ciphertext = match perry_base64::engine::general_purpose::STANDARD.decode(&data_b64) {
        Ok(c) => c,
        Err(_) => return std::ptr::null_mut(),
    };

    // Create decryptor
    let cipher = Aes256CbcDec::new_from_slices(&key, &iv);
    let cipher = match cipher {
        Ok(c) => c,
        Err(_) => return std::ptr::null_mut(),
    };

    // Decrypt with PKCS7 padding
    let plaintext = match cipher.decrypt_padded::<Pkcs7>(&mut ciphertext) {
        Ok(p) => p,
        Err(_) => return std::ptr::null_mut(),
    };

    // Return as UTF-8 string
    let text = String::from_utf8_lossy(plaintext);
    js_string_from_bytes(text.as_ptr(), text.len() as u32)
}

/// PBKDF2 key derivation
/// crypto.pbkdf2Sync(password, salt, iterations, keyLength, 'sha256') -> Buffer (hex string)
///
/// # Safety
/// Pointers must be valid StringHeader pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_pbkdf2(
    password_ptr: *const StringHeader,
    salt_ptr: *const StringHeader,
    iterations: f64,
    key_length: f64,
) -> *mut StringHeader {
    let password = match string_from_header(password_ptr) {
        Some(p) => Zeroizing::new(p),
        None => return std::ptr::null_mut(),
    };

    let salt = match string_from_header(salt_ptr) {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };

    let iterations = iterations as u32;
    let key_length = key_length as usize;

    if key_length == 0 || key_length > 1024 {
        return std::ptr::null_mut();
    }

    // Derive key using PBKDF2 with SHA-256
    let mut output = Zeroizing::new(vec![0u8; key_length]);
    pbkdf2::pbkdf2_hmac::<Sha256>(&password, &salt, iterations, &mut output);

    let hex_str = Zeroizing::new(perry_hex::encode(&output));
    js_string_from_bytes(hex_str.as_ptr(), hex_str.len() as u32)
}

/// Scrypt key derivation
/// crypto.scryptSync(password, salt, keyLength) -> Buffer (hex string)
///
/// # Safety
/// Pointers must be valid StringHeader pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_scrypt(
    password_ptr: *const StringHeader,
    salt_ptr: *const StringHeader,
    key_length: f64,
) -> *mut StringHeader {
    let password = match string_from_header(password_ptr) {
        Some(p) => Zeroizing::new(p),
        None => return std::ptr::null_mut(),
    };

    let salt = match string_from_header(salt_ptr) {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };

    let key_length = key_length as usize;

    if key_length == 0 || key_length > 1024 {
        return std::ptr::null_mut();
    }

    // Use recommended scrypt parameters (N=16384, r=8, p=1)
    let params = scrypt::Params::new(14, 8, 1).unwrap();

    let mut output = Zeroizing::new(vec![0u8; key_length]);
    if scrypt::scrypt(&password, &salt, &params, &mut output).is_err() {
        return std::ptr::null_mut();
    }

    let hex_str = Zeroizing::new(perry_hex::encode(&output));
    js_string_from_bytes(hex_str.as_ptr(), hex_str.len() as u32)
}

/// Scrypt key derivation with custom parameters
/// crypto.scryptSync(password, salt, keyLength, { N, r, p }) -> Buffer (hex string)
///
/// # Safety
/// Pointers must be valid StringHeader pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_scrypt_custom(
    password_ptr: *const StringHeader,
    salt_ptr: *const StringHeader,
    key_length: f64,
    log_n: f64, // log2(N)
    r: f64,
    p: f64,
) -> *mut StringHeader {
    let password = match string_from_header(password_ptr) {
        Some(p) => Zeroizing::new(p),
        None => return std::ptr::null_mut(),
    };

    let salt = match string_from_header(salt_ptr) {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };

    let key_length = key_length as usize;
    let log_n = log_n as u8;
    let r = r as u32;
    let p = p as u32;

    if key_length == 0 || key_length > 1024 {
        return std::ptr::null_mut();
    }

    // Output lengths outside 10..=64 have always been rejected here.
    if !(10..=64).contains(&key_length) {
        return std::ptr::null_mut();
    }
    if u32::from(log_n) >= r.saturating_mul(16) {
        return std::ptr::null_mut();
    }
    let params = match scrypt::Params::new(log_n, r, p) {
        Ok(p) => p,
        Err(_) => return std::ptr::null_mut(),
    };

    let mut output = Zeroizing::new(vec![0u8; key_length]);
    if scrypt::scrypt(&password, &salt, &params, &mut output).is_err() {
        return std::ptr::null_mut();
    }

    let hex_str = Zeroizing::new(perry_hex::encode(&output));
    js_string_from_bytes(hex_str.as_ptr(), hex_str.len() as u32)
}

const SCRYPT_DEFAULT_N: u64 = 16_384;
const SCRYPT_DEFAULT_R: u32 = 8;
const SCRYPT_DEFAULT_P: u32 = 1;
const SCRYPT_DEFAULT_MAXMEM: u64 = 32 << 20;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ScryptParamError {
    Invalid,
    MemoryLimit,
}

fn scrypt_numeric_value(value: JSValue, name: &str, max: u64) -> u64 {
    let bits = f64::from_bits(value.bits());
    if !perry_runtime::fs::validate::is_numeric(value) {
        let message = format!(
            "The \"{name}\" argument must be of type number. Received {}",
            perry_runtime::fs::validate::describe_received(bits)
        );
        perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let number = value.as_number();
    if !number.is_finite() || number.fract() != 0.0 {
        let message = format!(
            "The value of \"{name}\" is out of range. It must be an integer. Received {}",
            perry_runtime::fs::validate::format_received_number(number)
        );
        perry_runtime::fs::validate::throw_range_error_with_code(&message);
    }
    if number < 0.0 || number > max as f64 {
        let message = format!(
            "The value of \"{name}\" is out of range. It must be >= 0 && <= {max}. Received {}",
            perry_runtime::fs::validate::format_received_number(number)
        );
        perry_runtime::fs::validate::throw_range_error_with_code(&message);
    }
    number as u64
}

unsafe fn scrypt_options_object(options_bits: f64) -> Option<*const ObjectHeader> {
    let value = JSValue::from_bits(options_bits.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let ptr = value.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < perry_runtime::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let header =
        &*(ptr.sub(perry_runtime::gc::GC_HEADER_SIZE) as *const perry_runtime::gc::GcHeader);
    if perry_runtime::gc_type_is_not_object!(header.obj_type) {
        return None;
    }
    Some(ptr as *const ObjectHeader)
}

unsafe fn read_scrypt_option(obj: *const ObjectHeader, name: &str) -> Option<JSValue> {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = js_object_get_field_by_name(obj, key);
    (!value.is_undefined()).then_some(value)
}

fn throw_incompatible_scrypt_options(primary: &str, alias: &str) -> ! {
    let message =
        format!("Option \"{primary}\" cannot be used in combination with option \"{alias}\"");
    perry_runtime::fs::validate::throw_type_error_with_code(
        &message,
        "ERR_INCOMPATIBLE_OPTION_PAIR",
    )
}

unsafe fn read_scrypt_options(options_bits: f64) -> (u64, u32, u32, u64) {
    let Some(obj) = scrypt_options_object(options_bits) else {
        return (
            SCRYPT_DEFAULT_N,
            SCRYPT_DEFAULT_R,
            SCRYPT_DEFAULT_P,
            SCRYPT_DEFAULT_MAXMEM,
        );
    };

    let n = read_scrypt_option(obj, "N");
    let cost = read_scrypt_option(obj, "cost");
    if n.is_some() && cost.is_some() {
        throw_incompatible_scrypt_options("N", "cost");
    }
    let r = read_scrypt_option(obj, "r");
    let block_size = read_scrypt_option(obj, "blockSize");
    if r.is_some() && block_size.is_some() {
        throw_incompatible_scrypt_options("r", "blockSize");
    }
    let p = read_scrypt_option(obj, "p");
    let parallelization = read_scrypt_option(obj, "parallelization");
    if p.is_some() && parallelization.is_some() {
        throw_incompatible_scrypt_options("p", "parallelization");
    }
    let maxmem = read_scrypt_option(obj, "maxmem");

    let n_name = if n.is_some() { "N" } else { "cost" };
    let r_name = if r.is_some() { "r" } else { "blockSize" };
    let p_name = if p.is_some() { "p" } else { "parallelization" };
    let mut n = n
        .or(cost)
        .map(|value| scrypt_numeric_value(value, n_name, u32::MAX as u64))
        .unwrap_or(SCRYPT_DEFAULT_N);
    let mut r = r
        .or(block_size)
        .map(|value| scrypt_numeric_value(value, r_name, u32::MAX as u64) as u32)
        .unwrap_or(SCRYPT_DEFAULT_R);
    let mut p = p
        .or(parallelization)
        .map(|value| scrypt_numeric_value(value, p_name, u32::MAX as u64) as u32)
        .unwrap_or(SCRYPT_DEFAULT_P);
    let mut maxmem = maxmem
        .map(|value| scrypt_numeric_value(value, "maxmem", MAX_SAFE_INTEGER))
        .unwrap_or(SCRYPT_DEFAULT_MAXMEM);

    // Node treats explicit zeroes as requests for the corresponding default.
    if n == 0 {
        n = SCRYPT_DEFAULT_N;
    }
    if r == 0 {
        r = SCRYPT_DEFAULT_R;
    }
    if p == 0 {
        p = SCRYPT_DEFAULT_P;
    }
    if maxmem == 0 {
        maxmem = SCRYPT_DEFAULT_MAXMEM;
    }
    (n, r, p, maxmem)
}

fn checked_scrypt_params(
    n: u64,
    r: u32,
    p: u32,
    maxmem: u64,
) -> Result<scrypt::Params, ScryptParamError> {
    if n <= 1 || !n.is_power_of_two() {
        return Err(ScryptParamError::Invalid);
    }
    let log_n = n.trailing_zeros() as u8;
    // OpenSSL rejects N >= 2^(16r) as a memory-limit error; scrypt 0.12 no
    // longer checks it.
    if u32::from(log_n) >= r.saturating_mul(16) {
        return Err(ScryptParamError::MemoryLimit);
    }
    let params = scrypt::Params::new(log_n, r, p).map_err(|_| ScryptParamError::Invalid)?;

    // OpenSSL's SCRYPT_MAX_MEM check includes B, V, and XY:
    // 128 * r * (N + p + 2). This is stricter than the dominant 128*N*r
    // term and matches Node at the exact acceptance boundary.
    let workspace = 128u64
        .checked_mul(r as u64)
        .and_then(|block| n.checked_add(p as u64)?.checked_add(2)?.checked_mul(block))
        .ok_or(ScryptParamError::Invalid)?;
    if workspace > maxmem {
        return Err(ScryptParamError::MemoryLimit);
    }
    Ok(params)
}

fn throw_scrypt_param_error(error: ScryptParamError) -> ! {
    let message = match error {
        ScryptParamError::Invalid => "Invalid scrypt params",
        ScryptParamError::MemoryLimit => {
            "Invalid scrypt params: error:030000AC:digital envelope routines::memory limit exceeded"
        }
    };
    perry_runtime::fs::validate::throw_range_error_named(
        message,
        "ERR_CRYPTO_INVALID_SCRYPT_PARAMS",
    )
}

/// `crypto.scryptSync(password, salt, keylen[, options])` → Buffer.
///
/// The same helper backs the callback form. It receives the full NaN-boxed
/// options value, validates Node's primary/alias names, and never substitutes
/// defaults for an invalid or unsupported parameter combination.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_scrypt_bytes(
    password_ptr: i64,
    salt_ptr: i64,
    key_length: f64,
    options_bits: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let password = secret_bytes_from_ptr(password_ptr);
    let salt = utf8_bytes_from_ptr(salt_ptr);
    let keylen_value = JSValue::from_bits(key_length.to_bits());
    let klen = scrypt_numeric_value(keylen_value, "keylen", i32::MAX as u64) as usize;
    let (n, r, p, maxmem) = read_scrypt_options(options_bits);
    let params = checked_scrypt_params(n, r, p, maxmem)
        .unwrap_or_else(|error| throw_scrypt_param_error(error));
    if klen == 0 {
        return alloc_buffer_from_slice(&[]);
    }
    let mut out = Zeroizing::new(vec![0u8; klen]);
    if scrypt::scrypt(&password, &salt, &params, &mut out).is_err() {
        throw_scrypt_param_error(ScryptParamError::Invalid);
    }
    alloc_buffer_from_slice(&out)
}

/// `crypto.hkdfSync(digest, ikm, salt, info, keylen)` → ArrayBuffer.
///
/// HKDF (RFC 5869) extract-and-expand. `ikm`/`salt`/`info` are read as raw
/// bytes (string or Buffer); `digest` selects the HMAC hash (sha256 default,
/// plus sha1/sha224/sha384/sha512). Returns the derived key in a real
/// ArrayBuffer to match Node, so `Buffer.from(result)` / `new
/// Uint8Array(result)` work. An empty salt means "no salt" per the spec.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_hkdf_sync(
    digest_ptr: i64,
    ikm_ptr: i64,
    salt_ptr: i64,
    info_ptr: i64,
    keylen: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    use hkdf::Hkdf;
    let digest = String::from_utf8_lossy(&bytes_from_ptr(digest_ptr))
        .to_ascii_lowercase()
        .replace('-', "");
    let ikm = secret_bytes_from_ptr(ikm_ptr);
    let salt = utf8_bytes_from_ptr(salt_ptr);
    let info = utf8_bytes_from_ptr(info_ptr);
    let out_len = keylen as usize;
    // Cap at the largest HKDF output across supported digests (255*64 for
    // sha512); per-digest over-length is rejected by `expand` below.
    let make = |bytes: &[u8]| -> *mut perry_runtime::buffer::BufferHeader {
        let buf = perry_runtime::JSValue::from_bits(
            perry_runtime::buffer::bytes::from_slice(
                perry_runtime::buffer::bytes::Brand::ArrayBuffer,
                bytes,
            )
            .to_bits(),
        )
        .as_pointer::<perry_runtime::buffer::BufferHeader>()
        .cast_mut();
        buf
    };
    if out_len == 0 || out_len > 255 * 64 {
        return make(&[]);
    }
    let salt_ref: Option<&[u8]> = if salt.is_empty() { None } else { Some(&salt) };
    let mut okm = Zeroizing::new(vec![0u8; out_len]);
    let ok = match digest.as_str() {
        "sha1" => Hkdf::<Sha1>::new(salt_ref, &ikm)
            .expand(&info, &mut okm)
            .is_ok(),
        "sha224" => Hkdf::<Sha224>::new(salt_ref, &ikm)
            .expand(&info, &mut okm)
            .is_ok(),
        "sha384" => Hkdf::<Sha384>::new(salt_ref, &ikm)
            .expand(&info, &mut okm)
            .is_ok(),
        "sha512" => Hkdf::<Sha512>::new(salt_ref, &ikm)
            .expand(&info, &mut okm)
            .is_ok(),
        // "sha256" and the empty/unknown default.
        _ => Hkdf::<Sha256>::new(salt_ref, &ikm)
            .expand(&info, &mut okm)
            .is_ok(),
    };
    if !ok {
        return make(&[]);
    }
    make(&okm)
}

#[cfg(test)]
mod scrypt_tests {
    use super::*;

    const TEST_MAXMEM: u64 = 512 * 1024 * 1024;

    fn digest(n: u64, r: u32, p: u32, keylen: usize) -> String {
        let password = b"correct horse battery staple";
        let salt = perry_hex::decode("0123456789abcdef0123456789abcdef").unwrap();
        let params = checked_scrypt_params(n, r, p, TEST_MAXMEM).unwrap();
        let mut output = vec![0; keylen];
        scrypt::scrypt(password, &salt, &params, &mut output).unwrap();
        perry_hex::encode(output)
    }

    #[test]
    fn scrypt_cost_parameters_produce_exact_node_digests() {
        let vectors = [
            (
                1 << 12,
                "05f47c22e65fc21d3e11a92222323c577271be35cea9b34b4a6970e2fa3ebf48",
            ),
            (
                1 << 13,
                "a2d6acfcc30e33aa067080845b9f4790427da3d8f992e651765c095abb7cd276",
            ),
            (
                1 << 14,
                "33e39503baad99447708713ceec3f39bb876329254d4f5cd93da92a65d983f01",
            ),
            (
                1 << 15,
                "cb18e56f62485654eba440e7cc2fcaff9f92102d944dab86b13642272dfeb1f4",
            ),
            (
                1 << 16,
                "9d12077809f9271ef0dd063bff62817d49d53c7f1acb8e42c67516c5b0287cf1",
            ),
            (
                1 << 17,
                "e5581239883361913bc8cd281ef2a9d7e5bf2171f4b6c8eb0292e99077483208",
            ),
        ];
        for (n, expected) in vectors {
            assert_eq!(digest(n, 8, 1, 32), expected, "N={n}");
        }
        assert_eq!(
            digest(1 << 14, 4, 1, 32),
            "cd4b3b2db0af02f65f71c999901e07abba66fd088d65268928a7e971a50651f0"
        );
        assert_eq!(
            digest(1 << 14, 8, 2, 32),
            "77636ab3d38dd67285438f5694c64bfa9fe81144034a49e7599511136bcfb071"
        );
        assert_eq!(
            digest(1 << 12, 8, 1, 64),
            "05f47c22e65fc21d3e11a92222323c577271be35cea9b34b4a6970e2fa3ebf48\
             1399c1db6db41b7c49fcc677fbe03319ec8e9c37a73734dd9eec71bd1d9ed212"
                .replace(' ', "")
        );
    }

    #[test]
    fn scrypt_rejects_n_at_or_above_two_to_sixteen_r_as_memory_limit() {
        // Node: scryptSync(.., { N: 65536, r: 1 }) -> "memory limit exceeded".
        assert_eq!(
            checked_scrypt_params(1 << 16, 1, 1, u64::MAX).unwrap_err(),
            ScryptParamError::MemoryLimit
        );
        assert!(checked_scrypt_params(1 << 15, 1, 1, TEST_MAXMEM).is_ok());
    }

    #[test]
    fn scrypt_rejects_invalid_parameters_and_enforces_exact_memory_boundary() {
        assert_eq!(
            checked_scrypt_params(3, 8, 1, TEST_MAXMEM).unwrap_err(),
            ScryptParamError::Invalid
        );
        assert_eq!(
            checked_scrypt_params(1, 8, 1, TEST_MAXMEM).unwrap_err(),
            ScryptParamError::Invalid
        );
        assert_eq!(
            checked_scrypt_params(4096, 8, 1, 4_197_375).unwrap_err(),
            ScryptParamError::MemoryLimit
        );
        assert!(checked_scrypt_params(4096, 8, 1, 4_197_376).is_ok());
    }
}

#[cfg(test)]
#[path = "argon2_tests.rs"]
mod argon2_tests;

#[cfg(test)]
mod zeroize_tests {
    use super::*;
    use perry_runtime::turnloop_pool::Delivery;

    /// #15740: the password, the Argon2 secret and the derived tag clear on drop.
    #[test]
    fn argon2_secret_inputs_and_tag_are_cleared_on_drop() {
        let _: fn(&NodeArgon2Params) -> (&Zeroizing<Vec<u8>>, &Zeroizing<Vec<u8>>) =
            |params| (&params.message, &params.secret);
        let _: fn(argon2::Algorithm, argon2::Params, &NodeArgon2Params) -> Zeroizing<Vec<u8>> =
            node_argon2_derive;
        let _: unsafe fn(Delivery<Zeroizing<Vec<u8>>>, f64, &'static str) = deliver_kdf_callback;
    }
}
