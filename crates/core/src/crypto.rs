//! Password-based encryption for protocol v2 frames.
//!
//! Payload bytes are encrypted as one AES-256-GCM message. The key is derived
//! from the passphrase with PBKDF2-HMAC-SHA256 using the salt and iteration
//! count carried in every frame header. The header metadata is bound to the
//! ciphertext as AEAD associated data, so tampering with parameters fails the
//! authentication tag.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

pub const MAGIC_V2: [u8; 4] = *b"TBM2";
pub const FLAG_ENCRYPTED: u8 = 0x02;
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;
pub const TAG_LEN: usize = 16;
pub const KEY_LEN: usize = 32;
pub const ENCRYPTION_META_LEN: usize = 4 + SALT_LEN + NONCE_LEN;
pub const HEADER_LEN_V2: usize = 37;
pub const ENCRYPTED_HEADER_LEN: usize = HEADER_LEN_V2 + ENCRYPTION_META_LEN;

pub const DEFAULT_KDF_ITERATIONS: u32 = 600_000;
pub const MIN_KDF_ITERATIONS: u32 = 100_000;
pub const MAX_KDF_ITERATIONS: u32 = 2_000_000;

/// Per-transfer KDF and AEAD parameters carried in an encrypted v2 header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncryptionInfo {
    pub iterations: u32,
    pub salt: [u8; SALT_LEN],
    pub nonce: [u8; NONCE_LEN],
}

impl EncryptionInfo {
    /// Generates fresh random salt and nonce bytes from the OS.
    pub fn random(iterations: u32) -> Result<Self, super::Error> {
        if !(MIN_KDF_ITERATIONS..=MAX_KDF_ITERATIONS).contains(&iterations) {
            return Err(super::Error::InvalidFrame("invalid kdf iterations"));
        }
        let mut salt = [0u8; SALT_LEN];
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut salt).map_err(|_| super::Error::RandomFailed)?;
        getrandom::fill(&mut nonce).map_err(|_| super::Error::RandomFailed)?;
        Ok(Self {
            iterations,
            salt,
            nonce,
        })
    }

    pub fn validate(&self) -> Result<(), super::Error> {
        if !(MIN_KDF_ITERATIONS..=MAX_KDF_ITERATIONS).contains(&self.iterations) {
            return Err(super::Error::InvalidFrame("invalid kdf iterations"));
        }
        Ok(())
    }
}

/// AAD binds the transfer metadata and encryption parameters to the ciphertext.
/// `seq` and the per-frame CRC are deliberately not part of the AAD because
/// the ciphertext is encrypted once and then split across fountain frames.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_aad(
    session_id: u32,
    k: u16,
    block_size: u16,
    compressed_len: u32,
    plain_len: u32,
    info: &EncryptionInfo,
) -> Vec<u8> {
    let mut aad = Vec::with_capacity(4 + 1 + 4 + 2 + 2 + 4 + 4 + 4 + SALT_LEN + NONCE_LEN);
    aad.extend_from_slice(&MAGIC_V2);
    aad.push(super::FLAG_ZSTD | FLAG_ENCRYPTED);
    aad.extend_from_slice(&session_id.to_be_bytes());
    aad.extend_from_slice(&k.to_be_bytes());
    aad.extend_from_slice(&block_size.to_be_bytes());
    aad.extend_from_slice(&compressed_len.to_be_bytes());
    aad.extend_from_slice(&plain_len.to_be_bytes());
    aad.extend_from_slice(&info.iterations.to_be_bytes());
    aad.extend_from_slice(&info.salt);
    aad.extend_from_slice(&info.nonce);
    aad
}

/// Derives the 32-byte AES key from a UTF-8 passphrase.
pub(crate) fn derive_key(password: &[u8], info: &EncryptionInfo) -> [u8; KEY_LEN] {
    let mut key = [0u8; KEY_LEN];
    pbkdf2_hmac::<Sha256>(password, &info.salt, info.iterations, &mut key);
    key
}

pub(crate) fn encrypt(
    plaintext: &[u8],
    password: &[u8],
    info: &EncryptionInfo,
    aad: &[u8],
) -> Result<Vec<u8>, super::Error> {
    let mut key = derive_key(password, info);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| super::Error::EncryptFailed)?;
    let nonce: Nonce<aes_gcm::aead::consts::U12> = info.nonce.into();
    let result = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| super::Error::EncryptFailed);
    key.zeroize();
    result
}

pub(crate) fn decrypt(
    ciphertext: &[u8],
    password: &[u8],
    info: &EncryptionInfo,
    aad: &[u8],
) -> Result<Vec<u8>, super::Error> {
    let mut key = derive_key(password, info);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| super::Error::DecryptFailed)?;
    let nonce: Nonce<aes_gcm::aead::consts::U12> = info.nonce.into();
    let result = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| super::Error::DecryptFailed);
    key.zeroize();
    result
}

/// First eight bytes of SHA-256 over the stored payload bytes.
pub(crate) fn stored_hash_prefix(stored: &[u8]) -> [u8; 8] {
    let digest = Sha256::digest(stored);
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest[..8]);
    out
}
