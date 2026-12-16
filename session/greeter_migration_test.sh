#!/bin/sh
# Check the SDDM -> greetd migration on a laid-out machine.
#
# The migration runs on installed systems, where a mistake leaves nobody able to
# log in: it removes the only working login screen and enables a greeter whose
# pieces it did not verify. So the migration is run against a fake root, both
# with the whole login screen installed and with one piece missing, and the
# assertions are about which display manager is enabled afterwards.
#
# Usage: session/greeter_migration_test.sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
MIGRATION="$REPO_ROOT/migrations/system/1797357000.sh"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

fail=0
check() {
	if [ "$2" = "0" ]; then
		echo "ok    — $1"
	else
		echo "FAIL  — $1"
		fail=$((fail + 1))
	fi
}

# A machine installed before the switch: SDDM's link, its Toren theme, and the
# one-shot autologin an encrypted install carries.
lay_out() {
	root=$1
	mkdir -p "$root/etc" "$root/usr/bin" \
		"$root/usr/share/toren/session/greetd" \
		"$root/usr/share/toren/greeter" \
		"$root/etc/sv/greetd" \
		"$root/etc/runit/runsvdir/default" \
		"$root/etc/sddm.conf.d" \
		"$root/etc/sudoers.d" \
		"$root/var/db/xbps"
	printf 'ID=toren\n' >"$root/etc/os-release"
	printf '[terminal]\nvt = 7\n' >"$root/usr/share/toren/session/greetd/config.toml"
	printf 'greeter ALL=(root) NOPASSWD: /usr/bin/plymouth\n' \
		>"$root/usr/share/toren/session/greetd/sudoers"
	printf '# greetd\n' >"$root/etc/sv/greetd/run"
	for bin in greetd weston quickshell; do
		printf '#!/bin/sh\n' >"$root/usr/bin/$bin"
		chmod 0755 "$root/usr/bin/$bin"
	done
	for f in toren-greeter toren-session; do
		printf '#!/bin/sh\n' >"$root/usr/share/toren/session/$f"
		chmod 0755 "$root/usr/share/toren/session/$f"
	done
	printf 'import QtQuick\n' >"$root/usr/share/toren/greeter/shell.qml"
	ln -sf /etc/sv/sddm "$root/etc/runit/runsvdir/default/sddm"
	printf '[Theme]\nCurrent=toren\n' >"$root/etc/sddm.conf.d/10-toren.conf"
	printf '[Autologin]\nUser=toren\n' >"$root/etc/sddm.conf.d/20-toren-autologin.conf"
}

run_migration() {
	ROOT=$1 sh "$MIGRATION" >"$WORK/out" 2>"$WORK/err"
}

# ------------------------------------------------------- the complete machine
echo "--- checking the complete login screen"
OK_ROOT="$WORK/ok"
lay_out "$OK_ROOT"
rc=0; run_migration "$OK_ROOT" || rc=$?
check "the migration succeeds" $rc

grep -qx '\[initial_session\]' "$OK_ROOT/etc/greetd/config.toml"
check "the greetd configuration is installed" $?
grep -qx 'user = "toren"' "$OK_ROOT/etc/greetd/config.toml"
check "the SDDM autologin was carried over" $?
[ -L "$OK_ROOT/etc/runit/runsvdir/default/greetd" ]
check "greetd is enabled" $?
[ ! -e "$OK_ROOT/etc/runit/runsvdir/default/sddm" ]
check "the SDDM link is gone" $?
[ ! -e "$OK_ROOT/etc/sddm.conf.d/20-toren-autologin.conf" ]
check "the SDDM autologin file is gone" $?
[ -d "$OK_ROOT/var/lib/toren/greeter" ]
check "the login wallpaper directory exists" $?
mode=$(stat -c '%a' "$OK_ROOT/etc/sudoers.d/zz-toren-greeter" 2>/dev/null || echo missing)
[ "$mode" = "440" ]
check "the greeter's sudoers file is mode 0440" $?

# A second run must not append a second [initial_session].
rc=0; run_migration "$OK_ROOT" || rc=$?
check "the migration is idempotent" $rc
[ "$(grep -c '^\[initial_session\]$' "$OK_ROOT/etc/greetd/config.toml")" = "1" ]
check "the autologin section is not duplicated" $?

# --------------------------------------------------- one piece of the screen gone
echo "--- checking a login screen with a missing piece"
BROKEN_ROOT="$WORK/broken"
lay_out "$BROKEN_ROOT"
rm -f "$BROKEN_ROOT/usr/bin/quickshell"
rc=0; run_migration "$BROKEN_ROOT" || rc=$?
[ "$rc" -ne 0 ]
check "the migration fails when Quickshell is missing" $?
[ ! -e "$BROKEN_ROOT/etc/greetd/config.toml" ]
check "no greetd configuration is installed" $?
[ ! -L "$BROKEN_ROOT/etc/runit/runsvdir/default/greetd" ]
check "greetd is not enabled" $?
[ -L "$BROKEN_ROOT/etc/runit/runsvdir/default/sddm" ]
check "SDDM is still the login screen" $?
grep -q 'quickshell' "$WORK/err"
check "the failure names the missing piece" $?

# ------------------------------------------------------------ not a Toren system
echo "--- checking a machine that is not Toren"
OTHER_ROOT="$WORK/other"
lay_out "$OTHER_ROOT"
printf 'ID=void\n' >"$OTHER_ROOT/etc/os-release"
rc=0; run_migration "$OTHER_ROOT" || rc=$?
check "the migration leaves a non-Toren system alone" $rc
[ ! -e "$OTHER_ROOT/etc/greetd/config.toml" ]
check "nothing was installed" $?
[ -L "$OTHER_ROOT/etc/runit/runsvdir/default/sddm" ]
check "the existing login screen is untouched" $?

# ------------------------------------------------------------------ the summary
echo
if [ "$fail" -ne 0 ]; then
	echo "$fail greeter migration check(s) failed"
	exit 1
fi
echo "all greeter migration checks passed"
