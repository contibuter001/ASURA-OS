#!/bin/sh
# Check the greeter's properties.
#
# The greeter is the one thing on the machine whose failure is unrecoverable: a
# login screen that does not come up is a machine nobody can get into. So the
# property under test is not "does it pick the right mode" — that is a nicety —
# it is "does it come up anyway". Every branch that fails has to fall back to
# plain Weston rather than exit.
#
# The wrapper is run rather than unit-tested, for the same reason toren-session
# is: the properties are about how /bin/sh behaves, and the only way to know
# that is to run it.
#
# Usage: session/greeter_test.sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
GREETER="$REPO_ROOT/session/toren-greeter"
GREETD="$REPO_ROOT/session/greetd"
SURFACE="$REPO_ROOT/session/greeter"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
# Keep the greeter's private runtime directories inside the test directory
# instead of polluting the real /tmp.
TMPDIR="$WORK/tmp"
export TMPDIR
mkdir -p "$TMPDIR"
TEST_UID=$(/usr/bin/id -u)
# The wrapper's own default path is what the sudoers grant names.
unset TOREN_BIN

fail=0
check() {
    if [ "$2" = "0" ]; then
        echo "ok    — $1"
    else
        echo "FAIL  — $1"
        fail=$((fail + 1))
    fi
}

# A stub weston that records how it was called and hands back the config it was
# given, so a check can assert on the file the greeter actually wrote.
cat > "$WORK/weston" <<'STUB'
#!/bin/sh
echo "$@" > "$WESTON_ARGS"
printf '%s\n' "${LIBSEAT_BACKEND:-}" > "$WORK_LIBSEAT"
printf '%s\n' "${TOREN_GREETER_WALLPAPER:-}" > "$WORK_WALLPAPER"
printf '%s\n' "${XDG_RUNTIME_DIR:-}" > "$WORK_RUNTIME"
case "$1" in
    --config=*) cat "${1#--config=}" > "$WESTON_CONFIG" ;;
esac
STUB
chmod +x "$WORK/weston"

# Stubs for what the greeter consults before Weston: process lookup, plymouth
# and sudo. `plymouth --ping` fails for an unprivileged user (the daemon is
# root), so the plymouth stub reproduces that instead of hiding it.
mkdir -p "$WORK/bin"
cat > "$WORK/bin/pgrep" <<STUB
#!/bin/sh
case "\$*" in
    *plymouthd*) [ -e "$WORK/plymouth-running" ] && exit 0 || exit 1 ;;
    *elogind*) [ -e "$WORK/elogind-running" ] && exit 0 || exit 1 ;;
esac
exit 1
STUB
cat > "$WORK/bin/plymouth" <<STUB
#!/bin/sh
printf '%s\n' "\$*" >> "$WORK/plymouth"
case "\${1:-}" in
    --ping) exit 1 ;;
esac
exit 0
STUB
cat > "$WORK/bin/sudo" <<STUB
#!/bin/sh
printf '%s\n' "\$*" >> "$WORK/sudo"
exit 0
STUB
cat > "$WORK/bin/id" <<STUB
#!/bin/sh
if [ "\${1:-}" = "-u" ] && [ -n "\${STUB_UID:-}" ]; then
    printf '%s\n' "\$STUB_UID"
    exit 0
fi
exec /usr/bin/id "\$@"
STUB
chmod +x "$WORK/bin/pgrep" "$WORK/bin/plymouth" "$WORK/bin/sudo" "$WORK/bin/id"
cat > "$WORK/quickshell" <<'STUB'
#!/bin/sh
exit 0
STUB
chmod +x "$WORK/quickshell"
: > "$WORK/shell.qml"

# A stub modetest whose output is supplied per case.
make_modetest() {
    cat > "$WORK/modetest" <<STUB
#!/bin/sh
cat <<'REPORT'
$1
REPORT
STUB
    chmod +x "$WORK/modetest"
}

run_greeter() {
    PATH="$WORK/bin:$PATH" \
    WORK_LIBSEAT="$WORK/libseat" WORK_WALLPAPER="$WORK/wallpaper" \
    WORK_RUNTIME="$WORK/runtime" \
    WESTON_ARGS="$WORK/args" WESTON_CONFIG="$WORK/weston.ini" \
    ASURA_WESTON="$WORK/weston" ASURA_MODETEST="$WORK/modetest" \
    ASURA_QUICKSHELL="${ASURA_QUICKSHELL:-$WORK/quickshell}" \
    ASURA_GREETER_ENTRY="${ASURA_GREETER_ENTRY:-$WORK/shell.qml}" \
    ASURA_PLYMOUTH_PID="${ASURA_PLYMOUTH_PID:-$WORK/plymouth.pid}" \
    ASURA_KEYBOARD="${KEYBOARD_CONF:-$WORK/no-keyboard-file}" \
        "$GREETER" >"$WORK/out" 2>&1 || echo "exit=$?" >> "$WORK/out"
    cat "$WORK/out"
}

# ------------------------------------------------------- it always comes up
echo "checking the greeter always comes up"

make_modetest ""
rc=0; run_greeter >/dev/null || rc=$?
check "it runs with modetest producing nothing" $rc

make_modetest "Connector 1 (eDP-1) disconnected"
rc=0; run_greeter >/dev/null || rc=$?
check "it runs when no connector is connected" $rc

make_modetest "this is not a modetest report at all"
rc=0; run_greeter >/dev/null || rc=$?
check "it runs when modetest output cannot be parsed" $rc

# The one that matters most: the tool is missing entirely.
rc=0; PATH="$WORK/bin:$PATH" \
    WORK_LIBSEAT="$WORK/libseat" WORK_WALLPAPER="$WORK/wallpaper" \
    WORK_RUNTIME="$WORK/runtime" \
    WESTON_ARGS="$WORK/args" WESTON_CONFIG="$WORK/weston.ini" \
    ASURA_WESTON="$WORK/weston" ASURA_MODETEST="$WORK/does-not-exist" \
    "$GREETER" >/dev/null 2>&1 || rc=$?
check "it runs when modetest is not installed" $rc

rc=0; grep -q -- '--config=' "$WORK/args" || rc=$?
check "weston is always started with a config" $rc

# ------------------------------------------------------------- mode selection
echo
echo "checking mode selection"

make_modetest "Connector 1 (eDP-1) connected (preferred) modes: 1920x1080 1280x720
  1920x1080  60.00 +hsync +vsync"
run_greeter >/dev/null

rc=0; grep -q '^mode=1920x1080$' "$WORK/weston.ini" || rc=$?
check "it takes the first mode of the first connected connector" $rc

# A disconnected first connector must not win over the connected second one,
# which is the laptop-with-an-external-display case.
make_modetest "Connector 1 (DP-1) disconnected modes: 3840x2160
Connector 2 (eDP-1) connected (preferred) modes: 2880x1800 1920x1200"
run_greeter >/dev/null

rc=0; grep -q '^mode=2880x1800$' "$WORK/weston.ini" || rc=$?
check "it skips a disconnected connector" $rc

# Nothing parseable means no mode line at all, and Weston chooses.
make_modetest "Connector 1 (eDP-1) connected (preferred) modes: none"
run_greeter >/dev/null

rc=0; ! grep -q '^mode=' "$WORK/weston.ini" || rc=$?
check "it writes no mode when there is none to read" $rc

rc=0; grep -q 'letting weston choose' "$WORK/out" || rc=$?
check "it says when it is letting weston choose" $rc

# ----------------------------------------------------------------- the config
echo
echo "checking the weston config"

make_modetest "Connector 1 (eDP-1) connected modes: 1920x1080"
run_greeter >/dev/null

rc=0; grep -q '^locker=false$' "$WORK/weston.ini" || rc=$?
check "the session locker is off" $rc

rc=0
grep -q '^PREFIX=/usr/share/toren$' "$GREETER" &&
    grep -q '^SHELL_DIR="$PREFIX/greeter"$' "$GREETER" &&
    grep -q '^SHELL_ENTRY=.*SHELL_DIR/shell\.qml}' "$GREETER" &&
    grep -q '^QUICKSHELL_BIN=.*/usr/bin/quickshell' "$GREETER" || rc=1
check "by default the surface is /usr/share/toren/greeter/shell.qml" $rc

rc=0; grep -q -- "-- $WORK/quickshell -p $WORK/shell.qml\$" "$WORK/args" || rc=$?
check "weston launches the Quickshell login surface on its command line" $rc

rc=0; grep -q -- '--socket=wayland-toren-' "$WORK/args" || rc=$?
check "weston gets a private socket for this greeter instance" $rc

# Weston's kiosk-shell has no command= setting; writing one into weston.ini
# looks configured and leaves a blank screen.
rc=0; ! grep -q 'command=' "$WORK/weston.ini" || rc=$?
check "the config does not rely on a kiosk-shell command option" $rc

# The greeter has no session to lock. A kiosk Weston that thinks it is a desktop
# is a window manager with no windows.
rc=0; grep -q 'locker=true' "$WORK/weston.ini" && rc=1 || rc=0
check "the locker is not turned on by anything" $rc

# Without the surface binary Weston still runs on its own, so greetd shows a
# compositor rather than a crash loop.
rm -f "$WORK/args"
export ASURA_QUICKSHELL="$WORK/no-quickshell"
run_greeter >/dev/null
unset ASURA_QUICKSHELL
rc=0
grep -q -- '--config=' "$WORK/args" &&
    ! grep -q -- 'quickshell' "$WORK/args" || rc=1
check "a missing quickshell leaves plain weston running instead of crash-looping" $rc

# ----------------------------------------------------- the boot splash handoff
echo
echo "checking the boot splash handoff"

printf '123\n' > "$WORK/plymouth.pid"
: > "$WORK/plymouth"
: > "$WORK/sudo"
run_greeter >/dev/null

rc=0
grep -q -- '-n plymouth deactivate' "$WORK/sudo" &&
    grep -q -- '-n plymouth --quit --wait' "$WORK/sudo" || rc=1
check "the greeter dismisses plymouth even though plymouth --ping fails for _greeter" $rc

rc=0; grep -q -- '--ping' "$WORK/plymouth" && rc=1 || rc=0
check "the greeter never relies on unprivileged plymouth --ping" $rc

rm -f "$WORK/plymouth.pid"
: > "$WORK/plymouth"
: > "$WORK/sudo"
run_greeter >/dev/null
rc=0; grep -q 'plymouth' "$WORK/sudo" && rc=1 || rc=0
check "with no plymouthd running the greeter asks sudo for no plymouth command" $rc

# ------------------------------------------------------------- runtime directory
echo
echo "checking the runtime directory fallback"

export XDG_RUNTIME_DIR="$WORK/does-not-exist"
run_greeter >/dev/null
unset XDG_RUNTIME_DIR
expected="$TMPDIR/toren-greeter.$TEST_UID"
rc=0; [ "$(cat "$WORK/runtime")" = "$expected" ] || rc=1
check "without a runtime directory the greeter makes a private one under TMPDIR" $rc
rc=0; [ "$(stat -c %a "$expected" 2>/dev/null || echo bad)" = "700" ] || rc=1
check "the fallback runtime directory is private to the greeter user" $rc

# The bug this guards against: at boot elogind's /run/user/$UID can exist and be
# writable when the greeter checks it, then be replaced/hidden by a later mount
# before Weston opens its socket. The private directory under TMPDIR must win
# even when the inherited runtime directory is a perfectly good writable one.
mkdir -m 700 "$WORK/inherited-runtime"
export XDG_RUNTIME_DIR="$WORK/inherited-runtime"
run_greeter >/dev/null
unset XDG_RUNTIME_DIR
rc=0; [ "$(cat "$WORK/runtime")" = "$expected" ] || rc=1
check "the private TMPDIR runtime directory is preferred to an inherited one" $rc

# Another user can pre-create the predictable path in /tmp. A symlink there
# must never be followed as the runtime directory, and the greeter must not
# fall back to the inherited (/run/user) directory either: that is the race.
# It makes a fresh private directory beside the fixed one instead.
rm -rf "$expected"
mkdir -m 700 "$WORK/decoy-runtime"
ln -s "$WORK/decoy-runtime" "$expected"
export XDG_RUNTIME_DIR="$WORK/inherited-runtime"
run_greeter >/dev/null
unset XDG_RUNTIME_DIR
got=$(cat "$WORK/runtime")
rc=0
case "$got" in
    "$expected".??????) [ -d "$got" ] && [ ! -L "$got" ] && [ "$(stat -c %a "$got")" = 700 ] || rc=1 ;;
    *) rc=1 ;;
esac
check "a symlink at the private path gives a fresh private directory, not the inherited one" $rc
rm -f "$expected"
rm -rf "$expected".??????

# TMPDIR pointing under /run/user (the tree elogind remounts) is not used.
mkdir -p "$WORK/runuser"
TMPDIR=/run/user/$TEST_UID run_greeter >/dev/null
rc=0; case "$(cat "$WORK/runtime")" in /run/user/*) rc=1 ;; esac
check "a TMPDIR under /run/user is not used for the runtime directory" $rc
rmdir "/tmp/toren-greeter.$TEST_UID" 2>/dev/null || true

# ------------------------------------------------------------- the log history
echo
echo "checking that earlier greeter logs are kept"

rm -f "$WORK/hist.log" "$WORK/hist.log".*
for i in 1 2 3 4 5 6 7; do
    ASURA_GREETER_LOG="$WORK/hist.log" run_greeter >/dev/null
    printf 'attempt %s\n' "$i" >> "$WORK/hist.log"
done
ASURA_GREETER_LOG="$WORK/hist.log" run_greeter >/dev/null
rc=0; grep -q '^attempt 7$' "$WORK/hist.log.1" && grep -q '^attempt 3$' "$WORK/hist.log.5" || rc=1
check "a new start keeps the last attempts as greeter.log.1 to .5" $rc
rc=0; [ ! -e "$WORK/hist.log.6" ] && ! grep -q '^attempt' "$WORK/hist.log" || rc=1
check "no more than five old logs are kept, and the new log starts empty" $rc

# ----------------------------------------------------------------- the keymap
echo
echo "checking the keymap"

printf 'XKBLAYOUT="de"\nXKBVARIANT="nodeadkeys"\nXKBOPTIONS=""\n' > "$WORK/keyboard"
KEYBOARD_CONF="$WORK/keyboard" run_greeter >/dev/null

rc=0
grep -q '^keymap_layout=de$' "$WORK/weston.ini" &&
    grep -q '^keymap_variant=nodeadkeys$' "$WORK/weston.ini" || rc=1
check "the layout in /etc/default/keyboard reaches weston" $rc

rc=0; ! grep -q '^keymap_options=' "$WORK/weston.ini" || rc=$?
check "an empty option is not written" $rc

run_greeter >/dev/null
rc=0; ! grep -q '^keymap_' "$WORK/weston.ini" || rc=$?
check "without a keyboard file weston keeps its default and still starts" $rc

# /etc/environment sets LIBSEAT_BACKEND=seatd globally, and the installer adds
# _greeter to _seatd so the seatd socket is usually the one to use. This case is
# the machine where that group membership is missing: when elogind is present
# the wrapper must switch to logind rather than leave Weston without a seat.
mkdir -p "$WORK/elogind"
LIBSEAT_BACKEND=seatd ASURA_SEATD_SOCK="$WORK/no-seatd.sock" ASURA_ELOGIND_DIR="$WORK/elogind" \
    run_greeter >/dev/null
rc=0; grep -qx 'logind' "$WORK/libseat" || rc=$?
check "it overrides LIBSEAT_BACKEND=seatd to logind when seatd socket is unwritable" $rc

# -------------------------------------------------------------- the wallpaper
echo
echo "checking the login wallpaper"

# The wrapper names the picture in the environment; the surface turns that path
# into a URL. Without a choice the package's still is used, which is the one
# thing that must never depend on a user's home being readable.
: > "$WORK/sudo"
run_greeter >/dev/null
rc=0; grep -qx '/usr/share/toren/backgrounds/eva-berserk.jpg' "$WORK/wallpaper" || rc=$?
check "the shipped still is the default login wallpaper" $rc

rc=0; grep -qx -- '-n /usr/bin/toren greeter wallpaper follow' "$WORK/sudo" || rc=$?
check "the wrapper asks the restricted helper to follow the desktop wallpaper" $rc

rc=0
grep -q 'TOREN_GREETER_WALLPAPER' "$GREETER" &&
    grep -q '/etc/toren/greeter-wallpaper' "$GREETER" || rc=1
check "the wrapper reads the administrator's choice" $rc

follow_line=$(grep -n 'greeter wallpaper follow' "$GREETER" | head -n 1 | cut -d: -f 1)
wall_line=$(grep -n '/etc/toren/greeter-wallpaper' "$GREETER" | head -n 1 | cut -d: -f 1)
rc=0; [ -n "$follow_line" ] && [ -n "$wall_line" ] && [ "$follow_line" -lt "$wall_line" ] || rc=1
check "the automatic follow runs before the wallpaper choice is read" $rc

rc=0
grep -q '^TOREN_BIN=' "$GREETER" &&
    grep -q '^export TOREN_BIN' "$GREETER" || rc=1
check "the wrapper exports the toren path for the follow command and the surface" $rc

rc=0
grep -q 'TOREN_GREETER_WALLPAPER' "$SURFACE/shell.qml" &&
    grep -q 'wallpaper: root.wallpaper' "$SURFACE/shell.qml" || rc=1
check "the surface asks for the chosen picture" $rc

rc=0
grep -q 'property string wallpaper' "$SURFACE/Main.qml" &&
    grep -q 'source: shown' "$SURFACE/Main.qml" &&
    grep -q 'Image.Error' "$SURFACE/Main.qml" || rc=1
check "the surface falls back when the picture cannot be read" $rc

rc=0; [ -f "$REPO_ROOT/public/wallpapers/eva-berserk.jpg" ] || rc=$?
check "the default picture is in the repository" $rc

# --------------------------------------------------------------- the greetd side
echo
echo "checking the greetd configuration"
CONFIG="$GREETD/config.toml"

rc=0; [ -f "$CONFIG" ] || rc=$?
check "the greetd configuration is shipped" $rc

rc=0; grep -qx 'vt = 7' "$CONFIG" || rc=$?
check "greetd owns vt7, leaving tty1..tty4 as recovery consoles" $rc

rc=0
grep -q '^command = "/usr/share/toren/session/toren-greeter"$' "$CONFIG" &&
    grep -q '^user = "_greeter"$' "$CONFIG" &&
    grep -q '^service = "greetd"$' "$CONFIG" || rc=1
check "the default session is the Toren wrapper, as _greeter, through PAM" $rc

# Void's package creates _greeter, not upstream greetd's "greeter". A config
# naming the wrong one makes greetd exit before the greeter exists.
rc=0; ! grep -q '^user = "greeter"' "$CONFIG" || rc=$?
check "the configuration does not name the upstream greeter account" $rc

if command -v python3 >/dev/null 2>&1; then
    rc=0; python3 -c 'import sys,tomllib; tomllib.load(open(sys.argv[1],"rb"))' "$CONFIG" 2>"$WORK/toml" || { rc=1; cat "$WORK/toml"; }
    check "the configuration is valid TOML" $rc
else
    echo "skip  — python3 is not installed, so the TOML was not parsed"
fi

# greetd exits when /etc/greetd/config.toml is missing, so `toren greeter
# disable` has to restore a working configuration rather than delete one.
FALLBACK="$GREETD/agreety.toml"
rc=0; [ -f "$FALLBACK" ] || rc=$?
check "the text greeter's fallback configuration is shipped" $rc

rc=0
grep -qx 'command = "agreety --cmd /bin/sh"' "$FALLBACK" &&
    grep -qx 'user = "_greeter"' "$FALLBACK" &&
    grep -qx 'vt = 7' "$FALLBACK" || rc=1
check "the fallback runs agreety as _greeter on the greeter's VT" $rc

if command -v python3 >/dev/null 2>&1; then
    rc=0; python3 -c 'import sys,tomllib; tomllib.load(open(sys.argv[1],"rb"))' "$FALLBACK" 2>"$WORK/toml" || { rc=1; cat "$WORK/toml"; }
    check "the fallback configuration is valid TOML" $rc
fi

# The greeter runs unprivileged; power, the splash handoff and the wallpaper
# follow need exactly these commands and nothing else.
SUDOERS="$GREETD/sudoers"
rc=0
grep -q '^_greeter ALL=(root) NOPASSWD: TOREN_GREETER_POWER, TOREN_GREETER_PLYMOUTH, TOREN_GREETER_WALLPAPER$' "$SUDOERS" &&
    grep -q '^Cmnd_Alias TOREN_GREETER_WALLPAPER = /usr/bin/toren greeter wallpaper follow$' "$SUDOERS" &&
    grep -q '/usr/bin/loginctl poweroff' "$SUDOERS" &&
    grep -q '/usr/bin/plymouth --quit' "$SUDOERS" &&
    grep -q '/usr/bin/pkill -9 -x plymouthd' "$SUDOERS" || rc=1
check "the sudoers drop-in grants only power, plymouth and wallpaper follow to _greeter" $rc

if command -v visudo >/dev/null 2>&1; then
    rc=0; visudo -cf "$SUDOERS" >/dev/null 2>"$WORK/visudo" || { rc=1; cat "$WORK/visudo"; }
    check "the sudoers drop-in parses" $rc
else
    echo "skip  — visudo is not installed, so the sudoers drop-in was not parsed"
fi

# Real libdrm modetest -c puts physical dimensions (mm) on the connected line
# before `modes:`. Those dimensions must not be mistaken for a display mode.
make_modetest "Connectors:
id	encoder	status		name		size (mm)	modes	encoders
236	0	connected	eDP-1		344x194		2	235
  modes:
	index name refresh (Hz) hdisp hss hse htot vdisp vss vse vtot
  #0 1920x1080 144.00 1920 1968 2000 2080 1080 1083 1088 1142 342720 flags: nhsync, nvsync; type: preferred, driver"
run_greeter >/dev/null
rc=0
grep -q '^name=eDP-1$' "$WORK/weston.ini" &&
    grep -q '^mode=1920x1080$' "$WORK/weston.ini" &&
    ! grep -q '^mode=344x194$' "$WORK/weston.ini" || rc=1
check "it reads modes after modes: instead of connector mm size on real modetest output" $rc

# Hybrid-GPU machines expose multiple DRM cards; Weston must be pinned to the
# integrated GPU rather than left to grab simpledrm or a discrete NVIDIA node.
mkdir -p "$WORK/drm/card0/device" "$WORK/drm/card1/device" "$WORK/drv/nvidia" "$WORK/drv/i915"
ln -sfn "$WORK/drv/nvidia" "$WORK/drm/card0/device/driver"
ln -sfn "$WORK/drv/i915" "$WORK/drm/card1/device/driver"
rm -f "$WORK/args"
ASURA_DRM_SYSFS="$WORK/drm" run_greeter >/dev/null
rc=0; grep -q -- '--drm-device=card1' "$WORK/args" || rc=$?
check "it pins Weston to the integrated GPU on multi-GPU systems" $rc

# If hardware Weston+Quickshell crashes, the wrapper falls back to software
# rendering (--use-pixman + LIBGL_ALWAYS_SOFTWARE=1) rather than dying silently.
cat > "$WORK/weston-crash-hw" <<'STUB'
#!/bin/sh
echo "$@" >> "$WESTON_ARGS"
case " $* " in
    *" --use-pixman "*)
        printf '%s\n' "${LIBGL_ALWAYS_SOFTWARE:-}" > "$WORK_SW"
        exit 0
        ;;
esac
exit 1
STUB
chmod +x "$WORK/weston-crash-hw"
rm -f "$WORK/args" "$WORK/sw"
ASURA_WESTON="$WORK/weston-crash-hw" ASURA_GREETER_LOG="$WORK/greeter.log" \
    WORK_SW="$WORK/sw" WESTON_ARGS="$WORK/args" \
    PATH="$WORK/bin:$PATH" WORK_LIBSEAT="$WORK/libseat" WORK_WALLPAPER="$WORK/wallpaper" \
    WORK_RUNTIME="$WORK/runtime" WESTON_CONFIG="$WORK/weston.ini" \
    ASURA_MODETEST="$WORK/modetest" ASURA_QUICKSHELL="$WORK/quickshell" \
    ASURA_GREETER_ENTRY="$WORK/shell.qml" ASURA_PLYMOUTH_PID="$WORK/no-plymouth.pid" \
    ASURA_KEYBOARD="$WORK/no-keyboard-file" \
    "$GREETER" >"$WORK/out" 2>&1
rc=0
grep -q -- '--use-pixman' "$WORK/args" &&
    grep -qx '1' "$WORK/sw" &&
    [ -s "$WORK/greeter.log" ] || rc=1
check "a hardware greeter crash falls back to pixman software rendering and logs it" $rc

# --------------------------------------------------------------- the surface
echo
echo "checking the Quickshell surface"

for f in shell.qml Main.qml Chip.qml; do
    rc=0; [ -f "$SURFACE/$f" ] || rc=$?
    check "$f is shipped" $rc
done

# The bridge is the only reason QML can speak greetd's framed protocol.
rc=0; grep -q 'greeter", "ipc"' "$SURFACE/shell.qml" || rc=$?
check "the surface asks toren for the greetd IPC bridge" $rc

# qmllint cannot see Quickshell's types without the module, so the entry point
# is checked by the shell above and the two plain-QtQuick files are linted.
QMLLINT=$(command -v qmllint6 || ( [ -x /usr/lib/qt6/bin/qmllint ] && echo /usr/lib/qt6/bin/qmllint ) || command -v qmllint || echo /usr/lib/qt6/bin/qmllint)
if [ -x "$QMLLINT" ]; then
    rc=0; lint=$("$QMLLINT" "$SURFACE/Main.qml" "$SURFACE/Chip.qml" 2>&1) || { rc=1; echo "$lint"; }
    check "the surface's plain QML parses" $rc
else
    echo "skip  — qmllint is not installed, so the surface's QML was not parsed"
fi

# The surface cannot run without greetd, so it runs here against plain
# properties instead, on Qt's offscreen platform.
QMLTEST=$(command -v qmltestrunner6 || ( [ -x /usr/lib/qt6/bin/qmltestrunner ] && echo /usr/lib/qt6/bin/qmltestrunner ) || command -v qmltestrunner || echo /usr/lib/qt6/bin/qmltestrunner)
if [ -x "$QMLTEST" ]; then
    rc=0
    out=$(QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$QMLTEST" \
        -input "$SURFACE/theme_test.qml" 2>&1) || { rc=1; echo "$out"; }
    check "the surface logs in, reports a failure and orders sessions" $rc
else
    echo "skip  — qmltestrunner is not installed, so the surface was not run"
fi

echo
if [ "$fail" -eq 0 ]; then
    echo "all greeter checks passed"
else
    echo "$fail greeter check(s) failed"
    exit $fail
fi
