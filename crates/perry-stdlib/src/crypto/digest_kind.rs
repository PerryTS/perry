//! The digests that an RSA or EC signature and OAEP can use.
use super::util::Pkcs1v15Sign;
use rsa::sha2::Digest as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RsaDigestKind {
    Md5,
    Ripemd160,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    Sha512_224,
    Sha512_256,
    Sha3_224,
    Sha3_256,
    Sha3_384,
    Sha3_512,
}

/// `$body` with `$type` as the digest that `$digest` names.
macro_rules! with_digest {
    ($digest:expr, $type:ident => $body:expr) => {
        with_digest!(@match $digest, $type => $body,
            Md5: md5::Md5,
            Ripemd160: ripemd::Ripemd160,
            Sha1: sha1::Sha1,
            Sha224: rsa::sha2::Sha224,
            Sha256: rsa::sha2::Sha256,
            Sha384: rsa::sha2::Sha384,
            Sha512: rsa::sha2::Sha512,
            Sha512_224: rsa::sha2::Sha512_224,
            Sha512_256: rsa::sha2::Sha512_256,
            Sha3_224: sha3::Sha3_224,
            Sha3_256: sha3::Sha3_256,
            Sha3_384: sha3::Sha3_384,
            Sha3_512: sha3::Sha3_512)
    };
    (@match $digest:expr, $type:ident => $body:expr, $($kind:ident: $path:path),*) => {
        match $digest {
            $($crate::crypto::digest_kind::RsaDigestKind::$kind => {
                type $type = $path;
                $body
            })*
        }
    };
}
pub(super) use with_digest;

impl RsaDigestKind {
    const ALL: [Self; 13] = [
        Self::Md5,
        Self::Ripemd160,
        Self::Sha1,
        Self::Sha224,
        Self::Sha256,
        Self::Sha384,
        Self::Sha512,
        Self::Sha512_224,
        Self::Sha512_256,
        Self::Sha3_224,
        Self::Sha3_256,
        Self::Sha3_384,
        Self::Sha3_512,
    ];

    /// The digest that `name` gives, as OpenSSL reads it: in any case and up to
    /// the first NUL. `None` also for one that Perry does not sign with.
    pub(super) fn named(name: &[u8]) -> Option<Self> {
        let name = name.split(|&byte| byte == 0).next()?.to_ascii_lowercase();
        Some(match std::str::from_utf8(&name).ok()? {
            "md5" | "rsa-md5" | "md5withrsaencryption" | "ssl3-md5" | "1.2.840.113549.2.5" => {
                Self::Md5
            }
            "ripemd160" | "ripemd-160" | "ripemd" | "rmd160" | "rsa-ripemd160"
            | "ripemd160withrsa" | "1.3.36.3.2.1" | "1.3.36.3.3.1.2" => Self::Ripemd160,
            "sha1"
            | "sha-1"
            | "rsa-sha1"
            | "rsa-sha1-2"
            | "sha1withrsaencryption"
            | "ssl3-sha1"
            | "dss1"
            | "1.3.14.3.2.26"
            | "1.2.840.113549.1.1.5" => Self::Sha1,
            "sha224"
            | "sha-224"
            | "sha2-224"
            | "rsa-sha224"
            | "sha224withrsaencryption"
            | "2.16.840.1.101.3.4.2.4"
            | "1.2.840.113549.1.1.14" => Self::Sha224,
            "sha256"
            | "sha-256"
            | "sha2-256"
            | "rsa-sha256"
            | "sha256withrsaencryption"
            | "2.16.840.1.101.3.4.2.1"
            | "1.2.840.113549.1.1.11" => Self::Sha256,
            "sha384"
            | "sha-384"
            | "sha2-384"
            | "rsa-sha384"
            | "sha384withrsaencryption"
            | "2.16.840.1.101.3.4.2.2"
            | "1.2.840.113549.1.1.12" => Self::Sha384,
            "sha512"
            | "sha-512"
            | "sha2-512"
            | "rsa-sha512"
            | "sha512withrsaencryption"
            | "2.16.840.1.101.3.4.2.3"
            | "1.2.840.113549.1.1.13" => Self::Sha512,
            "sha512-224"
            | "sha-512/224"
            | "sha2-512/224"
            | "rsa-sha512/224"
            | "sha512-224withrsaencryption"
            | "2.16.840.1.101.3.4.2.5"
            | "1.2.840.113549.1.1.15" => Self::Sha512_224,
            "sha512-256"
            | "sha-512/256"
            | "sha2-512/256"
            | "rsa-sha512/256"
            | "sha512-256withrsaencryption"
            | "2.16.840.1.101.3.4.2.6"
            | "1.2.840.113549.1.1.16" => Self::Sha512_256,
            "sha3-224"
            | "rsa-sha3-224"
            | "id-rsassa-pkcs1-v1_5-with-sha3-224"
            | "2.16.840.1.101.3.4.2.7"
            | "2.16.840.1.101.3.4.3.13" => Self::Sha3_224,
            "sha3-256"
            | "rsa-sha3-256"
            | "id-rsassa-pkcs1-v1_5-with-sha3-256"
            | "2.16.840.1.101.3.4.2.8"
            | "2.16.840.1.101.3.4.3.14" => Self::Sha3_256,
            "sha3-384"
            | "rsa-sha3-384"
            | "id-rsassa-pkcs1-v1_5-with-sha3-384"
            | "2.16.840.1.101.3.4.2.9"
            | "2.16.840.1.101.3.4.3.15" => Self::Sha3_384,
            "sha3-512"
            | "rsa-sha3-512"
            | "id-rsassa-pkcs1-v1_5-with-sha3-512"
            | "2.16.840.1.101.3.4.2.10"
            | "2.16.840.1.101.3.4.3.16" => Self::Sha3_512,
            _ => return None,
        })
    }

    pub(crate) fn digest(self, data: &[u8]) -> Vec<u8> {
        with_digest!(self, D => D::digest(data).to_vec())
    }

    pub(super) fn output_len(self) -> usize {
        with_digest!(self, D => <D as rsa::sha2::Digest>::output_size())
    }

    /// The digest whose object identifier has this content.
    pub(super) fn of_oid(oid: &[u8]) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.oid() == oid)
    }

    /// The name that OpenSSL writes.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Md5 => "md5",
            Self::Ripemd160 => "ripemd160",
            Self::Sha1 => "sha1",
            Self::Sha224 => "sha224",
            Self::Sha256 => "sha256",
            Self::Sha384 => "sha384",
            Self::Sha512 => "sha512",
            Self::Sha512_224 => "sha512-224",
            Self::Sha512_256 => "sha512-256",
            Self::Sha3_224 => "sha3-224",
            Self::Sha3_256 => "sha3-256",
            Self::Sha3_384 => "sha3-384",
            Self::Sha3_512 => "sha3-512",
        }
    }

    /// The content of the digest's object identifier.
    pub(super) fn oid(self) -> Vec<u8> {
        let nist = |last| vec![0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, last];
        match self {
            Self::Md5 => vec![0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x05],
            Self::Ripemd160 => vec![0x2b, 0x24, 0x03, 0x02, 0x01],
            Self::Sha1 => vec![0x2b, 0x0e, 0x03, 0x02, 0x1a],
            Self::Sha256 => nist(1),
            Self::Sha384 => nist(2),
            Self::Sha512 => nist(3),
            Self::Sha224 => nist(4),
            Self::Sha512_224 => nist(5),
            Self::Sha512_256 => nist(6),
            Self::Sha3_224 => nist(7),
            Self::Sha3_256 => nist(8),
            Self::Sha3_384 => nist(9),
            Self::Sha3_512 => nist(10),
        }
    }

    /// RSASSA-PKCS1-v1_5 with the `DigestInfo` that names this digest.
    /// `Pkcs1v15Sign::new` needs an `AssociatedOid`, which not all of them have.
    pub(super) fn pkcs1v15_scheme(self) -> Pkcs1v15Sign {
        const NULL: [u8; 2] = [0x05, 0x00];
        let element = |tag, content: &[u8]| [&[tag, content.len() as u8], content].concat();
        let algorithm = element(0x30, &[&element(0x06, &self.oid())[..], &NULL].concat());
        let hash_len = self.output_len();
        let length = algorithm.len() + 2 + hash_len;
        let info = [
            &[0x30, length as u8],
            &algorithm[..],
            &[0x04, hash_len as u8],
        ];
        Pkcs1v15Sign {
            hash_len: Some(hash_len),
            prefix: info.concat().into_boxed_slice(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_info_is_the_one_of_the_rsa_crate() {
        use RsaDigestKind as Kind;
        for (kind, scheme) in [
            (Kind::Sha224, Pkcs1v15Sign::new::<rsa::sha2::Sha224>()),
            (Kind::Sha256, Pkcs1v15Sign::new::<rsa::sha2::Sha256>()),
            (Kind::Sha384, Pkcs1v15Sign::new::<rsa::sha2::Sha384>()),
            (Kind::Sha512, Pkcs1v15Sign::new::<rsa::sha2::Sha512>()),
            (
                Kind::Sha512_224,
                Pkcs1v15Sign::new::<rsa::sha2::Sha512_224>(),
            ),
            (
                Kind::Sha512_256,
                Pkcs1v15Sign::new::<rsa::sha2::Sha512_256>(),
            ),
        ] {
            let own = kind.pkcs1v15_scheme();
            assert_eq!(own.hash_len, scheme.hash_len, "{kind:?}");
            assert_eq!(own.prefix, scheme.prefix, "{kind:?}");
        }
        let md5 = Kind::Md5.pkcs1v15_scheme();
        let expected = "3020300c06082a864886f70d020505000410";
        assert_eq!(perry_codec::hex::encode(&md5.prefix), expected);
        let sha1 = Kind::Sha1.pkcs1v15_scheme();
        let expected = "3021300906052b0e03021a05000414";
        assert_eq!(perry_codec::hex::encode(&sha1.prefix), expected);
    }

    #[test]
    fn a_name_ends_at_its_first_nul() {
        let named = RsaDigestKind::named;
        assert_eq!(named(b"RSA-SHA3-256\0x"), Some(RsaDigestKind::Sha3_256));
        assert_eq!(
            named(b"2.16.840.1.101.3.4.2.1"),
            Some(RsaDigestKind::Sha256)
        );
        for unknown in [&b""[..], b"\0sha256", b"sha3", b"sm3", b" sha256"] {
            assert_eq!(named(unknown), None);
        }
    }
}
