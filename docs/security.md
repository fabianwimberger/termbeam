---
icon: lucide/shield
---

# Security and threat model

termbeam is a local, one-way optical transfer helper. Encrypted transfers
protect the payload from someone who can see or record the terminal screen, but
they do not protect data at rest on either endpoint.

## Review status

The protocol and implementation have not been independently audited. The code
uses standard primitives (RustCrypto AES-GCM and PBKDF2 on the sender and
decoder side, WebCrypto in the browser, `zxing-wasm` and `fzstd` for browser
decoding), but the framing, fountain code and integration are project code.
Report problems privately as described in
[SECURITY.md](https://github.com/fabianwimberger/termbeam/blob/main/SECURITY.md).
Treat encrypted transfers as protection against screen observers with a strong
passphrase, not as a replacement for an audited secure channel for high-risk
data.

## What "read-only" means on the sender

The CLI is a terminal renderer with a small footprint:

- Opens no network sockets and listens on no ports.
- Starts no subprocesses and invokes no shell commands.
- Reads the input file named on the command line, or stdin with `-`, the
  passphrase source (config/password file or `/dev/tty` prompt), and OS
  randomness.
- Writes only to the terminal (and process exit status / stderr diagnostics).
- Keeps no persistent state, caches or temporary files on the host.
- Accepts at most 16 MiB of plain input and stops with an error above that.

Run it as an unprivileged user where possible, or as a dedicated service user
on an edge device. The binary must already be present on the host; termbeam
does not install, fetch or update anything.

## The optical channel

The protocol has no back-channel: data moves from the terminal screen to the
browser camera and nowhere else. That one-way property is physical, not
cryptographic. It does not make the transfer confidential on its own.

- Anyone who can see the screen can scan or record it: people in the room,
  screen recordings, meeting software, remote-desktop viewers, and SSH session
  recording or relays that log the terminal.
- A relay or terminal multiplexer can capture every frame of the stream.
- Frames repeat in the terminal until the sender is stopped, so a bystander has
  many chances to record the code.

## Protocol v2 encryption

Passing a passphrase to the sender (`--encrypt`, `--password-file`, or a config
file with `password = ...`) selects encrypted v2 frames (`TBM2`, flags `0x03`):

- The zstd-compressed payload is encrypted once with AES-256-GCM. The key is
  derived from the UTF-8 passphrase with PBKDF2-HMAC-SHA256, a fresh random
  16-byte salt and 600,000 iterations by default (100,000 minimum accepted on
  the wire).
- A fresh random 12-byte nonce is used for every transfer; the 16-byte GCM tag
  is appended to the ciphertext.
- Transfer metadata (magic, flags, session id, k, block size, lengths, KDF
  iteration count, salt and nonce) is bound as AEAD associated data. Changing
  any of these fields causes authentication to fail.
- The header hash prefix is the hash of the ciphertext, not the plaintext, so
  the frames do not expose a hash of the log content.
- Receivers need the same passphrase to decrypt. Wrong passphrases fail
  authentication (`DecryptFailed`) and the browser receiver shows an error
  without revealing whether any plaintext guess was right. The receiver can
  retry a passphrase after reassembly without rescanning.
- The sender refuses an empty passphrase.

What this protects against: an observer who can scan the terminal screen or
capture the terminal stream cannot read the log contents without the
passphrase. They can still see that a transfer is happening and its approximate
size (`plain_len`, `compressed_len`), frame count, session id and encryption
parameters.

What it does not protect against:

- Anyone with access to the passphrase, the sender input file, the decrypted
  output, a receiver screen, or root access on the sender or receiver.
- Weak or reused passphrases: they can be guessed offline from a recording.
  PBKDF2 slows guessing but does not make a short password strong. Use a high-entropy passphrase.
- A compromised sender, receiver, browser, or terminal renderer.
- Traffic analysis or denial of service: frames can be dropped or the terminal
  can be obscured.
- Forward secrecy or sender authenticity: there is no key exchange or signature.
  Anyone who knows the passphrase can create valid encrypted frames.

## Passphrase handling

- Passphrases are never accepted as command-line arguments, so they do not appear in `ps` output.
- The sender reads them from a config file, a password file or a `/dev/tty` prompt. `--password-file` reads only the first line of the file.
- Passphrase buffers are zeroized after use.
- A config file holds the passphrase in plain text, so protect it like a credential. See [Configuration](configuration.md#passphrase-config-files) for precedence and the fail-closed rules.
- The Debian package can store a shared passphrase that members of the `termbeam` group can read. See [Debian package](debian.md#shared-passphrase).
- Environment variables are used only by the installer (`TERMBEAM_PASSWORD`).

## Output files

`termbeam-decode` writes its output only after verification; see
[Output file](decoder.md#output-file).

## Web receiver

`web/` is a static site with no backend and no upload or analytics calls. Loading
the page needs a web server, but the transfer data stays between the terminal
and the page. The
vendored barcode decoder (`zxing-wasm`) and zstd decoder (`fzstd`) are served
from the same origin, not from a CDN.

- All browser decoding uses WebCrypto, which browsers expose only in secure
  contexts, so camera scanning and **Use photo** — encrypted or unencrypted —
  require HTTPS (or `localhost` for development). The page shows an
  HTTPS-required error over plain HTTP on other hostnames. Camera access
  additionally uses `getUserMedia` under the same secure-context requirement;
  the video stream stays in the browser.
- Scanning, fountain decoding, PBKDF2, AES-GCM decryption and zstd decompression
  all run locally in the page. Received bytes are held in memory until the user
  downloads or copies them; the page does not persist them.
- The phone or desktop can still be observed, and a downloaded file is readable
  by anyone with access to that device. Treat the decrypted log like any other
  local file.
- The page only shows a preview and file download; it does not open links or
  execute payload contents.

## Unencrypted transfers

Without a passphrase, v1 (`TBM1`) or v2 unencrypted frames carry zstd-compressed
plaintext with only CRC-32 and a 64-bit SHA-256 prefix. That mode detects
accidental corruption, not tampering, and anyone who can see the screen can
recover the data. Use `--no-encrypt` only for non-sensitive content.

## Limits to rely on

- Plain payload limit is 16 MiB (`16777216` bytes); larger inputs and frames
  claiming larger sizes are rejected.
- `compressed_len` must be non-zero and at most 16 MiB plus 64 KiB framing
  headroom; the header `k` must equal `ceil(stored_len / block_size)`.
- Maximum 65535 source blocks and block sizes of 1 to 65535 bytes; `k` and
  `block_size` are bounded by frame validation.
- The receiver caps pending equations at `max(2 * k, 1024)` and ignores frames
  after completion without changing state.
- KDF iterations are bounded to `100000..=2000000` to avoid denial of service
  via huge iteration counts.
- No persistent state on the server; stopping the process leaves nothing behind
  (other than a config file created by the package when a passphrase is set).
- Integrity checks protect against noise and accidental frame corruption;
  encrypted frames also authenticate against tampering by someone without the
  passphrase.
