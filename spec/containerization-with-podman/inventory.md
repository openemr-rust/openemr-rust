# Container dependency inventory

Supporting inventory for [`index.md`](index.md) (`CP14.3`, `CP14.4`, `CP14.6`,
`CP14.10`, `CP14.16`). Lists every external image, package source, tool,
scanner database, signing mechanism, and CI helper, plus how to replace each
and what remains flagged (`W-23`).

## Base and service images

| Role | Image / recipe | Pin / version | Source | Replacement |
| --- | --- | --- | --- | --- |
| Builder base & RPM rootfs source | `registry.fedoraproject.org/fedora@sha256:024ca3174951235b039b6103d7d99011f65d740c0d641645f76ce16056c76fa8` | Fedora 45 (multi-arch OCI index: `linux/amd64`, `linux/arm64`, `ppc64le`, `s390x`) | Fedora Project registry (independent of Docker and Google) | Override `--build-arg FEDORA_BASE=<mirror>/fedora@sha256:...` or rebuild from Fedora Koji / `dnf --installroot` |
| Application runtime (`server`, `migrate`, `full`) | `FROM scratch` (`Containerfile`) | Populated from Fedora 45 signed RPMs | Local `Containerfile` | Self-contained; rebuild with `scripts/container-build.sh` |
| Web static assets (`web-assets`) | `FROM scratch` (`Containerfile`) | Static `openemr-web/build/` | Local `Containerfile` | Self-contained; rebuild or serve via any static web server (`W0.44`) |
| PostgreSQL 19 (dev, tests, TLS test, compose) | `localhost/openemr-postgres19:45` (`containers/postgres19/Containerfile`) | Fedora 45 `postgresql19-server`, `postgresql19` | Local `Containerfile` built on pinned Fedora 45 | Point `DB_URL` at any PostgreSQL 19+ server (`OS1.1`, `OS1.4`) |
| MariaDB (golden oracle DB) | `localhost/openemr-mariadb:45` (`containers/mariadb/Containerfile`) | Fedora 45 `mariadb-server` | Local `Containerfile` built on pinned Fedora 45 | Any MariaDB 11+/12+ server |
| Golden oracle PHP OpenEMR | `docker.io/openemr/openemr@sha256:e3e1174fa8da2a54cbdcbda4ce481f3ff99b0aa797a38b1b0011875f883a51a1` | `8.6.0` (`8.6.0-dev`, schema 591; audit `W-09`, `W-23`) | Docker Hub (**flagged**; only needed to re-record golden cases, never to build/test/replay) | Build OpenEMR 8.6.0 from upstream source commit `72d558ee` on Fedora 45 (`php`, `httpd`, `composer`, `mariadb-server`) |

## Minimal runtime base

- **Recipe:** `rootfs-toolchain` stage of the root [`Containerfile`](../../Containerfile).
- **Explicit installed packages:** `glibc`, `libgcc`, `tzdata` (installed with
  `--setopt=install_weak_deps=False --nodocs`), then `bash`, `ncurses-libs`,
  and `ncurses-base` are removed via `rpm --root=/rootfs -e --nodeps` so no
  shell or terminal library remains. The CA certificate bundle is extracted from
  Fedora 45's signed `ca-certificates` package into
  `/etc/ssl/certs/ca-certificates.crt` and `/etc/pki/tls/certs/ca-bundle.crt`.
  `/usr/lib/sysimage/rpm` is retained solely so OS vulnerability scanners can
  inventory installed RPMs accurately.
- **Installed package snapshot:** recorded inside the image at
  `/usr/share/openemr/base-packages.txt`.
- **Users:** `root` (`0:0`, `/sbin/nologin`) and `openemr` (`65532:65532`,
  `/sbin/nologin`).
- **Rebuild instructions:**
  `scripts/container-build.sh --target full` (online) or
  `scripts/container-build.sh --prepare-offline` followed by
  `scripts/container-build.sh --offline --target full` (air-gapped).
- **Security update ownership:** Repository maintainers (`GOVERNANCE.md`),
  assisted by the weekly `.github/workflows/containers.yml` rescan and
  `scripts/container-update-digests.sh --check`.

## Build tools and package mirrors

| Component | Source | Lock / integrity | Replacement |
| --- | --- | --- | --- |
| Fedora 45 RPMs (`rust`, `cargo`, `cmake`, `gcc`, `clang`, `binutils`, `cargo-cyclonedx`, `nodejs26`, `pnpm12`, `glibc`, `libgcc`, `tzdata`, `ca-certificates`, `postgresql19-server`, `mariadb-server`) | Signed Fedora 45 RPM mirrors | Fedora GPG keys (`fedora-gpg-keys`) | Local RPM mirror configured in `/etc/yum.repos.d/` or cached `localhost/openemr-builder-*:cache` stages |
| Rust crates | `crates.io` | `Cargo.lock` (`--locked`) | `cargo vendor` (`scripts/container-build.sh --prepare-offline`) or internal sparse Cargo registry |
| Web npm packages | `registry.npmjs.org` | `openemr-web/pnpm-lock.yaml` (`--frozen-lockfile`) | Pre-fetched pnpm store (`scripts/container-build.sh --prepare-offline`) or internal npm registry |
| Container engine | Rootless Podman (optional Buildah) | OS distribution package | Any OCI-compliant runtime (`crun`/`runc`, Podman, Buildah) |

## Vulnerability databases, scanners, and SBOM tools

| Tool / data | Source | Use | Replacement |
| --- | --- | --- | --- |
| Trivy & vulnerability DB | OS package / GPG-signed `https://aquasecurity.github.io/trivy-repo/deb` (CI) / `ghcr.io/aquasecurity/{trivy-db:2,trivy-java-db:1,trivy-checks:2}` (configured explicitly with `--disable-telemetry` so Trivy's built-in `mirror.gcr.io` default is never contacted) | Rust and web vulnerability scanning, secret/misconfig checks, and CycloneDX SBOM generation (`CP14.18`, `CP14.20`). Trivy 0.77 inventories Fedora 45 RPMs into CycloneDX SBOMs (`pkg:rpm/fedora/...`) but does not match Fedora Bodhi OS advisories (`WARN Unsupported os family="fedora"`). | Mirror Trivy DB to an internal OCI registry (`--db-repository`) or pair `syft` + `grype` / `osv-scanner` |
| Fedora 45 `dnf advisory` metadata (`FEDORA-*` Bodhi security errata) | Signed Fedora 45 RPM repositories | Authoritative OS package security advisory scanning paired with Trivy (`scripts/container-verify.sh`, `CP14.18`, `CP14.19`), because Trivy 0.77 does not index Fedora OS advisories | Local signed Fedora mirror or Fedora Bodhi/updateinfo archive |
| `cargo-cyclonedx` | Fedora 45 RPM (`cargo-cyclonedx`) | Rust CycloneDX SBOM embedded in `/usr/share/openemr/sbom/` | Any CycloneDX generator reading `Cargo.lock` |
| `cargo-deny` | Rust crates (`CONTRIBUTING.md`) | License allow-list (`W0.37`), bans (`ring`), RustSec advisories | Mirror RustSec advisory DB locally (`--offline`) |
| `cargo-audit` | Rust crates | Optional additional RustSec vulnerability check | RustSec advisory DB mirror |

## Signing, identity, and OCI registry

| Component | Default in this repository | External account required? | Replacement |
| --- | --- | --- | --- |
| Release signing | OpenSSH Ed25519 (`ssh-keygen -Y sign` / `ssh-keygen -Y verify`) with namespace `openemr-rust-container` and a separately distributed `allowed_signers` file | No (no Fulcio, Rekor, Sigstore, or Google OIDC) | Internal PKI, OpenPGP detached signatures, or self-hosted `cosign` keypair |
| Primary OCI registry | Self-hosted `zot` (`containers/zot/config.json`) on `127.0.0.1:5000` | No | Any OCI Distribution 1.1 registry (Harbor, Forgejo Packages, Distribution, GitLab Registry) |
| Offline distribution | Portable OCI archive (`*.oci.tar`) + `release-manifest.json` + `.sig` + SBOM + `provenance.json` | No | Transfer by HTTPS, SFTP, or removable media |

## CI helpers and provider portability

All container build, scan, release, verification, digest-update, and
independence steps live in POSIX shell scripts under `scripts/`. Another CI
provider (Forgejo Actions, Woodpecker CI, GitLab CI, Buildbot, Jenkins, or a
bare Linux runner) can execute:

```sh
scripts/container-build.sh --target all --block-docker-google
scripts/container-verify.sh --target full
scripts/container-update-digests.sh --check
scripts/container-test-independence.sh
```

The GitHub Actions workflows (`.github/workflows/ci.yml`,
`.github/workflows/quality.yml`, `.github/workflows/containers.yml`) also
reference GitHub Actions helper steps and hosted service images:

| Workflow image / helper | Purpose | Independent alternative |
| --- | --- | --- |
| `postgres:19` (`docker.io/library/postgres@sha256:4ea94de574c17f0372722806c949757050fbb1cd7648410fe45d6bba275cc00e`, `.github/workflows/ci.yml`, `quality.yml`) | CI PostgreSQL 19 service container (**flagged**; pinned Docker Hub image) | `containers/postgres19/Containerfile` via Podman, or distribution `postgresql19-server` |
| `mariadb:11` (`docker.io/library/mariadb@sha256:2b25eed044d8a905fc485627cd479a424b44561ae5f5a39b63cc3e89edbb20d8`, `.github/workflows/ci.yml`, `quality.yml`) | CI MariaDB service container for `openemr-migrate` (**flagged**; pinned Docker Hub image) | `containers/mariadb/Containerfile` via Podman, or distribution `mariadb-server` |
| `mysql:8.4` (`docker.io/library/mysql@sha256:a81d043930e51745522bd5c430961cf8286f0a23f0a9a2a6e0108f7ea71b0902`, `.github/workflows/ci.yml`) | CI MySQL 8.4 service container for `W-19` TLS login test (**flagged**; pinned Docker Hub image) | Self-hosted MySQL 8.4 built from upstream GPL source on Fedora 45, or Oracle's non-Docker RPMs |
| `actions/checkout@v7`, `actions/setup-node@v7`, `actions/upload-artifact@v7`, `pnpm/action-setup`, `shivammathur/setup-php`, `EmbarkStudios/cargo-deny-action` | GitHub Actions runner helpers | Standard `git`, OS packages (`nodejs26`, `pnpm12`, `php`), `cargo deny`, and runner artifact storage |
| Playwright Chromium (`pnpm exec playwright install chromium`) | Browser e2e and axe accessibility tests (**flagged**; upstream Chromium project) | Distribution-packaged `chromium` built from source with `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1` |

## Runtime permissions beyond defaults

`openemr-server` and `openemr-migrate` require no Linux capabilities, no root
UID, no shell, no privileged mode, and no host container socket. Only these
explicit additions beyond a completely closed container are needed:

| Path / capability | Image | Why needed | Exercised by |
| --- | --- | --- | --- |
| Writable `tmpfs` at `/tmp` | `server`, `full` | Temporary scratch files and non-root runtime temp files | `scripts/container-verify.sh` |
| Writable volume at `/var/lib/openemr/sites/default` | `server`, `full` | Persists site drive keys (`AC4.57`), OAuth 2 keys (`AC4.146`), and patient documents (`AP6.95`) | `scripts/container-verify.sh` (restart persistence test) |
| Read-only secret mounts at `/run/secrets/*` | `server`, `full`, `migrate` | Supplies `DB_URL_FILE`, `OPENEMR_SESSION_SIGNING_KEY_FILE`, `OPENEMR_SESSION_DATABASE_KEY_FILE`, `OPENEMR_FIRST_USER_PASSWORD_FILE`, `OPENEMR_MIGRATE_*_URL_FILE` (`CP14.15`) | `scripts/container-verify.sh` |
| Read-only TLS CA bundle at `/certs/ca.crt` (when using a private DB CA) | `server`, `full`, `migrate` | Verified PostgreSQL TLS (`sslmode=verify-full&sslrootcert=/certs/ca.crt`, `OS1.4`, `OS1.10`) | `scripts/container-verify.sh` |
| Outbound TCP to PostgreSQL (`5432`) and optional SMTP / `jwks_uri` HTTPS | `server`, `full`, `migrate` | Database, mail queue (`AC4.65`), and OAuth client key fetches (`AC4.117`) | `scripts/container-verify.sh` |
| Inbound TCP on `1241` (loopback by default) | `server`, `full` | HTTP API, web UI, and health probes | `scripts/container-verify.sh` |
| Writable `/var/lib/pgsql/data` and `/run/postgresql` + `tmpfs` `/tmp` | `postgres19` | PostgreSQL 19 cluster data, Unix socket, and `0600` TLS key copy | `scripts/container-verify.sh`, `scripts/tls-postgres.sh` |

## Flagged upstream dependencies

Tracked in [`../audit.md`](../audit.md) as `W-23`:

1. **Golden oracle image (`docker.io/openemr/openemr@sha256:e3e1174fa8da2a54cbdcbda4ce481f3ff99b0aa797a38b1b0011875f883a51a1`).**
   Used only when re-recording golden responses from PHP OpenEMR. Not required
   to build, test, run, or replay committed golden cases. Alternative: install
   OpenEMR 8.6.0 (`72d558ee`) from source on Fedora 45 with `php`, `httpd`,
   `composer`, and `containers/mariadb`.
2. **GitHub Actions hosted `services:` images (`postgres:19`, `mariadb:11`, `mysql:8.4`).**
   CI currently uses pinned Docker Hub images in `.github/workflows/ci.yml` and
   `quality.yml`. Alternatives: `containers/postgres19` and
   `containers/mariadb` (already used locally and by
   `.github/workflows/containers.yml`), plus MySQL 8.4 built from source or
   distribution packages.
3. **Playwright Chromium download (`pnpm exec playwright install chromium`).**
   Fetches binaries from Chromium/Playwright infrastructure. Alternative: use
   distribution-packaged Chromium with `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1`.
