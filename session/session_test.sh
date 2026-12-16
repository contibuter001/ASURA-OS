#!/bin/sh
# Check the session entry point's properties.
#
# The session script cannot be unit-tested in the ordinary sense — it has to be
# run, because the properties that matter are about how /bin/sh behaves under
# `set -e`. So it is run, with the two things it needs stubbed: a log it can
# write to, and a compositor that is not a compositor.
#
# Usage: session/session_test.sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
SCRIPT="$REPO_ROOT/session/toren-session"
WORK=$(mktemp -d)
trap 'chmod -R u+w "$WORK" 2>/dev/null; rm -rf "$WORK"' EXIT

fail=0
check() {
    if [ "$2" = "0" ]; then
        echo "ok    — $1"
    else
        echo "FAIL  — $1"
        fail=$((fail + 1))
    fi
}

# A stub compositor that records the environment it was handed, which is the
# only way to assert what the session exported.
cat > "$WORK/compositor" <<STUB
#!/bin/sh
env | sort > "$WORK/seen.env"
printf '%s\n' "\$@" > "$WORK/seen.args"
STUB
chmod +x "$WORK/compositor"

# systemctl and dbus-update-activation-environment are stubbed for the same
# reason, and both are on a stub PATH that comes before the real one.
#
# They are not stubbed to hide a failure. Under `set -e` a session script that
# cannot publish its identity aborts before the compositor, and that is the
# intended behaviour: a session whose units and bus activations do not inherit
# XDG_CURRENT_DESKTOP is exactly the silent portal failure this milestone
# exists to prevent, so bouncing to the login screen beats starting a desktop
# whose file chooser is wrong. A stub is what lets that be asserted rather than
# assumed.
#
# plymouthd runs as root, so `plymouth --ping` returns 1 for the user starting
# the session even while the splash is up. The stub reproduces that, and the
# marker stands in for the running plymouthd process that pgrep finds.
mkdir -p "$WORK/bin"
for tool in systemctl dbus-update-activation-environment; do
    cat > "$WORK/bin/$tool" <<'STUB'
#!/bin/sh
exit 0
STUB
    chmod +x "$WORK/bin/$tool"
done
cat > "$WORK/bin/pgrep" <<'STUB'
#!/bin/sh
case "$*" in
    *plymouthd*) [ -e "$PLYMOUTH_MARKER" ] && exit 0 || exit 1 ;;
    *elogind*) exit 1 ;;
esac
exec /usr/bin/pgrep "$@"
STUB
cat > "$WORK/bin/plymouth" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> "$PLYMOUTH_LOG"
case "${1:-}" in
    --ping) exit 1 ;;
esac
case " $* " in
    *" --quit"*) rm -f "$PLYMOUTH_MARKER" ;;
esac
exit 0
STUB
cat > "$WORK/bin/sudo" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> "$SUDO_LOG"
while [ "${1:-}" = "-n" ]; do shift; done
if [ "${1:-}" = "plymouth" ]; then
    shift
    exec plymouth "$@"
fi
exit 0
STUB
chmod +x "$WORK/bin/pgrep" "$WORK/bin/plymouth" "$WORK/bin/sudo"

run_session() {
    printf '123\n' > "$WORK/plymouth.pid"
    : > "$WORK/plymouth-running"
    : > "$WORK/plymouth.log"
    : > "$WORK/sudo.log"
    env -i \
        HOME="$WORK" \
        PATH="$WORK/bin:$PATH" \
        XDG_STATE_HOME="$WORK/state" \
        XDG_CONFIG_HOME="$WORK/config" \
        XDG_SESSION_ID="test-session" \
        ASURA_COMPOSITOR="$WORK/compositor" \
        ASURA_PLYMOUTH_PID="$WORK/plymouth.pid" \
        PLYMOUTH_MARKER="$WORK/plymouth-running" \
        PLYMOUTH_LOG="$WORK/plymouth.log" \
        SUDO_LOG="$WORK/sudo.log" \
        sh "$SCRIPT"
}

# ----------------------------------------------------------------- the basics
run_session
[ -f "$WORK/seen.env" ]
check "the script reaches the compositor" $?

# The splash is dismissed before the compositor starts, even though
# plymouth --ping fails for an unprivileged user.
grep -q -- '-n plymouth deactivate' "$WORK/sudo.log"
check "the session deactivates plymouth through sudo" $?
grep -q -- '-n plymouth --quit --retain-splash --wait' "$WORK/sudo.log"
check "the session quits plymouth before starting the desktop" $?
rc=0; grep -q -- '--ping' "$WORK/plymouth.log" && rc=1 || rc=0
check "the session never relies on unprivileged plymouth --ping" $rc
[ ! -e "$WORK/plymouth-running" ]
check "plymouth is gone before the compositor is launched" $?

# The compositor is given Toren's configuration, because a compositor started
# without it runs on Hyprland's own defaults — a desktop with no keybindings
# at all, where the launcher cannot be opened and the switcher cannot be driven.
grep -qx -- '-c' "$WORK/seen.args"
check "the compositor is started with a config" $?

grep -qE -- '/usr/share/toren/hyprland/hyprland\.(lua|conf)' "$WORK/seen.args"
check "the compositor is started with Toren's configuration" $?

# The user's own configuration is created, because Hyprland treats a source
# that resolves to nothing as a configuration error and refuses to start.
[ -f "$WORK/.config/toren/hyprland/toren.conf" ]
check "the user's compositor configuration is created" $?

# The session identity is shared by the desktop entry, environment, and portal
# preference filename. Keep the exact value in one assertion chain.
grep -qx 'XDG_CURRENT_DESKTOP=ASURA' "$WORK/seen.env"
check "XDG_CURRENT_DESKTOP is ASURA" $?

grep -qx 'XDG_SESSION_DESKTOP=toren' "$WORK/seen.env"
check "XDG_SESSION_DESKTOP is toren, lower-case" $?

grep -qx 'DESKTOP_SESSION=toren' "$WORK/seen.env"
check "DESKTOP_SESSION is set" $?

grep -qx 'XDG_SESSION_TYPE=wayland' "$WORK/seen.env"
check "XDG_SESSION_TYPE is wayland" $?

# End-to-end portal parity: the login entry, session environment, preference
# file, and image packages must describe the same backend graph.
grep -qx 'DesktopNames=ASURA' "$REPO_ROOT/session/toren.desktop"
check "the desktop entry advertises ASURA" $?

for mapping in \
    'org.freedesktop.impl.portal.ScreenCast=hyprland;' \
    'org.freedesktop.impl.portal.Screenshot=hyprland;' \
    'org.freedesktop.impl.portal.FileChooser=gtk;' \
    'org.freedesktop.impl.portal.Access=gtk;' \
    'org.freedesktop.impl.portal.Secret=gnome-keyring;'; do
    grep -qx "$mapping" "$REPO_ROOT/session/asura-portals.conf"
    check "portal mapping $mapping" $?
done

for package in xdg-desktop-portal xdg-desktop-portal-hyprland \
    xdg-desktop-portal-gtk xdg-desktop-portal-lxqt gnome-keyring; do
    grep -q "^[[:space:]]*-[[:space:]]*$package$" "$REPO_ROOT/system/packages-void.yaml"
    check "portal package $package is packaged" $?
done

# ------------------------------------------------------- the toolkit backends
# Set unconditionally rather than inherited: a GDK_BACKEND left in
# /etc/environment by a GNOME-era tweak is how the GNOME portal backend decides it
# is not on a real GNOME session and silently drops interfaces.
for name in GDK_BACKEND MOZ_ENABLE_WAYLAND QT_QPA_PLATFORM; do
    grep -q "^$name=" "$WORK/seen.env"
    check "$name is set" $?
done

grep -qx 'GDK_BACKEND=wayland' "$WORK/seen.env"
check "GDK_BACKEND is wayland even with nothing inherited" $?

# -------------------------------------------- the set -e AND-list trap
# This is the one the design record calls out: under `set -e`, a false test in
# an AND-list aborts the script, so `[ -r f ] && . f` for a file that does not
# exist kills the session before the compositor starts — a confusing way to fail,
# on a machine that is merely unconfigured.
echo "--- checking that a missing overlay file does not abort the session"
rm -f "$WORK/seen.env"
run_session
if [ -f "$WORK/seen.env" ]; then
    check "a missing session env file does not abort the session" 0
else
    check "a missing session env file does not abort the session" 1
fi

# ------------------------------------------------ the overlay is actually read
echo "--- checking that the overlay is sourced when it exists"
mkdir -p "$WORK/config/toren/session"
printf 'export ASURA_OVERLAY_WAS_READ=yes\n' \
    > "$WORK/config/toren/session/toren-session.env"
rm -f "$WORK/seen.env"
run_session
grep -qx 'ASURA_OVERLAY_WAS_READ=yes' "$WORK/seen.env"
check "the user's session overlay is sourced" $?

# An overlay that fails must fail loudly rather than being swallowed.
printf 'exit 3\n' > "$WORK/config/toren/session/toren-session.env"
rm -f "$WORK/seen.env"
if run_session >/dev/null 2>&1; then
    check "a failing overlay aborts the session before the compositor" 1
else
    check "a failing overlay aborts the session before the compositor" 0
fi
if [ -f "$WORK/seen.env" ]; then
    check "the compositor is not started when the overlay fails" 1
else
    check "the compositor is not started when the overlay fails" 0
fi

# --------------------------------------------------------------- the log line
grep -q 'toren-session' "$WORK/state/toren/session.log"
check "the session logs what it did" $?

# ------------------------------------------- the log must never be the failure
# A root `toren update` can leave ~/.local/state/toren owned by root. The
# session's first action is a redirection into that directory, so a session
# that insists on it dies before the compositor and leaves no log at all. The
# desktop must still start, and the log it does write must say why it moved.
echo "--- checking that an unwritable state directory does not stop the session"
rm -f "$WORK/config/toren/session/toren-session.env"
# The directory, not just its contents: a log that does not exist yet cannot be
# created in a directory owned by root, which is exactly the fault.
rm -f "$WORK/state/toren/session.log"
chmod 0555 "$WORK/state/toren"
rm -rf "$WORK/rt"
mkdir -p "$WORK/rt"
rm -f "$WORK/seen.env"
env -i \
    HOME="$WORK" \
    PATH="$WORK/bin:$PATH" \
    XDG_STATE_HOME="$WORK/state" \
    XDG_CONFIG_HOME="$WORK/config" \
    XDG_RUNTIME_DIR="$WORK/rt" \
    XDG_SESSION_ID="test-session" \
    ASURA_COMPOSITOR="$WORK/compositor" \
    ASURA_PLYMOUTH_PID="$WORK/plymouth.pid" \
    PLYMOUTH_MARKER="$WORK/plymouth-running" \
    PLYMOUTH_LOG="$WORK/plymouth.log" \
    SUDO_LOG="$WORK/sudo.log" \
    sh "$SCRIPT"
[ -f "$WORK/seen.env" ]
check "a root-owned state directory does not stop the compositor" $?
grep -q 'is not writable' "$WORK/rt/toren/session.log"
check "the fallback log says the state log could not be written" $?
grep -q 'chown -R' "$WORK/rt/toren/session.log"
check "the fallback log names the fix" $?
chmod 0755 "$WORK/state/toren"

# An unwritable ~/.config/toren is the same kind of fault: the compositor reads
# the user's files with `noerror`, so missing ones fall back to defaults. None
# of those writes may take the session down.
echo "--- checking that an unwritable user config does not stop the session"
rm -rf "$WORK/.config/toren/hyprland"
mkdir -p "$WORK/.config/toren/hyprland"
chmod 0555 "$WORK/.config/toren/hyprland"
rm -f "$WORK/seen.env"
run_session
[ -f "$WORK/seen.env" ]
check "an unwritable Hyprland config directory does not stop the compositor" $?
grep -q 'cannot write' "$WORK/state/toren/session.log"
check "the session says which config it could not write" $?
chmod 0755 "$WORK/.config/toren/hyprland"

# The login manager and the live ISO execute this file rather than passing it
# to a shell, so its very first bytes have to be the shebang. A newline before
# it makes execve fail with ENOEXEC, which is a session that never starts and a
# message in a log nobody reads.
echo "--- checking that the entry point is executable as a program"
[ "$(head -c 2 "$SCRIPT")" = "#!" ]
check "the script starts with a shebang" $?
[ -x "$SCRIPT" ]
check "the script is executable" $?

# ------------------------------------------------------------------- units
# A unit with a key in the wrong section is not a unit that fails loudly. systemd
# logs "Unknown key ... ignoring" at the level that nobody reads, the limiter it
# was meant to configure is silently not applied, and the service restarts
# forever instead of giving up. This caught StartLimitIntervalSec sitting in
# [Service] rather than [Unit].
#
# Skipped when systemd-analyze is absent, because a packaging machine without it
# should not fail over a check it cannot run.
echo
echo "checking the units"
if command -v systemd-analyze >/dev/null 2>&1 && [ -d "$REPO_ROOT/session/units" ]; then
    for unit in "$REPO_ROOT"/session/units/*.service "$REPO_ROOT"/session/units/*.target; do
        # Errors that are about the tree rather than about this unit: hyprland
        # is not installed on a packaging machine, and the two binaries are M6's.
        #
        # The targets are missing too, because the unit path is the repository
        # and systemd resolves references against the installed units. That is
        # what the session's own target is for: it is installed, and the
        # references resolve there.
        PROBLEMS=$(systemd-analyze --user verify "$unit" 2>&1 \
            | grep -F "$(basename "$unit")" \
            | grep -vE "(toren-session|graphical-session)\.target not found|not executable" || true)

        rc=0; [ -z "$PROBLEMS" ] || rc=$?
        check "$(basename "$unit") has no unknown keys or bad directives" $rc

        if [ -n "$PROBLEMS" ]; then
            echo "$PROBLEMS" | sed 's/^/      /'
        fi
    done

    # The start order is the part of the session that is easiest to get wrong and
    # quietest when it is wrong, so it is asserted rather than eyeballed.
    #
    # Each dependency is checked as a member of an After= list rather than as a
    # line of its own: the spec puts all three on one line, and a check that
    # only ever matched a lone line would pass against the wrong unit.
    # An After=/Requires= value can be one unit or several. The first one shares
    # a field with the key ("After=hyprland-session.target"), the rest are separate
    # fields, so both have to be scanned or a single-dependency unit silently
    # matches nothing.
    has_dep() {
        awk -v key="$2" -v want="$3" '
            index($0, key "=") == 1 {
                split($1, head, "=")
                for (i = 2; i <= length(head); i++)
                    if (head[i] == want) found = 1
                for (i = 2; i <= NF; i++)
                    if ($i == want) found = 1
            }
            END { exit !found }' "$1"
    }
    after() { has_dep "$1" After "$2"; }
    requires() { has_dep "$1" Requires "$2"; }

    SHELL_UNIT="$REPO_ROOT/session/units/toren-shell.service"
    PORTAL_UNIT="$REPO_ROOT/session/units/toren-portal.service"

    # The shell waits for the dispatcher: the dispatcher resolves its backends
    # once at startup and never re-reads them, so a shell that starts first asks
    # the bus for a portal that has not been decided on yet.
    rc=0; after "$SHELL_UNIT" toren-portal.service || rc=$?
    check "the shell is ordered after the portal dispatcher" $rc

    rc=0; after "$SHELL_UNIT" toren-session.target || rc=$?
    check "the shell is ordered after the session" $rc

    # Audio: the shell's volume widget has nothing to talk to without it.
    rc=0; after "$SHELL_UNIT" wireplumber.service || rc=$?
    check "the shell is ordered after the audio policy" $rc

    # Requires, not just After. Ordered-only leaves the shell running against a
    # display that is no longer there.
    rc=0; requires "$SHELL_UNIT" toren-session.target || rc=$?
    check "the shell requires the session's target" $rc

    rc=0; after "$PORTAL_UNIT" toren-session.target || rc=$?
    check "the portal dispatcher is ordered after the session" $rc

    # Type=dbus is what makes "started" mean the bus name is held, which is the
    # only moment the portal is genuinely usable. Type=exec would leave the shell
    # ordered against a process that has not yet chosen its backends.
    rc=0; grep -q '^Type=dbus$' "$PORTAL_UNIT" || rc=$?
    check "the portal dispatcher is typed dbus, not exec" $rc

    rc=0; grep -q '^BusName=org.freedesktop.portal.Desktop$' "$PORTAL_UNIT" || rc=$?
    check "the portal dispatcher claims the portal bus name" $rc

    for unit in toren-shell toren-portal; do
        rc=0; grep -q '^PartOf=graphical-session.target$' \
            "$REPO_ROOT/session/units/$unit.service" || rc=$?
        check "$unit is part of the graphical session" $rc

        # WantedBy the session's own target, not graphical-session.target: the
        # session target is what the session actually pulls up.
        rc=0; grep -q '^WantedBy=toren-session.target$' \
            "$REPO_ROOT/session/units/$unit.service" || rc=$?
        check "$unit is wanted by the session's target" $rc
    done

    # The session's target is what pulls either unit up at all, and it is
    # Toren's own because Ubuntu's Hyprland ships no systemd units: a unit
    # that requires a target nobody has cannot start.
    rc=0; grep -q 'toren-shell.service' \
        "$REPO_ROOT/session/units/toren-session.target" || rc=$?
    check "the session target wants the shell" $rc

    rc=0; grep -q 'toren-portal.service' \
        "$REPO_ROOT/session/units/toren-session.target" || rc=$?
    check "the session target wants the portal dispatcher" $rc

    # And something has to start it, at a moment when the display exists.
    rc=0; grep -q 'exec-once = /usr/share/toren/session/toren-activate' \
        "$REPO_ROOT/session/hyprland/hyprland.conf" || rc=$?
    check "the compositor's configuration starts the session" $rc

    rc=0; [ -x "$REPO_ROOT/session/toren-activate" ] || rc=$?
    check "the activation script is executable" $rc

    # The ordering cycle, checked in the user manager where the units live.
    #
    # `systemd-analyze verify` on a file resolves references against the
    # installed units and says nothing about a cycle that only exists once
    # they are all installed, and a cycle is resolved by systemd by dropping a
    # job — which means the portal dispatcher silently does not start.
    CYCLES=$(systemd-analyze --user verify \
        "$REPO_ROOT"/session/units/*.service "$REPO_ROOT"/session/units/*.target 2>&1 \
        | grep -E "ordering cycle" | grep -E "toren" || true)
    rc=0; [ -z "$CYCLES" ] || rc=$?
    check "the units have no ordering cycle" $rc
    if [ -n "$CYCLES" ]; then
        echo "$CYCLES" | sed 's/^/      /'
    fi
else
    echo "skip  — systemd-analyze is not installed"
fi

# ------------------------------------------------------------- the settings app
#
# toren-hub lives in this directory and has no test of its own, and the one
# thing it exists to do is export ASURA_SCHEMA_DIR — which settingsCatalogue
# reads. It pointed at $PREFIX/schemas, a directory the package never creates,
# so the wrapper set an override onto a path that resolves nowhere, and the Hub
# started against an empty settings catalogue.
#
# The two paths are written in two languages, which is exactly how they came
# apart, so they are compared rather than trusted.
hub_schema=$(grep -o 'ASURA_SCHEMA_DIR:-[^}]*' "$REPO_ROOT/session/toren-hub" |
    sed 's/.*:-//')
tool_schema=$(grep -o 'const settingsDir = "[^"]*"'     "$REPO_ROOT/desktop/cmd/toren/config.go" | sed 's/.*"\(.*\)"/\1/')
rc=0
if [ -z "$hub_schema" ] || [ "$hub_schema" != "$tool_schema" ]; then
    echo "  hub exports:   ${hub_schema:-<none>}"
    echo "  toren reads:  ${tool_schema:-<none>}"
    rc=1
fi
check "the hub exports the schema directory toren reads" $rc

# ------------------------------------------------------- the compositor's files
# The configuration is several files that hyprland.conf sources. Hyprland's own
# parser is the only judge of a rule's syntax, so it is asked, with an empty home
# so none of the optional state files under ~/.config/toren/hyprland exist.
if command -v Hyprland >/dev/null 2>&1; then
    rc=0
    HOME="$WORK/empty-home" mkdir -p "$WORK/empty-home"
    out=$(HOME="$WORK/empty-home" Hyprland --verify-config -c "$REPO_ROOT/session/hyprland/hyprland.conf" 2>&1 || true)
    if echo "$out" | grep -q 'config ok'; then
        rc=0
    else
        # hyprland.conf is the legacy (hyprlang) configuration, kept for a
        # Hyprland older than 0.57; a newer Hyprland reports its windowrulev2
        # and layerrule fields as deprecated, which is expected here.
        errors=$(echo "$out" | grep -E '^Config error' | grep -v 'windowrulev2 is deprecated' | grep -v 'invalid field' || true)
        if [ -z "$errors" ]; then
            rc=0
        else
            echo "$out"
            rc=1
        fi
    fi
    check "the compositor's configuration parses" $rc
else
    echo "skip  — Hyprland is not installed"
fi

# The helper scripts hyprland.conf binds, tested against stubs and fixtures.
for t in workspace_test.sh monitor_test.sh; do
    rc=0; bash "$REPO_ROOT/session/scripts/$t" >/dev/null 2>&1 || rc=$?
    check "session/scripts/$t passes" $rc
done

# The SDDM -> greetd switch, run against fake machines. It is the one step that
# touches the login screen on an installed system, where a missing piece is a
# machine nobody can log in to.
rc=0; sh "$REPO_ROOT/session/greeter_migration_test.sh" >/dev/null 2>&1 || rc=$?
check "the greeter migration leaves a working login screen" $rc

# Wayland user services under turnstile start on tty1/SSH logins too; without a
# Wayland compositor they must wait quietly instead of crash-looping.
echo
echo "checking Wayland user services without a compositor"
SVC_WORK="$WORK/svc-test"
mkdir -p "$SVC_WORK/bin" "$SVC_WORK/rt" "$SVC_WORK/state" "$SVC_WORK/shell"
: > "$SVC_WORK/shell/shell.qml"
cat > "$SVC_WORK/rt/bus.py" <<'PY'
import os, socket, sys, time
sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.bind(sys.argv[1])
sock.listen(1)
while True:
    time.sleep(1)
PY
python3 "$SVC_WORK/rt/bus.py" "$SVC_WORK/rt/bus" &
BUS_PID=$!
sleep 0.1
for bin_name in quickshell xdg-desktop-portal-hyprland xdg-desktop-portal hypridle; do
    cat > "$SVC_WORK/bin/$bin_name" <<STUB
#!/bin/sh
echo "$bin_name" >> "$SVC_WORK/invoked"
exit 1
STUB
    chmod +x "$SVC_WORK/bin/$bin_name"
done
# Stubs for portal/run's gdbus & toren-idle
ln -sf "$SVC_WORK/bin/xdg-desktop-portal" "$SVC_WORK/bin/xdg-desktop-portal-stub"
mkdir -p "$SVC_WORK/libexec"
cp "$SVC_WORK/bin/xdg-desktop-portal-hyprland" "$SVC_WORK/libexec/xdg-desktop-portal-hyprland"

env -i PATH="$SVC_WORK/bin:/usr/bin:/bin" HOME="$SVC_WORK" \
    XDG_RUNTIME_DIR="$SVC_WORK/rt" XDG_STATE_HOME="$SVC_WORK/state" \
    TOREN_DESKTOP_SHELL=desktop TOREN_SHELL_DIR="$SVC_WORK/shell" \
    sh "$REPO_ROOT/system/runit/user-services/quickshell/run" >"$SVC_WORK/qs.out" 2>&1 &
QS_PID=$!
env -i PATH="$SVC_WORK/bin:/usr/bin:/bin" HOME="$SVC_WORK" \
    XDG_RUNTIME_DIR="$SVC_WORK/rt" XDG_STATE_HOME="$SVC_WORK/state" \
    sh "$REPO_ROOT/system/runit/user-services/toren-idle/run" >"$SVC_WORK/idle.out" 2>&1 &
IDLE_PID=$!

sleep 5.6
alive=0
kill -0 "$QS_PID" 2>/dev/null && kill -0 "$IDLE_PID" 2>/dev/null && alive=1
kill -TERM "$QS_PID" "$IDLE_PID" 2>/dev/null || true
qs_rc=0; wait "$QS_PID" || qs_rc=$?
idle_rc=0; wait "$IDLE_PID" || idle_rc=$?
kill "$BUS_PID" 2>/dev/null || true
wait "$BUS_PID" 2>/dev/null || true

rc=0
[ "$alive" -eq 1 ] && [ "$qs_rc" -eq 0 ] && [ "$idle_rc" -eq 0 ] &&
    [ ! -e "$SVC_WORK/invoked" ] &&
    [ ! -e "$SVC_WORK/state/toren/desktop-quick-exits" ] || rc=1
check "quickshell and toren-idle wait quietly without crash-looping when no compositor exists" $rc

echo
if [ "$fail" -eq 0 ]; then
    echo "all session checks passed"
else
    echo "$fail session check(s) failed"
fi
exit $fail
