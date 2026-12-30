---
icon: lucide/monitor
---

# PC decoder

`termbeam-decode` receives a transfer on a computer, without a phone or browser. It reads Aztec and QR codes and verifies the result the same way.

## Input modes

Use one per run.

=== "Images"

    ```bash
    termbeam-decode -o log.txt shot-1.png shot-2.png
    ```

    Decodes PNG and JPEG files in one pass. Add `--repeat` to cycle through them until complete, with `--timeout` for images that cannot complete it.

=== "Watched screenshot"

    ```bash
    termbeam-decode --watch /tmp/termbeam-shot.png -o received.txt
    ```

    Reads each new version of the file. Capture it with any tool that overwrites it, every 100-300 ms, for example:

    ```bash
    spectacle -b -n -o /tmp/termbeam-shot.tmp && mv /tmp/termbeam-shot.tmp /tmp/termbeam-shot.png
    ```

    Partial or non-image writes are retried on the next poll.

=== "Raw frames"

    ```bash
    ffmpeg -i recording.mp4 -f rawvideo -pix_fmt rgb24 - \
      | termbeam-decode --raw 1920x1080 -o received.txt
    ```

    Reads raw RGB24 frames of the given size from stdin, also from `ffmpeg -f x11grab`.

## Options

| Flag | Default | Meaning |
|---|---|---|
| `-o`, `--output <FILE>` | stdout | Output file, `-` is stdout |
| `--watch <FILE>` | off | Poll a screenshot file |
| `--raw <WxH>` | off | Read raw RGB24 frames from stdin |
| `--repeat` | off | Cycle through image inputs |
| `--timeout <SECONDS>` | none | Stop if incomplete (`--watch`, `--repeat`, `--raw`) |
| `--poll-ms <N>` | `50` | Poll interval for `--watch` |
| `--password-file <FILE>` | none | Decrypt with the first line of the file |
| `--config <FILE>` | none | Decrypt with `password = ...` from the file |
| `-h`, `--help` / `-V`, `--version` | | Print help or version |

Progress goes to stderr.

## Output file

The file is written only after the transfer is complete and verified. It is created as a temporary file with a random suffix in the same directory (mode `0600` on Unix), synced and renamed into place. A failed write removes the temporary file and leaves an existing target untouched.
