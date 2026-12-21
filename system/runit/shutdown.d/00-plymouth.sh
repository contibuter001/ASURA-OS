# Start Plymouth shutdown splash before services stop so the console stays hidden.
if command -v plymouthd >/dev/null 2>&1 && command -v plymouth >/dev/null 2>&1; then
    if ! plymouth --ping 2>/dev/null; then
        chvt 1 2>/dev/null || true
        plymouthd --mode=shutdown --tty=/dev/tty1 2>/dev/null || true
    fi
    plymouth show-splash 2>/dev/null || true
fi
