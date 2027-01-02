//! Node's `{ format, type, cipher, passphrase }` options: the encoding of a
//! generated or exported key, and the DER of an imported one.
use super::ec_sign::{is_ec_asym_type, parse_ec_public_key_pem, parse_ec_signing_key_pem};
use super::pem_encryption::{EMPTY_PASSPHRASE, KeyEncryption};
use super::*;
use pkcs8::der::pem;

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyFormat {
    Pem,
    Der,
    Jwk,
}

/// A checked encoding. It owns all it needs, so encoding a key runs no program
/// code between the check and the use.
pub(crate) struct KeyEncoding {
    format: KeyFormat,
    /// `spki`, `pkcs8`, `pkcs1` or `sec1`; empty for a JWK that names none.
    kind: &'static str,
    encryption: Option<KeyEncryption>,
}

fn throw_incompatible(encoding: &str, reason: &str) -> ! {
    perry_runtime::fs::validate::throw_error_with_code(
        &format!("The selected key encoding {encoding} {reason}."),
        "ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS",
    )
}

pub(super) unsafe fn throw_invalid(name: &str, value: f64) -> ! {
    let received = super::mac::inspected(value);
    perry_runtime::validators::throw_invalid_arg_value(name, "is invalid", &received)
}

/// Node's `parseKeyEncoding` for a key being written. `name` is Node's spelling
/// of the options, `key_type` the `asymmetricKeyType`.
pub(crate) unsafe fn parse_key_encoding(
    options: f64,
    name: &str,
    key_kind: KeyKind,
    key_type: &str,
) -> KeyEncoding {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let read = |field: &[u8]| {
        let value = object_field_value(options.get_nanbox_f64().to_bits(), field);
        f64::from_bits(value.bits())
    };
    let format_value = read(b"format");
    let format = match string_from_jsvalue(format_value.to_bits()).as_deref() {
        Some("pem") => KeyFormat::Pem,
        Some("der") => KeyFormat::Der,
        Some("jwk") => KeyFormat::Jwk,
        _ => throw_invalid(&format!("{name}.format"), format_value),
    };
    let type_value = read(b"type");
    let type_name = string_from_jsvalue(type_value.to_bits());
    let kind = match (key_kind, type_name.as_deref()) {
        (_, Some("pkcs1")) => "pkcs1",
        (KeyKind::Public, Some("spki")) => "spki",
        (KeyKind::Private, Some("pkcs8")) => "pkcs8",
        (KeyKind::Private, Some("sec1")) => "sec1",
        _ if format == KeyFormat::Jwk && type_value.to_bits() == JSValue::undefined().bits() => "",
        _ => throw_invalid(&format!("{name}.type"), type_value),
    };
    if kind == "pkcs1" && key_type != "rsa" {
        throw_incompatible(kind, "can only be used for RSA keys");
    }
    if kind == "sec1" && key_type != "ec" {
        throw_incompatible(kind, "can only be used for EC keys");
    }
    let encryption = match key_kind {
        KeyKind::Public => None,
        KeyKind::Private => {
            let der_only = format == KeyFormat::Der && matches!(kind, "pkcs1" | "sec1");
            key_encryption(options.get_nanbox_f64().to_bits(), name, || {
                if der_only {
                    throw_incompatible(kind, "does not support encryption");
                }
            })
        }
    };
    KeyEncoding {
        format,
        kind,
        encryption,
    }
}

/// `publicKeyEncoding` or `privateKeyEncoding` of `generateKeyPair`'s options,
/// `None` when the key is returned as a KeyObject.
pub(super) unsafe fn keygen_encoding(
    options: f64,
    key_kind: KeyKind,
    key_type: &str,
) -> Option<KeyEncoding> {
    let field = match key_kind {
        KeyKind::Public => "publicKeyEncoding",
        KeyKind::Private => "privateKeyEncoding",
    };
    let name = format!("options.{field}");
    let value = object_field_value(options.to_bits(), field.as_bytes());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    let value = f64::from_bits(value.bits());
    if !value_is_object(value) {
        throw_invalid(&name, value);
    }
    let encoding = parse_key_encoding(value, &name, key_kind, key_type);
    // Node returns such a JWK in the clear; this refuses the request.
    if encoding.format == KeyFormat::Jwk && encoding.encryption.is_some() {
        throw_jwk_encryption();
    }
    Some(encoding)
}

/// `typeof value === "object"`, for a value that is not `null`.
unsafe fn value_is_object(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_pointer()
        && !js_is_function(value)
        && perry_runtime::symbol::js_is_symbol(value) == 0
}

impl KeyEncoding {
    /// The key a KeyObject holds as `text`, in this encoding. A refusal returns:
    /// the callback form of `generateKeyPair` delivers it.
    pub(crate) unsafe fn encode(
        &self,
        text: &str,
        key_kind: KeyKind,
        asym_type: u8,
    ) -> Result<f64, KeyRefusal> {
        if self.format == KeyFormat::Jwk {
            return Ok(crate::webcrypto::key_object_jwk(text, key_kind, asym_type));
        }
        let kind = self.kind;
        if asym_type == ASYM_UNSUPPORTED
            && kind != "pkcs8"
            && (kind != "spki" || unsupported_public_key(text).is_none())
        {
            return Err(UNSUPPORTED_KEY_TYPE);
        }
        let encryption = self.encryption.as_ref();
        if kind == "sec1" && encryption.is_some_and(KeyEncryption::has_empty_passphrase) {
            return Err(EMPTY_PASSPHRASE);
        }
        let pem = key_pem(text, key_kind, asym_type, kind)
            .map(Zeroizing::new)
            .and_then(|pem| {
                match encryption {
                    Some(encryption) if kind == "pkcs8" => encryption.encrypt_pkcs8(&pem),
                    Some(encryption) => encryption.encrypt_traditional(&pem),
                    None => return Some(pem),
                }
                .map(Zeroizing::new)
            });
        let pem = pem.ok_or((
            "The key cannot be encoded",
            "ERR_CRYPTO_UNSUPPORTED_OPERATION",
        ))?;
        if self.format == KeyFormat::Pem {
            return Ok(string_value(pem.as_bytes()));
        }
        let der = pem::decode_vec(pem.as_bytes()).map(|(_, der)| der);
        Ok(nanbox_ptr(alloc_buffer_from_slice(&Zeroizing::new(
            der.unwrap_or_default(),
        ))))
    }
}

/// The PEM of a KeyObject's key in `encoding`, whatever encoding it was
/// imported from.
pub(super) fn key_pem(
    text: &str,
    key_kind: KeyKind,
    asym_type: u8,
    encoding: &str,
) -> Option<String> {
    use rsa::pkcs1::{EncodeRsaPrivateKey as _, EncodeRsaPublicKey as _};
    use rsa::pkcs8::{EncodePrivateKey as _, EncodePublicKey as _};
    let lf = pem::LineEnding::LF;
    let ec = is_ec_asym_type(asym_type);
    Some(match (key_kind, encoding) {
        (KeyKind::Private, "pkcs1") => {
            let key = parse_rsa_private_key_pem(text)?;
            key.to_pkcs1_pem(lf).ok()?.to_string()
        }
        (KeyKind::Public, "pkcs1") => parse_rsa_public_key_pem(text)?.to_pkcs1_pem(lf).ok()?,
        (KeyKind::Private, "sec1") => parse_ec_signing_key_pem(text)?.to_sec1_pem()?,
        (KeyKind::Private, _) if asym_type == 1 => {
            let key = parse_rsa_private_key_pem(text)?;
            key.to_pkcs8_pem(lf).ok()?.to_string()
        }
        (KeyKind::Public, _) if asym_type == 1 => {
            let key = parse_rsa_public_key_pem(text)?;
            key.to_public_key_pem(lf).ok()?
        }
        (KeyKind::Private, _) if ec => parse_ec_signing_key_pem(text)?.to_private_key_pem()?,
        (KeyKind::Public, _) if ec => parse_ec_public_key_pem(text)?.to_public_key_pem()?,
        _ => curve25519_pem_from_surrogate(text).unwrap_or_else(|| text.to_string()),
    })
}

/// The PEM labels to try for a `format: "der"` key of the given `type`.
/// `private` is whether a private key is asked for. An unknown type throws.
pub(super) unsafe fn der_labels(
    type_value: f64,
    private: bool,
    arg: KeyArg,
) -> &'static [&'static str] {
    match string_from_jsvalue(type_value.to_bits()).as_deref() {
        Some("pkcs8") => &[PRIVATE_KEY_LABEL],
        Some("spki") if !private => &["PUBLIC KEY"],
        Some("pkcs1") if !private => &["RSA PUBLIC KEY", "RSA PRIVATE KEY"],
        // OpenSSL reads every traditional form under either name.
        Some("pkcs1" | "sec1") => &[
            "RSA PRIVATE KEY",
            "EC PRIVATE KEY",
            PRIVATE_KEY_LABEL,
            "DSA PRIVATE KEY",
        ],
        _ => throw_invalid(&format!("{}.type", arg.name), type_value),
    }
}

/// How much of its first element some DER holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FirstElement {
    Whole,
    /// It ends in the tag or the length.
    NoHeader,
    /// It ends in the content.
    Cut,
    /// The length has more than eight bytes.
    TooManyLengthBytes,
    /// The length is no `i32`.
    TooLong,
}

fn first_element(der: &[u8]) -> FirstElement {
    let mut bytes = der.iter().copied();
    let Some(tag) = bytes.next() else {
        return FirstElement::NoHeader;
    };
    if tag & 0x1f == 0x1f && !bytes.any(|byte| byte & 0x80 == 0) {
        return FirstElement::NoHeader;
    }
    let length = match bytes.next() {
        None => return FirstElement::NoHeader,
        // Indefinite: only its content says where it ends.
        Some(0x80) => return FirstElement::Whole,
        Some(length @ 0..0x80) => u64::from(length),
        Some(count) => {
            let count = usize::from(count & 0x7f);
            if count > 8 {
                return FirstElement::TooManyLengthBytes;
            }
            if bytes.len() < count {
                return FirstElement::NoHeader;
            }
            let digits = bytes.by_ref().take(count);
            digits.fold(0, |length, byte| length << 8 | u64::from(byte))
        }
    };
    if length > i32::MAX as u64 {
        FirstElement::TooLong
    } else if length > bytes.len() as u64 {
        FirstElement::Cut
    } else {
        FirstElement::Whole
    }
}

/// Whether `der` starts as a PKCS#1 private key: a SEQUENCE whose first number,
/// the version, is 0 or 1.
fn starts_as_private_key(der: &[u8]) -> bool {
    let [0x30, length, rest @ ..] = der else {
        return false;
    };
    let more = if *length > 0x80 { length & 0x7f } else { 0 };
    let version = rest.get(usize::from(more)..).unwrap_or_default();
    matches!(version, [2, 1, 0 | 1, ..])
}

/// Why no key was read from `der`, by the first of the [`der_labels`]. The code
/// is empty when Node's error has none.
fn der_refusal(der: &[u8], label: &str) -> KeyRefusal {
    const PUBLIC: &str = "Failed to read asymmetric key";
    let element = first_element(der);
    match label {
        "PUBLIC KEY" => {
            let code = match element {
                _ if der.is_empty() => "ERR_OSSL_ASN1_TOO_SMALL",
                FirstElement::NoHeader | FirstElement::TooManyLengthBytes => {
                    "ERR_OSSL_ASN1_HEADER_TOO_LONG"
                }
                FirstElement::Cut | FirstElement::TooLong => "ERR_OSSL_ASN1_TOO_LONG",
                FirstElement::Whole => "ERR_OSSL_UNSUPPORTED",
            };
            (PUBLIC, code)
        }
        "RSA PUBLIC KEY" if !starts_as_private_key(der) => (PUBLIC, "ERR_OSSL_UNSUPPORTED"),
        _ if der.is_empty() => ("Failed to read private key", ""),
        _ => match element {
            FirstElement::NoHeader | FirstElement::Cut => (
                "error:0680008E:asn1 encoding routines::not enough data",
                "ERR_OSSL_ASN1_NOT_ENOUGH_DATA",
            ),
            FirstElement::TooManyLengthBytes | FirstElement::TooLong => (
                "error:0680009B:asn1 encoding routines::too long",
                "ERR_OSSL_ASN1_TOO_LONG",
            ),
            FirstElement::Whole => UNSUPPORTED_KEY,
        },
    }
}

/// The key in `der` as PEM text or a surrogate. Bytes that are no key of the
/// [`der_labels`] throw.
pub(super) unsafe fn der_input_pem(
    der: Zeroizing<Vec<u8>>,
    labels: &[&str],
    passphrase: Option<Zeroizing<Vec<u8>>>,
) -> Option<Zeroizing<String>> {
    let encrypted = labels[0] == PRIVATE_KEY_LABEL
        && rsa::pkcs8::EncryptedPrivateKeyInfoRef::try_from(der.as_slice()).is_ok();
    let pem = if encrypted {
        let Some(passphrase) = passphrase else {
            drop(der);
            perry_runtime::fs::validate::throw_type_error_with_code(
                "Passphrase required for encrypted key",
                "ERR_MISSING_PASSPHRASE",
            )
        };
        if passphrase.len() > MAX_PASSPHRASE {
            Err((
                "error:04800068:PEM routines::bad password read",
                "ERR_OSSL_PEM_BAD_PASSWORD_READ",
            ))
        } else {
            decrypt_private_der(&der, &passphrase).map(Zeroizing::new)
        }
    } else {
        drop(passphrase);
        let known = labels.iter().find_map(|label| {
            let pem = pem::encode_string(label, pem::LineEnding::LF, &der).ok()?;
            let pem = private_pem_or_surrogate(Zeroizing::new(pem));
            let private = label.ends_with("PRIVATE KEY");
            let known = if private {
                classify_private_key_surrogate(&pem)
            } else {
                classify_public_key_surrogate(&pem)
            };
            match known {
                Some(_) => Some(pem),
                None if private => unsupported_private_key(&pem),
                None => unsupported_public_key(&pem).map(Zeroizing::new),
            }
        });
        known.ok_or_else(|| der_refusal(&der, labels[0]))
    };
    drop(der);
    match pem {
        // OpenSSL has no error for an empty input.
        Err((message, "")) => {
            let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
            perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(message))
        }
        Ok(pem) => Some(private_pem_or_surrogate(pem)),
        Err(refusal) => throw_key_refusal(refusal),
    }
}

#[cfg(test)]
#[path = "key_encoding_tests.rs"]
mod key_encoding_tests;
