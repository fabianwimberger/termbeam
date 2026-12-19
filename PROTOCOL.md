# termbeam protocol v1/v2

One-way optical transfer from a terminal to a browser receiver. The sender
compresses a byte stream, optionally encrypts it with a passphrase, wraps it in
fountain-coded frames, and renders every frame as a 2D matrix symbol. The
receiver scans symbols, reassembles the frames, decrypts if needed,
decompresses and verifies the result. There is no back-channel.

All multi-byte integers are **big-endian**. All arithmetic on PRNG values is
**unsigned**.

## Pipeline

```
plain bytes
  -> zstd compress (single zstd frame, content size present)
  -> if encrypted: PBKDF2-HMAC-SHA256 key + AES-256-GCM (ciphertext || 16-byte tag)
  -> split into k source blocks of block_size bytes (last block zero-padded)
  -> frame seq (systematic or LT-coded)
  -> frame payload = header (37 or 69 bytes) + block_size-byte body
  -> 2D symbol (Aztec default, QR optional) in byte mode
  -> terminal rendering (half-block cells or 2x module scale)
```

- `plain_len` is the input byte length.
- `compressed_len` is the zstd frame length before encryption.
- Stored payload length is `compressed_len` for unencrypted frames and
  `compressed_len + 16` for encrypted frames (the 16-byte GCM tag is appended
  to the ciphertext).
- `block_size >= 1`, `k >= 1`, `k <= 65535`.
- `k = ceil(stored_len / block_size)`.
- Source block `i` (0-based) is `stored[i * block_size .. (i+1) * block_size]`,
  with bytes past `stored_len` set to `0x00`.
- The frame payload length is exactly `header_len + block_size` bytes:
  `header_len = 37` for unencrypted frames, `69` for encrypted frames.
- The whole frame payload is encoded as raw bytes in the symbol. Do not encode
  it as text or JSON.

## Version and flags

| magic | version | flags | header_len | meaning |
|---|---|---|---|---|
| `TBM1` | v1 legacy | `0x01` only | 37 | zstd compressed, unencrypted |
| `TBM2` | v2 | `0x01` | 37 | zstd compressed, unencrypted |
| `TBM2` | v2 | `0x03` | 69 | zstd compressed, encrypted |

`FLAG_ZSTD = 0x01` is required in every frame. `FLAG_ENCRYPTED = 0x02` is only
defined for v2. Other flag bits are reserved and must be zero; unknown values
are rejected.

## Header (37-byte base)

| offset | size | field | notes |
|---|---|---|---|
| 0 | 4 | magic | ASCII `TBM1` or `TBM2` |
| 4 | 1 | flags | see above |
| 5 | 4 | session_id | random non-zero u32 chosen by sender, same for every frame |
| 9 | 4 | seq | frame sequence number, starts at 0, increments by 1 per sent frame |
| 13 | 2 | k | number of source blocks |
| 15 | 2 | block_size | bytes per source block |
| 17 | 4 | compressed_len | byte length of the zstd frame (before encryption) |
| 21 | 4 | plain_len | byte length before compression (after decryption) |
| 25 | 8 | hash_prefix | unencrypted: first 8 bytes of `SHA-256(plain)`; encrypted: first 8 bytes of `SHA-256(ciphertext || tag)` |
| 33 | ... | extension | CRC-32 for unencrypted; encryption metadata for encrypted |
| header_len-4 | 4 | crc32 | CRC-32 of header bytes `[0..header_len-4]` followed by body bytes |
| header_len | block_size | body | systematic block or LT-coded block |

`session_id` must be non-zero in all versions. Use a random u32 from the OS and
redraw if zero.

### Encrypted v2 extension (bytes 33..65)

| offset | size | field | notes |
|---|---|---|---|
| 33 | 4 | kdf_iterations | PBKDF2-HMAC-SHA256 iteration count, `100000..=2000000` |
| 37 | 16 | salt | per-transfer random PBKDF2 salt |
| 53 | 12 | nonce | per-transfer random AES-GCM nonce |
| 65 | 4 | crc32 | CRC-32 of header bytes `[0..65]` followed by body bytes |
| 69 | block_size | body | first ciphertext block or LT-coded ciphertext block |

The sender defaults to `600000` iterations and draws fresh salt and nonce bytes
from the OS for every transfer. The receiver rejects iteration counts outside
the range above.

### crc32

CRC-32/ISO-HDLC (the zlib/Java `CRC32` variant): reflected polynomial
`0xEDB88320`, init `0xFFFFFFFF`, refin = refout = true, xorout `0xFFFFFFFF`.
The value is computed over the concatenation of:

1. header bytes `0..header_len-4`, then
2. body bytes `header_len..header_len+block_size`.

It is stored big-endian at offset `header_len-4` (33 for 37-byte headers, 65
for 69-byte headers).

## Encryption (v2)

Encryption is applied once to the whole compressed payload before it is split
into source blocks:

- Passphrase bytes are the UTF-8 encoding of the passphrase. Empty passphrases
  are rejected by the sender.
- `key = PBKDF2-HMAC-SHA256(passphrase, salt, kdf_iterations, 32 bytes)`.
- Cipher is AES-256-GCM with the 12-byte nonce and a 16-byte authentication tag.
  The stored ciphertext is `ciphertext || tag` (the conventional AEAD output).
- Both salt and nonce are fresh random bytes for every transfer; the key is
  unique per transfer and nonce reuse across messages is avoided.
- The associated data binds the transfer parameters and KDF metadata:

```
AAD = "TBM2"                           (4 bytes)
   || 0x03                             (1 byte: zstd | encrypted)
   || session_id                       (u32 big-endian)
   || k                                (u16 big-endian)
   || block_size                       (u16 big-endian)
   || compressed_len                   (u32 big-endian)
   || plain_len                        (u32 big-endian)
   || kdf_iterations                   (u32 big-endian)
   || salt                             (16 bytes)
   || nonce                            (12 bytes)
```

`seq`, CRC-32 and `hash_prefix` are not in the AAD: the ciphertext is
encrypted once, while each frame has a different `seq`/CRC, and `hash_prefix`
is verified directly against the stored ciphertext before decryption.

The header's `hash_prefix` for encrypted frames is the first 8 bytes of
`SHA-256(stored_payload)`, where `stored_payload` is `ciphertext || tag`. This
is checked before decrypting; the GCM tag and AAD then authenticate the
ciphertext and header metadata. After decryption the receiver requires the
resulting zstd frame to decompress to exactly `plain_len` bytes. There is no
extra plaintext hash on the wire for encrypted frames, so the header does not
leak a hash of the log content.

## Frames

Frames alternate between systematic repeats and fountain frames, independently
of `seq` starting value:

- If `seq` is **even** (`seq & 1 == 0`): **systematic frame**. Body = source
  block `(seq / 2) % k`. This walks through all source blocks round-robin, so
  even a receiver that joins late or missed earlier frames gets every block
  eventually without relying on fountain decoding alone.
- If `seq` is **odd** (`seq & 1 == 1`): **LT fountain frame**. Body = XOR of
  one or more source blocks. The subset is a deterministic function of
  `session_id`, `seq` and `k` (see below). Every source block in the subset is
  included exactly once.

Frames may be lost, repeated or received out of order. The sender emits `seq`
in increasing order `0, 1, 2, ...` as long as it runs; skipping some `seq`
values (for example when the terminal or relay cannot keep up) is allowed
because the receiver only cares about unique frames. Skipping is safe: an odd
`seq` is always a fountain frame regardless of whether earlier frames were
sent.

## Fountain code (systematic LT)

Every even `seq` is a raw source-block repeat; every odd `seq` is an XOR
combination chosen with SplitMix64.

### SplitMix64

State is a u64. One call:

```
state = state + 0x9E3779B97F4A7C15            (wrapping u64 add)
z = state
z = (z XOR (z >> 30)) * 0xBF58476D1CE4E5B9    (wrapping u64 multiply)
z = (z XOR (z >> 27)) * 0x94D049BB133111EB    (wrapping u64 multiply)
return z XOR (z >> 31)
```

`>>` is a logical (unsigned) right shift. The PRNG is only used for odd
`seq`. For a fountain frame:

```
state = (session_id as u64) << 32 | (seq as u64)
x = 1 + (next(state) % k)                     (unsigned modulo, x in 1..=k)
degree = ceil(k / x) = (k + x - 1) / x        (integer division)
chosen = []
while chosen.len() < degree:
    idx = next(state) % k                     (unsigned modulo, idx in 0..k-1)
    if idx not in chosen:
        chosen.push(idx)
body = XOR of source blocks chosen[i] for all i
```

`chosen` is the receiver's equation for that frame: the XOR of the listed
source blocks equals the body. Examples of the degree distribution for `k=100`:
`x=100` gives degree 1 (1%), `x=51..99` gives degree 2 (~49%), and so on; this
is the ideal soliton approximation using integer arithmetic. There is no
floating point in the protocol.

### Decoding

The receiver keeps one equation per unique accepted frame and solves by
peeling: an even `seq` frame is the equation `{(seq/2) % k} = body`. An odd
`seq` frame gives `{chosen...} = body`. XOR already-solved blocks out of
pending equations, solve any equation with one remaining unknown, and repeat.
Store solved blocks by index. Duplicate `seq` frames are ignored. If no
equation has one unknown, the receiver simply waits for more frames.

When all `k` source blocks are solved, concatenate them in index order and
truncate to `stored_len`:

- Unencrypted: decompress the zstd frame, require the decompressed length to
  equal `plain_len`, then compare `SHA-256(plain)[0..8]` with `hash_prefix`.
- Encrypted: require `SHA-256(stored)[0..8] == hash_prefix`, derive the key,
  decrypt and verify the GCM tag + AAD, then decompress the zstd frame and
  require the decompressed length to equal `plain_len`.

Only then is the transfer complete.

## Parameters

- `MAX_PLAIN_BYTES` is 16 MiB (`16777216`). Sender and receiver reject a
  `plain_len` above this to bound memory and decompression.
- `compressed_len` must be non-zero and at most `MAX_COMPRESSED_BYTES`
  (`MAX_PLAIN_BYTES + 65536 = 16842752`). Receivers also require `k` to equal
  `ceil(stored_len / block_size)` exactly, so allocation is bounded by
  `stored_len + block_size`.
- Receivers ignore frames that arrive after completion (returning `Duplicate`)
  and cap pending unsolved equations at `max(2 * k, 1024)`, dropping new
  equations with more than one unknown past the cap instead of growing memory.
  An equation with one unknown is always accepted, so a full queue can drain.
- Senders cap input at 16 MiB. For typical text logs use far less.
- KDF iterations are bounded to `100000..=2000000`; the sender default is
  `600000`.
- Error detection per frame: `crc32`. Unencrypted end-to-end integrity:
  64-bit `hash_prefix` plus zstd frame consistency. Encrypted transfers are
  authenticated by AES-256-GCM with header metadata in the AAD.
- Without a passphrase (v1/v2 unencrypted frames), the optical channel is
  visible to anyone watching the screen. With encryption, observers see only
  ciphertext and transfer metadata.

## Symbology layer

- Frame payload bytes are encoded in byte/binary mode (no ECI designator,
  default ISO-8859-1 byte interpretation). Receivers use the raw decoded bytes,
  not a re-encoded string.
- Aztec (default): binary encoding with minimal error correction around 10-23%
  is sufficient because whole missed frames are cheap. No quiet zone required.
- QR (optional): byte mode, level L or M; 4-module quiet zone required.
- Symbol size is chosen by the CLI from the terminal grid, with header bytes
  included in the symbol capacity: `block_size = symbol_byte_capacity -
  header_len` (37 or 69). For Aztec the capacity for a given layer count and
  ECC percentage is taken from the encoder (`rxing`); for QR use the standard
  version/EC table through the `qrcode` crate. `block_size` must be at least 1
  and at most `65535`.

## Test vectors

See `vectors/` for deterministic byte vectors produced by the Rust core tests
and used by the integration, decoder and browser receiver tests. The
`hello-termbeam.json` vector is v1 unencrypted; `hello-termbeam-encrypted.json`
and `fountain-termbeam-encrypted.json` are v2 encrypted vectors with fixed salt,
nonce and iteration count.
