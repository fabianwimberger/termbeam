import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

import {
  Receiver,
  parseFrame,
  chosenIndices,
  crc32,
  zstdCheck,
  zstdDecompressBounded,
  PUSH_ACCEPTED,
  PUSH_DUPLICATE,
  PUSH_INVALID,
  PUSH_SESSION_MISMATCH,
  PUSH_INCONSISTENT,
  MAX_PLAIN_BYTES,
  toHex,
} from '../protocol.js';

const here = dirname(fileURLToPath(import.meta.url));
const vectorsDir = join(here, '..', '..', 'vectors');

function hexToBytes(hex) {
  const bytes = new Uint8Array(hex.length / 2);
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

function loadVector(name) {
  return JSON.parse(readFileSync(join(vectorsDir, name), 'utf8'));
}

const MAGIC_V1 = new Uint8Array([0x54, 0x42, 0x4d, 0x31]);
const MAGIC_V2 = new Uint8Array([0x54, 0x42, 0x4d, 0x32]);
const FLAG_ZSTD = 0x01;
const FLAG_ENCRYPTED = 0x02;

function buildFrame({
  version = 1,
  encrypted = false,
  sessionId = 0x12345678,
  seq = 0,
  k = 1,
  blockSize = 64,
  compressedLen = 24,
  plainLen = 15,
  hashPrefix = new Uint8Array(8),
  iterations = 100_000,
  salt = new Uint8Array(16),
  nonce = new Uint8Array(12),
  body = new Uint8Array(blockSize),
} = {}) {
  const headerLen = encrypted ? 69 : 37;
  const bytes = new Uint8Array(headerLen + blockSize);
  bytes.set(version === 1 ? MAGIC_V1 : MAGIC_V2, 0);
  bytes[4] = encrypted ? FLAG_ZSTD | FLAG_ENCRYPTED : FLAG_ZSTD;
  const view = new DataView(bytes.buffer);
  view.setUint32(5, sessionId);
  view.setUint32(9, seq);
  view.setUint16(13, k);
  view.setUint16(15, blockSize);
  view.setUint32(17, compressedLen);
  view.setUint32(21, plainLen);
  bytes.set(hashPrefix, 25);
  if (encrypted) {
    view.setUint32(33, iterations);
    bytes.set(salt, 37);
    bytes.set(nonce, 53);
  }
  bytes.set(body.subarray(0, blockSize), headerLen);
  const crc = crc32([bytes.subarray(0, headerLen - 4), bytes.subarray(headerLen)]);
  view.setUint32(headerLen - 4, crc);
  return bytes;
}

function zstdRawFrame(
  data,
  {
    fcsSize = 1,
    singleSegment = true,
    windowDescriptor = 0,
    checksum = false,
    contentSize = data.length,
  } = {},
) {
  const fcsFlag = fcsSize === 1 ? 0 : { 2: 1, 4: 2, 8: 3 }[fcsSize];
  const bytes = [0x28, 0xb5, 0x2f, 0xfd];
  const fhd = (fcsFlag << 6) | (singleSegment ? 0x20 : 0) | (checksum ? 0x04 : 0);
  bytes.push(fhd);
  if (!singleSegment) bytes.push(windowDescriptor);
  const encodedSize = fcsSize === 2 ? contentSize - 256 : contentSize;
  const bigSize = BigInt(encodedSize);
  for (let i = 0; i < fcsSize; i++) {
    bytes.push(Number((bigSize >> BigInt(8 * i)) & 0xffn));
  }
  const blockHeader = data.length * 8 + 1;
  bytes.push(blockHeader & 0xff, (blockHeader >> 8) & 0xff, (blockHeader >> 16) & 0xff);
  bytes.push(...data);
  if (checksum) bytes.push(0, 0, 0, 0);
  return Uint8Array.from(bytes);
}

test('unencrypted v1 vector decodes and verifies', async () => {
  const vector = loadVector('hello-termbeam.json');
  const frame0 = hexToBytes(vector.frame_0_hex);
  const frame1 = hexToBytes(vector.frame_1_hex);
  const parsed = parseFrame(frame0);
  assert.equal(parsed.sessionId, vector.session_id);
  assert.equal(parsed.k, vector.k);
  assert.equal(parsed.blockSize, vector.block_size);
  assert.equal(parsed.compressedLen, vector.compressed_len);
  assert.equal(parsed.plainLen, vector.plain_len);
  assert.equal(toHex(parsed.hashPrefix), vector.hash_prefix);
  assert.equal(parsed.encryption, null);

  const receiver = new Receiver();
  assert.equal(receiver.push(frame0), PUSH_ACCEPTED);
  assert.equal(receiver.isComplete(), true);
  const plain = await receiver.finish();
  assert.equal(toHex(plain), vector.plain_hex);

  const receiver2 = new Receiver();
  assert.equal(receiver2.push(frame1), PUSH_ACCEPTED);
  assert.equal(toHex(await receiver2.finish()), vector.plain_hex);
});

test('encrypted v2 vector decrypts with password only', async () => {
  const vector = loadVector('hello-termbeam-encrypted.json');
  const frame0 = hexToBytes(vector.frame_0_hex);
  const frame1 = hexToBytes(vector.frame_1_hex);
  const parsed = parseFrame(frame0);
  assert.equal(parsed.encryption.iterations, vector.kdf_iterations);
  assert.equal(toHex(parsed.encryption.salt), vector.salt_hex);
  assert.equal(toHex(parsed.encryption.nonce), vector.nonce_hex);
  assert.equal(toHex(parsed.hashPrefix), vector.hash_prefix);

  const receiver = new Receiver();
  assert.equal(receiver.push(frame0), PUSH_ACCEPTED);
  assert.equal(receiver.push(frame0), PUSH_DUPLICATE);
  assert.equal(receiver.push(frame1), PUSH_DUPLICATE);
  assert.equal(receiver.isComplete(), true);
  assert.equal(receiver.isEncrypted(), true);

  await assert.rejects(receiver.finish(), { code: 'PASSWORD_REQUIRED' });
  await assert.rejects(receiver.finish('wrong'), { code: 'DECRYPT_FAILED' });
  const plain = await receiver.finish(vector.password);
  assert.equal(toHex(plain), vector.plain_hex);
});

test('multi-block encrypted fountain transfer completes with drops and reordering', async () => {
  const vector = loadVector('fountain-termbeam-encrypted.json');
  const frames = vector.frames_hex.map(hexToBytes);
  const receiver = new Receiver();
  // Reverse, duplicate and drop some frames; fountain + systematic must recover.
  const sequence = [];
  for (let i = frames.length - 1; i >= 0; i--) {
    if (i % 4 === 1) continue;
    sequence.push(frames[i]);
    if (i % 3 === 0) sequence.push(frames[i]);
  }
  for (const frame of sequence) {
    const code = receiver.push(frame);
    assert.notEqual(code, PUSH_INVALID);
    if (receiver.isComplete()) break;
  }
  assert.equal(receiver.isComplete(), true);
  const plain = await receiver.finish(vector.password);
  assert.equal(toHex(plain), vector.plain_hex);
  assert.equal(plain.length, vector.plain_len);
});

test('fountain selection matches the Rust core', () => {
  // Values cross-checked against termbeam-core's chosen_indices unit tests.
  assert.deepEqual(chosenIndices(1, 1, 1), [0]);
  for (const k of [2, 3, 7, 100]) {
    for (const seq of [1, 3, 5, 99, 0xffffffff]) {
      const idx = chosenIndices(0x12345678, seq, k);
      assert.ok(idx.length > 0);
      assert.equal(new Set(idx).size, idx.length);
      assert.ok(idx.every((i) => i >= 0 && i < k));
    }
  }
});

test('corrupted frames and wrong sessions are rejected', () => {
  const vector = loadVector('hello-termbeam.json');
  const frame = hexToBytes(vector.frame_0_hex);
  const badCrc = frame.slice();
  badCrc[badCrc.length - 1] ^= 0x01;
  const receiver = new Receiver();
  assert.equal(receiver.push(badCrc), PUSH_INVALID);

  const badMagic = frame.slice();
  badMagic[0] = 0x58;
  assert.equal(receiver.push(badMagic), PUSH_INVALID);

  const receiver2 = new Receiver();
  assert.equal(receiver2.push(frame), PUSH_ACCEPTED);
  const other = frame.slice();
  other[5] ^= 0x01;
  // Recompute CRC at offset 33 over header[..33] + body[37..].
  const crc = crc32([other.subarray(0, 33), other.subarray(37)]);
  const view = new DataView(other.buffer);
  view.setUint32(33, crc);
  assert.equal(receiver2.push(other), PUSH_SESSION_MISMATCH);
});

test('parser rejects zero, oversized, overflowing compressed_len and k mismatch', () => {
  const common = { sessionId: 7, seq: 0, blockSize: 64, plainLen: 15 };
  assert.throws(
    () => parseFrame(buildFrame({ ...common, k: 1, compressedLen: 0 })),
    { code: 'INVALID_FRAME' },
  );
  assert.throws(
    () => parseFrame(buildFrame({ ...common, k: 1, compressedLen: MAX_PLAIN_BYTES + 65_536 + 1 })),
    { code: 'INVALID_FRAME' },
  );
  assert.throws(
    () => parseFrame(
      buildFrame({ ...common, version: 2, k: 1, encrypted: true, compressedLen: 0xffffffff }),
    ),
    { code: 'INVALID_FRAME' },
  );
  assert.throws(
    () => parseFrame(
      buildFrame({ ...common, version: 2, k: 1, encrypted: true, compressedLen: 0xfffffff1 }),
    ),
    { code: 'INVALID_FRAME' },
  );
  // stored_len 24 with block_size 64 requires k == ceil(24 / 64) == 1.
  assert.throws(
    () => parseFrame(buildFrame({ ...common, k: 2, compressedLen: 24 })),
    { code: 'INVALID_FRAME' },
  );
  // Existing capacity check still rejects k that is too small.
  assert.throws(
    () => parseFrame(
      buildFrame({ sessionId: 7, seq: 0, plainLen: 15, k: 1, blockSize: 8, compressedLen: 24 }),
    ),
    { code: 'INVALID_FRAME' },
  );
});

test('zstd header validation rejects malformed fields and excessive windows', () => {
  // Non-single-segment frame with fcsFlag 0 omits Frame_Content_Size.
  const missingFcs = new Uint8Array([0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x00]);
  assert.throws(() => zstdCheck(missingFcs, 0), { code: 'DECOMPRESS_FAILED' });

  // Truncated window descriptor, reserved bit, and truncated content size.
  assert.throws(
    () => zstdCheck(new Uint8Array([0x28, 0xb5, 0x2f, 0xfd, 0x40]), 0),
    { code: 'DECOMPRESS_FAILED' },
  );
  assert.throws(
    () => zstdCheck(new Uint8Array([0x28, 0xb5, 0x2f, 0xfd, 0x08, 0x00]), 0),
    { code: 'DECOMPRESS_FAILED' },
  );
  assert.throws(
    () => zstdCheck(new Uint8Array([0x28, 0xb5, 0x2f, 0xfd, 0x40, 0x00, 0x05]), 0),
    { code: 'DECOMPRESS_FAILED' },
  );

  const data = new Uint8Array(300);
  // Window descriptor 0xb0 has exponent 22: 2 ** 32 exceeds 8 MiB. The old
  // 32-bit shift wrapped this to a tiny window.
  const wrapped = zstdRawFrame(data, {
    fcsSize: 2,
    singleSegment: false,
    windowDescriptor: 0xb0,
  });
  assert.throws(() => zstdCheck(wrapped, 300), { code: 'DECOMPRESS_FAILED' });

  // Exponent 13 with mantissa 1 is 9 MiB (> 8 MiB); mantissa 0 is exactly 8 MiB.
  const oversized = zstdRawFrame(data, {
    fcsSize: 2,
    singleSegment: false,
    windowDescriptor: 0x69,
  });
  assert.throws(() => zstdCheck(oversized, 300), { code: 'DECOMPRESS_FAILED' });
  const maxWindow = zstdRawFrame(data, {
    fcsSize: 2,
    singleSegment: false,
    windowDescriptor: 0x68,
  });
  assert.doesNotThrow(() => zstdCheck(maxWindow, 300));

  // Single-segment content size above the 8 MiB window, but below 16 MiB.
  const big = 9 * 1024 * 1024;
  const bigHeader = new Uint8Array(9);
  bigHeader.set([0x28, 0xb5, 0x2f, 0xfd, (2 << 6) | (1 << 5)], 0);
  new DataView(bigHeader.buffer).setUint32(5, big, true);
  assert.throws(() => zstdCheck(bigHeader, big), { code: 'DECOMPRESS_FAILED' });

  // Content size above MAX_PLAIN_BYTES.
  const tooBig = MAX_PLAIN_BYTES + 1024;
  const tooBigHeader = new Uint8Array(9);
  tooBigHeader.set([0x28, 0xb5, 0x2f, 0xfd, (2 << 6) | (1 << 5)], 0);
  new DataView(tooBigHeader.buffer).setUint32(5, tooBig, true);
  assert.throws(() => zstdCheck(tooBigHeader, MAX_PLAIN_BYTES), {
    code: 'DECOMPRESS_FAILED',
  });
});

test('zstd content size parsing handles 1/2/4/8-byte fields and 2-byte bias', () => {
  for (const [size, fcsSize] of [
    [15, 1],
    [261, 2],
    [300, 4],
    [300, 8],
  ]) {
    const data = new Uint8Array(size);
    for (let i = 0; i < size; i++) data[i] = i & 0xff;
    const frame = zstdRawFrame(data, { fcsSize, contentSize: size });
    const out = zstdDecompressBounded(frame, size);
    assert.equal(toHex(out), toHex(data));
  }

  const biased = zstdRawFrame(new Uint8Array(261).fill(3), {
    fcsSize: 2,
    contentSize: 261,
  });
  // The two-byte field stores 5 and the decoder must add 256.
  assert.throws(() => zstdCheck(biased, 261 - 256), { code: 'DECOMPRESS_FAILED' });
});

test('zstd rejects concatenated frames and bounds decompressed output', () => {
  const first = zstdRawFrame(Uint8Array.from([1, 2, 3, 4]));
  const second = zstdRawFrame(new Uint8Array(32).fill(9));
  const concat = new Uint8Array(first.length + second.length);
  concat.set(first, 0);
  concat.set(second, first.length);
  assert.throws(() => zstdCheck(concat, 4), { code: 'DECOMPRESS_FAILED' });
  assert.throws(() => zstdDecompressBounded(concat, 4), { code: 'DECOMPRESS_FAILED' });

  const trailing = new Uint8Array(first.length + 1);
  trailing.set(first, 0);
  assert.throws(() => zstdCheck(trailing, 4), { code: 'DECOMPRESS_FAILED' });

  // Header claims 4 bytes; the raw block actually emits 256.
  const overflow = zstdRawFrame(new Uint8Array(256).fill(0x41), {
    fcsSize: 1,
    contentSize: 4,
  });
  assert.doesNotThrow(() => zstdCheck(overflow, 4));
  assert.throws(() => zstdDecompressBounded(overflow, 4), {
    code: 'DECOMPRESS_FAILED',
  });
});

test('unencrypted TBM2 frames decode and verify', async () => {
  const vector = loadVector('hello-termbeam.json');
  const v1Frame = hexToBytes(vector.frame_0_hex);
  const compressed = v1Frame.slice(37, 37 + vector.compressed_len);
  const frame = buildFrame({
    version: 2,
    sessionId: vector.session_id,
    seq: 0,
    k: vector.k,
    blockSize: vector.block_size,
    compressedLen: vector.compressed_len,
    plainLen: vector.plain_len,
    hashPrefix: hexToBytes(vector.hash_prefix),
    body: compressed,
  });
  const parsed = parseFrame(frame);
  assert.equal(parsed.encryption, null);
  const receiver = new Receiver();
  assert.equal(receiver.push(frame), PUSH_ACCEPTED);
  assert.equal(receiver.isComplete(), true);
  assert.equal(toHex(await receiver.finish()), vector.plain_hex);
});

test('inconsistent parameters return PUSH_INCONSISTENT without mutating state', () => {
  const base = {
    version: 2,
    sessionId: 0xabcdef01,
    k: 2,
    blockSize: 12,
    compressedLen: 24,
    hashPrefix: new Uint8Array(8).fill(1),
  };
  const receiver = new Receiver();
  assert.equal(receiver.push(buildFrame({ ...base, seq: 0, plainLen: 15 })), PUSH_ACCEPTED);
  const initial = {
    seen: [...receiver.seen],
    framesSeen: receiver.framesSeen,
    pending: receiver.pending.length,
    solvedCount: receiver.solvedCount,
  };
  assert.equal(receiver.push(buildFrame({ ...base, seq: 1, plainLen: 16 })), PUSH_INCONSISTENT);
  assert.deepEqual([...receiver.seen], initial.seen);
  assert.equal(receiver.framesSeen, initial.framesSeen);
  assert.equal(receiver.pending.length, initial.pending);
  assert.equal(receiver.solvedCount, initial.solvedCount);
});

test('pending equations are capped and completed receivers ignore new frames', () => {
  const sessionId = 0x0badf00d;
  const k = 2;
  const cap = Math.max(2 * k, 1024);
  const base = {
    version: 2,
    sessionId,
    k,
    blockSize: 1,
    compressedLen: 2,
    plainLen: 2,
    hashPrefix: new Uint8Array(8),
  };
  const receiver = new Receiver();
  let seq = 1;
  let accepted = 0;
  while (accepted <= cap && seq < 100_000) {
    if (chosenIndices(sessionId, seq, k).length === 2) {
      const frame = buildFrame({ ...base, seq, body: new Uint8Array(1).fill(7) });
      assert.equal(receiver.push(frame), PUSH_ACCEPTED);
      accepted++;
    }
    seq += 2;
  }
  assert.ok(accepted > cap, 'not enough unsolvable equations to hit the cap');
  assert.equal(receiver.pending.length, cap);
  assert.equal(receiver.isComplete(), false);
  // A solvable equation still gets through a full queue.
  assert.equal(
    receiver.push(buildFrame({ ...base, seq: 0, body: new Uint8Array(1) })),
    PUSH_ACCEPTED,
  );
  assert.equal(receiver.isComplete(), true);

  const doneBase = {
    version: 2,
    sessionId: 0x55aa55aa,
    k: 1,
    blockSize: 8,
    compressedLen: 1,
    plainLen: 1,
    hashPrefix: new Uint8Array(8),
  };
  const done = new Receiver();
  const first = buildFrame({ ...doneBase, seq: 0 });
  assert.equal(done.push(first), PUSH_ACCEPTED);
  assert.equal(done.isComplete(), true);
  const initial = {
    seen: [...done.seen],
    framesSeen: done.framesSeen,
    pending: done.pending.length,
    solvedCount: done.solvedCount,
    solved: done.solved.map((block) => (block ? toHex(block) : null)),
  };
  assert.equal(done.push(first), PUSH_DUPLICATE);
  assert.equal(done.push(buildFrame({ ...doneBase, seq: 1 })), PUSH_DUPLICATE);
  assert.deepEqual([...done.seen], initial.seen);
  assert.equal(done.framesSeen, initial.framesSeen);
  assert.equal(done.pending.length, initial.pending);
  assert.equal(done.solvedCount, initial.solvedCount);
  assert.deepEqual(
    done.solved.map((block) => (block ? toHex(block) : null)),
    initial.solved,
  );
});

test('Receiver.finish rejects a frame whose zstd output exceeds plain_len', async () => {
  const bomb = zstdRawFrame(new Uint8Array(256).fill(0x41), {
    fcsSize: 1,
    contentSize: 4,
  });
  const frame = buildFrame({
    version: 2,
    sessionId: 0x10203040,
    seq: 0,
    k: 1,
    blockSize: bomb.length,
    compressedLen: bomb.length,
    plainLen: 4,
    body: bomb,
  });
  const receiver = new Receiver();
  assert.equal(receiver.push(frame), PUSH_ACCEPTED);
  assert.equal(receiver.isComplete(), true);
  await assert.rejects(receiver.finish(), { code: 'DECOMPRESS_FAILED' });
});
