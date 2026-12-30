---
icon: lucide/workflow
---

# How it works

The file becomes a loop of pictures on the screen, and the camera collects them until it can rebuild it.

```mermaid
flowchart TB
  F([File or stdin]):::ext --> C
  C[Compress<br/>zstd] --> E
  E[Encrypt<br/>if set] --> S
  S[Frames<br/>blocks, mixes] --> T
  T[Terminal<br/>Aztec or QR] -->|light| V
  V([Camera]):::ext --> R
  R[Browser<br/>solve, verify] --> O([File]):::out
  classDef ext stroke:#868d86,stroke-dasharray:4 3
  classDef out fill:#3f8fd666,stroke:#3f8fd6
```

1.  **Compress.** The sender reads at most 16 MiB and compresses it as one zstd frame.
2.  **Encrypt.** With a passphrase, the compressed bytes are encrypted once with AES-256-GCM. The key comes from PBKDF2-HMAC-SHA256, 600,000 iterations, with a new salt and nonce each time.
3.  **Frame.** The bytes are split into `k` equal blocks, the last one zero-padded. Each frame is a 37-byte header (69 when encrypted) plus one block.
4.  **Show.** The symbol size is picked from the terminal grid. Frames repeat at the chosen rate until Ctrl-C; if the terminal cannot keep up, frames are skipped.
5.  **Receive.** The page solves the blocks, decrypts if needed, decompresses and checks the result. Only then does it offer the file.

## Lost frames

Even-numbered frames repeat the blocks in turn. Odd-numbered frames carry the XOR of a few blocks, chosen from the session id and frame number.

The receiver keeps one equation per frame and solves them as blocks become known. So it can join late, miss frames and see them in any order.

## Life of a receiver

```mermaid
stateDiagram-v2
  [*] --> Waiting
  Waiting --> Receiving: first valid frame
  Receiving --> Verified: all blocks, checks pass
  Receiving --> Locked: encrypted, no correct passphrase
  Locked --> Verified: correct passphrase
  Receiving --> Failed: checksum differs
  Verified --> Waiting: Start over
  Failed --> Waiting: Start over
```

- Damaged and duplicate frames are ignored.
- A frame from another transfer only raises a warning.
- In **Locked**, you can try the passphrase again without scanning again.
- In **Verified**, the page shows a preview with download and copy. Nothing is stored after you close it.

The wire format is specified in [PROTOCOL.md](https://github.com/fabianwimberger/termbeam/blob/main/PROTOCOL.md).
