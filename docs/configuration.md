---
icon: lucide/settings
---

# Configuration

## Sender flags

| Flag | Default | Description |
|------|---------|-------------|
| `--fps <N>` | `12` | Frames per second, `1` to `30` |
| `--symbol <N>` | auto | Symbol size in modules; auto stops at 45 |
| `--symbology <NAME>` | `aztec` | `aztec` or `qr` |
| `--module-scale <N>` | `1` | Draw each module at 1x or 2x cell size |
| `--renderer <MODE>` | `auto` | `auto`, `halfblock` (or `half-block`) or `ascii` |
| `--info` | off | Print the transfer parameters and exit |
| `-h`, `--help` / `-V`, `--version` | | Print help or version |

`auto` uses ASCII when the locale is not UTF-8 or `TERM=dumb`.

## Encryption flags

| Flag | Default | Description |
|------|---------|-------------|
| `--encrypt` | off | Encrypt, and prompt on `/dev/tty` if no passphrase is configured |
| `--no-encrypt` | off | Ignore a configured passphrase |
| `--password-file <FILE>` | none | Read the passphrase from the first line of a file |
| `--config <FILE>` | default files | Read `password = ...` from this file |

A passphrase from any of these turns encryption on. Passphrases are never accepted as command-line arguments.

`--config` and `--password-file` cannot be combined, and neither works with `--no-encrypt`.

## Passphrase config files

```ini
password = "your passphrase"
```

| Order | File |
|---|---|
| 1 | `$XDG_CONFIG_HOME/termbeam/termbeam.conf`, else `~/.config/termbeam/termbeam.conf` |
| 2 | `/etc/termbeam/termbeam.conf`, or the path in `TERMBEAM_SYSTEM_CONFIG` |

A password in the user file wins, and the system file is not read. A user file without a password falls back to the system file.

A default config that exists but cannot be read is an error, so a transfer never falls back to plaintext on its own. Use `--no-encrypt` to send plaintext on purpose.

Keep user config files at mode `0600`: they hold the passphrase in plain text.

??? info "Quoting rules"

    - Lines are `key = value`. Only `password` is used; other keys and `#` comment lines are ignored. Any other line is an error.
    - Unquoted values are trimmed. Single-quoted values are literal.
    - Double-quoted values decode `\\`, `\"`, `\n`, `\r` and `\t`.
    - Malformed quotes or escapes, and an empty password, are errors.

The encryption has not been independently audited. See [Security](security.md) for what it covers.
