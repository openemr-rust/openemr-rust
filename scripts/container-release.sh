#!/bin/sh
# Assemble, sign (OpenSSH Ed25519), and optionally publish an openemr-rust OCI
# release bundle (spec/containerization-with-podman/index.md, CP14.5, CP14.20,
# CP14.21).
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
archive=""
sbom=""
provenance=""
signing_key=""
signer_id=""
out_dir=""
publish=""

usage() {
  cat >&2 <<'EOF'
usage: scripts/container-release.sh --archive <tar> --sbom <cdx.json> --provenance <json> \
  --signing-key <ed25519_key> --signer-id <id> --out-dir <bundle_dir> [--publish <registry/repo:tag>]
EOF
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --archive) archive=$2; shift 2 ;;
    --sbom) sbom=$2; shift 2 ;;
    --provenance) provenance=$2; shift 2 ;;
    --signing-key) signing_key=$2; shift 2 ;;
    --signer-id) signer_id=$2; shift 2 ;;
    --out-dir) out_dir=$2; shift 2 ;;
    --publish) publish=$2; shift 2 ;;
    *) usage ;;
  esac
done

[ -f "$archive" ] && [ -f "$sbom" ] && [ -f "$provenance" ] && [ -f "$signing_key" ] && [ -n "$signer_id" ] && [ -n "$out_dir" ] || usage

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

mkdir -p "$out_dir"
archive_name=$(basename "$archive")
sbom_name=$(basename "$sbom")
prov_name=$(basename "$provenance")

cp "$archive" "$out_dir/$archive_name"
cp "$sbom" "$out_dir/$sbom_name"
cp "$provenance" "$out_dir/$prov_name"

oci_digest=$(python3 "$here/scripts/container-archive.py" validate "$out_dir/$archive_name" "$out_dir/$prov_name" "$here")
# CP14.19. Always scan the staged bytes, including an offline rebuild.
case "$archive_name" in
  openemr-full-*.oci.tar) target=full ;;
  openemr-server-*.oci.tar) target=server ;;
  openemr-migrate-*.oci.tar) target=migrate ;;
  *) echo "Unsupported release archive: $archive_name" >&2; exit 1 ;;
esac
archive_sha=$(sha256_file "$out_dir/$archive_name")
sh "$here/scripts/container-verify.sh" --target "$target" --archive "$out_dir/$archive_name" --scan-only
[ "$(sha256_file "$out_dir/$archive_name")" = "$archive_sha" ] || {
  echo "Archive changed during scan" >&2
  exit 1
}
sbom_sha=$(sha256_file "$out_dir/$sbom_name")
prov_sha=$(sha256_file "$out_dir/$prov_name")

manifest="$out_dir/release-manifest.json"
python3 - "$manifest" "$signer_id" "$oci_digest" "$archive_name" "$archive_sha" "$sbom_name" "$sbom_sha" "$prov_name" "$prov_sha" <<'PY'
import json, pathlib, sys
out, signer, oci_digest, aname, asha, sname, ssha, pname, psha = sys.argv[1:]
doc = {
    "schema": "openemr-rust.release-manifest/v1",
    "signer": signer,
    "oci_manifest_digest": oci_digest,
    "files": {
        aname: asha,
        sname: ssha,
        pname: psha,
    },
}
pathlib.Path(out).write_text(json.dumps(doc, indent=2, sort_keys=True) + "\n")
PY

rm -f "$manifest.sig"
ssh-keygen -Y sign -f "$signing_key" -n openemr-rust-container "$manifest" >/dev/null
echo "=== signed release bundle written to $out_dir ($oci_digest)"

if [ -n "$publish" ]; then
  engine=${CONTAINER_ENGINE:-podman}
  verified=$(python3 "$here/scripts/container-archive.py" verified "$out_dir")
  loaded=$(sh "$here/scripts/container-load.sh" "$verified")
  "$engine" tag "$loaded" "$publish"
  "$engine" push "$publish"
  echo "=== published $publish"
fi
