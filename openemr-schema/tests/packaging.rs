//! Static checks for package distribution (`OS1.13`–`OS1.15`): the GitHub
//! release workflow, packaging scripts, Homebrew tap formula, and Windows
//! Package Manager (`winget`) v1.28.0 manifests.

use std::collections::BTreeSet;
use std::path::PathBuf;

const RELEASE_TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
];

const HOMEBREW_TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
];

const BINARIES: &[&str] = &[
    "openemr-server",
    "openemr-first-user",
    "openemr-migrate",
    "openemr-schema",
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn workspace_version() -> String {
    let cargo_toml = read("Cargo.toml");
    let mut in_workspace_package = false;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_workspace_package = trimmed == "[workspace.package]";
            continue;
        }
        if in_workspace_package && let Some(rest) = trimmed.strip_prefix("version = \"") {
            return rest
                .strip_suffix('"')
                .expect("closing quote on workspace version")
                .to_owned();
        }
    }
    panic!("[workspace.package].version not found in Cargo.toml");
}

fn is_nonzero_sha256(value: &str, uppercase: bool) -> bool {
    value.len() == 64
        && value.bytes().any(|b| b != b'0')
        && value.bytes().all(|b| {
            b.is_ascii_digit()
                || if uppercase {
                    matches!(b, b'A'..=b'F')
                } else {
                    matches!(b, b'a'..=b'f')
                }
        })
}

/// `OS1.13`, `OS1.14`: the Homebrew formula matches the workspace version,
/// declares `GPL-3.0-or-later`, pins four distinct non-zero SHA-256 digests,
/// installs all four binaries and the static web UI, and tests them.
#[test]
fn homebrew_formula_matches_workspace_and_os1_14() {
    let version = workspace_version();
    let formula = read("packaging/homebrew/Formula/openemr-rust.rb");

    assert!(
        formula.contains(&format!("version \"{version}\"")),
        "formula version must match workspace {version}"
    );
    assert!(
        formula.contains("license \"GPL-3.0-or-later\""),
        "formula must declare GPL-3.0-or-later (W0.36)"
    );
    assert!(
        formula.contains("SQLX_OFFLINE"),
        "HEAD source build must set SQLX_OFFLINE"
    );

    let mut digests = BTreeSet::new();
    for line in formula.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("sha256 \"") {
            let digest = rest.strip_suffix('"').expect("closing quote on sha256");
            assert!(
                is_nonzero_sha256(digest, false),
                "invalid lowercase sha256: {digest}"
            );
            assert!(digests.insert(digest.to_owned()), "duplicate sha256 digest");
        }
    }
    assert_eq!(digests.len(), HOMEBREW_TARGETS.len());

    for target in HOMEBREW_TARGETS {
        let expected_url = format!(
            "https://github.com/openemr-rust/openemr-rust/releases/download/v{version}/openemr-rust-v{version}-{target}.tar.gz"
        );
        assert!(
            formula.contains(&expected_url),
            "missing Homebrew URL: {expected_url}"
        );
    }

    let (_, tests) = formula
        .split_once("  test do\n")
        .expect("Homebrew test block");
    for binary in BINARIES {
        assert!(
            formula.contains(&format!("bin/{binary}")),
            "formula must install bin/{binary}"
        );
        assert!(
            tests.contains(binary),
            "formula test block must reference {binary}"
        );
    }
    assert!(
        formula.contains("pkgshare/\"web\""),
        "formula must install static UI into pkgshare/\"web\""
    );
    assert!(
        formula.contains("pkgshare/\"web/200.html\""),
        "formula test block must check pkgshare/\"web/200.html\""
    );
    assert!(
        formula.contains("\"openemr-server\", \"health\""),
        "formula test block must probe openemr-server health (OS1.12)"
    );
}

/// `OS1.13`, `OS1.15`: the Winget v1.28.0 multi-file manifests match the
/// workspace version, declare `GPL-3.0-or-later`, pin the Windows archive
/// with an uppercase SHA-256, and expose all four portable command aliases.
#[test]
fn winget_manifests_match_workspace_and_os1_15() {
    let version = workspace_version();
    let dir = format!("packaging/winget/manifests/o/openemr-rust/openemr-rust/{version}");

    let version_yaml = read(&format!("{dir}/openemr-rust.openemr-rust.yaml"));
    let locale_yaml = read(&format!(
        "{dir}/openemr-rust.openemr-rust.locale.en-US.yaml"
    ));
    let installer_yaml = read(&format!("{dir}/openemr-rust.openemr-rust.installer.yaml"));

    for (name, content, kind) in [
        ("version", &version_yaml, "version"),
        ("locale", &locale_yaml, "defaultLocale"),
        ("installer", &installer_yaml, "installer"),
    ] {
        assert!(
            content.contains("PackageIdentifier: openemr-rust.openemr-rust"),
            "{name} manifest missing PackageIdentifier"
        );
        assert!(
            content.contains(&format!("PackageVersion: {version}")),
            "{name} manifest version mismatch"
        );
        assert!(
            content.contains(&format!("ManifestType: {kind}")),
            "{name} manifest missing ManifestType: {kind}"
        );
        assert!(
            content.contains("ManifestVersion: 1.28.0"),
            "{name} manifest must use ManifestVersion 1.28.0"
        );
    }

    assert!(
        locale_yaml.contains("License: GPL-3.0-or-later"),
        "locale manifest must declare GPL-3.0-or-later (W0.36)"
    );
    assert!(
        locale_yaml.contains("not for production"),
        "locale manifest must include W0.13 status notice"
    );

    assert!(installer_yaml.contains("InstallerType: zip"));
    assert!(installer_yaml.contains("NestedInstallerType: portable"));

    let expected_url = format!(
        "https://github.com/openemr-rust/openemr-rust/releases/download/v{version}/openemr-rust-v{version}-x86_64-pc-windows-msvc.zip"
    );
    assert!(
        installer_yaml.contains(&format!("InstallerUrl: {expected_url}")),
        "installer manifest missing expected URL: {expected_url}"
    );

    let sha = installer_yaml
        .lines()
        .find_map(|line| line.trim().strip_prefix("InstallerSha256: "))
        .expect("InstallerSha256 line");
    assert!(
        is_nonzero_sha256(sha, true),
        "InstallerSha256 must be 64 uppercase hex characters: {sha}"
    );

    for binary in BINARIES {
        assert!(
            installer_yaml.contains(&format!("RelativeFilePath: {binary}.exe")),
            "installer manifest missing RelativeFilePath for {binary}.exe"
        );
        assert!(
            installer_yaml.contains(&format!("PortableCommandAlias: {binary}")),
            "installer manifest missing PortableCommandAlias for {binary}"
        );
    }
}

/// `OS1.13`–`OS1.15`: the release workflow and packaging scripts exist and
/// cover every specified target triple.
#[test]
fn release_workflow_and_packaging_scripts_exist() {
    let workflow = read(".github/workflows/release.yml");
    // OS1.13. Both downstream jobs must use the resolved commit.
    assert!(workflow.contains("ref: refs/tags/${{ inputs.tag || github.ref_name }}"));
    assert_eq!(
        workflow
            .matches("ref: ${{ needs.resolve.outputs.commit }}")
            .count(),
        2
    );
    for check in [
        "tag/version mismatch",
        "refs/tags/$TAG^{commit}",
        "--verify-tag",
    ] {
        assert!(workflow.contains(check), "missing release guard {check}");
    }
    for target in RELEASE_TARGETS {
        assert!(
            workflow.contains(&format!("target: {target}")),
            "release.yml missing target {target}"
        );
    }
    assert!(workflow.contains("SHA256SUMS.txt"));
    assert!(workflow.contains("SQLX_OFFLINE: \"true\""));

    // OS1.13–OS1.15. Tag CI cannot download checksums before publication.
    // Check the generated packages with the real archives before uploading.
    let (_, staged) = workflow.split_once("> SHA256SUMS.txt").expect("checksums");
    let (_, generated) = staged
        .split_once("scripts/update-package-manifests.sh --sha256sums artifacts/SHA256SUMS.txt")
        .expect("generate from the staged checksums");
    let (_, checked) = generated
        .split_once("cargo test --locked -p openemr-schema --test packaging")
        .expect("test the generated manifests");
    assert!(checked.contains("gh release upload"));
    assert!(!read(".github/workflows/ci.yml").contains("gh release download"));

    let update_script = read("scripts/update-package-manifests.sh");
    assert!(update_script.contains("packaging/homebrew/Formula/openemr-rust.rb"));
    assert!(update_script.contains("packaging/winget/manifests/o/openemr-rust/openemr-rust/"));

    let publish_script = read("scripts/publish-homebrew.sh");
    assert!(publish_script.contains("openemr-rust/homebrew-tap.git"));
    assert!(publish_script.contains("git subtree split"));
}
