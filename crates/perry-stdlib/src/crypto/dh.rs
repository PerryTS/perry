//! `crypto.DiffieHellman` and `crypto.DiffieHellmanGroup`.
use super::dh_groups::Group;
use super::dh_math::{is_prime, mod_exp};
use super::dh_params::{MODULUS_BITS, dh_parameters};
use super::ecdh::{EcdhError as DhError, EcdhResult as DhResult, ecdh_arg, ecdh_key_arg};
use super::*;
use perry_runtime::fs::validate::{throw_error_with_code, throw_type_error_with_code};

// The flags of `verifyError`.
const NOT_PRIME: u32 = 1;
const NOT_SAFE_PRIME: u32 = 2;
const NOT_SUITABLE_GENERATOR: u32 = 8;
const MODULUS_TOO_SMALL: u32 = 128;
const MODULUS_TOO_LARGE: u32 = 256;

/// `bytes` as an integer: without leading zeros.
pub(super) fn integer(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    &bytes[start..]
}

pub(super) fn bit_length(number: &[u8]) -> usize {
    number
        .first()
        .map_or(0, |first| number.len() * 8 - first.leading_zeros() as usize)
}

/// Compares integers without leading zeros.
pub(super) fn is_less(a: &[u8], b: &[u8]) -> bool {
    (a.len(), a) < (b.len(), b)
}

fn minus_one(number: &[u8]) -> Vec<u8> {
    let one = RsaBigUint::from(1u32);
    let number = RsaBigUint::from_bytes_be(number);
    if number < one {
        return Vec::new();
    }
    integer(&(number - one).to_bytes_be()).to_vec()
}

fn is_odd(number: &[u8]) -> bool {
    number.last().is_some_and(|last| last & 1 == 1)
}

fn verify_error(prime: &[u8], generator: &[u8]) -> u32 {
    let last = minus_one(prime);
    let mut flags = 0;
    if !is_odd(prime) {
        flags |= NOT_PRIME;
    }
    if matches!(generator, [] | [1]) || !is_less(generator, &last) {
        flags |= NOT_SUITABLE_GENERATOR;
    }
    if bit_length(prime) < *MODULUS_BITS.start() {
        flags |= MODULUS_TOO_SMALL;
    }
    if bit_length(prime) > *MODULUS_BITS.end() {
        flags |= MODULUS_TOO_LARGE;
    }
    if Group::by_prime(prime).is_none() {
        if !is_prime(prime) {
            flags |= NOT_PRIME;
        } else if !is_prime(&(RsaBigUint::from_bytes_be(&last) >> 1usize).to_bytes_be()) {
            flags |= NOT_SAFE_PRIME;
        }
    }
    flags
}

/// A private key as OpenSSL draws it: an exponent of a fixed bit length.
fn random_private_key(prime: &[u8], generator: &[u8]) -> Zeroizing<Vec<u8>> {
    let bits = Group::by_prime(prime)
        .filter(|_| generator == [2])
        .and_then(Group::private_bits)
        .unwrap_or(bit_length(prime) - 2);
    let mut key = Zeroizing::new(vec![0u8; bits.div_ceil(8)]);
    rand::rng().fill_bytes(&mut key);
    let top = (bits - 1) % 8;
    key[0] = (key[0] & ((1 << top) - 1)) | (1 << top);
    // 2 generates the whole group of such a prime, so the public key would
    // tell the exponent's lowest bit.
    if generator == [2] && prime.last().is_some_and(|last| last % 8 == 3) {
        *key.last_mut().expect("a key has bytes") &= !1;
    }
    key
}

/// Whether OpenSSL computes with `prime` as a modulus.
fn is_usable(prime: &[u8]) -> bool {
    MODULUS_BITS.contains(&bit_length(prime)) && is_odd(prime)
}

unsafe fn register(prime: Vec<u8>, generator: Vec<u8>, is_group: bool) -> f64 {
    super::ecdh::register_key_agreement(DiffieHellmanHandle {
        prime,
        generator,
        is_group,
        verify_error: Default::default(),
        keys: Default::default(),
    })
}

/// `crypto.createDiffieHellman(sizeOrKey[, keyEncoding][, generator][,
/// generatorEncoding])`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_crypto_create_diffie_hellman(
    size_or_key: f64,
    second: f64,
    third: f64,
    fourth: f64,
) -> f64 {
    let (prime, generator) = dh_parameters([size_or_key, second, third, fourth]);
    register(prime, generator, false)
}

/// `crypto.getDiffieHellman(name)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_crypto_get_diffie_hellman(name: f64) -> f64 {
    if !JSValue::from_bits(name.to_bits()).is_any_string() {
        throw_type_error_with_code("Group name must be a string", "ERR_INVALID_ARG_TYPE");
    }
    let group = string_from_jsvalue(name.to_bits()).and_then(|name| Group::by_name(&name));
    let Some(group) = group else {
        throw_error_with_code("Unknown DH group", "ERR_CRYPTO_UNKNOWN_DH_GROUP");
    };
    register(group.prime(), vec![2], true)
}

/// Whether `name`, as a program writes it or as a detached method carries it,
/// is a method of the DiffieHellman object `handle`. `None` leaves the name to
/// the other handles; `Some(false)` is a setter, which a group lacks.
pub fn diffie_hellman_method(handle: i64, name: &str) -> Option<bool> {
    let setter = match name {
        "generateKeys" | "dhGenerateKeys" | "computeSecret" | "dhComputeSecret" | "getPrime"
        | "dhGetPrime" | "getGenerator" | "dhGetGenerator" | "getPublicKey" | "dhGetPublicKey"
        | "getPrivateKey" | "dhGetPrivateKey" => false,
        "setPublicKey" | "setPrivateKey" => true,
        _ => return None,
    };
    crate::common::with_handle::<DiffieHellmanHandle, bool, _>(handle, |h| !(setter && h.is_group))
}

/// # Safety
/// `args` holds live values of the calling agent.
pub unsafe fn dispatch_diffie_hellman(handle: i64, method: &str, args: &[f64]) -> f64 {
    dh_call(handle, method, args)
        .and_then(|result| result.into_value())
        .unwrap_or_else(|error| error.throw())
}

unsafe fn dh_call(handle: i64, method: &str, args: &[f64]) -> Result<DhResult, DhError> {
    let Some(h) = get_handle_mut::<DiffieHellmanHandle>(handle) else {
        return Ok(DhResult::Value(nanbox_undefined()));
    };
    let this = DhResult::Value(perry_runtime::value::js_nanbox_pointer(handle));
    let mut keys = h.keys.lock().unwrap();
    match method {
        "generateKeys" | "dhGenerateKeys" => {
            const FAILED: DhError = DhError::Failed("Key generation failed");
            if !is_usable(&h.prime) {
                return Err(FAILED);
            }
            let private = keys
                .private
                .get_or_insert_with(|| random_private_key(&h.prime, &h.generator));
            let public = mod_exp(&h.generator, private, &h.prime).ok_or(FAILED)?;
            let public = integer(&public).to_vec();
            keys.public = Some(public.clone());
            Ok(DhResult::bytes(public, args, 0))
        }
        "computeSecret" | "dhComputeSecret" => {
            const FAILED: DhError = DhError::Failed("Failed to compute shared secret");
            let peer = ecdh_key_arg(args, 0, 1)?;
            let peer = integer(&peer);
            let last = minus_one(&h.prime);
            if matches!(peer, [] | [1]) {
                return Err(DhError::KeyLength("Supplied key is too small"));
            }
            if !is_less(peer, &last) {
                return Err(DhError::KeyLength("Supplied key is too large"));
            }
            let private = keys.private.as_deref().ok_or(FAILED)?;
            if !is_usable(&h.prime) {
                return Err(FAILED);
            }
            let secret = Zeroizing::new(mod_exp(peer, private, &h.prime).ok_or(FAILED)?);
            // A peer key of order 1 or 2 fixes the secret.
            if matches!(integer(&secret), [] | [1]) || integer(&secret) == last {
                return Err(FAILED);
            }
            Ok(DhResult::Bytes(secret, ecdh_arg(args, 2)))
        }
        "getPrime" | "dhGetPrime" => Ok(DhResult::bytes(h.prime.clone(), args, 0)),
        "getGenerator" | "dhGetGenerator" => Ok(DhResult::bytes(h.generator.clone(), args, 0)),
        "getPublicKey" | "dhGetPublicKey" => match &keys.public {
            Some(key) if !key.is_empty() => Ok(DhResult::bytes(key.clone(), args, 0)),
            _ => Err(DhError::State(
                "No public key - did you forget to generate one?",
            )),
        },
        "getPrivateKey" | "dhGetPrivateKey" => match &keys.private {
            Some(key) if !key.is_empty() => Ok(DhResult::bytes(key.to_vec(), args, 0)),
            _ => Err(DhError::State(
                "No private key - did you forget to generate one?",
            )),
        },
        "setPrivateKey" => {
            let key = ecdh_key_arg(args, 0, 1)?;
            keys.private = Some(Zeroizing::new(integer(&key).to_vec()));
            Ok(this)
        }
        "setPublicKey" => {
            keys.public = Some(integer(&ecdh_key_arg(args, 0, 1)?).to_vec());
            Ok(this)
        }
        _ => Ok(DhResult::Value(nanbox_undefined())),
    }
}

pub fn dispatch_diffie_hellman_property(handle: i64, property: &str) -> f64 {
    unsafe {
        let name: &'static str = match property {
            "verifyError" => {
                let Some(h) = get_handle_mut::<DiffieHellmanHandle>(handle) else {
                    return nanbox_undefined();
                };
                let flags = h
                    .verify_error
                    .get_or_init(|| verify_error(&h.prime, &h.generator));
                return f64::from(*flags);
            }
            "generateKeys" => "dhGenerateKeys",
            "computeSecret" => "dhComputeSecret",
            "getPrime" => "dhGetPrime",
            "getGenerator" => "dhGetGenerator",
            "getPublicKey" => "dhGetPublicKey",
            "getPrivateKey" => "dhGetPrivateKey",
            "setPublicKey" => "setPublicKey",
            "setPrivateKey" => "setPrivateKey",
            _ => return nanbox_undefined(),
        };
        unsafe extern "C" {
            fn js_class_method_bind(
                instance: f64,
                method_name_ptr: *const u8,
                method_name_len: usize,
            ) -> f64;
        }
        js_class_method_bind(
            nanbox_pointer_f64(handle as usize),
            name.as_ptr(),
            name.len(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_key_has_the_length_of_its_group() {
        for (name, bits) in [
            ("modp1", 766),
            ("modp5", 200),
            ("MODP14", 225),
            ("modp15", 275),
            ("modp18", 400),
        ] {
            let prime = Group::by_name(name).unwrap().prime();
            assert_eq!(bit_length(&random_private_key(&prime, &[2])), bits);
            assert_eq!(
                bit_length(&random_private_key(&prime, &[5])),
                bit_length(&prime) - 2
            );
        }
    }

    #[test]
    fn the_exponent_is_even_where_its_parity_would_leak() {
        // 2^520 - 5 is 3 modulo 8.
        let mut prime = vec![0xff; 65];
        prime[64] = 0xfb;
        assert!((0..32).all(|_| !is_odd(&random_private_key(&prime, &[2]))));
    }

    #[test]
    fn integers_compare_by_value() {
        assert!(is_less(&[0xff], &[1, 0]));
        assert!(!is_less(&[1, 0], &[1, 0]));
        assert_eq!(minus_one(&[1, 0]), [0xff]);
        assert!(minus_one(&[1]).is_empty());
    }
}
