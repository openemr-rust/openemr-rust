"""Rescan retained GitHub Release OCI assets with their own lockfiles (CP14.22)."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile


def retained(releases):
    for release in releases:
        for asset in release["assets"]:
            match = re.fullmatch(r"openemr-(full|migrate|server)-[a-zA-Z0-9_]+\.oci\.tar", asset["name"])
            if match:
                yield release["tag_name"], asset, match[1]


def main():
    pages = subprocess.check_output(["gh", "api", "--paginate", "--slurp", "repos/{owner}/{repo}/releases"])
    releases = [release for page in json.loads(pages) for release in page if not release["draft"]]
    count = 0
    for tag, asset, target in retained(releases):
        if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
            raise ValueError("unexpected release tag")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / asset["name"]
            subprocess.run(["gh", "release", "download", tag, "--pattern", archive.name, "--dir", root], check=True)
            with archive.open("rb") as stream:
                digest = "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest()
            if digest != asset["digest"]:
                raise ValueError("release asset digest mismatch")
            for name in ["Cargo.lock", "openemr-web/pnpm-lock.yaml"]:
                path = root / name
                path.parent.mkdir(exist_ok=True)
                path.write_bytes(subprocess.check_output(["git", "show", f"refs/tags/{tag}:{name}"]))
            print("Rescanning", tag, asset["name"], digest, flush=True)
            subprocess.run(["scripts/container-verify.sh", "--scan-only", "--target", target,
                            "--archive", archive, "--lock-dir", root], check=True)
            count += 1
    if count == 0:
        print("No retained OCI archives on GitHub Releases. No released image was rescanned.")


if __name__ == "__main__":
    main()
