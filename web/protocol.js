// termbeam protocol v1/v2 receiver for the browser.
// Mirrors crates/core: frame validation, fountain peeling, PBKDF2-HMAC-SHA256 +
// AES-256-GCM decryption and zstd decompression.

import { Decompress as ZstdDecompress } from './vendor/fzstd.js';

export const HEADER_LEN = 37;
export const ENCRYPTED_HEADER_LEN = 69;
export const FLAG_ZSTD = 0x01;
export const FLAG_ENCRYPTED = 0x02;
export const MAX_PLAIN_BYTES = 16 * 1024 * 1024;
export const MIN_KDF_ITERATIONS = 100_000;
export const MAX_KDF_ITERATIONS = 2_000_000;
export const TAG_LEN = 16;
const MAX_COMPRESSED_BYTES = MAX_PLAIN_BYTES + 65_536;
const MAX_WINDOW_BYTES = 8 * 1024 * 1024;
const U32_MAX = 0xffffffff;

export const PUSH_ACCEPTED = 0;
export const PUSH_DUPLICATE = 1;
export const PUSH_INVALID = 2;
export const PUSH_SESSION_MISMATCH = 3;
export const PUSH_INCONSISTENT = 4;

export class ProtocolError extends Error {
  constructor(code, message) {
    super(message || code);
    this.code = code;
  }
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    }
    table[i] = c >>> 0;
  }
  return table;
})();

export function crc32(parts) {
  let crc = 0xffffffff;
  for (const bytes of parts) {
    for (let i = 0; i < bytes.length; i++) {
      crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8);
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function readU16(bytes, offset) {
  return (bytes[offset] << 8) | bytes[offset + 1];
}

function readU32(bytes, offset) {
  return (
    ((bytes[offset] << 24) |
      (bytes[offset + 1] << 16) |
      (bytes[offset + 2] << 8) |
      bytes[offset + 3]) >>>
    0
  );
}

function equalBytes(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function startsWith(bytes, magic) {
  return bytes.length >= 4 && equalBytes(bytes.subarray(0, 4), magic);
}

const MAGIC_V1 = new Uint8Array([0x54, 0x42, 0x4d, 0x31]);
const MAGIC_V2 = new Uint8Array([0x54, 0x42, 0x4d, 0x32]);

export function parseFrame(bytes) {
  if (!(bytes instanceof Uint8Array)) {
    bytes = new Uint8Array(bytes);
  }
  if (bytes.length < HEADER_LEN) {
    throw new ProtocolError('INVALID_FRAME', 'frame shorter than header');
  }
  const legacy = startsWith(bytes, MAGIC_V1);
  const v2 = startsWith(bytes, MAGIC_V2);
  if (!legacy && !v2) {
    throw new ProtocolError('INVALID_FRAME', 'bad magic');
  }
  const flags = bytes[4];
  let encrypted = false;
  if (legacy) {
    if (flags !== FLAG_ZSTD) {
      throw new ProtocolError('UNSUPPORTED_FLAGS', `unsupported flags ${flags}`);
    }
  } else {
    if ((flags & FLAG_ZSTD) === 0 || (flags & ~(FLAG_ZSTD | FLAG_ENCRYPTED)) !== 0) {
      throw new ProtocolError('UNSUPPORTED_FLAGS', `unsupported flags ${flags}`);
    }
    encrypted = (flags & FLAG_ENCRYPTED) !== 0;
  }
  const headerLen = encrypted ? ENCRYPTED_HEADER_LEN : HEADER_LEN;
  if (bytes.length < headerLen) {
    throw new ProtocolError('INVALID_FRAME', 'frame shorter than header');
  }
  const sessionId = readU32(bytes, 5);
  const seq = readU32(bytes, 9);
  const k = readU16(bytes, 13);
  const blockSize = readU16(bytes, 15);
  const compressedLen = readU32(bytes, 17);
  const plainLen = readU32(bytes, 21);
  const hashPrefix = bytes.slice(25, 33);

  if (bytes.length !== headerLen + blockSize) {
    throw new ProtocolError('INVALID_FRAME', 'invalid frame length');
  }
  if (sessionId === 0) throw new ProtocolError('INVALID_FRAME', 'session_id is zero');
  if (k === 0) throw new ProtocolError('INVALID_FRAME', 'k is zero');
  if (blockSize === 0) throw new ProtocolError('INVALID_FRAME', 'block_size is zero');
  if (plainLen > MAX_PLAIN_BYTES) {
    throw new ProtocolError('INVALID_FRAME', 'plain_len exceeds maximum');
  }
  if (compressedLen === 0) {
    throw new ProtocolError('INVALID_FRAME', 'compressed_len is zero');
  }
  if (compressedLen > MAX_COMPRESSED_BYTES) {
    throw new ProtocolError('INVALID_FRAME', 'compressed_len exceeds maximum');
  }

  let encryption = null;
  if (encrypted) {
    const iterations = readU32(bytes, 33);
    if (iterations < MIN_KDF_ITERATIONS || iterations > MAX_KDF_ITERATIONS) {
      throw new ProtocolError('INVALID_FRAME', 'invalid kdf iterations');
    }
    encryption = {
      iterations,
      salt: bytes.slice(37, 53),
      nonce: bytes.slice(53, 65),
    };
  }

  if (encrypted && compressedLen > U32_MAX - TAG_LEN) {
    throw new ProtocolError('INVALID_FRAME', 'compressed_len overflow');
  }
  const storedLen = encrypted ? compressedLen + TAG_LEN : compressedLen;
  if (storedLen > k * blockSize) {
    throw new ProtocolError('INVALID_FRAME', 'compressed_len exceeds source block capacity');
  }
  if (k !== Math.ceil(storedLen / blockSize)) {
    throw new ProtocolError('INVALID_FRAME', 'k does not match stored length');
  }

  const crcOffset = headerLen - 4;
  const storedCrc = readU32(bytes, crcOffset);
  const computed = crc32([bytes.subarray(0, crcOffset), bytes.subarray(headerLen)]);
  if (computed !== storedCrc) {
    throw new ProtocolError('CRC_MISMATCH', 'crc32 mismatch');
  }

  return {
    sessionId,
    seq,
    k,
    blockSize,
    compressedLen,
    plainLen,
    hashPrefix,
    payload: bytes.slice(headerLen),
    encryption,
    storedLen,
  };
}

class SplitMix64 {
  constructor(state) {
    this.state = state & 0xffffffffffffffffn;
  }
  next() {
    this.state = (this.state + 0x9e3779b97f4a7c15n) & 0xffffffffffffffffn;
    let z = this.state;
    z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & 0xffffffffffffffffn;
    z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & 0xffffffffffffffffn;
    return (z ^ (z >> 31n)) & 0xffffffffffffffffn;
  }
}

export function chosenIndices(sessionId, seq, k) {
  const kBig = BigInt(k);
  const state = (BigInt(sessionId) << 32n) | BigInt(seq);
  const rng = new SplitMix64(state);
  const x = 1n + (rng.next() % kBig);
  const degree = (kBig + x - 1n) / x;
  const chosen = [];
  const seen = new Set();
  while (chosen.length < Number(degree)) {
    const idx = Number(rng.next() % kBig);
    if (!seen.has(idx)) {
      seen.add(idx);
      chosen.push(idx);
    }
  }
  return chosen;
}

function xorInto(dst, src) {
  for (let i = 0; i < dst.length; i++) {
    dst[i] ^= src[i];
  }
}

function toHex(bytes) {
  let out = '';
  for (const b of bytes) out += b.toString(16).padStart(2, '0');
  return out;
}

function buildAad(frame) {
  const info = frame.encryption;
  const aad = new Uint8Array(4 + 1 + 4 + 2 + 2 + 4 + 4 + 4 + 16 + 12);
  let p = 0;
  aad.set(MAGIC_V2, p);
  p += 4;
  aad[p++] = FLAG_ZSTD | FLAG_ENCRYPTED;
  const view = new DataView(aad.buffer);
  view.setUint32(p, frame.sessionId);
  p += 4;
  view.setUint16(p, frame.k);
  p += 2;
  view.setUint16(p, frame.blockSize);
  p += 2;
  view.setUint32(p, frame.compressedLen);
  p += 4;
  view.setUint32(p, frame.plainLen);
  p += 4;
  view.setUint32(p, info.iterations);
  p += 4;
  aad.set(info.salt, p);
  p += 16;
  aad.set(info.nonce, p);
  return aad;
}

export function zstdCheck(compressed, plainLen) {
  if (!(compressed instanceof Uint8Array)) {
    compressed = new Uint8Array(compressed);
  }
  if (!Number.isInteger(plainLen) || plainLen < 0 || plainLen > MAX_PLAIN_BYTES) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'invalid plain_len');
  }
  if (compressed.length < 5) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'zstd frame too short');
  }
  const magic =
    (compressed[0] | (compressed[1] << 8) | (compressed[2] << 16) | (compressed[3] << 24)) >>> 0;
  if (magic !== 0xfd2fb528) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'bad zstd magic');
  }
  const fhd = compressed[4];
  if ((fhd & 0x08) !== 0) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'reserved zstd header bit set');
  }
  const fcsFlag = fhd >> 6;
  const singleSegment = (fhd >> 5) & 1;
  const dictFlag = fhd & 3;
  const checksumFlag = (fhd >> 2) & 1;
  let pos = 5;
  if (!singleSegment) {
    if (pos >= compressed.length) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'truncated zstd header');
    }
    const descriptor = compressed[pos++];
    const exponent = descriptor >> 3;
    const mantissa = descriptor & 7;
    const windowLog = 10 + exponent;
    const windowBase = 2 ** windowLog;
    const windowSize = windowBase + (windowBase / 8) * mantissa;
    if (
      windowLog > 23 ||
      !Number.isFinite(windowSize) ||
      windowSize <= 0 ||
      windowSize > MAX_WINDOW_BYTES
    ) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'zstd window too large');
    }
  }
  if (dictFlag !== 0) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'zstd dictionaries are not supported');
  }
  const fcsSize = fcsFlag === 0 ? (singleSegment ? 1 : 0) : 1 << fcsFlag;
  if (fcsSize === 0) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'missing zstd frame content size');
  }
  if (compressed.length < pos + fcsSize) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'truncated zstd header');
  }
  let contentSize = 0;
  for (let i = fcsSize - 1; i >= 0; i--) {
    contentSize = contentSize * 256 + compressed[pos + i];
    if (contentSize > MAX_PLAIN_BYTES) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'zstd content too large');
    }
  }
  pos += fcsSize;
  if (fcsSize === 2) contentSize += 256;
  if (contentSize > MAX_PLAIN_BYTES) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'zstd content too large');
  }
  if (contentSize !== plainLen) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'zstd content size does not match plain_len');
  }
  if (singleSegment && contentSize > MAX_WINDOW_BYTES) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'zstd content exceeds window limit');
  }

  // Walk the block headers to require exactly one complete frame. Trailing
  // bytes or concatenated frames are rejected before decompression starts.
  let lastBlock = false;
  while (!lastBlock) {
    if (pos + 3 > compressed.length) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'truncated zstd block header');
    }
    const b0 = compressed[pos];
    const b1 = compressed[pos + 1];
    const b2 = compressed[pos + 2];
    pos += 3;
    lastBlock = (b0 & 1) !== 0;
    const blockType = (b0 >> 1) & 3;
    if (blockType === 3) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'reserved zstd block type');
    }
    const blockSize = (b0 >>> 3) | (b1 << 5) | (b2 << 13);
    const dataLen = blockType === 1 ? 1 : blockSize;
    if (pos + dataLen > compressed.length) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'truncated zstd block');
    }
    pos += dataLen;
  }
  if (checksumFlag) {
    if (pos + 4 > compressed.length) {
      throw new ProtocolError('DECOMPRESS_FAILED', 'truncated zstd checksum');
    }
    pos += 4;
  }
  if (pos !== compressed.length) {
    throw new ProtocolError('DECOMPRESS_FAILED', 'trailing zstd frame data');
  }
}

export function zstdDecompressBounded(compressed, plainLen) {
  if (!(compressed instanceof Uint8Array)) {
    compressed = new Uint8Array(compressed);
  }
  zstdCheck(compressed, plainLen);
  const output = new Uint8Array(plainLen);
  let written = 0;
  try {
    const decoder = new ZstdDecompress((chunk) => {
      if (written + chunk.length > plainLen) {
        throw new ProtocolError('DECOMPRESS_FAILED', 'decompressed data exceeds plain_len');
      }
      output.set(chunk, written);
      written += chunk.length;
    });
    decoder.push(compressed, true);
  } catch (err) {
    if (err instanceof ProtocolError) throw err;
    throw new ProtocolError('DECOMPRESS_FAILED', 'zstd decompression failed');
  }
  if (written !== plainLen) {
    throw new ProtocolError('LENGTH_MISMATCH', 'decompressed length mismatch');
  }
  return output;
}

async function sha256Prefix(bytes) {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  return digest.slice(0, 8);
}

function deriveKey(password, salt, iterations) {
  const encoder = new TextEncoder();
  return crypto.subtle
    .importKey('raw', encoder.encode(password), 'PBKDF2', false, ['deriveKey'])
    .then((baseKey) =>
      crypto.subtle.deriveKey(
        { name: 'PBKDF2', hash: 'SHA-256', salt, iterations },
        baseKey,
        { name: 'AES-GCM', length: 256 },
        false,
        ['decrypt'],
      ),
    );
}

export class Receiver {
  constructor() {
    this.reset();
  }

  reset() {
    this.sessionId = null;
    this.k = 0;
    this.blockSize = 0;
    this.compressedLen = 0;
    this.plainLen = 0;
    this.hashPrefix = null;
    this.encryption = null;
    this.seen = new Set();
    this.solved = [];
    this.solvedCount = 0;
    this.framesSeen = 0;
    this.pending = [];
    this.finished = null;
    this.lastError = null;
  }

  push(bytes) {
    let frame;
    try {
      if (!(bytes instanceof Uint8Array)) bytes = new Uint8Array(bytes);
      frame = parseFrame(bytes);
    } catch (err) {
      this.lastError = err;
      return PUSH_INVALID;
    }
    if (this.sessionId === null) {
      this.sessionId = frame.sessionId;
      this.k = frame.k;
      this.blockSize = frame.blockSize;
      this.compressedLen = frame.compressedLen;
      this.plainLen = frame.plainLen;
      this.hashPrefix = frame.hashPrefix;
      this.encryption = frame.encryption;
      this.solved = new Array(frame.k).fill(null);
    } else {
      if (frame.sessionId !== this.sessionId) {
        this.lastError = new ProtocolError('SESSION_MISMATCH', 'different session');
        return PUSH_SESSION_MISMATCH;
      }
      const encSame =
        (frame.encryption === null && this.encryption === null) ||
        (frame.encryption !== null &&
          this.encryption !== null &&
          frame.encryption.iterations === this.encryption.iterations &&
          equalBytes(frame.encryption.salt, this.encryption.salt) &&
          equalBytes(frame.encryption.nonce, this.encryption.nonce));
      if (
        frame.k !== this.k ||
        frame.blockSize !== this.blockSize ||
        frame.compressedLen !== this.compressedLen ||
        frame.plainLen !== this.plainLen ||
        !equalBytes(frame.hashPrefix, this.hashPrefix) ||
        !encSame
      ) {
        this.lastError = new ProtocolError('INCONSISTENT', 'frame parameters differ');
        return PUSH_INCONSISTENT;
      }
    }

    if (this.isComplete() || this.seen.has(frame.seq)) {
      return PUSH_DUPLICATE;
    }

    this.seen.add(frame.seq);
    this.framesSeen = Math.min(this.framesSeen + 1, 0xffffffff);
    this.addFrameEquation(frame);
    if (this.solvedCount === this.k) this.pending = [];
    return PUSH_ACCEPTED;
  }

  addFrameEquation(frame) {
    let unknowns;
    if ((frame.seq & 1) === 0) {
      unknowns = [Number(BigInt(frame.seq >>> 1) % BigInt(this.k))];
    } else {
      unknowns = chosenIndices(this.sessionId, frame.seq, this.k);
    }
    const body = frame.payload.slice();
    let i = 0;
    while (i < unknowns.length) {
      const idx = unknowns[i];
      const block = this.solved[idx];
      if (block) {
        xorInto(body, block);
        unknowns.splice(i, 1);
      } else {
        i++;
      }
    }
    if (unknowns.length === 0) return;
    // A solvable equation is never dropped: at the cap it is the only way to
    // shrink the pending set again.
    if (unknowns.length > 1 && this.pending.length >= Math.max(2 * this.k, 1024)) return;
    this.pending.push({ unknowns, body });
    this.peel();
  }

  peel() {
    for (;;) {
      const pos = this.pending.findIndex((eq) => eq.unknowns.length === 1);
      if (pos < 0) break;
      const eq = this.pending.splice(pos, 1)[0];
      const idx = eq.unknowns[0];
      if (this.solved[idx]) continue;
      const block = eq.body;
      const kept = [];
      for (const other of this.pending) {
        const p = other.unknowns.indexOf(idx);
        if (p >= 0) {
          other.unknowns.splice(p, 1);
          xorInto(other.body, block);
          if (other.unknowns.length === 0) continue;
        }
        kept.push(other);
      }
      this.pending = kept;
      this.solved[idx] = block;
      this.solvedCount++;
    }
  }

  progress() {
    return { solved: this.solvedCount, k: this.k, framesSeen: this.framesSeen };
  }

  isComplete() {
    return this.sessionId !== null && this.k > 0 && this.solvedCount === this.k;
  }

  isEncrypted() {
    return this.encryption !== null;
  }

  async finish(password) {
    if (!globalThis.crypto?.subtle) {
      throw new ProtocolError(
        'WEBCRYPTO_UNAVAILABLE',
        'WebCrypto is required (HTTPS or localhost)',
      );
    }
    if (this.finished) return this.finished.slice();
    if (!this.isComplete()) return null;

    const capacity = this.k * this.blockSize;
    const stored = new Uint8Array(capacity);
    let offset = 0;
    for (const block of this.solved) {
      if (!block) throw new ProtocolError('LENGTH_MISMATCH', 'missing block');
      stored.set(block, offset);
      offset += block.length;
    }
    const storedView = stored.subarray(0, this.compressedLen + (this.encryption ? TAG_LEN : 0));

    let compressed;
    if (this.encryption) {
      const prefix = await sha256Prefix(storedView);
      if (!equalBytes(prefix, this.hashPrefix)) {
        throw new ProtocolError('HASH_MISMATCH', 'ciphertext hash mismatch');
      }
      if (!password) {
        throw new ProtocolError('PASSWORD_REQUIRED', 'encrypted transfer needs a passphrase');
      }
      const key = await deriveKey(
        password,
        this.encryption.salt,
        this.encryption.iterations,
      );
      let decrypted;
      try {
        decrypted = await crypto.subtle.decrypt(
          {
            name: 'AES-GCM',
            iv: this.encryption.nonce,
            additionalData: buildAad({
              sessionId: this.sessionId,
              k: this.k,
              blockSize: this.blockSize,
              compressedLen: this.compressedLen,
              plainLen: this.plainLen,
              encryption: this.encryption,
            }),
            tagLength: 128,
          },
          key,
          storedView,
        );
      } catch {
        throw new ProtocolError('DECRYPT_FAILED', 'wrong passphrase or tampered data');
      }
      compressed = new Uint8Array(decrypted);
    } else {
      compressed = storedView;
    }

    const plain = zstdDecompressBounded(compressed, this.plainLen);
    if (plain.length !== this.plainLen) {
      throw new ProtocolError('LENGTH_MISMATCH', 'decompressed length mismatch');
    }
    if (!this.encryption) {
      const prefix = await sha256Prefix(plain);
      if (!equalBytes(prefix, this.hashPrefix)) {
        throw new ProtocolError('HASH_MISMATCH', 'payload hash mismatch');
      }
    }
    this.finished = plain;
    return plain.slice();
  }
}

export { toHex };
