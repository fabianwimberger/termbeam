# termbeam

[![CI](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml/badge.svg)](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

One-way file transfer from a terminal to a phone or desktop browser over animated 2D barcodes.

## Background

Getting a log file off a remote host or an air-gapped machine usually needs a network path, a shared clipboard or a USB stick. termbeam draws the file as an animated Aztec or QR code in the terminal, and a browser camera reads it off the screen. The host and the phone need no network connection to each other.

<p align="center">
  <img src="assets/demo.gif" width="100%" alt="termbeam sending server.log as an animated Aztec code in a terminal while the browser receiver scans it and shows the recovered file">
  <br><em>An 8 KB log sent in about three seconds, recorded with a simulated camera</em>
</p>

## Features

- **One-way channel** — the sender only writes to its terminal: no sockets, no subprocesses, no handshake
- **Survives lost frames** — fountain coding means the camera can join at any point and miss frames
- **No app** — the receiver is a static page without a backend, and all decoding happens in the browser
- **Optional encryption** — AES-256-GCM with a PBKDF2 key from a passphrase
- **Verified output** — CRC-32 per frame, then a SHA-256 prefix or GCM tag over the whole transfer
- **Fits the terminal** — the code is sized to the window, with an ASCII renderer for limited terminals
- **PC decoder** — `termbeam-decode` reads screenshots or raw video frames when there is no phone
- **Debian package** — a `.deb` that can set up a shared passphrase during install

| Desktop | Mobile |
|---------|--------|
| <img src="assets/screenshot-desktop.png" alt="Browser receiver on a desktop while scanning" width="620"> | <img src="assets/screenshot-mobile.png" alt="Browser receiver on a phone with the received log" width="220"> |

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

Open the hosted receiver at <https://fabianwimberger.github.io/termbeam/> and tap **Start camera**. To run it locally instead:

```bash
python3 -m http.server 8080 --bind 127.0.0.1 -d web   # open http://localhost:8080
```

Browsers allow camera access and WebCrypto only over HTTPS or on `localhost`, so a phone needs [`web/`](web/) on an HTTPS host. Keep the terminal at full size while sending and press Ctrl-C to stop.

Without a phone, decode screenshots on a PC:

```bash
./target/release/termbeam-decode -o log.txt shot-1.png shot-2.png
```

On Debian or Ubuntu, build and install the package:

```bash
scripts/build-deb.sh
sudo apt install ./dist/termbeam_0.1.0_amd64.deb   # asks for an optional passphrase
```

## How It Works

```
file → zstd → [AES-256-GCM] → fountain frames → Aztec/QR in the terminal
                                                          ↓
file ← unzstd ← [decrypt] ← reassemble and verify ← browser camera
```

Even frames repeat the source blocks and odd frames carry XOR combinations of them. The receiver solves for missing blocks and writes the file only after the whole transfer is verified. The wire format is specified in [PROTOCOL.md](PROTOCOL.md).

## Configuration

| Flag | Default | Description |
|------|---------|-------------|
| `--fps` | `12` | Frames per second, `1` to `30` |
| `--symbol` | auto | Symbol size in modules; auto stops at 45 |
| `--symbology` | `aztec` | `aztec` or `qr` |
| `--module-scale` | `1` | Draw each module at 1x or 2x cell size |
| `--renderer` | `auto` | `auto`, `half-block` or `ascii` |
| `--encrypt` | off | Encrypt, and prompt if no passphrase is configured |
| `--no-encrypt` | off | Ignore a configured passphrase |
| `--password-file` | none | Read the passphrase from the first line of a file |
| `--config` | auto | Read `password = ...` from this file |
| `--info` | off | Print the transfer parameters and exit |

A passphrase in `~/.config/termbeam/termbeam.conf` or `/etc/termbeam/termbeam.conf` turns encryption on by default. The user file wins, and a config that cannot be read is an error, so a transfer never falls back to plaintext on its own:

```ini
password = "your passphrase"
```

Input is limited to 16 MiB, but screen time makes it practical only for logs and small files. The encryption has not been independently audited; [docs/security.md](docs/security.md) describes what it covers.

## Documentation

The [documentation index](docs/README.md) links the full guide, terminal compatibility, threat model, FAQ and architecture.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Please report security issues privately, as described in [SECURITY.md](SECURITY.md).

## License

MIT License — see [LICENSE](LICENSE) file.

### Third-Party Licenses

| Component | License | Source |
|-----------|---------|--------|
| zxing-wasm | [MIT](web/vendor/LICENSE.zxing-wasm) | https://github.com/Sec-ant/zxing-wasm |
| zxing-cpp (in `zxing_reader.wasm`) | [Apache-2.0](web/vendor/LICENSE.zxing-cpp) | https://github.com/zxing-cpp/zxing-cpp |
| fzstd | [MIT](web/vendor/LICENSE.fzstd) | https://github.com/101arrowz/fzstd |
| rxing | Apache-2.0 | https://github.com/rxing-core/rxing |
| zstd | BSD-3-Clause | https://github.com/facebook/zstd |

Licenses of all crates linked into the packaged binaries are in [packaging/deb/copyright](packaging/deb/copyright).
