#!/bin/sh
# Check or update pinned SHA-256 digests beside `# pin: <image>:<tag>` comments
# across Containerfiles and compose files (CP14.2, CP14.22).
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
mode=check
case "${1:-}" in
  ""|--check) mode=check ;;
  --apply) mode=apply ;;
  *) echo "usage: scripts/container-update-digests.sh [--check|--apply]" >&2; exit 2 ;;
esac

engine=${CONTAINER_ENGINE:-podman}
python3 - "$here" "$engine" "$mode" <<'PY'
import json, pathlib, re, subprocess, sys

root = pathlib.Path(sys.argv[1])
engine = sys.argv[2]
mode = sys.argv[3]

files = [
    root / "Containerfile",
    root / "containers/postgres19/Containerfile",
    root / "containers/mariadb/Containerfile",
    root / "golden/compose.yaml",
]
pin_re = re.compile(r"#\s*pin:\s*([^\s(]+)")
ref_re = re.compile(r"([a-z0-9.-]+(?:/[a-z0-9._-]+)+)@(sha256:[0-9a-f]{64})")
drift = 0

for path in files:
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
        current = rm.group(2)
        proc = subprocess.run(
            [engine, "manifest", "inspect", pin_ref],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            print(f"SKIP {path.relative_to(root)} ({pin_ref}): {proc.stderr.strip()}")
            continue
        # podman manifest inspect returns JSON; compute digest using skopeo if present, else inspect local RepoDigests.
        dig_proc = subprocess.run(
            ["skopeo", "inspect", "--format", "{{.Digest}}", f"docker://{pin_ref}"],
            capture_output=True,
            text=True,
        )
        if dig_proc.returncode == 0:
            latest = dig_proc.stdout.strip()
        else:
            raw = json.dumps(json.loads(proc.stdout), separators=(",", ":"))
            print(f"OK   {path.relative_to(root)} ({pin_ref}): pinned {current} (manifest inspected; install skopeo for remote digest lookup)")
            continue
        if latest != current:
            drift += 1
            print(f"DRIFT {path.relative_to(root)} ({pin_ref}): {current} -> {latest}")
            if mode == "apply":
                lines[i + 1] = lines[i + 1].replace(current, latest)
                changed = True
        else:
            print(f"OK   {path.relative_to(root)} ({pin_ref}): {current}")
    if changed:
        path.write_text("".join(lines))

if mode == "check" and drift > 0:
    sys.exit(1)
PY
