# Containerization with Podman

Normative. Prefix `CP14` (registered in [`../index.md`](../index.md)).
Rootless Podman, `Containerfile`s, Open Container Initiative (OCI) images,
privilege limits, verification, signing, and independence from Docker and
Google accounts, software, registries, and hosted services.

Apply these rules to every container built, run, tested, or published by this
repository. Keep the same checks available locally and in continuous
integration (CI).

## Keep the supply chain independent

- **CP14.1** Builds and execution MUST use rootless Podman and
  `Containerfile`s (or Buildah when a scripted build needs finer control over
  the image filesystem). The repository MUST NOT contain a `Dockerfile`, and
  normal builds, tests, and execution MUST NOT require the Docker daemon or
  Docker Hub.
- **CP14.2** Every external image reference in a `Containerfile`, compose
  file, script, or CI configuration MUST be fully qualified and pinned by
  SHA-256 digest, with the human-readable version recorded beside it in a
  `# pin:` comment (for example, `registry.fedoraproject.org/fedora:45` at
  `sha256:024ca3174951235b039b6103d7d99011f65d740c0d641645f76ce16056c76fa8`).
- **CP14.3** Every build stage, test service, CI helper, deployment image,
  tool download, package mirror, vulnerability database, signing service, and
  identity provider MUST be recorded in [`inventory.md`](inventory.md).
- **CP14.4** Build, verification, release, digest-update, and independence
  commands MUST live in version-controlled scripts under `scripts/` so any CI
  provider can run them. [`inventory.md`](inventory.md) MUST document how to
  replace each external service.
- **CP14.5** Contributors MUST be able to build and test without registry
  credentials. Publishing (`scripts/container-release.sh --publish`) MUST be
  restricted to authorized maintainers or release jobs.
- **CP14.6** Any upstream dependency that requires Docker or Google services
  MUST be flagged in [`inventory.md`](inventory.md) and [`../audit.md`](../audit.md)
  with a workable independent alternative. A mirror alone does not establish
  independence if rebuilding the mirror still requires the original service.

## Choose the smallest practical runtime

- **CP14.7** For a fully static executable, the runtime stage MUST start with
  `FROM scratch` and include only required CA certificates, time zone data,
  user records, and application resources. For any executable, the build MUST
  inspect its actual ELF linkage (`readelf -l` / `readelf -d`) and verify
  against the runtime root filesystem's dynamic loader that no shared library
  is missing.
- **CP14.8** For dynamically linked executables (`openemr-server`,
  `openemr-first-user`, and `openemr-migrate`, linked against glibc and
  libgcc because `aws-lc-sys` and runtime lookups use standard C linkage on
  Linux), the runtime stage MUST start with `FROM scratch` and contain only
  the minimal runtime root filesystem (dynamic loader, glibc, libgcc, tzdata,
  CA bundle, `/etc/passwd`, `/etc/group`, `/etc/nsswitch.conf`, RPM database
  metadata for OS scanning, and application resources). The static front-end
  build (`openemr-web`) MUST remain separable via its own `web-assets` target
  (`W0.41`, `W0.44`).
- **CP14.9** The shared minimal runtime filesystem MUST be built from signed
  packages of a supported distribution: Fedora 45 RPMs installed into
  `/rootfs` via `dnf --installroot=/rootfs --use-host-config --releasever=45
  --setopt=install_weak_deps=False --nodocs` with an explicit package list
  (`glibc`, `libgcc`, `tzdata`, plus the extracted CA bundle from
  `ca-certificates`).
- **CP14.10** The base recipe (`Containerfile`), explicit package list,
  rebuild instructions, tests, and security-update ownership MUST be kept
  under version control in [`inventory.md`](inventory.md).
- **CP14.11** Build and runtime stages MUST be separate. Compilers, package
  managers (`dnf`, `rpm`), shells (`sh`, `bash`), and debugging tools MUST be
  removed from application runtime stages (`server`, `migrate`, `full`). Every
  runtime entrypoint MUST use exec-form JSON array syntax that works without a
  shell.

## Limit privileges

- **CP14.12** Application containers MUST run as an explicit non-root numeric
  UID and GID: `65532:65532` (`openemr`) for `server` and `migrate`; `26:26`
  (`postgres`) for `containers/postgres19`; `27:27` (`mysql`) for
  `containers/mariadb`. On an empty volume, MariaDB MUST initialize as
  that same user over a local socket with networking disabled. The PHP
  oracle (`golden/compose.yaml`) MUST wait for the final MariaDB server's
  TCP health check before starting its installer. The running server MUST
  accept local connections on the default socket used by the MariaDB
  client in `golden/configure.sh`, `golden/token.sh` and `golden/uuid.sh`.
- **CP14.13** Application containers MUST run with a read-only root
  filesystem, all Linux capabilities dropped (`--cap-drop=ALL`), and
  `no-new-privileges` enabled. Only explicit writable paths MAY be mounted:
  a `tmpfs` at `/tmp` for scratch files and a durable volume at
  `/var/lib/openemr/sites/default` for site keys and documents.
- **CP14.14** Deployments MUST limit network access, exposed ports, CPU,
  memory, and process counts (`containers/compose.yaml`,
  `scripts/container-verify.sh`). Local development and smoke-test ports MUST
  bind to loopback (`127.0.0.1`) by default. With the documented secrets,
  the bundled deployment MUST start on empty volumes, verify PostgreSQL
  TLS and apply the embedded migrations before serving (`OS1.4`, `OS1.5`,
  `OS1.10`).
- **CP14.15** Secrets MUST be kept out of the build context
  (`.containerignore`), image layers, build arguments, and logs. Runtime
  binaries MUST accept `<NAME>_FILE` secret mounts (`OS1.3`, `AC4.12`,
  `AC4.42`, `MG3.17`). Privileged mode and host container-engine sockets MUST
  NOT be used.
- **CP14.16** Any permission required beyond these defaults MUST be documented
  in [`inventory.md`](inventory.md) and exercised by
  `scripts/container-verify.sh`.

## Verify and publish

- **CP14.17** The final image MUST be tested on each supported architecture
  with the intended runtime restrictions, checking startup, readiness
  (`openemr-server health --ready`, `OS1.12`), normal HTTP operation, DNS,
  verified TLS (`X25519MLKEM768`, `OS1.7`, `OS1.10`), persistent storage
  across restart, and graceful `SIGTERM` shutdown.
- **CP14.18** Operating-system packages and application dependencies (Rust
  crates compiled into the binaries and `openemr-web` npm packages) MUST be
  scanned. Scanner coverage MUST be checked (non-zero OS, Rust, and web
  package counts) before interpreting zero findings as a pass.
- **CP14.19** Releases MUST be blocked on any fixable `HIGH` or `CRITICAL`
  vulnerability or known exploited vulnerability (KEV). Remaining `HIGH` or
  `CRITICAL` findings MUST be reviewed; any temporary exception MUST be
  recorded in `containers/exceptions.tsv` with its owner, reason, mitigation,
  and future expiry date.
- **CP14.20** Each release build MUST generate a CycloneDX software bill of
  materials (SBOM) and SLSA v1 JSON build provenance, and MUST sign the
  release manifest binding the image digest with independently controlled
  OpenSSH Ed25519 keys (`scripts/container-release.sh`). Before deployment,
  `scripts/container-verify-release.sh` MUST verify the digest, signer, and
  provenance against a separately trusted `allowed_signers` file.
- **CP14.21** Releases MUST target a replaceable OCI registry; a self-hosted
  `zot` configuration is provided in `containers/zot/config.json`. Each
  release MUST also retain its portable OCI archive and verification material
  needed to restore or migrate without a registry.
- **CP14.22** Digest update proposals (`scripts/container-update-digests.sh`),
  rebuilds, verification tests, and regular rescans of released images MUST
  be automated (`.github/workflows/containers.yml`, weekly schedule), even when
  application code has not changed.

## Test independence

- **CP14.23** On a clean runner with access to Docker and Google registries
  and services blocked (`CONTAINERS_REGISTRIES_CONF` pointing to
  `containers/registries-independent.conf`), build and test with Podman using
  only the documented sources and no registry credentials.
- **CP14.24** Cache all pinned inputs (builder toolchain stages, vendored
  Rust crates, and fetched pnpm store) and repeat the build with external
  network access disabled (`--network=none --pull=never --no-cache`).
- **CP14.25** Transfer the portable OCI archive and verification material to a
  clean location or second host, verify against a separately trusted public
  key (`allowed_signers`), load the image with `podman load`, and run the
  smoke tests without pulling from a registry (`--pull=never`). The loader
  MUST use the sole verified archive and require a successful load with one
  image reference. A same-host test MUST confirm local tag removal first.
- **CP14.26** Record which checks passed, which were skipped or require a
  second host, and any remaining provider dependencies in
  [`independence-report.md`](independence-report.md).

## Evidence

| Id | Evidence |
| --- | --- |
| `CP14.1` | `openemr-schema/tests/containers.rs` `no_dockerfile_exists_anywhere_in_the_repository`; `scripts/container-build.sh`; `compose.yaml` |
| `CP14.2` | `openemr-schema/tests/containers.rs` `every_external_image_in_containerfiles_is_fully_qualified_pinned_by_digest_and_free_of_docker_and_google` |
| `CP14.3` | [`inventory.md`](inventory.md); `openemr-schema/tests/containers.rs` `dependency_inventory_covers_every_container_and_workflow_image` |
| `CP14.4` | `scripts/container-build.sh`, `scripts/container-verify.sh`, `scripts/container-release.sh`, `scripts/container-verify-release.sh`, `scripts/container-update-digests.sh`, `scripts/container-test-independence.sh`; [`inventory.md`](inventory.md) |
| `CP14.5` | `scripts/container-build.sh` and `scripts/container-verify.sh` require no registry credentials; `scripts/container-release.sh` pushes only with `--publish` |
| `CP14.6` | [`inventory.md`](inventory.md) §Flagged upstream dependencies; [`../audit.md`](../audit.md) `W-23` |
| `CP14.7` | `Containerfile` `rust-builder` `readelf` + dynamic loader `--list` linkage check; `openemr-schema/tests/containers.rs` `runtime_stages_use_scratch_non_root_uid_and_executable_entrypoints` |
| `CP14.8` | `Containerfile` targets `server`, `migrate`, `web-assets`, `full`; `openemr-schema/tests/containers.rs` `runtime_stages_use_scratch_non_root_uid_and_executable_entrypoints` |
| `CP14.9` | `Containerfile` stage `rootfs-toolchain`; [`inventory.md`](inventory.md) §Minimal runtime base |
| `CP14.10` | `Containerfile`, [`inventory.md`](inventory.md) §Minimal runtime base |
| `CP14.11` | `Containerfile` stage `rootfs-toolchain` shell/package-manager removal assertion; `scripts/container-verify.sh` |
| `CP14.12` | `Containerfile`, `containers/postgres19/Containerfile`, `containers/mariadb/Containerfile`; `openemr-schema/tests/containers.rs` `runtime_stages_use_scratch_non_root_uid_and_executable_entrypoints`; `scripts/container-test-mariadb.sh` |
| `CP14.13` | `containers/compose.yaml`; `scripts/container-verify.sh` |
| `CP14.14` | `containers/compose.yaml`, `compose.yaml`; `scripts/container-verify.sh` |
| `CP14.15` | `.containerignore`; `openemr-schema/tests/containers.rs` `containerignore_excludes_secrets_and_build_directories`; `OS1.3`, `AC4.12`, `AC4.42`, `MG3.17` |
| `CP14.16` | [`inventory.md`](inventory.md) §Runtime permissions beyond defaults; `scripts/container-verify.sh` |
| `CP14.17` | `scripts/container-verify.sh`; `OS1.12` |
| `CP14.18` | `scripts/container-verify.sh` (Trivy OS/Rust/web non-zero coverage assertion) |
| `CP14.19` | `scripts/container-verify.sh`; `containers/exceptions.tsv`; `openemr-schema/tests/containers.rs` `vulnerability_exceptions_have_owner_reason_mitigation_and_future_expiry` |
| `CP14.20` | `scripts/container-build.sh`, `scripts/container-release.sh`, `scripts/container-verify-release.sh` |
| `CP14.21` | `containers/zot/config.json`; `scripts/container-build.sh` OCI archive export |
| `CP14.22` | `scripts/container-update-digests.sh`; `.github/workflows/containers.yml` |
| `CP14.23` | `scripts/container-test-independence.sh` step 1; `containers/registries-independent.conf` |
| `CP14.24` | `scripts/container-test-independence.sh` step 2; `scripts/container-build.sh --prepare-offline` / `--offline` |
| `CP14.25` | `scripts/container-test-independence.sh` step 3; `scripts/container-verify-release.sh` |
| `CP14.26` | [`independence-report.md`](independence-report.md) |
