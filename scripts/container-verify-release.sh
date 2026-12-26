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

python3 - "$bundle" "$manifest" <<'PY'
import hashlib, json, pathlib, sys, tarfile

bundle = pathlib.Path(sys.argv[1])
doc = json.loads(pathlib.Path(sys.argv[2]).read_text())

def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()

archive = None
for name, expected in doc["files"].items():
    p = bundle / name
    if not p.is_file():
        raise SystemExit(f"FAIL: missing bundle file {name}")
    actual = sha256(p)
    if actual != expected:
        raise SystemExit(f"FAIL: digest mismatch for {name}: expected {expected}, got {actual}")
    if name.endswith(".oci.tar"):
        archive = p

if archive is None:
    raise SystemExit("FAIL: bundle manifest lists no .oci.tar archive")

with tarfile.open(archive, "r") as tf:
    idx = json.load(tf.extractfile("index.json"))
    oci_digest = idx["manifests"][0]["digest"]
if oci_digest != doc["oci_manifest_digest"]:
    raise SystemExit(f"FAIL: OCI manifest digest mismatch: expected {doc['oci_manifest_digest']}, got {oci_digest}")
print(f"OK: verified manifest signature, file digests, and OCI manifest digest {oci_digest}")
PY

archive=$(find "$bundle" -maxdepth 1 -name '*.oci.tar' | head -n 1)
engine=${CONTAINER_ENGINE:-podman}
loaded=$("$engine" load -i "$archive" | sed -n 's/^Loaded image[^:]*: //p' | tail -n 1)
echo "OK: loaded $loaded from portable OCI archive"

if [ "$smoke" = "true" ]; then
  sh "$here/scripts/container-verify.sh" --target "$target" --image "$loaded" --archive "$archive" --pull-never --skip-scan
fi
