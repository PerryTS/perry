use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_sign(alg_ptr: i64) -> f64 {
    let alg_bytes = bytes_from_ptr(alg_ptr);
    let alg = match normalize_sign_algorithm(&alg_bytes) {
        Some(alg) => alg,
        None => return f64::from_bits(0x7FFC_0000_0000_0001),
    };
    crate::crypto::install_at_birth();
    let handle: Handle = crate::common::register_reclaimable_handle(SignHandle {
        alg,
        data: std::sync::Mutex::new(Vec::new()),
        finalized: std::sync::atomic::AtomicBool::new(false),
    });
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_verify(alg_ptr: i64) -> f64 {
    let alg_bytes = bytes_from_ptr(alg_ptr);
    let alg = match normalize_sign_algorithm(&alg_bytes) {
        Some(alg) => alg,
        None => return f64::from_bits(0x7FFC_0000_0000_0001),
    };
    crate::crypto::install_at_birth();
    let handle: Handle = crate::common::register_reclaimable_handle(VerifyHandle {
        alg,
        data: std::sync::Mutex::new(Vec::new()),
        finalized: std::sync::atomic::AtomicBool::new(false),
    });
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_create_ecdh(curve: f64) -> f64 {
    perry_runtime::validators::validate_string(curve, "curve");
    let name = string_from_jsvalue(curve.to_bits()).unwrap_or_default();
    let curve = EcdhCurve::from_ecdh_name(&name).unwrap_or_else(|| throw_invalid_curve());
    crate::crypto::install_at_birth();
    let handle: Handle = register_handle(EcdhHandle {
        curve,
        keys: Default::default(),
    });
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_diffie_hellman(
    prime_val: f64,
    second_val: f64,
    third_val: f64,
) -> f64 {
    let second_string = if second_val.is_finite() {
        String::new()
    } else {
        String::from_utf8(bytes_from_ptr(arg_ptr(second_val))).unwrap_or_default()
    };
    let (prime_encoding, generator_value, generator_encoding) = if matches!(
        second_string.as_str(),
        "hex" | "base64" | "buffer" | "latin1" | "binary"
    ) {
        (
            second_string.as_str(),
            if third_val.to_bits() == JSValue::undefined().bits() {
                None
            } else {
                Some(third_val)
            },
            second_string.as_str(),
        )
    } else {
        (
            "",
            if second_val.to_bits() == JSValue::undefined().bits() {
                None
            } else {
                Some(second_val)
            },
            "",
        )
    };

    let prime = decode_dh_prime_value(prime_val, prime_encoding);
    let generator = decode_dh_generator_value(generator_value, generator_encoding);
    crate::crypto::install_at_birth();
    let handle: Handle = register_handle(DiffieHellmanHandle {
        prime,
        generator,
        private_key: std::sync::Mutex::new(None),
        public_key: std::sync::Mutex::new(None),
    });
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_get_diffie_hellman(_group_val: f64) -> f64 {
    crate::crypto::install_at_birth();
    let handle: Handle = register_handle(DiffieHellmanHandle {
        prime: dh_default_prime(),
        generator: dh_default_generator(),
        private_key: std::sync::Mutex::new(None),
        public_key: std::sync::Mutex::new(None),
    });
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_ecdh_convert_key(
    key_val: f64,
    curve_val: f64,
    input_encoding_val: f64,
    output_encoding_val: f64,
    format_val: f64,
) -> f64 {
    perry_runtime::validators::validate_string(curve_val, "curve");
    let args = [
        key_val,
        curve_val,
        input_encoding_val,
        output_encoding_val,
        format_val,
    ];
    convert_key(&args)
        .and_then(|result| result.into_value())
        .unwrap_or_else(|error| error.throw())
}

unsafe fn convert_key(args: &[f64]) -> Result<EcdhResult, EcdhError> {
    let key = ecdh_key_arg(args, 0, 2)?;
    let format = ecdh_format_arg(args, 4)?;
    // Node converts an empty key to the empty string before it looks at the
    // curve name or the output encoding.
    if key.is_empty() {
        return Ok(EcdhResult::Value(string_value(b"")));
    }
    let name = string_from_jsvalue(args[1].to_bits()).unwrap_or_default();
    let curve = EcdhCurve::from_ecdh_name(&name).ok_or(EcdhError::Curve)?;
    let point = curve.parse_point(&key).ok_or(EcdhError::Point)?;
    Ok(EcdhResult::bytes(format.encode(&point), args, 3))
}

/// What an ECDH operation returns.
enum EcdhResult {
    Value(f64),
    /// Key bytes and the output encoding argument, which is read once the
    /// handle's lock is released: its string conversion can run program code.
    Bytes(Zeroizing<Vec<u8>>, f64),
}

impl EcdhResult {
    fn bytes(bytes: Vec<u8>, args: &[f64], encoding: usize) -> Self {
        Self::Bytes(Zeroizing::new(bytes), ecdh_arg(args, encoding))
    }

    unsafe fn into_value(self) -> Result<f64, EcdhError> {
        match self {
            Self::Value(value) => Ok(value),
            Self::Bytes(bytes, encoding) => {
                let encoding = ecdh_output_encoding(encoding)?;
                Ok(signature_output(&bytes, encoding))
            }
        }
    }
}

/// What an ECDH operation throws. Returned to the entry point, so that no lock
/// is held and no key bytes are live when it throws.
enum EcdhError {
    Curve,
    /// The rejected point format.
    Format(f64),
    /// The rejected encoding.
    Encoding(f64),
    /// What the program's own string conversion threw.
    Thrown(perry_runtime::exception::Caught),
    /// The `key` argument is neither a string nor bytes.
    KeyType(f64),
    PrivateKey,
    PeerKey,
    KeyPair,
    Point,
    /// `ERR_CRYPTO_OPERATION_FAILED` with this message.
    Failed(&'static str),
}

impl EcdhError {
    unsafe fn throw(self) -> ! {
        use perry_runtime::fs::validate::{throw_error_with_code, throw_type_error_with_code};
        let range_error = |message: &str, code: &'static str| -> ! {
            let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
            perry_runtime::node_submodules::register_error_code_pub(msg, code);
            perry_runtime::exception::throw_core(perry_runtime::error::CoreError::range_error(msg))
        };
        match self {
            Self::Curve => throw_invalid_curve(),
            Self::Format(value) => throw_type_error_with_code(
                &format!("Invalid ECDH format: {}", format_argument(value)),
                "ERR_CRYPTO_ECDH_INVALID_FORMAT",
            ),
            Self::Encoding(value) => throw_type_error_with_code(
                &format!("Unknown encoding: {}", format_argument(value)),
                "ERR_UNKNOWN_ENCODING",
            ),
            Self::Thrown(error) => perry_runtime::exception::rethrow_caught(error),
            Self::KeyType(value) => perry_runtime::validators::throw_invalid_arg_type(
                "key",
                "of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView",
                value,
            ),
            Self::PrivateKey => range_error(
                "Private key is not valid for specified curve.",
                "ERR_CRYPTO_INVALID_KEYTYPE",
            ),
            Self::KeyPair => range_error("Invalid key pair", "ERR_CRYPTO_INVALID_KEYPAIR"),
            Self::PeerKey => throw_error_with_code(
                "Public key is not valid for specified curve",
                "ERR_CRYPTO_ECDH_INVALID_PUBLIC_KEY",
            ),
            Self::Point => throw_error_with_code(
                "Failed to convert Buffer to EC_POINT",
                "ERR_CRYPTO_OPERATION_FAILED",
            ),
            Self::Failed(message) => throw_error_with_code(message, "ERR_CRYPTO_OPERATION_FAILED"),
        }
    }
}

/// `value` in the words of Node's `util.format("%s", value)`.
unsafe fn format_argument(value: f64) -> String {
    let text = if JSValue::from_bits(value.to_bits()).is_any_string() {
        value
    } else {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let template = scope.root_nanbox_f64(string_value(b"%s"));
        let values = perry_runtime::js_array_alloc(2);
        let values = perry_runtime::js_array_push_f64(values, template.get_nanbox_f64());
        let values = perry_runtime::js_array_push_f64(values, value.get_nanbox_f64());
        perry_runtime::builtins::js_util_format(values)
    };
    let text = js_string_bytes(text.to_bits()).unwrap_or_default();
    String::from_utf8_lossy(&decode_string_bytes_with_tag(&text, EncodingTag(0))).into_owned()
}

fn ecdh_arg(args: &[f64], idx: usize) -> f64 {
    args.get(idx).copied().unwrap_or_else(nanbox_undefined)
}

/// The encoding of returned bytes; `None` stands for a Buffer. As in Node's
/// `encode`, a falsy value and "buffer" are none, and any other value is
/// converted to a string.
unsafe fn ecdh_output_encoding(value: f64) -> Result<Option<EncodingTag>, EcdhError> {
    if perry_runtime::value::js_is_truthy(value) == 0 {
        return Ok(None);
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let name = if JSValue::from_bits(value.get_nanbox_f64().to_bits()).is_any_string() {
        let name = string_from_jsvalue(value.get_nanbox_f64().to_bits());
        if name.as_deref() == Some("buffer") {
            return Ok(None);
        }
        name
    } else {
        let text = perry_runtime::exception::catch_thrown(|| {
            perry_runtime::builtins::reject_symbol_to_string(value.get_nanbox_f64());
            nanbox_str(perry_runtime::value::js_jsvalue_to_string(
                value.get_nanbox_f64(),
            ))
        })
        .map_err(EcdhError::Thrown)?;
        string_from_jsvalue(text.to_bits())
    };
    name.and_then(|name| encoding_tag_from_name(&name.to_ascii_lowercase()))
        .map(Some)
        .ok_or(EcdhError::Encoding(value.get_nanbox_f64()))
}

/// The encoding of a string key. As in Node's `Buffer.from`, anything but a
/// non-empty string is UTF-8.
unsafe fn ecdh_input_encoding(value: f64) -> Result<EncodingTag, EcdhError> {
    let Some(name) = js_string_bytes(value.to_bits()) else {
        return Ok(EncodingTag(0));
    };
    if name.is_empty() || name == b"buffer" {
        return Ok(EncodingTag(0));
    }
    std::str::from_utf8(&name)
        .ok()
        .and_then(|name| encoding_tag_from_name(&name.to_ascii_lowercase()))
        .ok_or(EcdhError::Encoding(value))
}

unsafe fn ecdh_format_arg(args: &[f64], idx: usize) -> Result<PointFormat, EcdhError> {
    let value = ecdh_arg(args, idx);
    if perry_runtime::value::js_is_truthy(value) == 0 {
        return Ok(PointFormat::Uncompressed);
    }
    match string_from_jsvalue(value.to_bits()).as_deref() {
        Some("uncompressed") => Ok(PointFormat::Uncompressed),
        Some("compressed") => Ok(PointFormat::Compressed),
        Some("hybrid") => Ok(PointFormat::Hybrid),
        _ => Err(EcdhError::Format(value)),
    }
}

/// The bytes of the `key` argument at `idx`, whose encoding is at `encoding`.
unsafe fn ecdh_key_arg(
    args: &[f64],
    idx: usize,
    encoding: usize,
) -> Result<Zeroizing<Vec<u8>>, EcdhError> {
    let value = ecdh_arg(args, idx);
    if let Some(text) = js_string_bytes(value.to_bits()).map(Zeroizing::new) {
        let tag = ecdh_input_encoding(ecdh_arg(args, encoding))?;
        return Ok(Zeroizing::new(decode_string_bytes_with_tag(&text, tag)));
    }
    super::mac::buffer_source_bytes(value)
        .map(Zeroizing::new)
        .ok_or(EcdhError::KeyType(value))
}

/// `bytes` as a string in `encoding`, or as a Buffer without one.
unsafe fn signature_output(bytes: &[u8], encoding: Option<EncodingTag>) -> f64 {
    match encoding {
        Some(tag) => encode_bytes_with_tag(bytes, tag),
        None => nanbox_ptr(alloc_buffer_from_slice(bytes)),
    }
}

/// Bytes of a Writable `write`/`end` chunk; `end(cb)` passes a callback, not data.
unsafe fn stream_chunk_bytes(arg: Option<f64>) -> Option<Vec<u8>> {
    let arg = arg?;
    let value = JSValue::from_bits(arg.to_bits());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    if value.is_pointer()
        && perry_runtime::closure::is_closure_ptr((value.bits() & 0x0000_FFFF_FFFF_FFFF) as usize)
    {
        return None;
    }
    Some(bytes_from_ptr(arg_ptr(arg)))
}

pub unsafe fn dispatch_sign(handle: i64, method: &str, args: &[f64]) -> f64 {
    let h = match get_handle_mut::<SignHandle>(handle) {
        Some(h) => h,
        None => return f64::from_bits(0x7FFC_0000_0000_0001),
    };
    // Once `.sign()` consumed the handle, Node throws on any further data or
    // `sign`; a bare `end()` feeds nothing and stays allowed (#2963).
    let writes_data = match method {
        "update" | "write" | "sign" => true,
        "end" => stream_chunk_bytes(args.first().copied()).is_some(),
        _ => false,
    };
    if writes_data && h.finalized.load(std::sync::atomic::Ordering::Relaxed) {
        perry_runtime::fs::validate::throw_error_with_code(
            "Not initialised",
            "ERR_CRYPTO_INVALID_STATE",
        );
    }
    match method {
        "update" if !args.is_empty() => {
            let ptr = arg_ptr(args[0]);
            let bytes = bytes_from_ptr(ptr);
            h.data.lock().unwrap().extend_from_slice(&bytes);
            perry_runtime::value::js_nanbox_pointer(handle as i64)
        }
        // Sign and Verify are Writable streams: `write` feeds `update` and
        // returns `true`, `end` feeds an optional last chunk and returns `this`.
        "write" if !args.is_empty() => {
            if let Some(bytes) = stream_chunk_bytes(args.first().copied()) {
                h.data.lock().unwrap().extend_from_slice(&bytes);
            }
            js_bool(true)
        }
        "end" => {
            if let Some(bytes) = stream_chunk_bytes(args.first().copied()) {
                h.data.lock().unwrap().extend_from_slice(&bytes);
            }
            perry_runtime::value::js_nanbox_pointer(handle as i64)
        }
        "sign" if !args.is_empty() => {
            // The handle is consumed by `.sign()` regardless of outcome.
            h.finalized
                .store(true, std::sync::atomic::Ordering::Relaxed);
            let output_encoding = encoding_tag_from_arg(args.get(1).copied());
            let key_bits = args[0].to_bits();
            let pem = match crypto_key_input_to_private_pem(key_bits) {
                Some(pem) => pem,
                None => return f64::from_bits(0x7FFC_0000_0000_0001),
            };
            if let Some(signing_key) = parse_ec_signing_key_pem(&pem) {
                let data = h.data.lock().unwrap().clone();
                let p1363 = key_input_uses_ieee_p1363(key_bits);
                let signature = signing_key.sign(h.alg, &data, p1363).unwrap_or_default();
                return signature_output(&signature, output_encoding);
            }
            let private_key = match parse_rsa_private_key_pem(&pem) {
                Some(key) => key,
                None => return f64::from_bits(0x7FFC_0000_0000_0001),
            };
            let data = h.data.lock().unwrap().clone();
            let signature = if key_input_uses_rsa_pss(key_bits) {
                let salt_len = key_input_pss_salt_len(key_bits, h.alg);
                sign_rsa_pss_data(h.alg, private_key, &data, salt_len)
            } else {
                sign_rsa_data(h.alg, private_key, &data)
            };
            signature_output(&signature, output_encoding)
        }
        _ => f64::from_bits(0x7FFC_0000_0000_0001),
    }
}

pub unsafe fn dispatch_sign_property(handle: i64, property: &str) -> f64 {
    let name_bytes: &'static [u8] = match property {
        "update" => b"update",
        "write" => b"write",
        "end" => b"end",
        "sign" => b"sign",
        _ => return nanbox_undefined(),
    };
    let this_f64 = nanbox_pointer_f64(handle as usize);
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    js_class_method_bind(this_f64, name_bytes.as_ptr(), name_bytes.len())
}

pub unsafe fn dispatch_ecdh(handle: i64, method: &str, args: &[f64]) -> f64 {
    ecdh_call(handle, method, args)
        .and_then(|result| result.into_value())
        .unwrap_or_else(|error| error.throw())
}

unsafe fn ecdh_call(handle: i64, method: &str, args: &[f64]) -> Result<EcdhResult, EcdhError> {
    let undefined = EcdhResult::Value(nanbox_undefined());
    let Some(h) = get_handle_mut::<EcdhHandle>(handle) else {
        return Ok(undefined);
    };
    let curve = h.curve;
    let mut keys = h.keys.lock().unwrap();
    let set_private = |keys: &mut EcdhKeys, key: Zeroizing<Vec<u8>>| {
        keys.public = curve.public_point(&key);
        keys.private = Some(key);
    };

    match method {
        "generateKeys" | "dhGenerateKeys" | "getPublicKey" => {
            if method != "getPublicKey" {
                set_private(&mut keys, curve.generate_scalar());
            }
            let format = ecdh_format_arg(args, 1)?;
            let point = keys
                .public
                .as_deref()
                .ok_or(EcdhError::Failed("Failed to get ECDH public key"))?;
            Ok(EcdhResult::bytes(format.encode(point), args, 0))
        }
        "getPrivateKey" | "dhGetPrivateKey" => {
            let key = keys
                .private
                .as_deref()
                .ok_or(EcdhError::Failed("Failed to get ECDH private key"))?;
            // Node returns the scalar without leading zero bytes.
            let start = key.iter().position(|&b| b != 0).unwrap_or(key.len());
            Ok(EcdhResult::bytes(key[start..].to_vec(), args, 0))
        }
        "setPrivateKey" => {
            let bytes = ecdh_key_arg(args, 0, 1)?;
            let key = curve.checked_scalar(&bytes).ok_or(EcdhError::PrivateKey)?;
            set_private(&mut keys, key);
            Ok(EcdhResult::Value(perry_runtime::value::js_nanbox_pointer(
                handle,
            )))
        }
        // "deprecated" is the bound-method alias for setPublicKey (#1368).
        "setPublicKey" | "deprecated" => {
            let bytes = ecdh_key_arg(args, 0, 1)?;
            keys.public = Some(curve.parse_point(&bytes).ok_or(EcdhError::Point)?);
            Ok(EcdhResult::Value(perry_runtime::value::js_nanbox_pointer(
                handle,
            )))
        }
        "computeSecret" | "dhComputeSecret" => {
            let bytes = ecdh_key_arg(args, 0, 1)?;
            if let Some(private) = keys.private.as_deref() {
                if curve.public_point(private) != keys.public {
                    return Err(EcdhError::KeyPair);
                }
            }
            let peer = curve.parse_point(&bytes).ok_or(EcdhError::PeerKey)?;
            // No key, or a peer at infinity.
            let secret = keys
                .private
                .as_deref()
                .and_then(|private| curve.shared_secret(private, &peer))
                .ok_or(EcdhError::Failed("Failed to compute ECDH key"))?;
            Ok(EcdhResult::Bytes(secret, ecdh_arg(args, 2)))
        }
        _ => Ok(undefined),
    }
}

pub unsafe fn dispatch_ecdh_property(handle: i64, property: &str) -> f64 {
    let name_bytes: &'static [u8] = match property {
        "generateKeys" => b"generateKeys",
        "getPublicKey" => b"getPublicKey",
        "getPrivateKey" => b"dhGetPrivateKey",
        "setPrivateKey" => b"setPrivateKey",
        // #1368: Node deprecated ECDH.setPublicKey (DEP0031) and exposes it
        // via a `deprecate()` wrapper, so its `.name` is "deprecated".
        // `dispatch_ecdh` accepts "deprecated" as a setPublicKey alias so a
        // captured-then-called `const f = ecdh.setPublicKey; f(...)` still
        // dispatches. (DH's setPublicKey is NOT deprecated — keeps its name.)
        "setPublicKey" => b"deprecated",
        "computeSecret" => b"dhComputeSecret",
        _ => return nanbox_undefined(),
    };
    let this_f64 = nanbox_pointer_f64(handle as usize);
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    js_class_method_bind(this_f64, name_bytes.as_ptr(), name_bytes.len())
}

pub unsafe fn dispatch_diffie_hellman(handle: i64, method: &str, args: &[f64]) -> f64 {
    let h = match get_handle_mut::<DiffieHellmanHandle>(handle) {
        Some(h) => h,
        None => return f64::from_bits(0x7FFC_0000_0000_0001),
    };

    match method {
        "generateKeys" => {
            let encoding = arg_string(args, 0);
            let private = {
                let mut private_guard = h.private_key.lock().unwrap();
                match private_guard.as_ref() {
                    Some(private) => private.clone(),
                    None => {
                        let private = dh_random_private_key(&h.prime);
                        *private_guard = Some(private.clone());
                        private
                    }
                }
            };
            let public = dh_public_from_private(&h.prime, &h.generator, &private);
            *h.public_key.lock().unwrap() = Some(public.clone());
            ecdh_output(&public, (!encoding.is_empty()).then_some(encoding.as_str()))
        }
        "computeSecret" | "dhComputeSecret" if !args.is_empty() => {
            let input_encoding = arg_string(args, 1);
            let output_encoding = arg_string(args, 2);
            let other_public = decode_crypto_value(args[0], &input_encoding);
            let private = {
                let mut private_guard = h.private_key.lock().unwrap();
                match private_guard.as_ref() {
                    Some(private) => private.clone(),
                    None => {
                        let private = dh_random_private_key(&h.prime);
                        let public = dh_public_from_private(&h.prime, &h.generator, &private);
                        *h.public_key.lock().unwrap() = Some(public);
                        *private_guard = Some(private.clone());
                        private
                    }
                }
            };
            let secret = dh_secret(&h.prime, &private, &other_public);
            ecdh_output(
                &secret,
                (!output_encoding.is_empty()).then_some(output_encoding.as_str()),
            )
        }
        "getPrime" | "dhGetPrime" => {
            let encoding = arg_string(args, 0);
            ecdh_output(
                &h.prime,
                (!encoding.is_empty()).then_some(encoding.as_str()),
            )
        }
        "getGenerator" | "dhGetGenerator" => {
            let encoding = arg_string(args, 0);
            ecdh_output(
                &h.generator,
                (!encoding.is_empty()).then_some(encoding.as_str()),
            )
        }
        "getPublicKey" | "dhGetPublicKey" => {
            let encoding = arg_string(args, 0);
            let public = {
                let public_guard = h.public_key.lock().unwrap();
                public_guard.as_ref().cloned()
            }
            .or_else(|| {
                h.private_key
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|private| dh_public_from_private(&h.prime, &h.generator, private))
            })
            .unwrap_or_default();
            ecdh_output(&public, (!encoding.is_empty()).then_some(encoding.as_str()))
        }
        "getPrivateKey" | "dhGetPrivateKey" => {
            let encoding = arg_string(args, 0);
            let private = h
                .private_key
                .lock()
                .unwrap()
                .as_ref()
                .cloned()
                .unwrap_or_default();
            ecdh_output(
                &private,
                (!encoding.is_empty()).then_some(encoding.as_str()),
            )
        }
        "setPrivateKey" if !args.is_empty() => {
            let encoding = arg_string(args, 1);
            let private = decode_crypto_value(args[0], &encoding);
            *h.private_key.lock().unwrap() = Some(private);
            f64::from_bits(JSValue::undefined().bits())
        }
        "setPublicKey" if !args.is_empty() => {
            let encoding = arg_string(args, 1);
            let public = decode_crypto_value(args[0], &encoding);
            *h.public_key.lock().unwrap() = Some(public);
            f64::from_bits(JSValue::undefined().bits())
        }
        "verifyError" => 0.0,
        _ => f64::from_bits(0x7FFC_0000_0000_0001),
    }
}

pub unsafe fn dispatch_diffie_hellman_property(handle: i64, property: &str) -> f64 {
    if property == "verifyError" {
        return 0.0;
    }
    let name_bytes: &'static [u8] = match property {
        "generateKeys" => b"dhGenerateKeys",
        "computeSecret" => b"dhComputeSecret",
        "getPrime" => b"dhGetPrime",
        "getGenerator" => b"dhGetGenerator",
        "getPublicKey" => b"dhGetPublicKey",
        "getPrivateKey" => b"dhGetPrivateKey",
        "setPublicKey" => b"setPublicKey",
        "setPrivateKey" => b"setPrivateKey",
        _ => return nanbox_undefined(),
    };
    let this_f64 = nanbox_pointer_f64(handle as usize);
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    js_class_method_bind(this_f64, name_bytes.as_ptr(), name_bytes.len())
}

pub unsafe fn dispatch_verify(handle: i64, method: &str, args: &[f64]) -> f64 {
    let h = match get_handle_mut::<VerifyHandle>(handle) {
        Some(h) => h,
        None => return f64::from_bits(0x7FFC_0000_0000_0001),
    };
    // Once `.verify()` consumed the handle, Node throws on any further data or
    // `verify`; a bare `end()` feeds nothing and stays allowed (#2963).
    let writes_data = match method {
        "update" | "write" | "verify" => true,
        "end" => stream_chunk_bytes(args.first().copied()).is_some(),
        _ => false,
    };
    if writes_data && h.finalized.load(std::sync::atomic::Ordering::Relaxed) {
        perry_runtime::fs::validate::throw_error_with_code(
            "Not initialised",
            "ERR_CRYPTO_INVALID_STATE",
        );
    }
    match method {
        "update" if !args.is_empty() => {
            let ptr = arg_ptr(args[0]);
            let bytes = bytes_from_ptr(ptr);
            h.data.lock().unwrap().extend_from_slice(&bytes);
            perry_runtime::value::js_nanbox_pointer(handle as i64)
        }
        // Sign and Verify are Writable streams: `write` feeds `update` and
        // returns `true`, `end` feeds an optional last chunk and returns `this`.
        "write" if !args.is_empty() => {
            if let Some(bytes) = stream_chunk_bytes(args.first().copied()) {
                h.data.lock().unwrap().extend_from_slice(&bytes);
            }
            js_bool(true)
        }
        "end" => {
            if let Some(bytes) = stream_chunk_bytes(args.first().copied()) {
                h.data.lock().unwrap().extend_from_slice(&bytes);
            }
            perry_runtime::value::js_nanbox_pointer(handle as i64)
        }
        "verify" if args.len() >= 2 => {
            // The handle is consumed by `.verify()` regardless of outcome.
            h.finalized
                .store(true, std::sync::atomic::Ordering::Relaxed);
            let key_bits = args[0].to_bits();
            // Node applies `signatureEncoding` only to string signatures.
            // Buffer inputs keep their bytes and ignore even an invalid third
            // argument. A string with no encoding defaults to UTF-8.
            let sig_bytes = if let Some(signature) = js_string_bytes(args[1].to_bits()) {
                let encoding =
                    encoding_tag_from_arg(args.get(2).copied()).unwrap_or(EncodingTag(0));
                decode_string_bytes_with_tag(&signature, encoding)
            } else {
                bytes_from_ptr(arg_ptr(args[1]))
            };
            let pem = match crypto_key_input_to_public_pem(key_bits) {
                Some(pem) => pem,
                None => return js_bool(false),
            };
            if let Some(public_key) = parse_ec_public_key_pem(&pem) {
                let data = h.data.lock().unwrap().clone();
                let p1363 = key_input_uses_ieee_p1363(key_bits);
                return js_bool(public_key.verify(h.alg, &data, &sig_bytes, p1363));
            }
            let public_key = match parse_rsa_public_key_pem(&pem) {
                Some(key) => key,
                None => return js_bool(false),
            };
            if key_input_uses_rsa_pss(key_bits) {
                let signature = match RsaPssSignature::from_bytes_with_max_len(
                    sig_bytes.as_slice(),
                    RSA_MAX_SIGNATURE_LEN,
                ) {
                    Ok(sig) => sig,
                    Err(_) => return js_bool(false),
                };
                let data = h.data.lock().unwrap().clone();
                let salt_len = key_input_pss_salt_len(key_bits, h.alg);
                return js_bool(verify_rsa_pss_data(
                    h.alg, public_key, &data, &signature, salt_len,
                ));
            }
            let signature = match RsaPkcs1v15Signature::from_bytes_with_max_len(
                sig_bytes.as_slice(),
                RSA_MAX_SIGNATURE_LEN,
            ) {
                Ok(sig) => sig,
                Err(_) => return js_bool(false),
            };
            let data = h.data.lock().unwrap().clone();
            js_bool(verify_rsa_data(h.alg, public_key, &data, &signature))
        }
        _ => f64::from_bits(0x7FFC_0000_0000_0001),
    }
}

pub unsafe fn dispatch_verify_property(handle: i64, property: &str) -> f64 {
    let name_bytes: &'static [u8] = match property {
        "update" => b"update",
        "write" => b"write",
        "end" => b"end",
        "verify" => b"verify",
        _ => return nanbox_undefined(),
    };
    let this_f64 = nanbox_pointer_f64(handle as usize);
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    js_class_method_bind(this_f64, name_bytes.as_ptr(), name_bytes.len())
}

#[cfg(test)]
mod statics2_tests {
    use super::*;
    #[test]
    fn statics2_convert_key_invalid_point_throws() {
        unsafe {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let key = scope.root_nanbox_f64(nanbox_ptr(alloc_buffer_from_slice(&[1])));
            let curve = scope.root_nanbox_f64(perry_runtime::js_nanbox_string(
                js_string_from_bytes(b"prime256v1".as_ptr(), 10) as i64,
            ));
            let u = f64::from_bits(0x7FFC_0000_0000_0001);
            let error = perry_runtime::exception::catch_js_throw(|| {
                js_crypto_ecdh_convert_key(key.get_nanbox_f64(), curve.get_nanbox_f64(), u, u, u)
            });
            let error = scope.root_nanbox_f64(error.expect_err("invalid point must throw"));
            let name = js_string_from_bytes(b"code".as_ptr(), 4);
            let code = perry_runtime::js_object_get_field_by_name(
                perry_runtime::js_nanbox_get_pointer(error.get_nanbox_f64()) as *const ObjectHeader,
                name,
            );
            assert_eq!(
                bytes_from_ptr(perry_runtime::js_get_string_pointer_unified(f64::from_bits(
                    code.bits()
                )) as i64),
                b"ERR_CRYPTO_OPERATION_FAILED"
            );
        }
    }
    #[test]
    fn statics2_convert_key_empty_matches_openssl() {
        unsafe {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let empty = scope.root_nanbox_f64(nanbox_ptr(alloc_buffer_from_slice(&[])));
            let curve = scope.root_nanbox_f64(perry_runtime::js_nanbox_string(
                js_string_from_bytes(b"prime256v1".as_ptr(), 10) as i64,
            ));
            let u = f64::from_bits(0x7FFC_0000_0000_0001);
            let result =
                js_crypto_ecdh_convert_key(empty.get_nanbox_f64(), curve.get_nanbox_f64(), u, u, u);
            assert!(JSValue::from_bits(result.to_bits()).is_any_string());
            assert!(
                bytes_from_ptr(perry_runtime::js_get_string_pointer_unified(result) as i64)
                    .is_empty()
            );
        }
    }
}
