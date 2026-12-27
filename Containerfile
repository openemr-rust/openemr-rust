# Rootless Podman Containerfile for openemr-rust (spec/containerization-with-podman/index.md, CP14).
# Targets: server, migrate, web-assets, full (default).
#
# pin: registry.fedoraproject.org/fedora:45
ARG FEDORA_BASE=registry.fedoraproject.org/fedora@sha256:024ca3174951235b039b6103d7d99011f65d740c0d641645f76ce16056c76fa8
ARG ROOTFS_TOOLCHAIN_BASE=${FEDORA_BASE}
ARG RUST_TOOLCHAIN_BASE=${FEDORA_BASE}
ARG WEB_TOOLCHAIN_BASE=${FEDORA_BASE}

# Stage 1: minimal runtime root filesystem built from signed Fedora 45 RPMs (CP14.8, CP14.9).
FROM ${ROOTFS_TOOLCHAIN_BASE} AS rootfs-toolchain
RUN set -eu; \
    if [ ! -f /rootfs/usr/share/openemr/base-packages.txt ]; then \
      dnf install -y --setopt=install_weak_deps=False --nodocs ca-certificates; \
      if command -v update-ca-trust >/dev/null 2>&1; then update-ca-trust extract; fi; \
      mkdir -p /rootfs; \
      dnf --installroot=/rootfs --use-host-config --releasever=45 \
        --setopt=install_weak_deps=False --nodocs -y \
        install glibc libgcc tzdata; \
      rpm --root=/rootfs -e --nodeps bash ncurses-libs ncurses-base; \
      install -d -m 0755 /rootfs/etc/pki/tls/certs /rootfs/etc/ssl/certs /rootfs/usr/share/openemr; \
      install -m 0444 /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem /rootfs/etc/pki/tls/certs/ca-bundle.crt; \
      install -m 0444 /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem /rootfs/etc/ssl/certs/ca-certificates.crt; \
      { \
        rpm --root=/rootfs -qa | sort; \
        rpm -q ca-certificates; \
      } > /rootfs/usr/share/openemr/base-packages.txt; \
      printf 'hosts: files dns\n' > /rootfs/etc/nsswitch.conf; \
      printf 'root:x:0:0:root:/root:/sbin/nologin\nopenemr:x:65532:65532:OpenEMR:/var/lib/openemr:/sbin/nologin\n' > /rootfs/etc/passwd; \
      printf 'root:x:0:\nopenemr:x:65532:\n' > /rootfs/etc/group; \
      install -d -m 0755 /rootfs/var/lib/openemr /rootfs/var/lib/openemr/sites; \
      install -d -o 65532 -g 65532 -m 0750 /rootfs/var/lib/openemr/sites/default; \
      chown -R 65532:65532 /rootfs/var/lib/openemr; \
      install -d -m 1777 /rootfs/tmp; \
      install -d -m 0555 /rootfs/run/secrets; \
      rm -rf /rootfs/var/cache/* /rootfs/var/log/* /rootfs/tmp/*; \
      ! test -e /rootfs/bin/sh; \
      ! test -e /rootfs/bin/bash; \
      ! test -e /rootfs/usr/bin/dnf; \
      ! test -e /rootfs/usr/bin/rpm; \
      test -z "$(find /rootfs -perm /6000 2>/dev/null)"; \
      dnf clean all; \
    fi

# Stage 2: Rust toolchain and native build dependencies for aws-lc-sys.
FROM ${RUST_TOOLCHAIN_BASE} AS rust-toolchain
RUN set -eu; \
    if ! command -v rustc >/dev/null 2>&1 || ! command -v cargo-cyclonedx >/dev/null 2>&1; then \
      dnf install -y --setopt=install_weak_deps=False --nodocs \
        rust cargo cmake gcc clang binutils cargo-cyclonedx; \
      dnf clean all; \
    fi

# Stage 3: compile openemr-server, openemr-first-user, and openemr-migrate,
# generate CycloneDX SBOMs, and verify actual ELF linkage against /rootfs (CP14.7).
FROM rust-toolchain AS rust-builder
ARG OFFLINE=false
WORKDIR /src
COPY . /src
# Keep intermediate Rust objects out of both the exported layer and the
# builder's persistent storage. Only the binaries in /out are needed later.
RUN --mount=type=tmpfs,target=/src/target \
    --mount=type=tmpfs,target=/root/.cargo/registry set -eu; \
    extra=""; \
    if [ "$OFFLINE" = "true" ]; then \
      test -d /src/.offline-cache/vendor; \
      test -f /src/.offline-cache/cargo-config.toml; \
      mkdir -p /src/.cargo; \
      cp /src/.offline-cache/cargo-config.toml /src/.cargo/config.toml; \
      extra="--offline"; \
    fi; \
    SQLX_OFFLINE=true cargo build --release --locked $extra -p openemr-server -p openemr-migrate; \
    mkdir -p /out/bin /out/sbom; \
    cp target/release/openemr-server /out/bin/openemr-server; \
    cp target/release/openemr-first-user /out/bin/openemr-first-user; \
    cp target/release/openemr-migrate /out/bin/openemr-migrate; \
    chmod 0755 /out/bin/openemr-server /out/bin/openemr-first-user /out/bin/openemr-migrate; \
    for pkg in openemr-server openemr-migrate; do \
      CARGO_NET_OFFLINE="$OFFLINE" SQLX_OFFLINE=true \
        cargo cyclonedx --manifest-path "/src/$pkg/Cargo.toml" \
          --format json --all --spec-version 1.5 --override-filename "${pkg}.cdx"; \
      cp "/src/$pkg/${pkg}.cdx.json" "/out/sbom/${pkg}.cdx.json"; \
    done; \
    test -s /out/sbom/openemr-server.cdx.json; \
    test -s /out/sbom/openemr-migrate.cdx.json
RUN --mount=type=bind,from=rootfs-toolchain,source=/rootfs,target=/verify-rootfs set -eu; \
    for bin in /out/bin/openemr-server /out/bin/openemr-first-user /out/bin/openemr-migrate; do \
      interp=$(readelf -l "$bin" | sed -n 's/.*Requesting program interpreter: \(.*\)\]/\1/p' | head -n 1); \
      if [ -n "$interp" ]; then \
        test -e "/verify-rootfs${interp}"; \
        list=$("/verify-rootfs${interp}" --library-path /verify-rootfs/usr/lib64:/verify-rootfs/usr/lib --list "$bin"); \
        printf '%s\n' "$list"; \
        ! printf '%s\n' "$list" | grep -q 'not found'; \
      fi; \
    done

# Stage 4: Node.js 26 and pnpm 12 toolchain for the static SvelteKit UI.
FROM ${WEB_TOOLCHAIN_BASE} AS web-toolchain
RUN set -eu; \
    if ! command -v pnpm >/dev/null 2>&1; then \
      dnf install -y --setopt=install_weak_deps=False --nodocs nodejs26 nodejs26-bin pnpm12; \
      dnf clean all; \
    fi

# Stage 5: build the static openemr-web bundle (W0.38, W0.41, W0.44).
FROM web-toolchain AS web-builder
ARG OFFLINE=false
ENV pnpm_config_manage_package_manager_versions=false \
    pnpm_config_package_import_method=copy
WORKDIR /src
COPY . /src
RUN --mount=type=tmpfs,target=/root/.local/share/pnpm \
    --mount=type=tmpfs,target=/src/openemr-web/node_modules set -eu; \
    cd /src/openemr-web; \
    if [ "$OFFLINE" = "true" ]; then \
      test -d /src/.offline-cache/pnpm-store; \
      XDG_CACHE_HOME=/src/.offline-cache/xdg-cache \
        pnpm install --frozen-lockfile --offline --store-dir /src/.offline-cache/pnpm-store; \
    else \
      pnpm install --frozen-lockfile; \
    fi; \
    pnpm run build; \
    test -f /src/openemr-web/build/200.html

# Runtime target: API server + first-user CLI, no web UI (W0.44, CP14.8, CP14.12).
FROM scratch AS server
COPY --from=rootfs-toolchain /rootfs/ /
COPY --from=rust-builder /out/bin/openemr-server /usr/local/bin/openemr-server
COPY --from=rust-builder /out/bin/openemr-first-user /usr/local/bin/openemr-first-user
COPY --from=rust-builder /out/sbom/ /usr/share/openemr/sbom/
ENV SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt \
    OPENEMR_SITE_DIR=/var/lib/openemr/sites/default \
    PORT=1241
WORKDIR /var/lib/openemr
USER 65532:65532
EXPOSE 1241
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD ["/usr/local/bin/openemr-server", "health", "--ready"]
ENTRYPOINT ["/usr/local/bin/openemr-server"]

# Runtime target: MySQL -> PostgreSQL 19 importer and verifier (MG3, CP14.12).
FROM scratch AS migrate
COPY --from=rootfs-toolchain /rootfs/ /
COPY --from=rust-builder /out/bin/openemr-migrate /usr/local/bin/openemr-migrate
COPY --from=rust-builder /out/sbom/ /usr/share/openemr/sbom/
ENV SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt
WORKDIR /var/lib/openemr
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/openemr-migrate"]

# Runtime target: standalone static web assets (W0.41, W0.44).
FROM scratch AS web-assets
COPY --from=web-builder /src/openemr-web/build/ /usr/share/openemr/web/

# Default runtime target: API server serving the static openemr-web bundle (OS1.8).
FROM server AS full
COPY --from=web-builder /src/openemr-web/build/ /usr/share/openemr/web/
ENV OPENEMR_WEB_DIR=/usr/share/openemr/web
