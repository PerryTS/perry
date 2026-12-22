//! Node's `{ format, type, cipher, passphrase }` options: the encoding of a
//! generated or exported key, and the DER of an imported one.
use super::ec_sign::{is_ec_asym_type, parse_ec_public_key_pem, parse_ec_signing_key_pem};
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
    passphrase: Option<Zeroizing<Vec<u8>>>,
}

fn throw_incompatible(encoding: &str, reason: &str) -> ! {
    perry_runtime::fs::validate::throw_error_with_code(
        &format!("The selected key encoding {encoding} {reason}."),
        "ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS",
    )
}

unsafe fn throw_invalid(name: &str, value: f64) -> ! {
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
    let passphrase = match key_kind {
        KeyKind::Public => None,
        KeyKind::Private => {
            let der_only = format == KeyFormat::Der && matches!(kind, "pkcs1" | "sec1");
            encryption_passphrase(options.get_nanbox_f64().to_bits(), name, || {
                if der_only {
                    throw_incompatible(kind, "does not support encryption");
                }
            })
        }
    };
    KeyEncoding {
        format,
        kind,
        passphrase: passphrase.map(Zeroizing::new),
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
    if encoding.format == KeyFormat::Jwk && encoding.passphrase.is_some() {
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
    /// The key a KeyObject holds as `text`, in this encoding.
    pub(crate) unsafe fn encode(&self, text: &str, key_kind: KeyKind, asym_type: u8) -> f64 {
        if self.format == KeyFormat::Jwk {
            return crate::webcrypto::key_object_jwk(text, key_kind, asym_type);
        }
        // shortcut: an encrypted `pkcs1` / `sec1` PEM is written as encrypted
        // PKCS#8, not as OpenSSL's `DEK-Info` PEM; needs that KDF to change.
        let kind = match &self.passphrase {
            Some(_) => "pkcs8",
            None => self.kind,
        };
        let pem = key_pem(text, key_kind, asym_type, kind)
            .map(Zeroizing::new)
            .and_then(|pem| match &self.passphrase {
                Some(passphrase) => encrypt_private_pem(&pem, passphrase).map(Zeroizing::new),
                None => Some(pem),
            });
        let Some(pem) = pem else {
            perry_runtime::fs::validate::throw_error_with_code(
                "The key cannot be encoded",
                "ERR_CRYPTO_UNSUPPORTED_OPERATION",
            )
        };
        if self.format == KeyFormat::Pem {
            return string_value(pem.as_bytes());
        }
        let der = pem::decode_vec(pem.as_bytes()).map(|(_, der)| der);
        nanbox_ptr(alloc_buffer_from_slice(&Zeroizing::new(
            der.unwrap_or_default(),
        )))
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

/// A key given as `{ key, format: "der", type }`, as PEM text; `None` when the
/// input is not DER bytes. `private` is whether a private key is asked for.
pub(super) unsafe fn der_input_pem(input: u64, private: bool) -> Option<Zeroizing<String>> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let input = scope.root_nanbox_f64(f64::from_bits(input));
    let read = |field: &[u8]| object_field_value(input.get_nanbox_f64().to_bits(), field);
    if string_from_jsvalue(read(b"format").bits()).as_deref() != Some("der") {
        return None;
    }
    let der = super::mac::buffer_source_bytes(f64::from_bits(read(b"key").bits()));
    let der = Zeroizing::new(der?);
    let type_value = f64::from_bits(read(b"type").bits());
    let labels: &[&str] = match string_from_jsvalue(type_value.to_bits()).as_deref() {
        Some("pkcs8") => &[PRIVATE_KEY_LABEL],
        Some("spki") if !private => &["PUBLIC KEY"],
        Some("pkcs1") if !private => &["RSA PUBLIC KEY", "RSA PRIVATE KEY"],
        // OpenSSL reads either traditional form under either name.
        Some("pkcs1" | "sec1") => &["RSA PRIVATE KEY", "EC PRIVATE KEY", PRIVATE_KEY_LABEL],
        _ => {
            drop(der);
            throw_invalid("key.type", type_value)
        }
    };
    let encrypted = labels[0] == PRIVATE_KEY_LABEL
        && rsa::pkcs8::EncryptedPrivateKeyInfoRef::try_from(der.as_slice()).is_ok();
    let pem = if encrypted {
        let passphrase = bytes_from_value_bits(read(b"passphrase").bits()).map(Zeroizing::new);
        let Some(passphrase) = passphrase else {
            drop(der);
            perry_runtime::fs::validate::throw_type_error_with_code(
                "Passphrase required for encrypted key",
                "ERR_MISSING_PASSPHRASE",
            )
        };
        decrypt_private_der(&der, &passphrase).map(Zeroizing::new)
    } else {
        labels.iter().find_map(|label| {
            let pem = pem::encode_string(label, pem::LineEnding::LF, &der).ok()?;
            let pem = private_pem_or_surrogate(Zeroizing::new(pem));
            let known = if label.ends_with("PRIVATE KEY") {
                classify_private_key_surrogate(&pem)
            } else {
                classify_public_key_surrogate(&pem)
            };
            known.map(|_| pem)
        })
    };
    drop(der);
    if pem.is_none() {
        let (message, code) = if encrypted {
            (
                "error:1C800064:Provider routines::bad decrypt",
                "ERR_OSSL_BAD_DECRYPT",
            )
        } else {
            (
                "error:1E08010C:DECODER routines::unsupported",
                "ERR_OSSL_UNSUPPORTED",
            )
        };
        perry_runtime::fs::validate::throw_error_with_code(message, code);
    }
    pem.map(private_pem_or_surrogate)
}
