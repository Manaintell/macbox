# macbox sandbox image

`docker/Dockerfile` builds a Linux image (Ubuntu 24.04 "noble", amd64 and arm64) that can build
iOS and macOS apps and run the `macbox` CLI / MCP server. Use it as a local dev container or as the
template for a hosted sandbox (E2B, Daytona, Modal, Cloudflare).

> Status: the Dockerfile has been reviewed but **not built yet** (no Docker daemon was available
> while it was written). The CI `docker` job is its first real build. Expect to fix small issues
> on that build. Please report them.

## What is inside

| Component | Version / pin | Purpose |
|---|---|---|
| Swift toolchain | `swift:6.4.2-noble` base (`SWIFT_IMAGE`) | xtool runs `swift build` by name; it needs Swift 6.4 or newer |
| xtool | official AppImage, extracted (`XTOOL_RELEASE`, optional `XTOOL_SHA256`) | builds iOS `.app`/`.ipa` from SwiftPM (`xtool dev build`) |
| xtool offline tarballs | darwin-tools-linux-llvm v1.1.0, OpenAppleMacros v1.4.1 | let `xtool sdk install/build` run without network (`XTL_TOOLSET_TARBALL`, `XTL_OAM_TARBALL`) |
| rcodesign | `apple-codesign` 0.29.0 via `cargo install --locked` | ad-hoc and real signing, notarization, stapling |
| Rust | rustup `stable` + `aarch64-apple-darwin`, `x86_64-apple-darwin` | the CargoMacos build path |
| LLVM 18 | `clang-18`, `llvm-18`, `lld-18` (versioned, next to Swift's clang) | osxcross llvm flavour, `ld64.lld` |
| osxcross source | `b33c434` at `/opt/osxcross-src` | SDK packaging at runtime (`scripts/extract-sdk.sh --osxcross`) |
| osxcross toolchain | `/opt/osxcross`, **only built in private images** | `aarch64-apple-darwinNN-clang` for Rust/C macOS builds |
| qemu-utils, socat, openssh-client | Ubuntu packages | qcow2 overlays, vsock/usbmux plumbing, the remote-Mac backend |
| usbmuxd | optional, `--build-arg INSTALL_USBMUXD=1` | real-device installs through xtool |
| macbox, macboxd | built from this workspace (`--bin macbox --bin macboxd`) | CLI, `macbox mcp`, and the multi-session HTTP daemon |
| Node.js | official tarball, `NODE_MAJOR` (default 24) or exact `NODE_VERSION`, checked against `SHASUMS256.txt` | Electron / Playwright on Linux |
| Xvfb + Electron runtime libs | `WITH_ELECTRON=1` (default) | headless Electron/Chromium (`xvfb-run -a ...` or `MACBOX_START_XVFB=1`) |
| vphone-linux build deps | optional, `--build-arg WITH_VPHONE=1` | QEMU / reims-vgpu build dependencies available on Ubuntu 24.04 + Mesa lavapipe (no Apple files) |
| `macbox-entrypoint`, `macbox-healthcheck`, `macbox-probe-vphone` | `docker/entrypoint.sh`, `docker/healthcheck.sh`, `templates/probe-vphone.sh` | capability report, HEALTHCHECK, vphone suitability probe |
| scripts and examples | `/usr/local/share/macbox` | `macbox-extract-sdk`, `macbox-vphone-setup`, the `hello-*` examples |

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
  - `MACBOX_START_XVFB=1` starts `Xvfb $DISPLAY` (default `:99`, screen `MACBOX_XVFB_SCREEN`,
    default `1920x1080x24`) before the command.
- **Healthcheck:** `macbox-healthcheck` checks `macbox --version`, and, when `MACBOXD_HEALTH_URL`
  is set (e.g. `http://127.0.0.1:7700/healthz` for a macboxd in the container), that the URL
  answers 2xx. Only loopback URLs are accepted.
- **macboxd:** `docker run ... <image> macboxd --config /etc/macboxd/macboxd.toml --listen
  0.0.0.0:7700` (data in `/var/lib/macboxd`); see docs/DEPLOY.md section 3.4.

## Build

Always build with the **repository root** as the context:

```sh
docker buildx build -f docker/Dockerfile -t macbox-sandbox .
# multi-arch
docker buildx build -f docker/Dockerfile --platform linux/amd64,linux/arm64 -t <registry>/macbox-sandbox --push .
```

BuildKit reads `docker/Dockerfile.dockerignore`, which keeps `target/`, `.git` and every Apple
file type (`*.xip`, `*.ipsw`, SDK tarballs, `*.p12`) out of the context.

Build args: `SWIFT_IMAGE`, `LLVM_VERSION` (18), `RUST_TOOLCHAIN` (stable), `XTOOL_RELEASE` (latest),
`XTOOL_SHA256`, `XTOOL_DARWIN_TOOLS_VERSION`, `XTOOL_OAM_VERSION`, `XTOOL_TOOLSET_SHA256`,
`XTOOL_OAM_SHA256`, `OSXCROSS_COMMIT`,
`APPLE_CODESIGN_VERSION`, `INSTALL_USBMUXD`, `NODE_MAJOR` (24), `NODE_VERSION` (empty = latest of
the major), `WITH_ELECTRON` (1), `WITH_VPHONE` (0).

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

The private osxcross build refuses a macOS SDK 27 or newer while `ld64.lld` is older than 23.1.3
(`LLVM_VERSION=18` ships lld 18): upstream osxcross (build.sh:219-232) warns that older ld64.lld
cannot parse the `arm64e.x1` targets in those SDKs' `.tbd` files. Use an SDK from Xcode 26 or
earlier, or a newer `LLVM_VERSION`; `OSXCROSS_ALLOW_OLD_LLD=1` downgrades the error to a warning.
When the image contains an osxcross toolchain, the build-time smoke test links a hello-world with
`oa64-clang` and `o64-clang`.

## Apple software: public image vs. private image

The default image contains **no Apple software**, so you may push it to a public registry. Every
Apple artifact is supplied by you, at runtime or in a private derived image:

| Artifact | How you get it | Where macbox expects it |
|---|---|---|
| `Xcode.xip` | download from developer.apple.com with your Apple ID | mount read-only at `/opt/apple/Xcode.xip` |
| xtool darwin SDK (iOS + SwiftPM macOS builds) | once, with a writable output dir: `macbox-extract-sdk --xtool-build /out /opt/apple/Xcode.xip`; then keep `/out/darwin.xtoolsdk` next to the `.xip` as `/opt/apple/darwin.xtoolsdk` | install per container: `xtool sdk install /opt/apple/darwin.xtoolsdk`, or mount a volume at `/home/macbox/.swiftpm/swift-sdks` |
| MacOSX SDK tarball (osxcross) | `macbox-extract-sdk --osxcross /srv/sdk Xcode.xip` (Linux, about 45 GB free) | build-time only: `--build-context sdk=/srv/sdk` (private image) |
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
scripts/extract-sdk.sh --osxcross /srv/sdk ~/Downloads/Xcode_27.1.xip      # on Linux
docker buildx build -f docker/Dockerfile --build-context sdk=/srv/sdk \
  -t registry.internal.example/macbox-sandbox-private .
```

The `sdk` build context replaces an empty `FROM scratch AS sdk` stage. If it holds exactly one
`MacOSX*.sdk.tar.{xz,gz,bz2}`, the `osxcross-build` stage runs
`UNATTENDED=1 BUILD_FLAVOR=llvm TARGET_DIR=/opt/osxcross ./build.sh` and writes
`/opt/osxcross/CONTAINS_APPLE_SDK`. **Push that image only to a private registry.**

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

Maintained templates for E2B, Daytona, Modal, Cloudflare and Vercel are in
[`templates/`](../templates/README.md); they start `FROM` the published image. The notes below
are the original summary.

All four providers can build a template from a Dockerfile. The commands below show the general
shape only. **They have not been run**, and the provider CLIs and SDKs change often, so check each
provider's current docs before relying on them. Push the public image to a registry first; use a
private registry plus provider secrets for private images.

- **E2B**: create a template from `docker/Dockerfile` (`e2b template build` with the Dockerfile and
  the repo root as context), then start sandboxes from the template ID. E2B sandboxes are
  Firecracker microVMs: building works, but no `/dev/kvm` or `/dev/vhost-vsock` is exposed, so use
  vphone only with a `vsock-uds` QEMU and TCG, if at all.
- **Daytona**: create a snapshot or image from the Dockerfile (Daytona SDK `Image.from_dockerfile`,
  or push the image and reference it), then create sandboxes from it.
- **Modal**: `modal.Image.from_dockerfile("docker/Dockerfile", context_dir=".")`, or
  `modal.Image.from_registry("<registry>/macbox-sandbox")`, inside a `modal.Sandbox.create(...)`
  call. Mount the SDK with a `modal.Volume`.
- **Cloudflare Sandbox / Containers**: start `FROM` this image and copy Cloudflare's standalone
  `sandbox` binary in as the entrypoint (`templates/cloudflare/Dockerfile`).
  Instance disk and memory limits are small; the build tools fit, the iOS VM does not.

On every provider, run `macbox doctor` first in a new sandbox: it reports which tools and SDKs are
present.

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
