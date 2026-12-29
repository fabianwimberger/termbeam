---
icon: lucide/flask-conical
---

# Testing

All tests run headless; no phone, camera or GUI window is needed.

## Commands

```bash
cargo test --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
node --test web/tests/*.test.mjs
scripts/build-deb.sh
scripts/test-deb-packaging.sh
```

Run a single crate with `cargo test -p termbeam-core`,
`cargo test -p termbeam`, `cargo test -p termbeam-decode` or
`cargo test -p termbeam-integration-tests`. The web tests can also be run with
`cd web && npm test`.

## Rust test suites

| Suite | What it covers |
|---|---|
| `crates/cli/src/config.rs` | Config parsing and quoting/escape errors, password files, user-over-system password precedence (system config not read), system fallback when the user config has no password, `TERMBEAM_SYSTEM_CONFIG` override and fail-closed unreadable configs |
| `crates/cli/src/tests.rs` | Option parsing, Aztec/QR size and capacity checks, symbol encoding round trips, render geometry and renderer resolution, terminal sequences, frame scheduling and input limits |
| `crates/cli/tests/cli.rs` | `termbeam --help`, `--version`, `--info`, bad flags, terminal-size errors, non-TTY streaming failure before prompting, config precedence/quoting and password file behavior |
| `crates/core/tests/core.rs` | Frame layout, CRC checks, parser bounds (`compressed_len`, exact `k`), payload limits, receiver pending cap (`max(2 * k, 1024)`) and completed-state handling, loss/reorder/duplicate handling, binary round trips, encryption, wrong passwords and tamper rejection |
| `crates/core/tests/vectors.rs` | Committed golden vectors in `vectors/` match the current implementation, including decryption and verification of encrypted v2 vectors |
| `crates/decode/src/main.rs` | Decoder unit tests for interruptible sleeps and blocked raw stdin reads (Ctrl-C and timeout) and atomic output writes (same-directory temp file, mode `0600`, cleanup on failure) |
| `crates/decode/tests/roundtrip.rs` | PNG/JPEG and raw RGB24 decoding, Aztec/QR text and binary payloads, encrypted images |
| `crates/decode/tests/cli.rs` | One-shot, `--repeat`, `--raw`, `--watch`, output handling, timeouts (including blocked raw stdin timeout/interruption) and password files |
| `crates/decode/tests/screen_capture.rs` | Real terminal-rendered frames rasterized into screenshot-like PNGs with border and title bar, decoded through the library and CLI, including a watched file overwrite |
| `crates/integration/tests/autosize.rs` | Auto sizing against terminal geometry and symbol size limits |
| `crates/integration/tests/core_e2e.rs` | End-to-end sender/receiver flows across drops, reordering, late joins, encryption and verification failures |
| `crates/integration/tests/symbol_roundtrip.rs` | Encode symbols with the CLI crate and decode them with `rxing` for Aztec and QR |
| `web/tests/protocol.test.mjs` | JavaScript frame parsing, kdf/decryption, fountain recovery, session and corruption rejection, encrypted vectors and zstd edge cases against the shared vectors |
| `scripts/test-deb-packaging.sh` | Shell syntax and Debian postinst/config/postrm behavior: empty install leaves no config, escaped quoted config is `root:termbeam` mode `0640`, newline rejection, reconfigure preserving/clearing lines, direct `dpkg -i` upgrade password preservation, purge cleanup and empty-group handling |

## Test vectors

`vectors/` contains deterministic inputs for protocol v1 and v2, including an
encrypted multi-block fountain case. `vectors/README.md` documents every field.
Rust and JavaScript tests verify the encrypted vectors with the committed salt,
nonce and iteration count. After changing protocol code or vectors, run:

```bash
cargo run -p termbeam-core --example generate-vectors
```

Then run both `cargo test --workspace` and the web tests, since the vectors are
shared across Rust and JavaScript implementations.

## Adding tests

- Protocol change: add or update a vector and cover it in both
  `crates/core/tests/` and `web/tests/protocol.test.mjs`.
- CLI flag or message change: add a parser test in `crates/cli/src/tests.rs` and
  a CLI test in `crates/cli/tests/cli.rs`.
- Decoder change: cover image and raw input paths in
  `crates/decode/tests/roundtrip.rs`; use `screen_capture.rs` for terminal
  rendering regressions and the tests in `crates/decode/src/main.rs` and
  `crates/decode/tests/cli.rs` for atomic output writes, interruptible sleeps,
  and blocked raw stdin timeout/interruption.
- Symbol or renderer change: test both Aztec and QR and check exact
  fit/capacity errors.
- Packaging change: run `scripts/test-deb-packaging.sh` and
  `scripts/build-deb.sh`; verify a fresh install without a passphrase creates no
  config, a configured passphrase writes `/etc/termbeam/termbeam.conf` as
  `root:termbeam` mode `0640`, direct `dpkg -i` upgrades preserve an existing
  password, `dpkg-reconfigure termbeam` preserves other lines and clears the
  password on an empty answer, and purge removes config, debconf template data
  and an empty `termbeam` group.

## Continuous integration

`.github/workflows/ci.yml` runs formatting, clippy, workspace tests, browser
receiver tests, release builds and the Debian package build on pushes to `main`
and on pull requests.
