"""CP14.20, CP14.25. A signed synthetic archive and a controlled Podman stand-in."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
import runpy
import shutil
import sys
sys.dont_write_bytecode = True
import container_policy

SCRIPTS = Path(__file__).resolve().parent


class Policy(unittest.TestCase):
    def test_registry_block_applies_to_verification(self):
        # CP14.23. Stop in the first verification child, before any offline
        # build or signing step. An ordinary pull failure proves no block.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tools = root / "scripts"
            tools.mkdir()
            script = tools / "container-test-independence.sh"
            shutil.copy2(SCRIPTS / script.name, script)
            engine = root / "engine"
            engine.write_text("""#!/bin/sh
case "$1" in
  pull) echo "$ANSWER" >&2; exit 1 ;;
  info) echo arm64 ;;
  *) exit 99 ;;
esac
""")
            engine.chmod(0o700)
            record = root / "record"
            for action in ["build", "verify"]:
                (tools / f"container-{action}.sh").write_text(
                    'echo "$CONTAINERS_REGISTRIES_CONF" >> "$LOG"\n' +
                    ("exit 83\n" if action == "verify" else ""))
            def run(answer):
                return subprocess.run(["sh", script], capture_output=True, cwd=root,
                    env=dict(os.environ, CONTAINER_ENGINE=str(engine), ANSWER=answer, LOG=str(record)))
            self.assertNotEqual(run("network error").returncode, 0)
            self.assertFalse(record.exists())
            self.assertEqual(run("registry blocked").returncode, 83)
            self.assertEqual(record.read_text().splitlines(),
                             [str(root / "containers/registries-independent.conf")] * 2)

    def test_previous_release_is_included(self):
        retained = runpy.run_path(SCRIPTS / "container-rescan.py")["retained"]
        asset = {"name": "openemr-full-amd64.oci.tar"}
        releases = [{"tag_name": "v2.0.0", "assets": []}, {"tag_name": "v1.0.0", "assets": [asset]}]
        self.assertEqual(list(retained(releases)), [("v1.0.0", asset, "full")])

    def test_kev_and_package_scope(self):
        self.assertTrue(container_policy.blocked({"Severity": "MEDIUM", "CISAKEV": True}))
        self.assertTrue(container_policy.blocked({"Severity": "LOW", "Status": "kev"}))
        self.assertTrue(container_policy.blocked({"Severity": "HIGH", "FixedVersion": "2"}))
        self.assertFalse(container_policy.blocked({"Severity": "HIGH"}))
        self.assertEqual(container_policy.affected("adv", ["CVE"], ["one", "two"],
                                                  {("adv", "one")}), ["two"])


class Release(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.key = self.root / "key"
        self.trust = self.root / "trusted"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", self.key], check=True)
        self.trust.write_text("test " + self.key.with_suffix(".pub").read_text())
        self.engine = self.root / "engine"
        self.engine.write_text("""#!/bin/sh
case "$1" in
  load) echo "$3" > "$LOG"; echo "$ANSWER"; exit "$CODE" ;;
  untag) exit "$CODE" ;;
  image) exit "$EXISTS" ;;
  *) exit 99 ;;
esac
""")
        self.engine.chmod(0o700)
        self.log = self.root / "loaded"
        self.archive = self.root / "synthetic image.oci.tar"
        with tarfile.open(self.archive, "w") as tar:
            def put(doc, name=None):
                data = json.dumps(doc).encode()
                digest = hashlib.sha256(data).hexdigest()
                info = tarfile.TarInfo(name or "blobs/sha256/" + digest)
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
                return {"digest": "sha256:" + digest}
            config = put({"created": "2026-01-01T00:00:00Z"})
            self.image = put({"config": config})
            put({"manifests": [self.image]}, "index.json")
        self.provenance = {
            "predicateType": "https://slsa.dev/provenance/v1",
            "subject": [{"name": "test", "digest": {"sha256": self.image["digest"][7:]}},
                        {"name": self.archive.name, "digest": {"sha256": self.sha(self.archive)}}],
            "predicate": {"buildDefinition": {"externalParameters": {"target": "test"}},
                          "runDetails": {"metadata": {"finishedOn": "2026-01-02T00:00:00Z"}}},
        }
        self.sign()

    @staticmethod
    def sha(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def sign(self):
        (self.root / "test-provenance.json").write_text(json.dumps(self.provenance))
        manifest = self.root / "release-manifest.json"
        files = [self.archive, self.root / "test-provenance.json"]
        manifest.write_text(json.dumps({"files": {f.name: self.sha(f) for f in files},
                                        "signer": "test", "oci_manifest_digest": self.image["digest"]}))
        Path(str(manifest) + ".sig").unlink(missing_ok=True)
        subprocess.run(["ssh-keygen", "-Y", "sign", "-f", self.key, "-n", "openemr-rust-container",
                        manifest], check=True, capture_output=True)

    def check(self, ok, *, code=0, answer="Loaded image(s): localhost/test:full", exists=None):
        cmd = [SCRIPTS / "container-verify-release.sh", "--bundle", self.root, "--allowed-signers", self.trust]
        if exists is not None:
            cmd = [SCRIPTS / "container-remove-tag.sh", "localhost/test:full"]
        result = subprocess.run(cmd, capture_output=True, env=dict(os.environ, CODE=str(code),
            EXISTS=str(exists), CONTAINER_ENGINE=str(self.engine), LOG=str(self.log), ANSWER=answer))
        self.assertEqual(result.returncode == 0, ok, (result.stdout, result.stderr))

    def test_load(self):
        self.check(True)
        self.assertEqual(self.log.read_text().strip(), str(self.archive))
        self.check(False, code=1)
        self.check(False, answer="")
        self.check(False, answer="Loaded image: x\nLoaded image: y")
        self.log.unlink()
        (self.root / "extra.oci.tar").touch()
        self.check(False)
        self.assertFalse(self.log.exists())

    def test_provenance(self):
        self.provenance["subject"][0]["digest"]["sha256"] = "wrong"
        self.sign()
        self.check(False)
        self.assertFalse(self.log.exists())

    def test_signing_requires_scan_of_staged_archive(self):
        # CP14.19. Copy the real signing entrypoint and replace only the
        # scanner with a controlled failure or a change to the scanned file.
        tools = self.root / "scripts"
        tools.mkdir()
        for name in ["container-release.sh", "container-archive.py"]:
            shutil.copy2(SCRIPTS / name, tools / name)
        (tools / "container-verify.sh").write_text("""set -eu
[ "$1" = --target ] && [ "$2" = full ] && [ "$3" = --archive ] && [ "$5" = --scan-only ] || exit 9
echo "$4" > "$LOG"
case "$MODE" in
  fail) exit 1 ;;
  change) echo changed >> "$4" ;;
esac
""")
        dependencies = []
        for name in ["Cargo.lock", "openemr-web/pnpm-lock.yaml"]:
            path = self.root / name
            path.parent.mkdir(exist_ok=True)
            path.write_text("synthetic")
            dependencies.append({"uri": "file://" + name, "digest": {"sha256": self.sha(path)}})
        self.provenance["predicate"]["buildDefinition"]["resolvedDependencies"] = dependencies
        path = self.archive.rename(self.root / "openemr-full-test.oci.tar")
        self.provenance["subject"][1]["name"] = path.name
        prov = self.root / "test-provenance.json"
        prov.write_text(json.dumps(self.provenance))
        sbom = self.root / "test.cdx.json"
        sbom.write_text("{}")
        for mode in ["fail", "change", "ok"]:
            out = self.root / mode
            result = subprocess.run([tools / "container-release.sh", "--archive", path,
                "--sbom", sbom, "--provenance", prov, "--signing-key", self.key,
                "--signer-id", "test", "--out-dir", out], capture_output=True,
                env=dict(os.environ, LOG=str(self.log), MODE=mode))
            self.assertEqual(self.log.read_text().strip(), str(out / path.name))
            self.assertEqual(result.returncode == 0, mode == "ok", result.stderr)
            self.assertEqual((out / "release-manifest.json.sig").exists(), mode == "ok")

    def test_premature_finish(self):
        self.provenance["predicate"]["runDetails"]["metadata"]["finishedOn"] = "2025-01-01T00:00:00Z"
        self.sign()
        self.check(False)
        self.assertFalse(self.log.exists())

    def test_removal(self):
        self.check(True, exists=1)
        self.check(False, code=1, exists=1)
        self.check(False, exists=0)
        self.check(False, exists=125)


if __name__ == "__main__":
    unittest.main()
