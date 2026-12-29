---
icon: lucide/circle-help
---

# FAQ

## Does termbeam send my data over the network?

No. The sender writes the payload to the terminal as an animated barcode and
the receiver reads it with a camera or a screenshot. The browser receiver is a
static page with no backend, uploads or analytics; its barcode and zstd
libraries are vendored locally. Loading the page itself needs a web server, but
the transfer data stays between the terminal and the page.

## Is a transfer safe to show on screen?

With `--encrypt` or a configured password and a strong passphrase, an observer
who records the screen cannot read the payload. They can still see that a
transfer is happening, its approximate size, frame count, session id and
encryption parameters. Weak or reused passphrases can be guessed offline.
Without encryption, anyone who sees the screen can recover the data.

See [security.md](security.md) for the full threat model.

## How large can a file be?

Plain input has a hard limit of 16 MiB. The practical limit is much smaller
because screen time grows with payload size, symbol density and frame rate.
Encrypted frames use a 69-byte header instead of 37 bytes, so they carry less
payload per frame.

## Do I need an app?

No. Open the static site in `web/` on a phone or desktop browser and allow
camera access. The site needs HTTPS or `http://localhost` for all decoding
(WebCrypto is only exposed in secure contexts) and for the camera; over plain
HTTP even **Use photo** or an unencrypted transfer cannot be decoded. The
**Use photo** button accepts a photo or screenshot without a live camera. On a
PC, `termbeam-decode` can read images, a watched screenshot file or raw RGB24
frames without a browser.

## Can the receiver start after the sender?

Yes. The sender repeats systematic frames and fountain-coded frames until
stopped. The receiver can join at any frame, ignores duplicate sequence numbers
and solves missing blocks from the fountain frames. Each sender run picks a new
random session id, so a restarted sender starts a fresh transfer.

## Why is the received file named with a timestamp?

The protocol does not transmit the original filename, ownership or timestamps.
Text payloads are offered as a timestamped `.txt` file and non-UTF-8 payloads as
`.bin`. In the browser you can copy the preview or download it; with
`termbeam-decode`, use `-o FILE` to choose the path.

## The code does not scan. What should I try?

Use a smaller `--symbol`, `--module-scale 2`, a lower `--fps`, a plain terminal
background and more contrast. Fill more of the camera preview, clean the lens
and avoid glare. For QR, keep the full 4-module quiet zone visible. The
troubleshooting tables in [terminal.md](terminal.md) cover terminal rendering
and relay cases.

## Which terminals work?

Any UTF-8 terminal with good block-glyph support works with the default
half-block renderer. Use `--renderer ascii` on limited terminals, serial
consoles or relays with broken glyph alignment. See
[terminal.md](terminal.md) for the compatibility matrix and sizing rules.

## Is there a delivery receipt or retry channel?

No. The optical channel is one-way. There is no acknowledgement, retry request
or back-channel. The sender loops frames until you press Ctrl-C; the receiver
fails if the transfer is incomplete unless it receives enough unique frames.

## Can someone with the passphrase create a valid transfer?

Yes. Encryption protects confidentiality, not sender authenticity. There is no
signature or key exchange, and anyone who knows the passphrase can create valid
encrypted frames.

## Where can I host the browser receiver?

Any static HTTPS host or reverse proxy that serves the `web/` directory as-is.
There is no build step, backend or runtime dependency in the page. Local
testing can use `python3 -m http.server -d web` and `http://localhost`; plain HTTP on
another hostname is rejected because WebCrypto and camera access require a
secure context. See [web/README.md](https://github.com/fabianwimberger/termbeam/blob/main/web/README.md).

## Has the security code been audited?

No independent audit has been done. The implementation uses standard primitives
(RustCrypto AES-GCM and PBKDF2 in Rust, WebCrypto in the browser, `zxing-wasm`
and `fzstd` for browser decoding), but the framing, fountain code and
integration are project code. Review [security.md](security.md) before using it
for sensitive data, and report problems privately as described in
[SECURITY.md](https://github.com/fabianwimberger/termbeam/blob/main/SECURITY.md).
