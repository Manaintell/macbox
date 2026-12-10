# syntax=docker/dockerfile:1.7
#
# macbox sandbox template: a Linux image that can build iOS / macOS apps with xtool, osxcross and
# rcodesign, and drive devices through the `macbox` CLI / MCP server.
#
# Build it from the REPOSITORY ROOT (the context must contain Cargo.toml and crates/):
#
#   docker buildx build -f docker/Dockerfile -t macbox-sandbox .
#   docker buildx build -f docker/Dockerfile --platform linux/amd64,linux/arm64 -t <registry>/macbox-sandbox .
#
# BuildKit reads docker/Dockerfile.dockerignore (next to this file) for the context excludes.
#
# APPLE SOFTWARE POLICY
#   * This Dockerfile never downloads Xcode, IPSWs or Apple SDKs, and the default image contains
#     none. It is safe to push publicly.
#   * The xtool darwin SDK, the vphone VM bundle and Xcode.xip are mounted at RUN time (see
#     docker/README.md for the fixed mount points under /opt/apple and /var/lib/macbox).
#   * OPTIONAL: pass a packaged MacOSX SDK tarball to bake an osxcross toolchain into the image:
#
#       docker buildx build -f docker/Dockerfile --build-context sdk=/path/to/dir-with-tarball \
#         -t registry.internal/macbox-sandbox-private .
#
#     The directory must hold exactly one MacOSX<ver>.sdk.tar.{xz,gz,bz2} produced by
#     scripts/extract-sdk.sh (osxcross's tools/gen_sdk_package_pbzx.sh). The resulting image
#     CONTAINS APPLE'S SDK: keep it in a PRIVATE registry and never publish it.
#
# Pins (override with --build-arg):
#   SWIFT_IMAGE        Swift 6.4 on Ubuntu 24.04 (noble). xtool needs Swift >= 6.4 on PATH
#                      (docs/research/xtool.md "Linux host requirements"; xtool's own Dockerfile
#                      uses swift:6.4.2-jammy).
#   XTOOL_RELEASE      GitHub release tag of xtool's AppImage, or "latest". The official Linux
#                      install method is the AppImage (xtool Documentation/xtool.docc/
#                      Installation-Linux.md); we extract it like xtool's own Dockerfile does,
#                      because containers have no FUSE. Pin a tag + XTOOL_SHA256 for reproducible
#                      builds: a pinned tag REQUIRES XTOOL_SHA256 (and the two tarball SHAs below),
#                      or the build fails. (No tag was available in the researched checkout, commit
#                      27c3022, so the default stays "latest", which is unverified and prints a
#                      warning.)
#   XTOOL_DARWIN_TOOLS_VERSION / XTOOL_OAM_VERSION
#                      MUST match the darwinToolsVersion / oamVersion compiled into the chosen
#                      xtool (Sources/XToolSupport/SDKBuilder.swift:82-85). xtool installs whatever
#                      XTL_TOOLSET_TARBALL / XTL_OAM_TARBALL point at but stamps the SDK with its
#                      own built-in versions, so a mismatch silently yields a broken SDK. Change
#                      XTOOL_RELEASE, these two versions and all three SHA256 args together.
#   XTOOL_TOOLSET_SHA256 / XTOOL_OAM_SHA256
#                      sha256 of the two tarballs; verified when set, required with a pinned tag.
#                      All three SHAs are per architecture: pin one --platform per build.
#   OSXCROSS_COMMIT    tpoechtrager/osxcross (GPL-2.0) commit used by docs/research/osxcross.md.
#   APPLE_CODESIGN_VERSION  rcodesign crate version (MPL-2.0); 0.29.0 needs rustc >= 1.92.
#   NODE_MAJOR         Node.js major line for Linux Electron testing (Playwright, electron). The
#                      official nodejs.org tarball is downloaded and checked against the release's
#                      SHASUMS256.txt. Set NODE_VERSION (e.g. 24.11.1) to pin an exact release.
#   WITH_ELECTRON      1 (default): Xvfb + the shared libraries Electron/Chromium load on Linux, so
#                      `xvfb-run -a npx playwright test` works (docs/research/electron.md "headless
#                      Linux"). 0 drops them for a smaller build-only image.
#   WITH_VPHONE        0 (default). 1 adds the vphone-linux QEMU / reims-vgpu BUILD dependencies
#                      that Ubuntu 24.04 ships (vphone-linux setup/lib/packages.sh:27-37 minus
#                      libimobiledevice-glue-dev, libtatsu-dev and libimobiledevice 1.4, which
#                      noble lacks: SETUP.md:98-99) plus Mesa lavapipe. It does NOT build vphone
#                      and adds no Apple software; see docker/README.md "Running the iOS VM".
#
# Runtime contract (all images built from this file):
#   ENTRYPOINT  tini -> /usr/local/bin/macbox-entrypoint: prints a capability report (macbox
#               doctor + device checks) to STDERR, then `exec "$@"`. stdout stays clean for
#               `macbox mcp` (JSON-RPC). MACBOX_ENTRYPOINT_QUIET=1 skips the report,
#               MACBOX_START_XVFB=1 starts Xvfb on $DISPLAY (default :99) first.
#   HEALTHCHECK /usr/local/bin/macbox-healthcheck (see docker/healthcheck.sh).
#   USER        macbox (uid 1000), WORKDIR /workspace.

ARG SWIFT_IMAGE=swift:6.4.2-noble
ARG LLVM_VERSION=18
ARG RUST_TOOLCHAIN=stable
ARG XTOOL_RELEASE=latest
ARG XTOOL_SHA256=
ARG XTOOL_DARWIN_TOOLS_VERSION=1.1.0
ARG XTOOL_OAM_VERSION=1.4.1
ARG XTOOL_TOOLSET_SHA256=
ARG XTOOL_OAM_SHA256=
ARG OSXCROSS_COMMIT=b33c43447090a204d16faa54b0cbeccd063b8c5c
ARG APPLE_CODESIGN_VERSION=0.29.0
ARG INSTALL_USBMUXD=0
ARG NODE_MAJOR=24
ARG NODE_VERSION=
ARG WITH_ELECTRON=1
ARG WITH_VPHONE=0

# ---------------------------------------------------------------------------------------------
# base: Swift toolchain + OS packages shared by every stage.
#
# build-essential provides `cc` (gcc), which rustc uses as its default linker and which C build
# scripts (ring, ...) need; gcc does not shadow Swift's clang.
# The swift image ships its own clang/lld in /usr/bin. We therefore install the VERSIONED LLVM
# packages (clang-18, llvm-18, lld-18), which live in /usr/lib/llvm-18/bin and only add
# *-18 suffixed links to /usr/bin, so they never overwrite Swift's unversioned clang.
# osxcross' llvm flavour calls llvm-ar, llvm-nm, ld64.lld ... by unversioned name, so
# /usr/lib/llvm-18/bin is APPENDED to PATH (Swift's clang still wins for `clang`).
# ---------------------------------------------------------------------------------------------
FROM ${SWIFT_IMAGE} AS base
ARG LLVM_VERSION
ARG INSTALL_USBMUXD
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git file jq less sudo tini build-essential \
      zip unzip xz-utils bzip2 gzip cpio patch make cmake python3 \
      pkg-config libssl-dev libxml2-dev zlib1g-dev liblzma-dev libbz2-dev uuid-dev \
      clang-${LLVM_VERSION} llvm-${LLVM_VERSION} lld-${LLVM_VERSION} \
      qemu-utils socat openssh-client \
 && if [ "${INSTALL_USBMUXD}" = "1" ]; then \
      apt-get install -y --no-install-recommends usbmuxd libimobiledevice-utils; \
    fi \
 && rm -rf /var/lib/apt/lists/*
ENV PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/lib/llvm-${LLVM_VERSION}/bin

# ---------------------------------------------------------------------------------------------
# rust: rustup-managed toolchain (rcodesign 0.29 needs rustc >= 1.92, newer than noble's apt
# rustc) plus the Apple targets used by the CargoMacos build path.
# Installed system-wide and world-writable so the non-root `macbox` user can use and update it.
# ---------------------------------------------------------------------------------------------
FROM base AS rust
ARG RUST_TOOLCHAIN
ARG LLVM_VERSION
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/lib/llvm-${LLVM_VERSION}/bin
RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o /tmp/rustup-init.sh \
 && sh /tmp/rustup-init.sh -y --no-modify-path --profile minimal --default-toolchain "${RUST_TOOLCHAIN}" \
 && rm /tmp/rustup-init.sh \
 && rustup target add aarch64-apple-darwin x86_64-apple-darwin \
 && rustup component add clippy rustfmt \
 && chmod -R a+rwX "${RUSTUP_HOME}" "${CARGO_HOME}" \
 && rustc --version && cargo --version

# ---------------------------------------------------------------------------------------------
# rcodesign: `cargo install apple-codesign --locked` (the install command documented by
# apple-codesign/docs/apple_codesign_getting_started.rst). Default features include `notarize`.
# ---------------------------------------------------------------------------------------------
FROM rust AS rcodesign-build
ARG APPLE_CODESIGN_VERSION
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    cargo install apple-codesign --version "${APPLE_CODESIGN_VERSION}" --locked --root /out \
 && /out/bin/rcodesign --version

# ---------------------------------------------------------------------------------------------
# macbox: the workspace binaries, selected by BIN name so the owning package can move:
#   macbox   (crates/macbox-cli)    CLI + `macbox mcp`
#   macboxd  (crates/macbox-server) multi-session HTTP daemon
# ---------------------------------------------------------------------------------------------
FROM rust AS macbox-build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --locked --bin macbox --bin macboxd \
 && install -D -m 0755 target/release/macbox /out/bin/macbox \
 && install -D -m 0755 target/release/macboxd /out/bin/macboxd

# ---------------------------------------------------------------------------------------------
# xtool: official AppImage, extracted (no FUSE in containers). Mirrors the last stage of
# xtool's Dockerfile: `./xtool.AppImage --appimage-extract`, move squashfs-root to
# /usr/local/xtool, symlink AppRun as /usr/local/bin/xtool.
# Also pre-seeds the two open-source tarballs `xtool sdk install/build` would otherwise fetch
# from GitHub (Sources/XToolSupport/SDKBuilder.swift: installToolset / installMacros), so SDK
# installation works in sandboxes without egress (XTL_TOOLSET_TARBALL / XTL_OAM_TARBALL).
# ---------------------------------------------------------------------------------------------
FROM base AS xtool
ARG XTOOL_RELEASE
ARG XTOOL_SHA256
ARG XTOOL_DARWIN_TOOLS_VERSION
ARG XTOOL_OAM_VERSION
ARG XTOOL_TOOLSET_SHA256
ARG XTOOL_OAM_SHA256
WORKDIR /tmp/xtool
RUN set -eu; \
    arch="$(uname -m)"; \
    if [ "${XTOOL_RELEASE}" = "latest" ]; then \
      echo "WARNING: XTOOL_RELEASE=latest is unpinned and unverified; the toolset/OAM tarballs are" >&2; \
      echo "WARNING: pinned to ${XTOOL_DARWIN_TOOLS_VERSION}/${XTOOL_OAM_VERSION}, which a newer xtool may not expect." >&2; \
      url="https://github.com/xtool-org/xtool/releases/latest/download/xtool-${arch}.AppImage"; \
    else \
      for v in XTOOL_SHA256 XTOOL_TOOLSET_SHA256 XTOOL_OAM_SHA256; do \
        eval "val=\${$v}"; \
        if [ -z "$val" ]; then echo "error: XTOOL_RELEASE=${XTOOL_RELEASE} is pinned, so $v is required" >&2; exit 1; fi; \
      done; \
      url="https://github.com/xtool-org/xtool/releases/download/${XTOOL_RELEASE}/xtool-${arch}.AppImage"; \
    fi; \
    curl -fL "$url" -o xtool.AppImage; \
    if [ -n "${XTOOL_SHA256}" ]; then echo "${XTOOL_SHA256}  xtool.AppImage" | sha256sum -c -; fi; \
    chmod +x xtool.AppImage; \
    ./xtool.AppImage --appimage-extract >/dev/null; \
    mv squashfs-root /usr/local/xtool; \
    mkdir -p /opt/xtool/tarballs; \
    curl -fL "https://github.com/xtool-org/darwin-tools-linux-llvm/releases/download/v${XTOOL_DARWIN_TOOLS_VERSION}/toolset-${arch}.tar.gz" \
         -o /opt/xtool/tarballs/toolset.tar.gz; \
    curl -fL "https://github.com/xtool-org/OpenAppleMacros/releases/download/v${XTOOL_OAM_VERSION}/OpenAppleMacrosServer-${arch}.tar.gz" \
         -o /opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz; \
    if [ -n "${XTOOL_TOOLSET_SHA256}" ]; then echo "${XTOOL_TOOLSET_SHA256}  /opt/xtool/tarballs/toolset.tar.gz" | sha256sum -c -; fi; \
    if [ -n "${XTOOL_OAM_SHA256}" ]; then echo "${XTOOL_OAM_SHA256}  /opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz" | sha256sum -c -; fi; \
    rm -rf /tmp/xtool

# ---------------------------------------------------------------------------------------------
# Node.js (official binary tarball, verified against the release's SHASUMS256.txt). Used for
# Linux Electron testing (Playwright `_electron.launch`, electron-builder --linux).
# ---------------------------------------------------------------------------------------------
FROM base AS node
ARG NODE_MAJOR
ARG NODE_VERSION
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
WORKDIR /tmp/node
RUN set -eu; \
    case "$(uname -m)" in \
      x86_64) narch=x64 ;; \
      aarch64) narch=arm64 ;; \
      *) echo "error: unsupported architecture $(uname -m) for Node.js" >&2; exit 1 ;; \
    esac; \
    if [ -n "${NODE_VERSION}" ]; then dir="v${NODE_VERSION}"; else dir="latest-v${NODE_MAJOR}.x"; fi; \
    base_url="https://nodejs.org/dist/${dir}"; \
    curl -fsSLO "${base_url}/SHASUMS256.txt"; \
    file="$(awk -v a="linux-${narch}.tar.xz" '$2 ~ ("^node-v[0-9.]+-" a "$") { print $2 }' SHASUMS256.txt)"; \
    if [ -z "$file" ]; then echo "error: no linux-${narch} tarball listed in ${base_url}/SHASUMS256.txt" >&2; exit 1; fi; \
    curl -fsSLO "${base_url}/${file}"; \
    grep " ${file}\$" SHASUMS256.txt | sha256sum -c -; \
    mkdir -p /opt/node; \
    tar -xJf "${file}" -C /opt/node --strip-components=1 --no-same-owner; \
    /opt/node/bin/node --version; \
    rm -rf /tmp/node

# ---------------------------------------------------------------------------------------------
# osxcross source, pinned. Always shipped (no Apple content) so scripts/extract-sdk.sh can run
# tools/gen_sdk_package_pbzx.sh inside a running sandbox.
# ---------------------------------------------------------------------------------------------
FROM base AS osxcross-src
ARG OSXCROSS_COMMIT
RUN git init -q /opt/osxcross-src \
 && git -C /opt/osxcross-src remote add origin https://github.com/tpoechtrager/osxcross.git \
 && git -C /opt/osxcross-src fetch -q --depth 1 origin "${OSXCROSS_COMMIT}" \
 && git -C /opt/osxcross-src checkout -q FETCH_HEAD \
 && rm -rf /opt/osxcross-src/.git

# Empty by default. Override with `--build-context sdk=<dir containing MacOSX*.sdk.tar.xz>`.
FROM scratch AS sdk

# ---------------------------------------------------------------------------------------------
# osxcross toolchain (OPTIONAL). Only builds when the `sdk` context holds a MacOSX SDK tarball;
# otherwise it leaves an empty /opt/osxcross with a NOT_BUILT marker and the image stays
# Apple-free. Unattended llvm flavour (fewest deps; docs/research/osxcross.md recommendation 2):
#   UNATTENDED=1 BUILD_FLAVOR=llvm TARGET_DIR=/opt/osxcross ENABLE_ARCHS="arm64 x86_64" ./build.sh
# TARGET_DIR matches macbox's SdkConfig default (osxcross_root = /opt/osxcross). The tree is
# built in place at its final path because osxcross records absolute paths.
# ---------------------------------------------------------------------------------------------
FROM osxcross-src AS osxcross-build
ARG LLVM_VERSION
RUN --mount=type=bind,from=sdk,target=/sdk-in \
    set -eu; \
    mkdir -p /opt/osxcross; \
    set -- /sdk-in/MacOSX*.sdk.tar.xz /sdk-in/MacOSX*.sdk.tar.gz /sdk-in/MacOSX*.sdk.tar.bz2; \
    found=""; \
    for f in "$@"; do if [ -f "$f" ]; then found="$found $f"; fi; done; \
    if [ -z "$found" ]; then \
      echo "No MacOSX SDK tarball supplied: skipping the osxcross build (image stays Apple-free)."; \
      printf 'osxcross was not built: no SDK tarball was supplied at image build time.\nSee docker/README.md and scripts/extract-sdk.sh.\n' > /opt/osxcross/NOT_BUILT; \
      exit 0; \
    fi; \
    set -- $found; \
    if [ "$#" -ne 1 ]; then echo "error: expected exactly one MacOSX SDK tarball, found: $found" >&2; exit 1; fi; \
    cp "$1" /opt/osxcross-src/tarballs/; \
    cd /opt/osxcross-src; \
    CC=clang-${LLVM_VERSION} CXX=clang++-${LLVM_VERSION} \
    UNATTENDED=1 BUILD_FLAVOR=llvm ENABLE_REPLACEMENT_LIPO=1 \
    TARGET_DIR=/opt/osxcross ENABLE_ARCHS="arm64 x86_64" DEFAULT_DEPLOYMENT_TARGET=11.0 \
      ./build.sh; \
    rm -f /opt/osxcross-src/tarballs/MacOSX*; \
    rm -rf /opt/osxcross-src/build; \
    echo "APPLE SDK INSIDE: do not publish this image." > /opt/osxcross/CONTAINS_APPLE_SDK

# ---------------------------------------------------------------------------------------------
# Final sandbox image.
# ---------------------------------------------------------------------------------------------
FROM rust AS macbox
ARG LLVM_VERSION
ARG WITH_ELECTRON
ARG WITH_VPHONE
LABEL org.opencontainers.image.title="macbox-sandbox" \
      org.opencontainers.image.description="Linux sandbox for building iOS/macOS apps (xtool, osxcross, rcodesign) and driving them with macbox. Contains no Apple software unless built with a private SDK context." \
      org.opencontainers.image.licenses="MIT OR Apache-2.0" \
      org.opencontainers.image.documentation="docs/DEPLOY.md"

# Optional runtime / build packages ($pkgs is word-split on purpose).
#  * Electron on Linux (WITH_ELECTRON=1): Xvfb + xauth for `xvfb-run`, and the shared libraries
#    Chromium links (NSS, GTK 3, ATK, CUPS, ALSA, GBM/DRM, X11 extensions). Ubuntu 24.04 renamed
#    several of them for the 64-bit time_t transition (libasound2t64, libgtk-3-0t64, ...).
#  * vphone-linux build deps (WITH_VPHONE=1): see the header. Kernel headers and usbip are host
#    concerns (a container cannot load vhost_vsock) and are left out.
# hadolint ignore=DL3008,SC2086
RUN set -eu; \
    pkgs=""; \
    if [ "${WITH_ELECTRON}" = "1" ]; then \
      pkgs="$pkgs xvfb xauth dbus dbus-x11 fonts-liberation fonts-noto-color-emoji \
        libnss3 libnspr4 libatk1.0-0t64 libatk-bridge2.0-0t64 libcups2t64 libdrm2 libgbm1 \
        libgtk-3-0t64 libasound2t64 libxss1 libxkbcommon0 libxcomposite1 libxdamage1 \
        libxrandr2 libxfixes3 libxtst6 libxshmfence1 libx11-xcb1 libpango-1.0-0 libcairo2 \
        libnotify4 libsecret-1-0 libdbus-1-3 libglib2.0-0t64 libgl1 libegl1"; \
    fi; \
    if [ "${WITH_VPHONE}" = "1" ]; then \
      pkgs="$pkgs gcc g++ clang lld binutils make cmake ninja-build meson python3 \
        python3-pil python3-setuptools pkg-config rsync unzip curl zstd \
        libglib2.0-dev libpixman-1-dev liblzfse-dev libslirp-dev libssh-dev \
        libzstd-dev nettle-dev libgnutls28-dev libgtk-3-dev libsdl2-dev \
        libbz2-dev libx11-dev libxss-dev libxkbcommon-dev libwayland-dev wayland-protocols \
        libvulkan-dev mesa-vulkan-drivers vulkan-tools socat gdb hwdata \
        fuse3 7zip bc flex bison libelf-dev binutils-gold zip gnupg2 libpython3-dev \
        libxml2-dev libncurses-dev libz3-dev libedit-dev libsqlite3-dev \
        libusb-1.0-0-dev libplist-dev libssl-dev libcurl4-openssl-dev libusbmuxd-dev \
        libarchive-dev"; \
    fi; \
    if [ -n "$pkgs" ]; then \
      apt-get update; \
      apt-get install -y --no-install-recommends $pkgs; \
      rm -rf /var/lib/apt/lists/*; \
    fi; \
    printf 'WITH_ELECTRON=%s\nWITH_VPHONE=%s\n' "${WITH_ELECTRON}" "${WITH_VPHONE}" > /etc/macbox-image-features

COPY --from=xtool /usr/local/xtool /usr/local/xtool
COPY --from=xtool /opt/xtool /opt/xtool
COPY --from=osxcross-src /opt/osxcross-src /opt/osxcross-src
COPY --from=osxcross-build /opt/osxcross /opt/osxcross
COPY --from=rcodesign-build /out/bin/rcodesign /usr/local/bin/rcodesign
COPY --from=macbox-build /out/bin/macbox /usr/local/bin/macbox
COPY --from=macbox-build /out/bin/macboxd /usr/local/bin/macboxd
COPY --from=node /opt/node /opt/node
COPY scripts/extract-sdk.sh scripts/vphone-setup.sh templates/probe-vphone.sh /usr/local/share/macbox/scripts/
COPY --chmod=0755 docker/entrypoint.sh /usr/local/bin/macbox-entrypoint
COPY --chmod=0755 docker/healthcheck.sh /usr/local/bin/macbox-healthcheck
COPY examples /usr/local/share/macbox/examples

# ubuntu:24.04-based images ship a default user `ubuntu` with uid 1000; replace it with `macbox`.
RUN ln -s /usr/local/xtool/AppRun /usr/local/bin/xtool \
 && ln -s /usr/local/share/macbox/scripts/extract-sdk.sh /usr/local/bin/macbox-extract-sdk \
 && ln -s /usr/local/share/macbox/scripts/vphone-setup.sh /usr/local/bin/macbox-vphone-setup \
 && ln -s /usr/local/share/macbox/scripts/probe-vphone.sh /usr/local/bin/macbox-probe-vphone \
 && if id ubuntu >/dev/null 2>&1; then userdel -r ubuntu 2>/dev/null || userdel ubuntu; fi \
 && useradd -m -s /bin/bash -u 1000 macbox \
 && echo 'macbox ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/macbox && chmod 0440 /etc/sudoers.d/macbox \
 && mkdir -p /opt/apple /var/lib/macbox/vphone /var/lib/macboxd /workspace /home/macbox/.swiftpm/swift-sdks \
 && chown -R macbox:macbox /var/lib/macbox /var/lib/macboxd /workspace /opt/osxcross-src /home/macbox/.swiftpm

# Runtime environment.
#  - XTL_TOOLSET_TARBALL / XTL_OAM_TARBALL: offline SDK installs (see the xtool stage).
#  - OSXCROSS_ROOT: read by macbox (MacboxConfig::apply_env).
#  - The osxcross bin dir is on PATH even when empty; /opt/osxcross/NOT_BUILT explains why.
ENV OSXCROSS_ROOT=/opt/osxcross \
    XTL_TOOLSET_TARBALL=/opt/xtool/tarballs/toolset.tar.gz \
    XTL_OAM_TARBALL=/opt/xtool/tarballs/OpenAppleMacrosServer.tar.gz \
    APPIMAGE_EXTRACT_AND_RUN=1 \
    PATH=/usr/local/cargo/bin:/opt/node/bin:/opt/osxcross/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/lib/llvm-${LLVM_VERSION}/bin

USER macbox
WORKDIR /workspace

# Smoke test at build time: every tool resolves and runs without Apple content.
# Also asserts the public-image policy: no osxcross toolchain unless the private sdk context was
# used (CONTAINS_APPLE_SDK), and never both markers.
RUN xtool --help >/dev/null \
 && rcodesign --version \
 && macbox --version \
 && macboxd --help >/dev/null \
 && swift --version \
 && node --version && npm --version \
 && { [ -e /opt/osxcross/NOT_BUILT ] || [ -e /opt/osxcross/CONTAINS_APPLE_SDK ]; } \
 && ! { [ -e /opt/osxcross/NOT_BUILT ] && [ -e /opt/osxcross/CONTAINS_APPLE_SDK ]; } \
 && MACBOX_ENTRYPOINT_QUIET=1 macbox-entrypoint true

# Cheap liveness probe: binaries run; when MACBOXD_HEALTH_URL is set (a macboxd started in this
# container), that URL must answer 2xx. See docker/healthcheck.sh.
HEALTHCHECK --interval=30s --timeout=10s --start-period=20s --retries=3 \
  CMD ["/usr/local/bin/macbox-healthcheck"]

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/macbox-entrypoint"]
CMD ["bash"]
