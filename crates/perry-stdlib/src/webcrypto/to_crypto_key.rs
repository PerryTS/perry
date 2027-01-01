//! `keyObject.toCryptoKey(algorithm, extractable, keyUsages)`: the arguments
//! convert as Web IDL prescribes, and each algorithm checks the key in Node's
//! order.
use super::keys::enforce_range_u32;
use super::public_key::{js_string, key_usage_sequence};
use super::*;

use crate::crypto::ec_sign::{is_ec_asym_type, parse_ec_public_key_pem, parse_ec_signing_key_pem};
use crate::crypto::util::{
    Zeroizing, key_object, parse_ed25519_private_surrogate, parse_ed25519_public_surrogate,
    parse_rsa_private_key_pem, parse_rsa_public_key_pem, parse_x25519_private_surrogate,
    parse_x25519_public_surrogate,
};
use perry_runtime::fs::validate::throw_type_error_with_code;
use perry_runtime::gc::{RuntimeHandle, RuntimeHandleScope};

/// What a recognized algorithm makes.
#[derive(Clone, Copy)]
enum Family {
    Secret(KeyAlgo),
    Rsa(KeyAlgo),
    Ecdsa,
    Ecdh,
    Pair(KeyAlgo),
}

const ALGORITHMS: &[(&str, Family)] = &[
    ("HMAC", Family::Secret(KeyAlgo::Hmac)),
    ("KMAC128", Family::Secret(KeyAlgo::Kmac128)),
    ("KMAC256", Family::Secret(KeyAlgo::Kmac256)),
    ("AES-GCM", Family::Secret(KeyAlgo::AesGcm)),
    ("AES-CBC", Family::Secret(KeyAlgo::AesCbc)),
    ("AES-CTR", Family::Secret(KeyAlgo::AesCtr)),
    ("AES-KW", Family::Secret(KeyAlgo::AesKw)),
    ("AES-OCB", Family::Secret(KeyAlgo::AesOcb)),
    (
        "ChaCha20-Poly1305",
        Family::Secret(KeyAlgo::ChaCha20Poly1305),
    ),
    ("HKDF", Family::Secret(KeyAlgo::Hkdf)),
    ("PBKDF2", Family::Secret(KeyAlgo::Pbkdf2)),
    ("Argon2d", Family::Secret(KeyAlgo::Argon2d)),
    ("Argon2i", Family::Secret(KeyAlgo::Argon2i)),
    ("Argon2id", Family::Secret(KeyAlgo::Argon2id)),
    ("RSASSA-PKCS1-v1_5", Family::Rsa(KeyAlgo::RsassaPkcs1)),
    ("RSA-PSS", Family::Rsa(KeyAlgo::RsaPss)),
    ("RSA-OAEP", Family::Rsa(KeyAlgo::RsaOaep)),
    ("ECDSA", Family::Ecdsa),
    ("ECDH", Family::Ecdh),
    ("Ed25519", Family::Pair(KeyAlgo::Ed25519)),
    ("Ed448", Family::Pair(KeyAlgo::Ed448)),
    ("X25519", Family::Pair(KeyAlgo::X25519)),
    ("X448", Family::Pair(KeyAlgo::X448)),
];

/// The algorithm argument after its conversion.
struct Import {
    name: &'static str,
    family: Family,
    hash: HashAlgo,
    length: Option<u32>,
    curve: Option<String>,
}

unsafe fn throw_dom(name: &str, message: &str) -> ! {
    match new_dom_exception(name, message) {
        Some(error) => perry_runtime::exception::throw_open(error),
        None => throw_type_error_with_code(message, "ERR_INVALID_ARG_TYPE"),
    }
}

unsafe fn unrecognized() -> ! {
    throw_dom("NotSupportedError", "Unrecognized algorithm name")
}

/// The member `name` of a dictionary; a string has none.
unsafe fn member(algorithm: &RuntimeHandle<'_>, name: &str) -> Option<JSValue> {
    let bits = algorithm.get_nanbox_u64();
    let object = JSValue::from_bits(bits).is_pointer();
    let value = object.then(|| object_field_value(bits, name.as_bytes()))?;
    (!value.is_undefined()).then_some(value)
}

unsafe fn required(algorithm: &RuntimeHandle<'_>, name: &str, dictionary: &str) -> JSValue {
    member(algorithm, name).unwrap_or_else(|| {
        let message = format!(
            "Failed to normalize algorithm: passed algorithm cannot be converted to \
             '{dictionary}' because '{name}' is required in '{dictionary}'."
        );
        throw_type_error_with_code(&message, "ERR_MISSING_OPTION")
    })
}

/// The name of an algorithm, given as a string or as an object with a `name`.
unsafe fn algorithm_name(algorithm: &RuntimeHandle<'_>) -> String {
    let value = JSValue::from_bits(algorithm.get_nanbox_u64());
    if value.is_pointer() {
        return js_string(required(algorithm, "name", "Algorithm").bits());
    }
    string_from_jsvalue(value.bits()).unwrap_or_default()
}

unsafe fn required_hash(algorithm: &RuntimeHandle<'_>, dictionary: &str) -> HashAlgo {
    let scope = RuntimeHandleScope::new();
    let hash = required(algorithm, "hash", dictionary);
    let hash = scope.root_nanbox_u64(hash.bits());
    match algorithm_name(&hash).to_ascii_uppercase().as_str() {
        "SHA-1" => HashAlgo::Sha1,
        "SHA-256" => HashAlgo::Sha256,
        "SHA-384" => HashAlgo::Sha384,
        "SHA-512" => HashAlgo::Sha512,
        _ => unrecognized(),
    }
}

unsafe fn normalize(algorithm: &RuntimeHandle<'_>) -> Import {
    let given = algorithm_name(algorithm);
    let listed = (ALGORITHMS.iter().copied()).find(|(name, _)| name.eq_ignore_ascii_case(&given));
    let post_quantum = || {
        let algo = akp_key_algo_from_name(&given.to_ascii_uppercase())?;
        Some((akp_algorithm_name(algo)?, Family::Pair(algo)))
    };
    let Some((name, family)) = listed.or_else(post_quantum) else {
        unrecognized();
    };
    let mut import = Import {
        name,
        family,
        hash: HashAlgo::Sha256,
        length: None,
        curve: None,
    };
    match family {
        Family::Secret(algo @ (KeyAlgo::Hmac | KeyAlgo::Kmac128 | KeyAlgo::Kmac256)) => {
            if algo == KeyAlgo::Hmac {
                import.hash = required_hash(algorithm, "HmacImportParams");
            }
            import.length = length_member(algorithm);
        }
        Family::Rsa(_) => import.hash = required_hash(algorithm, "RsaHashedImportParams"),
        Family::Ecdsa | Family::Ecdh => {
            let curve = required(algorithm, "namedCurve", "EcKeyImportParams");
            import.curve = Some(js_string(curve.bits()));
        }
        Family::Secret(_) | Family::Pair(_) => {}
    }
    import
}

fn is_key_derivation(algo: KeyAlgo) -> bool {
    matches!(
        algo,
        KeyAlgo::Hkdf | KeyAlgo::Pbkdf2 | KeyAlgo::Argon2d | KeyAlgo::Argon2i | KeyAlgo::Argon2id
    )
}

/// The `length` of an import algorithm, the object `algorithm`.
pub(super) unsafe fn length_member(algorithm: &RuntimeHandle<'_>) -> Option<u32> {
    member(algorithm, "length").map(|length| enforce_range_u32(length, "length"))
}

/// Why a secret key of `size` bytes does not suit the algorithm: the name and
/// message of a DOMException.
pub(super) fn secret_length_refusal(
    algo: KeyAlgo,
    size: usize,
    length: Option<u32>,
) -> Option<(&'static str, &'static str)> {
    let bits = size as u64 * 8;
    let given = length.map_or(bits, u64::from);
    let fits = match algo {
        KeyAlgo::Hmac if size == 0 => {
            return Some(("DataError", "Zero-length key is not supported"));
        }
        KeyAlgo::Hmac => given <= bits && given + 8 > bits,
        KeyAlgo::Kmac128 | KeyAlgo::Kmac256 => {
            if given < 32 || given % 8 != 0 {
                return Some(("NotSupportedError", "Invalid key length"));
            }
            given == bits
        }
        KeyAlgo::ChaCha20Poly1305 => size == 32,
        _ if is_key_derivation(algo) => true,
        _ => matches!(size, 16 | 24 | 32),
    };
    (!fits).then_some(("DataError", "Invalid key length"))
}

unsafe fn check_usages(import: &Import, algo: KeyAlgo, kind: KeyKind, usages: u32) {
    if usages & !supported_usages(algo, kind) != 0 {
        let article = if is_key_derivation(algo) { "a " } else { "" };
        let message = format!("Unsupported key usage for {article}{} key", import.name);
        throw_dom("SyntaxError", &message);
    }
}

unsafe fn check_not_empty(usages: u32, kind: &str) {
    if usages == 0 {
        let message = format!("Usages cannot be empty when importing a {kind} key.");
        throw_dom("SyntaxError", &message);
    }
}

unsafe fn from_secret(key: f64, import: &Import, extractable: bool, usages: u32) -> f64 {
    let Family::Secret(algo) = import.family else {
        unrecognized();
    };
    if extractable && is_key_derivation(algo) {
        let message = format!("{} keys are not extractable", import.name);
        throw_dom("SyntaxError", &message);
    }
    if algo == KeyAlgo::Hmac && import.length == Some(0) {
        throw_dom("DataError", "HmacImportParams.length cannot be 0");
    }
    check_usages(import, algo, KeyKind::Secret, usages);
    let size = perry_runtime::key_object::secret_key_size(key).unwrap_or(0);
    if let Some((name, message)) = secret_length_refusal(algo, size, import.length) {
        throw_dom(name, message);
    }
    check_not_empty(usages, "secret");
    let mut bytes = perry_runtime::key_object::secret_key_bytes(key).unwrap_or_default();
    let mat = CryptoKeyMaterial::new(algo, import.hash, KeyKind::Secret, extractable, usages);
    let length = import.length.unwrap_or(0);
    let key = make_crypto_key_with_bit_length(std::mem::take(&mut *bytes), mat, length);
    f64::from_bits(key)
}

/// The algorithm of a CryptoKey over an asymmetric KeyObject of `asym_type`.
unsafe fn pair_algorithm(import: &Import, kind: KeyKind, asym_type: u8, usages: u32) -> KeyAlgo {
    let (algo, right_type, curve_type) = match import.family {
        Family::Secret(_) => unrecognized(),
        Family::Rsa(algo) => (algo, asym_type == 1, None),
        Family::Ecdsa | Family::Ecdh => {
            let (curve, curve_type) = match import.curve.as_deref() {
                Some("P-256") => (EcNamedCurve::P256, 2),
                Some("P-384") => (EcNamedCurve::P384, 5),
                Some("P-521") => (EcNamedCurve::P521, 6),
                _ => throw_dom("NotSupportedError", "Unrecognized namedCurve"),
            };
            let algo = match import.family {
                Family::Ecdsa => ecdsa_key_algo_for_curve(curve),
                _ => ecdh_key_algo_for_curve(curve),
            };
            (algo, is_ec_asym_type(asym_type), Some(curve_type))
        }
        Family::Pair(algo @ KeyAlgo::Ed25519) => (algo, asym_type == 3, None),
        Family::Pair(algo @ KeyAlgo::X25519) => (algo, asym_type == 4, None),
        Family::Pair(algo) => {
            let same = akp_key_algo_for_key_object(import.name, asym_type) == Some(algo);
            (algo, same, None)
        }
    };
    check_usages(import, algo, kind, usages);
    if !right_type {
        throw_dom("DataError", "Invalid key type");
    }
    if curve_type.is_some_and(|curve| curve != asym_type) {
        throw_dom("DataError", "Named curve mismatch");
    }
    algo
}

/// The CryptoKey material of the asymmetric key `text`, cleared on drop.
fn key_material(text: &str, kind: KeyKind, asym_type: u8) -> Option<Zeroizing<Vec<u8>>> {
    let private = kind == KeyKind::Private;
    match (asym_type, private) {
        (1, true) => parse_rsa_private_key_pem(text)
            .and_then(|key| key.to_pkcs8_der().ok().map(|der| der.as_bytes().to_vec())),
        (1, false) => parse_rsa_public_key_pem(text).and_then(|key| {
            let der = key.to_public_key_der().ok()?;
            Some(der.as_bytes().to_vec())
        }),
        (ec, true) if is_ec_asym_type(ec) => {
            return parse_ec_signing_key_pem(text).map(|key| key.scalar());
        }
        (ec, false) if is_ec_asym_type(ec) => {
            parse_ec_public_key_pem(text).map(|key| key.crv_and_point().1)
        }
        (3, true) => parse_ed25519_private_surrogate(text).map(|key| key.to_bytes().to_vec()),
        (3, false) => parse_ed25519_public_surrogate(text).map(|key| key.to_bytes().to_vec()),
        (4, true) => parse_x25519_private_surrogate(text).map(|key| key.to_vec()),
        (4, false) => parse_x25519_public_surrogate(text).map(|key| key.to_vec()),
        // ML-KEM / ML-DSA: the PEM's DER is the CryptoKey material.
        (7..=12, true) => return pq_private_key_from_pem(text).map(|(_, der)| der),
        (7..=12, false) => pq_public_key_from_pem(text).map(|(_, der)| der),
        _ => None,
    }
    .map(Zeroizing::new)
}

/// `KeyObject.prototype.toCryptoKey`; `key` is a KeyObject.
pub(super) unsafe fn js_webcrypto_key_object_to_crypto_key(
    key: f64,
    algorithm: f64,
    extractable: f64,
    usages: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let algorithm = scope.root_nanbox_f64(algorithm);
    let usages = scope.root_nanbox_f64(usages);
    let extractable = perry_runtime::value::js_is_truthy(extractable) != 0;
    // The conversions run program code; the key is read after them.
    let import = normalize(&algorithm);
    let usages = match key_usage_sequence(usages.get_nanbox_u64(), "Value") {
        Ok(usages) => usages,
        Err((message, code)) => throw_type_error_with_code(&message, code),
    };
    if perry_runtime::key_object::is_secret_key(key.get_nanbox_f64()) {
        return from_secret(key.get_nanbox_f64(), &import, extractable, usages);
    }
    let Some((kind, asym_type)) =
        perry_runtime::key_object::asymmetric_key_meta(key.get_nanbox_f64())
    else {
        throw_type_error_with_code(
            "Value of \"this\" must be of type KeyObject",
            "ERR_INVALID_THIS",
        );
    };
    let kind = match kind {
        1 => KeyKind::Public,
        _ => KeyKind::Private,
    };
    let algo = pair_algorithm(&import, kind, asym_type, usages);
    if kind == KeyKind::Private {
        check_not_empty(usages, "private");
    }
    let material = key_object(key.get_nanbox_f64())
        .and_then(|object| key_material(&object.text, kind, asym_type));
    let Some(mut material) = material else {
        throw_dom("DataError", "The key data is invalid");
    };
    let mat = CryptoKeyMaterial::new(algo, import.hash, kind, extractable, usages);
    f64::from_bits(make_crypto_key(std::mem::take(&mut *material), mat))
}

#[cfg(test)]
mod tests {
    use super::super::public_key::key_pair_algorithm_name;
    use super::*;

    /// Every algorithm of the table has usages, and the names of key pairs are
    /// those the other operations print.
    #[test]
    fn the_table_agrees_with_the_usages_and_the_names() {
        for (name, family) in ALGORITHMS {
            let algo = match family {
                Family::Secret(algo) => {
                    assert_ne!(supported_usages(*algo, KeyKind::Secret), 0, "{name}");
                    assert_eq!(key_pair_algorithm_name(*algo), None, "{name}");
                    continue;
                }
                Family::Rsa(algo) | Family::Pair(algo) => *algo,
                Family::Ecdsa => ecdsa_key_algo_for_curve(EcNamedCurve::P384),
                Family::Ecdh => ecdh_key_algo_for_curve(EcNamedCurve::P384),
            };
            assert_eq!(key_pair_algorithm_name(algo), Some(*name));
            assert_ne!(supported_usages(algo, KeyKind::Private), 0, "{name}");
        }
    }

    /// The CryptoKey material copied out of a KeyObject clears on drop.
    #[test]
    fn key_material_is_cleared_on_drop() {
        type Secret = Zeroizing<Vec<u8>>;
        let _: fn(&str, KeyKind, u8) -> Option<Secret> = key_material;
        assert!(key_material("no key", KeyKind::Private, 1).is_none());
    }
}
