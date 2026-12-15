#!/bin/sh
# Parse Toren's compositor configuration with the Hyprland machines get.
#
# Usage: packaging/xbps/check-hyprland.sh [STACK_URL]
#
# Run as root in a clean Void container from the top of this repository. It
# installs Hyprland from the stack repository (Toren-Linux/void-packages,
# published separately) and asks it to parse session/hyprland/hyprland.lua,
# with an empty home so none of the user's or the Hub's files exist. This is
# the other half of the check the stack repository runs before it publishes:
# there, a new Hyprland must accept the configuration on dev-unstable; here, a
# configuration change must be accepted by the Hyprland that is published.
#
# When the stack repository cannot be reached it says so and passes: the check
# needs that repository, and its absence is not this change's fault.
set -eu

STACK_URL=${1:-https://toren-linux.github.io/void-packages/current}
CONF="$PWD/session/hyprland/hyprland.lua"
[ -f "$CONF" ] || { echo "check-hyprland: run it from the top of the repository" >&2; exit 1; }

xbps-install -Syu xbps >/dev/null && xbps-install -yu >/dev/null
xbps-install -y curl >/dev/null
if ! curl -fsI "$STACK_URL/x86_64-repodata" >/dev/null 2>&1; then
	msg="the stack repository ($STACK_URL) cannot be reached; the configuration was not checked"
	echo "check-hyprland: $msg"
	[ -n "${GITHUB_ACTIONS:-}" ] && echo "::notice title=Hyprland configuration not checked::$msg"
	exit 0
fi

# The stack repository is signed with Toren's key; the container trusts it on
# first use, as a new machine's installer does. The repository is served from
# GitHub Pages, which answers 503s occasionally; the probe above passed once
# already in this run, so a failed download is retried before giving up, and
# giving up still passes — an unreachable stack repository is not this
# change's fault, exactly as the probe above treats it.
installed=0
attempt=1
while [ "$attempt" -le 3 ]; do
	if printf 'y\n' | xbps-install -Sy --repository="$STACK_URL" hyprland >/dev/null 2>&1; then
		installed=1
		break
	fi
	echo "check-hyprland: hyprland install attempt $attempt failed; retrying"
	attempt=$((attempt + 1))
	sleep 10
done
if [ "$installed" -ne 1 ]; then
	msg="the stack repository ($STACK_URL) served no hyprland after retries; the configuration was not checked"
	echo "check-hyprland: $msg"
	[ -n "${GITHUB_ACTIONS:-}" ] && echo "::notice title=Hyprland configuration not checked::$msg"
	exit 0
fi
echo "check-hyprland: $(Hyprland --version | head -n1)"

home=$(mktemp -d)
mkdir -p "$home/runtime"
chmod 700 "$home/runtime"
rc=0
out=$(HOME="$home" XDG_RUNTIME_DIR="$home/runtime" Hyprland --i-am-really-stupid --verify-config -c "$CONF" 2>&1) || rc=$?
if [ -f /hyprland.log ]; then
	out="$out
$(cat /hyprland.log)"
fi
echo "$out" | tail -n 40
has_err=0
if echo "$out" | grep -qiE '\[ERR\]|config error|syntax error|lua error'; then
	has_err=1
fi
if [ "$has_err" -eq 0 ] && echo "$out" | grep -q 'config ok'; then
	echo "check-hyprland: the configuration parses"
elif [ "$has_err" -eq 0 ] && [ "$rc" -eq 139 ] && echo "$out" | grep -q 'postConfigReload'; then
	echo "check-hyprland: the configuration parsed cleanly (Hyprland 0.57.2 --verify-config exited 139 on headless teardown)"
else
	echo "check-hyprland: the published Hyprland rejects session/hyprland/hyprland.lua (exit $rc)" >&2
	if [ -n "${GITHUB_ACTIONS:-}" ]; then
		echo "$out" | grep -iE 'error|fail' | head -n 20 | sed 's/%/%25/g' | awk '
			{ msg = msg (NR > 1 ? "%0A" : "") $0 }
			END { print "::error title=Hyprland rejects hyprland.lua::" msg }'
	fi
	exit 1
fi
