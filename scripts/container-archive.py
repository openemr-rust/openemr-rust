"""Validate portable OCI subjects and the signed file set (CP14.20, CP14.25)."""
import datetime
import hashlib
import json
from pathlib import Path
import sys
import tarfile


def checksum(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def check(condition, message):
    if not condition:
        raise SystemExit("FAIL: " + message)


def exported(archive):
    with tarfile.open(archive) as tf:
        def blob(descriptor):
            algorithm, digest = descriptor["digest"].split(":")
            check(algorithm == "sha256", "unsupported OCI digest")
            data = tf.extractfile("blobs/sha256/" + digest).read()
            check(hashlib.sha256(data).hexdigest() == digest, "OCI blob mismatch")
            return json.loads(data)

        entries = json.load(tf.extractfile("index.json"))["manifests"]
        check(len(entries) == 1, "expected one OCI manifest")
        config = blob(blob(entries[0])["config"])
        return entries[0]["digest"], config["created"]


def timestamp(value):
    return datetime.datetime.fromisoformat(value.replace("Z", "+00:00"))


def validate(archive, provenance, source=None):
    digest, created = exported(archive)
    doc = json.loads(provenance.read_text())
    check(doc["predicateType"] == "https://slsa.dev/provenance/v1", "unexpected provenance")
    predicate = doc["predicate"]
    tag = predicate["buildDefinition"]["externalParameters"]["target"]
    if source is not None:
        dependencies = {entry["uri"]: entry.get("digest") for entry in
                        predicate["buildDefinition"]["resolvedDependencies"]}
        for name in ["Cargo.lock", "openemr-web/pnpm-lock.yaml"]:
            check(dependencies.get("file://" + name) == {"sha256": checksum(source / name)},
                  "release scan lockfile differs from build: " + name)
    check(doc["subject"] == [
        {"name": tag, "digest": {"sha256": digest.removeprefix("sha256:")}},
        {"name": archive.name, "digest": {"sha256": checksum(archive)}},
    ], "provenance subjects do not match the exported image and archive")
    finished = predicate["runDetails"]["metadata"]["finishedOn"]
    check(timestamp(finished) >= timestamp(created), "build finished before image creation")
    return digest


def verified(bundle):
    doc = json.loads((bundle / "release-manifest.json").read_text())
    files = doc["files"]
    for name, expected in files.items():
        path = bundle / name
        check(name == Path(name).name and not path.is_symlink() and path.is_file(),
              "missing or invalid bundle file")
        check(checksum(path) == expected, f"digest mismatch for {name}")
    archives = [bundle / name for name in files if name.endswith(".oci.tar")]
    check(len(archives) == 1 and list(bundle.glob("*.oci.tar")) == archives,
          "expected exactly one listed OCI archive and no extras")
    provenance = [bundle / name for name in files if name.endswith("-provenance.json")]
    check(len(provenance) == 1, "expected one provenance statement")
    check(validate(archives[0], provenance[0]) == doc["oci_manifest_digest"],
          "OCI manifest digest mismatch")
    return archives[0]


if __name__ == "__main__":
    mode, *paths = sys.argv[1:]
    if mode == "digest":
        print(exported(Path(paths[0]))[0])
    elif mode == "validate":
        print(validate(*map(Path, paths)))
    elif mode == "verified":
        print(verified(Path(paths[0])))
    else:
        raise SystemExit("unknown archive operation")
