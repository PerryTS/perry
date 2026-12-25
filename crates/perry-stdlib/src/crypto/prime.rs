use super::*;

fn is_undefined(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

/// Any object but an array or a function, as in Node.
fn validate_options(options: f64) {
    let js = JSValue::from_bits(options.to_bits());
    let array = JSValue::from_bits(perry_runtime::array::js_array_is_array(options).to_bits());
    let symbol = unsafe { perry_runtime::symbol::js_is_symbol(options) } != 0;
    if !js.is_pointer() || symbol || js_is_function(options) || array.as_bool() {
        perry_runtime::validators::throw_invalid_arg_type("options", "of type object", options);
    }
}

fn validate_size(size: f64) -> usize {
    perry_runtime::validators::validate_int32(size, "size", 1, i32::MAX) as usize
}

const BITS_TOO_SMALL: KeyRefusal = (
    "error:01800076:bignum routines::bits too small",
    "ERR_OSSL_BN_BITS_TOO_SMALL",
);
const DIV_BY_ZERO: KeyRefusal = (
    "error:01800067:bignum routines::div by zero",
    "ERR_OSSL_BN_DIV_BY_ZERO",
);
const PRIME_FAILED: KeyRefusal = ("Prime generation failed", "ERR_CRYPTO_OPERATION_FAILED");

/// The checked arguments of `generatePrime`.
struct PrimeRequest {
    size: usize,
    safe: bool,
    bigint: bool,
    add: Option<Vec<u8>>,
    rem: Option<Vec<u8>>,
}

impl PrimeRequest {
    fn of_size(size: usize) -> Self {
        Self {
            size,
            safe: false,
            bigint: false,
            add: None,
            rem: None,
        }
    }

    unsafe fn read(size: usize, options: f64) -> Self {
        use perry_runtime::validators::validate_boolean;
        validate_options(options);
        // Reading an option can run a getter, which can collect.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let options = scope.root_nanbox_f64(options);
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
        let number =
            |value: f64, name: &str| (!is_undefined(value)).then(|| unsigned_argument(value, name));
        let safe = flag(safe.get_nanbox_f64(), "options.safe");
        let bigint = flag(bigint.get_nanbox_f64(), "options.bigint");
        // Both are checked before either is kept: a throw does not run drops.
        for (value, name) in [(&add, "options.add"), (&rem, "options.rem")] {
            if !is_undefined(value.get_nanbox_f64()) {
                check_unsigned_argument(value.get_nanbox_f64(), name);
            }
        }
        let request = Self {
            size,
            safe,
            bigint,
            add: number(add.get_nanbox_f64(), "options.add"),
            rem: number(rem.get_nanbox_f64(), "options.rem"),
        };
        if let Some(message) = request.residue_error() {
            drop(request);
            perry_runtime::fs::validate::throw_range_error_named(message, "ERR_OUT_OF_RANGE");
        }
        request
    }

    fn residue_error(&self) -> Option<&'static str> {
        let add = RsaBigUint::from_bytes_be(self.add.as_deref()?);
        if bit_length(&add) > self.size {
            return Some("invalid options.add");
        }
        let rem = RsaBigUint::from_bytes_be(self.rem.as_deref()?);
        (rem >= add).then_some("invalid options.rem")
    }

    /// The prime at the width of `size`. The size limits are OpenSSL's.
    fn generate(&self) -> Result<Vec<u8>, KeyRefusal> {
        let no_safe_prime = self.add.is_none() && self.safe && self.size < 6 && self.size != 3;
        if self.size < 2 || no_safe_prime {
            return Err(BITS_TOO_SMALL);
        }
        let add = self.add.as_deref();
        if add.is_some_and(|add| add.iter().all(|&byte| byte == 0)) {
            return Err(DIV_BY_ZERO);
        }
        // OpenSSL ignores `rem` without `add`.
        let rem = add.and(self.rem.as_deref());
        super::dh_math::generate_prime(self.size, self.safe, add, rem).ok_or(PRIME_FAILED)
    }
}

unsafe fn prime_value(prime: &[u8], bigint: bool) -> f64 {
    if bigint {
        biguint_value(&RsaBigUint::from_bytes_be(prime))
    } else {
        use perry_runtime::buffer::bytes::{from_slice, Brand};
        from_slice(Brand::ArrayBuffer, prime)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_prime_sync(
    size_bits: f64,
    options_bits: f64,
) -> f64 {
    let size = validate_size(size_bits);
    let request = if is_undefined(options_bits) {
        PrimeRequest::of_size(size)
    } else {
        PrimeRequest::read(size, options_bits)
    };
    let bigint = request.bigint;
    let prime = request.generate();
    drop(request);
    match prime {
        Ok(prime) => prime_value(&prime, bigint),
        Err(refusal) => throw_key_refusal(refusal),
    }
}

fn check_prime_options(options: f64) {
    if is_undefined(options) {
        return;
    }
    validate_options(options);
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

/// The options, when given, and the callback of `(value[, options], callback)`.
fn options_and_callback(options: f64, callback: f64) -> (Option<f64>, f64) {
    let pointer = perry_runtime::value::js_nanbox_get_pointer(options);
    let (options, callback) = if perry_runtime::closure::is_closure_ptr(pointer as usize) {
        (None, options)
    } else {
        (Some(options), callback)
    };
    perry_runtime::validators::validate_function(callback, "callback");
    (options, callback)
}

/// Runs `work` on the pool and calls `callback(error, value)` with its result.
fn submit_prime_job<T: Send + 'static>(
    callback: f64,
    request: &'static str,
    schedule: unsafe fn(f64, f64, f64, &'static str),
    work: impl FnOnce() -> Result<T, KeyRefusal> + Send + 'static,
    value: impl FnOnce(T) -> f64 + 'static,
) {
    super::kdf::submit_with_callback(callback, work, move |delivery, callback| {
        use perry_runtime::turnloop_pool::Delivery;
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let callback = scope.root_nanbox_f64(callback);
        let result = match delivery {
            Delivery::Done(result) => result,
            Delivery::Cancelled | Delivery::Failed(_) => Err(PRIME_FAILED),
        };
        let (error, value) = match result {
            Ok(result) => (nanbox_undefined(), value(result)),
            Err((message, code)) => {
                let error = unsafe {
                    perry_runtime::error::js_error_value_with_code(
                        message.as_ptr(),
                        message.len(),
                        code.as_ptr(),
                        code.len(),
                        0,
                    )
                };
                (error, nanbox_undefined())
            }
        };
        unsafe { schedule(callback.get_nanbox_f64(), error, value, request) };
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_prime_async(
    size_bits: f64,
    options_bits: f64,
    callback_bits: f64,
) -> f64 {
    let size = validate_size(size_bits);
    let (options, callback) = options_and_callback(options_bits, callback_bits);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let request = match options {
        Some(options) => PrimeRequest::read(size, options),
        None => PrimeRequest::of_size(size),
    };
    let bigint = request.bigint;
    submit_prime_job(
        callback.get_nanbox_f64(),
        "RANDOMPRIMEREQUEST",
        schedule_plain_callback2,
        move || request.generate(),
        move |prime| unsafe { prime_value(&prime, bigint) },
    );
    nanbox_undefined()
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
    check_prime_options(options.unwrap_or_else(nanbox_undefined));
    let candidate = unsigned_argument(candidate.get_nanbox_f64(), "candidate");
    submit_prime_job(
        callback.get_nanbox_f64(),
        "CHECKPRIMEREQUEST",
        schedule_node_style_callback2,
        move || Ok(super::dh_math::is_prime(&candidate)),
        js_bool,
    );
    nanbox_undefined()
}

fn biguint_value(value: &RsaBigUint) -> f64 {
    let decimal = value.to_string();
    let ptr = perry_runtime::bigint::js_bigint_from_string(decimal.as_ptr(), decimal.len() as u32);
    perry_runtime::value::js_nanbox_bigint(ptr as i64)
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

#[cfg(any(target_os = "wasi", test))]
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

#[cfg(any(target_os = "wasi", test))]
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

/// [`super::dh_math::generate_prime`] for the platform without OpenSSL. It gives
/// up after a million candidates.
#[cfg(any(target_os = "wasi", test))]
pub(super) fn generate_prime(
    bits: usize,
    safe: bool,
    add: Option<&[u8]>,
    rem: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let add = add.map(RsaBigUint::from_bytes_be);
    let rem = rem.map(RsaBigUint::from_bytes_be);
    let rem = rem.unwrap_or_else(|| RsaBigUint::from(if safe { 3u32 } else { 1 }));
    for _ in 0..1_000_000 {
        let mut candidate = RsaBigUint::from_bytes_be(&generate_candidate_bytes(bits));
        if let Some(add) = &add {
            candidate = &candidate - &candidate % add + &rem;
        }
        let half = || &candidate >> 1usize;
        if bit_length(&candidate) == bits
            && is_prime_biguint(&candidate)
            && (!safe || is_prime_biguint(&half()))
        {
            return Some(super::bigint_to_padded_bytes(&candidate, bits.div_ceil(8)));
        }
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

    #[test]
    fn the_fallback_generator_keeps_the_size_and_the_residue() {
        for (bits, safe, add, rem) in [
            (8, false, 200u32, 11u32),
            (64, true, 12, 11),
            (2, false, 2, 1),
        ] {
            let number = |n: u32| n.to_be_bytes();
            let prime = generate_prime(bits, safe, Some(&number(add)), Some(&number(rem))).unwrap();
            assert_eq!(prime.len(), bits.div_ceil(8));
            let prime = RsaBigUint::from_bytes_be(&prime);
            assert_eq!(bit_length(&prime), bits);
            assert!(&prime % add == RsaBigUint::from(rem));
            assert!(is_prime_biguint(&prime));
        }
        // 2 modulo 4 names no prime of this size.
        assert!(generate_prime(8, false, Some(&[4]), Some(&[2])).is_none());
    }
}
