//! What a JWK says about its own use (`kty`, `use`, `key_ops`, `ext`, `alg`,
//! `crv`), checked against the import that is asked for. The order and the
//! messages are Node's.
use super::*;
use perry_runtime::buffer::decode_base64;
use std::collections::HashSet;
use zeroize::Zeroizing;

const INVALID: &str = "Invalid keyData";
const ALG_MISMATCH: &str = "JWK \"alg\" does not match the requested algorithm";

/// The members that limit a JWK, converted as WebIDL does.
#[derive(Default)]
pub(super) struct Limits {
    kty: Option<String>,
    usage: Option<String>,
    pub(super) key_ops: Option<Vec<String>>,
    alg: Option<String>,
    ext: Option<bool>,
    crv: Option<String>,
    /// Whether the JWK has more primes, in `oth`.
    more_primes: bool,
    /// The members of the key itself.
    material: Vec<(&'static str, Zeroizing<String>)>,
}

/// What `importKey` or `unwrapKey` is asked for.
#[derive(Copy, Clone)]
pub(super) struct Request {
    pub(super) algo: KeyAlgo,
    pub(super) hash: HashAlgo,
    pub(super) kind: KeyKind,
    pub(super) extractable: bool,
    pub(super) usages: u32,
}

fn is_rsa(algo: KeyAlgo) -> bool {
    matches!(
        algo,
        KeyAlgo::RsaOaep | KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss
    )
}

fn is_okp(algo: KeyAlgo) -> bool {
    matches!(
        algo,
        KeyAlgo::Ed25519 | KeyAlgo::Ed448 | KeyAlgo::X25519 | KeyAlgo::X448
    )
}

fn key_type(algo: KeyAlgo) -> &'static str {
    match algo {
        _ if is_rsa(algo) => "RSA",
        _ if is_ec_key_algo(algo) => "EC",
        _ if is_okp(algo) => "OKP",
        _ if is_akp_key_algo(algo) => "AKP",
        _ => "oct",
    }
}

/// The members of key material without which a JWK is no key.
fn required(algo: KeyAlgo, kind: KeyKind) -> &'static [&'static str] {
    match (key_type(algo), kind) {
        ("RSA", KeyKind::Private) => &["n", "e", "p", "q", "dp", "dq", "qi"],
        ("RSA", _) => &["n", "e"],
        ("EC", _) => &["x", "y"],
        ("OKP", _) => &["x"],
        ("AKP", _) => &["pub"],
        _ => &["k"],
    }
}

fn expected_use(algo: KeyAlgo) -> &'static str {
    match algo {
        KeyAlgo::Hmac
        | KeyAlgo::Kmac128
        | KeyAlgo::Kmac256
        | KeyAlgo::RsassaPkcs1
        | KeyAlgo::RsaPss
        | KeyAlgo::Ed25519
        | KeyAlgo::Ed448
        | KeyAlgo::MlDsa44
        | KeyAlgo::MlDsa65
        | KeyAlgo::MlDsa87 => "sig",
        _ if is_ecdsa_key_algo(algo) => "sig",
        _ => "enc",
    }
}

fn aes_mode(algo: KeyAlgo) -> Option<&'static str> {
    Some(match algo {
        KeyAlgo::AesGcm => "GCM",
        KeyAlgo::AesCbc => "CBC",
        KeyAlgo::AesCtr => "CTR",
        KeyAlgo::AesKw => "KW",
        KeyAlgo::AesOcb => "OCB",
        _ => return None,
    })
}

/// `None` for a list or an object, which Node refuses here.
fn json_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        // As JavaScript writes a number, which cannot throw.
        serde_json::Value::Number(number) => {
            let number = number.as_f64().unwrap_or(f64::NAN);
            Some(unsafe { super::public_key::js_string(number.to_bits()) })
        }
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => None,
        other => Some(other.to_string()),
    }
}

/// The text of a member of the JWK that a TypeError calls `what`.
unsafe fn member_text(
    jwk: &perry_runtime::gc::RuntimeHandle<'_>,
    name: &str,
    what: &str,
) -> Result<Option<String>, (String, &'static str)> {
    let value = object_field_value(jwk.get_nanbox_u64(), name.as_bytes());
    if value.is_undefined() {
        return Ok(None);
    }
    if perry_runtime::symbol::js_is_symbol(f64::from_bits(value.bits())) != 0 {
        let message = "is a Symbol and cannot be converted to a string.";
        return Err((
            format!("{name} in {what} {message}"),
            "ERR_INVALID_ARG_TYPE",
        ));
    }
    Ok(Some(super::public_key::js_string(value.bits())))
}

/// Converts `oth`, which no import uses, as WebIDL does: a sequence of
/// dictionaries. `what` names it in the message of a TypeError.
unsafe fn read_primes(bits: u64, what: &str) -> Result<(), (String, &'static str)> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    super::public_key::sequence(bits, what, |index, item| {
        let value = JSValue::from_bits(item.to_bits());
        let symbol = perry_runtime::symbol::js_is_symbol(item) != 0;
        if value.is_undefined() || value.is_null() {
            return Ok(());
        }
        let what = format!("{what}[{index}]");
        if !value.is_pointer() || symbol {
            let message = format!("{what} cannot be converted to a dictionary");
            return Err((message, "ERR_INVALID_ARG_TYPE"));
        }
        let item = scope.root_nanbox_f64(item);
        for name in ["d", "r", "t"] {
            member_text(&item, name, &what)?.map(Zeroizing::new);
        }
        Ok(())
    })
}

impl Limits {
    /// Reads the members of an object as WebIDL does, all of them, once and by
    /// name: a getter can change the members after it and none before. A getter
    /// or a conversion can throw, which runs no destructor on its way, so nothing
    /// is owned here. `what` names the JWK in the message of a TypeError, and
    /// `ops` its `key_ops`.
    pub(super) unsafe fn read(
        &mut self,
        jwk: &perry_runtime::gc::RuntimeHandle<'_>,
        what: &str,
        ops: &str,
    ) -> Result<(), (String, &'static str)> {
        let member = |name: &str| {
            let value = object_field_value(jwk.get_nanbox_u64(), name.as_bytes());
            (!value.is_undefined()).then_some(value.bits())
        };
        for name in [
            "alg", "crv", "d", "dp", "dq", "e", "ext", "k", "key_ops", "kty", "n", "oth", "p",
            "priv", "pub", "q", "qi", "use", "x", "y",
        ] {
            match name {
                "alg" => self.alg = member_text(jwk, name, what)?,
                "crv" => self.crv = member_text(jwk, name, what)?,
                "kty" => self.kty = member_text(jwk, name, what)?,
                "use" => self.usage = member_text(jwk, name, what)?,
                "ext" => {
                    self.ext = member(name)
                        .map(|bits| perry_runtime::value::js_is_truthy(f64::from_bits(bits)) != 0);
                }
                "key_ops" => {
                    if let Some(bits) = member(name) {
                        let read = self.key_ops.insert(Vec::new());
                        super::public_key::string_sequence(bits, ops, |_, op| {
                            read.push(op);
                            Ok(())
                        })?;
                    }
                }
                "oth" => {
                    if let Some(bits) = member(name) {
                        self.more_primes = true;
                        read_primes(bits, &format!("oth in {what}"))?;
                    }
                }
                _ => {
                    if let Some(value) = member_text(jwk, name, what)? {
                        self.material.push((name, Zeroizing::new(value)));
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether the key has more than two primes, which no import takes.
    pub(super) fn has_more_primes(&self) -> bool {
        self.more_primes
    }

    /// A member of the key itself.
    pub(super) fn text(&self, name: &str) -> Option<&str> {
        let (_, text) = self.material.iter().find(|(member, _)| *member == name)?;
        Some(text.as_str())
    }

    /// The bytes of a member of the key itself.
    pub(super) fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        Some(decode_base64(self.text(name)?.as_bytes()))
    }

    /// The same from the JSON that `unwrapKey` recovered; `None` when it is no JWK.
    fn from_json(jwk: &serde_json::Map<String, serde_json::Value>) -> Option<Self> {
        // The outer `None` is a member that Node refuses.
        let text = |name: &str| jwk.get(name).map_or(Some(None), |v| json_text(v).map(Some));
        let key_ops = match jwk.get("key_ops") {
            Some(ops) => Some(
                ops.as_array()?
                    .iter()
                    .map(json_text)
                    .collect::<Option<_>>()?,
            ),
            None => None,
        };
        Some(Limits {
            kty: Some(text("kty")??),
            usage: text("use")?,
            key_ops,
            alg: text("alg")?,
            ext: jwk.get("ext").map(|ext| match ext {
                serde_json::Value::Null => false,
                serde_json::Value::Bool(ext) => *ext,
                serde_json::Value::Number(ext) => ext.as_f64() != Some(0.0),
                serde_json::Value::String(ext) => !ext.is_empty(),
                _ => true,
            }),
            crv: None,
            more_primes: false,
            material: text("k")?
                .map(|k| ("k", Zeroizing::new(k)))
                .into_iter()
                .collect(),
        })
    }

    /// The message of the DataError that refuses this JWK for `request`. The
    /// `alg` of an AES or ChaCha20-Poly1305 key is left to [`Self::check_secret`].
    pub(super) fn check(&self, request: Request) -> Result<(), &'static str> {
        let Request { algo, .. } = request;
        let kty = self.kty.as_deref().ok_or(INVALID)?;
        if kty != key_type(algo) {
            return Err("Invalid JWK \"kty\" Parameter");
        }
        let missing = |name: &&str| self.text(name).is_none();
        if required(algo, request.kind).iter().any(missing)
            || (key_type(algo) == "AKP" && self.alg.is_none())
            || (matches!(key_type(algo), "EC" | "OKP") && self.crv.is_none())
        {
            return Err(INVALID);
        }
        if request.usages != 0
            && let Some(usage) = &self.usage
            && usage != expected_use(algo)
        {
            return Err("Invalid JWK \"use\" Parameter");
        }
        if let Some(ops) = &self.key_ops {
            let mut allowed = 0;
            let mut seen = HashSet::new();
            for op in ops {
                if !seen.insert(op) {
                    return Err("Duplicate key operation");
                }
                // A name that is no key usage allows nothing and is no error.
                allowed |= usage_bit(op).unwrap_or(0);
            }
            if request.usages & !allowed != 0 {
                return Err("Key operations and usage mismatch");
            }
        }
        if self.ext == Some(false) && request.extractable {
            return Err("JWK \"ext\" Parameter and extractable mismatch");
        }
        if let Some(curve) = ec_curve_for_key_algo(algo)
            && self.crv.as_deref() != Some(ec_curve_name(curve))
        {
            return Err("JWK \"crv\" does not match the requested algorithm");
        }
        if is_okp(algo) && self.crv.as_deref() != super::public_key::key_pair_algorithm_name(algo) {
            return Err("JWK \"crv\" Parameter and algorithm name mismatch");
        }
        let Some(alg) = self.alg.as_deref() else {
            return Ok(());
        };
        if is_akp_key_algo(algo) {
            return if Some(alg) == akp_algorithm_name(algo) {
                Ok(())
            } else {
                Err("JWK \"alg\" Parameter and algorithm name mismatch")
            };
        }
        let matches = match algo {
            KeyAlgo::Hmac => {
                alg == match request.hash {
                    HashAlgo::Sha1 => "HS1",
                    HashAlgo::Sha256 => "HS256",
                    HashAlgo::Sha384 => "HS384",
                    HashAlgo::Sha512 => "HS512",
                }
            }
            KeyAlgo::Kmac128 => alg == "K128",
            KeyAlgo::Kmac256 => alg == "K256",
            KeyAlgo::EcdsaP256 => alg == "ES256",
            KeyAlgo::EcdsaP384 => alg == "ES384",
            KeyAlgo::EcdsaP521 => alg == "ES512",
            KeyAlgo::Ed25519 => matches!(alg, "Ed25519" | "EdDSA"),
            KeyAlgo::Ed448 => matches!(alg, "Ed448" | "EdDSA"),
            _ if is_rsa(algo) => alg == rsa_jwk_alg(algo, request.hash),
            _ => true,
        };
        if matches { Ok(()) } else { Err(ALG_MISMATCH) }
    }

    /// The checks of a secret key that need the length of its `k`.
    pub(super) fn check_secret(&self, algo: KeyAlgo, length: usize) -> Result<(), &'static str> {
        let alg = self.alg.as_deref();
        if let Some(mode) = aes_mode(algo) {
            if !matches!(length, 16 | 24 | 32) {
                return Err("Invalid key length");
            }
            if alg.is_some_and(|alg| alg != format!("A{}{mode}", length * 8)) {
                return Err(ALG_MISMATCH);
            }
        } else if algo == KeyAlgo::ChaCha20Poly1305 && alg.is_some_and(|alg| alg != "C20P") {
            return Err(ALG_MISMATCH);
        } else if algo == KeyAlgo::Hmac && length == 0 {
            return Err("Zero-length key is not supported");
        }
        Ok(())
    }
}

/// Reads the JWK given to `importKey`; an error is the rejection.
pub(super) unsafe fn read_import(
    jwk: &perry_runtime::gc::RuntimeHandle<'_>,
) -> Result<Limits, *mut Promise> {
    let mut limits = Limits::default();
    // A throw ends here, above what it would skip.
    let read = perry_runtime::exception::catch_js_throw(|| {
        limits.read(jwk, "2nd argument", "key_ops in 2nd argument")
    });
    let (message, code) = match read {
        Ok(Ok(())) => return Ok(limits),
        Ok(Err(refused)) => refused,
        Err(error) => return Err(perry_runtime::js_promise_rejected(error)),
    };
    let message = format!("Failed to execute 'importKey' on 'SubtleCrypto': {message}");
    Err(super::encapsulation::reject_type_error_with_code(
        &message, code,
    ))
}

/// The JWK in the JSON that `unwrapKey` recovered.
pub(super) struct SecretJwk(Limits);

impl SecretJwk {
    /// An error is the message of a DataError, here and in [`Self::key`].
    pub(super) fn parse(json: &[u8]) -> Result<Self, &'static str> {
        let json = json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json);
        serde_json::from_slice::<serde_json::Value>(json)
            .ok()
            .and_then(|value| Limits::from_json(value.as_object()?))
            .map(SecretJwk)
            .ok_or("Invalid wrapped JWK key")
    }

    /// The key, when the JWK fits `request`.
    pub(super) fn key(&self, request: Request) -> Result<Zeroizing<Vec<u8>>, &'static str> {
        self.0.check(request)?;
        let key = Zeroizing::new(self.0.bytes("k").ok_or(INVALID)?);
        self.0.check_secret(request.algo, key.len())?;
        Ok(key)
    }
}

/// An EC member as Node reads it, an integer whatever zeros lead it, in `width`
/// bytes.
pub(super) fn integer(text: &str, width: usize) -> Option<Vec<u8>> {
    let bytes = Zeroizing::new(decode_base64(text.as_bytes()));
    let zeros = bytes.iter().take_while(|&&byte| byte == 0).count();
    let digits = &bytes[zeros..];
    let mut padded = Vec::with_capacity(width);
    padded.resize(width.checked_sub(digits.len())?, 0);
    padded.extend_from_slice(digits);
    Some(padded)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAA";

    fn request(algo: KeyAlgo, usages: u32) -> Request {
        Request {
            algo,
            hash: HashAlgo::Sha256,
            kind: KeyKind::Secret,
            extractable: true,
            usages,
        }
    }

    fn unwrapped(json: &str, request: Request) -> Result<Vec<u8>, &'static str> {
        Ok(SecretJwk::parse(json.as_bytes())?.key(request)?.to_vec())
    }

    fn aes(members: &str) -> Result<Vec<u8>, &'static str> {
        let json = format!("{{\"kty\":\"oct\",\"k\":\"{KEY}\"{members}}}  ");
        unwrapped(&json, request(KeyAlgo::AesGcm, USAGE_ENCRYPT))
    }

    #[test]
    fn an_unwrapped_jwk_keeps_its_limits() {
        for members in [
            "",
            r#","ext":true"#,
            r#","use":"enc""#,
            r#","key_ops":["decrypt","unknown","encrypt"]"#,
            r#","alg":"A128GCM""#,
        ] {
            assert_eq!(aes(members), Ok(vec![0; 16]), "{members}");
        }
        let ext = "JWK \"ext\" Parameter and extractable mismatch";
        for (members, message) in [
            (r#","ext":false"#, ext),
            (r#","ext":0"#, ext),
            (r#","use":"sig""#, "Invalid JWK \"use\" Parameter"),
            (r#","key_ops":[]"#, "Key operations and usage mismatch"),
            (
                r#","key_ops":["decrypt"],"ext":false"#,
                "Key operations and usage mismatch",
            ),
            (
                r#","key_ops":["encrypt","encrypt"]"#,
                "Duplicate key operation",
            ),
            (r#","key_ops":"encrypt""#, "Invalid wrapped JWK key"),
            (r#","alg":"A256GCM""#, ALG_MISMATCH),
        ] {
            assert_eq!(aes(members), Err(message), "{members}");
        }
        let hidden = Request {
            extractable: false,
            ..request(KeyAlgo::AesGcm, USAGE_ENCRYPT)
        };
        let json = format!("{{\"kty\":\"oct\",\"k\":\"{KEY}\",\"ext\":false}}");
        assert!(unwrapped(&json, hidden).is_ok());
    }

    #[test]
    fn an_unwrapped_value_that_is_no_secret_jwk_is_refused() {
        for (json, message) in [
            ("[]", "Invalid wrapped JWK key"),
            ("{", "Invalid wrapped JWK key"),
            (r#"{"k":"AAAA"}"#, "Invalid wrapped JWK key"),
            (
                r#"{"kty":"RSA","k":"AAAA"}"#,
                "Invalid JWK \"kty\" Parameter",
            ),
            (r#"{"kty":"oct"}"#, INVALID),
            (r#"{"kty":"oct","k":"AAAA"}"#, "Invalid key length"),
        ] {
            let result = unwrapped(json, request(KeyAlgo::AesGcm, USAGE_ENCRYPT));
            assert_eq!(result, Err(message), "{json}");
        }
        let empty = unwrapped(
            r#"{"kty":"oct","k":""}"#,
            request(KeyAlgo::Hmac, USAGE_SIGN),
        );
        assert_eq!(empty, Err("Zero-length key is not supported"));
    }

    #[test]
    fn an_ec_member_is_an_integer_of_the_width_of_the_curve() {
        let read = |text| integer(text, 3);
        for text in ["AAEC", "AQI", "AQI=", "AAABAg", "AAABAg=="] {
            assert_eq!(read(text), Some(vec![0, 1, 2]), "{text}");
        }
        for text in ["+/-_", "-_-_", "+/+/"] {
            assert_eq!(read(text), Some(vec![0xfb, 0xff, 0xbf]), "{text}");
        }
        assert_eq!(read(""), Some(vec![0; 3]));
        assert_eq!(read("AQIDBA"), None);
    }
}
