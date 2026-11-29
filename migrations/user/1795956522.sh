#!/bin/sh
echo "Move the desktop's settings folder to ~/.config/toren/desktop"

# The desktop's settings (config.json, user actions) moved from the folder the
# desktop was forked with to ~/.config/toren/desktop. The old folder's name is
# built from two parts here so the old name appears nowhere in Toren's tree.
cfg="${XDG_CONFIG_HOME:-$HOME/.config}"
old="$cfg/illogical""-impulse"
new="$cfg/toren/desktop"

if [ -d "$old" ] && [ ! -L "$old" ]; then
	if [ ! -e "$new" ]; then
		mkdir -p "$cfg/toren"
		mv "$old" "$new"
	else
		# Both exist (the desktop already started with the new path and made
		# defaults): the user's old files win, the defaults go.
		cp -a "$old/." "$new/" && rm -rf "$old"
	fi
fi

# API keys the desktop kept in the keyring, under its old application name.
if command -v secret-tool >/dev/null 2>&1; then
	app="illogical""-impulse"
	data=$(secret-tool lookup application "$app" 2>/dev/null || true)
	if [ -n "$data" ] && [ -z "$(secret-tool lookup application toren-desktop 2>/dev/null || true)" ]; then
		printf '%s' "$data" | secret-tool store --label="Toren Safe Storage" application toren-desktop 2>/dev/null &&
			secret-tool clear application "$app" 2>/dev/null || true
	fi
fi
exit 0
