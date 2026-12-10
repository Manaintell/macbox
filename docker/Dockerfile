# syntax=docker/dockerfile:1.7
#
# macbox sandbox image: ONE Linux image with the whole macbox stack.
#
#   * macbox CLI / MCP server and macboxd (built from this workspace)
#   * Darling (macOS userland on Linux, pinned release debs, sha256-checked) with the pipe-safe
#     `darling` shim, a Darling prefix created at build time when the builder allows it, and
#     the macbox corecrypto fix applied to that prefix
#   * Xvfb, xdotool, ImageMagick (headless GUI, input, screenshots)
#   * the optional Darling runtime pieces (inspector, asset catalogs, AppKit theme, fonts) and
#     the Mac-style desktop (runtime/desktop), installed by scripts/install-runtime-extras.sh
#   * clang-18 / lld-18 (ld64.lld) and macbox's Apple-file-free Mach-O toolchain:
#     mac-cc, mac-bundle (runtime/scripts), the clean-room headers (runtime/sdk) and the
#     GUI helpers (runtime/gui)
#   * xtool (iOS builds from SwiftPM, Swift 6.4), rcodesign, Rust with the Apple targets
#   * Node.js and the shared libraries Electron needs (WITH_ELECTRON=1, the default)
#
# It is deliberately SINGLE-STAGE so that the same file builds with Docker/BuildKit and with
# E2B's remote builder (Template().fromDockerfile() accepts one FROM, no COPY --from, ignores
# RUN --mount and does not expand ARGs in FROM). Every RUN therefore cleans up after itself.
#
# Build it from the REPOSITORY ROOT (the context must contain Cargo.toml, crates/, runtime/):
#
#   docker buildx build -f docker/Dockerfile --platform linux/amd64 -t macbox-sandbox .
#
# BuildKit reads docker/Dockerfile.dockerignore (next to this file) for the context excludes.
#
# ARCHITECTURES
#   linux/amd64  the full stack. Darling only exists for x86_64 (its release ships amd64 debs).
#   linux/arm64  builds (release.yml builds it natively) WITHOUT Darling: /etc/macbox-darling
#                says `darling=unavailable`, and mac-cc output cannot be run there. Everything
#                else (macbox, xtool, rcodesign, Node, Xvfb) is present.
#
# RUNNING DARLING IN DOCKER
#   Darling mounts an overlay and creates namespaces through its setuid launcher, so the
#   container needs `--privileged` (not verified by the macbox authors under plain Docker;
#   verified in E2B Firecracker VMs, see templates/e2b/README.md). A plain `docker build` RUN
#   usually lacks those privileges, so the prefix is created at build time only when possible
#   (DARLING_PREINIT, docker/darling-preinit.sh); otherwise the shim creates it on first use.
#
# APPLE SOFTWARE POLICY
#   * This Dockerfile never downloads Xcode, IPSWs or Apple SDKs, and the image contains none.
#     Darling is an independent open-source reimplementation (GPL-3.0); mac-cc links against
#     Darling's libraries and macbox's own headers. It is safe to push publicly.
#   * The xtool darwin SDK, the vphone VM bundle and Xcode.xip are mounted at RUN time (see
#     docker/README.md). Private images with Apple's SDK baked in are built ON TOP of this image
#     with docker/Dockerfile.private (xtool SDK) or docker/Dockerfile.osxcross (osxcross).
#
# Pins (override with --build-arg; all keep their names from earlier versions of this file):
#   base image         swift:6.4.2-noble (Ubuntu 24.04). Literal on purpose (E2B does not expand
#                      ARGs in FROM). xtool needs Swift >= 6.4 on PATH.
#   DARLING_ZIP_URL / DARLING_ZIP_SHA256 / DARLING_DEB_VERSION
#                      upstream darlinghq/darling release v0.1.20260608. The zip unpacks to
#                      debs_20260609/ with packages versioned 0.1.20260609~noble; the build
#                      checks the zip hash and the installed darling-core version.
#   DARLING_PREINIT    auto (default) | 1 | 0, see docker/darling-preinit.sh.
#   XTOOL_RELEASE      GitHub release tag of xtool's AppImage, or "latest" (unverified, warns).
#                      A pinned tag REQUIRES XTOOL_SHA256, XTOOL_TOOLSET_SHA256, XTOOL_OAM_SHA256.
#   XTOOL_DARWIN_TOOLS_VERSION / XTOOL_OAM_VERSION
#                      MUST match the versions compiled into the chosen xtool
#                      (Sources/XToolSupport/SDKBuilder.swift). Change them with XTOOL_RELEASE.
#   REQUIRE_PINNED     0 (default) or 1 (release.yml): fail unless XTOOL_RELEASE is a tag with its
#                      three SHA256s, NODE_VERSION is set and RUST_TOOLCHAIN names a version.
#   RUSTUP_VERSION / RUSTUP_INIT_SHA256_X86_64 / RUSTUP_INIT_SHA256_AARCH64
#                      rustup-init, checked before it runs.
#   RUST_TOOLCHAIN     stable (default) or an exact version.
#   APPLE_CODESIGN_VERSION / APPLE_CODESIGN_SHA256_X86_64 / APPLE_CODESIGN_SHA256_AARCH64
#                      rcodesign, the upstream prebuilt musl binary (indygreg/apple-platform-rs
#                      release apple-codesign/0.29.0), checked against these hashes (equal to the
#                      release's own .sha256 files).
#   OSXCROSS_COMMIT    tpoechtrager/osxcross source shipped at /opt/osxcross-src (no Apple files;
#                      the toolchain itself is only built by docker/Dockerfile.osxcross).
#   NODE_MAJOR / NODE_VERSION
#                      Node.js line (24) or exact release; checked against SHASUMS256.txt.
#   WITH_ELECTRON      1 (default): Electron/Chromium shared libraries. 0: smaller image.
#   WITH_VPHONE        0 (default). 1 adds the vphone-linux QEMU build dependencies.
#   INSTALL_USBMUXD    0 (default). 1 adds usbmuxd + libimobiledevice-utils.
#
# Runtime contract:
#   ENTRYPOINT  tini -> /usr/local/bin/macbox-entrypoint: capability report (image features,
#               Darling status, `macbox doctor`) on STDERR, then `exec "$@"`. stdout stays clean
#               for `macbox mcp`. MACBOX_ENTRYPOINT_QUIET=1 skips the report,
#               MACBOX_START_XVFB=1 starts the display on $DISPLAY (:99; the Mac-style desktop,
#               or bare Xvfb with MACBOX_DESKTOP=bare; MIT-SHM off for Darling),
#               MACBOX_BOOT_DARLING=1 boots the Darling container before the command.
#   HEALTHCHECK /usr/local/bin/macbox-healthcheck (docker/healthcheck.sh).
#   USER        macbox (uid 1000, passwordless sudo), WORKDIR /workspace.

FROM swift:6.4.2-noble

ARG RUST_TOOLCHAIN=stable
ARG XTOOL_RELEASE=latest
ARG XTOOL_SHA256=
ARG XTOOL_DARWIN_TOOLS_VERSION=1.1.0
ARG XTOOL_OAM_VERSION=1.4.1
ARG XTOOL_TOOLSET_SHA256=
ARG XTOOL_OAM_SHA256=
ARG REQUIRE_PINNED=0
ARG RUSTUP_VERSION=1.28.2
ARG RUSTUP_INIT_SHA256_X86_64=20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c
ARG RUSTUP_INIT_SHA256_AARCH64=e3853c5a252fca15252d07cb23a1bdd9377a8c6f3efa01531109281ae47f841c
ARG OSXCROSS_COMMIT=b33c43447090a204d16faa54b0cbeccd063b8c5c
ARG APPLE_CODESIGN_VERSION=0.29.0
ARG APPLE_CODESIGN_SHA256_X86_64=dbe85cedd8ee4217b64e9a0e4c2aef92ab8bcaaa41f20bde99781ff02e600002
ARG APPLE_CODESIGN_SHA256_AARCH64=4af92c87ddf52f5f2d1258a3b4e56c7dcb8f1b2468df744976c5f139e031961f
ARG DARLING_ZIP_URL=https://github.com/darlinghq/darling/releases/download/v0.1.20260608/debs_20260608.zip
ARG DARLING_ZIP_SHA256=27469ef3932da2e91dd7fb34b70e3628a3e54b7af9fb5480051f44af35eca1fd
ARG DARLING_DEB_VERSION=0.1.20260609~noble
ARG DARLING_PREINIT=auto
ARG INSTALL_USBMUXD=0
ARG NODE_MAJOR=24
ARG NODE_VERSION=
ARG WITH_ELECTRON=1
ARG WITH_VPHONE=0

LABEL org.opencontainers.image.title="macbox-sandbox" \
      org.opencontainers.image.description="Linux sandbox with the whole macbox stack: macbox CLI/MCP, Darling, Xvfb, clang/lld with mac-cc, xtool, rcodesign, Node. Contains no Apple software." \
      org.opencontainers.image.licenses="MIT OR Apache-2.0" \
      org.opencontainers.image.documentation="docs/INSTALL.md"

ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    OSXCROSS_ROOT=/opt/osxcross \
    XTL_TOOLSET_TARBALL=/opt/xtool/tarballs/toolset.tar.gz \
    XTL_OAM_TARBALL=/opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz \
    APPIMAGE_EXTRACT_AND_RUN=1 \
    DARLING_BOOT_USER=macbox \
    MACBOX_DESKTOP=mac \
    PATH=/usr/local/cargo/bin:/opt/node/bin:/opt/osxcross/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/lib/llvm-18/bin

# ---------------------------------------------------------------------------------------------
# OS packages. The swift image ships its own clang/lld in /usr/bin; the VERSIONED LLVM 18
# packages only add *-18 links to /usr/bin, so they never replace Swift's clang. mac-cc asks for
# clang-18 by name, and ld64.lld (only in /usr/lib/llvm-18/bin on noble) is linked into
# /usr/local/bin below. Optional groups ($pkgs is word-split on purpose):
#  * Electron (WITH_ELECTRON=1): NSS, GTK 3, ATK, CUPS, ALSA, GBM/DRM, X11 extensions.
#  * vphone-linux build deps (WITH_VPHONE=1), see docker/README.md.
# ---------------------------------------------------------------------------------------------
# hadolint ignore=DL3008,SC2086
RUN set -eu; \
    pkgs="ca-certificates curl git file jq less sudo tini build-essential procps util-linux \
      zip unzip xz-utils bzip2 gzip cpio patch make cmake python3 \
      pkg-config libssl-dev libxml2-dev zlib1g-dev liblzma-dev libbz2-dev uuid-dev \
      clang-18 llvm-18 lld-18 qemu-utils socat openssh-client \
      xvfb xauth x11-utils x11-xserver-utils xdotool imagemagick fontconfig \
      xfwm4 picom hsetroot dbus-x11 python3-gi python3-gi-cairo gir1.2-gtk-3.0 python3-xlib librsvg2-common"; \
    if [ "${INSTALL_USBMUXD}" = "1" ]; then pkgs="$pkgs usbmuxd libimobiledevice-utils"; fi; \
    if [ "${WITH_ELECTRON}" = "1" ]; then \
      pkgs="$pkgs dbus fonts-liberation fonts-noto-color-emoji \
        libnss3 libnspr4 libatk1.0-0t64 libatk-bridge2.0-0t64 libcups2t64 libdrm2 libgbm1 \
        libgtk-3-0t64 libasound2t64 libxss1 libxkbcommon0 libxcomposite1 libxdamage1 \
        libxrandr2 libxfixes3 libxtst6 libxshmfence1 libx11-xcb1 libpango-1.0-0 libcairo2 \
        libnotify4 libsecret-1-0 libdbus-1-3 libglib2.0-0t64 libgl1 libegl1"; \
    fi; \
    if [ "${WITH_VPHONE}" = "1" ]; then \
      pkgs="$pkgs gcc g++ clang lld binutils ninja-build meson \
        python3-pil python3-setuptools rsync zstd \
        libglib2.0-dev libpixman-1-dev liblzfse-dev libslirp-dev libssh-dev \
        libzstd-dev nettle-dev libgnutls28-dev libgtk-3-dev libsdl2-dev \
        libx11-dev libxss-dev libxkbcommon-dev libwayland-dev wayland-protocols \
        libvulkan-dev mesa-vulkan-drivers vulkan-tools gdb hwdata \
        fuse3 7zip bc flex bison libelf-dev binutils-gold gnupg2 libpython3-dev \
        libncurses-dev libz3-dev libedit-dev libsqlite3-dev \
        libusb-1.0-0-dev libplist-dev libcurl4-openssl-dev libusbmuxd-dev libarchive-dev"; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends $pkgs; \
    rm -rf /var/lib/apt/lists/*; \
    ln -sf /usr/lib/llvm-18/bin/ld64.lld /usr/local/bin/ld64.lld; \
    ld64.lld --version; clang-18 --version | head -n 1; \
    printf 'WITH_ELECTRON=%s\nWITH_VPHONE=%s\nINSTALL_USBMUXD=%s\n' \
      "${WITH_ELECTRON}" "${WITH_VPHONE}" "${INSTALL_USBMUXD}" > /etc/macbox-image-features

# ---------------------------------------------------------------------------------------------
# Rust (rustup-init pinned and checksum-verified) with the Apple targets used by the CargoMacos
# build path. System-wide and world-writable so the non-root user can use and update it.
# ---------------------------------------------------------------------------------------------
RUN set -eu; \
    case "${RUST_TOOLCHAIN}" in \
      ""|stable|beta|nightly) \
        if [ "${REQUIRE_PINNED}" = "1" ]; then echo "error: REQUIRE_PINNED=1 needs RUST_TOOLCHAIN pinned to a version (got '${RUST_TOOLCHAIN}')" >&2; exit 1; fi ;; \
    esac; \
    case "$(uname -m)" in \
      x86_64) triple=x86_64-unknown-linux-gnu; sum="${RUSTUP_INIT_SHA256_X86_64}" ;; \
      aarch64) triple=aarch64-unknown-linux-gnu; sum="${RUSTUP_INIT_SHA256_AARCH64}" ;; \
      *) echo "error: unsupported architecture $(uname -m) for rustup" >&2; exit 1 ;; \
    esac; \
    curl --proto '=https' --tlsv1.2 -fsSL \
      "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/${triple}/rustup-init" -o /tmp/rustup-init; \
    echo "${sum}  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain "${RUST_TOOLCHAIN:-stable}"; \
    rm /tmp/rustup-init; \
    rustup target add aarch64-apple-darwin x86_64-apple-darwin; \
    rustup component add clippy rustfmt; \
    chmod -R a+rwX "${RUSTUP_HOME}" "${CARGO_HOME}"; \
    rustc --version && cargo --version

# ---------------------------------------------------------------------------------------------
# rcodesign: upstream prebuilt static (musl) binary, checksum-verified.
# ---------------------------------------------------------------------------------------------
RUN set -eu; \
    case "$(uname -m)" in \
      x86_64) triple=x86_64-unknown-linux-musl; sum="${APPLE_CODESIGN_SHA256_X86_64}" ;; \
      aarch64) triple=aarch64-unknown-linux-musl; sum="${APPLE_CODESIGN_SHA256_AARCH64}" ;; \
      *) echo "error: unsupported architecture $(uname -m) for rcodesign" >&2; exit 1 ;; \
    esac; \
    name="apple-codesign-${APPLE_CODESIGN_VERSION}-${triple}"; \
    curl -fsSL -o /tmp/rcodesign.tar.gz \
      "https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F${APPLE_CODESIGN_VERSION}/${name}.tar.gz"; \
    echo "${sum}  /tmp/rcodesign.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/rcodesign.tar.gz -C /tmp; \
    install -m 0755 "/tmp/${name}/rcodesign" /usr/local/bin/rcodesign; \
    rm -rf /tmp/rcodesign.tar.gz "/tmp/${name}"; \
    rcodesign --version

# ---------------------------------------------------------------------------------------------
# xtool: official AppImage, extracted (no FUSE in containers), plus the two open-source tarballs
# `xtool sdk install/build` would otherwise fetch, so SDK installs work without egress.
# ---------------------------------------------------------------------------------------------
RUN set -eu; \
    arch="$(uname -m)"; \
    if [ "${REQUIRE_PINNED}" = "1" ] && [ "${XTOOL_RELEASE}" = "latest" ]; then \
      echo "error: REQUIRE_PINNED=1: set XTOOL_RELEASE to a tag (with XTOOL_SHA256, XTOOL_TOOLSET_SHA256, XTOOL_OAM_SHA256); 'latest' is unverified" >&2; \
      exit 1; \
    fi; \
    if [ "${XTOOL_RELEASE}" = "latest" ]; then \
      echo "WARNING: XTOOL_RELEASE=latest is unpinned and unverified" >&2; \
      url="https://github.com/xtool-org/xtool/releases/latest/download/xtool-${arch}.AppImage"; \
    else \
      for v in XTOOL_SHA256 XTOOL_TOOLSET_SHA256 XTOOL_OAM_SHA256; do \
        eval "val=\${$v}"; \
        if [ -z "$val" ]; then echo "error: XTOOL_RELEASE=${XTOOL_RELEASE} is pinned, so $v is required" >&2; exit 1; fi; \
      done; \
      url="https://github.com/xtool-org/xtool/releases/download/${XTOOL_RELEASE}/xtool-${arch}.AppImage"; \
    fi; \
    mkdir -p /tmp/xtool /opt/xtool/tarballs; \
    cd /tmp/xtool; \
    curl -fsSL "$url" -o xtool.AppImage; \
    if [ -n "${XTOOL_SHA256}" ]; then echo "${XTOOL_SHA256}  xtool.AppImage" | sha256sum -c -; fi; \
    chmod +x xtool.AppImage; \
    ./xtool.AppImage --appimage-extract >/dev/null; \
    rm -rf /usr/local/xtool; \
    mv squashfs-root /usr/local/xtool; \
    chmod -R a+rX /usr/local/xtool; \
    ln -sf /usr/local/xtool/AppRun /usr/local/bin/xtool; \
    curl -fsSL "https://github.com/xtool-org/darwin-tools-linux-llvm/releases/download/v${XTOOL_DARWIN_TOOLS_VERSION}/toolset-${arch}.tar.gz" \
         -o /opt/xtool/tarballs/toolset.tar.gz; \
    curl -fsSL "https://github.com/xtool-org/OpenAppleMacros/releases/download/v${XTOOL_OAM_VERSION}/OpenAppleMacrosServer-${arch}.tar.gz" \
         -o /opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz; \
    if [ -n "${XTOOL_TOOLSET_SHA256}" ]; then echo "${XTOOL_TOOLSET_SHA256}  /opt/xtool/tarballs/toolset.tar.gz" | sha256sum -c -; fi; \
    if [ -n "${XTOOL_OAM_SHA256}" ]; then echo "${XTOOL_OAM_SHA256}  /opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz" | sha256sum -c -; fi; \
    cd /; \
    rm -rf /tmp/xtool

# ---------------------------------------------------------------------------------------------
# Node.js (official tarball, verified against the release's SHASUMS256.txt).
# ---------------------------------------------------------------------------------------------
RUN set -eu; \
    if [ "${REQUIRE_PINNED}" = "1" ] && [ -z "${NODE_VERSION}" ]; then \
      echo "error: REQUIRE_PINNED=1 needs NODE_VERSION (e.g. 24.11.1); latest-v${NODE_MAJOR}.x moves" >&2; exit 1; \
    fi; \
    case "$(uname -m)" in \
      x86_64) narch=x64 ;; \
      aarch64) narch=arm64 ;; \
      *) echo "error: unsupported architecture $(uname -m) for Node.js" >&2; exit 1 ;; \
    esac; \
    if [ -n "${NODE_VERSION}" ]; then dir="v${NODE_VERSION}"; else dir="latest-v${NODE_MAJOR}.x"; fi; \
    base_url="https://nodejs.org/dist/${dir}"; \
    mkdir -p /tmp/node /opt/node; \
    curl -fsSL -o /tmp/node/SHASUMS256.txt "${base_url}/SHASUMS256.txt"; \
    file="$(awk -v a="linux-${narch}.tar.xz" '$2 ~ ("^node-v[0-9.]+-" a "$") { print $2 }' /tmp/node/SHASUMS256.txt)"; \
    if [ -z "$file" ]; then echo "error: no linux-${narch} tarball listed in ${base_url}/SHASUMS256.txt" >&2; exit 1; fi; \
    curl -fsSL -o "/tmp/node/${file}" "${base_url}/${file}"; \
    sum="$(awk -v f="${file}" '$2 == f { print $1 }' /tmp/node/SHASUMS256.txt)"; \
    echo "${sum}  /tmp/node/${file}" | sha256sum -c -; \
    tar -xJf "/tmp/node/${file}" -C /opt/node --strip-components=1 --no-same-owner; \
    /opt/node/bin/node --version; \
    rm -rf /tmp/node

# ---------------------------------------------------------------------------------------------
# osxcross source, pinned (no Apple content), so scripts/extract-sdk.sh can package an SDK inside
# a running sandbox. The toolchain is NOT built here (docker/Dockerfile.osxcross builds it in a
# private image); /opt/osxcross/NOT_BUILT says so.
# ---------------------------------------------------------------------------------------------
RUN set -eu; \
    rm -rf /opt/osxcross-src; \
    git init -q /opt/osxcross-src; \
    git -C /opt/osxcross-src remote add origin https://github.com/tpoechtrager/osxcross.git; \
    git -C /opt/osxcross-src fetch -q --depth 1 origin "${OSXCROSS_COMMIT}"; \
    git -C /opt/osxcross-src checkout -q FETCH_HEAD; \
    rm -rf /opt/osxcross-src/.git; \
    mkdir -p /opt/osxcross; \
    printf 'osxcross was not built: the public image never contains a macOS SDK.\nSee docker/Dockerfile.osxcross and scripts/extract-sdk.sh.\n' > /opt/osxcross/NOT_BUILT

# ---------------------------------------------------------------------------------------------
# Darling, installed system-wide from upstream's release debs (x86_64 only). The zip hash and the
# installed version are checked; any failure fails the build. -dev / dbgsym packages are skipped.
# ---------------------------------------------------------------------------------------------
# hadolint ignore=DL3008
RUN set -eu; \
    if [ "$(uname -m)" != x86_64 ]; then \
      echo "Darling has no $(uname -m) release; skipping it."; \
      printf 'darling=unavailable (%s)\n' "$(uname -m)" > /etc/macbox-darling; \
      exit 0; \
    fi; \
    mkdir -p /tmp/darling-debs; \
    curl -fsSL --retry 3 -o /tmp/darling-debs/debs.zip "${DARLING_ZIP_URL}"; \
    echo "${DARLING_ZIP_SHA256}  /tmp/darling-debs/debs.zip" | sha256sum -c -; \
    unzip -q /tmp/darling-debs/debs.zip -d /tmp/darling-debs/x; \
    find /tmp/darling-debs/x -name '*.deb' | grep -v -E 'dbgsym|-dev_' | sort > /tmp/darling-debs/list; \
    test -s /tmp/darling-debs/list; \
    apt-get update; \
    xargs apt-get install -y --no-install-recommends < /tmp/darling-debs/list; \
    test "$(dpkg-query -W -f='${Version}' darling-core)" = "${DARLING_DEB_VERSION}"; \
    test -u /usr/bin/darling; \
    rm -rf /tmp/darling-debs /var/lib/apt/lists/*; \
    printf 'darling=%s\n' "${DARLING_DEB_VERSION}" > /etc/macbox-darling

# ---------------------------------------------------------------------------------------------
# macbox and macboxd, built from this workspace (selected by BIN name). The target dir and the
# cargo registry are removed in the same step so they never land in a layer.
# ---------------------------------------------------------------------------------------------
COPY Cargo.toml /var/tmp/macbox-src/Cargo.toml
COPY Cargo.lock /var/tmp/macbox-src/Cargo.lock
COPY crates /var/tmp/macbox-src/crates
COPY runtime/assets/car-extract /var/tmp/macbox-src/runtime/assets/car-extract
RUN set -eu; \
    cd /var/tmp/macbox-src; \
    CARGO_TARGET_DIR=/var/tmp/macbox-target cargo build --release --locked --bin macbox --bin macboxd; \
    install -m 0755 /var/tmp/macbox-target/release/macbox /usr/local/bin/macbox; \
    install -m 0755 /var/tmp/macbox-target/release/macboxd /usr/local/bin/macboxd; \
    CARGO_TARGET_DIR=/var/tmp/macbox-target cargo build --release --locked \
      --manifest-path runtime/assets/car-extract/Cargo.toml; \
    install -D -m 0755 /var/tmp/macbox-target/release/car-extract /usr/local/share/macbox/bin/car-extract; \
    cd /; \
    rm -rf /var/tmp/macbox-src /var/tmp/macbox-target "${CARGO_HOME}/registry" "${CARGO_HOME}/git"; \
    macbox --version

# ---------------------------------------------------------------------------------------------
# Scripts: entrypoint/healthcheck, the pipe-safe Darling shim and boot script (shared with
# templates/e2b-darling), macbox's Mach-O toolchain (runtime/scripts + runtime/sdk), the GUI
# helpers (runtime/gui) and the examples.
# ---------------------------------------------------------------------------------------------
COPY --chmod=0755 docker/entrypoint.sh /usr/local/bin/macbox-entrypoint
COPY --chmod=0755 docker/healthcheck.sh /usr/local/bin/macbox-healthcheck
COPY --chmod=0755 docker/darling-preinit.sh /usr/local/share/macbox/docker/darling-preinit.sh
COPY --chmod=0755 templates/e2b-darling/files/darling /usr/local/bin/darling
COPY --chmod=0755 templates/e2b-darling/files/darling-boot /usr/local/bin/darling-boot
COPY --chmod=0755 docker/sandbox-boot.sh /usr/local/bin/macbox-sandbox-boot
COPY --chmod=0755 scripts/extract-sdk.sh /usr/local/share/macbox/scripts/extract-sdk.sh
COPY --chmod=0755 scripts/vphone-setup.sh /usr/local/share/macbox/scripts/vphone-setup.sh
COPY --chmod=0755 templates/probe-vphone.sh /usr/local/share/macbox/scripts/probe-vphone.sh
COPY runtime/scripts /usr/local/share/macbox/runtime/scripts
COPY runtime/sdk /usr/local/share/macbox/runtime/sdk
COPY runtime/gui /usr/local/share/macbox/runtime/gui
COPY examples /usr/local/share/macbox/examples

# ubuntu:24.04-based images ship a user `ubuntu` with uid 1000; replace it with `macbox`.
RUN set -eu; \
    for f in /usr/local/share/macbox/runtime/scripts/mac-cc /usr/local/share/macbox/runtime/scripts/mac-bundle \
             /usr/local/share/macbox/runtime/sdk/include/Foundation /usr/local/share/macbox/runtime/gui/run-gui-app.sh \
             /usr/local/share/macbox/runtime/gui/darling-fix-corecrypto.sh /usr/local/share/macbox/examples/darling-notes/NotesApp.m; do \
      test -e "$f" || { echo "error: $f missing from the image (COPY layout)" >&2; exit 1; }; \
    done; \
    chmod -R a+rX /usr/local/share/macbox; \
    chmod -R a+rwX "${RUSTUP_HOME}" "${CARGO_HOME}"; \
    # Swift's toolchain ships /usr/bin/ld64.lld without Mach-O support, and clang-18 (invoked as
    # /usr/bin/clang-18) finds that one first for -fuse-ld=lld. Point it at LLVM 18's lld.
    ln -sf /usr/lib/llvm-18/bin/ld64.lld /usr/bin/ld64.lld; \
    printf 'int main(void){return 0;}\n' > /tmp/ld.c; \
    clang-18 --target=x86_64-apple-macos11 -fuse-ld=lld -nostdlib -dynamiclib -o /tmp/ld.dylib /tmp/ld.c; \
    rm -f /tmp/ld.c /tmp/ld.dylib; \
    chmod 0755 /usr/local/share/macbox/runtime/scripts/* /usr/local/share/macbox/runtime/gui/*.sh; \
    ln -sf /usr/local/share/macbox/runtime/scripts/mac-cc /usr/local/bin/mac-cc; \
    ln -sf /usr/local/share/macbox/runtime/scripts/mac-bundle /usr/local/bin/mac-bundle; \
    ln -sf /usr/local/share/macbox/runtime/gui/run-gui-app.sh /usr/local/bin/macbox-run-gui-app; \
    ln -sf /usr/local/share/macbox/runtime/gui/gui-ctl.sh /usr/local/bin/macbox-gui-ctl; \
    ln -sf /usr/local/share/macbox/runtime/gui/darling-fix-corecrypto.sh /usr/local/bin/darling-fix-corecrypto; \
    ln -sf /usr/local/share/macbox/scripts/extract-sdk.sh /usr/local/bin/macbox-extract-sdk; \
    ln -sf /usr/local/share/macbox/scripts/vphone-setup.sh /usr/local/bin/macbox-vphone-setup; \
    ln -sf /usr/local/share/macbox/scripts/probe-vphone.sh /usr/local/bin/macbox-probe-vphone; \
    if id ubuntu >/dev/null 2>&1; then userdel -r ubuntu 2>/dev/null || userdel ubuntu; fi; \
    if ! id macbox >/dev/null 2>&1; then \
      if getent passwd 1000 >/dev/null; then useradd -m -s /bin/bash macbox; else useradd -m -s /bin/bash -u 1000 macbox; fi; \
    fi; \
    echo 'macbox ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/macbox; \
    chmod 0440 /etc/sudoers.d/macbox; \
    mkdir -p /opt/apple /var/lib/macbox/vphone /var/lib/macboxd /workspace /home/macbox/.swiftpm/swift-sdks; \
    chown -R macbox:macbox /var/lib/macbox /var/lib/macboxd /workspace /opt/osxcross-src /home/macbox; \
    printf '%s\n' \
      '# macbox image paths, for login shells (E2B and other providers run commands with bash -l).' \
      'export RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo OSXCROSS_ROOT=/opt/osxcross' \
      'export XTL_TOOLSET_TARBALL=/opt/xtool/tarballs/toolset.tar.gz XTL_OAM_TARBALL=/opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz' \
      'export APPIMAGE_EXTRACT_AND_RUN=1 DARLING_BOOT_USER=macbox' \
      'export MACBOX_DESKTOP=${MACBOX_DESKTOP:-mac}' \
      'case ":$PATH:" in *:/opt/node/bin:*) ;; *) PATH=/usr/local/cargo/bin:/opt/node/bin:/opt/osxcross/bin:/usr/local/bin:$PATH:/usr/lib/llvm-18/bin ;; esac' \
      'export PATH' > /etc/profile.d/macbox.sh

# ---------------------------------------------------------------------------------------------
# Optional Darling runtime pieces at the paths `macbox --backend darling` discovers
# (docs/DARLING.md): the inspector (UI tree + press/set-text), the asset-catalog shim, the AppKit
# theme + fixes bundle, compat2 (NSURLSession, view-based tables, Foundation fixes; its libcxxfs
# std::filesystem shim is Mac-built and not included), the fonts shim + open font substitutes (pinned SHA-256s, runtime/fonts)
# + the Inter mapping, register-app-fonts.sh, and the Mac-style desktop (runtime/desktop: xfwm4,
# picom, menu bar, dock; MACBOX_DESKTOP=bare turns it off). Built with mac-cc against Darling's
# own libraries; no Apple software. Sources are copied in a repo layout and removed afterwards.
# ---------------------------------------------------------------------------------------------
COPY --chmod=0755 scripts/install-runtime-extras.sh /var/tmp/macbox-extras/scripts/install-runtime-extras.sh
COPY runtime/inspector /var/tmp/macbox-extras/runtime/inspector
COPY runtime/assets/shim /var/tmp/macbox-extras/runtime/assets/shim
COPY runtime/fidelity/build-appkit-theme.sh /var/tmp/macbox-extras/runtime/fidelity/build-appkit-theme.sh
COPY runtime/fidelity/theme /var/tmp/macbox-extras/runtime/fidelity/theme
COPY runtime/compat2/build.sh /var/tmp/macbox-extras/runtime/compat2/build.sh
COPY runtime/compat2/src /var/tmp/macbox-extras/runtime/compat2/src
COPY runtime/compat2/include /var/tmp/macbox-extras/runtime/compat2/include
COPY runtime/compat2/libcxxfs/install.sh /var/tmp/macbox-extras/runtime/compat2/libcxxfs/install.sh
COPY runtime/fonts /var/tmp/macbox-extras/runtime/fonts
COPY runtime/uikit/fonts /var/tmp/macbox-extras/runtime/uikit/fonts
COPY runtime/desktop /var/tmp/macbox-extras/runtime/desktop
RUN set -eu; \
    x=/var/tmp/macbox-extras; \
    ln -s /usr/local/share/macbox/runtime/scripts "$x/runtime/scripts"; \
    ln -s /usr/local/share/macbox/runtime/sdk "$x/runtime/sdk"; \
    bash "$x/scripts/install-runtime-extras.sh" --repo "$x" --no-car-extract; \
    rm -rf "$x" /var/lib/apt/lists/*; \
    mkdir -p /opt/macbox; \
    ln -sfn /usr/local/share/macbox/runtime /opt/macbox/runtime; \
    s=/usr/local/share; \
    test -x "$s/macbox/bin/car-extract"; \
    test -x "$s/macbox/runtime/desktop/start-desktop.sh"; \
    test -s "$s/macbox-fonts/register-app-fonts.sh"; \
    test -s /etc/fonts/conf.d/20-macbox-apple-font-map.conf; \
    test -s /etc/fonts/conf.d/99-macbox-apple-system-font.conf; \
    test -d /usr/share/themes/WhiteSur-Light/xfwm4; \
    if grep -q '^darling=unavailable' /etc/macbox-darling; then :; else \
      for f in macbox/inspector/libmacbox_inspector.dylib macbox/assets/libmacbox_assets.dylib macbox/compat2/libMacboxCompat2.dylib \
               macbox/fidelity/MacboxTheme.backend/Contents/MacOS/MacboxTheme macbox-fonts/lib/libmacbox-fonts.dylib; do \
        file "$s/$f" | grep -q Mach-O || { echo "error: $s/$f missing or not Mach-O" >&2; exit 1; }; \
      done; \
    fi; \
    printf 'runtime-extras=inspector,assets,car-extract,theme,compat2,fonts,desktop\n' >> /etc/macbox-image-features

USER macbox
WORKDIR /workspace

# Darling prefix for `macbox`, created now when the builder allows it (see the header).
RUN /usr/local/share/macbox/docker/darling-preinit.sh

# Smoke test: every tool resolves and runs, and the public-image policy holds (no osxcross
# toolchain, no Apple-SDK marker).
RUN set -eu; \
    xtool --help >/dev/null; \
    rcodesign --version; \
    macbox --version; \
    macboxd --help >/dev/null; \
    swift --version; \
    node --version; npm --version; \
    mac-cc --print-config >/dev/null; \
    test -e /opt/osxcross/NOT_BUILT; \
    test ! -e /opt/osxcross/CONTAINS_APPLE_SDK; \
    test "$(command -v darling || true)" = /usr/local/bin/darling || grep -q '^darling=unavailable' /etc/macbox-darling; \
    printf 'int main(void) { return 0; }\n' > /tmp/smoke.c; \
    if grep -q '^darling=unavailable' /etc/macbox-darling; then :; else mac-cc -o /tmp/smoke /tmp/smoke.c && file /tmp/smoke | grep -q Mach-O; fi; \
    rm -f /tmp/smoke /tmp/smoke.c; \
    MACBOX_ENTRYPOINT_QUIET=1 macbox-entrypoint true

HEALTHCHECK --interval=30s --timeout=10s --start-period=20s --retries=3 \
  CMD ["/usr/local/bin/macbox-healthcheck"]

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/macbox-entrypoint"]
CMD ["bash"]
