#!/bin/sh
# CP14.25. Invoked only with the verified archive path. Preserve load's status.
set -eu
output=$("${CONTAINER_ENGINE:-podman}" load -i "$1")
printf '%s\n' "$output" | awk '
  /^Loaded image(\(s\))?: / {
    sub(/^Loaded image(\(s\))?: /, "")
    if ($0 ~ /^[a-zA-Z0-9][a-zA-Z0-9._:@\/-]*$/) ref=$0
    count++
  }
  END {
    if (count != 1 || ref == "") {
      print "Expected exactly one loaded image reference" > "/dev/stderr"
      exit 1
    }
    print ref
  }'
