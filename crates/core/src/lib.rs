//! Wire protocol for termbeam. See `PROTOCOL.md` at the repository root.
//!
//! Public API contract shared by the CLI and the browser receiver. The
//! implementation may add private helpers but must keep these items and
//! signatures stable unless coordinated with the rest of the workspace.

mod crypto;
mod fountain;

use std::collections::HashSet;
use std::io::Read;

use sha2::{Digest, Sha256};
use zeroize::Zeroize;

pub use crypto::{
    EncryptionInfo, DEFAULT_KDF_ITERATIONS, ENCRYPTED_HEADER_LEN, HEADER_LEN_V2,
    MAX_KDF_ITERATIONS, MIN_KDF_ITERATIONS, NONCE_LEN, SALT_LEN, TAG_LEN,
};
pub use crypto::{FLAG_ENCRYPTED, MAGIC_V2};

pub const MAGIC: [u8; 4] = *b"TBM1";
pub const HEADER_LEN: usize = 37;
pub const FLAG_ZSTD: u8 = 0x01;
pub const MAX_PLAIN_BYTES: u32 = 16 * 1024 * 1024;
/// Maximum `compressed_len` accepted on the wire: the plain input limit plus
/// room for zstd framing overhead.
pub const MAX_COMPRESSED_BYTES: u32 = MAX_PLAIN_BYTES + 65_536;

const ZSTD_LEVEL: i32 = 3;
/// Upper bound for the zstd window size accepted from the wire (8 MiB). The
/// sender compresses at level 3, whose window is far smaller, while a hostile
/// frame cannot ask the decoder for an unbounded window.
const MAX_DECOMPRESS_WINDOW_LOG: u32 = 23;

const CRC_OFFSET: usize = 33;
const HASH_OFFSET: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InputTooLarge,
    InvalidBlockSize,
    InvalidFrame(&'static str),
    CrcMismatch,
    UnsupportedFlags(u8),
    SessionMismatch,
    InconsistentParameters,
    DecompressFailed,
    LengthMismatch,
    HashMismatch,
    RandomFailed,
    InvalidPassword,
    EncryptFailed,
    DecryptFailed,
    PasswordRequired,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

/// Prepared sender for one transfer. Holds compressed (and optionally
/// encrypted) data and source blocks.
pub struct Sender {
    session_id: u32,
    k: u16,
    block_size: u16,
    compressed_len: u32,
    plain_len: u32,
    hash_prefix: [u8; 8],
    /// `k` source blocks of `block_size` bytes, concatenated. For encrypted
    /// senders these are blocks of ciphertext including the GCM tag.
    blocks: Vec<u8>,
    encryption: Option<EncryptionInfo>,
}

impl Sender {
    pub fn session_id(&self) -> u32 {
        self.session_id
    }

    pub fn k(&self) -> u16 {
        self.k
    }

    pub fn block_size(&self) -> u16 {
        self.block_size
    }

    pub fn compressed_len(&self) -> u32 {
        self.compressed_len
    }

    pub fn plain_len(&self) -> u32 {
        self.plain_len
    }

    pub fn hash_prefix(&self) -> [u8; 8] {
        self.hash_prefix
    }

    /// `None` for unencrypted frames, `Some` for encrypted v2 frames.
    pub fn encryption(&self) -> Option<&EncryptionInfo> {
        self.encryption.as_ref()
    }

    /// Header size in bytes for this sender's frames.
    pub fn header_len(&self) -> usize {
        if self.encryption.is_some() {
            ENCRYPTED_HEADER_LEN
        } else {
            HEADER_LEN
        }
    }

    /// Stored payload length: compressed bytes plus the 16-byte GCM tag when
    /// encrypted.
    pub fn stored_len(&self) -> usize {
        self.compressed_len as usize
            + if self.encryption.is_some() {
                TAG_LEN
            } else {
                0
            }
    }

    /// Total frame payload length: header plus `block_size`.
    pub fn frame_len(&self) -> usize {
        self.header_len() + usize::from(self.block_size)
    }

    /// Build the full frame payload (header + body) for `seq`.
    pub fn frame(&self, seq: u32) -> Vec<u8> {
        let bs = usize::from(self.block_size);
        let mut body = vec![0u8; bs];
        if seq & 1 == 0 {
            let idx = (u64::from(seq) / 2 % u64::from(self.k)) as usize;
            let start = idx * bs;
            body.copy_from_slice(&self.blocks[start..start + bs]);
        } else {
            let chosen = fountain::chosen_indices(self.session_id, seq, self.k);
            for idx in chosen {
                let start = usize::from(idx) * bs;
                let block = &self.blocks[start..start + bs];
                for (dst, src) in body.iter_mut().zip(block) {
                    *dst ^= *src;
                }
            }
        }
        encode_frame(
            self.session_id,
            seq,
            self.k,
            self.block_size,
            self.compressed_len,
            self.plain_len,
            &self.hash_prefix,
            self.encryption,
            &body,
        )
    }
}

/// Compress and prepare an unencrypted v1 transfer. `block_size` is the body
/// size per frame, at least 1 and at most `u16::MAX`. `session_id` must be
/// non-zero.
pub fn prepare(plain: &[u8], block_size: u16, session_id: u32) -> Result<Sender, Error> {
    prepare_inner(plain, block_size, session_id, None, None)
}

/// Compress and prepare an encrypted v2 transfer using a fresh random salt and
/// nonce. The passphrase must be non-empty.
pub fn prepare_encrypted(
    plain: &[u8],
    block_size: u16,
    session_id: u32,
    password: &[u8],
) -> Result<Sender, Error> {
    if password.is_empty() {
        return Err(Error::InvalidPassword);
    }
    let info = EncryptionInfo::random(DEFAULT_KDF_ITERATIONS)?;
    prepare_inner(plain, block_size, session_id, Some(password), Some(info))
}

/// Deterministic encryption variant for tests and committed protocol vectors.
/// Callers supply the full `EncryptionInfo` including iteration count.
pub fn prepare_encrypted_with(
    plain: &[u8],
    block_size: u16,
    session_id: u32,
    password: &[u8],
    info: EncryptionInfo,
) -> Result<Sender, Error> {
    if password.is_empty() {
        return Err(Error::InvalidPassword);
    }
    info.validate()?;
    prepare_inner(plain, block_size, session_id, Some(password), Some(info))
}

fn prepare_inner(
    plain: &[u8],
    block_size: u16,
    session_id: u32,
    password: Option<&[u8]>,
    encryption: Option<EncryptionInfo>,
) -> Result<Sender, Error> {
    if plain.len() > MAX_PLAIN_BYTES as usize {
        return Err(Error::InputTooLarge);
    }
    if block_size == 0 {
        return Err(Error::InvalidBlockSize);
    }
    if session_id == 0 {
        return Err(Error::InvalidFrame("session_id must be non-zero"));
    }
    if let Some(info) = &encryption {
        info.validate()?;
        if password.is_none_or(|p| p.is_empty()) {
            return Err(Error::InvalidPassword);
        }
    }

    let compressed =
        zstd::bulk::compress(plain, ZSTD_LEVEL).map_err(|_| Error::DecompressFailed)?;
    let compressed_len = u32::try_from(compressed.len()).map_err(|_| Error::InputTooLarge)?;
    if compressed_len == 0 || compressed_len > MAX_COMPRESSED_BYTES {
        return Err(Error::InputTooLarge);
    }
    let plain_len = u32::try_from(plain.len()).map_err(|_| Error::InputTooLarge)?;

    let stored_len = if let Some(info) = encryption {
        let ciphertext_len =
            u32::try_from(compressed.len() + TAG_LEN).map_err(|_| Error::InputTooLarge)?;
        let k64 = u64::from(ciphertext_len).div_ceil(u64::from(block_size));
        if k64 == 0 || k64 > u64::from(u16::MAX) {
            return Err(Error::InvalidBlockSize);
        }
        let k = k64 as u16;
        let password = password.ok_or(Error::InvalidPassword)?;
        let aad = crypto::build_aad(session_id, k, block_size, compressed_len, plain_len, &info);
        let ciphertext = crypto::encrypt(&compressed, password, &info, &aad)?;
        if ciphertext.len() != usize::try_from(ciphertext_len).unwrap_or(usize::MAX) {
            return Err(Error::EncryptFailed);
        }
        let hash_prefix = crypto::stored_hash_prefix(&ciphertext);
        return finish_sender(
            session_id,
            k,
            block_size,
            compressed_len,
            plain_len,
            hash_prefix,
            ciphertext,
            Some(info),
        );
    } else {
        compressed
    };

    let k64 = u64::from(compressed_len).div_ceil(u64::from(block_size));
    if k64 == 0 || k64 > u64::from(u16::MAX) {
        return Err(Error::InvalidBlockSize);
    }
    let k = k64 as u16;
    let hash_prefix = hash_prefix(plain);
    finish_sender(
        session_id,
        k,
        block_size,
        compressed_len,
        plain_len,
        hash_prefix,
        stored_len,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_sender(
    session_id: u32,
    k: u16,
    block_size: u16,
    compressed_len: u32,
    plain_len: u32,
    hash_prefix: [u8; 8],
    stored: Vec<u8>,
    encryption: Option<EncryptionInfo>,
) -> Result<Sender, Error> {
    let total = usize::from(k)
        .checked_mul(usize::from(block_size))
        .ok_or(Error::InvalidBlockSize)?;
    let mut blocks = vec![0u8; total];
    blocks[..stored.len()].copy_from_slice(&stored);

    Ok(Sender {
        session_id,
        k,
        block_size,
        compressed_len,
        plain_len,
        hash_prefix,
        blocks,
        encryption,
    })
}

/// Parsed frame, after CRC and header validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub session_id: u32,
    pub seq: u32,
    pub k: u16,
    pub block_size: u16,
    pub compressed_len: u32,
    pub plain_len: u32,
    pub hash_prefix: [u8; 8],
    pub payload: Vec<u8>,
    /// `Some` when the frame carries v2 encryption parameters.
    pub encryption: Option<EncryptionInfo>,
}

impl Frame {
    pub fn header_len(&self) -> usize {
        if self.encryption.is_some() {
            ENCRYPTED_HEADER_LEN
        } else {
            HEADER_LEN
        }
    }

    pub fn stored_len(&self) -> usize {
        self.compressed_len as usize
            + if self.encryption.is_some() {
                TAG_LEN
            } else {
                0
            }
    }
}

/// Parse and validate a raw frame payload (v1 `TBM1` or v2 `TBM2` header plus
/// body). Verifies magic, flags, CRC-32, header parameters and nonzero session
/// id.
pub fn parse_frame(bytes: &[u8]) -> Result<Frame, Error> {
    if bytes.len() < HEADER_LEN {
        return Err(Error::InvalidFrame("frame shorter than header"));
    }

    let legacy = bytes[..4] == MAGIC[..];
    let v2 = bytes[..4] == MAGIC_V2[..];
    if !legacy && !v2 {
        return Err(Error::InvalidFrame("bad magic"));
    }

    let flags = bytes[4];
    let encrypted = if legacy {
        if flags != FLAG_ZSTD {
            return Err(Error::UnsupportedFlags(flags));
        }
        false
    } else {
        if flags & FLAG_ZSTD == 0 || flags & !(FLAG_ZSTD | FLAG_ENCRYPTED) != 0 {
            return Err(Error::UnsupportedFlags(flags));
        }
        flags & FLAG_ENCRYPTED != 0
    };

    let header_len = if encrypted {
        ENCRYPTED_HEADER_LEN
    } else {
        HEADER_LEN
    };
    if bytes.len() < header_len {
        return Err(Error::InvalidFrame("frame shorter than header"));
    }

    let session_id = read_u32(&bytes[5..9]);
    let seq = read_u32(&bytes[9..13]);
    let k = read_u16(&bytes[13..15]);
    let block_size = read_u16(&bytes[15..17]);
    let compressed_len = read_u32(&bytes[17..21]);
    let plain_len = read_u32(&bytes[21..25]);
    let mut hash_prefix = [0u8; 8];
    hash_prefix.copy_from_slice(&bytes[HASH_OFFSET..CRC_OFFSET]);

    let expected_len = header_len + usize::from(block_size);
    if bytes.len() != expected_len {
        return Err(Error::InvalidFrame("invalid frame length"));
    }
    if session_id == 0 {
        return Err(Error::InvalidFrame("session_id must be non-zero"));
    }
    if k == 0 {
        return Err(Error::InvalidFrame("k must be at least 1"));
    }
    if block_size == 0 {
        return Err(Error::InvalidFrame("block_size must be at least 1"));
    }
    if plain_len > MAX_PLAIN_BYTES {
        return Err(Error::InvalidFrame("plain_len exceeds maximum"));
    }
    if compressed_len == 0 {
        return Err(Error::InvalidFrame("compressed_len must be non-zero"));
    }

    let encryption = if encrypted {
        let iterations = read_u32(&bytes[CRC_OFFSET..CRC_OFFSET + 4]);
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&bytes[CRC_OFFSET + 4..CRC_OFFSET + 4 + SALT_LEN]);
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(
            &bytes[CRC_OFFSET + 4 + SALT_LEN..CRC_OFFSET + 4 + SALT_LEN + NONCE_LEN],
        );
        let info = EncryptionInfo {
            iterations,
            salt,
            nonce,
        };
        info.validate()?;
        Some(info)
    } else {
        None
    };

    let stored_len = if encryption.is_some() {
        compressed_len
            .checked_add(TAG_LEN as u32)
            .ok_or(Error::InvalidFrame("compressed_len overflow"))?
    } else {
        compressed_len
    };
    if compressed_len > MAX_COMPRESSED_BYTES {
        return Err(Error::InvalidFrame("compressed_len exceeds maximum"));
    }
    let expected_k = stored_len.div_ceil(u32::from(block_size));
    if u32::from(k) != expected_k {
        return Err(Error::InvalidFrame(
            "k does not match ceil(stored_len / block_size)",
        ));
    }

    let crc_offset = header_len - 4;
    let stored_crc = read_u32(&bytes[crc_offset..header_len]);
    let body = &bytes[header_len..];
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&bytes[..crc_offset]);
    hasher.update(body);
    if hasher.finalize() != stored_crc {
        return Err(Error::CrcMismatch);
    }

    Ok(Frame {
        session_id,
        seq,
        k,
        block_size,
        compressed_len,
        plain_len,
        hash_prefix,
        payload: body.to_vec(),
        encryption,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    Accepted,
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub solved: u16,
    pub k: u16,
    pub frames_seen: u32,
}

struct Equation {
    unknowns: Vec<u16>,
    body: Vec<u8>,
}

/// Fountain receiver for one transfer session.
pub struct Receiver {
    session_id: Option<u32>,
    k: u16,
    block_size: u16,
    compressed_len: u32,
    plain_len: u32,
    hash_prefix: [u8; 8],
    encryption: Option<EncryptionInfo>,
    password: Option<Vec<u8>>,
    seen: HashSet<u32>,
    solved: Vec<Option<Vec<u8>>>,
    solved_count: u16,
    frames_seen: u32,
    pending: Vec<Equation>,
    finished: Option<Vec<u8>>,
}

impl Drop for Receiver {
    fn drop(&mut self) {
        if let Some(password) = &mut self.password {
            password.zeroize();
        }
    }
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Receiver {
    pub fn new() -> Self {
        Self {
            session_id: None,
            k: 0,
            block_size: 0,
            compressed_len: 0,
            plain_len: 0,
            hash_prefix: [0u8; 8],
            encryption: None,
            password: None,
            seen: HashSet::new(),
            solved: Vec::new(),
            solved_count: 0,
            frames_seen: 0,
            pending: Vec::new(),
            finished: None,
        }
    }

    /// Sets or clears the passphrase used to decrypt v2 encrypted transfers.
    /// Can be set before frames arrive or after completion; a failed decrypt
    /// leaves the receiver intact so a new passphrase can be tried.
    pub fn set_password(&mut self, password: Option<&[u8]>) {
        if let Some(old) = &mut self.password {
            old.zeroize();
        }
        self.password = password.map(|p| p.to_vec());
    }

    /// Validate and add a frame. Duplicate `seq` values return `Duplicate`.
    /// The first accepted frame fixes the session id and parameters; a frame
    /// from another session returns `SessionMismatch`.
    pub fn push(&mut self, frame_bytes: &[u8]) -> Result<PushOutcome, Error> {
        let frame = parse_frame(frame_bytes)?;

        match self.session_id {
            None => {
                self.session_id = Some(frame.session_id);
                self.k = frame.k;
                self.block_size = frame.block_size;
                self.compressed_len = frame.compressed_len;
                self.plain_len = frame.plain_len;
                self.hash_prefix = frame.hash_prefix;
                self.encryption = frame.encryption;
                self.solved = vec![None; usize::from(frame.k)];
            }
            Some(session_id) => {
                if frame.session_id != session_id {
                    return Err(Error::SessionMismatch);
                }
                if frame.k != self.k
                    || frame.block_size != self.block_size
                    || frame.compressed_len != self.compressed_len
                    || frame.plain_len != self.plain_len
                    || frame.hash_prefix != self.hash_prefix
                    || frame.encryption != self.encryption
                {
                    return Err(Error::InconsistentParameters);
                }
            }
        }

        if self.is_complete() || self.seen.contains(&frame.seq) {
            return Ok(PushOutcome::Duplicate);
        }

        self.seen.insert(frame.seq);
        self.frames_seen = self.frames_seen.saturating_add(1);

        if self.solved_count < self.k {
            self.add_frame_equation(&frame);
            if self.solved_count == self.k {
                self.pending.clear();
            }
        }
        Ok(PushOutcome::Accepted)
    }

    pub fn progress(&self) -> Progress {
        Progress {
            solved: self.solved_count,
            k: self.k,
            frames_seen: self.frames_seen,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.session_id.is_some() && self.k > 0 && self.solved_count == self.k
    }

    /// Returns `Ok(None)` until all source blocks are solved. Once complete,
    /// decrypts (if needed), decompresses and verifies the payload, caches the
    /// result and returns it on every later call. An encrypted transfer returns
    /// [`Error::PasswordRequired`] when no passphrase was set and
    /// [`Error::DecryptFailed`] for a wrong passphrase or tampered ciphertext;
    /// both errors leave the receiver complete so the caller can retry.
    pub fn try_finish(&mut self) -> Result<Option<Vec<u8>>, Error> {
        if let Some(plain) = &self.finished {
            return Ok(Some(plain.clone()));
        }
        if !self.is_complete() {
            return Ok(None);
        }

        let capacity = usize::from(self.k)
            .checked_mul(usize::from(self.block_size))
            .ok_or(Error::DecompressFailed)?;
        let mut stored = Vec::with_capacity(capacity);
        for block in &self.solved {
            let block = block.as_deref().ok_or(Error::LengthMismatch)?;
            stored.extend_from_slice(block);
        }
        let stored_len = self.compressed_len as usize
            + if self.encryption.is_some() {
                TAG_LEN
            } else {
                0
            };
        stored.truncate(stored_len);

        let compressed = if let Some(info) = self.encryption {
            if crypto::stored_hash_prefix(&stored) != self.hash_prefix {
                return Err(Error::HashMismatch);
            }
            let password = self.password.as_deref().ok_or(Error::PasswordRequired)?;
            let aad = crypto::build_aad(
                self.session_id.ok_or(Error::PasswordRequired)?,
                self.k,
                self.block_size,
                self.compressed_len,
                self.plain_len,
                &info,
            );
            crypto::decrypt(&stored, password, &info, &aad)?
        } else {
            stored
        };

        let plain = decompress_bounded(&compressed, self.plain_len)?;
        if plain.len() != self.plain_len as usize {
            return Err(Error::LengthMismatch);
        }
        if self.encryption.is_none() && hash_prefix(&plain) != self.hash_prefix {
            return Err(Error::HashMismatch);
        }

        self.finished = Some(plain.clone());
        Ok(Some(plain))
    }

    fn add_frame_equation(&mut self, frame: &Frame) {
        let mut unknowns: Vec<u16> = if frame.seq & 1 == 0 {
            let idx = (u64::from(frame.seq) / 2 % u64::from(self.k)) as u16;
            vec![idx]
        } else {
            let session_id = self.session_id.unwrap_or(frame.session_id);
            fountain::chosen_indices(session_id, frame.seq, self.k)
        };

        let mut body = frame.payload.clone();
        let mut i = 0;
        while i < unknowns.len() {
            let idx = usize::from(unknowns[i]);
            if let Some(block) = &self.solved[idx] {
                xor_into(&mut body, block);
                unknowns.swap_remove(i);
            } else {
                i += 1;
            }
        }
        if unknowns.is_empty() {
            return;
        }
        // A solvable equation is never dropped: at the cap it is the only way to
        // shrink the pending set again.
        let pending_cap = (usize::from(self.k) * 2).max(1024);
        if unknowns.len() > 1 && self.pending.len() >= pending_cap {
            return;
        }

        self.pending.push(Equation { unknowns, body });
        self.peel();
    }

    fn peel(&mut self) {
        while let Some(pos) = self.pending.iter().position(|eq| eq.unknowns.len() == 1) {
            let eq = self.pending.swap_remove(pos);
            let Some(idx_u16) = eq.unknowns.into_iter().next() else {
                continue;
            };
            let idx = usize::from(idx_u16);
            if self.solved[idx].is_some() {
                continue;
            }

            let block = eq.body;
            let mut kept = Vec::with_capacity(self.pending.len());
            for mut other in self.pending.drain(..) {
                let mut redundant = false;
                if let Some(p) = other.unknowns.iter().position(|&u| u == idx_u16) {
                    other.unknowns.swap_remove(p);
                    xor_into(&mut other.body, &block);
                    redundant = other.unknowns.is_empty();
                }
                if !redundant {
                    kept.push(other);
                }
            }
            self.pending = kept;
            self.solved[idx] = Some(block);
            self.solved_count = self.solved_count.saturating_add(1);
        }
    }
}

fn read_u16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn hash_prefix(plain: &[u8]) -> [u8; 8] {
    let digest = Sha256::digest(plain);
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest[..8]);
    out
}

fn xor_into(dst: &mut [u8], src: &[u8]) {
    debug_assert_eq!(dst.len(), src.len());
    for (d, s) in dst.iter_mut().zip(src) {
        *d ^= *s;
    }
}

#[allow(clippy::too_many_arguments)]
fn encode_frame(
    session_id: u32,
    seq: u32,
    k: u16,
    block_size: u16,
    compressed_len: u32,
    plain_len: u32,
    hash_prefix: &[u8; 8],
    encryption: Option<EncryptionInfo>,
    body: &[u8],
) -> Vec<u8> {
    let header_len = if encryption.is_some() {
        ENCRYPTED_HEADER_LEN
    } else {
        HEADER_LEN
    };
    let mut out = Vec::with_capacity(header_len + body.len());
    out.extend_from_slice(if encryption.is_some() {
        &MAGIC_V2
    } else {
        &MAGIC
    });
    out.push(if encryption.is_some() {
        FLAG_ZSTD | FLAG_ENCRYPTED
    } else {
        FLAG_ZSTD
    });
    out.extend_from_slice(&session_id.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&k.to_be_bytes());
    out.extend_from_slice(&block_size.to_be_bytes());
    out.extend_from_slice(&compressed_len.to_be_bytes());
    out.extend_from_slice(&plain_len.to_be_bytes());
    out.extend_from_slice(hash_prefix);
    debug_assert_eq!(out.len(), CRC_OFFSET);

    if let Some(info) = &encryption {
        out.extend_from_slice(&info.iterations.to_be_bytes());
        out.extend_from_slice(&info.salt);
        out.extend_from_slice(&info.nonce);
    }
    debug_assert_eq!(out.len(), header_len - 4);

    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&out[..header_len - 4]);
    hasher.update(body);
    let crc = hasher.finalize();

    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn decompress_bounded(compressed: &[u8], plain_len: u32) -> Result<Vec<u8>, Error> {
    let expected = plain_len as usize;
    let mut decoder =
        zstd::stream::read::Decoder::new(compressed).map_err(|_| Error::DecompressFailed)?;
    decoder
        .window_log_max(MAX_DECOMPRESS_WINDOW_LOG)
        .map_err(|_| Error::DecompressFailed)?;

    // Read at most plain_len + 1 bytes: enough to detect an oversized stream
    // while bounding allocation regardless of what the zstd frame claims.
    let mut limited = decoder.take(expected as u64 + 1);
    let mut plain = Vec::with_capacity(expected);
    limited
        .read_to_end(&mut plain)
        .map_err(|_| Error::DecompressFailed)?;
    Ok(plain)
}
