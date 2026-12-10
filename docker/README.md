# macbox sandbox image

`docker/Dockerfile` builds the ONE production image: Ubuntu 24.04 "noble" with the whole macbox
stack. Use it as a local dev container, as a hosted sandbox template (E2B, Daytona, Modal,
Cloudflare, Vercel: `templates/`), or with `macboxd` on a server. Install steps for every
platform: [docs/INSTALL.md](../docs/INSTALL.md).

The file is **single-stage** on purpose: E2B's remote builder (`Template().fromDockerfile()`)
accepts only one `FROM`, no `COPY --from`, ignores `RUN --mount`, and does not expand ARGs in
`FROM`. The same file therefore builds unchanged with BuildKit and on E2B
(`templates/e2b/build.mjs`, verified there; see templates/e2b/README.md).

> Status: built and verified end to end **on E2B's builder** (2026-12-10). Not built with a
> local Docker daemon by the authors; the CI `docker` job is the first BuildKit build. Running
> Darling under plain `docker run` needs `--privileged` and is **unverified**.

## What is inside

| Component | Version / pin | Purpose |
|---|---|---|
| Swift toolchain | `swift:6.4.2-noble` base (literal `FROM`) | xtool runs `swift build`; needs Swift 6.4+ |
| Darling | upstream release `v0.1.20260608` debs (`DARLING_ZIP_URL`, `DARLING_ZIP_SHA256`; packages `0.1.20260609~noble`) | macOS userland: runs Mach-O CLI and AppKit programs, the `macbox --backend darling` device. **x86_64 only** |
| `darling` shim, `darling-boot` | `templates/e2b-darling/files/` -> `/usr/local/bin` | pipe-safe `darling shell` (boots the container detached from the caller's stdio), boot-to-marker script |
| Darling prefix | `/home/macbox/.darling`, created at build time when the builder allows it (`DARLING_PREINIT`), with macbox's corecrypto fix | no 4 s prefix setup on first use; status in `/etc/macbox-darling` |
| mac-cc, mac-bundle, clean-room headers | `runtime/scripts`, `runtime/sdk` -> `/usr/local/share/macbox/runtime`, linked into `/usr/local/bin` | compile C / Objective-C to Mach-O on Linux and wrap it in a `.app`, no Apple SDK |
| GUI helpers | `runtime/gui` (`macbox-run-gui-app`, `macbox-gui-ctl`, `darling-fix-corecrypto`) | run and drive Darling GUI apps by hand |
| Xvfb, xdotool, ImageMagick, x11-utils | Ubuntu packages | headless display, input, screenshots |
| LLVM 18 | `clang-18`, `llvm-18`, `lld-18`; `ld64.lld` linked into `/usr/local/bin` | mac-cc, osxcross |
| xtool | official AppImage, extracted (`XTOOL_RELEASE`, optional `XTOOL_SHA256`) | iOS `.app`/`.ipa` from SwiftPM |
| xtool offline tarballs | darwin-tools-linux-llvm v1.1.0, OpenAppleMacros v1.4.1 | `xtool sdk install/build` without network |
| rcodesign | `apple-codesign` 0.29.0, upstream prebuilt musl binary, SHA-256 per arch (`APPLE_CODESIGN_SHA256_*`) | signing, notarization, stapling |
| Rust | rustup `stable` + `aarch64-apple-darwin`, `x86_64-apple-darwin` | the CargoMacos build path |
| osxcross source | `b33c434` at `/opt/osxcross-src` | SDK packaging at runtime; the toolchain is built only by `Dockerfile.osxcross` (private) |
| qemu-utils, socat, openssh-client | Ubuntu packages | qcow2 overlays, vsock/usbmux plumbing, the remote-Mac backend |
| usbmuxd | optional, `--build-arg INSTALL_USBMUXD=1` | real-device installs through xtool |
| macbox, macboxd | built from this workspace (`--bin macbox --bin macboxd`) | CLI, `macbox mcp`, the HTTP daemon |
| Node.js | official tarball, `NODE_MAJOR` (24) or exact `NODE_VERSION`, checked against `SHASUMS256.txt` | Electron / Playwright |
| Electron runtime libs | `WITH_ELECTRON=1` (default) | headless Electron/Chromium |
| vphone-linux build deps | optional, `--build-arg WITH_VPHONE=1` | QEMU / reims-vgpu build dependencies (no Apple files) |
| `macbox-entrypoint`, `macbox-healthcheck`, `macbox-probe-vphone` | `docker/entrypoint.sh`, `docker/healthcheck.sh`, `templates/probe-vphone.sh` | capability report, HEALTHCHECK, vphone probe |
| scripts and examples | `/usr/local/share/macbox` | `macbox-extract-sdk`, `macbox-vphone-setup`, `examples/` (incl. `darling-notes`) |

### Darling version

The image ships Darling's June release debs. SwiftUI apps need the Darling HEAD userland
(`0f49f030`, `runtime/swiftui-app/`), and UIKit is HEAD's UIKit built from source on top of the
debs (`runtime/uikit/`). Rendering: the June debs need Xvfb with MIT-SHM **off** (macbox's
default); HEAD needs MIT-SHM **on** plus `DARLING_APPKIT_BACKEND=x11`. Details:
[docs/INSTALL.md](../docs/INSTALL.md#darling-versions-release-debs-in-the-image-vs-darling-head).

### Architectures

- **linux/amd64**: everything above.
- **linux/arm64**: builds (the release workflow builds it natively) but **without Darling**:
  Darling publishes amd64 debs only, so `/etc/macbox-darling` says `darling=unavailable
  (aarch64)`, `mac-cc` can still compile but nothing can run the result, and
  `macbox --backend darling` does not work. macbox, xtool, rcodesign, Node and Xvfb work.

**Not inside:** the vphone-linux QEMU build. vphone-linux needs libimobiledevice-glue and libtatsu,
which Ubuntu 24.04 does not ship (vphone-linux `docs/SETUP.md:98-99`). It also needs host devices
(see "Running the iOS VM" below). Build it on the host or in a separate Ubuntu 25.04+/26.04 image
with `scripts/vphone-setup.sh build`. vphone-ios-runner's `ci/Dockerfile` is a working reference.

The image runs as the non-root user `macbox` (uid 1000, passwordless sudo) in `/workspace`.

## Runtime contract

- **Entrypoint:** `tini -- macbox-entrypoint "$@"`. The entrypoint prints a capability report
  (image features, `macbox doctor`, `/dev/kvm`, `/dev/vhost-vsock`, `/dev/shm`,
  `vm.max_map_count`) to **stderr only**, then `exec "$@"` (default `bash`). stdout stays clean,
  so `docker run -i <image> macbox mcp` is a valid MCP stdio server.
  - `MACBOX_ENTRYPOINT_QUIET=1` skips the report; `MACBOX_DOCTOR_TIMEOUT` bounds `macbox doctor`
    (default 15 s). A failing doctor (no SDK yet) never stops the container.
  - `MACBOX_START_XVFB=1` starts the display on `$DISPLAY` (default `:99`) before the command,
    through `runtime/desktop/start-desktop.sh`: Xvfb with MIT-SHM off (Darling's apps render
    black with it) and the Mac-style desktop, or only Xvfb with `MACBOX_DESKTOP=bare`. Screen
    `MACBOX_XVFB_SCREEN` (default `1512x982x24`). It exports `MACBOX_DARLING_DISPLAY=$DISPLAY`,
    so `macbox --backend darling` uses that display.
  - `MACBOX_BOOT_DARLING=1` boots the user's Darling container (through `darling-boot`, stdio on
    `/tmp/darling-boot-entrypoint.log`) before the command, so the first Darling call is warm.
    Failure (an unprivileged container) is reported on stderr and is not fatal.
- **Darling in Docker:** `docker run --privileged ...` (Darling's setuid launcher mounts an
  overlay and creates namespaces). Without it, `darling shell` fails. Unverified under Docker by
  the authors; verified in E2B microVMs.
- **Healthcheck:** `macbox-healthcheck` checks `macbox --version`, and, when `MACBOXD_HEALTH_URL`
  is set (e.g. `http://127.0.0.1:7700/healthz` for a macboxd in the container), that the URL
  answers 2xx. Only loopback URLs are accepted.
- **macboxd:** `docker run ... <image> macboxd --config /etc/macboxd/macboxd.toml --listen
  0.0.0.0:7700` (data in `/var/lib/macboxd`); see docs/DEPLOY.md section 3.4.

## Build

Always build with the **repository root** as the context:

```sh
docker buildx build -f docker/Dockerfile --platform linux/amd64 -t macbox-sandbox .
# multi-arch (arm64 has no Darling)
docker buildx build -f docker/Dockerfile --platform linux/amd64,linux/arm64 -t <registry>/macbox-sandbox --push .
```

BuildKit reads `docker/Dockerfile.dockerignore`, which keeps `target/`, `.git` and every Apple
file type (`*.xip`, `*.ipsw`, SDK tarballs, `*.p12`) out of the context.

Build args: `RUST_TOOLCHAIN` (stable), `XTOOL_RELEASE` (latest), `XTOOL_SHA256`,
`XTOOL_DARWIN_TOOLS_VERSION`, `XTOOL_OAM_VERSION`, `XTOOL_TOOLSET_SHA256`, `XTOOL_OAM_SHA256`,
`OSXCROSS_COMMIT`, `APPLE_CODESIGN_VERSION` + `APPLE_CODESIGN_SHA256_X86_64` / `_AARCH64`,
`DARLING_ZIP_URL` / `DARLING_ZIP_SHA256` / `DARLING_DEB_VERSION`, `DARLING_PREINIT` (auto),
`INSTALL_USBMUXD`, `NODE_MAJOR` (24), `NODE_VERSION` (empty = latest of the major),
`WITH_ELECTRON` (1), `WITH_VPHONE` (0). The base image and LLVM 18 are literal in the file
(`SWIFT_IMAGE` / `LLVM_VERSION` were build args before; E2B cannot expand ARGs in `FROM`, and
`PATH` names `/usr/lib/llvm-18/bin`). Every RUN cleans up after itself (no cache mounts), so a
change under `crates/` rebuilds macbox from scratch (about 10 min on 4 vCPU).

CI (`.github/workflows/ci.yml`, job `docker`) builds the image for linux/amd64 on every push and
pull request and runs `scripts/ci/check-image-policy.sh`; releases build amd64 and arm64
natively and push to GHCR (docs/DEPLOY.md section 1). Lint locally with
`hadolint -c docker/.hadolint.yaml docker/Dockerfile`.

For reproducible builds, pin `XTOOL_RELEASE` to a release tag. A pinned tag requires
`XTOOL_SHA256`, `XTOOL_TOOLSET_SHA256` and `XTOOL_OAM_SHA256` (the build fails without them). The
default `latest` follows xtool's documented install URL but is unverified and prints a warning.
`XTOOL_DARWIN_TOOLS_VERSION` and `XTOOL_OAM_VERSION` must equal the versions compiled into that
xtool (`darwinToolsVersion` / `oamVersion` in `Sources/XToolSupport/SDKBuilder.swift`): xtool
installs the offline tarballs as-is but stamps the SDK with its own versions, so change the
release, both versions and all three checksums together.

`REQUIRE_PINNED=1` turns all of this into hard errors: the build fails unless `XTOOL_RELEASE` is
a tag with its three checksums, `NODE_VERSION` is set and `RUST_TOOLCHAIN` names a version (not
`stable`). The release workflow always passes `REQUIRE_PINNED=1` and reads the values from
repository variables (listed at the top of `.github/workflows/release.yml`), so a release cannot
publish an image built from moving inputs. rustup-init itself is always pinned (`RUSTUP_VERSION`,
per-arch `RUSTUP_INIT_SHA256_*` from the `rustup-init.sha256` files on static.rust-lang.org) and
checksum-verified before it runs.

The private osxcross build (`docker/Dockerfile.osxcross`) refuses a macOS SDK 27 or newer while `ld64.lld` is older than 23.1.3
(the image's LLVM 18 ships lld 18): upstream osxcross (build.sh:219-232) warns that older ld64.lld
cannot parse the `arm64e.x1` targets in those SDKs' `.tbd` files. Use an SDK from Xcode 26 or
earlier, or a newer LLVM in a derived image; `OSXCROSS_ALLOW_OLD_LLD=1` downgrades the error to a warning.
`Dockerfile.osxcross` links a hello-world with `oa64-clang` and `o64-clang` after building.

## Apple software: public image vs. private image

The default image contains **no Apple software**, so you may push it to a public registry. Every
Apple artifact is supplied by you, at runtime or in a private derived image:

| Artifact | How you get it | Where macbox expects it |
|---|---|---|
| `Xcode.xip` | download from developer.apple.com with your Apple ID | mount read-only at `/opt/apple/Xcode.xip` |
| xtool darwin SDK (iOS + SwiftPM macOS builds) | once, with a writable output dir: `macbox-extract-sdk --xtool-build /out /opt/apple/Xcode.xip`; then keep `/out/darwin.xtoolsdk` next to the `.xip` as `/opt/apple/darwin.xtoolsdk` | install per container: `xtool sdk install /opt/apple/darwin.xtoolsdk`, or mount a volume at `/home/macbox/.swiftpm/swift-sdks` |
| MacOSX SDK tarball (osxcross) | `macbox-extract-sdk --osxcross /srv/sdk Xcode.xip` (Linux, about 45 GB free) | build-time only: `docker/Dockerfile.osxcross --build-context sdk=/srv/sdk` (private image) |
| vphone VM bundle (iOS IPSW-derived) | `scripts/vphone-setup.sh steps` | mount at `/var/lib/macbox/vphone/vm` (the `vm_dir` default) |
| `.p12` signing cert, App Store Connect key | Apple Developer account | mount under `/opt/apple/secrets`, point `macbox.toml [sign]` at it; never bake into an image |

### Runtime mounts (public image)

```sh
docker run --rm -it \
  -v "$HOME/apple:/opt/apple:ro" \
  -v macbox-swift-sdks:/home/macbox/.swiftpm/swift-sdks \
  -v "$PWD:/workspace" \
  macbox-sandbox
# inside, once per volume:
xtool sdk install /opt/apple/darwin.xtoolsdk </dev/null
macbox doctor
```

### Private derived image with the osxcross toolchain

```sh
scripts/extract-sdk.sh --osxcross /srv/sdk ~/Downloads/Xcode_26.1.xip      # on Linux
docker buildx build -f docker/Dockerfile.osxcross --build-context sdk=/srv/sdk \
  --build-arg BASE_IMAGE=ghcr.io/<owner>/<repo>:<version> \
  -t registry.internal.example/macbox-sandbox-osxcross .
```

`docker/Dockerfile.osxcross` starts `FROM` the public image, reads exactly one
`MacOSX*.sdk.tar.{xz,gz,bz2}` from the `sdk` build context through a bind mount, runs
`UNATTENDED=1 BUILD_FLAVOR=llvm TARGET_DIR=/opt/osxcross ./build.sh`, and writes
`/opt/osxcross/CONTAINS_APPLE_SDK`. (This was the `osxcross-build` stage of `docker/Dockerfile`
before that file became single-stage.) **Push that image only to a private registry.**

To bake the xtool SDK into a private image as well, use `docker/Dockerfile.private`. It reads
`darwin.xtoolsdk` from a named build context through a bind mount (the input never lands in a
layer), installs it with `xtool sdk install`, writes `/opt/apple/CONTAINS_APPLE_SDK` and labels
the image `dev.macbox.contains-apple-sdk=true`:

```sh
docker buildx build -f docker/Dockerfile.private \
  --build-context apple=/srv/apple \
  --build-arg BASE_IMAGE=registry.internal.example/macbox-sandbox-private \
  -t registry.internal.example/macbox-sandbox-private:sdk --push .
```

## Hosted sandboxes

Templates for E2B, Daytona, Modal, Cloudflare and Vercel are in
[`templates/`](../templates/README.md), and per-platform install steps in
[docs/INSTALL.md](../docs/INSTALL.md). E2B builds this Dockerfile directly
(`templates/e2b/build.mjs`, verified); the others start `FROM` the published image or build this
file with the provider's builder (written from the provider docs, **not run**).

On every provider, run `macbox doctor` first in a new sandbox, and `cat /etc/macbox-darling` to
see whether the Darling prefix was prebuilt.

## Disk and memory

Measured numbers are not available yet. These are planning figures from the upstream docs:

| Use | Disk | RAM | Notes |
|---|---|---|---|
| Base image (no Apple files) | several GB (Swift, Rust, LLVM 18 toolchains) | n/a | not measured |
| Building the xtool SDK from `Xcode.xip` | the `.xip` (multi-GB) plus extraction space | 4 GB or more | xtool does not state a size |
| osxcross SDK packaging from `.xip` | **up to 45 GB free** | n/a | osxcross `docs/building/sdk.md:38-44` |
| `swift build` / `cargo build` | a few GB of build cache | 4-8 GB | |
| vphone iOS VM | 100 GB free (btrfs/XFS) to create it; about 16 GB once finished | 16 GB minimum, 32 GB recommended | vphone-linux `docs/SETUP.md` |

## Running the iOS VM (vphone) from a container

vphone-linux needs more from the host than a normal sandbox gives (docs/research/vphone-linux.md):

- `/dev/vhost-vsock` (`--device /dev/vhost-vsock`), **or** a QEMU built from the `vsock-uds`
  branch with `vsock = "uds"` in `macbox.toml` (no device needed).
- `--shm-size` of at least the guest RAM (`MEM`), because the GPU memory backend lives in `/dev/shm`.
- `vm.max_map_count >= 1048576` on the host.
- A Vulkan driver (Mesa lavapipe works headless) and many CPU cores. TCG takes 1-5 minutes to
  unlock and about 20 s for a cold app launch.
- vphone-ios-runner runs it with `--security-opt seccomp=unconfined`, because AF_VSOCK is not in
  Docker's default seccomp profile.

Example (vphone-ios-runner's form):

```sh
docker run --rm --device /dev/vhost-vsock --shm-size=12g --security-opt seccomp=unconfined \
  -v /srv/vphone/vm:/var/lib/macbox/vphone/vm \
  <your-vphone-image> macbox boot
```
