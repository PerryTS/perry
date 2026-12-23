//! The curves behind `crypto.createECDH` and `generateKeyPair("ec")`,
//! and Node's `ERR_CRYPTO_INVALID_CURVE` for every other name.
use super::*;
use p256::elliptic_curve::Generate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcdhCurve {
    P256,
    P384,
    P521,
    K256,
}

/// The SEC1 encoding of the point at infinity.
const INFINITY: &[u8] = &[0];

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
            EcdhCurve::K256 => {
                use k256 as $c;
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
            "secp256k1" => Some(Self::K256),
            _ => None,
        }
    }

    /// A JWK's `crv`, case-sensitively: the NIST name, or the OpenSSL name of a
    /// curve that has none.
    pub fn from_jwk_name(name: &str) -> Option<Self> {
        match name {
            "P-256" => Some(Self::P256),
            "P-384" => Some(Self::P384),
            "P-521" => Some(Self::P521),
            "secp256k1" => Some(Self::K256),
            _ => None,
        }
    }

    /// `generateKeyPair("ec")` takes the NIST names and the short names in any
    /// case; `secp256r1` and `p-256` are not names OpenSSL knows.
    pub fn from_keygen_name(name: &str) -> Option<Self> {
        Self::from_jwk_name(name).or_else(|| Self::from_ecdh_name(&name.to_ascii_lowercase()))
    }

    /// Bytes of a scalar, and of each coordinate of a point.
    pub fn width(self) -> usize {
        match self {
            Self::P256 | Self::K256 => 32,
            Self::P384 => 48,
            Self::P521 => 66,
        }
    }

    pub fn generate_scalar(self) -> Zeroizing<Vec<u8>> {
        per_curve!(self, c => Zeroizing::new(
            c::SecretKey::generate_from_rng(&mut rand::rng()).to_bytes().to_vec()
        ))
    }

    /// The scalar at the curve's width, or `None` when it is not a valid
    /// private key on this curve. Like OpenSSL, reads `bytes` as an integer of
    /// any length: `getPrivateKey` omits leading zero bytes.
    pub fn checked_scalar(self, bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let start = bytes.iter().position(|&b| b != 0)?;
        let digits = &bytes[start..];
        let mut scalar = Zeroizing::new(vec![0; self.width()]);
        let pad = scalar.len().checked_sub(digits.len())?;
        scalar[pad..].copy_from_slice(digits);
        per_curve!(self, c => c::SecretKey::from_slice(&scalar).is_ok()).then_some(scalar)
    }

    /// The uncompressed public point of `scalar`.
    pub fn public_point(self, scalar: &[u8]) -> Option<Vec<u8>> {
        per_curve!(self, c => Some(
            c::SecretKey::from_slice(scalar)
                .ok()?
                .public_key()
                .to_sec1_point(false)
                .as_bytes()
                .to_vec()
        ))
    }

    /// The uncompressed form of any point encoding OpenSSL reads: compressed,
    /// uncompressed, hybrid, or the point at infinity (a single zero byte).
    pub fn parse_point(self, bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes == INFINITY {
            return Some(INFINITY.to_vec());
        }
        let mut sec1 = bytes.to_vec();
        if let (Some(tag @ (6 | 7)), Some(last)) = (bytes.first(), bytes.last()) {
            if tag & 1 != last & 1 {
                return None;
            }
            sec1[0] = 4;
        }
        per_curve!(self, c => Some(
            c::PublicKey::from_sec1_bytes(&sec1)
                .ok()?
                .to_sec1_point(false)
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

/// The encodings of a public point that `getPublicKey` and `convertKey` name.
#[derive(Clone, Copy)]
pub enum PointFormat {
    Compressed,
    Uncompressed,
    Hybrid,
}

impl PointFormat {
    /// Encodes the uncompressed `point`; infinity has a single encoding.
    pub fn encode(self, point: &[u8]) -> Vec<u8> {
        let mut out = point.to_vec();
        if point == INFINITY {
            return out;
        }
        let y_is_odd = out[out.len() - 1] & 1;
        match self {
            Self::Uncompressed => {}
            Self::Compressed => {
                out.truncate(1 + point.len() / 2);
                out[0] = 2 | y_is_odd;
            }
            Self::Hybrid => out[0] = 6 | y_is_odd,
        }
        out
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
/// `ERR_INVALID_ARG_TYPE`, a bad `paramEncoding` `ERR_INVALID_ARG_VALUE`, an
/// unsupported name `ERR_CRYPTO_INVALID_CURVE`; none falls back to another curve.
pub(super) unsafe fn keygen_named_curve(options: f64) -> EcdhCurve {
    perry_runtime::validators::validate_object(options, "options");
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let value = object_field_value(options.get_nanbox_f64().to_bits(), b"namedCurve").bits();
    let Some(name) = string_from_jsvalue(value) else {
        perry_runtime::validators::throw_invalid_arg_type(
            "options.namedCurve",
            "of type string",
            f64::from_bits(value),
        );
    };
    // shortcut: "explicit" keys name their curve too; needs an encoder of
    // explicit domain parameters to change.
    let value = object_field_value(options.get_nanbox_f64().to_bits(), b"paramEncoding");
    let known = value.is_undefined()
        || value.is_null()
        || matches!(
            string_from_jsvalue(value.bits()).as_deref(),
            Some("named" | "explicit")
        );
    if !known {
        let received = super::mac::inspected(f64::from_bits(value.bits()));
        perry_runtime::validators::throw_invalid_arg_value(
            "options.paramEncoding",
            "is invalid",
            &received,
        );
    }
    EcdhCurve::from_keygen_name(&name).unwrap_or_else(|| throw_invalid_curve())
}

#[cfg(test)]
mod tests {
    use super::{EcdhCurve, PointFormat};

    const CURVES: [EcdhCurve; 4] = [
        EcdhCurve::P256,
        EcdhCurve::P384,
        EcdhCurve::P521,
        EcdhCurve::K256,
    ];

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
        assert_eq!(
            EcdhCurve::from_keygen_name("SECP256K1"),
            Some(EcdhCurve::K256)
        );
        assert_eq!(EcdhCurve::from_jwk_name("SECP256K1"), None);
        for name in ["p-521", "secp256r1", "K-256", "no-such-curve", ""] {
            assert_eq!(EcdhCurve::from_keygen_name(name), None, "{name}");
        }
    }

    #[test]
    fn a_scalar_is_an_integer_of_any_length() {
        for curve in CURVES {
            let mut one = vec![0; curve.width()];
            *one.last_mut().unwrap() = 1;
            assert_eq!(*curve.checked_scalar(&[1]).unwrap(), one);
            assert_eq!(
                *curve.checked_scalar(&[&[0; 9], &one[..]].concat()).unwrap(),
                one
            );
            let zeros = vec![0; curve.width()];
            let ones = vec![0xff; curve.width()];
            let long = vec![1; curve.width() + 1];
            for bad in [&[][..], &zeros, &ones, &long] {
                assert!(curve.checked_scalar(bad).is_none());
            }
        }
    }

    #[test]
    fn every_point_encoding_is_read() {
        for curve in CURVES {
            let point = curve.public_point(&curve.generate_scalar()).unwrap();
            for format in [
                PointFormat::Compressed,
                PointFormat::Uncompressed,
                PointFormat::Hybrid,
            ] {
                assert_eq!(curve.parse_point(&format.encode(&point)).unwrap(), point);
            }
            let mut wrong_parity = PointFormat::Hybrid.encode(&point);
            wrong_parity[0] ^= 1;
            assert!(curve.parse_point(&wrong_parity).is_none());
            assert!(curve.parse_point(&[]).is_none());
            assert_eq!(curve.parse_point(&[0]).unwrap(), [0]);
        }
    }

    #[test]
    fn every_curve_agrees_on_a_shared_secret() {
        for curve in CURVES {
            let a = curve.generate_scalar();
            let b = curve.generate_scalar();
            assert_eq!(a.len(), curve.width());
            let a_pub = curve.public_point(&a).unwrap();
            let b_pub = curve.public_point(&b).unwrap();
            assert_eq!(a_pub.len(), 1 + 2 * curve.width());
            let ab = curve.shared_secret(&a, &b_pub).unwrap();
            let ba = curve.shared_secret(&b, &a_pub).unwrap();
            assert_eq!(*ab, *ba);
            assert_eq!(ab.len(), curve.width());
            assert!(curve.shared_secret(&a, &[4, 1, 2]).is_none());
            assert_eq!(*curve.checked_scalar(&a).unwrap(), *a);
        }
    }
}
