use super::*;

fn is_undefined(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn validate_size(size: f64) -> usize {
    perry_runtime::validators::validate_int32(size, "size", 1, i32::MAX) as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_prime_sync(
    size_bits: f64,
    options_bits: f64,
) -> f64 {
    use perry_runtime::validators::{validate_boolean, validate_object};
    let size = validate_size(size_bits);
    if !is_undefined(options_bits) {
        validate_object(options_bits, "options");
    }
    // Reading an option can run a getter, which can collect.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options_bits);
    let option = |name: &[u8]| {
        let value = object_field_value(options.get_nanbox_f64().to_bits(), name);
        scope.root_nanbox_f64(f64::from_bits(value.bits()))
    };
    let [safe, bigint, add, rem] = [&b"safe"[..], b"bigint", b"add", b"rem"].map(option);
    let flag = |value: f64, name: &str| {
        if is_undefined(value) {
            return false;
        }
        validate_boolean(value, name);
        JSValue::from_bits(value.to_bits()).as_bool()
    };
    let safe = flag(safe.get_nanbox_f64(), "options.safe");
    let bigint = flag(bigint.get_nanbox_f64(), "options.bigint");
    let number = |value: f64, name: &str| {
        (!is_undefined(value)).then(|| RsaBigUint::from_bytes_be(&unsigned_argument(value, name)))
    };
    let add = number(add.get_nanbox_f64(), "options.add");
    let rem = number(rem.get_nanbox_f64(), "options.rem");
    if let Some(add) = &add {
        let refuse = |message| {
            perry_runtime::fs::validate::throw_range_error_named(message, "ERR_OUT_OF_RANGE")
        };
        if bit_length(add) > size {
            refuse("invalid options.add");
        }
        if rem.as_ref().is_some_and(|rem| rem >= add) {
            refuse("invalid options.rem");
        }
    }
    let Some(prime) = generate_prime_biguint(size, safe, add, rem) else {
        return buffer_value(&[]);
    };
    if bigint {
        biguint_value(&prime)
    } else {
        buffer_value(&biguint_to_be_bytes(&prime, size))
    }
}

fn check_prime_options(options: f64) {
    if is_undefined(options) {
        return;
    }
    perry_runtime::validators::validate_object(options, "options");
    let checks = unsafe { object_field_value(options.to_bits(), b"checks") };
    if !checks.is_undefined() {
        let checks = f64::from_bits(checks.bits());
        perry_runtime::validators::validate_int32(checks, "options.checks", 0, i32::MAX);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_check_prime_sync(
    candidate_bits: f64,
    options_bits: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let candidate = scope.root_nanbox_f64(candidate_bits);
    check_unsigned_argument(candidate_bits, "candidate");
    check_prime_options(options_bits);
    let candidate = unsigned_argument(candidate.get_nanbox_f64(), "candidate");
    js_bool(super::dh_math::is_prime(&candidate))
}

/// The options and callback of `(value[, options], callback)`.
fn options_and_callback(options: f64, callback: f64) -> (f64, f64) {
    let pointer = perry_runtime::value::js_nanbox_get_pointer(options);
    let (options, callback) = if perry_runtime::closure::is_closure_ptr(pointer as usize) {
        (nanbox_undefined(), options)
    } else {
        (options, callback)
    };
    perry_runtime::validators::validate_function(callback, "callback");
    (options, callback)
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_prime_async(
    size_bits: f64,
    options_bits: f64,
    callback_bits: f64,
) -> f64 {
    validate_size(size_bits);
    let (options, callback) = options_and_callback(options_bits, callback_bits);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let value = js_crypto_generate_prime_sync(size_bits, options);
    schedule_node_style_callback2(
        callback.get_nanbox_f64(),
        f64::from_bits(JSValue::undefined().bits()),
        value,
        "RANDOMPRIMEREQUEST",
    );
    f64::from_bits(JSValue::undefined().bits())
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_check_prime_async(
    candidate_bits: f64,
    options_bits: f64,
    callback_bits: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let candidate = scope.root_nanbox_f64(candidate_bits);
    check_unsigned_argument(candidate_bits, "candidate");
    let (options, callback) = options_and_callback(options_bits, callback_bits);
    let callback = scope.root_nanbox_f64(callback);
    check_prime_options(options);
    let candidate = unsigned_argument(candidate.get_nanbox_f64(), "candidate");
    super::kdf::submit_with_callback(
        callback.get_nanbox_f64(),
        move || super::dh_math::is_prime(&candidate),
        |delivery, callback| {
            use perry_runtime::turnloop_pool::Delivery;
            let (error, prime) = match delivery {
                Delivery::Done(prime) => (nanbox_undefined(), js_bool(prime)),
                Delivery::Cancelled | Delivery::Failed(_) => {
                    const MESSAGE: &str = "checkPrime failed";
                    const CODE: &str = "ERR_CRYPTO_OPERATION_FAILED";
                    let error = perry_runtime::error::js_error_value_with_code(
                        MESSAGE.as_ptr(),
                        MESSAGE.len(),
                        CODE.as_ptr(),
                        CODE.len(),
                        0,
                    );
                    (error, nanbox_undefined())
                }
            };
            schedule_node_style_callback2(callback, error, prime, "CHECKPRIMEREQUEST");
        },
    );
    nanbox_undefined()
}

unsafe fn buffer_value(bytes: &[u8]) -> f64 {
    let buf = alloc_buffer_from_slice(bytes);
    if buf.is_null() {
        f64::from_bits(JSValue::undefined().bits())
    } else {
        f64::from_bits(JSValue::pointer(buf as *const u8).bits())
    }
}

fn biguint_value(value: &RsaBigUint) -> f64 {
    let decimal = value.to_string();
    let ptr = perry_runtime::bigint::js_bigint_from_string(decimal.as_ptr(), decimal.len() as u32);
    perry_runtime::value::js_nanbox_bigint(ptr as i64)
}

fn biguint_to_be_bytes(value: &RsaBigUint, bits: usize) -> Vec<u8> {
    let len = ((bits.max(1) + 7) / 8).max(1);
    let mut bytes = value.to_bytes_be();
    if bytes.len() > len {
        bytes = bytes[bytes.len() - len..].to_vec();
    } else if bytes.len() < len {
        let mut padded = vec![0; len - bytes.len()];
        padded.extend_from_slice(&bytes);
        bytes = padded;
    }
    bytes
}

/// `None` for a negative value.
fn runtime_bigint_bytes(value: &JSValue) -> Option<Vec<u8>> {
    let ptr = value.as_bigint_ptr();
    if ptr.is_null() {
        return Some(Vec::new());
    }
    unsafe {
        let ptr = perry_runtime::bigint::clean_bigint_ptr(ptr);
        if ptr.is_null() {
            return Some(Vec::new());
        }
        let limbs = perry_runtime::bigint::BigIntHeader::all_limbs(ptr);
        if limbs[limbs.len() - 1] & (1u64 << 63) != 0 {
            return None;
        }
        let mut bytes = Vec::with_capacity(limbs.len() * 8);
        for limb in limbs.iter().rev() {
            bytes.extend_from_slice(&limb.to_be_bytes());
        }
        let first_non_zero = bytes
            .iter()
            .position(|&b| b != 0)
            .unwrap_or(bytes.len() - 1);
        Some(bytes[first_non_zero..].to_vec())
    }
}

/// Rejects a value [`unsigned_argument`] does not take, and keeps none of its
/// bytes: a later argument can throw, which skips destructors.
unsafe fn check_unsigned_argument(value: f64, name: &str) {
    drop(unsigned_argument(value, name));
}

/// The big-endian bytes of the unsigned integer argument `name`: a bigint, or
/// the bytes themselves. Any other value throws.
unsafe fn unsigned_argument(value: f64, name: &str) -> Vec<u8> {
    use perry_runtime::validators::{throw_invalid_arg_type, throw_out_of_range};
    let js = JSValue::from_bits(value.to_bits());
    if js.is_bigint() {
        return runtime_bigint_bytes(&js)
            .unwrap_or_else(|| throw_out_of_range(name, ">= 0", &super::mac::inspected(value)));
    }
    super::mac::buffer_source_bytes(value).unwrap_or_else(|| {
        throw_invalid_arg_type(
            name,
            "of type bigint or an instance of ArrayBuffer, TypedArray, Buffer, or DataView",
            value,
        )
    })
}

#[cfg(any(target_os = "wasi", test))]
fn is_even_biguint(value: &RsaBigUint) -> bool {
    value.to_bytes_be().last().copied().unwrap_or(0) & 1 == 0
}

fn is_prime_biguint(n: &RsaBigUint) -> bool {
    super::dh_math::is_prime(&n.to_bytes_be())
}

/// Miller-Rabin for the platform without OpenSSL. The bases are random: a
/// composite can be built to pass any fixed ones.
#[cfg(any(target_os = "wasi", test))]
pub(super) fn is_probable_prime(n: &RsaBigUint) -> bool {
    let two = RsaBigUint::from(2u32);
    if n < &two {
        return false;
    }
    for p in [2u32, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37] {
        let p_big = RsaBigUint::from(p);
        if n == &p_big {
            return true;
        }
        if n % &p_big == RsaBigUint::from(0u32) {
            return false;
        }
    }

    let one = RsaBigUint::from(1u32);
    let n_minus_one = n - &one;
    let mut d = n_minus_one.clone();
    let mut rounds = 0usize;
    while is_even_biguint(&d) {
        d >>= 1;
        rounds += 1;
    }

    let mut random = vec![0u8; n.to_bytes_be().len() + 8];
    for _ in 0..64 {
        rand::rng().fill_bytes(&mut random);
        // From 2 to n - 2.
        let base = RsaBigUint::from_bytes_be(&random) % (n - 3u32) + &two;
        let mut x = base.modpow(&d, n);
        if x == one || x == n_minus_one {
            continue;
        }
        let mut composite = true;
        for _ in 1..rounds {
            x = x.modpow(&two, n);
            if x == n_minus_one {
                composite = false;
                break;
            }
        }
        if composite {
            return false;
        }
    }
    true
}

fn bit_length(value: &RsaBigUint) -> usize {
    let bytes = value.to_bytes_be();
    let Some(first) = bytes.first() else {
        return 0;
    };
    (bytes.len() - 1) * 8 + (8 - first.leading_zeros() as usize)
}

fn generate_candidate_bytes(bits: usize) -> Vec<u8> {
    let len = ((bits + 7) / 8).max(1);
    let mut bytes = vec![0; len];
    rand::rng().fill_bytes(&mut bytes);
    let excess = len * 8 - bits;
    if excess > 0 {
        bytes[0] &= 0xffu8 >> excess;
    }
    bytes[0] |= 1u8 << (7 - excess);
    bytes[len - 1] |= 1;
    bytes
}

fn adjust_congruence(
    value: RsaBigUint,
    bits: usize,
    safe: bool,
    add: Option<&RsaBigUint>,
    rem: Option<&RsaBigUint>,
) -> Option<RsaBigUint> {
    let Some(add) = add else {
        return Some(value);
    };
    if add == &RsaBigUint::from(0u32) {
        return None;
    }
    let default = RsaBigUint::from(if safe { 3u32 } else { 1 });
    let delta = (rem.unwrap_or(&default) + add - &value % add) % add;
    let adjusted = value + delta;
    (bit_length(&adjusted) <= bits).then_some(adjusted)
}

pub(super) fn generate_prime_biguint(
    bits: usize,
    safe: bool,
    add: Option<RsaBigUint>,
    rem: Option<RsaBigUint>,
) -> Option<RsaBigUint> {
    if bits == 0 || bits > perry_runtime::bigint::BIGINT_LIMBS * 64 {
        return None;
    }
    for _ in 0..1_000_000 {
        let candidate = RsaBigUint::from_bytes_be(&generate_candidate_bytes(bits));
        let Some(candidate) = adjust_congruence(candidate, bits, safe, add.as_ref(), rem.as_ref())
        else {
            return None;
        };
        if !is_prime_biguint(&candidate) {
            continue;
        }
        if safe {
            let sophie = (&candidate - RsaBigUint::from(1u32)) >> 1;
            if !is_prime_biguint(&sophie) {
                continue;
            }
        }
        return Some(candidate);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fallback_primality_test_agrees_with_the_backend() {
        for n in 0u32..5_000 {
            let n = RsaBigUint::from(n);
            assert_eq!(is_probable_prime(&n), is_prime_biguint(&n), "{n}");
        }
        // A composite that passes for the twelve smallest prime bases.
        let composite = RsaBigUint::from(318_665_857_834_031_151_167_461u128);
        assert!(!is_probable_prime(&composite));
        assert!(!is_prime_biguint(&composite));
        assert!(is_probable_prime(
            &((RsaBigUint::from(1u32) << 521usize) - 1u32)
        ));
    }
}
