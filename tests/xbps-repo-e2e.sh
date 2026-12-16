#!/bin/sh
# tests/xbps-repo-e2e.sh — end-to-end: toren update against a local signed XBPS repo
#
# Verifies that a client can consume a repository built and signed by
# packaging/xbps/build-repo.sh (xbps-rindex --sign / --sign-pkg, gated on
# XBPS_SIGNING_KEY), and that xbps enforces the signature:
#
#   1. generate a throwaway RSA signing key,
#   2. build a staged `toren` tree and run build-repo.sh with XBPS_SIGNING_KEY,
#   3. assert the package (.xbps.sig2) is signed and the index carries the
#      signer key (RSA signed),
#   4. serve the repository locally over HTTP,
#   5. install a package from it into a throwaway root whose keyring trusts the
#      signing key — xbps-install verifies the repository and package signatures,
#   6. repeat the install against a root that does not trust the key; xbps must
#      refuse it.
#
# Needs: xbps-create, xbps-rindex, xbps-install, xbps-query, openssl, python3.
# On a machine without xbps (this is not a Void container) the script prints
# SKIP and exits 0. CI runs it in ghcr.io/void-linux/void-glibc-full.
set -eu

REPO_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
BUILD_REPO="$REPO_ROOT/packaging/xbps/build-repo.sh"

WORK=$(mktemp -d -t toren-xbps-e2e.XXXXXX) || exit 1
trap 'rm -rf "$WORK"' EXIT

log() { printf 'e2e: %s\n' "$*"; }
fail() { log "FATAL: $*"; exit 1; }

# --- prerequisites -----------------------------------------------------------
for tool in xbps-create xbps-rindex xbps-install xbps-query openssl python3; do
	command -v "$tool" >/dev/null 2>&1 || {
		log "SKIP: $tool is not installed (this test runs in the Void CI container)"
		exit 0
	}
done

[ -x "$BUILD_REPO" ] || fail "$BUILD_REPO is not executable"
sh -n "$BUILD_REPO" || fail "$BUILD_REPO has shell syntax errors"

KEY="$WORK/toren-e2e.pem"
PUB="$WORK/toren-e2e.pub"
REPO="$WORK/repo"
STAGE="$WORK/stage"
PORT=19081

mkdir -p "$REPO" "$STAGE"

# --- 1. throwaway signing key ----------------------------------------------
log "generating test signing key"
openssl genrsa -out "$KEY" 2048 >/dev/null 2>&1
openssl rsa -in "$KEY" -pubout -out "$PUB" >/dev/null 2>&1

# --- 2. minimal stage holding what build-repo.sh requires ------------------
log "staging a minimal toren package tree"
mkdir -p \
	"$STAGE/usr/bin" \
	"$STAGE/usr/share/toren/session" \
	"$STAGE/usr/share/toren/shell-desktop" \
	"$STAGE/usr/share/toren/hyprland" \
	"$STAGE/usr/share/toren/migrations"
printf '#!/bin/sh\necho "toren-e2e $0"\n' > "$STAGE/usr/bin/toren"
printf '#!/bin/sh\nexec hyprland\n' > "$STAGE/usr/bin/toren-session"
printf '#!/bin/sh\necho "toren-prowl $0"\n' > "$STAGE/usr/bin/toren-prowl"
printf '#!/bin/sh\necho activated\n' > "$STAGE/usr/share/toren/session/toren-activate"
chmod +x "$STAGE/usr/bin/toren" "$STAGE/usr/bin/toren-session" \
	"$STAGE/usr/bin/toren-prowl" \
	"$STAGE/usr/share/toren/session/toren-activate"
printf 'Window { }\n' > "$STAGE/usr/share/toren/shell-desktop/shell.qml"
printf 'exec=hyprland\n' > "$STAGE/usr/share/toren/hyprland/hyprland.conf"
printf '# hyprland.lua\n' > "$STAGE/usr/share/toren/hyprland/hyprland.lua"
# An empty migrations directory: build-repo.sh requires it to exist. Writing
# the directory's name as a file (as this test used to) made the stage
# unbuildable, and a script inside would be executed by the update below.

# --- 3. build and sign the repository --------------------------------------
log "building and signing the repository (XBPS_SIGNING_KEY set)"
XBPS_SIGNING_KEY="$KEY" sh "$BUILD_REPO" "$REPO" "$STAGE" >"$WORK/build.log" 2>&1

PKG=$(ls "$REPO"/toren-*.xbps 2>/dev/null | head -n1)
[ -n "$PKG" ] || { log "no toren package built:"; cat "$WORK/build.log"; fail "build-repo.sh produced no package"; }
[ -f "$PKG.sig2" ] || fail "package is not signed ($PKG.sig2 missing)"
repo_signed() { xbps-query -i -v --repository="$REPO" -L 2>/dev/null | grep -q 'RSA signed'; }
repo_signed || fail "repository index does not carry the signing key"
log "repository signed: $(basename "$PKG") + RSA-signed index"

# --- 4. serve the repository locally ---------------------------------------
log "serving the repository on http://127.0.0.1:$PORT"
( cd "$REPO" && python3 -m http.server "$PORT" >"$WORK/http.log" 2>&1 & echo $! >"$WORK/http.pid" )
HTTP_PID=$(cat "$WORK/http.pid")
trap 'rm -rf "$WORK"; kill "$HTTP_PID" 2>/dev/null || true' EXIT

for i in $(seq 1 100); do
	if python3 -c "import urllib.request; urllib.request.urlopen('http://127.0.0.1:$PORT/x86_64-repodata', timeout=1)" >/dev/null 2>&1; then
		break
	fi
	[ "$i" -eq 100 ] && fail "HTTP server did not start"
	sleep 0.1
done

# --- 5. trust the signing key in a throwaway root --------------------------
# xbps looks for the repository key in /var/db/xbps/keys/<fingerprint>.plist,
# where the fingerprint is the MD5 of the OpenSSH wire encoding of the RSA
# key (lib/pubkey2fp.c). Compute it the same way and write the plist xbps
# expects.
KEYDIR="$WORK/root/var/db/xbps/keys"
mkdir -p "$KEYDIR"
python3 - "$PUB" "$KEYDIR" <<'PY'
import base64, hashlib, os, plistlib, sys
pub_path, keydir = sys.argv[1], sys.argv[2]
pem = open(pub_path, "rb").read()
b64 = b"".join(line.strip() for line in pem.split(b"\n")
               if not line.startswith(b"-----"))
der = base64.b64decode(b64)
def read_tlv(buf, off):
    length = buf[off + 1]
    off += 2
    if length & 0x80:
        n = length & 0x7f
        length = int.from_bytes(buf[off:off + n], "big")
        off += n
    return buf[off:off + length], off + length
spki, _ = read_tlv(der, 0)
_, off = read_tlv(spki, 0)          # algorithm identifier
bits, _ = read_tlv(spki, off)
rsa_seq, _ = read_tlv(bits[1:], 0)  # skip the unused-bits byte
modulus, off = read_tlv(rsa_seq, 0)
exponent, _ = read_tlv(rsa_seq, off)
def mpint(b):
    b = b.lstrip(b"\x00")
    if b and b[0] & 0x80:
        b = b"\x00" + b
    return len(b).to_bytes(4, "big") + b
blob = b"\x00\x00\x00\x07ssh-rsa" + mpint(exponent) + mpint(modulus)
fingerprint = ":".join(f"{x:02x}" for x in hashlib.md5(blob).digest())
plist = {
    "public-key": pem,
    "public-key-size": len(modulus) * 8,
    "signature-by": "Toren Linux",
}
with open(os.path.join(keydir, fingerprint + ".plist"), "wb") as f:
    plistlib.dump(plist, f, fmt=plistlib.FMT_XML)
print(f"trusted key {fingerprint}")
PY

# --- 6. add a dependency-free package to the same signed repo and sign it --
log "adding a dependency-free package to the signed repository"
PKGSTAGE="$WORK/pkgstage"
mkdir -p "$PKGSTAGE/usr/bin"
printf '#!/bin/sh\necho tiny-e2e\n' > "$PKGSTAGE/usr/bin/tiny-e2e"
chmod +x "$PKGSTAGE/usr/bin/tiny-e2e"
(
	cd "$REPO"
	xbps-create -A x86_64 -n tiny-e2e-1.0_1 -s "end-to-end test package" \
		-m "toren-e2e <toren-e2e@example.invalid>" -l "MIT" "$PKGSTAGE" >/dev/null
	xbps-rindex -a "$REPO/tiny-e2e-1.0_1.x86_64.xbps" >/dev/null
	xbps-rindex --sign --signedby "Toren Linux test" --privkey "$KEY" "$REPO" >/dev/null
	xbps-rindex --sign-pkg --privkey "$KEY" "$REPO/tiny-e2e-1.0_1.x86_64.xbps" >/dev/null
)
[ -f "$REPO/tiny-e2e-1.0_1.x86_64.xbps.sig2" ] || fail "test package was not signed"
repo_signed || fail "repository index lost its signing key after adding the package"

# --- 7. install with the key trusted: signatures must verify ---------------
TARGET="$WORK/root"
mkdir -p "$TARGET"
log "installing from the signed repository with the key trusted"
xbps-install -S -r "$TARGET" --repository="http://127.0.0.1:$PORT" -y tiny-e2e >"$WORK/install.log" 2>&1 ||
	{ cat "$WORK/install.log"; fail "xbps-install rejected the signed repository/package"; }
[ -x "$TARGET/usr/bin/tiny-e2e" ] || fail "tiny-e2e was not installed into the root"
log "signed repository consumed end to end (repository + package signatures verified)"

# --- 8. install without the trusted key: xbps must refuse ------------------
UNTRUSTED="$WORK/untrusted"
mkdir -p "$UNTRUSTED"
log "installing from the signed repository without trusting the key (expect refusal)"
if xbps-install -S -r "$UNTRUSTED" --repository="http://127.0.0.1:$PORT" -y tiny-e2e </dev/null >"$WORK/untrusted.log" 2>&1; then
	cat "$WORK/untrusted.log"
	fail "xbps-install accepted a signed repository from an untrusted key"
fi
[ ! -e "$UNTRUSTED/usr/bin/tiny-e2e" ] || fail "tiny-e2e was installed from the untrusted repository"
grep -q 'RSA signed by' "$WORK/untrusted.log" || {
	cat "$WORK/untrusted.log"
	fail "untrusted install failed for an unexpected reason (signed repository was not reached)"
}
log "xbps refused the untrusted signed repository (signature enforcement works)"

log "PASS: toren update against a local signed XBPS repository verified"
