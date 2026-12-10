# Installing macbox

One image, built from [`docker/Dockerfile`](../docker/Dockerfile), carries the whole stack:

- `macbox` (CLI and `macbox mcp`) and `macboxd`
- Darling: pinned upstream release debs, SHA-256 checked; the pipe-safe `darling` shim; a Darling
  prefix created at build time; macbox's corecrypto fix applied
- Xvfb, xdotool, ImageMagick
- clang-18 and lld-18, plus `mac-cc`, `mac-bundle`, the clean-room headers and the GUI helpers
  (`runtime/scripts`, `runtime/sdk`, `runtime/gui`)
- xtool with Swift 6.4, rcodesign, Rust with the Apple targets, Node.js 24 and the Electron
  runtime libraries

No Apple software is in it. Darling is x86_64 only, so use **linux/amd64** for the full stack.

Pick your platform:

| Platform | One step | Status |
|---|---|---|
| [E2B](#e2b) | `Sandbox.create('macbox')` after `node templates/e2b/build.mjs` | **verified** (2026-12-10) |
| [Docker](#plain-docker) | `docker run --privileged ... macbox-sandbox` | image built on E2B only; `docker run` with Darling unverified |
| [Bare Ubuntu 24.04](#bare-ubuntu-2404) | `sudo scripts/install-ubuntu.sh` | written, not run on a bare machine |
| [Daytona](#daytona) | `templates/daytona/create-snapshot.sh` | unverified |
| [Modal](#modal) | `python templates/modal/app.py --runtime vm -- ...` | unverified |
| [Cloudflare](#cloudflare-sandbox) | `wrangler deploy` in `templates/cloudflare` | unverified |
| [Vercel](#vercel-sandbox) | push to VCR, `Sandbox.create({ image })` | unverified |

"Unverified" means the files follow the provider's docs but the macbox authors have not run them
(no account). The image itself is the same everywhere.

## Check any install

```sh
macbox --version
macbox doctor                 # add --json for machine-readable output
cat /etc/macbox-darling       # darling=<version>, prefix=prebuilt|deferred
```

Then the smoke test that the E2B verifier runs (about 10 s of commands on 2 vCPU):

```sh
mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp \
  /usr/local/share/macbox/examples/darling-notes/NotesApp.m
mac-bundle NotesApp dev.macbox.notes NotesApp.app "macbox Notes"
macbox --backend darling boot
macbox --backend darling install NotesApp.app
macbox --backend darling launch dev.macbox.notes
sleep 3                       # launch returns before the first frame (about 2.5 s on E2B)
macbox --backend darling screenshot -o s.png
macbox --backend darling shutdown
```

`macbox --backend darling boot` starts its own private Xvfb (no MIT-SHM, which Darling needs);
you do not need `DISPLAY`.

## Darling versions: release debs (in the image) vs Darling HEAD

The image installs Darling's **June release debs** (`v0.1.20260608`, packages
`0.1.20260609~noble`). That is what everything above was verified with: mac-cc AppKit/Foundation
programs and `macbox --backend darling`.

Two things need **Darling HEAD** (`darlinghq/darling@0f49f030`), which is not in the image:

- **SwiftUI apps** need the HEAD userland (libdispatch, Foundation, CoreFoundation, Security
  are too old in the June debs). `runtime/swiftui-app/scripts/build-darling-head.sh` builds a
  `darling-head.tgz` (about 184 MB, roughly an 8 vCPU build sandbox) and
  `runtime/swiftui-app/scripts/install-darling-head.sh <url>` installs it over the debs. See
  `runtime/swiftui-app/README.md`.
- **UIKit** is Darling HEAD's UIKit built from source (pinned to `0f49f030`) with macbox's
  extension, installed into the June prefix with compat shims: `runtime/uikit/build-uikit.sh`,
  `install-uikit.sh`, `run-uikit-app.sh`. See `runtime/uikit/README.md`.

GUI rendering settings differ:

| Darling | Xvfb MIT-SHM | Extra app env | What sets it |
|---|---|---|---|
| June debs (the image) | **off** (`-extension MIT-SHM`), else windows are black | none | `macbox --backend darling` and `runtime/gui/run-gui-app.sh` do this by default |
| HEAD (`0f49f030`) | **on**, else SwiftUI windows are black | `DARLING_APPKIT_BACKEND=x11` | start your own `Xvfb :98` with MIT-SHM and run `darling shell env DISPLAY=:98 DARLING_APPKIT_BACKEND=x11 <app>` (runtime/swiftui-app). `macbox --backend darling` can use that display via `MACBOX_DARLING_DISPLAY=:98`, but passing `DARLING_APPKIT_BACKEND` to launched apps through macbox is **not verified** |

The corecrypto fix (`darling-fix-corecrypto`) is for the June debs only; it was not applied on
HEAD. A `macbox-darling-head` image/template that bakes in `darling-head.tgz` does not exist yet.

## E2B

```sh
cd templates/e2b
npm install                       # e2b SDK
export E2B_API_KEY=...            # or `e2b auth login`
node build.mjs                    # builds macbox-6g (4 vCPU / 6 GB), then macbox (2 vCPU / 4 GB)
node verify.mjs                   # the smoke test above in a fresh sandbox, with timings
```

`build.mjs` hands `docker/Dockerfile` to E2B's remote builder (`Template().fromDockerfile()`);
no local Docker is needed. It then asserts that the Darling prefix was built and sets
`darling-boot` as the start command, so every sandbox resumes from a snapshot with the Darling
container already running. Then, from your agent:

```js
import { Sandbox } from 'e2b'
const sbx = await Sandbox.create('macbox')
await sbx.commands.run('macbox doctor --json')
```

Commands run as `macbox` in `/workspace`. Details, timings and limits:
[templates/e2b/README.md](../templates/e2b/README.md).

## Plain Docker

```sh
# from the repository root
docker buildx build -f docker/Dockerfile --platform linux/amd64 -t macbox-sandbox .
docker run --rm -it --privileged -e MACBOX_BOOT_DARLING=1 -v "$PWD:/workspace" macbox-sandbox
```

- `--privileged` is for Darling, whose setuid launcher mounts an overlay and creates
  namespaces. Without it everything except Darling works (`macbox`, xtool, rcodesign, mac-cc
  compiles). **Unverified** by the authors (no Docker daemon was available); E2B microVMs are the
  verified path.
- A plain `docker build` usually cannot create the Darling prefix, so `/etc/macbox-darling`
  says `prefix=deferred`; the shim creates it on the first `darling` call (about 4 s). The
  corecrypto fix (needed only by programs that use Security.framework) is then not applied:
  run `darling-fix-corecrypto` once in the container.
- The entrypoint prints the capability report on stderr; `MACBOX_ENTRYPOINT_QUIET=1` skips it.
  `docker run -i macbox-sandbox macbox mcp` is a clean MCP stdio server.
- Apple SDKs, signing secrets and the vphone VM are mounted at run time: see
  [docker/README.md](../docker/README.md).
- linux/arm64 builds but has no Darling.

## Bare Ubuntu 24.04

On an x86_64 Ubuntu 24.04 machine or VM, from a checkout of this repository:

```sh
sudo scripts/install-ubuntu.sh                  # add --with-node and/or --with-xtool if needed
macbox doctor
```

The script installs the apt packages, Darling (same pin and hash as the image), the shim,
mac-cc / mac-bundle / headers / GUI helpers under `/usr/local/share/macbox`, rcodesign (pinned
binary), builds `macbox` and `macboxd` with cargo (installs rustup for you if needed; or pass
`--macbox-bin DIR` with release binaries), creates your Darling prefix, and runs
`scripts/install-runtime-extras.sh` (the same step as the Dockerfile): the inspector, asset-catalog
shim + car-extract, AppKit theme, compat2, fonts shim + open fonts + Inter mapping and the
Mac-style desktop at the paths `macbox` discovers (`--no-extras`, `--no-desktop` skip them). It does not install
Swift (xtool needs Swift 6.4+; get it from swift.org). It runs the same steps as the Dockerfile
but has **not been run on a bare machine** by the authors.

## Daytona

```sh
MACBOX_IMAGE=ghcr.io/<owner>/<repo>:<version> templates/daytona/create-snapshot.sh macbox
```

Creates a snapshot `FROM` the published amd64 image, with `MACBOX_BOOT_DARLING=1`.
**Unverified.** Whether Daytona container sandboxes let Darling mount its overlay is unknown;
Linux VM sandboxes (snapshot from the image reference) are more likely to work. The 10 GB org
disk maximum is tight for the image. See [templates/daytona/README.md](../templates/daytona/README.md).

## Modal

```sh
pip install modal && modal setup
MACBOX_IMAGE=ghcr.io/<owner>/<repo>:<version> python templates/modal/app.py --runtime vm -- macbox doctor
python templates/modal/app.py --from-source --runtime vm -- macbox --version   # builds docker/Dockerfile on Modal
```

**Unverified.** Use `--runtime vm` for Darling: the default gVisor runtime most likely refuses
its overlay mount and namespaces. See [templates/modal/README.md](../templates/modal/README.md).

## Cloudflare Sandbox

```sh
cd templates/cloudflare && npm install
npx wrangler secret put MACBOX_WORKER_TOKEN
npx wrangler deploy           # builds templates/cloudflare/Dockerfile FROM the macbox image
```

**Unverified.** The container's CMD runs the macbox entrypoint with `MACBOX_BOOT_DARLING=1`.
`standard-4` (4 vCPU / 12 GiB / 20 GB) fits the image. See
[templates/cloudflare/README.md](../templates/cloudflare/README.md).

## Vercel Sandbox

Push the image to the Vercel Container Registry and create sandboxes from it; Vercel ignores
`ENTRYPOINT`/`CMD`, so run `darling-boot` (or just call `darling`/`macbox`; the shim boots
Darling on demand) yourself. **Unverified.** See [templates/vercel/README.md](../templates/vercel/README.md).

## Licenses

Darling is GPL-3.0 and is installed unmodified from its upstream release debs at build time.
rcodesign is MPL-2.0 (upstream binary). The macbox files are MIT OR Apache-2.0.
