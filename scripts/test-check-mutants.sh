#!/bin/sh
# W0.3. A missing report or an inconclusive run cannot be a completed pass.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
expect_failure() {
  if "$here/check-mutants.sh" "$out" >/dev/null 2>&1; then
    echo "expected failure for $1" >&2
    exit 1
  fi
}
expect_failure "missing files"
: >"$out/missed.txt"
expect_failure "missing timeout report"
echo "synthetic timeout" >"$out/timeout.txt"
expect_failure "timeout"
: >"$out/timeout.txt"
echo "synthetic miss" >"$out/missed.txt"
expect_failure "new miss"
: >"$out/missed.txt"
"$here/check-mutants.sh" "$out"
