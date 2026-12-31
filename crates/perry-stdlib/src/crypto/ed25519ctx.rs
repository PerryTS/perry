//! Ed25519ctx (RFC 8032, section 5.1): Ed25519 with a context string, for the
//! `context` of `crypto.sign` and `crypto.verify`. `ed25519-dalek` has only
//! plain Ed25519 and the form for a prehashed message.
//!
//! Every hash but the one of the secret key starts with `dom2(0, context)`, so
//! a signature holds for its own context only, and never as a plain one. An
//! empty context is plain Ed25519, as in OpenSSL; the caller handles that.

use super::*;
use curve25519_dalek::{EdwardsPoint, Scalar};
use ed25519_dalek::{SigningKey, VerifyingKey};

/// SHA-512 of `dom2(0, context)` and `parts`, as a scalar.
fn hash_to_scalar(context: &[u8], parts: [&[u8]; 3]) -> Scalar {
    let length = u8::try_from(context.len()).expect("the caller checks the length");
    let mut hash = sha2::Sha512::new()
        .chain_update(b"SigEd25519 no Ed25519 collisions")
        .chain_update([0, length])
        .chain_update(context);
    for part in parts {
        hash.update(part);
    }
    Scalar::from_bytes_mod_order_wide(&hash.finalize().into())
}

/// The signature of `message`. `context` has 1 to 255 bytes.
pub(super) fn sign(key: &SigningKey, context: &[u8], message: &[u8]) -> [u8; 64] {
    let expanded = Zeroizing::new(<[u8; 64]>::from(sha2::Sha512::digest(key.as_bytes())));
    let secret = Zeroizing::new(key.to_scalar());
    let nonce = Zeroizing::new(hash_to_scalar(context, [&expanded[32..], message, &[]]));
    let r = EdwardsPoint::mul_base(&nonce).compress();
    let k = hash_to_scalar(
        context,
        [r.as_bytes(), key.verifying_key().as_bytes(), message],
    );
    let s = *nonce + k * *secret;
    let mut signature = [0; 64];
    signature[..32].copy_from_slice(r.as_bytes());
    signature[32..].copy_from_slice(s.as_bytes());
    signature
}

/// Whether `signature` signs `message` under `context`, of 1 to 255 bytes. As
/// `VerifyingKey::verify_strict`, it refuses a key and an R of low order.
pub(super) fn verify(key: &VerifyingKey, context: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(signature) = <&[u8; 64]>::try_from(signature) else {
        return false;
    };
    let (r, s) = signature.split_at(32);
    let s = <[u8; 32]>::try_from(s).expect("the second half");
    let Some(s) = Option::<Scalar>::from(Scalar::from_canonical_bytes(s)) else {
        return false;
    };
    let k = hash_to_scalar(context, [r, key.as_bytes(), message]);
    let expected = EdwardsPoint::vartime_double_scalar_mul_basepoint(&k, &-key.to_edwards(), &s);
    !key.is_weak() && !expected.is_small_order() && expected.compress().as_bytes()[..] == *r
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer as _;

    fn bytes<const N: usize>(hex: &str) -> [u8; N] {
        perry_codec::hex::decode(hex).unwrap().try_into().unwrap()
    }

    const SECRET: &str = "0305334e381af78f141cb666f6199f57bc3495335a256a95bd2a55bf546663f6";
    const PUBLIC: &str = "dfc9425e4f968f7f0c29f0259cf5f9aed6851c2bb4ad8bfb860cfee0ab248292";

    /// RFC 8032, section 7.2: secret key, public key, message, context, signature.
    const VECTORS: [[&str; 5]; 4] = [
        [
            SECRET,
            PUBLIC,
            "f726936d19c800494e3fdaff20b276a8",
            "foo",
            "55a4cc2f70a54e04288c5f4cd1e45a7bb520b36292911876cada7323198dd87a\
             8b36950b95130022907a7fb7c4e9b2d5f6cca685a587b4b21f4b888e4e7edb0d",
        ],
        [
            SECRET,
            PUBLIC,
            "f726936d19c800494e3fdaff20b276a8",
            "bar",
            "fc60d5872fc46b3aa69f8b5b4351d5808f92bcc044606db097abab6dbcb1aee3\
             216c48e8b3b66431b5b186d1d28f8ee15a5ca2df6668346291c2043d4eb3e90d",
        ],
        [
            SECRET,
            PUBLIC,
            "508e9e6882b979fea900f62adceaca35",
            "foo",
            "8b70c1cc8310e1de20ac53ce28ae6e7207f33c3295e03bb5c0732a1d20dc6490\
             8922a8b052cf99b7c4fe107a5abb5b2c4085ae75890d02df26269d8945f84b0b",
        ],
        [
            "ab9c2853ce297ddab85c993b3ae14bcad39b2c682beabc27d6d4eb20711d6560",
            "0f1d1274943b91415889152e893d80e93275a1fc0b65fd71b4b0dda10ad7d772",
            "f726936d19c800494e3fdaff20b276a8",
            "foo",
            "21655b5f1aa965996b3f97b3c849eafba922a0a62992f73b3d1b73106a84ad85\
             e9b86a7b6005ea868337ff2d20a7f5fbd4cd10b0be49a68da2b2e0dc0ad8960f",
        ],
    ];

    #[test]
    fn rfc_8032_vectors() {
        for [secret, public, message, context, signature] in VECTORS {
            let key = SigningKey::from_bytes(&bytes(secret));
            let public_key = key.verifying_key();
            let (message, context) = (bytes::<16>(message), context.as_bytes());
            assert_eq!(public_key.to_bytes(), bytes(public));
            assert_eq!(sign(&key, context, &message), bytes(signature));
            assert!(verify(
                &public_key,
                context,
                &message,
                &bytes::<64>(signature)
            ));
        }
    }

    #[test]
    fn a_signature_holds_for_its_own_context_and_message() {
        let key = SigningKey::from_bytes(&bytes(SECRET));
        let public = key.verifying_key();
        let long = [7; 255];
        let signature = sign(&key, &long, b"message");
        assert!(verify(&public, &long, b"message", &signature));
        assert!(!verify(&public, &long[1..], b"message", &signature));
        assert!(!verify(&public, &long, b"messagf", &signature));
        assert!(!verify(&public, &long, b"message", &signature[..63]));
        let plain = key.sign(b"message").to_bytes();
        assert!(!verify(&public, &long, b"message", &plain));
        let signature = ed25519_dalek::Signature::from_bytes(&signature);
        assert!(public.verify_strict(b"message", &signature).is_err());
    }

    #[test]
    fn an_s_above_the_group_order_is_refused() {
        let key = SigningKey::from_bytes(&bytes(SECRET));
        let mut signature = sign(&key, b"a", b"message");
        // The same scalar plus the group order.
        let order: [u8; 32] =
            bytes("edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010");
        let mut carry = 0;
        for (byte, add) in signature[32..].iter_mut().zip(order) {
            let sum = u16::from(*byte) + u16::from(add) + carry;
            (*byte, carry) = (sum as u8, sum >> 8);
        }
        assert_eq!(carry, 0);
        assert!(!verify(&key.verifying_key(), b"a", b"message", &signature));
    }

    #[test]
    fn a_key_or_r_of_low_order_is_refused() {
        // With the identity as the key and as R, S = 0 solves the equation.
        let mut identity = [0; 32];
        identity[0] = 1;
        let mut signature = [0; 64];
        signature[0] = 1;
        let weak = VerifyingKey::from_bytes(&identity).unwrap();
        assert!(!verify(&weak, b"a", b"message", &signature));
        // The holder of an ordinary key can make R the identity: S = k * secret.
        let key = SigningKey::from_bytes(&bytes(SECRET));
        let public = key.verifying_key();
        let k = hash_to_scalar(b"a", [&identity, public.as_bytes(), b"message"]);
        signature[32..].copy_from_slice((k * key.to_scalar()).as_bytes());
        assert!(!verify(&public, b"a", b"message", &signature));
    }
}
