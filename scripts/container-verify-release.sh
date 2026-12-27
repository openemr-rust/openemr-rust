#!/bin/sh
# Verify a signed openemr-rust OCI release bundle against a separately trusted
# OpenSSH allowed_signers file, load the portable OCI archive, and optionally
# run smoke tests without pulling from any registry (CP14.20, CP14.21, CP14.25).
set -eu

bundle=""
allowed_signers=""
smoke=false
target=full
here=$(cd "$(dirname "$0")/.." && pwd)

usage() {
  cat >&2 <<'EOF'
usage: scripts/container-verify-release.sh --bundle <dir> --allowed-signers <file> [--smoke] [--target <full|server|migrate>]
EOF
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle) bundle=$2; shift 2 ;;
    --allowed-signers) allowed_signers=$2; shift 2 ;;
    --smoke) smoke=true; shift ;;
    --target) target=$2; shift 2 ;;
    *) usage ;;
  esac
done

[ -d "$bundle" ] && [ -f "$allowed_signers" ] || usage
manifest="$bundle/release-manifest.json"
sig="$manifest.sig"
[ -f "$manifest" ] && [ -f "$sig" ] || {
  echo "FAIL: missing release-manifest.json or .sig in $bundle" >&2
  exit 1
}

signer=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["signer"])' "$manifest")
ssh-keygen -Y verify -f "$allowed_signers" -I "$signer" -n openemr-rust-container -s "$sig" < "$manifest"

archive=$(python3 "$here/scripts/container-archive.py" verified "$bundle")
loaded=$(sh "$here/scripts/container-load.sh" "$archive")
echo "OK: loaded $loaded from portable OCI archive"

if [ "$smoke" = "true" ]; then
  sh "$here/scripts/container-verify.sh" --target "$target" --image "$loaded" --archive "$archive" --pull-never --skip-scan
fi
