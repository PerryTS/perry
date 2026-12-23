//! The block, stream and AEAD modes behind `Cipheriv` and `Decipheriv`: bytes
//! in, bytes out, no JS values.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CipherKind {
    Aes128Cbc,
    Aes192Cbc,
    Aes256Cbc,
    Aes128Ecb,
    Aes192Ecb,
    Aes256Ecb,
    Aes128Wrap,
    Aes192Wrap,
    Aes256Wrap,
    Aes128Gcm,
    Aes192Gcm,
    Aes256Gcm,
    ChaCha20Poly1305,
}

impl CipherKind {
    pub(super) fn parse(alg: &str) -> Option<Self> {
        match alg.to_ascii_lowercase().as_str() {
            "aes-128-cbc" | "aes128" => Some(Self::Aes128Cbc),
            "aes-192-cbc" | "aes192" => Some(Self::Aes192Cbc),
            "aes-256-cbc" | "aes256" => Some(Self::Aes256Cbc),
            "aes-128-ecb" => Some(Self::Aes128Ecb),
            "aes-192-ecb" => Some(Self::Aes192Ecb),
            "aes-256-ecb" => Some(Self::Aes256Ecb),
            "id-aes128-wrap" | "aes128-wrap" | "aes-128-wrap" => Some(Self::Aes128Wrap),
            "id-aes192-wrap" | "aes192-wrap" | "aes-192-wrap" => Some(Self::Aes192Wrap),
            "id-aes256-wrap" | "aes256-wrap" | "aes-256-wrap" => Some(Self::Aes256Wrap),
            "aes-128-gcm" | "id-aes128-gcm" => Some(Self::Aes128Gcm),
            "aes-192-gcm" | "id-aes192-gcm" => Some(Self::Aes192Gcm),
            "aes-256-gcm" | "id-aes256-gcm" => Some(Self::Aes256Gcm),
            "chacha20-poly1305" => Some(Self::ChaCha20Poly1305),
            _ => None,
        }
    }

    pub(super) fn key_len(self) -> usize {
        match self {
            Self::Aes128Cbc | Self::Aes128Ecb | Self::Aes128Wrap | Self::Aes128Gcm => 16,
            Self::Aes192Cbc | Self::Aes192Ecb | Self::Aes192Wrap | Self::Aes192Gcm => 24,
            Self::Aes256Cbc | Self::Aes256Ecb | Self::Aes256Wrap | Self::Aes256Gcm => 32,
            Self::ChaCha20Poly1305 => 32,
        }
    }

    pub(super) fn is_gcm(self) -> bool {
        matches!(self, Self::Aes128Gcm | Self::Aes192Gcm | Self::Aes256Gcm)
    }

    /// The AEAD ciphers: the GCM family and ChaCha20-Poly1305. They share
    /// the auth-tag / AAD state machine of `Cipheriv` / `Decipheriv`.
    pub(super) fn is_aead(self) -> bool {
        self.is_gcm() || self == Self::ChaCha20Poly1305
    }

    pub(super) fn is_ecb(self) -> bool {
        matches!(self, Self::Aes128Ecb | Self::Aes192Ecb | Self::Aes256Ecb)
    }

    pub(super) fn is_wrap(self) -> bool {
        matches!(self, Self::Aes128Wrap | Self::Aes192Wrap | Self::Aes256Wrap)
    }
}

// CBC type aliases (Aes256CbcEnc/Dec already exist above for aes-256-cbc).
pub(super) type Aes128CbcEnc = Encryptor<Aes128>;
pub(super) type Aes128CbcDec = Decryptor<Aes128>;
pub(super) type Aes192CbcEnc = Encryptor<Aes192>;
pub(super) type Aes192CbcDec = Decryptor<Aes192>;
pub(super) type Aes128EcbEnc = ecb::Encryptor<Aes128>;
pub(super) type Aes128EcbDec = ecb::Decryptor<Aes128>;
pub(super) type Aes192EcbEnc = ecb::Encryptor<Aes192>;
pub(super) type Aes192EcbDec = ecb::Decryptor<Aes192>;
pub(super) type Aes256EcbEnc = ecb::Encryptor<Aes256>;
pub(super) type Aes256EcbDec = ecb::Decryptor<Aes256>;
pub(super) type Aes192Gcm = aes_gcm::AesGcm<Aes192, aes::cipher::consts::U12>;
pub(super) type Aes128Gcm12 =
    aes_gcm::AesGcm<Aes128, aes::cipher::consts::U12, aes::cipher::consts::U12>;
pub(super) type Aes128Gcm13 =
    aes_gcm::AesGcm<Aes128, aes::cipher::consts::U12, aes::cipher::consts::U13>;
pub(super) type Aes128Gcm14 =
    aes_gcm::AesGcm<Aes128, aes::cipher::consts::U12, aes::cipher::consts::U14>;
pub(super) type Aes128Gcm15 =
    aes_gcm::AesGcm<Aes128, aes::cipher::consts::U12, aes::cipher::consts::U15>;
pub(super) type Aes192Gcm12 =
    aes_gcm::AesGcm<Aes192, aes::cipher::consts::U12, aes::cipher::consts::U12>;
pub(super) type Aes192Gcm13 =
    aes_gcm::AesGcm<Aes192, aes::cipher::consts::U12, aes::cipher::consts::U13>;
pub(super) type Aes192Gcm14 =
    aes_gcm::AesGcm<Aes192, aes::cipher::consts::U12, aes::cipher::consts::U14>;
pub(super) type Aes192Gcm15 =
    aes_gcm::AesGcm<Aes192, aes::cipher::consts::U12, aes::cipher::consts::U15>;
pub(super) type Aes256Gcm12 =
    aes_gcm::AesGcm<Aes256, aes::cipher::consts::U12, aes::cipher::consts::U12>;
pub(super) type Aes256Gcm13 =
    aes_gcm::AesGcm<Aes256, aes::cipher::consts::U12, aes::cipher::consts::U13>;
pub(super) type Aes256Gcm14 =
    aes_gcm::AesGcm<Aes256, aes::cipher::consts::U12, aes::cipher::consts::U14>;
pub(super) type Aes256Gcm15 =
    aes_gcm::AesGcm<Aes256, aes::cipher::consts::U12, aes::cipher::consts::U15>;

pub(super) type Aes128Ctr32Be = ctr::Ctr32BE<Aes128>;
pub(super) type Aes192Ctr32Be = ctr::Ctr32BE<Aes192>;
pub(super) type Aes256Ctr32Be = ctr::Ctr32BE<Aes256>;

pub(super) fn aes_encrypt_block<C>(key: &[u8], block: [u8; 16]) -> Option<[u8; 16]>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
{
    let cipher = <C as aes::cipher::KeyInit>::new_from_slice(key).ok()?;
    let mut block = aes::cipher::Array::try_from(&block[..]).ok()?;
    cipher.encrypt_block(&mut block);
    let mut out = [0u8; 16];
    out.copy_from_slice(&block);
    Some(out)
}

pub(super) fn gcm_ghash<C>(key: &[u8], aad: &[u8], ciphertext: &[u8]) -> Option<[u8; 16]>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
{
    use ghash::universal_hash::UniversalHash;

    let h = aes_encrypt_block::<C>(key, [0u8; 16])?;
    // ghash 0.6 deprecates Array::from_slice in favour of TryFrom; the block
    // is a fixed [u8; 16], so the conversion cannot fail.
    let ghash_key = ghash::Key::try_from(&h[..]).ok()?;
    let mut ghash = ghash::GHash::new(&ghash_key);
    ghash.update_padded(aad);
    ghash.update_padded(ciphertext);

    let mut lengths = [0u8; 16];
    lengths[..8].copy_from_slice(&((aad.len() as u64).wrapping_mul(8)).to_be_bytes());
    lengths[8..].copy_from_slice(&((ciphertext.len() as u64).wrapping_mul(8)).to_be_bytes());
    let length_block = ghash::Block::try_from(&lengths[..]).ok()?;
    ghash.update(std::slice::from_ref(&length_block));

    let tag = ghash.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&tag);
    Some(out)
}

pub(super) fn gcm_j0<C>(key: &[u8], iv: &[u8]) -> Option<[u8; 16]>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
{
    if iv.len() == 12 {
        let mut j0 = [0u8; 16];
        j0[..12].copy_from_slice(iv);
        j0[15] = 1;
        return Some(j0);
    }

    // For non-96-bit IVs, GCM derives J0 with GHASH over the IV and a
    // length block. This is equivalent to GHASH with empty AAD and IV as
    // the ciphertext input.
    gcm_ghash::<C>(key, &[], iv)
}

pub(super) fn gcm_inc32(mut block: [u8; 16]) -> [u8; 16] {
    let counter = u32::from_be_bytes([block[12], block[13], block[14], block[15]]).wrapping_add(1);
    block[12..].copy_from_slice(&counter.to_be_bytes());
    block
}

pub(super) fn gcm_tag<C>(
    key: &[u8],
    j0: [u8; 16],
    aad: &[u8],
    ciphertext: &[u8],
) -> Option<[u8; 16]>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
{
    let mut tag = gcm_ghash::<C>(key, aad, ciphertext)?;
    let mask = aes_encrypt_block::<C>(key, j0)?;
    for (tag_byte, mask_byte) in tag.iter_mut().zip(mask.iter()) {
        *tag_byte ^= mask_byte;
    }
    Some(tag)
}

pub(super) fn tag_prefix_eq(actual: &[u8], expected: &[u8]) -> bool {
    if actual.len() > expected.len() {
        return false;
    }
    actual
        .iter()
        .zip(expected.iter())
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

/// GCM encrypt for an arbitrary-length IV (#3382). Node derives the GCM
/// initial counter block (J0) from any non-empty IV — a 12-byte nonce uses
/// `IV || 0x00000001`, while other lengths run GHASH over the IV. The
/// fixed-nonce `aes_gcm::Aes*Gcm` types panic on non-12-byte IVs, so the
/// cipher path uses this CTR32+GHASH composition (the inverse of
/// `decrypt_gcm_short_tag`) which honors any IV length. Returns
/// `(ciphertext, full_16_byte_tag)`.
#[cfg(test)]
pub(super) fn encrypt_gcm<C, S>(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Option<(Vec<u8>, [u8; 16])>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
    S: aes::cipher::KeyIvInit + aes::cipher::StreamCipher,
{
    let j0 = gcm_j0::<C>(key, iv)?;
    let counter = gcm_inc32(j0);
    let mut ciphertext = plaintext.to_vec();
    <S as aes::cipher::KeyIvInit>::new_from_slices(key, &counter)
        .ok()?
        .apply_keystream(&mut ciphertext);
    let tag = gcm_tag::<C>(key, j0, aad, &ciphertext)?;
    Some((ciphertext, tag))
}

pub(super) fn decrypt_gcm_short_tag<C, S>(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Option<Vec<u8>>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
    S: aes::cipher::KeyIvInit + aes::cipher::StreamCipher,
{
    let j0 = gcm_j0::<C>(key, iv)?;
    let counter = gcm_inc32(j0);
    let mut plaintext = ciphertext.to_vec();
    <S as aes::cipher::KeyIvInit>::new_from_slices(key, &counter)
        .ok()?
        .apply_keystream(&mut plaintext);

    let expected_tag = gcm_tag::<C>(key, j0, aad, ciphertext)?;
    tag_prefix_eq(tag, &expected_tag).then_some(plaintext)
}

pub(super) fn decrypt_gcm128_with_tag_len(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes128Gcm, Nonce};
    // Short tags, and any non-96-bit IV (#3382), go through the manual
    // CTR32+GHASH path — the fixed-nonce `Aes128Gcm*` types only accept a
    // 12-byte nonce.
    if matches!(tag.len(), 4 | 8) || iv.len() != 12 {
        return decrypt_gcm_short_tag::<Aes128, Aes128Ctr32Be>(key, iv, aad, ciphertext, tag);
    }
    let nonce = &Nonce::try_from(iv).ok()?;
    let mut combined = ciphertext.to_vec();
    combined.extend_from_slice(tag);
    match tag.len() {
        12 => Aes128Gcm12::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        13 => Aes128Gcm13::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        14 => Aes128Gcm14::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        15 => Aes128Gcm15::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        16 => Aes128Gcm::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        _ => None,
    }
}

pub(super) fn decrypt_gcm192_with_tag_len(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::Nonce;
    if matches!(tag.len(), 4 | 8) || iv.len() != 12 {
        return decrypt_gcm_short_tag::<Aes192, Aes192Ctr32Be>(key, iv, aad, ciphertext, tag);
    }
    let nonce = &Nonce::try_from(iv).ok()?;
    let mut combined = ciphertext.to_vec();
    combined.extend_from_slice(tag);
    match tag.len() {
        12 => Aes192Gcm12::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        13 => Aes192Gcm13::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        14 => Aes192Gcm14::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        15 => Aes192Gcm15::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        16 => Aes192Gcm::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        _ => None,
    }
}

pub(super) fn decrypt_gcm256_with_tag_len(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Nonce};
    if matches!(tag.len(), 4 | 8) || iv.len() != 12 {
        return decrypt_gcm_short_tag::<Aes256, Aes256Ctr32Be>(key, iv, aad, ciphertext, tag);
    }
    let nonce = &Nonce::try_from(iv).ok()?;
    let mut combined = ciphertext.to_vec();
    combined.extend_from_slice(tag);
    match tag.len() {
        12 => Aes256Gcm12::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        13 => Aes256Gcm13::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        14 => Aes256Gcm14::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        15 => Aes256Gcm15::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        16 => Aes256Gcm::new_from_slice(key)
            .ok()?
            .decrypt(
                nonce,
                Payload {
                    msg: &combined,
                    aad,
                },
            )
            .ok(),
        _ => None,
    }
}

/// ChaCha20-Poly1305 (RFC 8439) with a detached tag. Returns
/// `(ciphertext, full_16_byte_tag)`.
pub(super) fn encrypt_chacha20_poly1305(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Option<(Vec<u8>, [u8; 16])> {
    use chacha20poly1305::aead::{AeadInOut, KeyInit};
    use chacha20poly1305::{ChaCha20Poly1305, Nonce};
    if iv.len() != 12 {
        return None;
    }
    let cipher = ChaCha20Poly1305::new_from_slice(key).ok()?;
    let mut ciphertext = plaintext.to_vec();
    let tag = cipher
        .encrypt_inout_detached(
            &Nonce::try_from(iv).ok()?,
            aad,
            ciphertext.as_mut_slice().into(),
        )
        .ok()?;
    let mut full_tag = [0u8; 16];
    full_tag.copy_from_slice(&tag);
    Some((ciphertext, full_tag))
}

/// ChaCha20-Poly1305 decrypt against a tag of the length the `Decipheriv`
/// was created with (node accepts a truncated tag when `authTagLength` says
/// so). The keystream is its own inverse, so the plaintext comes from one
/// keystream pass and the tag is recomputed over the given ciphertext by
/// sealing that plaintext again; the tag prefix is compared in constant time.
fn decrypt_chacha20_poly1305(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Option<Vec<u8>> {
    if tag.is_empty() || tag.len() > 16 {
        return None;
    }
    let (plaintext, _) = encrypt_chacha20_poly1305(key, iv, &[], ciphertext)?;
    let (_, expected_tag) = encrypt_chacha20_poly1305(key, iv, aad, &plaintext)?;
    tag_prefix_eq(tag, &expected_tag).then_some(plaintext)
}

#[cfg(test)]
pub(super) fn encrypt_gcm_for_kind(
    kind: CipherKind,
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    plaintext: &[u8],
    auth_tag_len: usize,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let (ciphertext, tag) = match kind {
        CipherKind::Aes256Gcm => encrypt_gcm::<Aes256, Aes256Ctr32Be>(key, iv, aad, plaintext)?,
        CipherKind::Aes192Gcm => encrypt_gcm::<Aes192, Aes192Ctr32Be>(key, iv, aad, plaintext)?,
        CipherKind::Aes128Gcm => encrypt_gcm::<Aes128, Aes128Ctr32Be>(key, iv, aad, plaintext)?,
        CipherKind::ChaCha20Poly1305 => encrypt_chacha20_poly1305(key, iv, aad, plaintext)?,
        _ => return None,
    };
    Some((ciphertext, tag[..auth_tag_len.min(tag.len())].to_vec()))
}

pub(super) fn decrypt_gcm_for_kind(
    kind: CipherKind,
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Option<Vec<u8>> {
    match kind {
        CipherKind::Aes256Gcm => decrypt_gcm256_with_tag_len(key, iv, aad, ciphertext, tag),
        CipherKind::Aes192Gcm => decrypt_gcm192_with_tag_len(key, iv, aad, ciphertext, tag),
        CipherKind::Aes128Gcm => decrypt_gcm128_with_tag_len(key, iv, aad, ciphertext, tag),
        CipherKind::ChaCha20Poly1305 => decrypt_chacha20_poly1305(key, iv, aad, ciphertext, tag),
        _ => None,
    }
}

/// The running authenticator of an AEAD encryption. The hash takes whole
/// 16-byte blocks, so a write's ciphertext tail waits in `pending` and only
/// `finish` pads it.
pub(super) struct AeadMac {
    hash: AeadHash,
    pub(super) pending: Vec<u8>,
    aad_len: u64,
    pub(super) ct_len: u64,
}

enum AeadHash {
    /// GHASH and the mask `E(K, J0)` the tag is xored with.
    Gcm(ghash::GHash, [u8; 16]),
    ChaCha(poly1305::Poly1305),
}

impl AeadHash {
    fn update_padded(&mut self, data: &[u8]) {
        use ghash::universal_hash::UniversalHash;
        match self {
            AeadHash::Gcm(h, _) => h.update_padded(data),
            AeadHash::ChaCha(h) => h.update_padded(data),
        }
    }
}

fn gcm_mac<C>(key: &[u8], iv: &[u8]) -> Option<AeadHash>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
{
    let h = aes_encrypt_block::<C>(key, [0u8; 16])?;
    let mask = aes_encrypt_block::<C>(key, gcm_j0::<C>(key, iv)?)?;
    let ghash = ghash::GHash::new(&ghash::Key::try_from(&h[..]).ok()?);
    Some(AeadHash::Gcm(ghash, mask))
}

impl AeadMac {
    pub(super) fn new(kind: CipherKind, key: &[u8], iv: &[u8], aad: &[u8]) -> Option<Self> {
        use aes::cipher::{KeyIvInit, StreamCipher};
        let mut hash = match kind {
            CipherKind::Aes128Gcm => gcm_mac::<Aes128>(key, iv)?,
            CipherKind::Aes192Gcm => gcm_mac::<Aes192>(key, iv)?,
            CipherKind::Aes256Gcm => gcm_mac::<Aes256>(key, iv)?,
            CipherKind::ChaCha20Poly1305 => {
                // RFC 8439: the one-time key is the first 32 bytes of block 0.
                let mut otk = [0u8; 32];
                chacha20::ChaCha20::new_from_slices(key, iv)
                    .ok()?
                    .apply_keystream(&mut otk);
                AeadHash::ChaCha(poly1305::universal_hash::KeyInit::new(&otk.into()))
            }
            _ => return None,
        };
        hash.update_padded(aad);
        Some(AeadMac {
            hash,
            pending: Vec::new(),
            aad_len: aad.len() as u64,
            ct_len: 0,
        })
    }

    pub(super) fn absorb(&mut self, ciphertext: &[u8]) {
        self.pending.extend_from_slice(ciphertext);
        let whole = self.pending.len() / 16 * 16;
        self.hash.update_padded(&self.pending[..whole]);
        self.pending.drain(..whole);
        self.ct_len += ciphertext.len() as u64;
    }

    pub(super) fn finish(mut self) -> [u8; 16] {
        use ghash::universal_hash::UniversalHash;
        let pending = std::mem::take(&mut self.pending);
        self.hash.update_padded(&pending);
        let mut lengths = [0u8; 16];
        let tag = match self.hash {
            AeadHash::Gcm(mut h, mask) => {
                lengths[..8].copy_from_slice(&self.aad_len.wrapping_mul(8).to_be_bytes());
                lengths[8..].copy_from_slice(&self.ct_len.wrapping_mul(8).to_be_bytes());
                h.update_padded(&lengths);
                let mut tag: [u8; 16] = h.finalize().into();
                tag.iter_mut().zip(mask).for_each(|(t, m)| *t ^= m);
                tag
            }
            AeadHash::ChaCha(mut h) => {
                lengths[..8].copy_from_slice(&self.aad_len.to_le_bytes());
                lengths[8..].copy_from_slice(&self.ct_len.to_le_bytes());
                h.update_padded(&lengths);
                h.finalize().into()
            }
        };
        tag
    }
}

fn gcm_keystream<C, S>(key: &[u8], iv: &[u8], offset: u64, data: &mut [u8]) -> Option<()>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
    S: aes::cipher::KeyIvInit + aes::cipher::StreamCipher + aes::cipher::StreamCipherSeek,
{
    let counter = gcm_inc32(gcm_j0::<C>(key, iv)?);
    let mut stream = S::new_from_slices(key, &counter).ok()?;
    stream.try_seek(offset).ok()?;
    stream.try_apply_keystream(data).ok()
}

/// XORs `data` with the AEAD keystream from byte `offset` of the message on.
pub(super) fn aead_keystream(
    kind: CipherKind,
    key: &[u8],
    iv: &[u8],
    offset: u64,
    data: &mut [u8],
) -> Option<()> {
    use aes::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
    match kind {
        CipherKind::Aes128Gcm => gcm_keystream::<Aes128, Aes128Ctr32Be>(key, iv, offset, data),
        CipherKind::Aes192Gcm => gcm_keystream::<Aes192, Aes192Ctr32Be>(key, iv, offset, data),
        CipherKind::Aes256Gcm => gcm_keystream::<Aes256, Aes256Ctr32Be>(key, iv, offset, data),
        CipherKind::ChaCha20Poly1305 => {
            let mut stream = chacha20::ChaCha20::new_from_slices(key, iv).ok()?;
            // Block 0 keys Poly1305; the message starts at block 1.
            stream.try_seek(64 + offset).ok()?;
            stream.try_apply_keystream(data).ok()
        }
        _ => None,
    }
}

fn block_crypt_with<C>(key: &[u8], chain: &mut [u8], encrypt: bool, data: &mut [u8]) -> Option<()>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::BlockCipherDecrypt + aes::cipher::KeyInit,
{
    let cipher = <C as aes::cipher::KeyInit>::new_from_slice(key).ok()?;
    let cbc = chain.len() == 16;
    for block in data.chunks_exact_mut(16) {
        let input: [u8; 16] = block.try_into().ok()?;
        if encrypt && cbc {
            block
                .iter_mut()
                .zip(chain.iter())
                .for_each(|(b, c)| *b ^= c);
        }
        let mut array = aes::cipher::Array::try_from(&block[..]).ok()?;
        if encrypt {
            cipher.encrypt_block(&mut array);
        } else {
            cipher.decrypt_block(&mut array);
        }
        block.copy_from_slice(&array);
        if cbc {
            if encrypt {
                chain.copy_from_slice(block);
            } else {
                block
                    .iter_mut()
                    .zip(chain.iter())
                    .for_each(|(b, c)| *b ^= c);
                chain.copy_from_slice(&input);
            }
        }
    }
    Some(())
}

/// CBC/ECB over whole blocks, no padding. For CBC, `chain` is the IV going
/// in and the last ciphertext block coming out, so the next call continues
/// the same chain; ECB has an empty `chain`.
pub(super) fn block_crypt(
    kind: CipherKind,
    key: &[u8],
    chain: &mut [u8],
    encrypt: bool,
    data: &mut [u8],
) -> Option<()> {
    match kind {
        CipherKind::Aes128Cbc | CipherKind::Aes128Ecb => {
            block_crypt_with::<Aes128>(key, chain, encrypt, data)
        }
        CipherKind::Aes192Cbc | CipherKind::Aes192Ecb => {
            block_crypt_with::<Aes192>(key, chain, encrypt, data)
        }
        CipherKind::Aes256Cbc | CipherKind::Aes256Ecb => {
            block_crypt_with::<Aes256>(key, chain, encrypt, data)
        }
        _ => None,
    }
}

/// One AES key wrap (RFC 3394) or unwrap of `input` under the caller's 8-byte
/// `iv`; `None` when the input length is invalid or the unwrap integrity check
/// fails. The `aes-kw` crate fixes the IV, so it cannot serve `createCipheriv`.
pub(super) fn key_wrap(
    kind: CipherKind,
    encrypt: bool,
    key: &[u8],
    iv: &[u8],
    input: &[u8],
) -> Option<Vec<u8>> {
    match kind {
        CipherKind::Aes128Wrap => key_wrap_with::<Aes128>(key, iv, encrypt, input),
        CipherKind::Aes192Wrap => key_wrap_with::<Aes192>(key, iv, encrypt, input),
        CipherKind::Aes256Wrap => key_wrap_with::<Aes256>(key, iv, encrypt, input),
        _ => None,
    }
}

fn key_wrap_with<C>(key: &[u8], iv: &[u8], encrypt: bool, input: &[u8]) -> Option<Vec<u8>>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::BlockCipherDecrypt + aes::cipher::KeyInit,
{
    let cipher = <C as aes::cipher::KeyInit>::new_from_slice(key).ok()?;
    let (mut check, mut data) = if encrypt {
        (iv.to_vec(), input.to_vec())
    } else {
        let (check, data) = input.split_at_checked(8)?;
        (check.to_vec(), data.to_vec())
    };
    // RFC 3394 needs at least two 64-bit blocks of key data.
    if data.len() < 16 || data.len() % 8 != 0 {
        return None;
    }
    let blocks = data.len() / 8;
    let steps = 6 * blocks;
    for n in 0..steps {
        let step = if encrypt { n } else { steps - 1 - n };
        let at = step % blocks * 8;
        let counter = (step as u64 + 1).to_be_bytes();
        if !encrypt {
            check.iter_mut().zip(counter).for_each(|(b, c)| *b ^= c);
        }
        let mut block = aes::cipher::Array::<u8, C::BlockSize>::default();
        block[..8].copy_from_slice(&check);
        block[8..].copy_from_slice(&data[at..at + 8]);
        if encrypt {
            cipher.encrypt_block(&mut block);
        } else {
            cipher.decrypt_block(&mut block);
        }
        check.copy_from_slice(&block[..8]);
        data[at..at + 8].copy_from_slice(&block[8..]);
        if encrypt {
            check.iter_mut().zip(counter).for_each(|(b, c)| *b ^= c);
        }
    }
    if encrypt {
        check.extend_from_slice(&data);
        return Some(check);
    }
    tag_prefix_eq(&check, iv).then_some(data)
}
