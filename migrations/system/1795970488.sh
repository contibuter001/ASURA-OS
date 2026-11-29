#!/bin/sh
echo "Add the Hyprland stack repository next to Toren's own"

# Hyprland and its libraries now come from their own repository, published by
# Toren-Linux/void-packages, instead of from Toren's. Every xbps.d file that
# lists Toren's repository gets the stack repository on the line after it, so a
# locally edited file keeps working too. Running it again changes nothing.
ROOT="${ROOT:-}"
TOREN_REPO="repository=https://mohitjoer.github.io/Toren-Linux/current"
STACK_REPO="repository=https://toren-linux.github.io/void-packages/current"

for xbps_dir in "$ROOT/etc/xbps.d" "$ROOT/usr/share/xbps.d"; do
	[ -d "$xbps_dir" ] || continue
	for f in "$xbps_dir"/*.conf; do
		[ -f "$f" ] || continue
		grep -qxF "$TOREN_REPO" "$f" 2>/dev/null || continue
		grep -qxF "$STACK_REPO" "$f" 2>/dev/null && continue
		tmp=$(mktemp "${f}.tmp.XXXXXX") || continue
		awk -v toren="$TOREN_REPO" -v stack="$STACK_REPO" '{ print } $0 == toren { print stack }' "$f" >"$tmp" &&
			mv -f "$tmp" "$f" || rm -f "$tmp"
	done
done
exit 0
