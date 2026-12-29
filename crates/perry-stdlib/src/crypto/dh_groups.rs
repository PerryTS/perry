//! The MODP groups `crypto.getDiffieHellman(name)` serves (RFC 2409, RFC 3526).
use super::*;

pub(super) struct Group {
    name: &'static str,
    bits: usize,
    /// The constant that makes the group's prime a safe prime.
    offset: u32,
    /// The private key length OpenSSL uses for the group's prime.
    private_bits: Option<usize>,
}

const fn group(name: &'static str, bits: usize, offset: u32, private_bits: Option<usize>) -> Group {
    Group {
        name,
        bits,
        offset,
        private_bits,
    }
}

static GROUPS: [Group; 8] = [
    group("modp1", 768, 149_686, None),
    group("modp2", 1024, 129_093, None),
    group("modp5", 1536, 741_804, Some(200)),
    group("modp14", 2048, 124_476, Some(225)),
    group("modp15", 3072, 1_690_314, Some(275)),
    group("modp16", 4096, 240_904, Some(325)),
    group("modp17", 6144, 929_484, Some(375)),
    GROUP_18,
];

const GROUP_18: Group = group("modp18", 8192, 4_743_158, Some(400));

/// The modp18 prime. Every group's prime is
/// `2^n - 2^(n-64) - 1 + 2^64 * (floor(2^(n-130) * pi) + offset)`, so this one
/// holds the digits of pi of all of them.
const PRIME_18: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74",
    "020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437",
    "4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05",
    "98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB",
    "9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B",
    "E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718",
    "3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33",
    "A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7",
    "ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864",
    "D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2",
    "08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A92108011A723C12A787E6D7",
    "88719A10BDBA5B2699C327186AF4E23C1A946834B6150BDA2583E9CA2AD44CE8",
    "DBBBC2DB04DE8EF92E8EFC141FBECAA6287C59474E6BC05D99B2964FA090C3A2",
    "233BA186515BE7ED1F612970CEE2D7AFB81BDD762170481CD0069127D5B05AA9",
    "93B4EA988D8FDDC186FFB7DC90A6C08F4DF435C93402849236C3FAB4D27C7026",
    "C1D4DCB2602646DEC9751E763DBA37BDF8FF9406AD9E530EE5DB382F413001AE",
    "B06A53ED9027D831179727B0865A8918DA3EDBEBCF9B14ED44CE6CBACED4BB1B",
    "DB7F1447E6CC254B332051512BD7AF426FB8F401378CD2BF5983CA01C64B92EC",
    "F032EA15D1721D03F482D7CE6E74FEF6D55E702F46980C82B5A84031900B1C9E",
    "59E7C97FBEC7E8F323A97A7E36CC88BE0F1D45B7FF585AC54BD407B22B4154AA",
    "CC8F6D7EBF48E1D814CC5ED20F8037E0A79715EEF29BE32806A1D58BB7C5DA76",
    "F550AA3D8A1FBFF0EB19CCB1A313D55CDA56C9EC2EF29632387FE8D76E3C0468",
    "043E8F663F4860EE12BF2D5B0B7474D6E694F91E6DBE115974A3926F12FEE5E4",
    "38777CB6A932DF8CD8BEC4D073B931BA3BC832B68D9DD300741FA7BF8AFC47ED",
    "2576F6936BA424663AAB639C5AE4F5683423B4742BF1C978238F16CBE39D652D",
    "E3FDB8BEFC848AD922222E04A4037C0713EB57A81A23F0C73473FC646CEA306B",
    "4BCBC8862F8385DDFA9D4B7FA2C087E879683303ED5BDD3A062B3CF5B3A278A6",
    "6D2A13F83F44F82DDF310EE074AB6A364597E899A0255DC164F31CC50846851D",
    "F9AB48195DED7EA1B1D510BD7EE74D73FAF36BC31ECFA268359046F4EB879F92",
    "4009438B481C6CD7889A002ED5EE382BC9190DA6FC026E479558E4475677E9AA",
    "9E3050E2765694DFC81F56E880B96E7160C980DD98EDD3DFFFFFFFFFFFFFFFFF",
);

impl Group {
    /// Node compares the names without case.
    pub(super) fn by_name(name: &str) -> Option<&'static Group> {
        GROUPS
            .iter()
            .find(|group| group.name.eq_ignore_ascii_case(name))
    }

    pub(super) fn by_prime(prime: &[u8]) -> Option<&'static Group> {
        GROUPS
            .iter()
            .find(|group| group.bits == prime.len() * 8 && group.prime() == prime)
    }

    pub(super) fn private_bits(&self) -> Option<usize> {
        self.private_bits
    }

    pub(super) fn prime(&self) -> Vec<u8> {
        let one = RsaBigUint::from(1u32);
        let prime_18 = perry_codec::hex::decode(PRIME_18).expect("a hex constant");
        let middle_18 = (RsaBigUint::from_bytes_be(&prime_18) >> 64usize) + &one
            - ((&one << (GROUP_18.bits - 64)) - (&one << (GROUP_18.bits - 128)));
        let pi = (middle_18 - RsaBigUint::from(GROUP_18.offset)) >> (GROUP_18.bits - self.bits);
        let prime = (&one << self.bits) - (&one << (self.bits - 64)) - &one
            + ((pi + RsaBigUint::from(self.offset)) << 64usize);
        prime.to_bytes_be()
    }
}

#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;
    use openssl_sys as ffi;

    #[test]
    fn the_groups_are_the_ones_openssl_has() {
        type Get = unsafe extern "C" fn(*mut ffi::BIGNUM) -> *mut ffi::BIGNUM;
        let expected: [Get; 8] = [
            ffi::BN_get_rfc2409_prime_768,
            ffi::BN_get_rfc2409_prime_1024,
            ffi::BN_get_rfc3526_prime_1536,
            ffi::BN_get_rfc3526_prime_2048,
            ffi::BN_get_rfc3526_prime_3072,
            ffi::BN_get_rfc3526_prime_4096,
            ffi::BN_get_rfc3526_prime_6144,
            ffi::BN_get_rfc3526_prime_8192,
        ];
        for (group, get) in GROUPS.iter().zip(expected) {
            let prime = unsafe {
                let bn = get(std::ptr::null_mut());
                let mut bytes = vec![0u8; group.bits / 8];
                assert_eq!(ffi::BN_bn2bin(bn, bytes.as_mut_ptr()) as usize, bytes.len());
                ffi::BN_free(bn);
                bytes
            };
            assert!(group.prime() == prime, "{}", group.name);
            assert!(std::ptr::eq(Group::by_prime(&prime).unwrap(), group));
        }
    }
}
