---
icon: lucide/settings
---

# Configuration

## Sender flags

| Flag | Default | Description |
|------|---------|-------------|
| `--fps` | `12` | Frames per second, `1` to `30` |
| `--symbol` | auto | Symbol size in modules; auto stops at 45 |
| `--symbology` | `aztec` | `aztec` or `qr` |
| `--module-scale` | `1` | Draw each module at 1x or 2x cell size |
| `--renderer` | `auto` | `auto`, `half-block` or `ascii` |
| `--encrypt` | off | Encrypt, and prompt if no passphrase is configured |
| `--no-encrypt` | off | Ignore a configured passphrase |
| `--password-file` | none | Read the passphrase from the first line of a file |
| `--config` | auto | Read `password = ...` from this file |
| `--info` | off | Print the transfer parameters and exit |

## Passphrase configuration

A passphrase in `~/.config/termbeam/termbeam.conf` or
`/etc/termbeam/termbeam.conf` turns encryption on by default. The user file
wins, and a config that cannot be read is an error, so a transfer never falls
back to plaintext on its own:

```ini
password = "your passphrase"
```

The sender checks the user config before the system config; the system path can
be overridden with `TERMBEAM_SYSTEM_CONFIG`. See
[Encrypted transfers and config](guide.md#encrypted-transfers-and-config) for
quoting, precedence and password file details.

The encryption has not been independently audited; see
[Security and threat model](security.md) for what it covers.
