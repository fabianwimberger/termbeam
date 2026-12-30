---
icon: lucide/download
---

# Installation

The sender runs on the machine that has the file. The receiver is a web page, so there is nothing to install on the phone.

## 1. Get the sender

=== "Debian package"

    Download the `.deb` from [Releases](https://github.com/fabianwimberger/termbeam/releases) and install it:

    ```bash
    sudo apt install ./termbeam_0.1.0_amd64.deb
    ```

    The installer asks for a passphrase. See [Debian package](debian.md).

=== "Release archive"

    [Releases](https://github.com/fabianwimberger/termbeam/releases) also has a `.tar.gz` for x86-64 Linux and `SHA256SUMS` to check the download.

=== "From source"

    You need Rust 1.88 or newer, and a C compiler and build tools for the `zstd` and `rxing` crates.

    ```bash
    git clone https://github.com/fabianwimberger/termbeam.git
    cd termbeam
    cargo build --release # (1)!
    ```

    1.  Builds `target/release/termbeam` and `target/release/termbeam-decode`.

The commands below use `termbeam` from your `PATH`. From a source build, run `./target/release/termbeam`.

## 2. Check what will be sent

```bash
termbeam --info log.txt
```

It prints the parameters and exits without drawing anything:

```text
symbology: aztec
symbol: 45
capacity: 139
block_size: 102
k: 18
plain_len: 9913
compressed_len: 1759
...
fps: 12
grid: 80x26
```

`k` is the number of blocks the receiver has to solve.

## 3. Open the receiver

=== "Hosted"

    Open <https://fabianwimberger.github.io/termbeam/> on the phone or desktop.

=== "Local"

    From a clone of the repository:

    ```bash
    python3 -m http.server 8080 --bind 127.0.0.1 -d web # (1)!
    ```

    1.  Open `http://localhost:8080` on the same computer. A phone needs `web/` on an HTTPS host.

## 4. Send

```bash
termbeam log.txt
```

Tap **Start camera** and point it at the terminal. [Sending a file](guide.md) has the details.

<figure markdown="span">
  ![The receiver on a phone after a transfer, with the recovered log and a Download button](assets/phone-light.webp#only-light){ .phone }
  ![The receiver on a phone after a transfer, with the recovered log and a Download button](assets/phone-dark.webp#only-dark){ .phone }
  <figcaption>A finished transfer</figcaption>
</figure>
