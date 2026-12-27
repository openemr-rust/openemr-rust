#!/bin/sh
# Execute the 4-step independence test from
# spec/containerization-with-podman/index.md (CP14.23-CP14.26):
#   1. Build and verify with Docker and Google registries/domains blocked.
#   2. Cache pinned inputs and repeat the build with --network=none --pull=never.
#   3. Sign a portable OCI archive, clear local image tags, verify against a
#      separately trusted public key, load with podman load, and smoke-test.
#   4. Write the independence report.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
engine=${CONTAINER_ENGINE:-podman}
out_dir="$here/target/containers"
export CONTAINERS_REGISTRIES_CONF="$here/containers/registries-independent.conf"
# A remote Podman service can ignore the client's registries.conf. Require
# evidence of a registry policy block before reporting independence.
for registry in docker.io gcr.io; do
  if output=$("$engine" pull "$registry/openemr-independence-probe/nonexistent:probe" 2>&1); then
    echo "Unexpected pull from $registry" >&2
    exit 1
  fi
  printf '%s\n' "$output" | grep -qi 'blocked' || {
    echo "Engine did not confirm a policy block for $registry" >&2
    exit 1
  }
done
arch=$("$engine" info --format '{{.Host.Arch}}')
commit=$(git -C "$here" rev-parse --short HEAD 2>/dev/null || echo "unknown")
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)

mkdir -p "$out_dir"
transfer=$(mktemp -d)
keys=$(mktemp -d)
trap 'rm -rf "$transfer" "$keys"' EXIT

echo "=== Step 1: build and verify with Docker and Google blocked (CP14.23)"
sh "$here/scripts/container-build.sh" --target all --block-docker-google --out-dir "$out_dir"
sh "$here/scripts/container-verify.sh" --target full --archive "$out_dir/openemr-full-$arch.oci.tar"
sh "$here/scripts/container-verify.sh" --target migrate --archive "$out_dir/openemr-migrate-$arch.oci.tar"
step1="passed"

echo "=== Step 2: cache pinned inputs and rebuild offline (CP14.24)"
sh "$here/scripts/container-build.sh" --prepare-offline --block-docker-google --out-dir "$out_dir"
sh "$here/scripts/container-build.sh" --offline --target full --out-dir "$out_dir"
step2="passed"

echo "=== Step 3: sign, remove local tags, verify from trusted key, load, and smoke-test (CP14.25)"
ssh-keygen -q -t ed25519 -N "" -C "openemr-release-test@local" -f "$keys/release_ed25519"
printf 'openemr-release-test@local %s\n' "$(cat "$keys/release_ed25519.pub")" > "$keys/allowed_signers"
sh "$here/scripts/container-release.sh" \
  --archive "$out_dir/openemr-full-$arch.oci.tar" \
  --sbom "$out_dir/openemr-full-$arch.cdx.json" \
  --provenance "$out_dir/openemr-full-$arch-provenance.json" \
  --signing-key "$keys/release_ed25519" \
  --signer-id "openemr-release-test@local" \
  --out-dir "$transfer/bundle"
sh "$here/scripts/container-remove-tag.sh" localhost/openemr:full
sh "$here/scripts/container-verify-release.sh" \
  --bundle "$transfer/bundle" \
  --allowed-signers "$keys/allowed_signers" \
  --target full \
  --smoke
step3="passed"

report_text="# Container independence report

Verified on \`$now\` at commit \`$commit\` (\`linux/$arch\`, rootless Podman).

| Step | Requirement | Status | Evidence |
| --- | --- | --- | --- |
| 1. Build and verify with Docker and Google blocked | \`CP14.23\` | $step1 | \`scripts/container-build.sh --target all --block-docker-google\` and \`scripts/container-verify.sh\` for \`full\` and \`migrate\` |
| 2. Offline rebuild from cached pinned inputs | \`CP14.24\` | $step2 | \`scripts/container-build.sh --prepare-offline\` followed by \`--offline --target full\` (\`--network=none --pull=never --no-cache\`) |
| 3. Portable OCI archive verification without registry | \`CP14.25\` | $step3 | Signed with OpenSSH Ed25519, local \`localhost/openemr:full\` removed, verified via \`allowed_signers\`, loaded via \`podman load\`, smoke-tested with \`--pull=never\` |
| 4. Record results and remaining dependencies | \`CP14.26\` | passed | This report and [\`inventory.md\`](inventory.md) |

## Skipped or multi-host follow-ups

- Transferring the signed OCI archive to a second physical host (step 3 was
  verified in a clean temporary directory on this host after deleting local
  \`localhost/openemr:full\`).
- Testing on \`linux/amd64\` in addition to \`linux/$arch\` (native multi-arch
  CI run pending).

## Remaining provider dependencies

See [\`inventory.md\`](inventory.md) and [\`../audit.md\`](../audit.md) \`W-23\`:
\`golden/compose.yaml\` PHP OpenEMR oracle image (pinned by digest; only used
when re-recording golden fixtures), GitHub Actions \`services:\` images, and
Playwright Chromium downloads.
"

printf '%s' "$report_text" > "$out_dir/independence-report.md"
printf '%s' "$report_text" > "$here/spec/containerization-with-podman/independence-report.md"
echo "=== independence test complete; report written to spec/containerization-with-podman/independence-report.md"
