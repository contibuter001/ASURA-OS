#!/bin/sh
# toren-pkg-add against stand-in xbps tools: bad names are refused before any
# prompt, an ordinary user goes through pkexec with the flags intact, and root
# hands the packages to xbps-install / xbps-remove after a snapshot. A stand-in
# `id` decides who is asking, so the test reads the same as root or not.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
bin=$(mktemp -d)
trap 'rm -rf "$bin"' EXIT
log=$bin/log
: >"$log"

cat >"$bin/id" <<'EOF'
#!/bin/sh
[ "${1:-}" = -u ] && { echo "${FAKE_UID:-1000}"; exit 0; }
exec /usr/bin/id "$@"
EOF
cat >"$bin/pkexec" <<'EOF'
#!/bin/sh
echo "pkexec $*" >>"$LOG"
FAKE_UID=0 exec "$@"
EOF
for tool in xbps-install xbps-remove toren; do
    printf '#!/bin/sh\necho "%s $*" >>"$LOG"\n' "$tool" >"$bin/$tool"
done
chmod +x "$bin"/*
export LOG=$log PATH="$bin:$here:$PATH"

fail() { echo "FAIL: $*" >&2; exit 1; }
code() { rc=0; "$@" >/dev/null 2>&1 </dev/null || rc=$?; echo $rc; }

[ "$(code toren-pkg-add)" = 2 ] || fail "no package names was accepted"
[ "$(code toren-pkg-add -x)" = 2 ] || fail "a name that looks like an option was accepted"
[ "$(code toren-pkg-add 'foo;rm')" = 2 ] || fail "a name with shell characters was accepted"
! grep -q . "$log" || fail "a refused request still ran something"

toren-pkg-add plain >/dev/null 2>&1 || fail "a plain install failed"
grep -q '^pkexec .*toren-pkg-add plain$' "$log" || fail "an ordinary user's install did not go through pkexec"
grep -q '^toren snapshot create --reason install$' "$log" || fail "no snapshot was taken before the change"
grep -q '^xbps-install -y plain$' "$log" || fail "xbps-install was not given the package"

: >"$log"
toren-pkg-remove old >/dev/null 2>&1 || fail "a removal failed"
grep -q '^pkexec .*toren-pkg-add  *--remove old$' "$log" || fail "--remove was lost on the way through pkexec"
grep -q '^xbps-remove -y old$' "$log" || fail "xbps-remove was not given the package"
! grep -q '^xbps-install' "$log" || fail "a removal installed something"

: >"$log"
FAKE_UID=0 toren-pkg-add --status a b >/dev/null 2>&1 || fail "a root install failed"
! grep -q '^pkexec' "$log" || fail "root was asked for a password"
grep -q '^xbps-install -y a b$' "$log" || fail "root's packages did not all reach xbps-install"
echo ok
