# termbeam

[![CI](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml/badge.svg)](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

Sends a file from a terminal to a phone or desktop browser as an animated barcode, for hosts you cannot copy from over a network.

**[Documentation](https://fabianwimberger.github.io/termbeam/docs/)** · [Open the receiver](https://fabianwimberger.github.io/termbeam/) · [Releases](https://github.com/fabianwimberger/termbeam/releases)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/demo-dark.gif">
  <img src="assets/demo-light.gif" width="100%" alt="termbeam draws server.log as an animated Aztec code in a terminal. The receiver page scans it, counts the solved blocks and shows the recovered text">
</picture>

*The receiver reads the terminal next to it through a simulated camera.*

> [!WARNING]
> Without a passphrase, anyone who sees or records the screen can read the file. Use `--encrypt` for sensitive data.

## Quick Start

Build the sender (Rust 1.88 or newer) and start a transfer:

```bash
git clone https://github.com/fabianwimberger/termbeam.git
cd termbeam
cargo build --release
./target/release/termbeam log.txt             # send a file
cat log.txt | ./target/release/termbeam -     # or read from stdin
./target/release/termbeam --encrypt log.txt   # ask for a passphrase first
```

Open the [receiver](https://fabianwimberger.github.io/termbeam/) and tap **Start camera**. [Installation](https://fabianwimberger.github.io/termbeam/docs/install/) also covers the Debian package, release downloads and running the receiver locally.

## How It Works

```mermaid
flowchart LR
  F([File]):::ext --> S
  S[Sender<br/>compress, encrypt, frame] --> T
  T[Terminal<br/>animated code] --> R
  R[Camera and browser<br/>solve and verify] --> O([File]):::out
  classDef default fill:#868d8614,stroke:#868d86
  classDef ext stroke:#868d86,stroke-dasharray:4 3
  classDef out fill:#3f8fd666,stroke:#3f8fd6
```

Frames repeat in a loop and some carry mixes of blocks, so the camera may start late and miss some. Encryption is used only with a passphrase. The wire format is in [PROTOCOL.md](PROTOCOL.md).

## License

[MIT](LICENSE). Third-party components are listed under [Licenses](https://fabianwimberger.github.io/termbeam/docs/project/licenses/) and in [packaging/deb/copyright](packaging/deb/copyright).
