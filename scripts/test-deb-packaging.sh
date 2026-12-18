#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/termbeam-deb-test.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

pass() { echo "ok: $*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }

sh -n "$ROOT/packaging/deb/config"
sh -n "$ROOT/packaging/deb/postinst"
sh -n "$ROOT/packaging/deb/postrm"
bash -n "$ROOT/scripts/build-deb.sh"
pass "shell syntax checks"

STUB="$TMP/bin"
LOG="$TMP/log"
mkdir -p "$STUB" "$LOG"
FAKE_CONF="$TMP/fake-confmodule"

cat > "$STUB/getent" <<'EOF'
#!/bin/sh
if [ "$1" = group ] && [ "$2" = termbeam ]; then
    if [ "${FAKE_GROUP_EXISTS:-0}" = 1 ]; then
        printf 'termbeam:x:999:%s\n' "${FAKE_GROUP_MEMBERS:-}"
        exit 0
    fi
    exit 2
fi
exit 2
EOF

cat > "$STUB/groupadd" <<'EOF'
#!/bin/sh
printf 'groupadd %s\n' "$*" >> "$FAKE_STUB_LOG/groupadd.log"
exit 0
EOF

cat > "$STUB/groupdel" <<'EOF'
#!/bin/sh
printf 'groupdel %s\n' "$*" >> "$FAKE_STUB_LOG/groupdel.log"
exit 0
EOF

cat > "$STUB/chown" <<'EOF'
#!/bin/sh
printf 'chown %s\n' "$*" >> "$FAKE_STUB_LOG/chown.log"
exit 0
EOF

chmod 0755 "$STUB/getent" "$STUB/groupadd" "$STUB/groupdel" "$STUB/chown"
export FAKE_STUB_LOG="$LOG"
export FAKE_GROUP_EXISTS=1
export FAKE_GROUP_MEMBERS=""

cat > "$FAKE_CONF" <<'EOF'
db_version() {
    printf 'db_version %s\n' "$*" >> "$FAKE_STUB_LOG/debconf.log"
    return 0
}
db_get() {
    case "$1" in
        termbeam/password) RET="${FAKE_DB_PASSWORD:-}" ;;
        termbeam/password_apply) RET="${FAKE_DB_APPLY:-false}" ;;
        *) RET="" ;;
    esac
    return 0
}
db_set() {
    if [ "$1" = termbeam/password_apply ]; then
        printf 'db_set apply %s\n' "$2" >> "$FAKE_STUB_LOG/debconf.log"
    else
        printf 'db_set %s\n' "$1" >> "$FAKE_STUB_LOG/debconf.log"
    fi
    return 0
}
db_fset() { return 0; }
db_input() {
    printf 'db_input %s\n' "$*" >> "$FAKE_STUB_LOG/debconf.log"
    return 0
}
db_go() { return 0; }
db_reset() {
    printf 'db_reset %s\n' "$*" >> "$FAKE_STUB_LOG/debconf.log"
    unset RET
    return 0
}
db_purge() {
    printf 'db_purge\n' >> "$FAKE_STUB_LOG/debconf.log"
    return 0
}
EOF

reset_logs() {
    rm -f "$LOG"/*.log
}

run_postinst() {
    local confdir="$1"
    local password="$2"
    local confmodule="${3:-$TMP/no-confmodule}"
    local apply="${4:-}"
    if [ -n "$apply" ]; then
        env -u DEBCONF_REDISPLAY -u FAKE_DB_PASSWORD \
            PATH="$STUB:$PATH" \
            TERMBEAM_CONFIG_DIR="$confdir" \
            TERMBEAM_DEBCONF_CONFMODULE="$confmodule" \
            TERMBEAM_PASSWORD="$password" \
            FAKE_DB_APPLY="$apply" \
            "$ROOT/packaging/deb/postinst" configure
    else
        env -u DEBCONF_REDISPLAY -u FAKE_DB_PASSWORD -u FAKE_DB_APPLY \
            PATH="$STUB:$PATH" \
            TERMBEAM_CONFIG_DIR="$confdir" \
            TERMBEAM_DEBCONF_CONFMODULE="$confmodule" \
            TERMBEAM_PASSWORD="$password" \
            "$ROOT/packaging/deb/postinst" configure
    fi
}

# 1. Fresh install without a passphrase must not create a config file.
reset_logs
C1="$TMP/c1"
mkdir -p "$C1"
run_postinst "$C1" ""
[[ ! -e "$C1/termbeam.conf" ]] || fail "empty install created termbeam.conf"
pass "empty install leaves no config file"

# 2. Password is written quoted, mode 0640, with group creation.
reset_logs
FAKE_GROUP_EXISTS=0
C2="$TMP/c2"
mkdir -p "$C2"
run_postinst "$C2" "s3cret pass"
FAKE_GROUP_EXISTS=1
[[ -f "$C2/termbeam.conf" ]] || fail "password install did not create config"
grep -Fx 'password = "s3cret pass"' "$C2/termbeam.conf" >/dev/null || fail "password line mismatch"
[[ "$(stat -c %a "$C2/termbeam.conf")" == "640" ]] || fail "config mode is not 0640"
grep -Fx 'groupadd --system termbeam' "$LOG/groupadd.log" >/dev/null || fail "groupadd not called"
grep -F 'chown root:termbeam ' "$LOG/chown.log" >/dev/null || fail "config not chowned to root:termbeam"
pass "password install writes quoted config as root:termbeam 0640"

# 3. Backslashes and double quotes are escaped for double-quoted config values.
reset_logs
C3="$TMP/c3"
mkdir -p "$C3"
run_postinst "$C3" 'a\b"c d'
grep -Fx 'password = "a\\b\"c d"' "$C3/termbeam.conf" >/dev/null || fail "escaping mismatch"
pass "backslashes and double quotes are escaped"

# 4. Newline passphrases are rejected without creating or changing config.
reset_logs
C4="$TMP/c4"
mkdir -p "$C4"
if run_postinst "$C4" $'line1\nline2' 2>"$TMP/newline.err"; then
    fail "newline passphrase was accepted"
fi
grep -q 'newline' "$TMP/newline.err" || fail "newline error message missing"
[[ ! -e "$C4/termbeam.conf" ]] || fail "newline passphrase created config"
pass "newline passphrase rejected"

# 5. Reconfigure with a new password updates the password line and keeps other edits.
reset_logs
C5="$TMP/c5"
mkdir -p "$C5"
cat > "$C5/termbeam.conf" <<'EOF'
# admin comment
custom = keep
password = "old"
# trailing comment
EOF
chmod 0640 "$C5/termbeam.conf"
run_postinst "$C5" 'new\pass"word'
grep -Fx '# admin comment' "$C5/termbeam.conf" >/dev/null || fail "admin comment lost"
grep -Fx 'custom = keep' "$C5/termbeam.conf" >/dev/null || fail "admin key lost"
grep -Fx '# trailing comment' "$C5/termbeam.conf" >/dev/null || fail "trailing comment lost"
grep -Fx 'password = "new\\pass\"word"' "$C5/termbeam.conf" >/dev/null || fail "new password mismatch"
[[ "$(grep -c '^[[:space:]]*password[[:space:]]*=' "$C5/termbeam.conf")" == "1" ]] || fail "duplicate password lines"
[[ "$(stat -c %a "$C5/termbeam.conf")" == "640" ]] || fail "updated config mode is not 0640"
pass "reconfigure updates password and preserves admin edits"

# 6. Empty reconfigure removes password but keeps other keys/comments.
reset_logs
C6="$TMP/c6"
mkdir -p "$C6"
cat > "$C6/termbeam.conf" <<'EOF'
# header
custom = keep
password = "old"
EOF
chmod 0640 "$C6/termbeam.conf"
run_postinst "$C6" "" "$FAKE_CONF" "true"
[[ -f "$C6/termbeam.conf" ]] || fail "config with other keys was removed"
grep -Fx 'custom = keep' "$C6/termbeam.conf" >/dev/null || fail "other key lost"
grep -Fx '# header' "$C6/termbeam.conf" >/dev/null || fail "comment lost"
if grep -Eq '^[[:space:]]*password[[:space:]]*=' "$C6/termbeam.conf"; then
    fail "password line still present"
fi
[[ "$(stat -c %a "$C6/termbeam.conf")" == "640" ]] || fail "cleared config mode changed"
pass "empty reconfigure clears password and keeps other keys"

# 7. Empty reconfigure removes a comments-only config instead of leaving an unreadable file.
reset_logs
C7="$TMP/c7"
mkdir -p "$C7"
cat > "$C7/termbeam.conf" <<'EOF'
# termbeam sender configuration
password = "old"
EOF
run_postinst "$C7" "" "$FAKE_CONF" "true"
[[ ! -e "$C7/termbeam.conf" ]] || fail "comments-only config was not removed"
pass "empty reconfigure removes password-only config"

# 8. Debconf path writes password and resets the debconf password.
reset_logs
C8="$TMP/c8"
mkdir -p "$C8"
env PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C8" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    TERMBEAM_PASSWORD="" FAKE_DB_PASSWORD="db pass" FAKE_DB_APPLY=true \
    "$ROOT/packaging/deb/postinst" configure
grep -Fx 'password = "db pass"' "$C8/termbeam.conf" >/dev/null || fail "debconf password not written"
grep -Fx 'db_reset termbeam/password' "$LOG/debconf.log" >/dev/null || fail "debconf password not reset"
pass "debconf password written and reset"

# 9. Upgrade skip marker (apply=false) preserves an existing config on empty value.
reset_logs
C9="$TMP/c9"
mkdir -p "$C9"
printf 'password = "keep"\n' > "$C9/termbeam.conf"
env PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C9" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    TERMBEAM_PASSWORD="" FAKE_DB_PASSWORD="" FAKE_DB_APPLY=false \
    "$ROOT/packaging/deb/postinst" configure
grep -Fx 'password = "keep"' "$C9/termbeam.conf" >/dev/null || fail "apply=false cleared existing config"
pass "config skip marker preserves existing password"

# 9b. Direct dpkg -i upgrade (config script not run) with unset/default-false marker preserves config.
reset_logs
C9B="$TMP/c9b"
mkdir -p "$C9B"
printf 'password = "keep"\n' > "$C9B/termbeam.conf"
run_postinst "$C9B" "" "$FAKE_CONF"
grep -Fx 'password = "keep"' "$C9B/termbeam.conf" >/dev/null || fail "unset apply marker cleared existing config"
pass "unset default-false apply marker preserves existing password"

# 9c. Direct dpkg -i upgrade with no confmodule also preserves config.
reset_logs
C9C="$TMP/c9c"
mkdir -p "$C9C"
printf 'password = "keep"\n' > "$C9C/termbeam.conf"
run_postinst "$C9C" ""
grep -Fx 'password = "keep"' "$C9C/termbeam.conf" >/dev/null || fail "missing confmodule cleared existing config"
pass "missing confmodule preserves existing password"

# 10. Config script marks skipped existing config so postinst does not clear it.
reset_logs
C10="$TMP/c10"
mkdir -p "$C10"
printf 'password = "keep"\n' > "$C10/termbeam.conf"
env -u DEBCONF_REDISPLAY PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C10" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    TERMBEAM_PASSWORD="" \
    "$ROOT/packaging/deb/config" configure
grep -Fx 'db_set apply false' "$LOG/debconf.log" >/dev/null || fail "config script did not set apply=false"
if grep -q '^db_input' "$LOG/debconf.log"; then
    fail "config script prompted for existing password"
fi
pass "config script skips prompt and sets apply marker"

# 10b. Config script sets apply=true when prompting, handling TERMBEAM_PASSWORD or redisplaying.
reset_logs
C10B="$TMP/c10b"
mkdir -p "$C10B"
env -u DEBCONF_REDISPLAY PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C10B" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    TERMBEAM_PASSWORD="" \
    "$ROOT/packaging/deb/config" configure
grep -Fx 'db_set apply true' "$LOG/debconf.log" >/dev/null || fail "config prompt did not set apply=true"
grep -q '^db_input high termbeam/password' "$LOG/debconf.log" || fail "config did not prompt for password"

reset_logs
env -u DEBCONF_REDISPLAY PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C10B" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    TERMBEAM_PASSWORD="env pass" \
    "$ROOT/packaging/deb/config" configure
grep -Fx 'db_set apply true' "$LOG/debconf.log" >/dev/null || fail "TERMBEAM_PASSWORD did not set apply=true"
grep -Fx 'db_set termbeam/password' "$LOG/debconf.log" >/dev/null || fail "TERMBEAM_PASSWORD not stored"

reset_logs
C10C="$TMP/c10c"
mkdir -p "$C10C"
printf 'password = "keep"\n' > "$C10C/termbeam.conf"
env DEBCONF_REDISPLAY=1 PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C10C" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    TERMBEAM_PASSWORD="" \
    "$ROOT/packaging/deb/config" configure
grep -Fx 'db_set apply true' "$LOG/debconf.log" >/dev/null || fail "redisplay config did not set apply=true"
grep -q '^db_input high termbeam/password' "$LOG/debconf.log" || fail "redisplay config did not prompt for password"
pass "config script sets apply=true on prompt, prefix password and redisplay"

# 11. Purge removes config, directory, purges debconf and removes an empty group.
reset_logs
C11="$TMP/c11"
mkdir -p "$C11"
printf 'password = "old"\n' > "$C11/termbeam.conf"
FAKE_GROUP_MEMBERS=""
env PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C11" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    "$ROOT/packaging/deb/postrm" purge
[[ ! -e "$C11" ]] || fail "purge left config directory"
grep -Fx 'db_purge' "$LOG/debconf.log" >/dev/null || fail "db_purge not called"
grep -Fx 'groupdel termbeam' "$LOG/groupdel.log" >/dev/null || fail "empty termbeam group not removed"
pass "purge removes config, directory, debconf data and empty group"

# 12. Purge keeps a non-empty termbeam group.
reset_logs
C12="$TMP/c12"
mkdir -p "$C12"
printf 'password = "old"\n' > "$C12/termbeam.conf"
FAKE_GROUP_MEMBERS="alice"
env PATH="$STUB:$PATH" \
    TERMBEAM_CONFIG_DIR="$C12" \
    TERMBEAM_DEBCONF_CONFMODULE="$FAKE_CONF" \
    "$ROOT/packaging/deb/postrm" purge
FAKE_GROUP_MEMBERS=""
if [[ -e "$LOG/groupdel.log" ]]; then
    fail "purge removed non-empty termbeam group"
fi
pass "purge keeps non-empty group"

echo "All packaging tests passed."
