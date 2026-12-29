use super::*;
use crate::crypto::util::with_key;
use ml_kem::kem::Decapsulate;

pub(super) unsafe fn reject_type_error_with_code(
    message: &str,
    code: &'static str,
) -> *mut Promise {
    let msg = perry_runtime::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, code);
    let err = perry_runtime::error::js_typeerror_new(msg);
    let value = f64::from_bits(JSValue::pointer(err as *const u8).bits());
    perry_runtime::js_promise_rejected(value)
}

pub(super) unsafe fn reject_missing_args(
    method: &str,
    required: usize,
    present: usize,
) -> *mut Promise {
    let message = format!(
        "Failed to execute '{method}' on 'SubtleCrypto': {required} arguments required, but only {present} present."
    );
    reject_type_error_with_code(&message, "ERR_MISSING_ARGS")
}

unsafe fn reject_unsupported_algorithm() -> *mut Promise {
    reject_with_dom_exception("NotSupportedError", "Unrecognized algorithm name")
}

unsafe fn check_required_args(
    method: &str,
    required: usize,
    args_len: usize,
) -> Option<*mut Promise> {
    if args_len < required {
        return Some(reject_missing_args(method, required, args_len));
    }
    None
}

pub(super) unsafe fn nth_arg(args_ptr: *const f64, args_len: usize, index: usize) -> f64 {
    if args_ptr.is_null() || index >= args_len {
        f64::from_bits(JSValue::undefined().bits())
    } else {
        *args_ptr.add(index)
    }
}

/// A call's arguments, rooted before the first allocation can move one.
unsafe fn root_args<'scope>(
    scope: &'scope perry_runtime::gc::RuntimeHandleScope,
    args_ptr: *const f64,
    args_len: usize,
) -> Vec<perry_runtime::gc::RuntimeHandle<'scope>> {
    (0..args_len)
        .map(|n| scope.root_nanbox_f64(nth_arg(args_ptr, args_len, n)))
        .collect()
}

pub(super) fn ml_kem_encapsulate(algo: KeyAlgo, public_der: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let public_bytes = ml_kem_public_bytes_from_der(algo, public_der)?;
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).expect("OS RNG");
    let m = ml_kem::B32::try_from(random.as_slice()).ok()?;
    match algo {
        KeyAlgo::MlKem512 => {
            let public =
                ml_kem::Key::<ml_kem::EncapsulationKey512>::try_from(public_bytes.as_slice())
                    .ok()?;
            let key = ml_kem::EncapsulationKey512::new(&public).ok()?;
            let (ciphertext, shared) = key.encapsulate_deterministic(&m);
            Some((ciphertext.as_slice().to_vec(), shared.as_slice().to_vec()))
        }
        KeyAlgo::MlKem768 => {
            let public =
                ml_kem::Key::<ml_kem::EncapsulationKey768>::try_from(public_bytes.as_slice())
                    .ok()?;
            let key = ml_kem::EncapsulationKey768::new(&public).ok()?;
            let (ciphertext, shared) = key.encapsulate_deterministic(&m);
            Some((ciphertext.as_slice().to_vec(), shared.as_slice().to_vec()))
        }
        KeyAlgo::MlKem1024 => {
            let public =
                ml_kem::Key::<ml_kem::EncapsulationKey1024>::try_from(public_bytes.as_slice())
                    .ok()?;
            let key = ml_kem::EncapsulationKey1024::new(&public).ok()?;
            let (ciphertext, shared) = key.encapsulate_deterministic(&m);
            Some((ciphertext.as_slice().to_vec(), shared.as_slice().to_vec()))
        }
        _ => None,
    }
}

pub(super) fn ml_kem_decapsulate(
    algo: KeyAlgo,
    private_der: &[u8],
    ciphertext: &[u8],
) -> Option<Vec<u8>> {
    let (seed_bytes, _) = ml_kem_private_seed_and_public_from_der(algo, private_der)?;
    let seed = ml_kem::Seed::try_from(seed_bytes.as_slice()).ok()?;
    match algo {
        KeyAlgo::MlKem512 => {
            let private = ml_kem::DecapsulationKey512::from_seed(seed);
            let ct: ml_kem::ml_kem_512::Ciphertext = ciphertext.try_into().ok()?;
            Some(private.decapsulate(&ct).as_slice().to_vec())
        }
        KeyAlgo::MlKem768 => {
            let private = ml_kem::DecapsulationKey768::from_seed(seed);
            let ct: ml_kem::ml_kem_768::Ciphertext = ciphertext.try_into().ok()?;
            Some(private.decapsulate(&ct).as_slice().to_vec())
        }
        KeyAlgo::MlKem1024 => {
            let private = ml_kem::DecapsulationKey1024::from_seed(seed);
            let ct: ml_kem::ml_kem_1024::Ciphertext = ciphertext.try_into().ok()?;
            Some(private.decapsulate(&ct).as_slice().to_vec())
        }
        _ => None,
    }
}

unsafe fn ml_kem_algo_arg(algo_bits: u64) -> Result<KeyAlgo, *mut Promise> {
    let Some(name) = extract_algo_name(algo_bits) else {
        return Err(reject_unsupported_algorithm());
    };
    ml_kem_key_algo_from_name(&name.to_ascii_uppercase())
        .ok_or_else(|| reject_unsupported_algorithm())
}

unsafe fn key_material_arg(
    key_bits: u64,
    algo: KeyAlgo,
    expected_kind: KeyKind,
    usage: u32,
    usage_message: &'static str,
    invalid_type_message: &'static str,
) -> Result<zeroize::Zeroizing<Vec<u8>>, *mut Promise> {
    let key_addr = strip_ptr(key_bits);
    let Some(mat) = lookup_crypto_key(key_addr) else {
        return Err(reject_type_error_with_code(
            invalid_type_message,
            "ERR_INVALID_ARG_TYPE",
        ));
    };
    if mat.algo != algo {
        return Err(reject_with_dom_exception(
            "InvalidAccessError",
            "key algorithm mismatch",
        ));
    }
    if mat.kind != expected_kind {
        return Err(reject_with_dom_exception(
            "InvalidAccessError",
            "The requested operation is not valid for the provided key",
        ));
    }
    if let Err((name, message)) = require_usage(mat, usage, usage_message) {
        return Err(reject_with_dom_exception(name, message));
    }
    Ok(crypto_key_bytes(key_bits))
}

unsafe fn object_with_two_buffers(first_bytes: &[u8], second_bytes: &[u8]) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let first = scope.root_raw_mut_ptr(alloc_uint8array_from_slice(first_bytes));
    let second = scope.root_raw_mut_ptr(alloc_uint8array_from_slice(second_bytes));
    if first.get_raw_mut_ptr::<BufferHeader>().is_null()
        || second.get_raw_mut_ptr::<BufferHeader>().is_null()
    {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    let mut fields = [
        f64::from_bits(JSValue::pointer(first.get_raw_mut_ptr::<BufferHeader>().cast()).bits()),
        f64::from_bits(JSValue::pointer(second.get_raw_mut_ptr::<BufferHeader>().cast()).bits()),
    ];
    let obj = perry_runtime::object::runtime_layouts::RECORD_V026::build_record(&mut fields);
    if obj.is_null() {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    resolve_with_bits(JSValue::pointer(obj.cast()).bits())
}

/// The shared secret as a CryptoKey with `usages`, for the `algorithm` and
/// `extractable` arguments, rooted in `scope`.
unsafe fn import_shared_secret_key<'scope>(
    scope: &'scope perry_runtime::gc::RuntimeHandleScope,
    key_bytes: &[u8],
    algorithm: &perry_runtime::gc::RuntimeHandle<'_>,
    extractable: &perry_runtime::gc::RuntimeHandle<'_>,
    usages: u32,
) -> Result<perry_runtime::gc::RuntimeHandle<'scope>, *mut Promise> {
    let extractable = bool_from_jsvalue(extractable.get_nanbox_u64());
    let Some(name) = extract_algo_name(algorithm.get_nanbox_u64()) else {
        return Err(reject_with_dom_exception(
            "NotSupportedError",
            "Unrecognized algorithm name",
        ));
    };
    let (key_algo, hash) = match name.to_ascii_uppercase().as_str() {
        "HMAC" => {
            let hash = match extract_hmac_hash(algorithm.get_nanbox_u64()) {
                Some(h) => h,
                None => {
                    return Err(reject_with_dom_exception(
                        "OperationError",
                        "The operation failed",
                    ));
                }
            };
            (KeyAlgo::Hmac, hash)
        }
        "AES-GCM" => (KeyAlgo::AesGcm, HashAlgo::Sha256),
        "AES-KW" => (KeyAlgo::AesKw, HashAlgo::Sha256),
        "AES-CBC" => (KeyAlgo::AesCbc, HashAlgo::Sha256),
        "AES-CTR" => (KeyAlgo::AesCtr, HashAlgo::Sha256),
        "AES-OCB" => (KeyAlgo::AesOcb, HashAlgo::Sha256),
        _ => {
            return Err(reject_with_dom_exception(
                "OperationError",
                "The operation failed",
            ));
        }
    };
    let usages = match validate_key_usages(
        key_algo,
        KeyKind::Secret,
        usages,
        false,
        "Usages cannot be empty when importing a secret key.",
        "Unsupported key usage for the requested algorithm",
    ) {
        Ok(u) => u,
        Err((name, message)) => return Err(reject_with_dom_exception(name, message)),
    };
    Ok(new_crypto_key(
        scope,
        key_bytes,
        CryptoKeyMaterial::new(key_algo, hash, KeyKind::Secret, extractable, usages),
    ))
}

/// # Safety
/// `args_ptr` points at `args_len` live values.
pub unsafe fn js_webcrypto_encapsulate_bits(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    rejecting(|| encapsulate_bits(args_ptr, args_len))
}

unsafe fn encapsulate_bits(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    if let Some(promise) = check_required_args("encapsulateBits", 2, args_len) {
        return promise;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let args = root_args(&scope, args_ptr, args_len);
    let algo = match ml_kem_algo_arg(args[0].get_nanbox_u64()) {
        Ok(algo) => algo,
        Err(promise) => return promise,
    };
    let public_bits = args[1].get_nanbox_u64();
    let public_bytes = match key_material_arg(
        public_bits,
        algo,
        KeyKind::Public,
        USAGE_ENCAPSULATE_BITS,
        "encapsulationKey does not have encapsulateBits usage",
        "Failed to execute 'encapsulateBits' on 'SubtleCrypto': 2nd argument is not of type CryptoKey.",
    ) {
        Ok(bytes) => bytes,
        Err(promise) => return promise,
    };
    let (ciphertext, shared) = match ml_kem_encapsulate(algo, &public_bytes) {
        Some(result) => result,
        None => return reject_with_dom_exception("OperationError", "The operation failed"),
    };
    object_with_two_buffers(&shared, &ciphertext)
}

/// # Safety
/// `args_ptr` points at `args_len` live values.
pub unsafe fn js_webcrypto_decapsulate_bits(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    rejecting(|| decapsulate_bits(args_ptr, args_len))
}

unsafe fn decapsulate_bits(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    if let Some(promise) = check_required_args("decapsulateBits", 3, args_len) {
        return promise;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let args = root_args(&scope, args_ptr, args_len);
    if let Some(rejection) = reject_unless_bytes("decapsulateBits", "3rd", args[2].get_nanbox_f64())
    {
        return rejection;
    }
    let algo = match ml_kem_algo_arg(args[0].get_nanbox_u64()) {
        Ok(algo) => algo,
        Err(promise) => return promise,
    };
    let private_bits = args[1].get_nanbox_u64();
    let private_bytes = match key_material_arg(
        private_bits,
        algo,
        KeyKind::Private,
        USAGE_DECAPSULATE_BITS,
        "decapsulationKey does not have decapsulateBits usage",
        "Failed to execute 'decapsulateBits' on 'SubtleCrypto': 2nd argument is not of type CryptoKey.",
    ) {
        Ok(bytes) => bytes,
        Err(promise) => return promise,
    };
    let ciphertext = bytes_from_jsvalue(args[2].get_nanbox_u64());
    let shared = match ml_kem_decapsulate(algo, &private_bytes, &ciphertext) {
        Some(shared) => shared,
        None => return reject_with_dom_exception("OperationError", "The operation failed"),
    };
    resolve_with_bytes(&shared)
}

/// # Safety
/// `args_ptr` points at `args_len` live values.
pub unsafe fn js_webcrypto_encapsulate_key(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    rejecting(|| encapsulate_key(args_ptr, args_len))
}

unsafe fn encapsulate_key(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    if let Some(promise) = check_required_args("encapsulateKey", 5, args_len) {
        return promise;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let args = root_args(&scope, args_ptr, args_len);
    let algo = match ml_kem_algo_arg(args[0].get_nanbox_u64()) {
        Ok(algo) => algo,
        Err(promise) => return promise,
    };
    let public_bits = args[1].get_nanbox_u64();
    let public_bytes = match key_material_arg(
        public_bits,
        algo,
        KeyKind::Public,
        USAGE_ENCAPSULATE_KEY,
        "encapsulationKey does not have encapsulateKey usage",
        "Failed to execute 'encapsulateKey' on 'SubtleCrypto': 2nd argument is not of type CryptoKey.",
    ) {
        Ok(bytes) => bytes,
        Err(promise) => return promise,
    };
    let usages = match key_usages_argument(&args[4], "encapsulateKey", "5th") {
        Ok(usages) => usages,
        Err(rejection) => return rejection,
    };
    let (ciphertext, shared) = match ml_kem_encapsulate(algo, &public_bytes) {
        Some(result) => result,
        None => return reject_with_dom_exception("OperationError", "The operation failed"),
    };
    // Reading the algorithm can throw.
    let shared_key = with_key(shared, |shared| {
        import_shared_secret_key(&scope, shared, &args[2], &args[3], usages)
    });
    let shared_key = match shared_key {
        Ok(key) => key,
        Err(promise) => return promise,
    };
    let ciphertext = alloc_uint8array_from_slice(&ciphertext);
    let ciphertext = scope.root_nanbox_u64(JSValue::pointer(ciphertext as *const u8).bits());
    resolve_with_members(&[(b"ciphertext", ciphertext), (b"sharedKey", shared_key)])
}

/// # Safety
/// `args_ptr` points at `args_len` live values.
pub unsafe fn js_webcrypto_decapsulate_key(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    rejecting(|| decapsulate_key(args_ptr, args_len))
}

unsafe fn decapsulate_key(args_ptr: *const f64, args_len: usize) -> *mut Promise {
    if let Some(promise) = check_required_args("decapsulateKey", 6, args_len) {
        return promise;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let args = root_args(&scope, args_ptr, args_len);
    if let Some(rejection) = reject_unless_bytes("decapsulateKey", "3rd", args[2].get_nanbox_f64())
    {
        return rejection;
    }
    let algo = match ml_kem_algo_arg(args[0].get_nanbox_u64()) {
        Ok(algo) => algo,
        Err(promise) => return promise,
    };
    let usages = match key_usages_argument(&args[5], "decapsulateKey", "6th") {
        Ok(usages) => usages,
        Err(rejection) => return rejection,
    };
    let private_bits = args[1].get_nanbox_u64();
    let private_bytes = match key_material_arg(
        private_bits,
        algo,
        KeyKind::Private,
        USAGE_DECAPSULATE_KEY,
        "decapsulationKey does not have decapsulateKey usage",
        "Failed to execute 'decapsulateKey' on 'SubtleCrypto': 2nd argument is not of type CryptoKey.",
    ) {
        Ok(bytes) => bytes,
        Err(promise) => return promise,
    };
    let ciphertext = bytes_from_jsvalue(args[2].get_nanbox_u64());
    let shared = match ml_kem_decapsulate(algo, &private_bytes, &ciphertext) {
        Some(shared) => shared,
        None => return reject_with_dom_exception("OperationError", "The operation failed"),
    };
    drop(private_bytes);
    // Reading the algorithm can throw.
    let shared_key = with_key(shared, |shared| {
        import_shared_secret_key(&scope, shared, &args[3], &args[4], usages)
    });
    let shared_key = match shared_key {
        Ok(key) => key,
        Err(promise) => return promise,
    };
    resolve_with_bits(shared_key.get_nanbox_u64())
}

#[cfg(test)]
mod record_layout_tests {
    use super::*;

    #[test]
    fn static_layout_encapsulate_result_keeps_two_buffers_after_gc() {
        crate::test_runtime::initialize();
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise =
            scope.root_raw_mut_ptr(unsafe { object_with_two_buffers(&[1, 2, 3], &[4, 5]) });
        let result = scope.root_nanbox_f64(perry_runtime::promise::js_promise_result(
            promise.get_raw_mut_ptr(),
        ));
        let pointer = || {
            perry_runtime::value::js_nanbox_get_pointer(result.get_nanbox_f64())
                as *mut perry_runtime::ObjectHeader
        };
        let desc = perry_runtime::object::runtime_layouts::RECORD_V026::desc();
        unsafe {
            assert_eq!((*pointer()).parent_class_id, (*desc).layout_id);
        }
        perry_runtime::gc::js_gc_collect();
        for key in [b"sharedKey".as_slice(), b"ciphertext".as_slice()] {
            let key = scope.root_raw_mut_ptr(perry_runtime::js_string_from_bytes(
                key.as_ptr(),
                key.len() as u32,
            ));
            let value = perry_runtime::object::js_object_get_field_by_name_f64(
                pointer(),
                key.get_raw_const_ptr(),
            );
            assert!(perry_runtime::JSValue::from_bits(value.to_bits()).is_pointer());
        }
        let keys = scope.root_raw_mut_ptr(perry_runtime::js_object_keys(pointer()));
        assert_eq!(
            unsafe { (*keys.get_raw_mut_ptr::<perry_runtime::ArrayHeader>()).length },
            2
        );
        let names: Vec<String> = (0..2)
            .map(|i| {
                let bits = perry_runtime::js_array_get_jsvalue(keys.get_raw_mut_ptr(), i);
                perry_runtime::fs::validate::read_js_string_pub(f64::from_bits(bits))
            })
            .collect();
        assert_eq!(names, ["sharedKey", "ciphertext"]);
        for name in &names {
            let key = scope.root_raw_mut_ptr(perry_runtime::js_string_from_bytes(
                name.as_ptr(),
                name.len() as u32,
            ));
            let property = scope.root_nanbox_f64(
                perry_runtime::object::js_object_get_own_property_descriptor(
                    result.get_nanbox_f64(),
                    perry_runtime::value::js_nanbox_string(
                        key.get_raw_mut_ptr::<perry_runtime::StringHeader>() as i64,
                    ),
                ),
            );
            for attr in ["writable", "enumerable", "configurable"] {
                let key = scope.root_raw_mut_ptr(perry_runtime::js_string_from_bytes(
                    attr.as_ptr(),
                    attr.len() as u32,
                ));
                let object = perry_runtime::value::js_nanbox_get_pointer(property.get_nanbox_f64())
                    as *mut perry_runtime::ObjectHeader;
                assert_eq!(
                    perry_runtime::object::js_object_get_field_by_name_f64(
                        object,
                        key.get_raw_const_ptr()
                    )
                    .to_bits(),
                    JSValue::bool(true).bits(),
                );
            }
        }
        let ordinary = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0));
        assert_eq!(
            perry_runtime::object::js_object_get_prototype_of(result.get_nanbox_f64()).to_bits(),
            perry_runtime::object::js_object_get_prototype_of(
                perry_runtime::value::js_nanbox_pointer(
                    ordinary.get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64
                ),
            )
            .to_bits(),
        );
        let extra =
            scope.root_raw_mut_ptr(perry_runtime::js_string_from_bytes(b"extra".as_ptr(), 5));
        perry_runtime::object::js_object_set_field_by_name(
            pointer(),
            extra.get_raw_const_ptr(),
            19.0,
        );
        perry_runtime::gc::js_gc_collect();
        assert_eq!(
            perry_runtime::object::js_object_get_field_by_name_f64(
                pointer(),
                extra.get_raw_const_ptr()
            ),
            19.0,
        );
    }
}
