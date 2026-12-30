---
icon: lucide/package
---

# Debian package

The package installs `/usr/bin/termbeam` and `/usr/bin/termbeam-decode` on Debian or Ubuntu.

## Install

=== "Release download"

    ```bash
    sudo apt install ./termbeam_0.1.0_amd64.deb
    ```

=== "Build it"

    ```bash
    scripts/build-deb.sh
    sudo apt install ./dist/termbeam_0.1.0_amd64.deb
    ```

    Building needs `ar`, `tar`, `gzip`, `md5sum` and `readelf` or `objdump`. Set `TERMBEAM_TARGET_TRIPLE` for a cross-built binary, `DEB_ARCH` to override the architecture, or `SKIP_BUILD=1` to package existing release binaries.

## Shared passphrase

The installer asks for a transfer passphrase. An empty answer leaves encryption off, and a fresh install then creates no config file.

A passphrase is stored as `password = "<escaped>"` in `/etc/termbeam/termbeam.conf`, owned by `root:termbeam` with mode `0640`. Passphrases containing newlines or carriage returns are rejected.

Members of the system group `termbeam` can read it. Add only the people who should share it:

```bash
sudo usermod -aG termbeam alice
```

## Change, upgrade or remove

| Action | What happens to the passphrase |
|---|---|
| Upgrade, including `dpkg -i` | Kept, unless you set a new one during the upgrade |
| `sudo dpkg-reconfigure termbeam` | Changes the `password` line and keeps other lines |
| Reconfigure with an empty answer | Cleared; the file is removed if only comments or blank lines remain |
| Purge | Config file and debconf data removed, and the `termbeam` group if empty |

## Install without prompts

Keep the passphrase off the command line and out of shell history.

=== "Prompt and pipe"

    ```bash
    IFS= read -rsp 'termbeam passphrase: ' pass
    printf '\n'
    printf 'termbeam termbeam/password password %s\n' "$pass" | sudo debconf-set-selections # (1)!
    unset pass
    sudo apt install ./termbeam_0.1.0_amd64.deb
    ```

    1.  Four fields: owner, question, type, value.

=== "Preseed file"

    Write this line to a file with mode `0600` using an editor, pass the file to `sudo debconf-set-selections` and remove it afterwards:

    ```text
    termbeam termbeam/password password <value>
    ```

=== "Environment"

    As a fallback, set `TERMBEAM_PASSWORD` in the installer environment. Load it from a protected secret source and unset it afterwards.
