//! Static checks for `spec/containerization-with-podman/index.md` (`CP14`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(
                name.as_str(),
                ".git" | "target" | "node_modules" | "build" | "test-results" | ".offline-cache"
            ) {
                walk_files(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

#[test]
fn no_dockerfile_exists_anywhere_in_the_repository() {
    // CP14.1
    let mut files = Vec::new();
    walk_files(&root(), &mut files);
    let dockerfiles: Vec<String> = files
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("Dockerfile"))
        })
        .map(|p| {
            p.strip_prefix(root())
                .expect("relative")
                .display()
                .to_string()
        })
        .collect();
    assert_eq!(dockerfiles, Vec::<String>::new());
}

#[test]
fn every_external_image_in_containerfiles_is_fully_qualified_pinned_by_digest_and_free_of_docker_and_google()
 {
    // CP14.2, CP14.6
    for path in [
        "Containerfile",
        "containers/postgres19/Containerfile",
        "containers/mariadb/Containerfile",
    ] {
        let text = read(path);
        let lines: Vec<&str> = text.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if let Some(val) = trimmed.strip_prefix("ARG FEDORA_BASE=") {
                assert!(
                    val.contains("@sha256:"),
                    "{path}: {val} must be digest-pinned"
                );
                assert!(
                    val.starts_with("registry.fedoraproject.org/"),
                    "{path}: unexpected base registry in {val}"
                );
                let prev = idx.checked_sub(1).map_or("", |i| lines[i]);
                assert!(
                    prev.contains("# pin:"),
                    "{path}: missing # pin: comment above {trimmed}"
                );
            }
            if let Some(rest) = trimmed.strip_prefix("FROM ") {
                let image = rest.split_whitespace().next().unwrap_or_default();
                if image == "scratch"
                    || image.starts_with("${")
                    || !image.contains('/') && !image.contains(':')
                {
                    continue;
                }
                assert!(
                    image.contains("@sha256:"),
                    "{path}: FROM {image} must be pinned by SHA-256 digest"
                );
                assert!(
                    !image.starts_with("docker.io/")
                        && !image.starts_with("gcr.io/")
                        && !image.contains(".pkg.dev/"),
                    "{path}: forbidden Docker/Google registry in {image}"
                );
                let prev = idx.checked_sub(1).map_or("", |i| lines[i]);
                assert!(
                    prev.contains("# pin:"),
                    "{path}: missing # pin: comment above {trimmed}"
                );
            }
        }
    }
}

#[test]
fn runtime_stages_use_scratch_non_root_uid_and_executable_entrypoints() {
    // CP14.7, CP14.8, CP14.11, CP14.12
    let cf = read("Containerfile");
    for stage in [
        "FROM scratch AS server",
        "FROM scratch AS migrate",
        "FROM scratch AS web-assets",
        "FROM server AS full",
    ] {
        assert!(cf.contains(stage), "Containerfile missing `{stage}`");
    }
    assert!(cf.contains("USER 65532:65532"));
    assert!(cf.contains("ENTRYPOINT [\"/usr/local/bin/openemr-server\"]"));
    assert!(cf.contains("ENTRYPOINT [\"/usr/local/bin/openemr-migrate\"]"));
    assert!(cf.contains("HEALTHCHECK"));
    assert!(cf.contains("readelf -l"));

    let pg = read("containers/postgres19/Containerfile");
    assert!(pg.contains("USER 26:26"));
    assert!(pg.contains("ENTRYPOINT [\"/usr/local/bin/postgres-entrypoint.sh\"]"));

    let db = read("containers/mariadb/Containerfile");
    assert!(db.contains("USER 27:27"));
    assert!(db.contains("ENTRYPOINT [\"/usr/local/bin/mariadb-entrypoint.sh\"]"));
}

#[test]
fn containerignore_excludes_secrets_and_build_directories() {
    // CP14.15
    let ci = read(".containerignore");
    let entries: BTreeSet<&str> = ci.lines().map(str::trim).collect();
    for required in [
        ".git", "/target", ".env", "*.key", "*.pem", "*.sig", "sites/",
    ] {
        assert!(
            entries.contains(required),
            ".containerignore missing {required}"
        );
    }
}

#[test]
fn vulnerability_exceptions_have_owner_reason_mitigation_and_future_expiry() {
    // CP14.19
    let text = read("containers/exceptions.tsv");
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        assert_eq!(
            cols.len(),
            6,
            "exceptions.tsv line {}: expected 6 columns",
            idx + 1
        );
        for (c, name) in ["id", "package", "owner", "expires", "mitigation", "reason"]
            .into_iter()
            .enumerate()
        {
            assert!(!cols[c].trim().is_empty(), "line {}: empty {name}", idx + 1);
        }
        let exp = cols[3];
        assert!(
            exp.len() == 10 && exp.as_bytes()[4] == b'-' && exp.as_bytes()[7] == b'-',
            "line {}: expires must be YYYY-MM-DD, got {exp}",
            idx + 1
        );
    }
}

#[test]
fn dependency_inventory_covers_every_container_and_workflow_image() {
    // CP14.3, CP14.6
    let inv = read("spec/containerization-with-podman/inventory.md");
    for needed in [
        "registry.fedoraproject.org/fedora@sha256:024ca3174951235b039b6103d7d99011f65d740c0d641645f76ce16056c76fa8",
        "localhost/openemr-postgres19:45",
        "localhost/openemr-mariadb:45",
        "docker.io/openemr/openemr@sha256:e3e1174fa8da2a54cbdcbda4ce481f3ff99b0aa797a38b1b0011875f883a51a1",
        "postgres:19",
        "mariadb:11",
        "mysql:8.4",
        "W-23",
    ] {
        assert!(inv.contains(needed), "inventory.md missing {needed}");
    }
    for workflow in [".github/workflows/ci.yml", ".github/workflows/quality.yml"] {
        for image in read(workflow)
            .lines()
            .filter_map(|line| line.trim().strip_prefix("image: "))
        {
            let reference = image.split_whitespace().next().expect("service image");
            let (repo, sha) = reference.split_once("@sha256:").expect("CP14.2 digest");
            assert!(repo.starts_with("docker.io/library/"));
            assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(inv.contains(reference), "CP14.3: missing {reference}");
        }
    }
}
