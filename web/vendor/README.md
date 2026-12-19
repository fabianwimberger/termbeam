Vendored browser dependencies (served locally, no CDN or network calls):

- `zxing-wasm` 3.1.9 reader build (`zxing-reader.js`, `zxing-share.js`,
  `zxing_reader.wasm`) for Aztec and QR decoding, MIT license in
  `LICENSE.zxing-wasm`. The `.wasm` file is compiled from
  [zxing-cpp](https://github.com/zxing-cpp/zxing-cpp), Apache License 2.0 in
  `LICENSE.zxing-cpp`.
- `fzstd` 0.1.1 ESM build (`fzstd.js`) for zstd decompression, MIT license in
  `LICENSE.fzstd`.

`zxing-reader.js` imports `./zxing-share.js`; both files came from
`dist/es/` and were renamed to avoid a nested directory.
