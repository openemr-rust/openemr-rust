#!/bin/sh
# Check, verify, or update pinned multi-arch OCI index SHA-256 digests beside
# `# pin: <image>:<tag>` comments across Containerfiles (and optionally
# golden/compose.yaml with --include-golden) (CP14.1, CP14.2, CP14.22).
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
mode=check
include_golden=false

usage() {
  echo "usage: scripts/container-update-digests.sh [--verify|--check|--apply] [--include-golden]" >&2
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --verify) mode=verify; shift ;;
    --check) mode=check; shift ;;
    --apply) mode=apply; shift ;;
    --include-golden) include_golden=true; shift ;;
    *) usage ;;
  esac
done

python3 - "$here" "$mode" "$include_golden" <<'PY'
import hashlib, pathlib, re, shutil, subprocess, sys, urllib.request

root = pathlib.Path(sys.argv[1])
mode = sys.argv[2]
include_golden = sys.argv[3] == "true"

files = [
    root / "Containerfile",
    root / "containers/postgres19/Containerfile",
    root / "containers/mariadb/Containerfile",
]
if include_golden:
    files.append(root / "golden/compose.yaml")

fedora_sync_files = [
    root / "spec/containerization-with-podman/index.md",
    root / "spec/containerization-with-podman/inventory.md",
    root / "openemr-schema/tests/containers.rs",
]

pin_re = re.compile(r"#\s*pin:\s*([^\s(]+)")
ref_re = re.compile(r"([a-z0-9.-]+(?:/[a-z0-9._-]+)+)@(sha256:[0-9a-f]{64})")
accept_header = (
    "application/vnd.oci.image.index.v1+json, "
    "application/vnd.docker.distribution.manifest.list.v2+json, "
    "application/vnd.oci.image.manifest.v1+json, "
    "application/vnd.docker.distribution.manifest.v2+json"
)
has_skopeo = shutil.which("skopeo") is not None


def remote_index_digest(ref: str) -> str:
    if has_skopeo:
        proc = subprocess.run(
            ["skopeo", "inspect", "--raw", f"docker://{ref}"],
            capture_output=True,
        )
        if proc.returncode == 0 and proc.stdout:
            return "sha256:" + hashlib.sha256(proc.stdout).hexdigest()
        stderr = proc.stderr.decode("utf-8", errors="replace").strip()
        if not ref.startswith("registry.fedoraproject.org/"):
            raise RuntimeError(stderr or f"skopeo inspect --raw failed for {ref}")
    if ref.startswith("registry.fedoraproject.org/"):
        rest = ref.removeprefix("registry.fedoraproject.org/")
        if "@" in rest:
            repo, tag_or_digest = rest.split("@", 1)
        elif ":" in rest:
            repo, tag_or_digest = rest.rsplit(":", 1)
        else:
            repo, tag_or_digest = rest, "latest"
        url = f"https://registry.fedoraproject.org/v2/{repo}/manifests/{tag_or_digest}"
        req = urllib.request.Request(url, headers={"Accept": accept_header})
        with urllib.request.urlopen(req, timeout=30) as resp:
            raw = resp.read()
        if not raw:
            raise RuntimeError(f"empty manifest response from {url}")
        return "sha256:" + hashlib.sha256(raw).hexdigest()
    raise RuntimeError(f"skopeo is required to inspect {ref}")


drift = 0
failures = 0
fedora_replacements = []

for path in files:
    rel = path.relative_to(root)
    text = path.read_text()
    lines = text.splitlines(keepends=True)
    changed = False
    for i, line in enumerate(lines):
        m = pin_re.search(line)
        if not m or i + 1 >= len(lines):
            continue
        pin_ref = m.group(1)
        rm = ref_re.search(lines[i + 1])
        if not rm:
            continue
        repo = rm.group(1)
        current = rm.group(2)
        pinned_ref = f"{repo}@{current}"

        if mode == "verify":
            try:
                resolved = remote_index_digest(pinned_ref)
            except Exception as exc:
                failures += 1
                print(f"FAIL {rel} ({pinned_ref}): {exc}", file=sys.stderr)
                continue
            if resolved != current:
                failures += 1
                print(
                    f"FAIL {rel} ({pinned_ref}): digest mismatch (got {resolved})",
                    file=sys.stderr,
                )
                continue
            try:
                latest = remote_index_digest(pin_ref)
            except Exception as exc:
                print(f"OK   {rel} ({pin_ref}): pinned {current} (tag check skipped: {exc})")
                continue
            if latest != current:
                print(f"UPDATE_AVAILABLE {rel} ({pin_ref}): pinned {current}, latest {latest}")
            else:
                print(f"OK   {rel} ({pin_ref}): {current}")
            continue

        try:
            latest = remote_index_digest(pin_ref)
        except Exception as exc:
            failures += 1
            print(f"FAIL {rel} ({pin_ref}): {exc}", file=sys.stderr)
            continue
        if latest != current:
            drift += 1
            print(f"DRIFT {rel} ({pin_ref}): {current} -> {latest}")
            if mode == "apply":
                lines[i + 1] = lines[i + 1].replace(current, latest)
                changed = True
                if pin_ref == "registry.fedoraproject.org/fedora:45":
                    fedora_replacements.append((current, latest))
        else:
            print(f"OK   {rel} ({pin_ref}): {current}")
    if changed:
        path.write_text("".join(lines))

if mode == "apply" and fedora_replacements:
    seen = set()
    for old, new in fedora_replacements:
        if (old, new) in seen:
            continue
        seen.add((old, new))
        for sync_path in fedora_sync_files:
            if not sync_path.exists():
                continue
            content = sync_path.read_text()
            if old in content:
                sync_path.write_text(content.replace(old, new))
                print(f"SYNC {sync_path.relative_to(root)}: {old} -> {new}")

if failures > 0 or (mode == "check" and drift > 0):
    sys.exit(1)
PY
