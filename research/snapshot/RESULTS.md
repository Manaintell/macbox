# Instant app state: results (2026-12-10)

Goal: checkpoint a fully launched Darling GUI app (Xvfb + darlingserver + mldr app processes)
once, restore it in well under a second, and roll back to it between agent steps.

All numbers come from real runs in E2B, template `macbox-darling-6g`: Ubuntu 24.04, 4 vCPU,
5.9 GB RAM, guest kernel `6.1.190+`. The app is `examples/darling-notes`, built in the sandbox
with `runtime/scripts/mac-cc` and `mac-bundle`. It runs on Xvfb `:99` with `-extension MIT-SHM`
through `runtime/gui/run-gui-app.sh`.

**Input proof.** Every "input proven" result below was checked the same way: click the text
field, type a unique token, click "Add note", then confirm both of these:

- the app printed `ADD <token>` on stdout, and
- a screenshot shows the note.

The Notes app has a known focus bug: only the first Add per app instance works. So each
restored instance is probed exactly once. A snapshot taken *before* any Add also lets us check
isolation: every restore must show exactly one `ADD` line, its own token.

## Verdict

| Approach | Works for the Darling GUI app in E2B? | Restore / rollback | Notes |
|---|---|---|---|
| **CRIU** (4.3, ppa:criu/ppa) | **No.** The kernel cannot do it, as root or as non-root. | n/a | The E2B guest kernel is built without `CONFIG_CHECKPOINT_RESTORE` (so no `kcmp`, no `PR_SET_MM_MAP`, no `ns_last_pid`) and without `UNIX_DIAG`. Even `sleep` cannot be dumped. The kernel has no module support, so this cannot be fixed inside the sandbox. |
| **DMTCP** (5.0, built from source) | **No.** Darling cannot even start under it. Plain Xvfb + X client works. | 0.16 s for Xvfb + xmessage | `darling` creates its container with raw `clone()` plus namespace flags, and DMTCP asserts `Thread creation with clone syscall is not supported`. |
| **E2B snapshot** (`createSnapshot`, then `Sandbox.create(snapshotId)`) | **Yes**, for the whole sandbox: Xvfb, darlingserver, the app and its window all come back. | about 1.1 s API, about 1.7 s to the first command, input works at once | This is the working path. It restores into a *new* sandbox ID. |
| **E2B pause / resume** | **Yes** | pause 0.56-0.62 s, resume (connect) 0.43-0.76 s | Resume comes back to the *latest* pause, not to a fixed checkpoint, so it is not a rollback. |
| **E2B fork** (`fork({count: 3})`) | **Yes** | 2.1-2.2 s for 3 ready copies | It snapshots once and starts N sandboxes. The source keeps running. |

The "well under a second" target is **not met** end to end on E2B. The restore itself is
about 1 s server-side. Ready-for-commands from the client is about 1.5-2.7 s, and roughly
0.3-0.6 s of that is the network round trip from the test client to E2B. In-process
restore at about 0.15 s was only shown for non-Darling X apps (DMTCP). On a host where the
kernel allows it, CRIU might do the same for Darling, but that is **untested**.

## 1. CRIU on the E2B kernel

`criu check` (as root, every capability bit set, `CapEff=000001ffffffffff`):

```
Error (criu/cr-check.c:160): sys/kernel/ns_last_pid sysctl is inaccessible: No such file or directory
Warn  (criu/cr-check.c:1675): Does not look good.
```

Dumping a trivial shell loop (`criu dump -t <pid> --shell-job`, as root):

```
Error (criu/kcmp-ids.c:108): kcmp failed: pid (3430 3416) type 1 idx (0 0): Function not implemented
Error (criu/cr-dump.c:671): Can't make VM id for 3416
Error (criu/cr-dump.c:2005): Dumping FAILED.
```

I also tried non-root: I gave `criu` `setcap cap_checkpoint_restore,cap_sys_ptrace+eip` and
ran it with `--unprivileged`. It failed the same way (kcmp is ENOSYS), and it also reported
`sockets: Diag module missing`.

`criu check --feature` results:

| Failed | Passed |
|---|---|
| `mem_dirty_track` (no soft-dirty), `timerfd`, `userns` (`PR_SET_MM_MAP_SIZE is not supported`), `seccomp_suspend`, `seccomp_filters`, `autofs`, `compat_cr` | `mnt_id`, `tun`, `fdinfo_lock`, `cgroupns`, `ns_pid`, `pidfd_store`, `sk_unix_file`, `openat2`, `move_mount_set_group` |

Kernel config (`/proc/config.gz`, in `logs/kernel-config.txt`):

- `# CONFIG_CHECKPOINT_RESTORE is not set`, so `kcmp`, `/proc/sys/kernel/ns_last_pid` and `prctl(PR_SET_MM_MAP)` are missing.
- `# CONFIG_UNIX_DIAG is not set`, `# CONFIG_PACKET_DIAG is not set`, `# CONFIG_NETLINK_DIAG is not set`. Without these, CRIU cannot dump the X11 or darlingserver unix sockets at all.
- `CONFIG_INET_DIAG=y`, `CONFIG_USERFAULTFD=y`, `CONFIG_TIME_NS=y`; the namespaces are all `=y`.
- `CONFIG_MODULES` is not set (there is no `/proc/modules` and no `/lib/modules`), so the missing pieces cannot be loaded.

To make CRIU possible in E2B, the guest kernel would need `CHECKPOINT_RESTORE`, `UNIX_DIAG`,
`NETLINK_DIAG`, `PACKET_DIAG` and `MEM_SOFT_DIRTY`. That means a custom Firecracker kernel,
which is not something we control from a template. Even with that kernel, CRIU with Darling
is **untested**. darlingserver's own mount and pid namespaces, its unix datagram sockets,
and its shared memory are exactly the cases CRIU handles only when run as root with
`--ext-unix-sk` and namespace support.

Logs: `logs/criu-check.log`, `logs/criu-dump-simple.log`, `logs/criu-dump-nonroot.log`.
Script: `scripts/t1-simple.sh`.

## 2. DMTCP (user-space checkpointing)

I built DMTCP 5.0 from github `dmtcp/dmtcp` (commit 5163a3d) in the sandbox with gcc and
`make -j4`, and ran it as root.

### Xvfb + an X client: works

Script: `scripts/dmtcp-x5.sh`, `scripts/dmtcp-x7.sh`.

- **Gotcha:** `dmtcp_launch` unsets `DISPLAY` and saves it as `ORIG_DISPLAY`. Clients must be started as `sh -c 'DISPLAY=$ORIG_DISPLAY exec client'`.

| Metric | Value |
|---|---|
| Cold Xvfb + xmessage to window | 0.29-0.31 s |
| Checkpoint (`dmtcp_command -bc`, uncompressed) | 1.28-1.32 s |
| Image size, raw | 241 MB (Xvfb 224 MB, xmessage 28 MB) |
| Image size, `zstd -3` | **65 MB**, 0.79-1.1 s to compress |
| Restore: `zstd -d` | 0.34-0.44 s |
| Restore: `dmtcp_restart` to client window mapped | **0.157-0.169 s**, over 6 rounds from the same image |
| Input after restore | A click on the restored "okay" button closed the window in 290 ms, and the coordinator went from 2 peers to 1. The restored stdout fd did not show xmessage's `-print` output, so the window close is the proof. |
| Memory after restore | about 470-680 MB used (the guest also had the Darling session running) |

`dmtcp_restart` warns `Failed to restore this process as session leader` and
`failed to restore area between saved break and current break: ENOMEM`. Neither one is
fatal.

Screenshot: `screenshots/dmtcp-xmessage-restored.png`.

### darlingserver + Darling CLI: fails at launch

Script: `scripts/dmtcp-darling.sh`, log: `logs/dmtcp-darling-boot.log`.

```
[...] booting Darling container for /root/.darling
ASSERT at threadwrappers.cpp:158: false: Thread creation with clone syscall is not supported: flags=0
Cannot open mnt namespace file: No such file or directory
```

The coordinator ended with `NUM_PEERS=0`, so there was nothing to checkpoint. DMTCP has
three problems with Darling:

- It cannot create or restore namespaces.
- It cannot attach to an already running darlingserver.
- Mach-O code under mldr makes raw syscalls that bypass DMTCP's glibc wrappers.

I stopped there, as planned.

## 3. E2B whole-sandbox snapshots

Script: `scripts/e2b-bench.mjs`, which drives `scripts/snapapp.sh` inside the sandbox.

- All times are wall clock on the test client (a laptop to E2B over the internet), not on the guest clock.
- The round trip of a bare `commands.run('true')` on a running sandbox was **0.29-0.86 s**, usually about 0.3-0.5 s. That cost sits inside every number below.
- E2B does not report snapshot image size. As a proxy, guest RAM in use was **426-428 MB** at snapshot time and **426-446 MB** after restore.

Raw data: `results/run{2,3,4}-results.json`, logs: `logs/e2b-run*-bench.log`.

### Cold start baseline (6 runs)

Each run went: new sandbox from template, then first `darling shell` (prefix setup + corecrypto fix), then Xvfb, then the app's first window.

| Step | Range |
|---|---|
| `Sandbox.create(template)` | 0.51-1.43 s |
| Darling prefix setup (`setup-sandbox.sh`) | 2.29-4.75 s |
| Xvfb up | 0.13-0.83 s |
| App launch to first window | 1.13-4.46 s (4 of 6 runs: 3.6-4.5 s) |
| **Total, create to input proven** (file upload excluded) | **6.8-14.6 s** (median about 13 s) |

### Warm relaunch (9 runs)

Darling and Xvfb were already up; the app was killed and relaunched.

| Step | Range |
|---|---|
| Relaunch to window (`snapapp.sh relaunch`) | **0.58-0.87 s** (time-to-window 0.46-0.71 s) |
| Input proven every time | `input_to_ADD` 0.80-0.83 s (about 0.7 s of this is the probe's own sleeps and typing) |

This competes directly with snapshots, but only for "fresh launch" state. It cannot bring
back state the app built up over time.

### `createSnapshot()` on the app-ready sandbox

The app-ready sandbox had its window mapped and no notes added
(`screenshots/golden-before-snapshot.png`).

| Metric | Value |
|---|---|
| `createSnapshot` API call (the source sandbox is paused during it) | **0.77-0.90 s** (3 runs) |
| Source sandbox after the snapshot | Answers in 0.33-0.36 s; window still mapped, app still alive |

### Restore = `Sandbox.create(snapshotId)` (14 restores from 2 snapshots in runs 2 and 4, used as rollback; a debug run added 2 more with the same numbers)

| Metric | Range | Median |
|---|---|---|
| `Sandbox.create(snapshotId)` returns | 0.95-1.99 s (the first restore of each new snapshot: 1.43-1.98 s across 3 snapshots) | **1.13 s** |
| First command runs in the restored sandbox | 1.47-2.67 s | **1.67 s** |
| First screenshot (in-guest `import` + download) | 2.64-3.89 s | 2.72 s |
| Input proven (`ADD <token>` in the app log) | 14/14 OK; `input_to_ADD` 0.84-1.49 s, the same as a fresh app | |
| From `create` call to input proven | 3.4-5.8 s (most of it is the probe's fixed sleeps and round trips) | |
| Isolation | Every restore showed `ADD_LINES_IN_LOG=1`, its own token only. Earlier restores did not leak. | |
| Guest RAM used after restore | 426-446 MB | |

Screenshot: `screenshots/restored-after-typing.png` shows "1. restore0" in a restored app.

Restored processes keep running with their pre-snapshot state: Xvfb, darlingserver, mldr, the
X connection and the open window. Nothing had to be relaunched.

### `pause()` / `connect()` (3 cycles on the same sandbox)

| Metric | Value |
|---|---|
| `pause()` | 0.56-0.62 s |
| `Sandbox.connect(id)` (resume) | 0.43-0.76 s |
| First command after resume | 0.29-0.32 s |
| Window after resume | Alive every time; input proven after the third resume (`input_to_ADD` 0.85 s, `screenshots/pause-resume-after-typing.png`) |

### `fork({count: 3})`

- **2.1-2.2 s** for 3 running copies.
- Each copy took its own token (`ADD_LINES_IN_LOG=1`).
- The source keeps running.

### Comparison

| Path | Time until an agent can act on the app |
|---|---|
| Cold: new sandbox + Darling setup + launch | 6.8-14.6 s |
| Warm relaunch (Darling + Xvfb up) | 0.6-0.9 s, but only fresh-launch state |
| E2B restore from app-ready snapshot | about 1.1 s API, **about 1.7 s to the first command** (median), input works at once |
| E2B resume of a paused sandbox | about 0.4-0.8 s, but only the latest state |
| DMTCP in-process restore (X only, no Darling) | 0.16 s + 0.35 s zstd decompress |

## Failure modes seen

- **CRIU:** `kcmp ... Function not implemented` on dump; the kernel lacks the needed options (§1).
- **DMTCP and X:** `DISPLAY` is silently unset by `dmtcp_launch`, so clients fail with `Can't open display:`. `dmtcp_restart` rejects `--no-gzip` (`Invalid Argument`). Images are gzip-compressed by default, which made the checkpoint take 5.1 s and left `zstd` nothing to compress.
- **DMTCP and Darling:** fails on clone with namespace flags (§2).
- **E2B:** each snapshot's first restore is slower (1.4-2.0 s vs about 1.0-1.2 s).
- **E2B:** snapshots are persistent team templates. They stay until `Sandbox.deleteSnapshot` and must be cleaned up. The bench deletes them in `finally`.
- **E2B:** the snapshot ID is namespaced by the team slug.
- **E2B:** per the E2B docs, active connections drop across a snapshot. The bench reconnects with a new `commands.run`, and that was enough.
- **Test-harness pitfall:** `gui-ctl.sh kill NotesApp` matches nothing, because the pattern is anchored to the full Darling path. Use `pkill -f NotesApp.app/Contents/MacOS/NotesApp`. Killing the setuid `darling shell` client as `user` fails with EPERM, but the app itself does exit.
- **App bug, not a restore bug:** Notes accepts only the first Add per instance (focus is not regained). Probe once per restored instance.

## Reproduce

```sh
# local machine with the `e2b` npm package; E2B_API_KEY or ~/.e2b/config.json
cp research/snapshot/scripts/e2b-bench.mjs <dir-with-node_modules>/   # ESM ignores NODE_PATH
REPO=$PWD OUT=/tmp/snapbench APP_TGZ=<NotesApp.app tarball built with mac-cc + mac-bundle> \
  PHASES=cold,golden,snap,fork,pause COLD_N=3 RESTORE_N=8 node <dir>/e2b-bench.mjs
```
