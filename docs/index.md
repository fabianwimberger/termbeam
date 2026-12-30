---
icon: lucide/house
hide:
  - navigation
  - toc
  - path
---

<div class="hero" markdown>
<div class="hero__text" markdown>

# Get a log off a machine with your camera

termbeam draws a file as an animated code in the terminal. A phone or desktop browser reads it off the screen, so the two need no network connection to each other.

[Get started](install.md){ .md-button .md-button--primary }
[How it works](how-it-works.md){ .md-button }

</div>
<div class="hero__media">
<video class="only-light" src="assets/demo-light.mp4" poster="assets/demo-light-poster.webp" autoplay muted loop playsinline controls aria-label="termbeam draws server.log as an animated Aztec code in a terminal. The receiver page scans it, counts the solved blocks and shows the recovered text"></video>
<video class="only-dark" src="assets/demo-dark.mp4" poster="assets/demo-dark-poster.webp" autoplay muted loop playsinline controls aria-label="termbeam draws server.log as an animated Aztec code in a terminal. The receiver page scans it, counts the solved blocks and shows the recovered text"></video>
</div>
</div>

<div class="grid cards" markdown>

-   :lucide-arrow-right: **One way only**

    ---

    The sender writes to its terminal and nothing else: no sockets, no subprocesses, no handshake.

-   :lucide-repeat: **Join at any point**

    ---

    Fountain coding lets the camera start late and miss frames.

-   :lucide-smartphone: **No app**

    ---

    The receiver is a static web page, and all decoding happens in the browser.

-   :lucide-lock: **Optional encryption**

    ---

    AES-256-GCM with a PBKDF2 key from your passphrase.

-   :lucide-check-check: **Verified output**

    ---

    A CRC-32 on every frame, then a SHA-256 prefix or GCM tag over the whole transfer.

-   :lucide-maximize: **Fits the terminal**

    ---

    The code is sized to the window, with an ASCII renderer for limited terminals.

</div>

## Quick start

Build the sender with Rust 1.88 or newer, or take a [release download](install.md).

```bash
git clone https://github.com/fabianwimberger/termbeam.git
cd termbeam
cargo build --release
./target/release/termbeam log.txt             # send a file
cat log.txt | ./target/release/termbeam -     # or read from stdin
./target/release/termbeam --encrypt log.txt   # ask for a passphrase first
```

Open the [hosted receiver](https://fabianwimberger.github.io/termbeam/) and tap **Start camera**.

!!! warning "Anyone who sees the screen can read it"

    Without a passphrase, a recording of the terminal holds the whole file. Use `--encrypt` for anything sensitive. See [Security](security.md).

## A closer look

=== "Received on a phone"

    ![The receiver on a phone after a transfer: the scanned code, a full progress bar and the recovered log](assets/phone-light.webp#only-light){ .phone }
    ![The receiver on a phone after a transfer: the scanned code, a full progress bar and the recovered log](assets/phone-dark.webp#only-dark){ .phone }

=== "Scanning on a desktop"

    ![The receiver on a desktop with the code in the camera view and 8 of 18 blocks solved](assets/desktop-light.webp#only-light)
    ![The receiver on a desktop with the code in the camera view and 8 of 18 blocks solved](assets/desktop-dark.webp#only-dark)

<p class="fine">Screenshots show a generated log, fed to the page through a simulated camera.</p>
