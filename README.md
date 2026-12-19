[![CI](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml/badge.svg)](https://github.com/fabianwimberger/termbeam/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

# termbeam

One-way file transfer from a terminal to a phone or desktop browser over
animated 2D barcodes.

## Background

Moving a log file or a few kilobytes of text off a remote host or an
air-gapped machine usually needs a network path, a shared clipboard or a USB
stick. termbeam renders the data as an animated Aztec (or QR) code inside the
terminal. A browser camera scans the screen and writes the decoded file
locally. Nothing in the data path touches the network.

## Features

- **One-way optical channel** — the sender only writes to its terminal; the
  browser camera is the receiver. There is no connection, handshake or
  acknowledgement.
- **Fountain-coded frames** — systematic block repeats alternate with LT-coded
  XOR frames, so dropped, repeated or out-of-order frames do not break a
  transfer.
- **Terminal-aware sizing** — the symbol is fitted to the terminal cell grid on
  start; `--symbol` forces a side in modules. Aztec is the default, QR is
  optional.
- **Encrypted transfers** — protocol v2 encrypts the compressed payload with
  AES-256-GCM and a PBKDF2-HMAC-SHA256 key (600,000 iterations by default,
  fresh random salt and nonce every transfer). The receiver enters the same
  passphrase to decrypt.
- **Integrity checks** — CRC-32 on every frame, SHA-256 prefix and zstd frame
  consistency end to end; encrypted frames are additionally authenticated by
  GCM with transfer metadata in the associated data.
- **Bounded input** — plain input is limited to 16 MiB and compressed with zstd.
- **Browser receiver, no app** — a static site under [`web/`](web/) with a
  vendored offline Aztec/QR decoder and zstd decoder. Works on phones and
  desktops; no backend, accounts or network calls from the page.
- **PC decoder** — `termbeam-decode` reads screenshot images, watches a
  screenshot file that another tool overwrites, or consumes raw RGB24 frames on
  stdin, so transfers can be tested without a phone.
- **Linux packages** — `scripts/build-deb.sh` builds a `.deb` for
  Debian/Ubuntu. When a transfer passphrase is configured, the package creates
  the system group `termbeam` and writes `/etc/termbeam/termbeam.conf` as
  `root:termbeam` with mode `0640`; a fresh install without a passphrase
  creates no config file.
- **Read-only sender** — the CLI opens no sockets, starts no subprocesses and
  only reads its input, optional passphrase source and OS randomness.

## Quick Start

### Sender (Rust CLI)

Requires Rust 1.88 or newer.

```bash
cargo build --release
./target/release/termbeam log.txt        # send a file
cat log.txt | termbeam -                 # or read from stdin
./target/release/termbeam --info log.txt # print transfer parameters and exit
```

Encrypted transfer with a passphrase prompt or password file:

```bash
./target/release/termbeam --encrypt log.txt
./target/release/termbeam --password-file /path/to/pass.txt log.txt
```

Keep the terminal window visible and at full size while the transfer runs. Press
Ctrl-C to stop. The receiver can start scanning at any point; it does not need
the first frame.

| Flag | Default | Description |
|---|---|---|
| `--fps` | `12` | Frames per second, range `1` to `30` |
| `--symbol` | auto | Symbol size in modules; auto sizing caps at 45 modules |
| `--module-scale` | `1` | Draw each module at 1x or 2x cell scale |
| `--renderer` | `auto` | `auto` picks half-block on UTF-8 terminals unless `TERM=dumb`, else `ascii`; values `auto`, `half-block` (`halfblock`), `ascii` |
| `--symbology` | `aztec` | `aztec` or `qr` |
| `--encrypt` | off | Encrypt frames; prompt for a passphrase if none is configured |
| `--no-encrypt` | off | Ignore any configured passphrase and send unencrypted |
| `--password-file <FILE>` | none | Read the passphrase from the first line of `FILE` |
| `--config <FILE>` | auto | Read `password = ...` from `FILE` instead of the default config paths |
| `--info` | off | Print the selected symbol, frame, encryption and timing parameters and exit |

Default config paths checked automatically, user first:
`~/.config/termbeam/termbeam.conf` (or
`$XDG_CONFIG_HOME/termbeam/termbeam.conf`) then
`/etc/termbeam/termbeam.conf` (override the system path with
`TERMBEAM_SYSTEM_CONFIG`). A password in the user config takes precedence and
the system config is not read; a user config without a password falls back to
the system config. A password line enables encryption by default. An unreadable
config is an error rather than a silent plaintext downgrade; use `--no-encrypt`
only for non-sensitive content.

Exact sizing rules and terminal notes are in [docs/terminal.md](docs/terminal.md).
Encrypted headers are 69 bytes instead of 37, so the same symbol carries fewer
payload bytes per frame. A larger terminal or a larger `--symbol` within the
terminal fit increases payload bytes per frame; a smaller `--symbol` reduces
capacity and increases the frame count and transfer time.

### Debian/Ubuntu package

```bash
scripts/build-deb.sh
sudo apt install ./dist/termbeam_0.1.0_amd64.deb
```

The package installs `/usr/bin/termbeam` and `/usr/bin/termbeam-decode`. On
install, debconf asks for a transfer passphrase. Leave it empty to disable
encryption by default; a fresh install with an empty answer creates no
`/etc/termbeam/termbeam.conf`. A non-empty passphrase is stored as
`password = "<escaped>"` in `/etc/termbeam/termbeam.conf`, owned by
`root:termbeam` with mode `0640`. The package creates the system group
`termbeam`; add administrators who should share the passphrase, for example:

```bash
sudo usermod -aG termbeam alice
```

Passphrases containing newlines or carriage returns are rejected by the
installer. Normal upgrades and direct `dpkg -i` upgrades preserve an existing
stored password unless a new one is configured during the upgrade; use
`dpkg-reconfigure termbeam` to change or clear the passphrase. Reconfigure
updates the `password` line while preserving other lines in the config file,
and an empty answer clears the stored passphrase, removing the file if only
comments or blank lines remain. Purging the package removes
`/etc/termbeam/termbeam.conf`, purges debconf template data and removes the
`termbeam` group if it is empty.

Interactive installs are the default. For non-interactive installs, avoid
putting the passphrase on a command line or in shell history. Prompt into a
variable and pipe it to debconf, then unset it. `debconf-set-selections` takes
four fields: `owner question type value`, here owner `termbeam`, question
`termbeam/password`, type `password`, and the passphrase value:

```bash
IFS= read -rsp 'termbeam passphrase: ' pass
printf '\n'
printf 'termbeam termbeam/password password %s\n' "$pass" | sudo debconf-set-selections
unset pass
sudo apt install ./dist/termbeam_0.1.0_amd64.deb
```

Alternatively, write that same four-field line
(`termbeam termbeam/password password <value>`) to a mode `0600` preseed file
using an editor, pass that file to `sudo debconf-set-selections` and remove it
afterwards. As a fallback, `TERMBEAM_PASSWORD` in the installer
environment sets the passphrase without placing it on the command line; load it
from a protected secret source and unset it afterwards.

Set `TERMBEAM_TARGET_TRIPLE` for a cross-built binary or `DEB_ARCH` to override
the package architecture; pass `SKIP_BUILD=1` to package existing release
binaries.

### Website receiver

The browser receiver is the static site in [`web/`](web/). Serve it over HTTPS
(or `http://localhost` for local testing) with any static host or reverse
proxy. Browsers expose WebCrypto and camera access only in secure contexts, so
all browser decoding — camera, **Use photo**, encrypted or unencrypted —
requires HTTPS or `http://localhost`:

```bash
python3 -m http.server 8080 --bind 127.0.0.1 -d web   # open http://localhost:8080
```

No build step is needed; the barcode and zstd libraries are vendored locally.
Open the page in a phone or desktop browser, tap **Start camera**, grant the
camera permission and point it at the terminal. For encrypted transfers enter
the passphrase; the result is shown in the page and can be downloaded or copied.
For a photo instead of live camera, use **Use photo**, which still requires
HTTPS or `http://localhost` for WebCrypto. See [web/README.md](web/README.md)
for details.

### Decoder (PC, no phone)

`termbeam-decode` recovers the payload from images or raw frames:

```bash
./target/release/termbeam-decode -o log.txt shot-1.png shot-2.png
./target/release/termbeam-decode --watch /tmp/termbeam-shot.png -o log.txt
./target/release/termbeam-decode --password-file pass.txt -o log.txt shot-1.png
ffmpeg -f x11grab -video_size 1920x1080 -i :0.0 -f rawvideo -pix_fmt rgb24 - \
  | ./target/release/termbeam-decode --raw 1920x1080 -o log.txt
```

`--watch FILE` polls a screenshot file and decodes each new version; any tool
that overwrites the file works (KDE Spectacle, Grim, `import`, a script).
`--raw WxH` reads raw RGB24 frames from stdin. `--repeat` cycles over static
images, and `--poll-ms` tunes watch polling. One-shot image mode processes the
listed images once and does not use `--timeout`; `--timeout` applies to
`--watch`, `--repeat` and `--raw` (blocked raw reads are interruptible and
honor the timeout). For
encrypted transfers pass `--password-file FILE` or `--config FILE`; otherwise an
encrypted transfer fails with `PasswordRequired`. Progress and diagnostics go to
stderr; the payload goes to `-o` or stdout and is written only after the transfer
is complete and verified. Output files are written atomically through a
same-directory temporary file created with `create_new` and a random suffix,
mode `0600` on Unix, then renamed into place; failed writes remove the temporary
file.

| Decoder flag | Meaning | Default |
|---|---|---|
| `-o, --output <FILE>` | Output file (`-` = stdout) | stdout |
| `--watch <FILE>` | Poll a screenshot file for new frames | off |
| `--raw <WxH>` | Read raw RGB24 frames of WxH from stdin | off |
| `--repeat` | Cycle through IMAGE inputs until complete | off |
| `--timeout <SECONDS>` | Stop with an error if incomplete (`--watch`, `--repeat`, `--raw`; not one-shot images) | none |
| `--poll-ms <N>` | Watch poll interval in milliseconds | `50` |
| `--password-file <FILE>` | Decrypt with the first line of `FILE` | none |
| `--config <FILE>` | Decrypt using `password = ...` from `FILE` | none |

## How It Works

```
plain bytes
  -> zstd compress
  -> optional AES-256-GCM encryption (PBKDF2-HMAC-SHA256 key)
  -> split into k source blocks
  -> frames: even seq = source block, odd seq = LT fountain XOR
  -> header (37 or 69 bytes) + block body
  -> Aztec (default) or QR symbol
  -> terminal text output
  -> browser camera
  -> receiver: decode, reassemble, decrypt, decompress, verify
```

Frames carry a session id and sequence number. The receiver ignores duplicate
sequence numbers and solves the source blocks by peeling equations from received
frames; once all blocks are solved it decrypts if needed, verifies the
decompressed length and hash/GCM tag. The wire format is specified in
[PROTOCOL.md](PROTOCOL.md).

## Configuration

All configuration is through CLI flags and an optional config file; the browser
receiver has a passphrase field and no other settings. The package installer
uses debconf. Unless `--config` or `--password-file` is given, the sender checks
`~/.config/termbeam/termbeam.conf` (or
`$XDG_CONFIG_HOME/termbeam/termbeam.conf`) first and then the system config,
which defaults to `/etc/termbeam/termbeam.conf` and can be overridden with
`TERMBEAM_SYSTEM_CONFIG`. A password in the user config takes precedence and
the system config is not read; a user config without a password falls back to
the system config. Only the
`password` key is used; lines starting with `#` are ignored. Unquoted values
trim leading and trailing whitespace, single-quoted values are literal, and
double-quoted values decode `\\`, `\"`, `\n`, `\r` and `\t`. Malformed quotes or
escapes are errors, as is an empty password.

Keep user config files at mode `0600`; the packaged system config is written
only when a passphrase is set and uses `root:termbeam` mode `0640`. An unreadable
config is an error instead of a silent plaintext downgrade; use `--no-encrypt`
for a plaintext transfer. Do not pass passphrases on the command line.

```ini
# ~/.config/termbeam/termbeam.conf (mode 0600; takes precedence when it has a password)
# /etc/termbeam/termbeam.conf (root:termbeam, mode 0640; only when set)
password = "your passphrase"
```

| Flag | Values | Default |
|---|---|---|
| `--fps` | `1..=30` | `12` |
| `--symbol` | module count, validated against terminal size | auto, at most 45 modules |
| `--module-scale` | `1`, `2` | `1` |
| `--renderer` | `auto`, `half-block` (`halfblock`), `ascii` | `auto` |
| `--symbology` | `aztec`, `qr` | `aztec` |
| `--encrypt` / `--no-encrypt` | force encryption / force plaintext | auto from config |
| `--password-file` | passphrase file | none |
| `--config` | config file (`password = ...`) | default paths |
| input | file path or `-` for stdin | required |

## Documentation

- [docs/README.md](docs/README.md) — full documentation index
- [docs/guide.md](docs/guide.md) — architecture, build, step-by-step transfer, limitations
- [docs/terminal.md](docs/terminal.md) — terminal compatibility, sizing, relays, troubleshooting
- [docs/security.md](docs/security.md) — threat model, encryption, package config, web receiver
- [docs/faq.md](docs/faq.md) — common questions about security, limits and hosting
- [docs/architecture.md](docs/architecture.md) — crate layout, modules and data flow
- [docs/testing.md](docs/testing.md) — test suites, headless decoder tests and vectors
- [docs/releasing.md](docs/releasing.md) — versioning, release checklist and package build
- [web/README.md](web/README.md) — browser receiver hosting and tests
- [PROTOCOL.md](PROTOCOL.md) — protocol v1/v2 wire format and encryption

## Testing

```bash
cargo test --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
(cd web && npm test)
scripts/build-deb.sh
scripts/test-deb-packaging.sh
```

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md)
and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) first. Report security issues
privately as described in [SECURITY.md](SECURITY.md).

## License

MIT. See [LICENSE](LICENSE).

### Third-Party Licenses

| Component | License | Source |
|---|---|---|
| zxing-wasm | MIT | https://github.com/Sec-ant/zxing-wasm |
| zxing-cpp (compiled into `zxing_reader.wasm`) | Apache-2.0 | https://github.com/zxing-cpp/zxing-cpp |
| fzstd | MIT | https://github.com/101arrowz/fzstd |
| rxing | Apache-2.0 | https://github.com/rxing-core/rxing |
| zstd | BSD-3-Clause | https://github.com/facebook/zstd |

Licenses of everything linked into the packaged binaries are listed in
[packaging/deb/copyright](packaging/deb/copyright).
