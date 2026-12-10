# E2B template: macbox-darling

An E2B sandbox template that runs macOS command-line and AppKit programs on Linux with
[Darling](https://github.com/darlinghq/darling). It is built as code with the E2B `Template`
builder (`build.mjs`); no Dockerfile, no Apple hardware, no Apple files.

| Template | vCPU | RAM | Use |
|---|---|---|---|
| `macbox-darling` | 2 | 4096 MB | macbox baseline |
| `macbox-darling-6g` | 4 | 6144 MB | heavier builds and GUI runs |

## Build and verify

```sh
cd templates/e2b-darling
npm install                      # e2b SDK (^2.67.1)
export E2B_API_KEY=...           # or `e2b auth login`; build.mjs falls back to ~/.e2b/config.json
node build.mjs                   # both variants: 6g first, then macbox-darling (overwrites the alias)
node build.mjs --variant default # only macbox-darling;  --variant 6g, --no-cache also work
node verify.mjs                  # --template macbox-darling-6g to check the other one
```

`verify.mjs` creates a sandbox, then fails (exit 1) unless:

- the first plain `darling shell sw_vers` (through `commands.run`, so on pipes) answers macOS 11.x in under 10 s;
- `darling shell uname -a` reports `Darwin ... x86_64` and `darling` resolves to the shim below;
- darlingserver plus its process tree uses at most 600 MB RSS, and the whole sandbox at most 1200 MB (`free -m` "used");
- after `/usr/bin/darling shutdown`, a plain piped `darling shell sw_vers` boots the container again and returns;
- `darling shell /bin/sh -c "..."` runs a multi-command string.

It also fails if darlingserver is not already running when the sandbox starts (it must come
from the snapshot), and checks `/usr/bin/darling shutdown; darling shell sw_vers` with no pause.
It prints a JSON report and always kills the sandbox.

### Measured (E2B, 2026-12-10, final build of these files)

| | `macbox-darling-6g` | `macbox-darling` |
|---|---|---|
| Template build, base image cached, everything else fresh | 1 m 27 s (E2B-reported) | not run |
| Template rebuild | 36 s (layers from the changed shim on rebuilt) | 21 s (all layers cached by the 6g build) |
| Sandbox create | 2.38 s | 1.53 s |
| First `darling shell sw_vers` | 1.06 s | 0.74 s |
| Warm `darling shell sw_vers` | 0.48 s | 0.38 s |
| Piped call after `shutdown; sleep 2` | 2.46 s | 2.80 s |
| Piped call right after `shutdown` | 1.52 s | 1.51 s |
| Darling process tree RSS | 180 MB (8 processes) | 180 MB (8 processes) |
| Sandbox memory used (`free -m`) | 350 / 5940 MB | 331 / 3931 MB |

Earlier verify runs of `macbox-darling` the same day: create 1.24-1.62 s, first command 0.51-0.85 s.
Times are wall clock from the client, so they include the E2B API round trip (about 0.3 s).

## What is inside

- Ubuntu 24.04 (`fromUbuntuImage('24.04')`), default user `user`, home `/home/user`.
- apt: `xvfb x11-utils xdotool imagemagick clang lld llvm curl unzip ca-certificates procps file util-linux`
  (clang/lld/llvm are 18.1.3 on noble). `ld64.lld` is symlinked into `/usr/local/bin` from
  `/usr/lib/llvm-18/bin/` because noble's lld package does not put it on PATH.
- Darling, installed system-wide from upstream's release debs:
  `https://github.com/darlinghq/darling/releases/download/v0.1.20260608/debs_20260608.zip`,
  SHA-256 `27469ef3932da2e91dd7fb34b70e3628a3e54b7af9fb5480051f44af35eca1fd` (checked with
  `sha256sum -c`; a mismatch fails the build). Note: this zip unpacks to `debs_20260609/` and the
  packages are versioned `0.1.20260609~noble`; the build asserts that version for `darling-core`.
  `-dev` and `dbgsym` packages are skipped (there are none in this zip).
- A Darling prefix already created at `/home/user/.darling` (24 MB) during the build.
- A running Darling container in the snapshot: the start command `/usr/local/bin/darling-boot`
  boots it as `user` and writes `/tmp/darling-ready`; E2B waits for that file
  (`waitForFile`) and snapshots the sandbox with darlingserver, launchd and its services running.
  New sandboxes resume with the container up (verified: `darlingserver /home/user/.darling` is
  running before the first command).
- `/usr/local/bin/darling`: a shim in front of `/usr/bin/darling` (see next section).
- Not inside: any SDK headers, Xcode, Command Line Tools or other Apple software. Darling's own
  `cc`/`clang`/`swiftc` inside the container are stubs that expect Apple's CLT and fail; build
  Mach-O with Ubuntu's clang/lld instead.

## The "first `darling shell` hangs" problem

Symptom (seen on the earlier hand-built template): the first `darling shell echo X` in a new
sandbox never returned through `sbx.commands.run` (timed out after 11+ min), later ones were
instant.

Cause, measured in E2B on 2026-12-10:

- It is not prefix setup. Creating the prefix took 3.9 s (1.8 s in the template build), and a
  cold boot with an existing prefix about 1.1 s.
- When no container is running, the launcher forks and execs darlingserver without redirecting
  stdin/stdout/stderr (`spawnInitProcess()` in
  [src/startup/darling.c at v0.1.20260608](https://github.com/darlinghq/darling/blob/v0.1.20260608/src/startup/darling.c#L780-L820),
  `fork()` then `execl(.../bin/darlingserver ...)`; the file has no `dup2` or `setsid`). The daemon keeps the caller's fds:
  `/proc/<darlingserver>/fd/1` pointed at the `commands.run` pipe.
- The launcher itself exits 0 after about 1.1 s (recorded to a file from the same shell), but the
  caller waits for EOF on the pipe, which never comes while darlingserver lives. Redirecting only
  stdout is not enough (stderr kept it hanging).
- A TTY is not a fix either. Under `script -qec "/usr/bin/darling shell sw_vers"` with script's own
  stdio on files, the command and script returned 0, but darlingserver was gone once the pty
  closed (the run printed `semaphore_timedwait failed (internally): -111`), so every call would be
  a cold start. With script's stdio on the `commands.run` pipes the call timed out at 60 s; that
  cause was not isolated.
- Later commands are fast because the server already exists, so nothing new inherits the pipe.
- Re-measured in a fresh sandbox (2026-12-10, `ihaz0oqitrztpwljr9ctr`): after `/usr/bin/darling shutdown`,
  `( /usr/bin/darling shell echo hi | cat >/tmp/p.out ) &` left, 10 s later, the launcher exited,
  `cat` still running, darlingserver with `fd/1 -> pipe:[13839]` (the same pipe as `cat`'s
  `fd/0`), `fd/2` on the caller's stderr file, ppid 1 and the caller's session id (no `setsid`).
  `cat` exited only after `darling shutdown`.

Fix, two layers:

1. The container is already running in the template snapshot, so the first command does not boot it.
2. `/usr/local/bin/darling` (first on PATH) checks for `darlingserver $HOME/.darling` owned by the
   caller; if it is missing, it boots the container under `flock`, in a new session (`setsid -w`),
   with all fds on `/tmp/darling-boot-<uid>.log`, then `exec /usr/bin/darling "$@"`. This keeps
   `darling shell ...` safe on pipes after `darling shutdown` or a crash too.
   `shutdown`/`help`/`--version` go straight to `/usr/bin/darling`. `DPREFIX` is honoured.

If you call `/usr/bin/darling` directly with a stopped container, the hang comes back.
Pass `</dev/null >file 2>&1` (all three) or use the shim.

## Usage notes

- Run multi-command strings with `darling shell /bin/sh -c "cmd1 && cmd2"`; a single quoted
  string without `/bin/sh -c` fails.
- The Linux root is at `/Volumes/SystemRoot` inside Darling, so `/tmp/x` on Linux is
  `/Volumes/SystemRoot/tmp/x` there.
- Darling's runtime libraries and frameworks are in `/usr/libexec/darling` (for example
  `/usr/libexec/darling/System/Library/Frameworks/AppKit.framework`).
- For GUI programs, start `Xvfb :99` and set `DISPLAY=:99`.
- Logs: `/tmp/darling-boot.log` (start command), `/tmp/darling-boot-<uid>.log` (shim boots).

## Licenses

- Darling is GPL-3.0 ([LICENSE](https://github.com/darlinghq/darling/blob/v0.1.20260608/LICENSE), GPL v3); some
  bundled components may carry their own licenses (see the Darling repo). The
  template installs Darling's unmodified binary debs from the upstream GitHub release at build
  time; macbox does not redistribute them. Source is at
  [darlinghq/darling@v0.1.20260608](https://github.com/darlinghq/darling/tree/v0.1.20260608).
- Ubuntu packages keep their own licenses.
- The files in this directory (`build.mjs`, `verify.mjs`, `files/*`) are macbox code,
  MIT OR Apache-2.0 like the rest of the repository.
- No Apple software is downloaded or shipped: no Xcode, no Command Line Tools, no SDK, no IPSW.
