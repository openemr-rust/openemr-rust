#!/bin/sh
# Build openemr-rust OCI images with rootless Podman, export portable OCI
# archives, collect CycloneDX SBOMs, and write SLSA v1 JSON build provenance
# (spec/containerization-with-podman/index.md, CP14.1, CP14.4, CP14.20, CP14.24).
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
target=full
platform=""
out_dir="$here/target/containers"
block=false
prepare_offline=false
offline=false

usage() {
  cat >&2 <<'EOF'
usage: scripts/container-build.sh [options]
  --target <postgres19|mariadb|server|migrate|web-assets|full|all>
  --platform <os/arch>
  --out-dir <dir>
  --block-docker-google
  --prepare-offline
  --offline
EOF
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --target)
      [ "$#" -ge 2 ] || usage
      target=$2
      shift 2
      ;;
    --platform)
      [ "$#" -ge 2 ] || usage
      platform=$2
      shift 2
      ;;
    --out-dir)
      [ "$#" -ge 2 ] || usage
      out_dir=$2
      shift 2
      ;;
    --block-docker-google)
      block=true
      shift
      ;;
    --prepare-offline)
      prepare_offline=true
      shift
      ;;
    --offline)
      offline=true
      shift
      ;;
    *)
      usage
      ;;
  esac
done

engine=${CONTAINER_ENGINE:-podman}
trivy_db_repo=${TRIVY_DB_REPOSITORY:-ghcr.io/aquasecurity/trivy-db:2}
trivy_java_db_repo=${TRIVY_JAVA_DB_REPOSITORY:-ghcr.io/aquasecurity/trivy-java-db:1}
trivy_checks_repo=${TRIVY_CHECKS_BUNDLE_REPOSITORY:-ghcr.io/aquasecurity/trivy-checks:2}
sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

mkdir -p "$out_dir"
if [ "$block" = "true" ]; then
  export CONTAINERS_REGISTRIES_CONF="$here/containers/registries-independent.conf"
fi

plat_args=""
if [ -n "$platform" ]; then
  plat_args="--platform $platform"
fi

block_args() {
  if [ "$block" = "true" ]; then
    printf '%s\n' \
      --add-host docker.io:127.0.0.1 \
      --add-host index.docker.io:127.0.0.1 \
      --add-host registry-1.docker.io:127.0.0.1 \
      --add-host auth.docker.io:127.0.0.1 \
      --add-host gcr.io:127.0.0.1 \
      --add-host mirror.gcr.io:127.0.0.1 \
      --add-host pkg.dev:127.0.0.1 \
      --add-host storage.googleapis.com:127.0.0.1
  fi
}

stage_dir=""
cleanup() {
  if [ -n "$stage_dir" ] && [ -d "$stage_dir" ]; then
    rm -rf "$stage_dir"
  fi
}
trap cleanup EXIT

cache_dir="$here/target/offline-cache"
if [ "$prepare_offline" = "true" ]; then
  mkdir -p "$cache_dir/vendor" "$cache_dir/pnpm-store"
  for pair in \
    "rootfs-toolchain:localhost/openemr-builder-rootfs:cache" \
    "rust-toolchain:localhost/openemr-builder-rust:cache" \
    "web-toolchain:localhost/openemr-builder-web:cache"
  do
    st=${pair%%:*}
    tag=${pair#*:}
    echo "=== caching builder stage $st as $tag"
    # shellcheck disable=SC2086
    set -- $plat_args --target "$st" -t "$tag" -f "$here/Containerfile" "$here"
    if [ "$block" = "true" ]; then
      # shellcheck disable=SC2046
      set -- $(block_args) "$@"
    fi
    "$engine" build "$@"
  done

  echo "=== vendoring Rust crates into target/offline-cache/vendor"
  rm -rf "$cache_dir/vendor"
  mkdir -p "$cache_dir/vendor"
  "$engine" run --rm --network=host \
    -v "$here:/src:ro" \
    -v "$cache_dir:/cache" \
    -w /src \
    localhost/openemr-builder-rust:cache \
    sh -eu -c 'cargo vendor --locked /cache/vendor > /cache/cargo-config.toml'
  python3 - "$cache_dir/cargo-config.toml" <<'PY'
import pathlib, sys
p = pathlib.Path(sys.argv[1])
p.write_text(p.read_text().replace('directory = "/cache/vendor"', 'directory = "/src/.offline-cache/vendor"'))
PY

  echo "=== fetching pnpm store and metadata cache into target/offline-cache/"
  rm -rf "$cache_dir/pnpm-store" "$cache_dir/xdg-cache"
  mkdir -p "$cache_dir/pnpm-store" "$cache_dir/xdg-cache"
  "$engine" run --rm \
    -v "$here/openemr-web/package.json:/src/openemr-web/package.json:ro" \
    -v "$here/openemr-web/pnpm-lock.yaml:/src/openemr-web/pnpm-lock.yaml:ro" \
    -v "$cache_dir/pnpm-store:/store" \
    -v "$cache_dir/xdg-cache:/xdg-cache" \
    -e XDG_CACHE_HOME=/xdg-cache \
    -e pnpm_config_manage_package_manager_versions=false \
    -e pnpm_config_package_import_method=copy \
    -w /src/openemr-web \
    localhost/openemr-builder-web:cache \
    sh -eu -c 'pnpm fetch --store-dir /store && pnpm install --frozen-lockfile --store-dir /store --ignore-scripts'
  echo "=== offline cache prepared at $cache_dir"
  exit 0
fi

if [ "$offline" = "true" ]; then
  if [ ! -d "$cache_dir/vendor" ] || [ ! -f "$cache_dir/cargo-config.toml" ] || [ ! -d "$cache_dir/pnpm-store" ]; then
    echo "offline cache missing at $cache_dir; run scripts/container-build.sh --prepare-offline first" >&2
    exit 1
  fi
  stage_dir="$here/.offline-cache"
  rm -rf "$stage_dir"
  cp -R "$cache_dir" "$stage_dir"
fi

arch_label() {
  if [ -n "$platform" ]; then
    printf '%s' "${platform#linux/}"
  else
    "$engine" info --format '{{.Host.Arch}}'
  fi
}
arch=$(arch_label)
fedora_base=$(sed -n 's/^ARG FEDORA_BASE=//p' "$here/Containerfile" | head -n 1)
git_commit=$(git -C "$here" rev-parse HEAD 2>/dev/null || echo "unknown")
cargo_lock_sha=$(sha256_file "$here/Cargo.lock")
pnpm_lock_sha=$(sha256_file "$here/openemr-web/pnpm-lock.yaml")
# Identify the actual inputs even when building a modified checkout.
inputs=$(git -C "$here" ls-files -z --cached --others --exclude-standard -- Cargo.toml Cargo.lock rust-toolchain.toml Containerfile .containerignore openemr openemr-auth openemr-core openemr-db openemr-migrate openemr-schema openemr-server openemr-web spec containers/postgres19 containers/mariadb scripts/container-build.sh | python3 -c '
import hashlib, pathlib, sys
root = pathlib.Path(sys.argv[1])
h = hashlib.sha256()
for path in sorted(sys.stdin.buffer.read().split(b"\0")):
    file = root / path.decode()
    if path and file.is_file():
        h.update(path + b"\0" + hashlib.sha256(file.read_bytes()).digest())
print(h.hexdigest())' "$here")

write_provenance() {
  img_tag=$1
  archive_path=$2
  out_json=$3
  digest=$(python3 "$here/scripts/container-archive.py" digest "$archive_path")
  built_at=$(python3 -c 'import datetime; print(datetime.datetime.now(datetime.timezone.utc).isoformat())')
  archive_sha=$(sha256_file "$archive_path")
  python3 - "$out_json" "$img_tag" "$digest" "$archive_sha" "$arch" "$git_commit" "$fedora_base" "$cargo_lock_sha" "$pnpm_lock_sha" "$built_at" "$offline" "$inputs" <<'PY'
import json, pathlib, sys
out, tag, digest, asha, arch, commit, fbase, csha, psha, ts, offline, inputs = sys.argv[1:]
doc = {
    "_type": "https://in-toto.io/Statement/v1",
    "subject": [
        {
            "name": tag,
            "digest": {"sha256": digest.removeprefix("sha256:")},
        },
        {
            "name": pathlib.Path(out).name.replace("-provenance.json", ".oci.tar"),
            "digest": {"sha256": asha},
        },
    ],
    "predicateType": "https://slsa.dev/provenance/v1",
    "predicate": {
        "buildDefinition": {
            "buildType": "https://openemr-rust.github.io/podman-container-build/v1",
            "externalParameters": {
                "target": tag,
                "architecture": arch,
                "offline": offline == "true",
            },
            "resolvedDependencies": [
                {"uri": "file://build-inputs", "digest": {"sha256": inputs}},
                {"uri": "git+local", "digest": {"sha1": commit}},
                {"uri": f"oci://{fbase}"},
                {"uri": "file://Cargo.lock", "digest": {"sha256": csha}},
                {"uri": "file://openemr-web/pnpm-lock.yaml", "digest": {"sha256": psha}},
            ],
        },
        "runDetails": {
            "builder": {"id": "scripts/container-build.sh"},
            "metadata": {"finishedOn": ts},
        },
    },
}
pathlib.Path(out).write_text(json.dumps(doc, indent=2) + "\n")
PY
}

build_one() {
  name=$1
  case "$name" in
    postgres19)
      tag="localhost/openemr-postgres19:45"
      ctx="$here/containers/postgres19"
      cfile="$here/containers/postgres19/Containerfile"
      is_app=false
      ;;
    mariadb)
      tag="localhost/openemr-mariadb:45"
      ctx="$here/containers/mariadb"
      cfile="$here/containers/mariadb/Containerfile"
      is_app=false
      ;;
    server|migrate|web-assets|full)
      tag="localhost/openemr:$name"
      ctx="$here"
      cfile="$here/Containerfile"
      is_app=true
      ;;
    *)
      usage
      ;;
  esac

  echo "=== building $name ($tag)"
  # shellcheck disable=SC2086
  set -- $plat_args -t "$tag" -f "$cfile"
  if [ "$is_app" = "true" ]; then
    set -- "$@" --target "$name"
  fi
  if [ "$offline" = "true" ]; then
    set -- "$@" --network=none --pull=never --no-cache
    if [ "$is_app" = "true" ]; then
      set -- "$@" \
        --build-arg OFFLINE=true \
        --build-arg ROOTFS_TOOLCHAIN_BASE=localhost/openemr-builder-rootfs:cache \
        --build-arg RUST_TOOLCHAIN_BASE=localhost/openemr-builder-rust:cache \
        --build-arg WEB_TOOLCHAIN_BASE=localhost/openemr-builder-web:cache
    fi
  elif [ "$block" = "true" ]; then
    # shellcheck disable=SC2046
    set -- $(block_args) "$@"
  fi
  "$engine" build "$@" "$ctx"

  archive="$out_dir/openemr-$name-$arch.oci.tar"
  rm -f "$archive"
  "$engine" save --format oci-archive -o "$archive" "$tag"
  echo "=== saved $archive"

  if [ "$name" = "server" ] || [ "$name" = "migrate" ] || [ "$name" = "full" ]; then
    sbom_dir="$out_dir/sbom-$name-$arch"
    rm -rf "$sbom_dir"
    mkdir -p "$sbom_dir"
    cid=$("$engine" create "$tag")
    "$engine" cp "$cid:/usr/share/openemr/sbom/." "$sbom_dir/" || true
    "$engine" rm "$cid" >/dev/null
    if command -v trivy >/dev/null 2>&1; then
      trivy_oci_dir=$(mktemp -d)
      tar -xf "$archive" -C "$trivy_oci_dir"
      trivy_offline=""
      if [ "$offline" = "true" ]; then
        trivy_offline="--skip-db-update --offline-scan"
      fi
      # shellcheck disable=SC2086
      if ! trivy image --quiet --disable-telemetry \
        --db-repository "$trivy_db_repo" \
        --java-db-repository "$trivy_java_db_repo" \
        --checks-bundle-repository "$trivy_checks_repo" \
        $trivy_offline --format cyclonedx --output "$out_dir/openemr-$name-$arch.cdx.json" --input "$trivy_oci_dir"; then
        trivy image --quiet --disable-telemetry \
          --db-repository "$trivy_db_repo" \
          --java-db-repository "$trivy_java_db_repo" \
          --checks-bundle-repository "$trivy_checks_repo" \
          --skip-db-update --offline-scan --format cyclonedx --output "$out_dir/openemr-$name-$arch.cdx.json" --input "$trivy_oci_dir"
      fi
      rm -rf "$trivy_oci_dir"
      echo "=== wrote $out_dir/openemr-$name-$arch.cdx.json"
    elif [ -n "$(ls -A "$sbom_dir" 2>/dev/null || true)" ]; then
      first=$(find "$sbom_dir" -type f -name '*.cdx.json' | head -n 1)
      cp "$first" "$out_dir/openemr-$name-$arch.cdx.json"
    fi
  fi

  write_provenance "$tag" "$archive" "$out_dir/openemr-$name-$arch-provenance.json"
  echo "=== wrote $out_dir/openemr-$name-$arch-provenance.json"
}

if [ "$target" = "all" ]; then
  for t in postgres19 server migrate web-assets full; do
    build_one "$t"
  done
else
  build_one "$target"
fi
