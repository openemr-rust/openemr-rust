"""Exercise the OS1.13–OS1.15 generator offline with synthetic archive sums."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


VERSION = "1.2.3"
ARCHIVES = [
    f"openemr-rust-v{VERSION}-{target}"
    for target in (
        "aarch64-apple-darwin.tar.gz",
        "x86_64-apple-darwin.tar.gz",
        "aarch64-unknown-linux-gnu.tar.gz",
        "x86_64-unknown-linux-gnu.tar.gz",
        "x86_64-pc-windows-msvc.zip",
    )
]
SUMS = [f"{digit * 64}  {name}" for digit, name in zip("abcde", ARCHIVES, strict=True)]


class PackageManifests(unittest.TestCase):
    def generate(self, lines, date="2024-02-29"):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        scripts = self.root / "scripts"
        scripts.mkdir()
        self.script = scripts / "update-package-manifests.sh"
        shutil.copy(Path(__file__).with_name(self.script.name), self.script)
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{VERSION}"\n')

        sums = self.root / "SHA256SUMS.txt"
        sums.write_text("\n".join(lines) + "\n")
        return subprocess.run(
            [self.script, "--sha256sums", sums, "--release-date", date],
            cwd=self.root, capture_output=True, text=True, check=False,
        )

    def test_archive_mapping_and_leap_day(self):
        result = self.generate(reversed(SUMS))
        self.assertEqual(result.returncode, 0, result.stderr)
        formula = (self.root / "packaging/homebrew/Formula/openemr-rust.rb").read_text()
        for line in SUMS[:-1]:
            digest, archive = line.split()
            self.assertIn(f'/{archive}"\n      sha256 "{digest}"', formula)
        installer, = self.root.glob("packaging/winget/**/*.installer.yaml")
        yaml = installer.read_text()
        self.assertIn("ReleaseDate: 2024-02-29\n", yaml)
        self.assertIn(f"/{ARCHIVES[-1]}\n    InstallerSha256: {'E' * 64}\n", yaml)

    def test_reject_before_writing_packages(self):
        for lines, date, error in [
            (SUMS, "2025-02-29", "invalid release date"),
            (SUMS, "2024-13-01", "invalid release date"),
            (SUMS, "20240229", "invalid release date"),
            (SUMS[:-1], "2024-02-29", "missing checksums"),
            (SUMS + SUMS[:1], "2024-02-29", "duplicate checksum"),
            ([*SUMS[:-1], "0" * 64 + "  " + ARCHIVES[-1]], "2024-02-29", "invalid SHA-256"),
            ([*SUMS[:-1], "A" * 64 + "  " + ARCHIVES[-1]], "2024-02-29", "duplicate digest"),
        ]:
            with self.subTest(date=date, error=error):
                result = self.generate(lines, date)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(error, result.stderr)
                self.assertFalse((self.root / "packaging").exists())


if __name__ == "__main__":
    unittest.main()
