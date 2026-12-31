//! The block, stream and AEAD modes behind `Cipheriv` and `Decipheriv`: bytes
//! in, bytes out, no JS values.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Cbc,
    Ccm,
    Cfb,
    Cfb1,
    Cfb8,
    ChaCha20Poly1305,
    Ctr,
    Ecb,
    Gcm,
    Ofb,
    Wrap,
}

/// One cipher: `createCipheriv`, `getCiphers` and `getCipherInfo` all read it.
#[derive(Debug)]
pub(super) struct CipherSpec {
    /// The name `getCipherInfo` reports; `aliases` are accepted and listed too.
    pub(super) name: &'static str,
    aliases: &'static [&'static str],
    pub(super) nid: i32,
    pub(super) mode: Mode,
    pub(super) key_len: usize,
    /// The default for GCM and CCM, 0 for a mode without IV.
    pub(super) iv_len: usize,
}

pub(super) type CipherKind = &'static CipherSpec;

const fn cipher(
    name: &'static str,
    aliases: &'static [&'static str],
    nid: i32,
    mode: Mode,
    key_len: usize,
    iv_len: usize,
) -> CipherSpec {
    CipherSpec {
        name,
        aliases,
        nid,
        mode,
        key_len,
        iv_len,
    }
}

const TRIPLE_DES: &str = "des-ede3-cbc";

#[rustfmt::skip]
static CIPHERS: &[CipherSpec] = &[
    cipher("aes-128-cbc", &["aes128"], 419, Mode::Cbc, 16, 16),
    cipher("aes-192-cbc", &["aes192"], 423, Mode::Cbc, 24, 16),
    cipher("aes-256-cbc", &["aes256"], 427, Mode::Cbc, 32, 16),
    cipher("id-aes128-ccm", &["aes-128-ccm"], 896, Mode::Ccm, 16, 12),
    cipher("id-aes192-ccm", &["aes-192-ccm"], 899, Mode::Ccm, 24, 12),
    cipher("id-aes256-ccm", &["aes-256-ccm"], 902, Mode::Ccm, 32, 12),
    cipher("aes-128-cfb", &[], 421, Mode::Cfb, 16, 16),
    cipher("aes-192-cfb", &[], 425, Mode::Cfb, 24, 16),
    cipher("aes-256-cfb", &[], 429, Mode::Cfb, 32, 16),
    cipher("aes-128-cfb1", &[], 650, Mode::Cfb1, 16, 16),
    cipher("aes-192-cfb1", &[], 651, Mode::Cfb1, 24, 16),
    cipher("aes-256-cfb1", &[], 652, Mode::Cfb1, 32, 16),
    cipher("aes-128-cfb8", &[], 653, Mode::Cfb8, 16, 16),
    cipher("aes-192-cfb8", &[], 654, Mode::Cfb8, 24, 16),
    cipher("aes-256-cfb8", &[], 655, Mode::Cfb8, 32, 16),
    cipher("aes-128-ctr", &[], 904, Mode::Ctr, 16, 16),
    cipher("aes-192-ctr", &[], 905, Mode::Ctr, 24, 16),
    cipher("aes-256-ctr", &[], 906, Mode::Ctr, 32, 16),
    cipher("aes-128-ecb", &[], 418, Mode::Ecb, 16, 0),
    cipher("aes-192-ecb", &[], 422, Mode::Ecb, 24, 0),
    cipher("aes-256-ecb", &[], 426, Mode::Ecb, 32, 0),
    cipher("id-aes128-gcm", &["aes-128-gcm"], 895, Mode::Gcm, 16, 12),
    cipher("id-aes192-gcm", &["aes-192-gcm"], 898, Mode::Gcm, 24, 12),
    cipher("id-aes256-gcm", &["aes-256-gcm"], 901, Mode::Gcm, 32, 12),
    cipher("aes-128-ofb", &[], 420, Mode::Ofb, 16, 16),
    cipher("aes-192-ofb", &[], 424, Mode::Ofb, 24, 16),
    cipher("aes-256-ofb", &[], 428, Mode::Ofb, 32, 16),
    cipher("id-aes128-wrap", &["aes-128-wrap", "aes128-wrap"], 788, Mode::Wrap, 16, 8),
    cipher("id-aes192-wrap", &["aes-192-wrap", "aes192-wrap"], 789, Mode::Wrap, 24, 8),
    cipher("id-aes256-wrap", &["aes-256-wrap", "aes256-wrap"], 790, Mode::Wrap, 32, 8),
    cipher("chacha20-poly1305", &[], 1018, Mode::ChaCha20Poly1305, 32, 12),
    cipher(TRIPLE_DES, &["des3"], 44, Mode::Cbc, 24, 8),
];

pub(super) fn cipher_by_name(name: &str) -> Option<CipherKind> {
    CIPHERS
        .iter()
        .find(|c| c.names().any(|known| known.eq_ignore_ascii_case(name)))
}

pub(super) fn cipher_by_nid(nid: i32) -> Option<CipherKind> {
    CIPHERS.iter().find(|c| c.nid == nid)
}

/// Every accepted name, in node's sorted order.
pub(super) fn cipher_names() -> Vec<&'static str> {
    let mut names: Vec<_> = CIPHERS.iter().flat_map(CipherSpec::names).collect();
    names.sort_unstable();
    names
}

impl CipherSpec {
    fn names(&'static self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.name).chain(self.aliases.iter().copied())
    }

    /// The AEAD ciphers share the auth-tag / AAD state machine of `Cipheriv` /
    /// `Decipheriv`.
    pub(super) fn is_aead(&self) -> bool {
        matches!(self.mode, Mode::Gcm | Mode::Ccm | Mode::ChaCha20Poly1305)
    }

    /// The modes that work on whole blocks and pad the last one.
    pub(super) fn is_block_mode(&self) -> bool {
        matches!(self.mode, Mode::Cbc | Mode::Ecb)
    }

    /// The block of the cipher under the mode.
    pub(super) fn block_len(&self) -> usize {
        if self.name == TRIPLE_DES { 8 } else { 16 }
    }

    /// `getCipherInfo().blockSize`: `None` where node leaves it out.
    pub(super) fn reported_block_size(&self) -> Option<usize> {
        match self.mode {
            Mode::ChaCha20Poly1305 => None,
            Mode::Wrap => Some(8),
            _ if self.is_block_mode() => Some(self.block_len()),
            _ => Some(1),
        }
    }

    pub(super) fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::Cbc => "cbc",
            Mode::Ccm => "ccm",
            Mode::Cfb | Mode::Cfb1 | Mode::Cfb8 => "cfb",
            Mode::ChaCha20Poly1305 => "stream",
            Mode::Ctr => "ctr",
            Mode::Ecb => "ecb",
            Mode::Gcm => "gcm",
            Mode::Ofb => "ofb",
            Mode::Wrap => "wrap",
        }
    }

    pub(super) fn accepts_iv_len(&self, len: usize) -> bool {
        match self.mode {
            Mode::Gcm => len > 0,
            Mode::Ccm => (7..=13).contains(&len),
            _ => len == self.iv_len,
        }
    }

    pub(super) fn accepts_tag_len(&self, len: usize) -> bool {
        match self.mode {
            Mode::Gcm => matches!(len, 4 | 8 | 12..=16),
            Mode::Ccm => matches!(len, 4 | 6 | 8 | 10 | 12 | 14 | 16),
            Mode::ChaCha20Poly1305 => (1..=16).contains(&len),
            _ => true,
        }
    }
}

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

#[cfg(test)]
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

/// ChaCha20-Poly1305 (RFC 8439) with a detached tag. Returns
/// `(ciphertext, full_16_byte_tag)`.
#[cfg(test)]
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

#[cfg(test)]
pub(super) fn encrypt_gcm_for_kind(
    kind: CipherKind,
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    plaintext: &[u8],
    auth_tag_len: usize,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let (ciphertext, tag) = match (kind.mode, kind.key_len) {
        (Mode::Gcm, 32) => encrypt_gcm::<Aes256, Aes256Ctr32Be>(key, iv, aad, plaintext)?,
        (Mode::Gcm, 24) => encrypt_gcm::<Aes192, Aes192Ctr32Be>(key, iv, aad, plaintext)?,
        (Mode::Gcm, 16) => encrypt_gcm::<Aes128, Aes128Ctr32Be>(key, iv, aad, plaintext)?,
        (Mode::ChaCha20Poly1305, _) => encrypt_chacha20_poly1305(key, iv, aad, plaintext)?,
        _ => return None,
    };
    Some((ciphertext, tag[..auth_tag_len.min(tag.len())].to_vec()))
}

/// The running authenticator of an AEAD. The hash takes whole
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
    ChaCha(Box<poly1305::Poly1305>),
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
        let mut hash = match (kind.mode, kind.key_len) {
            (Mode::Gcm, 16) => gcm_mac::<Aes128>(key, iv)?,
            (Mode::Gcm, 24) => gcm_mac::<Aes192>(key, iv)?,
            (Mode::Gcm, 32) => gcm_mac::<Aes256>(key, iv)?,
            (Mode::ChaCha20Poly1305, _) => {
                // RFC 8439: the one-time key is the first 32 bytes of block 0.
                let mut otk = [0u8; 32];
                chacha20::ChaCha20::new_from_slices(key, iv)
                    .ok()?
                    .apply_keystream(&mut otk);
                AeadHash::ChaCha(Box::new(poly1305::universal_hash::KeyInit::new(
                    &otk.into(),
                )))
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

        match self.hash {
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
        }
    }
}

fn gcm_keystream<C, S>(key: &[u8], iv: &[u8], offset: u64, data: &mut [u8]) -> Option<()>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::KeyInit,
    S: aes::cipher::KeyIvInit + aes::cipher::StreamCipher + aes::cipher::StreamCipherSeek,
{
    keystream::<S>(key, &gcm_inc32(gcm_j0::<C>(key, iv)?), offset, data)
}

/// XORs `data` with the keystream of `S` from byte `offset` on.
fn keystream<S>(key: &[u8], counter: &[u8], offset: u64, data: &mut [u8]) -> Option<()>
where
    S: aes::cipher::KeyIvInit + aes::cipher::StreamCipher + aes::cipher::StreamCipherSeek,
{
    let mut stream = S::new_from_slices(key, counter).ok()?;
    stream.try_seek(offset).ok()?;
    stream.try_apply_keystream(data).ok()
}

/// AES-CTR over `data`, which starts at byte `offset` of the message.
/// `counter` is the first counter block and counts in all its 128 bits.
pub(super) fn ctr_crypt(key: &[u8], counter: &[u8], offset: u64, data: &mut [u8]) -> Option<()> {
    match key.len() {
        16 => keystream::<ctr::Ctr128BE<Aes128>>(key, counter, offset, data),
        24 => keystream::<ctr::Ctr128BE<Aes192>>(key, counter, offset, data),
        32 => keystream::<ctr::Ctr128BE<Aes256>>(key, counter, offset, data),
        _ => None,
    }
}

/// XORs `data` with the AEAD keystream from byte `offset` of the message on.
pub(super) fn aead_keystream(
    kind: CipherKind,
    key: &[u8],
    iv: &[u8],
    offset: u64,
    data: &mut [u8],
) -> Option<()> {
    match (kind.mode, kind.key_len) {
        (Mode::Gcm, 16) => gcm_keystream::<Aes128, Aes128Ctr32Be>(key, iv, offset, data),
        (Mode::Gcm, 24) => gcm_keystream::<Aes192, Aes192Ctr32Be>(key, iv, offset, data),
        (Mode::Gcm, 32) => gcm_keystream::<Aes256, Aes256Ctr32Be>(key, iv, offset, data),
        // Block 0 keys Poly1305; the message starts at block 1.
        (Mode::ChaCha20Poly1305, _) => keystream::<chacha20::ChaCha20>(key, iv, 64 + offset, data),
        _ => None,
    }
}

enum BlockCipher {
    Aes128(Aes128),
    Aes192(Aes192),
    Aes256(Aes256),
    TripleDes(des::TdesEde3),
}

impl BlockCipher {
    fn new(kind: CipherKind, key: &[u8]) -> Option<Self> {
        use aes::cipher::KeyInit;
        Some(match kind.key_len {
            _ if kind.name == TRIPLE_DES => {
                Self::TripleDes(des::TdesEde3::new_from_slice(key).ok()?)
            }
            16 => Self::Aes128(Aes128::new_from_slice(key).ok()?),
            24 => Self::Aes192(Aes192::new_from_slice(key).ok()?),
            _ => Self::Aes256(Aes256::new_from_slice(key).ok()?),
        })
    }

    /// `block` is one block of the cipher.
    fn crypt(&self, encrypt: bool, block: &mut [u8]) {
        fn with<C>(cipher: &C, encrypt: bool, block: &mut [u8])
        where
            C: aes::cipher::BlockCipherEncrypt + aes::cipher::BlockCipherDecrypt,
        {
            let block = <&mut aes::cipher::Array<u8, C::BlockSize>>::try_from(block)
                .expect("one block of the cipher");
            if encrypt {
                cipher.encrypt_block(block);
            } else {
                cipher.decrypt_block(block);
            }
        }
        match self {
            Self::Aes128(cipher) => with(cipher, encrypt, block),
            Self::Aes192(cipher) => with(cipher, encrypt, block),
            Self::Aes256(cipher) => with(cipher, encrypt, block),
            Self::TripleDes(cipher) => with(cipher, encrypt, block),
        }
    }
}

fn xor(into: &mut [u8], with: &[u8]) {
    into.iter_mut().zip(with).for_each(|(a, b)| *a ^= b);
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
    match kind.key_len {
        _ if kind.name == TRIPLE_DES => crypt_blocks::<des::TdesEde3>(key, chain, encrypt, data),
        16 => crypt_blocks::<Aes128>(key, chain, encrypt, data),
        24 => crypt_blocks::<Aes192>(key, chain, encrypt, data),
        _ => crypt_blocks::<Aes256>(key, chain, encrypt, data),
    }
}

fn crypt_blocks<C>(key: &[u8], chain: &mut [u8], encrypt: bool, data: &mut [u8]) -> Option<()>
where
    C: aes::cipher::BlockCipherEncrypt + aes::cipher::BlockCipherDecrypt + aes::cipher::KeyInit,
{
    use aes::cipher::Block;

    let cipher = C::new_from_slice(key).ok()?;
    let (blocks, _) = Block::<C>::slice_as_chunks_mut(data);
    if chain.is_empty() {
        for block in blocks {
            if encrypt {
                cipher.encrypt_block(block);
            } else {
                cipher.decrypt_block(block);
            }
        }
        return Some(());
    }
    let chain = <&mut Block<C>>::try_from(chain).ok()?;
    for block in blocks {
        if encrypt {
            xor_block(block, chain);
            cipher.encrypt_block(block);
            chain.clone_from(block);
        } else {
            let input = block.clone();
            cipher.decrypt_block(block);
            xor_block(block, chain);
            *chain = input;
        }
    }
    Some(())
}

/// [`xor`] of a length known at compile time, which needs no loop over bytes.
fn xor_block<N: aes::cipher::array::ArraySize>(
    into: &mut aes::cipher::Array<u8, N>,
    with: &aes::cipher::Array<u8, N>,
) {
    into.iter_mut().zip(with).for_each(|(a, b)| *a ^= b);
}

/// The length of `data` without its PKCS#7 padding, `None` when that is
/// malformed.
pub(super) fn unpadded_len(data: &[u8], block_len: usize) -> Option<usize> {
    let pad = usize::from(*data.last()?);
    let start = data.len().checked_sub(pad)?;
    let wrong = data[start..]
        .iter()
        .fold(0, |acc, &b| acc | (b ^ pad as u8));
    ((1..=block_len).contains(&pad) && wrong == 0).then_some(start)
}

/// AES in CFB, CFB8, CFB1 or OFB. `register` is the IV going in and the state
/// of the mode coming out; `offset` is the place of `data` in the message.
pub(super) fn feedback_crypt(
    kind: CipherKind,
    key: &[u8],
    register: &mut [u8],
    offset: u64,
    encrypt: bool,
    data: &mut [u8],
) -> Option<()> {
    let cipher = BlockCipher::new(kind, key)?;
    let mut at = (offset % 16) as usize;
    let mut stream = [0u8; 16];
    for byte in data {
        let input = *byte;
        match kind.mode {
            // The register holds the keystream; CFB puts the ciphertext over
            // the part it has used.
            Mode::Cfb | Mode::Ofb => {
                if at == 0 {
                    cipher.crypt(true, register);
                }
                *byte ^= register[at];
                if kind.mode == Mode::Cfb {
                    register[at] = if encrypt { *byte } else { input };
                }
                at = (at + 1) % 16;
            }
            Mode::Cfb8 => {
                stream.copy_from_slice(register);
                cipher.crypt(true, &mut stream);
                *byte ^= stream[0];
                register.rotate_left(1);
                register[15] = if encrypt { *byte } else { input };
            }
            Mode::Cfb1 => {
                for bit in (0..8).rev() {
                    stream.copy_from_slice(register);
                    cipher.crypt(true, &mut stream);
                    *byte ^= (stream[0] >> 7) << bit;
                    let sent = if encrypt { *byte } else { input };
                    let mut carry = (sent >> bit) & 1;
                    for part in register.iter_mut().rev() {
                        (*part, carry) = ((*part << 1) | carry, *part >> 7);
                    }
                }
            }
            _ => return None,
        }
    }
    Some(())
}

/// The longest CCM message under a nonce of `iv_len` bytes: node's limit, and
/// the length field has the 15 - `iv_len` bytes that the nonce leaves.
pub(super) fn ccm_max_message(iv_len: usize) -> usize {
    match iv_len {
        13 => (1 << 16) - 1,
        12 => (1 << 24) - 1,
        _ => i32::MAX as usize,
    }
}

/// AES-CCM (RFC 3610, NIST SP 800-38C) over a whole message, in place. Returns
/// the 16-byte tag, of which the caller uses `tag_len` bytes; the first block
/// of the MAC holds that length, so a shorter tag is no prefix of a longer.
pub(super) fn ccm_crypt(
    kind: CipherKind,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    tag_len: usize,
    encrypt: bool,
    data: &mut [u8],
) -> Option<[u8; 16]> {
    let cipher = BlockCipher::new(kind, key)?;
    let length_bytes = 15 - nonce.len();
    let mut counter = [0u8; 16];
    counter[0] = length_bytes as u8 - 1;
    counter[1..=nonce.len()].copy_from_slice(nonce);

    let mut mac = counter;
    mac[0] |= (((tag_len as u8 - 2) / 2) << 3) | (u8::from(!aad.is_empty()) << 6);
    let length = (data.len() as u64).to_be_bytes();
    let used = length_bytes.min(8);
    mac[16 - used..].copy_from_slice(&length[8 - used..]);
    cipher.crypt(true, &mut mac);

    let mut absorb = |bytes: &[u8]| {
        for block in bytes.chunks(16) {
            xor(&mut mac, block);
            cipher.crypt(true, &mut mac);
        }
    };
    if !aad.is_empty() {
        let length = (aad.len() as u64).to_be_bytes();
        let mut head = match aad.len() as u64 {
            0..0xff00 => length[6..].to_vec(),
            0xff00..=0xffff_ffff => [&[0xff, 0xfe], &length[4..]].concat(),
            _ => [&[0xff, 0xff], &length[..]].concat(),
        };
        let first = aad.len().min(16 - head.len());
        head.extend_from_slice(&aad[..first]);
        absorb(&head);
        absorb(&aad[first..]);
    }
    if encrypt {
        absorb(data);
    }
    ctr_crypt(key, &counter, 16, data)?;
    if !encrypt {
        absorb(data);
    }
    ctr_crypt(key, &counter, 0, &mut mac)?;
    Some(mac)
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
    match kind.key_len {
        16 => key_wrap_with::<Aes128>(key, iv, encrypt, input),
        24 => key_wrap_with::<Aes192>(key, iv, encrypt, input),
        32 => key_wrap_with::<Aes256>(key, iv, encrypt, input),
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
