//! OpenSSL's limits on the key derivation of an encrypted key.

use pkcs5::pbes2::Kdf;

/// The message and the `code` of node's error.
pub type Refusal = (&'static str, &'static str);

const ILLEGAL_SCRYPT: Refusal = (
    "error:030000AB:digital envelope routines::illegal scrypt parameters",
    "ERR_OSSL_EVP_ILLEGAL_SCRYPT_PARAMETERS",
);
const MEMORY_LIMIT: Refusal = (
    "error:030000AC:digital envelope routines::memory limit exceeded",
    "ERR_OSSL_EVP_MEMORY_LIMIT_EXCEEDED",
);
const ITERATION_COUNT: Refusal = (
    "error:1C80007B:Provider routines::invalid iteration count",
    "ERR_OSSL_INVALID_ITERATION_COUNT",
);
const NEGATIVE_COUNT: Refusal = (
    "error:0780007D:common libcrypto routines::param unsigned integer negative value unsupported",
    "ERR_OSSL_CRYPTO_PARAM_UNSIGNED_INTEGER_NEGATIVE_VALUE_UNSUPPORTED",
);

/// OpenSSL's `SCRYPT_MAX_MEM`.
const SCRYPT_MEMORY: u128 = 32 << 20;

/// Checks the numbers of a PBES2 key derivation. `pkcs5` has no limits.
pub fn check_kdf(kdf: &Kdf) -> Result<(), Refusal> {
    match kdf {
        Kdf::Scrypt(it) => check_scrypt(
            it.cost_parameter,
            it.block_size.into(),
            it.parallelization.into(),
        ),
        Kdf::Pbkdf2(it) => check_iterations(it.iteration_count.into()),
        _ => Ok(()),
    }
}

/// Checks the cost `n`, the block size `r` and the parallelization `p`.
fn check_scrypt(n: u64, r: u64, p: u64) -> Result<(), Refusal> {
    if r == 0 || p == 0 || n < 2 || !n.is_power_of_two() {
        return Err(ILLEGAL_SCRYPT);
    }
    let too_many_blocks = p > ((1 << 30) - 1) / r;
    let too_high_cost = r < 4 && n >= 1 << (16 * r);
    // The blocks of all lanes, and the table with its two spare entries.
    let memory = 128 * u128::from(r) * (u128::from(p) + u128::from(n) + 2);
    if too_many_blocks || too_high_cost || memory > SCRYPT_MEMORY {
        return Err(MEMORY_LIMIT);
    }
    Ok(())
}

/// Checks the iteration count of PBKDF2 or of a PKCS#12 algorithm. OpenSSL reads
/// it as an `int`.
pub fn check_iterations(count: u64) -> Result<(), Refusal> {
    match count {
        0 => Err(ITERATION_COUNT),
        1..=0x7fff_ffff => Ok(()),
        _ => Err(NEGATIVE_COUNT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrypt_numbers_have_the_limits_of_openssl() {
        for (n, r, p) in [
            (16384, 8, 1),
            (2, 8, 1),
            (16384, 15, 1),
            (2, 8, 30_000),
            (32768, 1, 1),
        ] {
            assert_eq!(check_scrypt(n, r, p), Ok(()), "{n} {r} {p}");
        }
        for (n, r, p) in [
            (0, 8, 1),
            (1, 8, 1),
            (3, 8, 1),
            (16384, 0, 1),
            (16384, 8, 0),
        ] {
            assert_eq!(check_scrypt(n, r, p), Err(ILLEGAL_SCRYPT), "{n} {r} {p}");
        }
        for (n, r, p) in [
            (32768, 8, 1),
            (16384, 16, 1),
            (1 << 20, 8, 1),
            (1 << 40, 8, 1),
            (1 << 63, 65535, 65535),
            (65536, 1, 1),
            (2, 65535, 65535),
        ] {
            assert_eq!(check_scrypt(n, r, p), Err(MEMORY_LIMIT), "{n} {r} {p}");
        }
    }

    #[test]
    fn an_iteration_count_is_a_positive_int() {
        assert_eq!(check_iterations(0), Err(ITERATION_COUNT));
        assert_eq!(check_iterations(1), Ok(()));
        assert_eq!(check_iterations(i32::MAX as u64), Ok(()));
        assert_eq!(check_iterations(1 << 31), Err(NEGATIVE_COUNT));
        assert_eq!(check_iterations(u64::MAX), Err(NEGATIVE_COUNT));
    }
}
