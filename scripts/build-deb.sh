#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'MSGC'
Usage: scripts/build-deb.sh

Builds a Debian/Ubuntu package (.deb) containing termbeam and termbeam-decode
and writes it to dist/termbeam_<version>_<arch>.deb.

Environment:
  CARGO_TARGET_DIR       Cargo target directory (default: <repo>/target)
  TERMBEAM_TARGET_TRIPLE Optional Rust target triple for a cross-built binary
  DEB_ARCH               Override package architecture (default: detected)
  SOURCE_DATE_EPOCH      Release timestamp used in changelog.Debian.gz
  SKIP_BUILD=1           Package existing release binaries without rebuilding
MSGC
}

for arg in "$@"; do
    case "$arg" in
        -h|--help) usage; exit 0 ;;
        *) echo "error: unknown argument '$arg'" >&2; usage >&2; exit 2 ;;
    esac
done

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
VERSION="$(awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f&&/^version[[:space:]]*=/{gsub(/[" ]/,"",$3); print $3; exit}' "$ROOT/Cargo.toml")"
if [[ -z "$VERSION" ]]; then
    echo "error: could not read workspace version from Cargo.toml" >&2
    exit 1
fi

detect_arch() {
    local triple="${1:-}"
    case "$triple" in
        x86_64-*) echo "amd64"; return ;;
        aarch64-*) echo "arm64"; return ;;
        armv7-*|arm-*) echo "armhf"; return ;;
        i686-*) echo "i386"; return ;;
    esac
    case "$(uname -m)" in
        x86_64|amd64) echo "amd64" ;;
        aarch64|arm64) echo "arm64" ;;
        armv7l|armv7) echo "armhf" ;;
        i686|i386) echo "i386" ;;
        *) uname -m ;;
    esac
}

ARCH="${DEB_ARCH:-$(detect_arch "${TERMBEAM_TARGET_TRIPLE:-}")}"
if [[ -n "${TERMBEAM_TARGET_TRIPLE:-}" ]]; then
    BIN_DIR="$TARGET_DIR/${TERMBEAM_TARGET_TRIPLE}/release"
    BUILD_ARGS=(--target "$TERMBEAM_TARGET_TRIPLE")
else
    BIN_DIR="$TARGET_DIR/release"
    BUILD_ARGS=()
fi

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
    cargo build --locked --release -p termbeam -p termbeam-decode --bins \
        --manifest-path "$ROOT/Cargo.toml" "${BUILD_ARGS[@]}"
fi

for bin in termbeam termbeam-decode; do
    if [[ ! -x "$BIN_DIR/$bin" ]]; then
        echo "error: release binary missing: $BIN_DIR/$bin" >&2
        exit 1
    fi
done

MAX_GLIBC="2.35"

version_gt() {
    local IFS=.
    local -a left=($1) right=($2)
    local i n=${#left[@]}
    if (( ${#right[@]} > n )); then
        n=${#right[@]}
    fi
    for ((i = 0; i < n; i++)); do
        local l="${left[i]:-0}"
        local r="${right[i]:-0}"
        if (( 10#$l > 10#$r )); then
            return 0
        elif (( 10#$l < 10#$r )); then
            return 1
        fi
    done
    return 1
}

check_glibc_baseline() {
    local bin="$1" tool output versions version
    output=""
    if command -v readelf >/dev/null 2>&1 && \
        output="$(readelf --version-info "$bin" 2>/dev/null)"; then
        tool="readelf"
    elif command -v objdump >/dev/null 2>&1 && \
        output="$(objdump -T "$bin" 2>/dev/null)"; then
        tool="objdump"
    else
        echo "error: could not inspect GLIBC symbol versions in $bin with readelf or objdump" >&2
        exit 1
    fi
    versions="$(printf '%s\n' "$output" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/^GLIBC_//' | sort -u || true)"
    while IFS= read -r version; do
        [[ -n "$version" ]] || continue
        if version_gt "$version" "$MAX_GLIBC"; then
            echo "error: $bin requires GLIBC_$version, above the declared libc6 (>= $MAX_GLIBC) baseline (via $tool)" >&2
            exit 1
        fi
    done <<<"$versions"
}

for bin in termbeam termbeam-decode; do
    check_glibc_baseline "$BIN_DIR/$bin"
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/termbeam-deb.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
DATA="$WORK/data"
CONTROL="$WORK/control"
install -d -m 0755 "$DATA/usr/bin" \
    "$DATA/usr/share/doc/termbeam/docs" \
    "$DATA/usr/share/doc/termbeam/examples" \
    "$DATA/usr/share/doc/termbeam/web" \
    "$DATA/usr/share/doc/termbeam/vectors" \
    "$DATA/etc/termbeam" "$CONTROL"

install -m 0755 "$BIN_DIR/termbeam" "$DATA/usr/bin/termbeam"
install -m 0755 "$BIN_DIR/termbeam-decode" "$DATA/usr/bin/termbeam-decode"
install -m 0644 "$ROOT/README.md" "$DATA/usr/share/doc/termbeam/README.md"
install -m 0644 "$ROOT/PROTOCOL.md" "$DATA/usr/share/doc/termbeam/PROTOCOL.md"
install -m 0644 "$ROOT/LICENSE" "$DATA/usr/share/doc/termbeam/LICENSE"
install -m 0644 "$ROOT/CHANGELOG.md" "$DATA/usr/share/doc/termbeam/CHANGELOG.md"
install -m 0644 "$ROOT/CONTRIBUTING.md" "$DATA/usr/share/doc/termbeam/CONTRIBUTING.md"
install -m 0644 "$ROOT/CODE_OF_CONDUCT.md" "$DATA/usr/share/doc/termbeam/CODE_OF_CONDUCT.md"
install -m 0644 "$ROOT/SECURITY.md" "$DATA/usr/share/doc/termbeam/SECURITY.md"
install -m 0644 "$ROOT/web/README.md" "$DATA/usr/share/doc/termbeam/web/README.md"
install -m 0644 "$ROOT/vectors/README.md" "$DATA/usr/share/doc/termbeam/vectors/README.md"
install -m 0644 "$ROOT/packaging/deb/copyright" \
    "$DATA/usr/share/doc/termbeam/copyright"
for doc in "$ROOT"/docs/*.md; do
    [[ -f "$doc" ]] && install -m 0644 "$doc" "$DATA/usr/share/doc/termbeam/docs/$(basename "$doc")"
done
install -m 0644 "$ROOT/packaging/deb/termbeam.conf.example" \
    "$DATA/usr/share/doc/termbeam/examples/termbeam.conf.example"

if [[ -n "${SOURCE_DATE_EPOCH:-}" ]]; then
    CHANGELOG_DATE="$(date -u -R -d "@$SOURCE_DATE_EPOCH")"
else
    CHANGELOG_DATE="$(date -u -R)"
fi
{
    printf 'termbeam (%s) unstable; urgency=medium\n\n' "$VERSION"
    printf '  * Release %s.\n\n' "$VERSION"
    printf ' -- Fabian Wimberger <fabian.wimberger@proton.me>  %s\n' "$CHANGELOG_DATE"
} | gzip -n -9 > "$DATA/usr/share/doc/termbeam/changelog.Debian.gz"
chmod 0644 "$DATA/usr/share/doc/termbeam/changelog.Debian.gz"

cat > "$CONTROL/control" <<CONTROL_EOF
Package: termbeam
Version: $VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Maintainer: Fabian Wimberger <fabian.wimberger@proton.me>
Homepage: https://github.com/fabianwimberger/termbeam
Depends: libc6 (>= 2.35), libgcc-s1, passwd, debconf (>= 0.5) | debconf-2.0
Description: one-way optical file transfer from a terminal to a browser
 termbeam renders a log or text file as an animated Aztec or QR code in the
 terminal. A phone or desktop browser scans the screen privately and saves the
 recovered file without any network path between sender and receiver.
 .
 The package installs termbeam and termbeam-decode. When a transfer passphrase
 is provided during install, it is stored in /etc/termbeam/termbeam.conf
 (owned by root:termbeam, mode 0640), which enables AES-256-GCM encryption
 with PBKDF2-HMAC-SHA256 by default.
CONTROL_EOF

install -m 0755 "$ROOT/packaging/deb/config" "$CONTROL/config"
install -m 0755 "$ROOT/packaging/deb/postinst" "$CONTROL/postinst"
install -m 0755 "$ROOT/packaging/deb/postrm" "$CONTROL/postrm"
install -m 0644 "$ROOT/packaging/deb/templates" "$CONTROL/templates"

md5sums="$CONTROL/md5sums"
: > "$md5sums"
while IFS= read -r -d '' file; do
    rel="${file#"$DATA"/}"
    printf '%s  %s\n' "$(md5sum "$file" | cut -d' ' -f1)" "$rel" >> "$md5sums"
done < <(find "$DATA" -type f -print0 | sort -z)
chmod 0644 "$md5sums"

mkdir -p "$ROOT/dist"
DEB="$ROOT/dist/termbeam_${VERSION}_${ARCH}.deb"
rm -f "$DEB"
printf '2.0\n' > "$WORK/debian-binary"

tar -C "$CONTROL" --owner=0 --group=0 --numeric-owner --sort=name --mtime='@0' \
    -cf - . | gzip -n -9 > "$WORK/control.tar.gz"
tar -C "$DATA" --owner=0 --group=0 --numeric-owner --sort=name --mtime='@0' \
    -cf - . | gzip -n -9 > "$WORK/data.tar.gz"

(
    cd "$WORK"
    ar_help="$(ar --help 2>&1 || true)"
    if [[ "$ar_help" == *-D* ]]; then
        ar rcD "$DEB" debian-binary control.tar.gz data.tar.gz
    else
        ar rc "$DEB" debian-binary control.tar.gz data.tar.gz
    fi
)

echo "Built $DEB ($(stat -c %s "$DEB") bytes, arch $ARCH, version $VERSION)"
