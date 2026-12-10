# Darling backend (`--backend darling`)

The `darling` backend runs macOS command-line and AppKit programs on Linux under
[Darling](https://github.com/darlinghq/darling), on a headless Xvfb display. No Apple hardware,
SDK, Xcode or Command Line Tools are used. The code is in `crates/macbox-darling`; the E2B
sandbox template is in `templates/e2b-darling` (see its README for what the template contains
and how it was measured).

## Pieces

- **Build**: `runtime/scripts/mac-cc` wraps Ubuntu's clang-18 with `--target=x86_64-apple-macos11.0`,
  macbox's own clean-room headers (`runtime/sdk`) and `ld64.lld`, and links against Darling's own
  dylibs and frameworks under `/usr/libexec/darling`. Darling's `cc`/`clang`/`swiftc` are stubs
  that expect Apple's CLT and are not used. `runtime/scripts/mac-bundle` wraps the executable into
  a minimal `.app` (Info.plist + `Contents/MacOS/<exe>`).
- **corecrypto shim**: `runtime/gui/darling-fix-corecrypto.sh` installs a small
  `libcorecrypto.dylib` shim into a prefix; its header explains the missing Security symbols it
  works around. Whether it is required is not settled: on 2026-12-10 the template's prefix had
  no shim (`~/.darling/usr/lib/system` had no corecrypto files), and the AppKit demo
  (`runtime/gui/demo/hello_appkit.m`) still launched, drew its window and took input there through
  macbox. The first-ever-prefix runs below applied the shim before launching.
- **Device commands**: each `macbox --backend darling <cmd>` is its own process. State (X display,
  Xvfb pid, per-app client pid, its start time, the app's pid inside Darling, log file) is in
  `$MACBOX_DARLING_STATE`, else `$XDG_RUNTIME_DIR/macbox-darling`, else `/tmp/macbox-darling-<uid>`
  (`state.json`). See `crates/macbox-darling/src/session.rs`.

## The first `darling shell` hang

Darling's launcher starts `darlingserver`, when no container runs, with `fork()` + `execl()` and
no `dup2`/`setsid` (`spawnInitProcess()` in
[src/startup/darling.c at v0.1.20260608, lines 780-820](https://github.com/darlinghq/darling/blob/v0.1.20260608/src/startup/darling.c#L780-L820)).
The daemon therefore inherits the caller's stdout/stderr. Measured in E2B on 2026-12-10: after
`darling shutdown`, `darling shell echo hi | cat` left the launcher exited and `cat` waiting, with
darlingserver's `fd/1` on the same pipe as `cat`'s `fd/0`; `cat` got EOF only after another
`darling shutdown`. A caller that reads the output through a pipe (E2B `commands.run`, `$(...)`,
subprocess pipes) waits for that EOF, which is the "first call hangs for minutes" symptom.

How macbox avoids it:

- `macbox boot` warms Darling with `darling shell /bin/sh -c true` and **all three fds on
  `/dev/null`**, waiting for the process exit. The daemon then holds `/dev/null`.
- `SystemRunner::run` waits for the process exit, not pipe EOF, and drains output for 400 ms only.
- The E2B template also boots the container before its snapshot and installs a
  `/usr/local/bin/darling` shim that boots a stopped container detached (`setsid`, fds on a log
  file) before running the real launcher.

Verified in E2B (2026-12-10, sandboxes `ie680w97rl0ai36bp9f42` and `irt4v0ii74m2vfaay5a55`) with
the container stopped, the prefix moved away (a first-ever prefix) and `PATH=/usr/bin:/bin`, so the
shim was **not** used: `macbox --backend darling --json boot` returned through the `commands.run`
pipe in 3.76 s and 3.08 s, created `~/.darling` (24 MB), and darlingserver's `fd/0,1,2` were all
`/dev/null`. The fd measurement above was in sandbox `ihaz0oqitrztpwljr9ctr`.

## Installing bundles safely

`install` copies the `.app` (or a `.zip` after validating its entry names) into the prefix's
`/Applications`. Symlinks are kept only if relative and, resolved **on disk** (following links
already in the bundle), they point to an existing path inside the bundle. A purely textual check
is not enough: with `a -> .`, the link `leak -> a/a/a/../secret` looks like `a/a/secret` but reaches
the bundle's parent directory. Absolute, escaping, dangling and looping links, devices and fifos
are refused. Tested by `bundle::tests::copy_tree_rejects_escape_through_inner_links`, and in E2B
through the CLI (`install` failed with `refusing symlink .../leak -> a/a/a/../secret`).

## Stopping apps safely (pid reuse)

A launched app is tracked by the host pid of its `darling shell` client **and that process's start
time** (field 22 of `/proc/<pid>/stat`, unchanged by `exec`). `status`, `terminate`, `boot` and
`shutdown` treat the app as running only if both match, so after the client exits and its pid is
reused by another process, macbox neither reports it nor sends `darling shell /bin/kill` or a host
signal. State written before `host_start` existed has no start time; such apps are treated as gone
and never signalled. Xvfb is checked by pid plus `Xvfb` in its command line.

## Verification record (2026-12-10, E2B template `macbox-darling`, 2 vCPU / 4 GB)

Final run on the final source, sandbox `irt4v0ii74m2vfaay5a55` (killed afterwards):

- `cargo build -p macbox-cli`: 1 m 14 s, peak `free -m` used 1254 MB.
- `cargo test -p macbox-darling`: 45 passed. `cargo test -p macbox-cli`: 50 + 17 passed.
  `cargo fmt --check` (both crates): clean.
- `cargo clippy -p macbox-darling -p macbox-cli --all-targets -- -D warnings` failed in
  `macbox-publish` (a dependency of macbox-cli, not this backend). The previous run
  (`ie680w97rl0ai36bp9f42`, same macbox-darling code apart from comments) was clean.
- Template prefix, through the `/usr/local/bin/darling` shim: `boot` 1.20 s, `install`, `launch`,
  window shown, `status` listed `running: [dev.macbox.demo]`, the recorded `host_start` equalled
  field 22 of the client's `/proc/<pid>/stat` (client command line `/usr/bin/darling shell ...`,
  i.e. after the shim's `exec`), `terminate` left no app process and `running: []`, `shutdown`
  stopped Xvfb.
- First-ever prefix, real launcher: `boot` 3.08 s; corecrypto shim 1.8 s; `install`, `launch`;
  `screenshot` 1280x800 PNGs (5240 B before, 5677 B after input); `tap`/`type`/`tap` produced
  `MACBOX_EVENT button-click count=1 text="hello from macbox"`; `mcp` listed 17 tools and answered
  `status`; `terminate` left no app process; `install` of a bundle with `a -> .` and
  `leak -> a/a/a/../secret` was refused; `shutdown` stopped Xvfb (darlingserver stays up by design).

Pid reuse itself was not reproduced live; it is covered by the fake-runner tests
`detached_session_ignores_reused_pid` and `detached_session_without_start_time_is_not_signalled`.
