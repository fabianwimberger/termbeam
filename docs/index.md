---
icon: lucide/house
---

# termbeam

One-way file transfer from a terminal to a phone or desktop browser over
animated 2D barcodes.

## Background

Getting a log file off a remote host or an air-gapped machine usually needs a
network path, a shared clipboard or a USB stick. termbeam draws the file as an
animated Aztec or QR code in the terminal, and a browser camera reads it off the
screen. The host and the phone need no network connection to each other.

| Desktop | Mobile |
|---------|--------|
| <img src="assets/screenshot-desktop.png" alt="Browser receiver on a desktop while scanning" width="620"> | <img src="assets/screenshot-mobile.png" alt="Browser receiver on a phone with the received log" width="220"> |

## Features

- **One-way channel** — the sender only writes to its terminal: no sockets, no subprocesses, no handshake
- **Survives lost frames** — fountain coding means the camera can join at any point and miss frames
- **No app** — the receiver is a static page without a backend, and all decoding happens in the browser
- **Optional encryption** — AES-256-GCM with a PBKDF2 key from a passphrase
- **Verified output** — CRC-32 per frame, then a SHA-256 prefix or GCM tag over the whole transfer
- **Fits the terminal** — the code is sized to the window, with an ASCII renderer for limited terminals
- **PC decoder** — `termbeam-decode` reads screenshots or raw video frames when there is no phone
- **Debian package** — a `.deb` that can set up a shared passphrase during install

## Quick start

Build the sender (Rust 1.88 or newer) and start a transfer:

```bash
git clone https://github.com/fabianwimberger/termbeam.git
cd termbeam
cargo build --release
./target/release/termbeam log.txt             # send a file
cat log.txt | ./target/release/termbeam -     # or read from stdin
./target/release/termbeam --encrypt log.txt   # ask for a passphrase first
```

Open the hosted receiver at <https://fabianwimberger.github.io/termbeam/> and
tap **Start camera**. See [Guide](guide.md) for building, the transfer steps,
the PC decoder and the Debian package.

## Documentation

- [Guide](guide.md) — architecture overview, building, a transfer step by step, PC decoder and limitations
- [Configuration](configuration.md) — sender flags and passphrase config files
- [Terminal compatibility](terminal.md) — supported terminals, auto sizing, relays and troubleshooting
- [Security and threat model](security.md) — what encryption protects, limits and read-only sender claims
- [FAQ](faq.md) — common questions about security, limits and hosting
- [Architecture](architecture.md) — crate layout, modules and data flow
- [Testing](testing.md) — test suites, headless decoder tests, packaging checks and vectors
- [Releasing](releasing.md) — versioning, release checklist and package build
- [Contributing](project/contributing.md) — development setup and pull request process
- [Licenses](project/licenses.md) — third-party components
- [Protocol specification](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md) — v1/v2 wire format, encryption, fountain code and symbols
- [Security policy](https://github.com/fabianwimberger/termbeam/blob/main/SECURITY.md) — supported versions and private vulnerability reporting
