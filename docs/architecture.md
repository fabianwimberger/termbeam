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

The path of a transfer is described in [How it works](how-it-works.md).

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
- CLI option changes require updates to `args.rs`, `--help` tests, the tables in
  [configuration.md](configuration.md) and the decoder CLI where relevant.
- Browser changes should keep the page free of network calls and keep the
  vendored libraries local.
