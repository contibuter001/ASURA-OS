#!/bin/sh
# Every shell test in the tree: each tracked `*_test.sh` / `*.test.sh` runs
# under the interpreter its first line names. Found, not listed, so a new test
# is picked up without anyone remembering to wire it into CI.
#
#   sh tests/unit-scripts.sh
set -u

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1

pass=0
failed=""
for f in $(git ls-files '*_test.sh' '*.test.sh'); do
    case "$(head -n1 "$f")" in
        *bash*) run=bash ;;
        *) run=sh ;;
    esac
    if out=$($run "$f" 2>&1 </dev/null); then
        echo "PASS  $f"
        pass=$((pass + 1))
    else
        echo "FAIL  $f"
        printf '%s\n' "$out" | tail -n 15 | sed 's/^/      /'
        failed="$failed $f"
    fi
done

if [ -n "$failed" ]; then
    echo "unit scripts: $pass passed, failed:$failed"
    exit 1
fi
echo "unit scripts: $pass passed"
