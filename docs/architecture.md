---
icon: lucide/network
---

# Architecture

termbeam is split into a shared Rust protocol library, a terminal sender, a PC
decoder and a static browser receiver. The sender and receivers share only the
wire format in [PROTOCOL.md](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md).

## Components

```
termbeam-core        Rust library: compression, encryption, block splitting,
                     frames, fountain encoder/decoder and receiver
termbeam             Rust CLI: options, config and passphrase loading, symbol
                     encoding, terminal sizing and rendering, frame loop
termbeam-decode      Rust library and CLI: decode Aztec/QR symbols from images,
                     watched screenshot files or raw RGB24 frames
web/                 Static browser receiver: camera/photo scanning, frame
                     parsing, fountain decoder, WebCrypto decryption, zstd
packaging/deb/       Debian/Ubuntu package scripts and debconf template
vectors/             Deterministic protocol vectors shared by tests
```

`crates/integration` holds cross-crate tests and is not part of the shipped
binaries.

## Module map

| Path | Responsibility |
|---|---|
| `crates/core/src/lib.rs` | `Sender`, `Frame`, `parse_frame`, `Receiver`, protocol constants and errors |
| `crates/core/src/crypto.rs` | PBKDF2 key derivation, AES-256-GCM encryption/decryption and encryption metadata |
| `crates/core/src/fountain.rs` | SplitMix64 and LT fountain frame selection |
| `crates/cli/src/main.rs` | CLI entry point, terminal setup, frame loop and `--info` output |
| `crates/cli/src/args.rs` | Hand-written option parser and defaults |
| `crates/cli/src/config.rs` | Config parsing (quoting/escapes), user config before system, `TERMBEAM_SYSTEM_CONFIG` override, password files and `/dev/tty` prompt |
| `crates/cli/src/symbol.rs` | Aztec/QR size lists, exact capacities, symbol encoding, fit checks and auto sizing |
| `crates/cli/src/render.rs` | Half-block and ASCII rendering, UTF-8/terminal detection and terminal sequences |
| `crates/cli/src/runtime.rs` | Input reading with the 16 MiB limit, random session id and frame scheduling |
| `crates/cli/src/lib.rs` | Public library API used by integration and decoder tests |
| `crates/decode/src/lib.rs` | Image and RGB24 symbol decoding with `rxing` |
| `crates/decode/src/main.rs` | Decoder CLI: one-shot images, `--watch`, `--raw`, `--repeat`, atomic output and interruptible waits |
| `web/protocol.js` | JavaScript frame parser, fountain receiver, key derivation, AES-GCM decryption and zstd check |
| `web/app.js` | Camera/photo input, scanning loop, UI state, progress, preview and download/copy |
| `web/vendor/` | Vendored `zxing-wasm` and `fzstd`, served locally |

## Sender flow

1. Read the input file or stdin. Inputs over 16 MiB (`16777216` bytes) are
   rejected.
2. Compress the plain bytes as one zstd frame with the content size present.
3. If a passphrase is configured, derive an AES-256-GCM key with
   PBKDF2-HMAC-SHA256 (600,000 iterations by default, fresh salt and nonce) and
   encrypt the compressed payload once. The 16-byte GCM tag is stored with the
   ciphertext.
4. Split the stored bytes into `k` source blocks of `block_size` bytes. The
   last block is zero-padded.
5. Build frames. Even sequence numbers repeat source block
   `(seq / 2) % k`; odd sequence numbers are XOR combinations chosen by
   SplitMix64 from the session id and sequence number.
6. Choose a symbol size from the terminal grid and the requested symbology,
   encode each frame payload as raw bytes in an Aztec or QR symbol, and render
   it as terminal text.
7. Repeat frames at the selected frame rate until interrupted. The sender opens
   no sockets, starts no subprocesses and keeps no persistent state.

The frame payload is one header (37 bytes unencrypted, 69 bytes encrypted) plus
one block body. `block_size` is derived so that `header + body` fits the symbol
byte capacity exactly.

## Receiver flow

1. The browser scans camera frames or a photo with `zxing-wasm`; the PC decoder
   decodes PNG/JPEG images or raw RGB24 frames with `rxing`. Both accept Aztec
   and QR symbols and pass the raw symbol bytes to the protocol receiver.
2. The frame parser validates the magic, version, flags, header length, field
   bounds, CRC-32 over header prefix and body, a non-zero `compressed_len`
   bounded by 16 MiB plus 64 KiB framing headroom, and exact
   `k = ceil(stored_len / block_size)`.
3. The receiver keeps one equation per unique sequence number for the active
   session and caps pending equations at `max(2 * k, 1024)`; equations with one
   unknown are accepted even when the queue is full. Frames from another
   session, duplicate sequence numbers and inconsistent parameters are handled
   separately; the receiver can join at any frame because the sender loops
   frames.
4. Solved source blocks are peeled from the equation set. Once all `k` blocks
   are solved, the receiver decrypts (if encrypted), decompresses, checks the
   plain length and SHA-256 prefix or GCM tag, and only then reports the payload
   as complete. Once complete, further frames do not change receiver state.
5. Output is written only after verification. The browser previews the result
   and offers download or copy; `termbeam-decode` writes output files atomically
   through a same-directory temporary file (mode `0600` on Unix) or writes to
   stdout.

## Invariants and boundaries

- The channel has no back-channel, handshake or acknowledgement.
- Protocol limits are part of the contract: plain payload at most 16 MiB,
  `compressed_len` non-zero and at most 16 MiB plus 64 KiB framing headroom,
  exact `k = ceil(stored_len / block_size)`, `k <= 65535`,
  `1 <= block_size <= 65535`, KDF iterations in `100000..=2000000`, fps in
  `1..=30`.
- Pending receiver equations are capped at `max(2 * k, 1024)`, and a completed
  receiver ignores further frames without changing state.
- `session_id` is a random non-zero `u32` per sender run.
- Encrypted frames bind the transfer metadata as GCM associated data. The
  header hash prefix is over ciphertext, not plaintext.
- The Rust sender and decoder library APIs are shared by tests and crates. Keep
  their public signatures stable unless the workspace is updated together.
- The browser receiver reimplements the same protocol in JavaScript. Rust and
  web behavior are checked against the same vectors in `vectors/`.

## Changing the protocol or behavior

- Wire format changes require a new protocol version or an explicitly documented
  compatible extension, updates to [PROTOCOL.md](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md), matching
  changes in `crates/core` and `web/protocol.js`, and test vectors.
- Symbol or rendering changes belong in `crates/cli/src/symbol.rs` and
  `render.rs`; keep capacity checks exact and cover both Aztec and QR.
- CLI option changes require updates to `args.rs`, `--help` tests, the README
  flag tables and the decoder CLI where relevant.
- Browser changes should keep the page free of network calls and keep the
  vendored libraries local.
