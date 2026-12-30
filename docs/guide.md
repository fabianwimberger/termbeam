---
icon: lucide/send
---

# Sending a file

## Send and receive

1.  Start the sender with a file, or pipe data into it. `--info` prints the transfer parameters first.

    === "File"

        ```bash
        termbeam log.txt
        termbeam --encrypt log.txt
        ```

    === "Pipe"

        ```bash
        journalctl -u myservice --no-pager | termbeam - --encrypt
        ```

2.  Open the receiver over HTTPS, or on `http://localhost` for local testing.
3.  Tap **Start camera** and allow access. Keep the whole code inside the preview and hold the phone steady. You can join at any frame.
4.  For an encrypted transfer, enter the passphrase. The page decrypts locally.
5.  **Download** or **Copy text**. The sender keeps looping until you press Ctrl-C.

An encrypted transfer from start to finish:

<video class="only-light" src="assets/encrypt-light.mp4" poster="assets/encrypt-light-poster.webp" autoplay muted loop playsinline controls aria-label="termbeam asks for a passphrase and draws the code. The receiver collects all blocks, asks for the same passphrase and shows the text"></video>
<video class="only-dark" src="assets/encrypt-dark.mp4" poster="assets/encrypt-dark-poster.webp" autoplay muted loop playsinline controls aria-label="termbeam asks for a passphrase and draws the code. The receiver collects all blocks, asks for the same passphrase and shows the text"></video>

Streaming needs a terminal on stdout. Without one, the sender exits before it asks for a passphrase or reads input. `--info` may be redirected.

Do not resize the window while sending: the code is sized once, at start.

## Make it faster or easier to scan

| Change | Effect |
|---|---|
| Larger terminal or larger `--symbol` | More bytes per frame, fewer frames |
| Smaller `--symbol` | Larger modules, more frames, more time |
| Lower `--fps` | Gives a slow camera time to read each frame |
| `--module-scale 2` | Square two-column modules; needs a larger window |
| Encryption | 69-byte header instead of 37, so more frames |

If the camera struggles, restart the sender with a smaller `--symbol`, a lower `--fps` or `--module-scale 2`, and press **Start over** on the page.

Each sender run picks a new session id. The page does not mix two runs: it warns about the new one until you press **Start over**.

## Without a live camera

**Use photo** accepts a picture or screenshot. Each photo adds only the frames it shows, so a transfer of more than one block needs several.

On a computer, the [PC decoder](decoder.md) reads images, a screenshot file or raw video frames.

## Host the receiver

Any static HTTPS host or reverse proxy can serve the `web/` directory as it is. There is no build step or backend.

Camera access and WebCrypto only work over HTTPS or on `localhost`. Over plain HTTP on another hostname, not even **Use photo** or an unencrypted transfer can be decoded. See [web/README.md](https://github.com/fabianwimberger/termbeam/blob/main/web/README.md).

## Limits

- Made for text and logs of moderate size. 16 MiB is a hard limit, not a practical size: screen time grows quickly.
- One-way only. There is no acknowledgement, retry request or delivery receipt.
- The filename, ownership and timestamps are not sent. The page saves a timestamped `.txt`, or `.bin` if it is not text.
- Without a passphrase there is no confidentiality or authentication. See [Security](security.md).
- Large payloads depend on screen size, camera quality, lighting and frame rate.
