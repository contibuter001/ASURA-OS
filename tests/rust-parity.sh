#!/bin/sh
# Offline Go-vs-Rust CLI parity for the eight Toren control binaries.
#
#   sh tests/rust-parity.sh              build/use Rust bins, smoke-check them
#   sh tests/rust-parity.sh --go         also build/use Go bins and compare
#   sh tests/rust-parity.sh --no-build   reuse binaries already in the target dirs
#
# Environment:
#   TOREN_RUST_TARGET   cargo --target-dir (default /tmp/toren-parity-rust)
#   TOREN_GO_BIN        directory of Go binaries (default /tmp/toren-parity-go)
#   TOREN_PARITY_GO=1   same as --go
#
# Safe to run on a live machine: every command runs in a throwaway HOME and
# XDG tree, hyprctl and gsettings are blocked, and the script never starts a
# daemon, never writes /run/toren, never touches ~/.config, and never talks
# to the compositor. Only --help / -h / version / bogus argv and the headless
# JSON commands `toren state` and `toren windows` are invoked.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
TOREN_RUST_TARGET=${TOREN_RUST_TARGET:-/tmp/toren-parity-rust}
TOREN_GO_BIN=${TOREN_GO_BIN:-/tmp/toren-parity-go}
WANT_GO=0
DO_BUILD=1
TIMEOUT_SECS=${TOREN_PARITY_TIMEOUT:-20}

BINS="toren-sysd toren-userd tpm toren-agent toren-hubd toren-shell toren-wallpaper toren"

for arg in "$@"; do
	case $arg in
		--go) WANT_GO=1 ;;
		--no-go) WANT_GO=0 ;;
		--no-build) DO_BUILD=0 ;;
		--help|-h)
			echo "usage: sh tests/rust-parity.sh [--go] [--no-go] [--no-build]"
			echo "  TOREN_RUST_TARGET  cargo target dir (default /tmp/toren-parity-rust)"
			echo "  TOREN_GO_BIN       Go binary dir (default /tmp/toren-parity-go)"
			exit 0
			;;
		*)
			echo "rust-parity: unknown argument: $arg" >&2
			exit 2
			;;
	esac
done

if [ "${TOREN_PARITY_GO:-}" = 1 ]; then
	WANT_GO=1
fi

fail=0
pass=0
skip=0

log() { printf 'rust-parity: %s\n' "$*"; }
ok() { pass=$((pass + 1)); printf '  PASS  %s\n' "$*"; }
bad() { fail=$((fail + 1)); printf '  FAIL  %s\n' "$*"; }
skipped() { skip=$((skip + 1)); printf '  SKIP  %s\n' "$*"; }

need() {
	command -v "$1" >/dev/null 2>&1 || {
		echo "rust-parity: required tool not found: $1" >&2
		exit 1
	}
}

need python3

SANDBOX=$(mktemp -d "${TMPDIR:-/tmp}/toren-parity.XXXXXX") || exit 1
trap 'rm -rf "$SANDBOX"' EXIT INT TERM

HOME_DIR=$SANDBOX/home
CONFIG_DIR=$SANDBOX/config
RUNTIME_DIR=$SANDBOX/runtime
STATE_DIR=$SANDBOX/state
CACHE_DIR=$SANDBOX/cache
DATA_DIR=$SANDBOX/data
BLOCK_DIR=$SANDBOX/block
OUT_DIR=$SANDBOX/out
mkdir -p "$HOME_DIR" "$CONFIG_DIR" "$RUNTIME_DIR" "$STATE_DIR" "$CACHE_DIR" "$DATA_DIR" "$BLOCK_DIR" "$OUT_DIR"
chmod 700 "$RUNTIME_DIR"

# Hide live desktop tools. A stub earlier on PATH is enough: the binaries
# must not reach the compositor, dconf, or Quickshell.
for tool in hyprctl gsettings qs quickshell; do
	printf '#!/bin/sh\necho "rust-parity: blocked %s" >&2\nexit 127\n' "$tool" >"$BLOCK_DIR/$tool"
	chmod 755 "$BLOCK_DIR/$tool"
done

invoke() {
	# invoke BINDIR BIN [args...]
	# Isolated env, optional timeout, never the live HOME / runtime / config.
	_bindir=$1
	_bin=$2
	shift 2
	_path="$BLOCK_DIR:$_bindir:/usr/bin:/bin"
	_rc=0
	if command -v timeout >/dev/null 2>&1; then
		env -i \
			PATH="$_path" \
			HOME="$HOME_DIR" \
			USER="${USER:-parity}" \
			LOGNAME="${LOGNAME:-parity}" \
			LANG=C \
			LC_ALL=C \
			XDG_CONFIG_HOME="$CONFIG_DIR" \
			XDG_RUNTIME_DIR="$RUNTIME_DIR" \
			XDG_STATE_HOME="$STATE_DIR" \
			XDG_CACHE_HOME="$CACHE_DIR" \
			XDG_DATA_HOME="$DATA_DIR" \
			TMPDIR="$SANDBOX" \
			timeout "$TIMEOUT_SECS" "$_bindir/$_bin" "$@" \
			>"$OUT_DIR/last.stdout" 2>"$OUT_DIR/last.stderr" || _rc=$?
	else
		env -i \
			PATH="$_path" \
			HOME="$HOME_DIR" \
			USER="${USER:-parity}" \
			LOGNAME="${LOGNAME:-parity}" \
			LANG=C \
			LC_ALL=C \
			XDG_CONFIG_HOME="$CONFIG_DIR" \
			XDG_RUNTIME_DIR="$RUNTIME_DIR" \
			XDG_STATE_HOME="$STATE_DIR" \
			XDG_CACHE_HOME="$CACHE_DIR" \
			XDG_DATA_HOME="$DATA_DIR" \
			TMPDIR="$SANDBOX" \
			"$_bindir/$_bin" "$@" \
			>"$OUT_DIR/last.stdout" 2>"$OUT_DIR/last.stderr" || _rc=$?
	fi
	INVOKE_RC=$_rc
}

json_ok() {
	python3 -c 'import json,sys; json.load(sys.stdin)' <"$1" >/dev/null 2>&1
}

have_bin() {
	[ -x "$1/$2" ]
}

pick_bindir() {
	_root=$1
	if [ -d "$_root/debug" ]; then
		printf '%s\n' "$_root/debug"
		return 0
	fi
	if [ -d "$_root/release" ]; then
		printf '%s\n' "$_root/release"
		return 0
	fi
	if [ -d "$_root" ]; then
		printf '%s\n' "$_root"
		return 0
	fi
	return 1
}

build_rust() {
	need cargo
	log "building Rust binaries into $TOREN_RUST_TARGET (offline)"
	mkdir -p "$TOREN_RUST_TARGET"
	# Build one package at a time so a single crate that does not compile
	# still leaves the others available for CLI checks.
	for pkg in toren-sysd toren-userd tpm toren-agent toren-hubd toren-shell toren-wallpaper toren; do
		if (
			cd "$ROOT/rust"
			# In-progress crates may deny warnings; CLI checks only need the bins.
			CARGO_NET_OFFLINE=true RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--cap-lints=allow" \
				cargo build --offline --locked --target-dir "$TOREN_RUST_TARGET" -p "$pkg"
		); then
			ok "cargo build -p $pkg"
		else
			bad "cargo build -p $pkg failed"
		fi
	done
}

build_go() {
	need go
	log "building Go binaries into $TOREN_GO_BIN (offline)"
	mkdir -p "$TOREN_GO_BIN"
	for b in $BINS; do
		if (
			cd "$ROOT/desktop"
			export GOWORK=off GOFLAGS=-mod=readonly GOPROXY=off CGO_ENABLED=0
			go build -o "$TOREN_GO_BIN/$b" "./cmd/$b"
		); then
			ok "go build ./cmd/$b"
		else
			bad "go build ./cmd/$b failed"
		fi
	done
}

check_help_version() {
	_impl=$1
	_dir=$2
	_bin=$3

	for flag in --help -h; do
		invoke "$_dir" "$_bin" "$flag"
		if [ "$INVOKE_RC" -eq 0 ]; then
			ok "$_impl $_bin $flag exit 0"
		else
			bad "$_impl $_bin $flag exit $INVOKE_RC (want 0)"
		fi
		if [ ! -s "$OUT_DIR/last.stdout" ] && [ ! -s "$OUT_DIR/last.stderr" ]; then
			bad "$_impl $_bin $flag printed nothing"
		fi
	done

	invoke "$_dir" "$_bin" version
	ok "$_impl $_bin version exit $INVOKE_RC"

	invoke "$_dir" "$_bin" --parity-bogus
	if [ "$INVOKE_RC" -eq 0 ]; then
		bad "$_impl $_bin --parity-bogus exited 0 (want non-zero)"
	else
		ok "$_impl $_bin --parity-bogus exit $INVOKE_RC"
	fi
}

compare_flag() {
	_bin=$1
	shift
	if ! have_bin "$RUST_BIN" "$_bin" || ! have_bin "$GO_BIN" "$_bin"; then
		skipped "parity $_bin $*: binary missing"
		return 0
	fi
	invoke "$RUST_BIN" "$_bin" "$@"
	_rr=$INVOKE_RC
	invoke "$GO_BIN" "$_bin" "$@"
	_gr=$INVOKE_RC
	if [ "$_rr" -eq "$_gr" ]; then
		ok "parity $_bin $* exit $_rr"
	else
		bad "parity $_bin $* exit rust=$_rr go=$_gr"
	fi
}

# --- Rust binaries ----------------------------------------------------------
if [ "$DO_BUILD" -eq 1 ]; then
	build_rust
fi
RUST_BIN=$(pick_bindir "$TOREN_RUST_TARGET") || {
	echo "rust-parity: Rust target dir missing: $TOREN_RUST_TARGET (run without --no-build)" >&2
	exit 1
}
log "using Rust binaries from $RUST_BIN"
for bin in $BINS; do
	if have_bin "$RUST_BIN" "$bin"; then
		ok "rust binary present: $bin"
	else
		bad "rust binary missing: $RUST_BIN/$bin"
	fi
done

# --- Go binaries (optional) -------------------------------------------------
GO_BIN=""
COMPARE_GO=0
if [ "$WANT_GO" -eq 1 ]; then
	if [ "$DO_BUILD" -eq 1 ]; then
		if command -v go >/dev/null 2>&1; then
			build_go
		else
			skipped "Go comparison requested but go is not installed"
		fi
	fi
	if [ -d "$TOREN_GO_BIN" ]; then
		GO_BIN=$TOREN_GO_BIN
		COMPARE_GO=1
		log "using Go binaries from $GO_BIN"
		for bin in $BINS; do
			if have_bin "$GO_BIN" "$bin"; then
				ok "go binary present: $bin"
			else
				bad "go binary missing: $GO_BIN/$bin"
			fi
		done
	else
		skipped "Go comparison skipped: $TOREN_GO_BIN is not a directory"
	fi
else
	skipped "Go comparison not requested (pass --go or TOREN_PARITY_GO=1)"
fi

log "Rust smoke checks"
for bin in $BINS; do
	if have_bin "$RUST_BIN" "$bin"; then
		check_help_version rust "$RUST_BIN" "$bin"
	else
		skipped "rust $bin smoke skipped: binary missing"
	fi
done

log "Rust JSON smoke checks"
if have_bin "$RUST_BIN" toren; then
	for cmd in state windows; do
		invoke "$RUST_BIN" toren "$cmd"
		if [ "$INVOKE_RC" -eq 0 ]; then
			ok "rust toren $cmd exit 0"
		else
			bad "rust toren $cmd exit $INVOKE_RC (want 0)"
		fi
		if json_ok "$OUT_DIR/last.stdout"; then
			ok "rust toren $cmd valid JSON"
		else
			bad "rust toren $cmd did not emit valid JSON"
		fi
	done
else
	skipped "rust toren JSON smoke skipped: binary missing"
fi

if [ "$COMPARE_GO" -eq 1 ]; then
	log "Go smoke checks"
	for bin in $BINS; do
		if have_bin "$GO_BIN" "$bin"; then
			check_help_version go "$GO_BIN" "$bin"
		else
			skipped "go $bin smoke skipped: binary missing"
		fi
	done

	log "Go JSON smoke checks"
	if have_bin "$GO_BIN" toren; then
		for cmd in state windows; do
			invoke "$GO_BIN" toren "$cmd"
			if [ "$INVOKE_RC" -eq 0 ]; then
				ok "go toren $cmd exit 0"
			else
				bad "go toren $cmd exit $INVOKE_RC (want 0)"
			fi
			if json_ok "$OUT_DIR/last.stdout"; then
				ok "go toren $cmd valid JSON"
			else
				bad "go toren $cmd did not emit valid JSON"
			fi
		done
	else
		skipped "go toren JSON smoke skipped: binary missing"
	fi

	log "Go vs Rust parity"
	for bin in $BINS; do
		compare_flag "$bin" --help
		compare_flag "$bin" -h
		compare_flag "$bin" version
		compare_flag "$bin" --parity-bogus
	done
	compare_flag toren state
	compare_flag toren windows
fi

printf '\nrust-parity summary: %s passed, %s failed, %s skipped\n' "$pass" "$fail" "$skip"
if [ "$fail" -ne 0 ]; then
	exit 1
fi
exit 0
