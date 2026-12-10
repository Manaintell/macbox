# macbox on E2B

E2B templates built **from `docker/Dockerfile`** (the one production image) with E2B's remote
builder. No local Docker and no registry: `build.mjs` passes the Dockerfile to
`Template().fromDockerfile()` with the repository root as the file context.

| Template | vCPU | RAM | Use |
|---|---|---|---|
| `macbox` | 2 | 4096 MB | baseline for agents |
| `macbox-6g` | 4 | 6144 MB | heavier builds and GUI runs |

## Build and verify

```sh
cd templates/e2b
npm install                       # e2b SDK (^2.67.1)
export E2B_API_KEY=...            # or `e2b auth login`; build.mjs falls back to ~/.e2b/config.json
node build.mjs --dry-run          # parses docker/Dockerfile the way E2B will; no API calls
node build.mjs                    # macbox-6g first (4 vCPU for the Rust build), then macbox (reuses layers)
node build.mjs --variant default  # only macbox;  --variant 6g, --no-cache also work
node build.mjs --git HEAD         # build from `git archive HEAD` instead of the working tree
node verify.mjs                   # --template macbox-6g for the other one; --out DIR for the screenshot
```

What `build.mjs` adds on top of the Dockerfile:

1. A check that the Darling prefix was created during the build
   (`/etc/macbox-darling` says `prefix=prebuilt`). E2B's builder runs in a Firecracker VM, where
   Darling can mount its overlay, so `docker/darling-preinit.sh` succeeds there.
2. A check that the optional Darling runtime pieces are at the paths `macbox` discovers
   (`scripts/install-runtime-extras.sh`, run by the Dockerfile): the inspector, the asset-catalog
   shim and `car-extract`, `MacboxTheme.backend`, `libMacboxCompat2.dylib`, the fonts shim and
   `register-app-fonts.sh`, the desktop's `start-desktop.sh`, and the Inter mapping.
3. `/usr/local/bin/macbox-sandbox-boot` (`docker/sandbox-boot.sh`) as the start command, with
   `waitForFile('/tmp/darling-ready')`: it starts the Mac-style desktop (`runtime/desktop`) on
   `:99` as `macbox` (Xvfb with MIT-SHM off, xfwm4, picom, menu bar, dock), then runs
   `darling-boot`, which boots the Darling container and writes the marker. E2B snapshots the
   sandbox after that, so every new sandbox resumes with both already running. The Dockerfile's
   ENTRYPOINT/CMD are not used on E2B.
4. `DISPLAY=:99`, `MACBOX_DARLING_DISPLAY=:99`, `MACBOX_DESKTOP=mac` in the sandbox environment,
   so `macbox --backend darling` (CLI, MCP, `macbox view`) shows apps on that desktop.
   `MACBOX_DESKTOP=bare` (and `MACBOX_DARLING_DISPLAY=` set empty) gives the old private, undecorated
   Xvfb.

The image's `ARG`s become environment variables in E2B sandboxes (E2B converts `ARG` to `ENV`);
they are harmless. `HEALTHCHECK` is ignored by E2B.

`verify.mjs` creates a sandbox and fails (exit 1) unless each step passes:
identity (`macbox` user, darlingserver already running from the snapshot), `macbox --version`,
`macbox doctor --json` (valid JSON), every tool on PATH, compile
`examples/darling-notes/NotesApp.m` with `mac-cc` (Mach-O), `mac-bundle`,
`macbox --backend darling boot` / `install NotesApp.app` / `launch dev.macbox.notes` /
`screenshot -o s.png` (at least 16 colours and non-zero standard deviation), `shutdown`, then a
piped `darling shell sw_vers | cat` after `/usr/bin/darling shutdown` (the shim must not hang).
It prints a JSON report with per-step timings, saves the screenshot, and always kills the sandbox.

## Measured

Measured 2026-12-10 (e2b SDK 2.67.1). Built with `node build.mjs --git HEAD`, so the image holds the
committed workspace plus this change's `docker/` and `templates/e2b-darling/files/`. Times are
client wall clock, including the E2B API round trip (about 0.3 s).

| | `macbox-6g` (4 vCPU / 6 GB) | `macbox` (2 vCPU / 4 GB) |
|---|---|---|
| Template build, first (base image pulled, everything built) | 5 m 48 s to the last step (that run then failed the prefix assert, fixed since) | - |
| Template build, crates rebuilt (cargo ~2.5 min), rest cached | 3 m 45 s | - |
| Template build, all layers cached by the 6g build | - | 25-78 s |
| Darling prefix creation during the build | 3-6 s, 24 MB | (cached) |
| Image on disk | 7.2 GB | 7.2 GB |
| Sandbox create | 1.19 s | 1.37 s |
| darlingserver running before the first command | yes (from the snapshot) | yes |
| `macbox --version` | 0.48 s | 0.68 s |
| `macbox doctor --json` (vphone capability probe included) | 6.7 s | 9.8 s |
| `mac-cc` compile of `NotesApp.m` (AppKit) | 2.40 s | 3.49 s |
| `mac-bundle` | 0.32 s | 0.32 s |
| `macbox --backend darling boot` (private Xvfb) | 0.66 s | 0.78 s |
| `install NotesApp.app` | 0.32 s | 0.32 s |
| `launch dev.macbox.notes` | 0.47 s | 0.44 s |
| launch -> first non-blank frame (polled `screenshot`) | 2.5 s | 2.7 s |
| warm `screenshot -o s.png` | 0.36 s | 0.40 s |
| `shutdown` | 0.58 s | 0.62 s |
| piped `darling shell sw_vers` after `/usr/bin/darling shutdown` | 1.55 s | 1.56 s |
| whole verify run (create to kill) | 19.8 s | 24.5 s |
| memory used after the run (`free -m`) | 355 / 5940 MB | 327 / 3931 MB |

The screenshot shows the Notes window (430 colours) rendered by Darling's AppKit on Xvfb.
In the same sandboxes the image passed the checks of `scripts/ci/check-image-policy.sh` that
do not need Docker: no Apple artifacts or signing secrets on the filesystem,
`/opt/osxcross/NOT_BUILT` present, `macbox-entrypoint macbox --version` writes exactly one line to
stdout (the report goes to stderr), `macbox-healthcheck` passes, user `macbox` (uid 1000).

Not verified here: a working-tree build while other `runtime/` changes are in progress. One
working-tree build (2026-12-10) failed the verifier because `runtime/scripts/mac-cc` referenced
`runtime/sdk/compat/*.m` files that were not yet in the tree; use `--git <ref>` for a coherent
snapshot.

## In a sandbox

```sh
macbox --backend darling boot                       # uses :99 (the desktop); starts it if it died
macbox --backend darling install NotesApp.app && macbox --backend darling launch dev.macbox.notes
macbox --backend darling ui-tree                    # inspector tree (Button "Add note" ...)
macbox --backend darling ui-tree --raw              # with paths, for path:<p> targets
macbox --backend darling set-text 'path:0/0/2' 'Buy milk'
macbox --backend darling press 'Add note' --role Button
macbox --backend darling view --listen 0.0.0.0:7701 --token "$TOKEN" --embed-origins '*'   # docs/EMBED.md
```

The image does not contain UIKit-on-Darling (`runtime/uikit`, built from Darling's sources in
about 3.5 minutes with `build-uikit.sh all`); the desktop's Simulator needs it for iOS apps.

## Verified: runtime pieces, desktop, element actions (2026-12-10)

Both templates were built from `git archive d31b58b` plus this change's files (`macbox-6g` 350 s with
the crates rebuilt, then 97 s / `macbox` 32 s after a packaging-only change). In a fresh `macbox`
sandbox (2 vCPU / 4 GB), sandbox `i6bb9m82c4l5utq5mk1u6`, killed afterwards:

- The start command had the desktop up on `:99` before the first command (xfwm4, picom, shell);
  `DISPLAY`/`MACBOX_DARLING_DISPLAY` were `:99`; every discovery path existed.
- Notes (`examples/darling-notes`): `ui-tree` listed `Button "Add note" [848 366 80x32]`;
  `ui-tree --raw` gave the TextField path `0/0/2`; three `set-text path:0/0/2 …` + `press 'Add
  note' --role Button` (all `via: inspector`) logged three `ADD` lines and `Notes: 3`.
- Asset catalog (`runtime/assets/tests/apps/appkit_assets.m` with a `car-extract` test catalog):
  every `imageNamed:`/`colorNamed:` probe found; the installed copy got loose PNGs, the original
  bundle kept only `Assets.car` (`docs/img/desktop-assets.png`).
- Bundled font (`runtime/fonts/tests/apps/fonts_appkit.m`, Lobster in `ATSApplicationFontsPath`):
  resolved from the per-app fontconfig dir and drawn (`docs/img/desktop-fonts.png`).
- NSURLSession: with `MACBOX_COMPAT2=off` the app died (`defaultSessionConfiguration`
  unrecognized); with compat2 (default) a local GET returned 200 and the JSON body, and
  `https://example.com/` returned 200.
- Theme: `MacboxTheme.backend` installed in the prefix; one title bar with traffic lights (the
  shell removed the WM frame). UIKit was built in the sandbox (242 s, not part of the image) and
  `uikit_tap` in the Simulator got `TAP 1`/`TAP 2`: `docs/img/desktop-notes-simulator.png`.
- `macbox view --token … --embed-origins '*'`: `/frame` 200 (1512x982 PNG), 401 without the
  token; a local parent page in headless Chrome got `macbox:ready 1512x982` from the iframe
  (`docs/img/desktop-embed.png`).

## Notes

- Commands run as `macbox` (uid 1000) in `/workspace`; `sudo` works without a password.
- `macbox --backend darling` starts its own Xvfb (without MIT-SHM, which Darling's apps need);
  no `DISPLAY` setup is required.
- Call `darling` (the shim, first on PATH), not `/usr/bin/darling`: with a stopped container the
  real launcher keeps the caller's pipes open and `commands.run` never returns (see
  `templates/e2b-darling/README.md`).
- No `/dev/kvm` or `/dev/vhost-vsock`: vphone (the iOS VM) does not run on E2B. Use E2B for
  builds, signing, Darling GUI apps and Electron tests.

## Limits (docs/research/sandbox-templates.md, "E2B limits")

| | Hobby | Pro |
|---|---|---|
| vCPU / RAM | max 8 / 8 GiB | "8+" (contact support) |
| Free disk on top of the image | 10 GiB default, up to 25 GiB | 20 GiB default, up to 50 GiB |
| Continuous runtime | 1 h | 24 h |
| Template build | 1 h cap, RAM-backed `/tmp` about 3.9 GB (the Dockerfile builds in `/var/tmp`) | same |

## Licenses

Darling (GPL-3.0) is installed unmodified from upstream's release debs at build time; macbox does
not redistribute it. No Apple software is downloaded or shipped. The files here are
MIT OR Apache-2.0.
