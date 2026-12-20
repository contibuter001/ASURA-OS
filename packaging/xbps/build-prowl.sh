#!/bin/sh
# Build toren-prowl into a directory from a Rust crate checkout, or from a
# shallow clone when no checkout is available.
#
# Usage: packaging/xbps/build-prowl.sh OUT_DIR [SRC]
#   OUT_DIR  directory the toren-prowl binary is written to
#   SRC      prowl checkout, a Rust crate at its root (default:
#            $TOREN_PROWL_SRC, a checkout beside this repository, or a fresh
#            clone of Toren-Linux/Toren-prowl)
#
# The ISO build and apply-repo.sh both call this, so the image and an installed
# machine get the same binary. It exits non-zero and writes nothing when no
# source can be found or built; the caller decides whether that is fatal (the
# package build needs the binary) or keeps what is installed (an update).
set -eu

OUT_DIR=${1:?usage: build-prowl.sh OUT_DIR [SRC]}
SRC=${2:-}
REPO_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)

mkdir -p "$OUT_DIR"
OUT_DIR=$(CDPATH='' cd -- "$OUT_DIR" && pwd)

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

if [ -z "$SRC" ]; then
	SRC=${TOREN_PROWL_SRC:-}
fi
if [ -z "$SRC" ]; then
	for cand in "$REPO_ROOT/../Toren-prowl" "$REPO_ROOT/../toren-prowl" "$REPO_ROOT/../prowl"; do
		if [ -f "$cand/Cargo.toml" ] && [ -f "$cand/src/main.rs" ]; then
			SRC=$cand
			break
		fi
	done
fi
if [ -z "$SRC" ]; then
	if git clone --depth 1 https://github.com/Toren-Linux/Toren-prowl.git "$TMP/prowl" >/dev/null 2>&1; then
		SRC=$TMP/prowl
	fi
fi

if [ -z "$SRC" ] || [ ! -f "$SRC/Cargo.toml" ] || [ ! -f "$SRC/src/main.rs" ]; then
	echo "build-prowl: no toren-prowl Rust crate source (set TOREN_PROWL_SRC or keep a checkout beside this one)" >&2
	exit 1
fi
SRC=$(CDPATH='' cd -- "$SRC" && pwd)

echo "build-prowl: building toren-prowl from $SRC"
cargo build --release --locked --manifest-path "$SRC/Cargo.toml" --target-dir "$TMP/prowl-target"
cp "$TMP/prowl-target/release/toren-prowl" "$OUT_DIR/toren-prowl"
