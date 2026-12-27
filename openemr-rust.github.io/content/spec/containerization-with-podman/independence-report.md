# Container independence report

Historical run on `2026-12-26T09:29:44Z` with HEAD `f9353cb` and uncommitted build inputs (`linux/arm64`, rootless Podman).

| Step | Requirement | Status | Evidence |
| --- | --- | --- | --- |
| 1. Build and verify with Docker and Google blocked | `CP14.23` | partial, verification subprocess blocking unproven | `scripts/container-build.sh --target all --block-docker-google` and `scripts/container-verify.sh` for `full` and `migrate` |
| 2. Offline rebuild from cached pinned inputs | `CP14.24` | passed | `scripts/container-build.sh --prepare-offline` followed by `--offline --target full` (`--network=none --pull=never --no-cache`) |
| 3. Portable OCI archive verification without registry | `CP14.25` | partial, tag absence unproven | Signed with OpenSSH Ed25519, verified via `allowed_signers`, loaded via `podman load`, smoke-tested with `--pull=never` |
| 4. Record results and remaining dependencies | `CP14.26` | passed | This report and [`inventory.md`](inventory.md) |

## Skipped or multi-host follow-ups

- The signed archive stayed on this host in a temporary directory.
  A transfer to another physical host and removal of the local tag
  were not established by this run.
- Native `linux/amd64` build, hardened runtime smoke tests, and Trivy +
  Fedora advisory scans passed in CI
  ([run 51959674464](https://github.com/openemr-rust/openemr-rust/actions/runs/51959674464)).

## Remaining provider dependencies

See [`inventory.md`](inventory.md) and [`../audit.md`](../audit.md) `W-23`:
`golden/compose.yaml` PHP OpenEMR oracle image (pinned by digest; only used
when re-recording golden fixtures), GitHub Actions `services:` images, and
Playwright Chromium downloads.
