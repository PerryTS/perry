//! The arguments of `crypto.createDiffieHellman`, checked in Node's order.
use super::dh::{bit_length, integer, is_less};
use super::dh_math::safe_prime;
use super::*;
use perry_runtime::fs::validate::{is_numeric, throw_error_with_code, throw_type_error_with_code};
use perry_runtime::validators::{throw_invalid_arg_type, validate_int32};

const DATA: &str =
    "one of type number or string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView";
/// The modulus sizes OpenSSL generates parameters and keys for.
pub(super) const MODULUS_BITS: std::ops::RangeInclusive<usize> = 512..=10_000;
/// The largest modulus OpenSSL's parameter check reads.
const MAX_CHECKED_BITS: usize = 32_768;

enum Parameter {
    Number(i32),
    /// Without leading zeros, as `getPrime` and `getGenerator` return it.
    Integer(Vec<u8>),
}

fn number(value: f64) -> bool {
    is_numeric(JSValue::from_bits(value.to_bits()))
}

unsafe fn truthy(value: f64) -> bool {
    perry_runtime::value::js_is_truthy(value) != 0
}

unsafe fn is_encoding(value: f64) -> bool {
    string_from_jsvalue(value.to_bits()).is_some_and(|name| {
        name == "buffer" || encoding_tag_from_name(&name.to_ascii_lowercase()).is_some()
    })
}

unsafe fn parameter(value: f64, name: &str, encoding: f64) -> Parameter {
    if number(value) {
        return Parameter::Number(validate_int32(value, name, i32::MIN, i32::MAX));
    }
    let bytes = if let Some(text) = js_string_bytes(value.to_bits()) {
        match string_argument_encoding(encoding) {
            Ok(tag) => decode_string_bytes_with_tag(&text, tag),
            Err(error) => error.throw(),
        }
    } else {
        match super::mac::buffer_source_bytes(value) {
            Some(bytes) => bytes,
            None => throw_invalid_arg_type(name, DATA, value),
        }
    };
    Parameter::Integer(integer(&bytes).to_vec())
}

/// The prime and the generator of `(sizeOrKey[, keyEncoding][, generator][,
/// generatorEncoding])`, or the throw Node makes for them.
pub(super) unsafe fn dh_parameters(args: [f64; 4]) -> (Vec<u8>, Vec<u8>) {
    let [
        size_or_key,
        mut key_encoding,
        mut generator,
        mut generator_encoding,
    ] = args;
    if number(size_or_key) {
        validate_int32(size_or_key, "sizeOrKey", i32::MIN, i32::MAX);
    } else if js_string_bytes(size_or_key.to_bits()).is_none()
        && super::mac::buffer_source_bytes(size_or_key).is_none()
    {
        throw_invalid_arg_type("sizeOrKey", DATA, size_or_key);
    }
    if truthy(key_encoding) && !is_encoding(key_encoding) {
        generator_encoding = generator;
        generator = key_encoding;
        key_encoding = nanbox_undefined();
    }
    let prime = parameter(size_or_key, "sizeOrKey", key_encoding);
    let generator = if truthy(generator) {
        parameter(generator, "generator", generator_encoding)
    } else {
        Parameter::Number(2)
    };

    if let Parameter::Number(bits) = prime {
        if bits < 2 {
            throw_error_with_code(
                "error:0280007E:Diffie-Hellman routines::modulus too small",
                "ERR_OSSL_DH_MODULUS_TOO_SMALL",
            );
        }
        if matches!(generator, Parameter::Integer(_)) {
            throw_type_error_with_code("Second argument must be an int32", "ERR_INVALID_ARG_TYPE");
        }
    }
    let bad_generator = || -> ! {
        throw_error_with_code(
            "error:02800065:Diffie-Hellman routines::bad generator",
            "ERR_OSSL_DH_BAD_GENERATOR",
        )
    };
    let small = matches!(generator, Parameter::Number(_));
    let generator = match generator {
        Parameter::Number(n) if n >= 2 => integer(&n.to_be_bytes()).to_vec(),
        Parameter::Integer(bytes) if !matches!(bytes[..], [] | [1]) => bytes,
        _ => bad_generator(),
    };
    let prime = match prime {
        Parameter::Number(bits) => usize::try_from(bits)
            .ok()
            .filter(|bits| MODULUS_BITS.contains(bits))
            .and_then(|bits| safe_prime(bits, &generator))
            .unwrap_or_else(|| {
                throw_type_error_with_code("Invalid DH parameters", "ERR_INVALID_ARG_VALUE")
            }),
        Parameter::Integer(bytes) if bytes.is_empty() => {
            throw_error_with_code("p is null", "ERR_CRYPTO_INVALID_STATE")
        }
        Parameter::Integer(bytes) => {
            // OpenSSL compares them only for a modulus of a size it serves.
            let checked = !small && bit_length(&bytes) >= *MODULUS_BITS.start();
            if checked && !is_less(&generator, &bytes) {
                bad_generator();
            }
            bytes
        }
    };
    if bit_length(&prime) > MAX_CHECKED_BITS {
        throw_error_with_code(
            "Checking DH parameters failed",
            "ERR_CRYPTO_OPERATION_FAILED",
        );
    }
    (prime, generator)
}
