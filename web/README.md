# termbeam web receiver

Static browser receiver for termbeam transfers. Users open the page in a phone
or desktop browser and grant camera access, with no app download and no backend.

## Files

- `index.html`, `styles.css`, `app.js` — camera preview, scanning loop, password
  prompt, result preview/download/copy.
- `protocol.js` — protocol v1/v2 parser, LT fountain receiver, PBKDF2 +
  AES-256-GCM decryption (WebCrypto) and zstd checks.
- `vendor/` — vendored `zxing-wasm` reader (Aztec + QR) and `fzstd` ESM build.
  Served locally; no CDN or network calls. Versions and licenses are listed in
  `vendor/README.md`.

## Hosting

The public receiver is served at <https://fabianwimberger.github.io/termbeam/>
via `.github/workflows/pages.yml`. This directory can also be served with any
static HTTPS web server. No build step or server runtime is needed. Browsers
expose WebCrypto (`crypto.subtle`) and camera access only in secure contexts,
so all decoding — camera, photo, encrypted or unencrypted — requires HTTPS
(or `http://localhost` for local testing):

```bash
python3 -m http.server 8080 --bind 127.0.0.1 -d web   # http://localhost:8080
```

For a phone on the LAN, put the files behind an HTTPS reverse proxy or static
host; opening the page over plain HTTP on a LAN address shows an HTTPS-required
error. "Use photo" also accepts camera photos/screenshots without live camera
access, but still needs WebCrypto from HTTPS or localhost. The page sets a
strict Content-Security-Policy that allows only same-origin resources plus
local `blob:`/`data:` media and blocks external requests such as the vendored
zxing fallback URL.

## Tests

```bash
cd web && npm test
```

The Node tests decode the committed test vectors, including the encrypted v2
and multi-block fountain vectors, and check password rejection.
