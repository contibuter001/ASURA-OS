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
case "$1" in
    --config=*) cat "${1#--config=}" > "$WESTON_CONFIG" ;;
esac
STUB
chmod +x "$WORK/weston"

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
    WORK_LIBSEAT="$WORK/libseat" WORK_WALLPAPER="$WORK/wallpaper" \
    WESTON_ARGS="$WORK/args" WESTON_CONFIG="$WORK/weston.ini" \
    ASURA_WESTON="$WORK/weston" ASURA_MODETEST="$WORK/modetest" \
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
rc=0; WORK_LIBSEAT="$WORK/libseat" WORK_WALLPAPER="$WORK/wallpaper" \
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

rc=0; grep -q 'command=.*/usr/bin/quickshell -p /usr/share/toren/greeter/shell.qml$' \
    "$WORK/weston.ini" || rc=$?
check "the Quickshell login surface is named" $rc

# The greeter has no session to lock. A kiosk Weston that thinks it is a desktop
# is a window manager with no windows.
rc=0; grep -q 'locker=true' "$WORK/weston.ini" && rc=1 || rc=0
check "the locker is not turned on by anything" $rc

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
run_greeter >/dev/null
rc=0; grep -qx '/usr/share/toren/backgrounds/eva-berserk.jpg' "$WORK/wallpaper" || rc=$?
check "the shipped still is the default login wallpaper" $rc

rc=0
grep -q 'TOREN_GREETER_WALLPAPER' "$GREETER" &&
    grep -q '/etc/toren/greeter-wallpaper' "$GREETER" || rc=1
check "the wrapper reads the administrator's choice" $rc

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

# The greeter runs unprivileged; power and the splash handoff need exactly
# these commands and nothing else.
SUDOERS="$GREETD/sudoers"
rc=0
grep -q '^_greeter ALL=(root) NOPASSWD: TOREN_GREETER_POWER, TOREN_GREETER_PLYMOUTH$' "$SUDOERS" &&
    grep -q '/usr/bin/loginctl poweroff' "$SUDOERS" &&
    grep -q '/usr/bin/plymouth --quit' "$SUDOERS" || rc=1
check "the sudoers drop-in grants only power and plymouth to _greeter" $rc

if command -v visudo >/dev/null 2>&1; then
    rc=0; visudo -cf "$SUDOERS" >/dev/null 2>"$WORK/visudo" || { rc=1; cat "$WORK/visudo"; }
    check "the sudoers drop-in parses" $rc
else
    echo "skip  — visudo is not installed, so the sudoers drop-in was not parsed"
fi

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
