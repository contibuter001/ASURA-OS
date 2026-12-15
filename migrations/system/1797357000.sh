#!/bin/sh
echo "Switch the login screen from SDDM to greetd and Toren's Quickshell greeter"

# Installed Toren systems used SDDM with a Wayland theme. The login screen is
# now greetd, with session/toren-greeter drawing the Quickshell surface, so the
# files and the service link have to move. The SDDM package itself is left
# installed: removing a package from a migration is a bigger change than this
# one is, and nothing starts it once its service link is gone.
#
# This runs after apply-repo.sh has installed the new tree and the greetd
# package, so the files below exist. It deliberately restarts nothing: greetd
# has a Pdeathsig on the running session, and `sv restart greetd` from inside
# the desktop would end the session the migration is running in. The next boot
# starts greetd.

ROOT="${ROOT:-}"

# Only touch installed Toren systems, never the live ISO or Void adoptions.
[ ! -f "$ROOT/etc/toren-live" ] || exit 0
if [ ! -f "$ROOT/etc/os-release" ] || ! grep -qx 'ID=toren' "$ROOT/etc/os-release"; then
	exit 0
fi

CONFIG="$ROOT/usr/share/toren/session/greetd/config.toml"
SUDOERS="$ROOT/usr/share/toren/session/greetd/sudoers"
[ -f "$CONFIG" ] || exit 0
[ -x "$ROOT/usr/bin/greetd" ] || {
	echo "greetd is not installed; leaving the login screen alone" >&2
	exit 1
}

# A machine that already runs another display manager keeps it. Only switch
# away from SDDM, or finish a switch that stopped halfway.
switch=0
if [ -e "$ROOT/etc/runit/runsvdir/default/sddm" ] || [ -f "$ROOT/etc/sddm.conf.d/10-toren.conf" ]; then
	switch=1
fi
if [ -f "$ROOT/etc/greetd/config.toml" ]; then
	switch=1
fi
for dm in gdm lightdm lxdm emptty; do
	if [ -e "$ROOT/etc/runit/runsvdir/default/$dm" ]; then
		switch=0
	fi
done
[ "$switch" -eq 1 ] || exit 0

mkdir -p "$ROOT/etc/greetd"
install -m 0644 "$CONFIG" "$ROOT/etc/greetd/config.toml"

# Toren's image uses seatd. Void's greetd package puts _greeter in video only,
# so give the greeter's Weston the seat socket too; the wrapper still falls
# back to logind when it cannot get one.
if [ -z "$ROOT" ] && grep -q '^_greeter:' /etc/passwd 2>/dev/null; then
	usermod -aG _seatd _greeter 2>/dev/null || true
fi

# An encrypted system came up through LUKS and then straight into the desktop
# through SDDM's one-shot autologin. greetd's [initial_session] has the same
# once-per-boot behaviour (its runfile is /run/greetd.run), so carry the user
# over rather than asking for the same password twice.
AUTOLOGIN="$ROOT/etc/sddm.conf.d/20-toren-autologin.conf"
if [ -f "$AUTOLOGIN" ] && ! grep -qx '\[initial_session\]' "$ROOT/etc/greetd/config.toml"; then
	user=$(sed -n 's/^User=//p' "$AUTOLOGIN" 2>/dev/null | head -n 1)
	case "$user" in
		'' | *[!A-Za-z0-9_.-]*) user="" ;;
	esac
	if [ -n "$user" ]; then
		cat >>"$ROOT/etc/greetd/config.toml" <<GREETDAUTOLOGIN

[initial_session]
command = "/usr/share/toren/session/toren-session"
user = "$user"
GREETDAUTOLOGIN
	fi
fi

if [ -f "$SUDOERS" ]; then
	install -m 0440 "$SUDOERS" "$ROOT/etc/sudoers.d/zz-toren-greeter"
fi

mkdir -p "$ROOT/etc/runit/runsvdir/default"
rm -f "$ROOT/etc/sv/greetd/down"
ln -sf /etc/sv/greetd "$ROOT/etc/runit/runsvdir/default/greetd"
rm -f "$ROOT/etc/runit/runsvdir/default/sddm"
rm -f "$ROOT/etc/sddm.conf.d/10-toren.conf" "$ROOT/etc/sddm.conf.d/20-toren-autologin.conf"
# The old theme is dead content: nothing reads it now, and apply-repo no
# longer ships a replacement for it. The sddm package itself stays installed.
rm -rf "$ROOT/usr/share/toren/session/sddm"
exit 0
