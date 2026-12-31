//! Encryption of a private key with a passphrase: PBES2 in PKCS#8, and the
//! `Proc-Type` / `DEK-Info` headers of a PKCS#1 or SEC1 PEM.
use super::*;
use pkcs8::der::pem;
use pkcs8::pkcs5::pbes2;

const NOT_DEK_INFO: KeyRefusal = (
    "error:04800069:PEM routines::not dek info",
    "ERR_OSSL_PEM_NOT_DEK_INFO",
);
const NOT_ENCRYPTED: KeyRefusal = (
    "error:0480006A:PEM routines::not encrypted",
    "ERR_OSSL_PEM_NOT_ENCRYPTED",
);
const UNSUPPORTED_ENCRYPTION: KeyRefusal = (
    "error:04800072:PEM routines::unsupported encryption",
    "ERR_OSSL_PEM_UNSUPPORTED_ENCRYPTION",
);
const MISSING_IV: KeyRefusal = (
    "error:04800081:PEM routines::missing dek iv",
    "ERR_OSSL_PEM_MISSING_DEK_IV",
);
const BAD_IV: KeyRefusal = (
    "error:04800067:PEM routines::bad iv chars",
    "ERR_OSSL_PEM_BAD_IV_CHARS",
);

/// OpenSSL writes no SEC1 PEM with an empty passphrase. It writes a PKCS#1 one.
pub(super) const EMPTY_PASSPHRASE: KeyRefusal = (
    "error:0480006F:PEM routines::read key",
    "ERR_OSSL_PEM_READ_KEY",
);

/// The cipher and the passphrase a private key is written with.
pub(super) struct KeyEncryption {
    cipher: CipherKind,
    passphrase: Zeroizing<Vec<u8>>,
}

/// The cipher called `name`, if a key can be encrypted with it.
fn key_cipher(name: &str) -> Option<CipherKind> {
    cipher_by_name(name).filter(|cipher| cipher.mode == Mode::Cbc)
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("OS RNG");
    bytes
}

impl KeyEncryption {
    pub(super) fn new(cipher: &str, passphrase: Zeroizing<Vec<u8>>) -> Option<Self> {
        let cipher = key_cipher(cipher)?;
        Some(Self { cipher, passphrase })
    }

    pub(super) fn has_empty_passphrase(&self) -> bool {
        self.passphrase.is_empty()
    }

    /// A private key's PKCS#8 `pem` as an `ENCRYPTED PRIVATE KEY`.
    pub(super) fn encrypt_pkcs8(&self, pem: &str) -> Option<String> {
        let der = Zeroizing::new(pem::decode_vec(pem.as_bytes()).ok()?.1);
        let mut params = pbes2::Parameters::generate();
        params.encryption = match (self.cipher.block_len(), self.cipher.key_len) {
            (16, 16) => pbes2::EncryptionScheme::Aes128Cbc { iv: random() },
            (16, 24) => pbes2::EncryptionScheme::Aes192Cbc { iv: random() },
            (16, 32) => pbes2::EncryptionScheme::Aes256Cbc { iv: random() },
            (8, 24) => pbes2::EncryptionScheme::DesEde3Cbc { iv: random() },
            _ => return None,
        };
        let encrypted = pkcs8::PrivateKeyInfoRef::try_from(der.as_slice())
            .ok()?
            .encrypt_with_params(params, &*self.passphrase)
            .ok()?;
        pem::encode_string(
            ENCRYPTED_PRIVATE_KEY_LABEL,
            pem::LineEnding::LF,
            encrypted.as_bytes(),
        )
        .ok()
    }

    /// A PKCS#1 or SEC1 `pem` with its content encrypted, under the same label.
    pub(super) fn encrypt_traditional(&self, pem: &str) -> Option<String> {
        let (label, der) = pem::decode_vec(pem.as_bytes()).ok()?;
        let der = Zeroizing::new(der);
        let block = self.cipher.block_len();
        let padding = block - der.len() % block;
        let mut data = Zeroizing::new(Vec::with_capacity(der.len() + padding));
        data.extend_from_slice(&der);
        data.resize(der.len() + padding, padding as u8);
        let mut iv = random::<16>();
        let iv = &mut iv[..self.cipher.iv_len];
        let hex: String = iv.iter().map(|byte| format!("{byte:02X}")).collect();
        let key = derived_key(self.cipher, &self.passphrase, iv);
        block_crypt(self.cipher, &key, iv, true, &mut data)?;
        let pem = pem::encode_string(label, pem::LineEnding::LF, &data).ok()?;
        let (begin, rest) = pem.split_once('\n')?;
        let name = self.cipher.name.to_ascii_uppercase();
        Some(format!(
            "{begin}\nProc-Type: 4,ENCRYPTED\nDEK-Info: {name},{hex}\n\n{rest}"
        ))
    }
}

/// OpenSSL's `EVP_BytesToKey` with MD5 and one round: the only derivation this
/// format has. The start of the IV is the salt.
fn derived_key(cipher: CipherKind, passphrase: &[u8], iv: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut key = Zeroizing::new(Vec::with_capacity(cipher.key_len + 16));
    while key.len() < cipher.key_len {
        let last = key.len().saturating_sub(16);
        let mut digest = Md5::new();
        Md5Digest::update(&mut digest, &key[last..]);
        Md5Digest::update(&mut digest, passphrase);
        Md5Digest::update(&mut digest, &iv[..8]);
        key.extend_from_slice(&digest.finalize());
    }
    key.truncate(cipher.key_len);
    key
}

/// What the headers of a PEM block say about its encryption.
pub(super) struct DekInfo {
    cipher: CipherKind,
    iv: Vec<u8>,
}

/// The [`DekInfo`] of the lines before the empty one of a PEM block. `None` when
/// they do not start with a `Proc-Type`.
pub(super) fn dek_info<'a>(
    mut headers: impl Iterator<Item = &'a str>,
) -> Result<Option<DekInfo>, KeyRefusal> {
    const BLANKS: [char; 2] = [' ', '\t'];
    let mut after = |name: &str| Some(headers.next()?.strip_prefix(name)?.trim_matches(BLANKS));
    let Some(kind) = after("Proc-Type:") else {
        return Ok(None);
    };
    let kind = kind.strip_prefix("4,").ok_or(UNSUPPORTED_KEY)?;
    if kind.trim_start_matches(BLANKS) != "ENCRYPTED" {
        return Err(NOT_ENCRYPTED);
    }
    let info = after("DEK-Info:").ok_or(NOT_DEK_INFO)?;
    let end = info.find([' ', '\t', ',']).ok_or(UNSUPPORTED_ENCRYPTION)?;
    let (name, iv) = info.split_at(end);
    let cipher = key_cipher(name).ok_or(UNSUPPORTED_ENCRYPTION)?;
    let iv = iv.trim_start_matches(BLANKS);
    let iv = iv.strip_prefix(',').ok_or(MISSING_IV)?.as_bytes();
    let digit = |byte: &u8| char::from(*byte).to_digit(16).map(|digit| digit as u8);
    let iv: Option<Vec<u8>> = iv
        .as_chunks::<2>()
        .0
        .iter()
        .take(cipher.iv_len)
        .map(|[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect();
    match iv.filter(|iv| iv.len() == cipher.iv_len) {
        Some(iv) => Ok(Some(DekInfo { cipher, iv })),
        None => Err(BAD_IV),
    }
}

impl DekInfo {
    /// The DER in `data`, `None` when the passphrase does not open it.
    pub(super) fn decrypt(
        mut self,
        mut data: Zeroizing<Vec<u8>>,
        passphrase: &[u8],
    ) -> Option<Zeroizing<Vec<u8>>> {
        let block = self.cipher.block_len();
        if !data.len().is_multiple_of(block) {
            return None;
        }
        let key = derived_key(self.cipher, passphrase, &self.iv);
        block_crypt(self.cipher, &key, &mut self.iv, false, &mut data)?;
        let length = unpadded_len(&data, block)?;
        data.truncate(length);
        Some(data)
    }
}

#[cfg(test)]
#[path = "pem_encryption_tests.rs"]
mod tests;
