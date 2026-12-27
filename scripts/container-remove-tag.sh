#!/bin/sh
# CP14.25. Podman image exists returns 1 only for an absent image.
set -eu
engine=${CONTAINER_ENGINE:-podman}
"$engine" untag "$1" "$1"
status=0
"$engine" image exists "$1" || status=$?
[ "$status" = 1 ] || { echo "Cannot confirm tag removal: $1" >&2; exit 1; }
