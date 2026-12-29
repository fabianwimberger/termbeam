---
icon: lucide/terminal
---

# Terminal compatibility

The sender uses Unicode block glyphs and ANSI cursor control. It needs a
terminal that can display the chosen glyphs cleanly and redraw fast enough at
the selected frame rate.

## Compatibility matrix

| Environment | Notes |
|---|---|
| Linux SSH + xterm | Works with auto renderer (half-block on UTF-8). UTF-8 locale required. |
| Konsole | Works with half-block; supports truecolor and block glyphs. |
| gnome-terminal | Works with half-block; keep font size large enough for the camera. |
| kitty | Works with half-block; smooth at higher fps on fast links. |
| alacritty | Works with half-block; low latency. |
| tmux / screen | Set `TERM` to a 256-color or truecolor terminal; use `--renderer ascii` or `--module-scale 2` if glyph alignment is off. |
| Windows Terminal + PowerShell / OpenSSH | Works with half-block; use a UTF-8 capable font. |
| Legacy PowerShell 5.1 / conhost | Half-block alignment and ANSI support vary. Use `--renderer ascii` or `--module-scale 2`. |
| PuTTY | UTF-8 must be set; use `--renderer ascii` or `--module-scale 2` if blocks are broken. |
| Serial console / Linux console | Limited glyph coverage and slow redraw. Use `--renderer ascii` and a lower `--fps`. |

## Auto sizing

When `--symbol` is not given, the sender picks the largest valid symbol that
fits the terminal grid after a one-cell border, capped at 45 modules. The frame
payload capacity of the selected symbol (Aztec or QR) includes the frame
header, so `block_size = symbol_byte_capacity - header_len`. `header_len` is 37
bytes for unencrypted frames and 69 bytes for encrypted frames (32-byte
encryption metadata). If even the largest symbol that fits is too small to hold
a frame (at least 38 bytes unencrypted, 70 bytes encrypted), the sender exits
with an error instead of picking a smaller one; enlarge the window, use module
scale 1, or disable encryption for that transfer.

- Scale 1 (`--module-scale 1`, default) uses half-block cells: one module per
  column and two vertical modules per text row. Usable module grid is
  `(cols - 2) x (rows - 2) * 2`; a symbol of `W` by `H` modules occupies `W`
  columns and `ceil(H / 2)` rows plus the border.
- Scale 2 (`--module-scale 2`) draws every module as two columns and one full
  row (`██`/spaces), twice the cell footprint in each direction. Usable grid
  is `(cols - 2) / 2 x (rows - 2)`, so a symbol needs twice the columns and
  twice the rows in cells. Use it when the terminal font or relay makes
  single-cell modules hard to resolve, and make the window large enough.
- QR includes its mandatory 4-module quiet zone on every side in the fit check
  (symbol side + 8 modules); Aztec needs no quiet zone. `ascii` renderer always
  uses the two-column-per-module geometry, so it sizes like scale 2 even when
  `--module-scale 1` is set.

If a forced `--symbol` value is invalid for the chosen symbology, or the symbol
does not fit the current terminal grid, the CLI exits with an error showing the
required columns and rows instead of cropping the code. Enlarge the terminal,
lower `--symbol`, or change `--symbology`.

## Relays, VNC, RDP and screen sharing

The sender cannot detect AnyDesk, VNC, RDP or other relays. It only sees a
terminal. A relay adds latency and may drop redraws, so lower the frame rate and
density manually:

```bash
./target/release/termbeam --fps 6 --symbol 27 --module-scale 2 log.txt
```

- Try `--fps 6` to `--fps 8` over high-latency links.
- Use a smaller `--symbol` and `--module-scale 2` to make modules larger. With
  `--symbol 27 --module-scale 2` the terminal must be at least 56 columns by
  29 rows (including the one-cell border); use a larger window or a smaller
  symbol if the CLI reports that it does not fit.
- `--symbol` is validated against the symbology's size ladder: for Aztec valid
  sides include 15, 19, 23, 27, 31, 37, 41, 45; for QR valid sides are 21, 25,
  29, 33, 37, 41, 45.
- The sender does not build a backlog. If the terminal or relay cannot keep up,
  frames are skipped; skipping `seq` values is allowed by the protocol because
  an odd `seq` is always a fountain frame and the receiver only needs unique
  frames.

## Troubleshooting

| Symptom | Things to try |
|---|---|
| Phone cannot scan the code | Smaller `--symbol`, larger `--module-scale 2`, lower `--fps`, more screen contrast, less glare, clean the camera lens, fill more of the preview |
| Slow or laggy updates | Lower `--fps` (for example `6`), smaller `--symbol`, or both |
| Colors or blocks render wrong | Try `--renderer ascii`; check the terminal is UTF-8 and supports block glyphs |
| Error that the symbol does not fit | Enlarge the terminal window, lower `--symbol`, use a lower module scale, or pick a smaller symbology size |
| Error that the symbol is too small for a frame | Enlarge the window (scale 2 needs more rows), use `--module-scale 1`, use `--renderer half-block` on a UTF-8 terminal, or send unencrypted if encryption metadata does not fit |
| QR code not detected | Ensure the full quiet zone is visible and the terminal background is plain; QR requires a 4-module quiet zone |
| Transfer stalls near the end | Keep scanning; fountain frames cover missing blocks. Lower fps if frames change faster than the camera can resolve |
