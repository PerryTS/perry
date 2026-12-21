//! The NIST curves behind `crypto.createECDH` and `generateKeyPair("ec")`,
//! and Node's `ERR_CRYPTO_INVALID_CURVE` for every other name.
use super::*;
use p256::elliptic_curve::Generate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcdhCurve {
    P256,
    P384,
    P521,
}

macro_rules! per_curve {
    ($curve:expr, $c:ident => $body:expr) => {
        match $curve {
            EcdhCurve::P256 => {
                use p256 as $c;
                $body
            }
            EcdhCurve::P384 => {
                use p384 as $c;
                $body
            }
            EcdhCurve::P521 => {
                use p521 as $c;
                $body
            }
        }
    };
}

impl EcdhCurve {
    /// `createECDH` takes OpenSSL short names only, case-sensitively.
    pub fn from_ecdh_name(name: &str) -> Option<Self> {
        match name {
            "prime256v1" => Some(Self::P256),
            "secp384r1" => Some(Self::P384),
            "secp521r1" => Some(Self::P521),
            _ => None,
        }
    }

    /// `generateKeyPair("ec")` also takes the NIST names, case-sensitively,
    /// and the short names in any case; `secp256r1` and `p-256` are not names
    /// OpenSSL knows.
    pub fn from_keygen_name(name: &str) -> Option<Self> {
        match name {
            "P-256" => return Some(Self::P256),
            "P-384" => return Some(Self::P384),
            "P-521" => return Some(Self::P521),
            _ => {}
        }
        Self::from_ecdh_name(&name.to_ascii_lowercase())
    }

    pub fn asym_type(self) -> u8 {
        match self {
            Self::P256 => ASYM_EC_P256,
            Self::P384 => ASYM_EC_P384,
            Self::P521 => ASYM_EC_P521,
        }
    }

    pub fn generate_scalar(self) -> Zeroizing<Vec<u8>> {
        per_curve!(self, c => Zeroizing::new(
            c::SecretKey::generate_from_rng(&mut rand::rng()).to_bytes().to_vec()
        ))
    }

    /// The scalar re-encoded at the curve's width, or `None` when it is not a
    /// valid private key on this curve.
    pub fn checked_scalar(self, bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        per_curve!(self, c => c::SecretKey::from_slice(bytes)
            .ok()
            .map(|k| Zeroizing::new(k.to_bytes().to_vec())))
    }

    pub fn public_point(self, scalar: &[u8], compressed: bool) -> Option<Vec<u8>> {
        per_curve!(self, c => Some(
            c::SecretKey::from_slice(scalar)
                .ok()?
                .public_key()
                .to_sec1_point(compressed)
                .as_bytes()
                .to_vec()
        ))
    }

    pub fn shared_secret(self, scalar: &[u8], peer: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        per_curve!(self, c => {
            let private = c::SecretKey::from_slice(scalar).ok()?;
            let public = c::PublicKey::from_sec1_bytes(peer).ok()?;
            let secret = c::ecdh::diffie_hellman(private.to_nonzero_scalar(), public.as_affine());
            Some(Zeroizing::new(secret.raw_secret_bytes().to_vec()))
        })
    }
}

/// Node's `TypeError [ERR_CRYPTO_INVALID_CURVE]: Invalid EC curve name`.
pub(super) unsafe fn throw_invalid_curve() -> ! {
    let message = "Invalid EC curve name";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, "ERR_CRYPTO_INVALID_CURVE");
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

/// The curve `options.namedCurve` names. A non-string throws Node's
/// `ERR_INVALID_ARG_TYPE`, an unsupported name `ERR_CRYPTO_INVALID_CURVE`;
/// neither falls back to another curve.
pub(super) unsafe fn keygen_named_curve(options_bits: u64) -> EcdhCurve {
    let value = object_field_value(options_bits, b"namedCurve").bits();
    let Some(name) = string_from_jsvalue(value) else {
        perry_runtime::validators::throw_invalid_arg_type(
            "options.namedCurve",
            "of type string",
            f64::from_bits(value),
        );
    };
    EcdhCurve::from_keygen_name(&name).unwrap_or_else(|| throw_invalid_curve())
}

#[cfg(test)]
mod tests {
    use super::EcdhCurve;

    #[test]
    fn names_follow_openssl_spelling() {
        assert_eq!(
            EcdhCurve::from_ecdh_name("secp384r1"),
            Some(EcdhCurve::P384)
        );
        assert_eq!(EcdhCurve::from_ecdh_name("PRIME256V1"), None);
        assert_eq!(EcdhCurve::from_ecdh_name("P-256"), None);
        assert_eq!(
            EcdhCurve::from_keygen_name("PRIME256v1"),
            Some(EcdhCurve::P256)
        );
        assert_eq!(EcdhCurve::from_keygen_name("P-521"), Some(EcdhCurve::P521));
        for name in ["p-521", "secp256r1", "secp256k1", "no-such-curve", ""] {
            assert_eq!(EcdhCurve::from_keygen_name(name), None, "{name}");
        }
    }

    #[test]
    fn every_curve_agrees_on_a_shared_secret() {
        for (curve, width, point) in [
            (EcdhCurve::P256, 32, 65),
            (EcdhCurve::P384, 48, 97),
            (EcdhCurve::P521, 66, 133),
        ] {
            let a = curve.generate_scalar();
            let b = curve.generate_scalar();
            assert_eq!(a.len(), width);
            let a_pub = curve.public_point(&a, false).unwrap();
            let b_pub = curve.public_point(&b, true).unwrap();
            assert_eq!(a_pub.len(), point);
            assert_eq!(b_pub.len(), 1 + width);
            let ab = curve.shared_secret(&a, &b_pub).unwrap();
            let ba = curve.shared_secret(&b, &a_pub).unwrap();
            assert_eq!(*ab, *ba);
            assert_eq!(ab.len(), width);
            assert!(curve.shared_secret(&a, &[4, 1, 2]).is_none());
            assert_eq!(*curve.checked_scalar(&a).unwrap(), *a);
        }
    }
}
