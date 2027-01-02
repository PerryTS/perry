//! The key encapsulation of EC and X25519 keys, DHKEM of RFC 9180, and that of
//! RSA keys, RSASVE of NIST SP 800-56B.
use super::rsa_cipher::{private_operation, public_operation};
use super::*;

/// The ciphertext and the shared secret of an encapsulation.
pub(super) type Encapsulated = (Vec<u8>, Zeroizing<Vec<u8>>);

/// A DHKEM of RFC 9180, section 7.1.
#[derive(Clone, Copy)]
pub(super) enum Dhkem {
    P256,
    P384,
    P521,
    X25519,
}

impl Dhkem {
    /// `None` for secp256k1, which has no DHKEM.
    fn of_curve(curve: EcdhCurve) -> Option<Self> {
        match curve {
            EcdhCurve::P256 => Some(Self::P256),
            EcdhCurve::P384 => Some(Self::P384),
            EcdhCurve::P521 => Some(Self::P521),
            EcdhCurve::K256 => None,
        }
    }

    /// `ExtractAndExpand` of section 4.1: the shared secret of the
    /// Diffie-Hellman output `dh`, the ephemeral public key `enc` and the
    /// recipient's public key.
    pub(super) fn shared_secret(
        self,
        dh: &[u8],
        enc: &[u8],
        recipient: &[u8],
    ) -> Zeroizing<Vec<u8>> {
        let (id, length) = match self {
            Self::P256 => (0x10u16, 32u16),
            Self::P384 => (0x11, 48),
            Self::P521 => (0x12, 64),
            Self::X25519 => (0x20, 32),
        };
        let id = id.to_be_bytes();
        let key = Zeroizing::new([b"HPKE-v1", b"KEM".as_slice(), &id, b"eae_prk", dh].concat());
        let info = [
            length.to_be_bytes().as_slice(),
            b"HPKE-v1KEM",
            &id,
            b"shared_secret",
            enc,
            recipient,
        ]
        .concat();
        let mut shared = Zeroizing::new(vec![0; length.into()]);
        match self {
            Self::P256 | Self::X25519 => {
                Hkdf::<Sha256>::new(Some(&[]), &key).expand(&info, &mut shared)
            }
            Self::P384 => Hkdf::<Sha384>::new(Some(&[]), &key).expand(&info, &mut shared),
            Self::P521 => Hkdf::<Sha512>::new(Some(&[]), &key).expand(&info, &mut shared),
        }
        .expect("one digest is a valid HKDF output length");
        shared
    }
}

pub(super) fn ec_encapsulate(public: &EcPublicKey) -> Option<Encapsulated> {
    let (name, recipient) = public.crv_and_point();
    let curve = EcdhCurve::from_jwk_name(name)?;
    let kem = Dhkem::of_curve(curve)?;
    let ephemeral = curve.generate_scalar();
    let enc = curve.public_point(&ephemeral)?;
    let dh = curve.shared_secret(&ephemeral, &recipient)?;
    let shared = kem.shared_secret(&dh, &enc, &recipient);
    Some((enc, shared))
}

pub(super) fn ec_decapsulate(private: &EcSigningKey, enc: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (name, recipient) = private.public_key().crv_and_point();
    let curve = EcdhCurve::from_jwk_name(name)?;
    let kem = Dhkem::of_curve(curve)?;
    // A compressed point is refused, a hybrid one is not, as in OpenSSL.
    if enc.len() != recipient.len() {
        return None;
    }
    let dh = curve.shared_secret(&private.scalar(), &curve.parse_point(enc)?)?;
    Some(kem.shared_secret(&dh, enc, &recipient))
}

/// Whether `bytes`, as long as the modulus n of `key`, is a number above 1 and
/// below n - 1: the other numbers below n encrypt to themselves or n minus it.
fn is_secret_value(key: &impl PublicKeyParts, bytes: &[u8]) -> bool {
    let mut last = rsa_n(key).to_bytes_be();
    // The modulus is odd, so nothing is borrowed.
    *last.last_mut().expect("a modulus is not empty") -= 1;
    let (low, high) = bytes.split_at(bytes.len() - 1);
    bytes < last.as_slice() && (high[0] > 1 || low.iter().any(|&byte| byte != 0))
}

pub(super) fn rsa_encapsulate(key: &RsaPublicKey) -> Encapsulated {
    let mut secret = Zeroizing::new(vec![0; key.size()]);
    let unused_bits = key.size() * 8 - key.n().bit_width() as usize;
    loop {
        rand::rng().fill_bytes(&mut secret);
        secret[0] &= 0xff >> unused_bits;
        if is_secret_value(key, &secret) {
            return (public_operation(key, &secret).to_vec(), secret);
        }
    }
}

pub(super) fn rsa_decapsulate(
    key: &RsaPrivateKey,
    ciphertext: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
    if ciphertext.len() != key.size() || !is_secret_value(key, ciphertext) {
        return None;
    }
    private_operation(key, ciphertext)
}

#[cfg(test)]
#[path = "dhkem_tests.rs"]
mod dhkem_tests;
