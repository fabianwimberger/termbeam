---
icon: lucide/book-open
---

# Guide

How termbeam is put together, how to build it, how to run a transfer and what it
does not do.

## Architecture

```
termbeam-core        Rust library: zstd compression, PBKDF2 + AES-256-GCM
                     encryption, block splitting, 37/69-byte frame header,
                     CRC-32, SHA-256 prefix, LT fountain encoder/decoder,
                     frame parser and receiver
termbeam (CLI)       Rust binary: argument parsing, config/passphrase loading,
                     terminal sizing, Aztec/QR symbol encoding, terminal
                     rendering, frame loop
termbeam-decode      PC decoder binary and library: decode Aztec/QR symbols
                     from images, watched screenshot files or raw RGB24 frames
termbeam-integration Cross-crate tests: encode symbols, decode them back and
                     verify transfers end to end
web/                 Static browser receiver: camera scanning with zxing-wasm,
                     protocol/fountain/decryption in JavaScript
packaging/deb/       Debian/Ubuntu package control scripts and debconf template
```

The sender and receivers share only the wire format in
[PROTOCOL.md](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md). The browser receiver implements the same frame
parser, fountain decoder, PBKDF2/AES-GCM decryption and zstd checks in
`web/protocol.js`; its barcode and zstd libraries are vendored under
`web/vendor/`.

## Build requirements

- Rust 1.88 or newer (workspace `rust-version`).
- A C compiler and build tools for the `zstd` and `rxing` crates.
- For the browser receiver: any static HTTPS host; Node.js only for the
  JavaScript protocol tests.
- For the `.deb` package: `ar`, `tar`, `gzip`, `md5sum` and `readelf` or
  `objdump` (standard with `binutils`).

Build the CLI and PC decoder:

```bash
cargo build --release
```

This builds `target/release/termbeam` and `target/release/termbeam-decode`.

Build and install the Debian/Ubuntu package (details in
[Debian/Ubuntu package](#debianubuntu-package)):

```bash
scripts/build-deb.sh
sudo apt install ./dist/termbeam_0.1.0_amd64.deb
```

Serve the website receiver:

```bash
python3 -m http.server 8080 --bind 127.0.0.1 -d web   # local testing; use HTTPS for phones
```

## Protocol summary

The full specification is in [PROTOCOL.md](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md). In short:

1. Plain bytes are compressed as one zstd frame (content size present).
2. If a passphrase is configured, the compressed bytes are encrypted once with
   AES-256-GCM (PBKDF2-HMAC-SHA256 key, fresh salt and nonce); the 16-byte tag
   is appended.
3. The stored bytes are split into `k` source blocks of `block_size` bytes; the
   last block is zero-padded.
4. Every frame payload is a 37-byte header (v1 `TBM1` or unencrypted v2 `TBM2`)
   or 69-byte encrypted v2 header (`TBM2`, flags `0x03`) plus one `block_size`
   body. The header carries a random non-zero `session_id`, `seq`, `k`,
   `block_size`, `compressed_len`, `plain_len`, `hash_prefix`, encryption
   metadata when encrypted and a CRC-32 over the header prefix and body.
5. Even `seq` frames repeat source block `(seq / 2) % k`. Odd `seq` frames are
   XOR combinations of source blocks selected by SplitMix64 seeded from
   `session_id` and `seq`.
6. The receiver keeps one equation per unique `seq`, solves by peeling, and
   when all blocks are solved decrypts if needed, decompresses and checks
   `plain_len` plus the hash prefix/GCM tag. Only then is the transfer complete.
7. Frame payloads are encoded as raw bytes in Aztec (default) or QR byte mode.
   `block_size = symbol_byte_capacity - header_len` (37 or 69).

Limits: `plain_len` at most 16 MiB (`16777216`), `k` at most 65535,
`block_size` at least 1 and at most 65535, fps in `1..=30`.

## Running a transfer

1. On the host, build the release binary and confirm the parameters:

   ```bash
   ./target/release/termbeam --info log.txt
   ```

2. Start the sender (add `--encrypt` or configure a password for encrypted
   frames):

   ```bash
   ./target/release/termbeam log.txt
   ./target/release/termbeam --encrypt log.txt
   ```

   or pipe data in:

   ```bash
   journalctl -u myservice --no-pager | ./target/release/termbeam - --encrypt
   ```

3. On the phone or desktop browser, open the hosted `web/` site over HTTPS (or
   `http://localhost` for local testing).

4. Tap **Start camera** and grant the camera permission. Point the camera at
   the terminal so the whole code is inside the preview. Hold the phone steady.
   The receiver can join at any frame; earlier frames do not need to be seen.

5. Watch the progress display. If the code is too dense or the camera struggles,
   stop and restart the sender with a smaller `--symbol`, lower `--fps`, or
   `--module-scale 2`, then press Start over in the page. Every new sender run
   picks a new random session id, so the receiver starts over rather than mixing
   frames from two runs. Encrypted transfers use a 69-byte header, so the same
   symbol carries fewer payload bytes per frame and needs more frames. A larger
   terminal (larger auto-sized symbol) or a larger `--symbol` within the fit
   increases payload bytes per frame and reduces frame count and time; a smaller
   `--symbol` reduces capacity and increases frames and time.

6. For encrypted transfers, enter the passphrase when the transfer completes;
   the page decrypts locally and shows the result. Download or copy the file.
   Without a live camera, **Use photo** accepts a picture or screenshot. The
   sender keeps looping until Ctrl-C.

## PC decoder and headless testing

`termbeam-decode` is the local receiver for testing without a phone or browser.
It decodes Aztec and QR symbols with `rxing` and feeds the raw frame bytes to
the same `termbeam-core` receiver. Add `--password-file FILE` or `--config FILE`
for encrypted transfers.

Three input modes, at most one per run:

- `termbeam-decode [OPTIONS] IMAGE...` decodes PNG and JPEG image files in one
  pass. Add `--repeat` to cycle through the images until complete (use with
  `--timeout` when repeating static images; `--timeout` applies to `--watch`,
  `--repeat` and `--raw`, not to one-shot image runs).
- `termbeam-decode --watch FILE` polls a screenshot file and decodes each new
  version. Capture it with any tool that overwrites the file, for example a
  loop around KDE Spectacle, Grim, ImageMagick `import` or a small shell
  script. `--poll-ms` sets the poll interval (default 50 ms); partial or
  non-image writes are retried on the next poll.
- `termbeam-decode --raw WxH` reads raw RGB24 frames of `W` by `H` pixels from
  stdin, for example from `ffmpeg -f x11grab ... -f rawvideo -pix_fmt rgb24 -`.

Common options: `-o, --output FILE` writes the recovered payload to a file
(default stdout, `-` also means stdout), `--timeout SECONDS` stops watch or
repeat runs that do not complete, `-h/--help`, `-V/--version`. Progress and
summaries go to stderr; the output file is written atomically only after the
transfer is complete and hash-verified. It is created in the same directory as a
`create_new` temporary file with a random suffix and mode `0600` on Unix,
synced, and renamed into place; a failed write removes the temporary file and
leaves an existing target untouched.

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

Example for a live screenshot file:

```bash
./target/release/termbeam-decode --watch /tmp/termbeam-shot.png -o received.txt
# in another terminal or script, every 100-300 ms:
#   spectacle -b -n -o /tmp/termbeam-shot.tmp && mv /tmp/termbeam-shot.tmp /tmp/termbeam-shot.png
```

Example for a screen recording piped as raw frames:

```bash
ffmpeg -i recording.mp4 -f rawvideo -pix_fmt rgb24 - \
  | ./target/release/termbeam-decode --raw 1920x1080 -o received.txt
```

The decoder tests run fully headless. Besides direct matrix PNGs and raw
frames, `crates/decode/tests/screen_capture.rs` renders frames with the real
`termbeam::render_rows` half-block renderer, rasterizes them to screenshot-like
PNGs with a desktop border and title bar, and decodes them through the library
and CLI, including a `--watch` overwrite test. No phone, camera or GUI window
is needed.

## Browser receiver behavior

- Static page under `web/`; no app install, backend or network calls from the
  page. Barcode decoding (`zxing-wasm`) and zstd (`fzstd`) are vendored locally.
- Requests camera access with `getUserMedia` over HTTPS (or localhost); **Use
  photo** accepts images/screenshots when live camera is unavailable.
- Decodes each detected Aztec/QR symbol to raw bytes, feeds the frame to the
  JavaScript receiver, ignores duplicate and corrupt frames, and asks for
  **Start over** when a frame belongs to another session or has inconsistent
  parameters.
- Shows progress (solved source blocks out of `k`) while scanning.
- On completion, verifies/decrypts locally (passphrase field for encrypted
  transfers) and shows a preview with download/copy actions. Non-UTF-8 payloads
  are offered as `.bin`; text is offered as a timestamped `.txt`. The original
  filename is not transmitted.
- **Start over** clears the receiver state so a new transfer can be scanned.

## Encrypted transfers and config

- `--encrypt` prompts for a passphrase on `/dev/tty` when no password source is
  configured; `--password-file` reads the first line; `--config` reads a
  `password = ...` line. The sender also checks
  `~/.config/termbeam/termbeam.conf` (or
  `$XDG_CONFIG_HOME/termbeam/termbeam.conf`) first, then the system config:
  `/etc/termbeam/termbeam.conf` by default, or the path in
  `TERMBEAM_SYSTEM_CONFIG` when set. A password in the user config takes
  precedence and the system config is not read; a user config without a
  password falls back to the system config. Config lines are `key = value`; only
  `password` is used and `#` comments are ignored. Unquoted values trim leading
  and trailing whitespace, single-quoted values are literal, and double-quoted
  values decode `\\`, `\"`, `\n`, `\r` and `\t`; malformed quotes or escapes are
  errors.
- A configured password enables encryption; `--no-encrypt` forces plaintext.
  An unreadable default config is an error instead of silently downgrading, and
  the error points to `--no-encrypt` for an intentional plaintext transfer.
- Streaming requires a terminal on stdout. Without one, the sender exits with a
  not-a-terminal error before prompting for a passphrase, reading input,
  compressing, or deriving an encryption key; `--info` may still be redirected.
- The codec and wire format are documented in [PROTOCOL.md](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md);
  security notes are in [security.md](security.md).

## Debian/Ubuntu package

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

## Limitations

- Intended for text and logs of moderate size, not megabytes of binary data.
  The 16 MiB protocol limit is a hard bound, not a practical target; screen time
  grows quickly with payload size.
- One-way only. There is no acknowledgement, retry request or back-channel; the
  receiver tolerates loss because the sender loops frames.
- The sender must keep the terminal in its alternate screen (full-screen) while
  sending; resizing the window or leaving the screen interrupts scanning.
- The original filename, ownership and timestamps are not transmitted. Receivers
  save a timestamped `.txt`.
- Unencrypted transfers have no confidentiality or authentication; use
  `--encrypt`/a config password for sensitive logs. See [security.md](security.md).
- Encrypted transfers use a 69-byte header (32 bytes more than unencrypted), so
  screen time is longer for the same payload and symbol size.
- Large payloads depend on screen size, camera quality, lighting and fps.

## Testing

```bash
cargo test --workspace
cargo test -p termbeam-decode
cargo test -p termbeam-integration-tests
```

Core tests cover frame layout, CRC, parser bounds and receiver limits,
encryption/decryption, wrong-password and tamper handling, fountain
encoding/decoding and verification. Integration tests round-trip frames through
symbol encoding and a barcode decoder and cover auto-sizing. Decoder tests
cover PNG/JPEG/RGB24 decoding, binary payloads, encrypted images, one-shot,
`--repeat`, `--raw`, `--watch`, terminal-rendered screen frames, atomic output
writes and interruptible sleeps and blocked raw stdin reads on Ctrl-C or
timeout. Config tests in `crates/cli/src/config.rs` cover precedence, quoting
and fail-closed config errors. Browser tests (`cd web && npm test`) decode the
committed v1 and v2 vectors, verify encrypted vectors, test multi-block
encrypted fountain recovery and cover zstd edge cases.
Deterministic vectors live in `vectors/`; `scripts/build-deb.sh` builds the
package and `scripts/test-deb-packaging.sh` checks postinst/config/postrm
behavior, including direct upgrades preserving an existing password.
