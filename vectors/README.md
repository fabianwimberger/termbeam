# Test vectors

Deterministic byte vectors for `termbeam-core`, shared by the integration and
decoder tests and the browser receiver tests.

## Files

- `hello-termbeam.json` — v1 unencrypted vector (`TBM1`, 37-byte header).
- `hello-termbeam-encrypted.json` — v2 encrypted vector (`TBM2`, 69-byte header)
  with fixed salt, nonce and 100,000 KDF iterations.
- `fountain-termbeam-encrypted.json` — encrypted multi-block fountain vector
  with several frames for dropped/reordered frame recovery tests.

## `hello-termbeam.json`

Input parameters:

- plain bytes: `Hello termbeam\n` (`48656c6c6f207465726d6265616d0a`, 15 bytes)
- `block_size`: 64
- `session_id`: `0x12345678` (305419896)
- compression: zstd level 3
- fountain selection: SplitMix64 per `PROTOCOL.md`

Fields:

| field | meaning |
|---|---|
| `plain_hex` | plain input bytes, hex |
| `block_size` | body size per frame |
| `session_id`, `session_id_hex` | session id in decimal and hex |
| `plain_len` | decompressed length |
| `compressed_len` | zstd frame length |
| `k` | number of source blocks |
| `hash_prefix` | first 8 bytes of `SHA-256(plain)`, hex |
| `frame_len` | full frame payload length (`37 + block_size`) |
| `frame_0_hex` | full frame for `seq = 0` (systematic), hex |
| `frame_1_hex` | full frame for `seq = 1` (LT fountain), hex |

## Encrypted vectors

The encrypted vectors add `password`, `stored_len`, `header_len`,
`kdf_iterations`, `salt_hex` and `nonce_hex`. `hash_prefix` is the first 8 bytes
of `SHA-256(ciphertext || tag)`. `fountain-termbeam-encrypted.json` stores
`frames_hex` (one entry per frame) instead of separate frame fields; its plain
input is 600 deterministic bytes split across `k` blocks with 100,000 KDF
iterations.

## Regenerate

```sh
cargo run -p termbeam-core --example generate-vectors
```

`cargo test -p termbeam-core` verifies that `hello-termbeam.json` still matches
the current core implementation, and `cd web && npm test` verifies the v2
vectors across languages.
