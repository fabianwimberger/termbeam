---
icon: lucide/life-buoy
---

# Troubleshooting

## The phone cannot scan the code

The modules are too small for the camera, or the picture lacks contrast. Try a smaller `--symbol`, `--module-scale 2` or a lower `--fps`.

Fill more of the preview, clean the lens, avoid glare and use a plain terminal background.

## A QR code is not detected

QR needs its 4-module quiet zone. Make sure all of it is visible and the background is plain.

## Updates are slow or lag behind

The terminal or relay cannot keep up. Lower `--fps`, for example to `6`, or use a smaller `--symbol`.

## Blocks or colours look wrong

Check that the terminal uses UTF-8 and can draw block glyphs, or use `--renderer ascii`.

## "The symbol does not fit"

The window is too small for the symbol. Enlarge it, lower `--symbol`, use `--module-scale 1` or change `--symbology`.

## "The symbol is too small for a frame"

One symbol cannot hold the header and at least one byte. Enlarge the window, use `--module-scale 1`, or use `--renderer half-block` on a UTF-8 terminal. If only the encrypted header does not fit, send unencrypted.

## The transfer stalls near the end

Keep scanning: the XOR frames cover the missing blocks. Lower `--fps` if frames change faster than the camera can read them.

## The page asks for HTTPS

Browsers offer WebCrypto and the camera only over HTTPS or on `localhost`. See [Host the receiver](guide.md#host-the-receiver).

## The page reports a frame from a different transfer

The sender was restarted or another one is in view. Press **Start over**.
