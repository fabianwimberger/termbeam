# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-20

### Added

- Terminal sender `termbeam` that renders files or stdin as animated Aztec or
  QR symbols, with terminal-aware sizing, half-block and ASCII renderers.
- One-way fountain-coded protocol v1 (`TBM1`) and v2 (`TBM2`) with CRC-32 frame
  checks, SHA-256 prefix verification and zstd compression, specified in
  `PROTOCOL.md`.
- Encrypted v2 transfers using AES-256-GCM with PBKDF2-HMAC-SHA256 key
  derivation and transfer metadata bound as associated data.
- Static browser receiver under `web/` with vendored `zxing-wasm` and `fzstd`,
  live camera and photo input, local decryption and download or copy actions.
- PC decoder `termbeam-decode` for image files, watched screenshot files and
  raw RGB24 frames.
- Debian/Ubuntu package build script with debconf passphrase setup and
  `/etc/termbeam/termbeam.conf` configuration.
- Deterministic protocol test vectors and cross-language tests.
- Documentation covering usage, terminal behavior, security and the wire
  protocol.
- Documentation index and guides for architecture, testing, releasing and
  frequently asked questions.

### Security

- Enforced frame parser bounds: non-zero `compressed_len` limited to 16 MiB
  plus 64 KiB framing headroom, exact `k = ceil(stored_len / block_size)`
  validation, a cap on pending receiver equations, and no receiver state
  changes after completion.
- Hardened browser receiver zstd decompression against malformed, truncated and
  oversized frames.
- Changed packaged `/etc/termbeam/termbeam.conf` to `root:termbeam` mode
  `0640`, created only when a passphrase is configured and stored as an escaped
  quoted password, with shared access controlled by the `termbeam` system
  group; passphrases containing newlines or carriage returns are rejected.
- Zeroized passphrase buffers after use.

### Fixed

- A receiver whose queue of unsolved equations was full no longer drops
  solvable frames, which could keep a large transfer from ever completing.
- Added the Apache-2.0 notice for zxing-cpp and the licenses of the crates
  linked into the packaged binaries.
- `dpkg-reconfigure termbeam` now updates the password line while preserving
  other config lines, and an empty answer clears the stored password and
  removes the file when only comments or blank lines remain; normal and direct
  `dpkg -i` upgrades preserve an existing stored password unless a new one is
  configured; purge removes the config file, purges debconf data and removes
  an empty `termbeam` group.
- `termbeam-decode` now writes output atomically through a same-directory
  mode-`0600` temporary file, handles `--repeat` correctly, and interrupts
  sleeps and blocked raw stdin reads promptly on Ctrl-C or timeout. `--timeout`
  applies to `--watch`, `--repeat` and `--raw` but not one-shot image runs.
- Fixed CLI config parsing for quoted and escaped values with errors on
  malformed quotes or escapes, and corrected documentation for encrypted
  `--symbol` sizing, debconf preseed lines (four `owner question type value`
  fields with type `password`), HTTPS/WebCrypto requirements and config
  precedence.

### Changed

- Config lookup now checks `~/.config/termbeam/termbeam.conf` before the system
  config (overridable with `TERMBEAM_SYSTEM_CONFIG`, default
  `/etc/termbeam/termbeam.conf`), so a user config overrides the system config;
  unreadable configs still fail closed with a `--no-encrypt` hint.
- Updated package maintainer contact metadata to
  `fabian.wimberger@proton.me`.
- Updated documentation and tests for parser limits, receiver bounds,
  encrypted vectors, web zstd edge cases, CLI config behavior, decoder atomic
  writes, blocked raw stdin timeout/interruption, direct-upgrade password
  preservation and packaging checks (`scripts/test-deb-packaging.sh`).
- The Debian package build now declares a `passwd` dependency and public
  `Homepage` metadata and verifies required GLIBC symbol versions against the
  2.35 baseline.
