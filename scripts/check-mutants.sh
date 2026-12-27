#!/bin/sh
# Whether a run of cargo-mutants (its directory, mutants.out by default) let a
# fault through that scripts/mutants-accepted.txt does not list.
set -eu

out=${1:-mutants.out}
here=$(dirname "$0")
missed=$(mktemp)
accepted=$(mktemp)
trap 'rm -f "$missed" "$accepted"' EXIT

for file in "$out/missed.txt" "$out/timeout.txt" "$here/mutants-accepted.txt"; do
  [ -f "$file" ] && [ -r "$file" ] || { echo "Missing mutation results or policy: $file" >&2; exit 1; }
done
if [ -s "$out/timeout.txt" ]; then
  echo "Inconclusive mutation tests. Review each timeout before retrying." >&2
  cat "$out/timeout.txt" >&2
  exit 1
fi

# file:line:column: what  ->  file: what
sed -E 's/^([^:]+):[0-9]+:[0-9]+: /\1: /' "$out/missed.txt" >"$missed"
LC_ALL=C sort -o "$missed" "$missed"
grep -v '^#' "$here/mutants-accepted.txt" | LC_ALL=C sort >"$accepted"

new=$(LC_ALL=C comm -13 "$accepted" "$missed")
echo "Missed: $(wc -l <"$missed"), timed out: $(wc -l <"$out/timeout.txt")"
if [ -n "$new" ]; then
  echo "No test catches these, and they are not accepted:"
  echo "$new"
  exit 1
fi
