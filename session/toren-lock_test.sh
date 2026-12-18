#!/bin/sh
# Check the portable lock screen.
#
# The lock screen is the one surface whose failure is worse than a wrong
# picture: a lock that never appears leaves the session open, and one that
# cannot be dismissed locks the machine out. So the properties here are the
# things that must always hold — the surface comes up from the wrapper, draws
# one still frame, and never plays the wallpaper.
#
# Like the greeter, the wrapper is run rather than read: the property is about
# /bin/sh resolving a sibling and an installed path, and the only way to know
# that is to run it.
#
# Usage: session/toren-lock_test.sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
LOCK="$REPO_ROOT/session/toren-lock"
DESKTOP="$REPO_ROOT/shell-desktop"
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

# --------------------------------------------------------------- the pieces
echo "checking the lock surface's pieces"

for f in shell.qml LockSurface.qml Wallpaper.qml run lock_test.qml; do
    rc=0; [ -f "$LOCK/$f" ] || rc=$?
    check "$f is shipped" $rc
done

rc=0; [ -x "$LOCK/run" ] || rc=$?
check "the wrapper is executable" $rc

# A lock surface is a still picture. A video or an animated image here would
# keep decoding behind the password field and show the session moving.
rc=0; grep -Eq 'AnimatedImage|VideoOutput|MediaPlayer|QtMultimedia' "$LOCK"/*.qml && rc=1
check "the surface draws stills only" $rc

rc=0; [ -f "$REPO_ROOT/public/wallpapers/eva-berserk.jpg" ] || rc=$?
check "the fallback picture is in the repository" $rc

# The last line of defence: however the choice is resolved, a missing file ends
# at the shipped picture.
rc=0
grep -q 'Image.Error' "$LOCK/Wallpaper.qml" &&
    grep -q 'eva-berserk.jpg' "$LOCK/Wallpaper.qml" || rc=1
check "an unreadable picture falls back to the shipped one" $rc

# --------------------------------------------------------------- the wrapper
echo
echo "checking the wrapper"

cat > "$WORK/quickshell" <<'STUB'
#!/bin/sh
echo "$@" > "$QUICKSHELL_ARGS"
STUB
chmod +x "$WORK/quickshell"

rc=0
QUICKSHELL_BIN="$WORK/quickshell" QUICKSHELL_ARGS="$WORK/args" \
    "$LOCK/run" >"$WORK/out" 2>&1 || rc=$?
check "the wrapper starts Quickshell" $rc
rc=0
grep -qx -- "-p $LOCK/shell.qml" "$WORK/args" || rc=1
check "a checkout runs the surface next to the wrapper" $rc

# Installed, the wrapper lives in /usr/bin and the QML in the session tree, so
# the sibling is gone and the package path is the one it names.
rc=0; grep -q '/usr/share/toren/session/toren-lock/shell.qml' "$LOCK/run" || rc=$?
check "the installed spelling is the package's session tree" $rc

# Without a surface there is nothing to lock with, and saying so beats starting
# a window that paints nothing.
rc=0
TOREN_LOCK_ENTRY="$WORK/no-such-surface.qml" QUICKSHELL_BIN="$WORK/quickshell" \
    "$LOCK/run" >"$WORK/out" 2>&1 || rc=$?
check "a missing surface refuses with a reason" $((rc == 0))
rc=0; grep -q 'cannot find the lock surface' "$WORK/out" || rc=$?
check "the refusal names the path it looked for" $rc

# --------------------------------------------------------------- the desktop
echo
echo "checking the desktop's lock"

rc=0
grep -q 'property JsonObject wallpaper' "$DESKTOP/modules/common/Config.qml" &&
    grep -q 'property string mode' "$DESKTOP/modules/common/Config.qml" &&
    grep -q 'property string path' "$DESKTOP/modules/common/Config.qml" || rc=1
check "the lock wallpaper has a mode and a path in the settings" $rc

for f in LockWallpaper.qml Wallpaper.qml; do
    rc=0; [ -f "$DESKTOP/modules/common/panels/lock/$f" ] || rc=$?
    check "the desktop ships $f" $rc
done

rc=0
grep -q 'LockWallpaper' "$DESKTOP/modules/ii/lock/LockSurface.qml" &&
    grep -q 'LockWallpaper' "$DESKTOP/modules/waffle/lock/WaffleLock.qml" || rc=1
check "both lock surfaces draw the chosen still" $rc

rc=0
grep -q 'lock.wallpaper.mode' "$REPO_ROOT/shell/hub/schema/DesktopShellPage.js" &&
    grep -q 'lock.wallpaper.path' "$REPO_ROOT/shell/hub/schema/DesktopShellPage.js" || rc=1
check "the Hub's desktop settings page offers the choice" $rc

rc=0
grep -q 'LOGIN SCREEN' "$REPO_ROOT/shell/hub/pages/LockscreenPage.qml" &&
    grep -q '"greeter", "wallpaper", "sync"' "$REPO_ROOT/shell/hub/pages/LockscreenPage.qml" || rc=1
check "the Hub can match the login wallpaper to the desktop" $rc

# --------------------------------------------------------------- the session
echo
echo "checking where it ships"

for f in session/safe-mode/hyprland.conf session/safe-mode/hyprland.lua; do
    rc=0; grep -q 'toren-lock' "$REPO_ROOT/$f" || rc=$?
    check "Safe Mode binds the lock in $f" $rc
done

rc=0
grep -q 'session/toren-lock' "$REPO_ROOT/installation/build-iso-void.sh" || rc=1
check "the image stages the lock surface" $rc

rc=0
grep -q 'session/toren-lock' "$REPO_ROOT/installation/apply-repo.sh" || rc=1
check "the update path installs the lock surface" $rc

# --------------------------------------------------------------- the QML
echo
echo "checking the QML"

# The portable lock follows the desktop by default. It reads the desktop's
# own wallpaper setting (background.wallpaperPath, with its recorded still for
# a clip) before falling back to the current/background link, and still honours
# a pinned custom lock wallpaper.
rc=0
grep -q 'background\.wallpaperPath' "$LOCK/shell.qml" &&
    grep -q 'background\.thumbnailPath' "$LOCK/shell.qml" &&
    grep -q 'lock\.wallpaper\.mode' "$LOCK/shell.qml" &&
    grep -q 'lock\.wallpaper\.path' "$LOCK/shell.qml" &&
    grep -q 'current/background' "$LOCK/shell.qml" || rc=1
check "the portable lock resolves the desktop wallpaper, its thumbnail and a custom choice" $rc

config_line=$(grep -n 'config=\${XDG_CONFIG_HOME' "$LOCK/shell.qml" | head -n 1 | cut -d: -f 1)
link_line=$(grep -n 'link=\${XDG_CONFIG_HOME' "$LOCK/shell.qml" | head -n 1 | cut -d: -f 1)
rc=0; [ -n "$config_line" ] && [ -n "$link_line" ] && [ "$config_line" -lt "$link_line" ] || rc=1
check "the desktop config is preferred to the current/background link" $rc

rc=0
grep -q 'lock\.wallpaper\.mode' "$LOCK/shell.qml" &&
    grep -Eq '\*\.mp4\|\*\.webm\|\*\.mkv' "$LOCK/shell.qml" || rc=1
check "a video desktop wallpaper uses its recorded still on the lock" $rc

QMLLINT=$(command -v qmllint6 || ( [ -x /usr/lib/qt6/bin/qmllint ] && echo /usr/lib/qt6/bin/qmllint ) || command -v qmllint || echo /usr/lib/qt6/bin/qmllint)
if [ -x "$QMLLINT" ]; then
    # qmllint exits non-zero for warnings too on some Qt versions; only a
    # syntax-class diagnostic means the surface would not load.
    lint=$("$QMLLINT" "$LOCK/LockSurface.qml" "$LOCK/Wallpaper.qml" 2>&1) || true
    rc=0
    if printf '%s' "$lint" | grep -qE '^Error:|\[syntax'; then rc=1; echo "$lint"; fi
    check "the surface's plain QML parses" $rc
else
    echo "skip  — qmllint is not installed, so the surface's QML was not parsed"
fi

QMLTEST=$(command -v qmltestrunner6 || ( [ -x /usr/lib/qt6/bin/qmltestrunner ] && echo /usr/lib/qt6/bin/qmltestrunner ) || command -v qmltestrunner || echo /usr/lib/qt6/bin/qmltestrunner)
if [ -x "$QMLTEST" ]; then
    rc=0
    out=$(QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$QMLTEST" \
        -input "$LOCK/lock_test.qml" 2>&1) || { rc=1; echo "$out"; }
    check "the surface asks for an unlock and falls back for its picture" $rc
else
    echo "skip  — qmltestrunner is not installed, so the surface was not run"
fi

echo
if [ "$fail" -eq 0 ]; then
    echo "all lock checks passed"
else
    echo "$fail lock check(s) failed"
    exit 1
fi
