//! The big-number operations of finite-field Diffie-Hellman: OpenSSL's, as in
//! Node, and `num-bigint`'s on WASI, where OpenSSL cannot build.
#[cfg(target_os = "wasi")]
use super::*;

/// The residue `(add, rem)` of OpenSSL's safe primes for `generator`, which
/// makes the generator's order the large prime factor of `p - 1`.
fn residue(generator: &[u8]) -> (u32, u32) {
    match generator {
        [2] => (24, 23),
        [5] => (60, 59),
        _ => (12, 11),
    }
}

#[cfg(not(target_os = "wasi"))]
pub(super) use openssl_backend::{is_prime, mod_exp, safe_prime};

#[cfg(not(target_os = "wasi"))]
mod openssl_backend {
    use super::residue;
    use openssl_sys as ffi;
    use std::ffi::c_int;

    unsafe extern "C" {
        fn BN_check_prime(
            p: *const ffi::BIGNUM,
            ctx: *mut ffi::BN_CTX,
            cb: *mut ffi::BN_GENCB,
        ) -> c_int;
    }

    struct Number(*mut ffi::BIGNUM);

    impl Number {
        fn new() -> Self {
            let number = unsafe { ffi::BN_new() };
            assert!(!number.is_null(), "out of memory");
            Self(number)
        }

        fn from_bytes(bytes: &[u8]) -> Self {
            let number = Self::new();
            let read = unsafe { ffi::BN_bin2bn(bytes.as_ptr(), bytes.len() as c_int, number.0) };
            assert!(!read.is_null(), "out of memory");
            number
        }

        fn from_word(word: u32) -> Self {
            Self::from_bytes(&word.to_be_bytes())
        }

        /// Big-endian, padded to `len` bytes.
        fn to_bytes(&self, len: usize) -> Option<Vec<u8>> {
            let mut bytes = vec![0u8; len];
            let written = unsafe { ffi::BN_bn2binpad(self.0, bytes.as_mut_ptr(), len as c_int) };
            (written == len as c_int).then_some(bytes)
        }
    }

    impl Drop for Number {
        fn drop(&mut self) {
            unsafe { ffi::BN_clear_free(self.0) };
        }
    }

    struct Context(*mut ffi::BN_CTX);

    impl Context {
        fn new() -> Self {
            let context = unsafe { ffi::BN_CTX_new() };
            assert!(!context.is_null(), "out of memory");
            Self(context)
        }
    }

    impl Drop for Context {
        fn drop(&mut self) {
            unsafe { ffi::BN_CTX_free(self.0) };
        }
    }

    /// A fresh safe prime of exactly `bits` bits.
    pub(in crate::crypto) fn safe_prime(bits: usize, generator: &[u8]) -> Option<Vec<u8>> {
        let (add, rem) = residue(generator);
        let (prime, add, rem) = (
            Number::new(),
            Number::from_word(add),
            Number::from_word(rem),
        );
        let done = unsafe {
            ffi::BN_generate_prime_ex(
                prime.0,
                bits as c_int,
                1,
                add.0,
                rem.0,
                std::ptr::null_mut(),
            )
        };
        if done != 1 {
            unsafe { ffi::ERR_clear_error() };
            return None;
        }
        prime.to_bytes(bits.div_ceil(8))
    }

    pub(in crate::crypto) fn is_prime(number: &[u8]) -> bool {
        let number = Number::from_bytes(number);
        unsafe { BN_check_prime(number.0, Context::new().0, std::ptr::null_mut()) == 1 }
    }

    /// `base ^ exponent mod modulus` at the modulus's width, in a time that
    /// does not depend on the exponent. `None` for an even modulus.
    pub(in crate::crypto) fn mod_exp(
        base: &[u8],
        exponent: &[u8],
        modulus: &[u8],
    ) -> Option<Vec<u8>> {
        const BN_FLG_CONSTTIME: c_int = 0x04;
        if modulus.last()? & 1 == 0 {
            return None;
        }
        let (power, base) = (Number::new(), Number::from_bytes(base));
        let (exponent, number) = (Number::from_bytes(exponent), Number::from_bytes(modulus));
        let done = unsafe {
            ffi::BN_set_flags(exponent.0, BN_FLG_CONSTTIME);
            ffi::BN_mod_exp(power.0, base.0, exponent.0, number.0, Context::new().0)
        };
        if done != 1 {
            unsafe { ffi::ERR_clear_error() };
            return None;
        }
        power.to_bytes(modulus.len())
    }
}

#[cfg(target_os = "wasi")]
pub(super) fn safe_prime(bits: usize, generator: &[u8]) -> Option<Vec<u8>> {
    let (add, rem) = residue(generator);
    super::prime::generate_prime_biguint(bits, true, Some(add.into()), Some(rem.into()))
        .map(|prime| prime.to_bytes_be())
}

#[cfg(target_os = "wasi")]
pub(super) fn is_prime(number: &[u8]) -> bool {
    super::prime::is_probable_prime(&RsaBigUint::from_bytes_be(number))
}

#[cfg(target_os = "wasi")]
pub(super) fn mod_exp(base: &[u8], exponent: &[u8], modulus: &[u8]) -> Option<Vec<u8>> {
    if modulus.last()? & 1 == 0 {
        return None;
    }
    let number = RsaBigUint::from_bytes_be;
    let power = number(base).modpow(&number(exponent), &number(modulus));
    Some(bigint_to_padded_bytes(&power, modulus.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::util::RsaBigUint;

    #[test]
    fn a_safe_prime_has_the_size_and_residue_asked_for() {
        for (bits, generator, modulus, rem) in [
            (512, [2], 24u32, 23u32),
            (513, [5], 60, 59),
            (520, [3], 12, 11),
        ] {
            let bytes = safe_prime(bits, &generator).unwrap();
            let prime = RsaBigUint::from_bytes_be(&bytes);
            assert_eq!(prime.bits() as usize, bits);
            assert!(&prime % modulus == RsaBigUint::from(rem));
            assert!(is_prime(&bytes));
            assert!(is_prime(&(prime >> 1usize).to_bytes_be()));
            assert_ne!(safe_prime(bits, &generator).unwrap(), bytes);
        }
    }

    #[test]
    fn mod_exp_keeps_the_width_of_the_modulus() {
        assert_eq!(mod_exp(&[5], &[3], &[1, 1]).unwrap(), [0, 125]);
        assert_eq!(mod_exp(&[5], &[], &[23]).unwrap(), [1]);
        assert_eq!(mod_exp(&[5], &[3], &[22]), None);
    }
}
