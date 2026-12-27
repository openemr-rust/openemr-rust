#!/bin/sh
# Verify an openemr-rust OCI image: metadata, absence of shells/package
# managers/setuid files, hardened runtime smoke tests (non-root, read-only,
# cap-drop ALL, no-new-privileges, secret mounts, DNS, verified PQ TLS,
# persistent volume, shell-less health probe, graceful SIGTERM), and
# coverage-checked vulnerability scans (CP14.11-CP14.19).
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
target=full
image=""
archive=""
skip_scan=false
export PYTHONPATH="$here/scripts"
export PYTHONDONTWRITEBYTECODE=1
scan_only=false
lock_dir=$here
skip_runtime=false
pull_never=false

usage() {
  cat >&2 <<'EOF'
usage: scripts/container-verify.sh [options]
  --target <full|server|migrate|postgres19>
  --image <ref>
  --archive <oci-archive>
  --pull-never
  --skip-scan
  --skip-runtime
  --scan-only
  --lock-dir <source directory>
EOF
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --target) target=$2; shift 2 ;;
    --image) image=$2; shift 2 ;;
    --archive) archive=$2; shift 2 ;;
    --pull-never) pull_never=true; shift ;;
    --skip-scan) skip_scan=true; shift ;;
    --skip-runtime) skip_runtime=true; shift ;;
    --scan-only) scan_only=true; skip_runtime=true; shift ;;
    --lock-dir) lock_dir=$2; shift 2 ;;
    *) usage ;;
  esac
done

engine=${CONTAINER_ENGINE:-podman}
trivy_db_repo=${TRIVY_DB_REPOSITORY:-ghcr.io/aquasecurity/trivy-db:2}
trivy_java_db_repo=${TRIVY_JAVA_DB_REPOSITORY:-ghcr.io/aquasecurity/trivy-java-db:1}
trivy_checks_repo=${TRIVY_CHECKS_BUNDLE_REPOSITORY:-ghcr.io/aquasecurity/trivy-checks:2}
arch=$("$engine" info --format '{{.Host.Arch}}')
if [ -z "$image" ]; then
  case "$target" in
    postgres19) image="localhost/openemr-postgres19:45" ;;
    *) image="localhost/openemr:$target" ;;
  esac
fi
if [ -z "$archive" ]; then
  archive="$here/target/containers/openemr-$target-$arch.oci.tar"
fi

if [ "$scan_only" = true ]; then
  [ "$skip_scan" = false ] && [ "$target" != postgres19 ] && [ -f "$archive" ] || usage
else
  echo "=== inspecting image metadata: $image"
  user_val=$("$engine" image inspect --format '{{.Config.User}}' "$image")
  entrypoint_json=$("$engine" image inspect --format '{{json .Config.Entrypoint}}' "$image")
  case "$target" in
    postgres19) expected_user="26:26" ;;
    *) expected_user="65532:65532" ;;
  esac
  if [ "$user_val" != "$expected_user" ]; then
    echo "FAIL: expected User=$expected_user, got User=$user_val" >&2
    exit 1
  fi
  case "$entrypoint_json" in
    \[*\]) ;;
    *)
      echo "FAIL: entrypoint must be exec-form JSON array, got: $entrypoint_json" >&2
      exit 1
      ;;
  esac
fi

if [ "$target" != "postgres19" ] && [ -f "$archive" ]; then
  echo "=== verifying runtime archive has no shell, package manager, or setuid/setgid files"
  python3 - "$archive" <<'PY'
import io, json, sys, tarfile

archive = sys.argv[1]
forbidden = {"bin/sh", "bin/bash", "usr/bin/sh", "usr/bin/bash", "usr/bin/dnf", "usr/bin/rpm"}
found_forbidden = []
found_suid = []
with tarfile.open(archive, "r") as outer:
    index = json.load(outer.extractfile("index.json"))
    digest = index["manifests"][0]["digest"].split(":", 1)[1]
    manifest = json.load(outer.extractfile(f"blobs/sha256/{digest}"))
    for layer in manifest["layers"]:
        ldig = layer["digest"].split(":", 1)[1]
        raw = outer.extractfile(f"blobs/sha256/{ldig}").read()
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:*") as ltar:
            for member in ltar.getmembers():
                name = member.name.lstrip("./")
                if name in forbidden:
                    found_forbidden.append(name)
                if member.mode & 0o6000:
                    found_suid.append(f"{name} ({oct(member.mode)})")
if found_forbidden or found_suid:
    print(f"FAIL: forbidden files={found_forbidden}, suid/sgid={found_suid}", file=sys.stderr)
    sys.exit(1)
print("OK: no shells, package managers, or setuid/setgid binaries in runtime image")
PY
fi

suffix="$$"
net="openemr-verify-$suffix"
vol="openemr-verify-site-$suffix"
pg_name="openemr-verify-pg-$suffix"
app_name="openemr-verify-app-$suffix"
sec_pg="oe_pg_pw_$suffix"
sec_db="oe_db_url_$suffix"
sec_sign="oe_sign_key_$suffix"
sec_dbk="oe_db_key_$suffix"
sec_first="oe_first_pw_$suffix"
tmpdir=$(mktemp -d)
chmod 0755 "$tmpdir"
cleanup() {
  "$engine" rm -f "$app_name" "$pg_name" >/dev/null 2>&1 || true
  for s in "$sec_pg" "$sec_db" "$sec_sign" "$sec_dbk" "$sec_first"; do
    "$engine" secret rm "$s" >/dev/null 2>&1 || true
  done
  "$engine" volume rm -f "$vol" >/dev/null 2>&1 || true
  "$engine" network rm -f "$net" >/dev/null 2>&1 || true
  rm -rf "$tmpdir"
}
trap cleanup EXIT

pull_arg=""
if [ "$pull_never" = "true" ]; then
  pull_arg="--pull=never"
fi

if [ "$skip_runtime" = "false" ] && { [ "$target" = "full" ] || [ "$target" = "server" ]; }; then
  echo "=== running hardened runtime smoke tests for $image"
  pg_pw=$(openssl rand -hex 20)
  first_pw="Smoke-Pass-7!$(openssl rand -hex 4)"
  sign_key=$(openssl rand -base64 64 | tr -d '\n')
  db_key=$(openssl rand -base64 64 | tr -d '\n')

  mkdir -p "$tmpdir/certs"
  chmod 0755 "$tmpdir/certs"
  openssl req -x509 -sha256 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve \
    -nodes -days 2 -subj "/CN=openemr-verify CA" \
    -keyout "$tmpdir/certs/ca.key" -out "$tmpdir/certs/ca.crt" 2>/dev/null
  openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve \
    -nodes -subj "/CN=pg19.openemr.internal" \
    -keyout "$tmpdir/certs/server.key" -out "$tmpdir/certs/server.csr" 2>/dev/null
  printf 'subjectAltName=DNS:pg19.openemr.internal\nextendedKeyUsage=serverAuth\n' > "$tmpdir/certs/server.ext"
  openssl x509 -req -sha256 -in "$tmpdir/certs/server.csr" \
    -CA "$tmpdir/certs/ca.crt" -CAkey "$tmpdir/certs/ca.key" -CAcreateserial \
    -days 2 -extfile "$tmpdir/certs/server.ext" -out "$tmpdir/certs/server.crt" 2>/dev/null
  chmod 0644 "$tmpdir/certs/ca.crt" "$tmpdir/certs/server.crt" "$tmpdir/certs/server.key"

  printf '%s' "$pg_pw" | "$engine" secret create "$sec_pg" - >/dev/null
  printf 'postgres://openemr:%s@pg19.openemr.internal:5432/openemr?sslmode=verify-full&sslrootcert=/certs/ca.crt' "$pg_pw" | "$engine" secret create "$sec_db" - >/dev/null
  printf '%s' "$sign_key" | "$engine" secret create "$sec_sign" - >/dev/null
  printf '%s' "$db_key" | "$engine" secret create "$sec_dbk" - >/dev/null
  printf '%s' "$first_pw" | "$engine" secret create "$sec_first" - >/dev/null

  "$engine" network create "$net" >/dev/null
  "$engine" volume create "$vol" >/dev/null

  # shellcheck disable=SC2086
  "$engine" run -d $pull_arg --name "$pg_name" \
    --network "$net" --network-alias pg19.openemr.internal \
    --cap-drop=ALL --security-opt=no-new-privileges \
    --pids-limit=256 --memory=1g --cpus=2.0 \
    --tmpfs /tmp:rw,noexec,nosuid,nodev,size=32m \
    --secret "$sec_pg,target=pg_password" \
    -e POSTGRES_USER=openemr -e POSTGRES_DB=openemr \
    -e POSTGRES_PASSWORD_FILE=/run/secrets/pg_password \
    -e POSTGRES_TLS_CERT=/certs/server.crt \
    -e POSTGRES_TLS_KEY=/certs/server.key \
    -e POSTGRES_SSL_GROUPS=X25519MLKEM768 \
    -v "$tmpdir/certs:/certs:ro" \
    localhost/openemr-postgres19:45 >/dev/null

  tries=0
  until "$engine" exec "$pg_name" pg_isready -U openemr -h 127.0.0.1 >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -gt 60 ]; then
      echo "FAIL: postgres19 container did not become ready" >&2
      "$engine" logs "$pg_name" >&2
      exit 1
    fi
    sleep 1
  done

  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')
  start_application() {
    # shellcheck disable=SC2086
    "$engine" run -d $pull_arg --name "$app_name" \
      --network "$net" \
      --user 65532:65532 \
      --read-only \
      --cap-drop=ALL --security-opt=no-new-privileges \
      --pids-limit=256 --memory=512m --cpus=2.0 \
      --tmpfs /tmp:rw,noexec,nosuid,nodev,size=64m \
      -v "$vol:/var/lib/openemr/sites/default" \
      -v "$tmpdir/certs/ca.crt:/certs/ca.crt:ro" \
      -p "127.0.0.1:$port:1241" \
      --secret "$sec_db,target=db_url" \
      --secret "$sec_sign,target=session_signing_key" \
      --secret "$sec_dbk,target=session_database_key" \
      -e APP_ENV=production \
      -e BINDING=0.0.0.0 \
      -e PORT=1241 \
      -e DB_AUTO_MIGRATE=true \
      -e HTTP_HSTS=false \
      -e DB_URL_FILE=/run/secrets/db_url \
      -e OPENEMR_SESSION_SIGNING_KEY_FILE=/run/secrets/session_signing_key \
      -e OPENEMR_SESSION_DATABASE_KEY_FILE=/run/secrets/session_database_key \
      "$image" >/dev/null
  }
  start_application

  tries=0
  until "$engine" exec "$app_name" /usr/local/bin/openemr-server health --ready >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -gt 60 ]; then
      echo "FAIL: $app_name did not become ready" >&2
      "$engine" logs "$app_name" >&2
      exit 1
    fi
    sleep 1
  done

  echo "OK: startup, DNS, verified X25519MLKEM768 TLS, migrations, and shell-less readiness probe passed"

  if "$engine" exec "$app_name" /bin/sh -c 'exit 0' >/dev/null 2>&1; then
    echo "FAIL: /bin/sh unexpectedly exists inside $image" >&2
    exit 1
  fi
  echo "OK: no /bin/sh inside runtime image"

  curl -fsS "http://127.0.0.1:$port/_health/live" >/dev/null
  curl -fsS "http://127.0.0.1:$port/_health/ready" >/dev/null

  if [ "$target" = "full" ]; then
    curl -fsS -D "$tmpdir/root.hdr" -o "$tmpdir/root.html" "http://127.0.0.1:$port/"
    grep -qi '^x-frame-options: *DENY' "$tmpdir/root.hdr"
    grep -qi "content-security-policy:.*frame-ancestors 'none'" "$tmpdir/root.hdr"
    echo "OK: web UI served with OS1.11 frame-ancestors and X-Frame-Options headers"
  fi

  # Create first user via mounted secret file inside hardened one-shot container.
  # shellcheck disable=SC2086
  "$engine" run --rm $pull_arg \
    --network "$net" \
    --user 65532:65532 \
    --read-only \
    --cap-drop=ALL --security-opt=no-new-privileges \
    --tmpfs /tmp:rw,noexec,nosuid,nodev,size=32m \
    -v "$vol:/var/lib/openemr/sites/default" \
    -v "$tmpdir/certs/ca.crt:/certs/ca.crt:ro" \
    --secret "$sec_db,target=db_url" \
    --secret "$sec_first,target=first_user_password" \
    -e APP_ENV=production \
    -e DB_URL_FILE=/run/secrets/db_url \
    -e OPENEMR_FIRST_USER_PASSWORD_FILE=/run/secrets/first_user_password \
    --entrypoint /usr/local/bin/openemr-first-user \
    "$image" --username smokeadmin >/dev/null

  # Login, assert Secure/HttpOnly/SameSite=Lax cookie, verify session, logout.
  login_body=$(python3 -c 'import json,sys; print(json.dumps({"username":"smokeadmin","password":sys.argv[1]}))' "$first_pw")
  curl -fsS -D "$tmpdir/login.hdr" -o "$tmpdir/login.json" \
    -H 'Content-Type: application/json' \
    -d "$login_body" \
    "http://127.0.0.1:$port/auth/login"
  cookie_line=$(grep -i '^set-cookie: *openemr_session=' "$tmpdir/login.hdr" | head -n 1)
  printf '%s' "$cookie_line" | grep -qi 'HttpOnly'
  printf '%s' "$cookie_line" | grep -qi 'SameSite=Lax'
  printf '%s' "$cookie_line" | grep -qi 'Secure'
  cookie_pair=$(printf '%s' "$cookie_line" | sed -E 's/^[Ss]et-[Cc]ookie:[[:space:]]*([^;]+).*/\1/')
  csrf=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["csrf_token"])' "$tmpdir/login.json")
  curl -fsS -H "Cookie: $cookie_pair" "http://127.0.0.1:$port/auth/session" >/dev/null
  curl -fsS -X POST -H "Cookie: $cookie_pair" -H "x-csrf-token: $csrf" "http://127.0.0.1:$port/auth/logout" >/dev/null
  echo "OK: login, hardened session cookie, session read, and logout passed"

  # Check persistence across restart (volume mounted at /var/lib/openemr/sites/default).
  "$engine" exec "$app_name" /usr/local/bin/openemr-server health --ready >/dev/null
  printf 'synthetic volume check %s\n' "$suffix" >"$tmpdir/marker"
  marker=/var/lib/openemr/sites/default/volume-check
  "$engine" cp "$tmpdir/marker" "$app_name:$marker"
  "$engine" stop -t 15 "$app_name" >/dev/null
  "$engine" rm "$app_name" >/dev/null
  start_application
  "$engine" cp "$app_name:$marker" "$tmpdir/recovered"
  cmp "$tmpdir/marker" "$tmpdir/recovered"
  tries=0
  until "$engine" exec "$app_name" /usr/local/bin/openemr-server health --ready >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -gt 60 ]; then
      echo "FAIL: $app_name did not restart cleanly" >&2
      "$engine" logs "$app_name" >&2
      exit 1
    fi
    sleep 1
  done
  "$engine" exec "$app_name" /usr/local/bin/openemr-server health >/dev/null
  # Login again after recreating the app against the original volume.
  curl -fsS -o /dev/null -H 'Content-Type: application/json' -d "$login_body" "http://127.0.0.1:$port/auth/login"
  echo "OK: container recreation and persistent storage smoke test passed"

  # Graceful SIGTERM shutdown.
  "$engine" stop -t 15 "$app_name" >/dev/null
  exit_code=$("$engine" inspect --format '{{.State.ExitCode}}' "$app_name")
  if [ "$exit_code" != "0" ]; then
    echo "FAIL: expected graceful SIGTERM ExitCode=0, got $exit_code" >&2
    "$engine" logs "$app_name" >&2
    exit 1
  fi
  echo "OK: graceful SIGTERM shutdown exited 0"
elif [ "$skip_runtime" = "false" ] && [ "$target" = "migrate" ]; then
  echo "=== verifying migrate container CLI refusal without secrets"
  set +e
  # shellcheck disable=SC2086
  out=$("$engine" run --rm $pull_arg --read-only --cap-drop=ALL --security-opt=no-new-privileges "$image" 2>&1)
  code=$?
  set -e
  if [ "$code" != "2" ]; then
    echo "FAIL: expected exit code 2, got $code ($out)" >&2
    exit 1
  fi
  printf '%s' "$out" | grep -q 'OPENEMR_MIGRATE_SOURCE_URL'
  echo "OK: migrate container exits 2 cleanly with expected message"
fi

if [ "$skip_scan" = "false" ] && [ "$target" != "postgres19" ]; then
  if ! command -v trivy >/dev/null 2>&1; then
    echo "FAIL: trivy is required for vulnerability scanning (CP14.18)" >&2
    exit 1
  fi
  echo "=== running coverage-checked Trivy image and lockfile scans"
  img_report="$tmpdir/trivy-image.json"
  rust_report="$tmpdir/trivy-rust.json"
  web_report="$tmpdir/trivy-web.json"
  trivy_oci_dir="$tmpdir/oci-layout"
  mkdir -p "$trivy_oci_dir"
  tar -xf "$archive" -C "$trivy_oci_dir"
  trivy_offline=""
  if [ "$pull_never" = "true" ]; then
    trivy_offline="--skip-db-update --offline-scan"
  fi
  # shellcheck disable=SC2086
  if ! trivy image --quiet --disable-telemetry \
    --db-repository "$trivy_db_repo" \
    --java-db-repository "$trivy_java_db_repo" \
    --checks-bundle-repository "$trivy_checks_repo" \
    $trivy_offline --scanners vuln,misconfig,secret --pkg-types os,library --format json --output "$img_report" --input "$trivy_oci_dir"; then
    trivy_offline="--skip-db-update --offline-scan"
    trivy image --quiet --disable-telemetry \
      --db-repository "$trivy_db_repo" \
      --java-db-repository "$trivy_java_db_repo" \
      --checks-bundle-repository "$trivy_checks_repo" \
      --skip-db-update --offline-scan --scanners vuln,misconfig,secret --pkg-types os,library --format json --output "$img_report" --input "$trivy_oci_dir"
  fi
  # shellcheck disable=SC2086
  trivy fs --quiet --disable-telemetry \
    --db-repository "$trivy_db_repo" \
    --java-db-repository "$trivy_java_db_repo" \
    --checks-bundle-repository "$trivy_checks_repo" \
    $trivy_offline --scanners vuln --pkg-types library --format json --output "$rust_report" "$lock_dir/Cargo.lock"
  # shellcheck disable=SC2086
  trivy fs --quiet --disable-telemetry \
    --db-repository "$trivy_db_repo" \
    --java-db-repository "$trivy_java_db_repo" \
    --checks-bundle-repository "$trivy_checks_repo" \
    $trivy_offline --scanners vuln --pkg-types library --format json --output "$web_report" "$lock_dir/openemr-web/pnpm-lock.yaml"

  python3 - "$img_report" "$rust_report" "$web_report" "$here/containers/exceptions.tsv" "$target" <<'PY'
import datetime, json, pathlib, sys

img_path, rust_path, web_path, exc_path, target = sys.argv[1:]
today = datetime.date.today().isoformat()

import container_policy
exceptions = container_policy.exceptions(exc_path)

img = json.loads(pathlib.Path(img_path).read_text())
rust_fs = json.loads(pathlib.Path(rust_path).read_text())
web_fs = json.loads(pathlib.Path(web_path).read_text())

blocked = []
review = []

def scan_doc(doc, label):
    for res in doc.get("Results") or []:
        target_name = res.get("Target", "")
        for v in res.get("Vulnerabilities") or []:
            sev = v.get("Severity", "")
            vid = v.get("VulnerabilityID", "")
            pkg = v.get("PkgName", "")
            kev = bool(v.get("Status") == "kev" or v.get("CISAKEV"))
            if (vid, pkg) in exceptions:
                continue
            if container_policy.blocked(v):
                blocked.append((label, target_name, sev, vid, pkg, v.get("FixedVersion", ""), kev))
            elif sev in ("HIGH", "CRITICAL"):
                review.append((label, target_name, sev, vid, pkg))

scan_doc(img, "image")
scan_doc(rust_fs, "rust-lock")
scan_doc(web_fs, "web-lock")

if review:
    print(f"Unfixable HIGH/CRITICAL for review ({len(review)}):")
    for item in review[:20]:
        print("  REVIEW:", item)
if blocked:
    print(f"FAIL: {len(blocked)} fixable HIGH/CRITICAL or KEV finding(s) block release:", file=sys.stderr)
    for item in blocked[:30]:
        print("  BLOCKED:", item, file=sys.stderr)
    sys.exit(1)
PY

  # Explicit package-inventory coverage assertion using Trivy --list-all-pkgs
  # plus Fedora's GPG-signed dnf5 security advisory feed (CP14.18). Trivy 0.77
  # inventories Fedora 45 RPMs into CycloneDX SBOMs but does not match Fedora
  # Bodhi security errata (`WARN Unsupported os family="fedora"`).
  img_pkgs="$tmpdir/trivy-image-pkgs.json"
  rust_pkgs="$tmpdir/trivy-rust-pkgs.json"
  web_pkgs="$tmpdir/trivy-web-pkgs.json"
  # shellcheck disable=SC2086
  trivy image --quiet --disable-telemetry \
    --db-repository "$trivy_db_repo" \
    --java-db-repository "$trivy_java_db_repo" \
    --checks-bundle-repository "$trivy_checks_repo" \
    $trivy_offline --list-all-pkgs --pkg-types os,library --format json --output "$img_pkgs" --input "$trivy_oci_dir"
  # shellcheck disable=SC2086
  trivy fs --quiet --disable-telemetry \
    --db-repository "$trivy_db_repo" \
    --java-db-repository "$trivy_java_db_repo" \
    --checks-bundle-repository "$trivy_checks_repo" \
    $trivy_offline --list-all-pkgs --pkg-types library --format json --output "$rust_pkgs" "$lock_dir/Cargo.lock"
  # shellcheck disable=SC2086
  trivy fs --quiet --disable-telemetry \
    --db-repository "$trivy_db_repo" \
    --java-db-repository "$trivy_java_db_repo" \
    --checks-bundle-repository "$trivy_checks_repo" \
    $trivy_offline --list-all-pkgs --pkg-types library --format json --output "$web_pkgs" "$lock_dir/openemr-web/pnpm-lock.yaml"

  sbom_file="${archive%.oci.tar}.cdx.json"
  if [ ! -f "$sbom_file" ]; then
    sbom_file="$tmpdir/image.cdx.json"
    # shellcheck disable=SC2086
    trivy image --quiet --disable-telemetry \
      --db-repository "$trivy_db_repo" \
      --java-db-repository "$trivy_java_db_repo" \
      --checks-bundle-repository "$trivy_checks_repo" \
      $trivy_offline --format cyclonedx --output "$sbom_file" --input "$trivy_oci_dir"
  fi

  scanroot="$tmpdir/scanroot"
  mkdir -p "$scanroot/usr/lib/sysimage/rpm"
  python3 - "$archive" "$scanroot" <<'PY'
import io, json, pathlib, sys, tarfile

archive, dest = sys.argv[1:]
dest = pathlib.Path(dest)
with tarfile.open(archive, "r") as outer:
    idx = json.load(outer.extractfile("index.json"))
    digest = idx["manifests"][0]["digest"].split(":", 1)[1]
    manifest = json.load(outer.extractfile(f"blobs/sha256/{digest}"))
    for layer in manifest["layers"]:
        ldig = layer["digest"].split(":", 1)[1]
        raw = outer.extractfile(f"blobs/sha256/{ldig}").read()
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:*") as ltar:
            for member in ltar.getmembers():
                rel = member.name.lstrip("./")
                if rel.startswith("usr/lib/sysimage/rpm/") and member.isfile():
                    target_path = dest / rel
                    target_path.parent.mkdir(parents=True, exist_ok=True)
                    src = ltar.extractfile(member)
                    if src is not None:
                        target_path.write_bytes(src.read())
PY
  chmod -R a+rX "$scanroot"

  fedora_base=$(sed -n 's/^ARG FEDORA_BASE=//p' "$here/Containerfile" | head -n 1)
  os_rpm_count=$("$engine" run --rm $pull_arg \
    -v "$scanroot/usr/lib/sysimage/rpm:/scanroot/usr/lib/sysimage/rpm:ro" \
    "$fedora_base" rpm --root=/scanroot -qa | wc -l | tr -d ' ')
  fedora_adv="$tmpdir/fedora-advisories.json"
  # Metadata is disposable. Keep the DNF cache off the container's
  # writable image layer for both host and installroot paths.
  # shellcheck disable=SC2086
  "$engine" run --rm $pull_arg \
    --tmpfs /var/cache:rw,nosuid,nodev,noexec,size=1g \
    --tmpfs /scanroot/var/cache:rw,nosuid,nodev,noexec,size=1g \
    -v "$scanroot/usr/lib/sysimage/rpm:/scanroot/usr/lib/sysimage/rpm:ro" \
    "$fedora_base" dnf --installroot=/scanroot --use-host-config --releasever=45 \
    advisory list --available --security --json > "$fedora_adv"

  python3 - "$img_pkgs" "$rust_pkgs" "$web_pkgs" "$sbom_file" "$fedora_adv" "$os_rpm_count" "$here/containers/exceptions.tsv" "$target" <<'PY'
import datetime, json, pathlib, sys
img = json.loads(pathlib.Path(sys.argv[1]).read_text())
rust_fs = json.loads(pathlib.Path(sys.argv[2]).read_text())
web_fs = json.loads(pathlib.Path(sys.argv[3]).read_text())
sbom = json.loads(pathlib.Path(sys.argv[4]).read_text())
advisories = json.loads(pathlib.Path(sys.argv[5]).read_text())
os_rpm_count = int(sys.argv[6])
exc_path = sys.argv[7]
target = sys.argv[8]
today = datetime.date.today().isoformat()

import container_policy
exceptions = container_policy.exceptions(exc_path)

def count_pkgs(doc):
    rust_c = web_c = 0
    for res in doc.get("Results") or []:
        t = res.get("Type", "")
        n = len(res.get("Packages") or [])
        if t in ("cargo", "rustbinary"):
            rust_c += n
        elif t in ("npm", "pnpm", "node-pkg"):
            web_c += n
    return rust_c, web_c

ir_c, iw_c = count_pkgs(img)
fr_c, _ = count_pkgs(rust_fs)
_, fw_c = count_pkgs(web_fs)
sbom_rpm_count = sum(1 for c in (sbom.get("components") or []) if "pkg:rpm/" in (c.get("purl") or ""))

print(f"Coverage: fedora_rpms=(db={os_rpm_count}, sbom={sbom_rpm_count}) image_sbom=(rust={ir_c}, web={iw_c}) lockfiles=(rust={fr_c}, web={fw_c})")
if os_rpm_count == 0 or sbom_rpm_count == 0:
    print("FAIL: scanner reported 0 Fedora OS packages (CP14.18)", file=sys.stderr)
    sys.exit(1)
if fr_c == 0:
    print("FAIL: scanner reported 0 Rust packages in Cargo.lock (CP14.18)", file=sys.stderr)
    sys.exit(1)
if target == "full" and fw_c == 0:
    print("FAIL: scanner reported 0 web packages in pnpm-lock.yaml (CP14.18)", file=sys.stderr)
    sys.exit(1)

blocked_adv = []
review_adv = []
for adv in advisories:
    adv_id = adv.get("name") or adv.get("id") or ""
    sev = adv.get("severity") or ""
    pkgs = adv.get("packages") or []
    refs = [r.get("id", "") for r in (adv.get("references") or []) if r.get("type") == "cve"]
    pkg_names = [p.get("name", "") if isinstance(p, dict) else str(p) for p in pkgs]
    if not pkg_names:
        pkg_names = [""]
    pkg_names = container_policy.affected(adv_id, refs, pkg_names, exceptions)
    if not pkg_names:
        continue
    if sev in ("Critical", "Important") or container_policy.blocked(adv):
        blocked_adv.append((adv_id, sev, pkg_names, refs))
    elif sev:
        review_adv.append((adv_id, sev, pkg_names, refs))

if review_adv:
    print(f"Fedora security advisories (non-blocking severity): {len(review_adv)}")
    for item in review_adv[:20]:
        print("  INFO:", item)
if blocked_adv:
    print(f"FAIL: {len(blocked_adv)} Critical/Important Fedora security advisory(ies) block release:", file=sys.stderr)
    for item in blocked_adv[:30]:
        print("  BLOCKED:", item, file=sys.stderr)
    sys.exit(1)
print(f"OK: Fedora dnf advisory scan ({len(advisories)} security advisories) and Trivy coverage verified non-zero across OS, Rust, and web packages")
PY
fi
echo "=== container verification passed for $target ($image)"
