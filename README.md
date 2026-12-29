# termbeam

[![CI](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml/badge.svg)](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

One-way file transfer from a terminal to a phone or desktop browser over
animated 2D barcodes. See the
[documentation](https://fabianwimberger.github.io/termbeam/docs/) for the full
guide, terminal compatibility, threat model, FAQ and architecture.

<p align="center">
  <img src="assets/demo.gif" width="100%" alt="termbeam sending server.log as an animated Aztec code in a terminal while the browser receiver scans it and shows the recovered file">
  <br><em>An 8 KB log sent in about three seconds, recorded with a simulated camera</em>
</p>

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

Open the hosted receiver at <https://fabianwimberger.github.io/termbeam/> and
tap **Start camera**. To run the receiver locally:

```bash
python3 -m http.server 8080 --bind 127.0.0.1 -d web   # open http://localhost:8080
```

Browsers allow camera access and WebCrypto only over HTTPS or on `localhost`,
so a phone needs `web/` on an HTTPS host. Without a phone, decode screenshots on
a PC:

```bash
./target/release/termbeam-decode -o log.txt shot-1.png shot-2.png
```

On Debian or Ubuntu, `scripts/build-deb.sh` builds the package and
`sudo apt install ./dist/termbeam_0.1.0_amd64.deb` installs it. See the
[Guide](https://fabianwimberger.github.io/termbeam/docs/guide/) for the
transfer steps, PC decoder options and the Debian package.

## How It Works

```text
file -> zstd -> [AES-256-GCM] -> fountain frames -> Aztec/QR in the terminal
                                                          |
file <- unzstd <- [decrypt] <- reassemble and verify <- browser camera
```

Even frames repeat the source blocks and odd frames carry XOR combinations of
them. The receiver solves for missing blocks and writes the file only after the
whole transfer is verified. The wire format is specified in
[PROTOCOL.md](PROTOCOL.md); encryption details are in
[Security and threat model](https://fabianwimberger.github.io/termbeam/docs/security/).

## Configuration

Flags control frame rate, symbol size, symbology, renderer and encryption; the
full table and passphrase config files are in
[Configuration](https://fabianwimberger.github.io/termbeam/docs/configuration/).
A passphrase in `~/.config/termbeam/termbeam.conf` or
`/etc/termbeam/termbeam.conf` turns encryption on by default.

## License

MIT License — see [LICENSE](LICENSE),
[Licenses](https://fabianwimberger.github.io/termbeam/docs/project/licenses/)
and [packaging/deb/copyright](packaging/deb/copyright).
