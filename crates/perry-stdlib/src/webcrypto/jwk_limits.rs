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
    /// The members of the key itself that an import needs.
    material: Vec<Member>,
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

/// The rejection of `importKey` for a throw or a TypeError of its JWK.
fn read_or_reject<T>(
    read: Result<Result<T, (String, &'static str)>, f64>,
) -> Result<T, *mut Promise> {
    match read {
        Ok(Ok(value)) => Ok(value),
        Ok(Err((message, code))) => {
            let message = format!("Failed to execute 'importKey' on 'SubtleCrypto': {message}");
            Err(unsafe { super::encapsulation::reject_type_error_with_code(&message, code) })
        }
        Err(error) => Err(perry_runtime::js_promise_rejected(error)),
    }
}

impl Limits {
    /// Reads the members of an object, each once and without the one that
    /// [`private_member`] has read. A getter or a conversion can
    /// throw, which runs no destructor on its way, so nothing is owned here.
    /// `what` names the JWK in the message of a TypeError, and `ops` its `key_ops`.
    pub(super) unsafe fn read(
        &mut self,
        jwk: &perry_runtime::gc::RuntimeHandle<'_>,
        request: Request,
        what: &str,
        ops: &str,
    ) -> Result<(), (String, &'static str)> {
        let member = |name: &str| {
            let value = object_field_value(jwk.get_nanbox_u64(), name.as_bytes());
            (!value.is_undefined()).then_some(value.bits())
        };
        let text = |name: &str| member_text(jwk, name, what);
        self.kty = text("kty")?;
        self.usage = text("use")?;
        if let Some(bits) = member("key_ops") {
            let read = self.key_ops.insert(Vec::new());
            super::public_key::string_sequence(bits, ops, |_, op| {
                read.push(op);
                Ok(())
            })?;
        }
        self.alg = text("alg")?;
        self.ext =
            member("ext").map(|bits| perry_runtime::value::js_is_truthy(f64::from_bits(bits)) != 0);
        self.crv = text("crv")?;
        for &name in required(request.algo, request.kind) {
            if let Some(value) = text(name)? {
                self.material.push((name, Zeroizing::new(value)));
            }
        }
        Ok(())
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

/// The JWK of `importKey`, in the message of a TypeError.
const IMPORTED: &str = "2nd argument";

/// A member of the key itself that has been read, with its name.
pub(super) type Member = (&'static str, Zeroizing<String>);

/// The member `name`, `d` or `priv`, which tells a private JWK from a public
/// one; an error is the rejection. It is read once, here.
pub(super) unsafe fn private_member(
    jwk: &perry_runtime::gc::RuntimeHandle<'_>,
    name: &'static str,
) -> Result<Option<Member>, *mut Promise> {
    let text = read_or_reject(perry_runtime::exception::catch_js_throw(|| {
        member_text(jwk, name, IMPORTED)
    }))?;
    Ok(text.map(|text| (name, Zeroizing::new(text))))
}

/// Reads and checks the JWK given to `importKey`, whose `private` member has
/// been read; an error is the rejection.
pub(super) unsafe fn check_import(
    jwk: &perry_runtime::gc::RuntimeHandle<'_>,
    request: Request,
    private: Option<Member>,
) -> Result<Limits, *mut Promise> {
    let ops = "key_ops in 2nd argument";
    let mut limits = Limits {
        material: private.into_iter().collect(),
        ..Limits::default()
    };
    // A throw ends here, above what it would skip.
    read_or_reject(perry_runtime::exception::catch_js_throw(|| {
        limits.read(jwk, request, IMPORTED, ops)
    }))?;
    match limits.check(request) {
        Ok(()) => Ok(limits),
        Err(message) => Err(reject_with_dom_exception("DataError", message)),
    }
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
