# macbox darling backend: performance baseline of the agent loop

Measured 2026-12-10 in real E2B sandboxes. Nothing in the macbox source was changed; every
harness lives in `research/perf/harness/`, and the raw data is in `research/perf/data/`.

**Bottom line.** One agent step is screenshot → tap → screenshot → type "hello" → screenshot.
Inside the sandbox, driven through the CLI, it takes **395 ms on 2 vCPU and 358 ms on 4 vCPU**
(medians, n=20). About **37 % of that is deliberate sleeps** in `xdotool`: a 100 ms post-click
delay and 12 ms per typed character. About **34 % is ImageMagick's PNG encode** and **21 % is
ImageMagick/X capture**. Process spawns are about 10 %. CPU count barely matters, because the loop
is bound by sleeps and spawns, not by compute. For a remote agent that issues each action as its
own E2B `commands.run`, the transport is bigger than all of that: **303 ms per call**, or about
1.5 s for the five calls.

Using only existing tools with their sleeps removed, the loop was **measured** at 208–248 ms. Adding
`xwd` without a PNG encode brought it to 107–127 ms. The in-process prototypes put the pure tool
cost at about 20 ms (**projected**, not measured). An agent still has to wait for the app to
react: tap → app event takes ~22 ms. Today's 100 ms `xdotool` sleep doubles as that settle time.

## 1. Method

- **Where.** All timing ran inside the sandbox, from a monotonic clock: bash `$EPOCHREALTIME`
  (no fork per sample), Rust `Instant`, or Python `time.monotonic`. The only exceptions are the
  E2B-API numbers (`commands.run`, create, pause, resume, fork), which by definition are client-side.
- **Runs.** N = 20 measured runs after W = 2 warmups per op, unless a table says otherwise.
  The cold-boot tiers have lower n: 10 runs for a stopped container and 3 for a first-ever prefix.
  Stats follow `docs/BENCHMARKS.md`: median (the headline), p95 by nearest rank (only when n ≥ 20),
  and outliers by modified Z > 14.8, which are flagged and never dropped. The full stats, including
  mean, sd and min–max, are in `data/*/summary.json`; every raw sample is in `data/*/raw/`.
- **Binaries.** `macbox` (`macbox-cli`) was built **`--release`** in a `macbox-darling-6g` sandbox
  from the working tree (git HEAD `344495f` plus uncommitted changes), with rustc 1.100.1. The same
  stripped binary was then copied to both templates, which share one image.
- **The app.** `runtime/gui/demo/hello_appkit.m`, built with `runtime/scripts/mac-cc` and bundled
  with `mac-bundle`. Its text field is at (280,507) and its button at (550,507). The screen is
  Xvfb 1280×800×24 with MIT-SHM off, as macbox configures it.
- **Modes.** Each number below is labelled with one of these:
  - **CLI**: one `macbox --backend darling <cmd>` process per op, in detached-session mode
    (state in `/tmp/macbox-darling-<uid>`). This is what a shell agent pays.
  - **lib-inproc / lib-detached**: `DarlingBackend` driven in one process
    (`harness/perf_lib.rs`, built as an example of `macbox-darling`), with `state_dir` None or Some.
  - **MCP**: one persistent `macbox --backend darling mcp`, with JSON-RPC over stdio, driven by
    `harness/mcp_drive.py`. Times run from writing the request to reading the response line.
  - **macbox bench**: the built-in suite (`macbox --backend darling bench --runs 20 --warmup 2`).
  - **prototype**: `harness/xperf`, a Rust binary with one persistent x11rb connection. It uses
    XGetImage, the `png` crate and XTest. It shows what in-process capture and input would cost.
- **Validation.** Every input path was checked against the app's own `MACBOX_EVENT` log lines.
  One check failed. In the main CLI run, the final validation tap, made after ~3,500 typed
  characters, never registered (`click_count.txt` = 22, which is exactly the loop taps). §3.6
  covers what this was. The checks that passed:
  - The tap loops registered every click (in-process and detached: 0 missed events).
  - Text typed through the library reached the app: the click event carried `text="perfcheck"`.
  - In the follow-up, `xdotool click --delay 0` and `mousedown/mouseup` with no gap registered
    10/10 clicks, and `type --delay 0/1/5/12` delivered the exact 20-character string.
- **Attribution tools.** The tools were `strace -c` and `strace -f -tt`, `/usr/bin/time -v`,
  `perf stat` and `perf record` (linux-tools 6.8 user space on the 6.1 guest kernel; `perf` works
  in these microVMs), and per-process `/proc` CPU and RSS/PSS sampling (`harness/resources.py`).
  `/usr/bin/darling` is setuid root, and it refuses to run under `strace -u`, so the
  `darling shell` round trip is attributed by timing only.
- **Known contamination, and how it was handled.** The demo app's `NSTextField` (Cocotron AppKit
  under Darling) burns about one full core whenever the focused field holds 500 or more characters
  (§6). The main CLI and MCP runs typed about 3,500 characters before their agent-loop and
  resource phases, so those loops ran against a spinning app: CLI 446/417 ms, MCP 445/413 ms.
  The loops were measured again in fresh sandboxes, with the field cleared (untimed) before every
  iteration and app CPU confirmed at 0 % before and after (`data/*/clean_agent_loop.tsv`). The
  **clean numbers are the headline**.
  - **Clean.** The CLI lifecycle and screenshot ladder, the CLI tap rows, `cli_type_1`, the
    library runs (the field was cleared before each typing test, ≤ ~120 characters) and
    `macbox bench`.
  - **Spinning app (one core busy).** These are labelled ⚠ in the tables:
    - CLI `type_10/50/100` and the `xdotool type --delay 0` rows, because typing accumulated
      in the field;
    - the MCP per-op column;
    - everything in `profile.sh`: strace, perf, `time -v`, the main-run xperf numbers, mac-cc,
      ccache and darwin-bins;
    - the main-run resources sample.
  - **Re-measured without the spin.** Resources, darlingserver CPU, the cold-boot tiers
    (n = 20) and click registration were measured again in a fresh sandbox, `iaowric2dcfq571p1ngij`
    (`data/2vcpu/followup3/`). The prototype capture numbers in §3.3 come from the fresh-app
    `-fbdir` display run.

## 2. Environment

| | `macbox-darling` | `macbox-darling-6g` |
|---|---|---|
| vCPU / RAM | 2 / 3931 MB | 4 / 5940 MB |
| CPU | Intel Xeon @ 2.60 GHz (E2B Firecracker) | same |
| Kernel / OS | 6.1.190 / Ubuntu 24.04.5 | same |
| Darling | 0.1.20260609~noble (upstream debs), container booted in the template snapshot | same |
| Tools | ImageMagick 6 Q16 `import`, xdotool, Xvfb, clang-18 + lld (noble packages) | same |
| Other load | none (one sandbox per run) | none |

Sandboxes used: the main runs were `i0jixkcdj78r51366fgck` (2 vCPU) and `i8bctgg8uq3s1qnivhwue` (4 vCPU),
with forks `ip286jzut048azrs9pmeq` and `iehguaueye715tm30yhnb`. The follow-ups were `i98chzwtkbjt73rb76jqq`,
`i5jxbi7eguhz1ez3n1570` and `iaowric2dcfq571p1ngij`, and the clean loops `iwnu339vrp3j6y1218rme` and `ii3hpgnc357yd6i90dw0z`.
The builds and the dry run used other sandboxes. All of them were killed, and a final `Sandbox.list`
showed none of them left.

## 3. Results: per-operation latency

The format is median / p95 in ms, with n = 20 unless noted. "CLI" includes spawning `macbox`
(about 3–4 ms) and loading its state.

### 3.1 Lifecycle

| op | CLI 2 vCPU | CLI 4 vCPU | lib-inproc 2 / 4 | notes |
|---|---|---|---|---|
| boot, first-ever prefix | **1541 / 1546** (n=20, follow-up) | 1543 / — (n=3) | | `rm -rf ~/.darling`, real launcher. One outlier at **15.4 s** in 20 (flagged); the dry run saw 3.0 s once |
| boot, container stopped | **1285 / 1338** (n=20, follow-up) | 1338 / — (n=10) | | after `darling shutdown`; dominated by Darling starting the container (main run 2 vCPU: 1336, n=10) |
| boot, container up, Xvfb down | 211 / 214 | 211 / 212 | 205 / 206 | Xvfb socket wait (50 ms poll) + warm `darling shell` (~105 ms) |
| boot, already booted | 158 / 158 | 158 / 159 | **0.00** | the CLI re-runs the warm `darling shell /bin/sh -c true` on every call |
| shutdown (Xvfb) | 56 / 57 | 56 / 57 | 3.5 / 4.0 | detached waits for Xvfb exit on a 50 ms poll |
| status | 3.6 / 4.3 | 3.6 / 4.6 | 0.00 | |
| install (.app re-copy) | 4.4 / 5.0 | 4.1 / 4.4 | 0.41 / 0.43 | |
| launch, call returns | 159 / 160 | 159 / 161 | 154 / 155 | `darling shell` spawn + pid marker, 50 ms poll |
| **launch → window shown** (log marker, 10 ms poll) | **772 / 838** | **736 / 765** | 701 / 749 | warm launch in an already-used sandbox |
| **first launch in a fresh sandbox** (n=1 each) | **4662** | **3704** | | page cache and dyld cold after the snapshot |
| terminate | 229 / 257 | 221 / 231 | 212 / 222 | `darling shell /bin/kill` (~105 ms) + 100 ms exit poll |
| `darling shell /bin/sh -c true` via the shim | 113 / 131 | 119 / 125 | | shim overhead vs direct: +8 / +16 ms |
| `darling shell /bin/sh -c true` direct | 105 / 127 | 103 / 117 | | `/usr/bin/time`: 8 % CPU, so it is waiting on darlingserver, not computing |
| `darling shell /usr/bin/true` | 117 / 142 | 106 / 117 | | `/bin/true` does not exist in Darling (exits 127) |

No op shows the 400 ms `DRAIN_GRACE` plateau. Poll quantisation is visible: 50 ms in boot,
launch and shutdown, and 100 ms in terminate.

**Zombie leak.** Every launch → terminate cycle leaves one defunct `mldr` process. After 22
cycles, 22 empty-cmdline `mldr` entries remained, against 7–8 Darling service processes in a
fresh sandbox. They hold no CPU and almost no memory, but they do accumulate.

### 3.2 Observe and act (the agent-loop ops)

| op | CLI 2 vCPU | CLI 4 vCPU | lib 2 / 4 | MCP 2 / 4 ⚠ | prototype 2 / 4 |
|---|---|---|---|---|---|
| **screenshot** (1280×800 PNG) | **88.6 / 111** | **72.2 / 78.0** | 67.5 / 65.6 | 91.5 / 83.6 | **4.3 / 3.9** (XGetImage + fast PNG, fresh app) |
| **tap** (call returns) | **108 / 110** | **109 / 111** | 104 / 104 | 105 / 105 | XTest + sync: 0.18 / 0.31 |
| tap → app logged the click | 113 / 115 | 111 / 113 | 104 / 105 | | `xdotool click --delay 0`: ~22 (n=10, includes the log poll) |
| swipe, duration 0.1 s | 112 / 113 | 112 / 116 | 108 / 108 | | the duration is intentional; overhead ~10 ms |
| swipe, default 0.3 s | 322 / 326 | 323 / 327 | | | |
| key (`button escape`) | 19.9 / 20.7 | 19.3 / 19.6 | 15.8 / 15.6 | | |
| type 1 char | 13.6 / 15.4 | 13.5 / 16.6 | 10.0 / 9.4 | | |
| type 10 chars | 72.6 / 79.2 ⚠ | 74.2 / 80.4 ⚠ | 69.0 / 70.1 | 68.9 / 71.2 | XTest send + sync: 0.16 / 0.32 ⚠ (delivery not confirmed) |
| type 50 chars | 335 / 339 ⚠ | 347 / 361 ⚠ | 337 / 341 | | |
| type 100 chars | 660 / 665 ⚠ | 684 / 711 ⚠ | | | |
| logs (200 lines) | 3.4 / 4.3 | 4.2 / 4.7 | 0.02 / 0.05 | 1.3 / 1.4 | |
| `macbox bench`: screenshot | | | 68.0 / 68.8 | | |
| `macbox bench`: screenshot fps | | | 14.3 / 14.5 fps | | |
| `macbox bench`: tap → pixel change | | | 175 / 170 (p95 188 / 193) | | |

Typing fits about **6.5 ms per character plus ~7 ms** (CLI). The clean library numbers give the
same slope, so it is xdotool's `--delay 12`, not CPU. With `xdotool type --delay 0` (⚠ spinning
app), 10 / 50 characters took 3.1 / 5.8 ms on 2 vCPU and 6.6 / 20.4 ms on 4 vCPU. In the clean
follow-up, 20 characters took 7 ms and were delivered exactly.

### 3.3 Where a screenshot's time goes (ladder, 2 vCPU / 4 vCPU, ms)

| step | 2 vCPU | 4 vCPU |
|---|---|---|
| fork/exec floor `/bin/true` | 1.6 | 1.2 |
| `macbox --version` (25 MB binary) | 4.3 | 2.9 |
| ImageMagick start-up (`import -version`) | 4.9 | 4.9 |
| `import -window root rgb:-` (capture + IM pixel conversion, no encode) | 30.3 | 29.7 |
| `xwd -root` (capture, no encode) | 31.6 | 33.1 |
| `import -window root ppm:-` | 43.2 | 37.8 |
| `import -window root png:-` (what macbox runs) | 70.4 | 71.0 |
| ⇒ PNG encode inside ImageMagick (png − rgb) | ~40 | ~41 |
| `convert xwd→png` (encode only, plus IM start-up) | 67.6 | 69.7 |
| `MAGICK_THREAD_LIMIT=1` / `OMP_WAIT_POLICY=passive` import png | 70.8 / 71.4 | 75.7 / 69.8 |
| `macbox … screenshot -o` (full CLI) | 88.6 | 72.2 |
| **prototype XGetImage(root), one connection, fresh app** | **1.5** | **1.3** |
| prototype `png` crate, Compression::Fast | 2.4 (36 KB) | 2.2 |
| prototype `png` crate, Compression::Default | 9.4 (13.1 KB) | 9.6 |
| prototype capture + Fast encode, end to end | **4.3** | **3.9** |
| (same prototype against the spinning app: XGetImage / end to end) ⚠ | 2.9 / 5.9 | 1.1 / 4.3 |
| prototype Fast encode of a noisy full-entropy frame (n=10) | 10.9 (3.07 MB) | 9.4 |
| prototype `Xvfb -fbdir` file read + parse | 0.75 | 1.3 |
| prototype `-fbdir` read + Fast PNG | 2.8 | 2.5 |

- **File IO and syscalls are negligible.** `strace -c` of one CLI screenshot shows 44 ms of
  syscall time, nearly all of it blocked in `wait4` and `futex`/`epoll` waiting for `import`.
  All `read`/`write`/`openat` calls together take < 0.2 ms, and the PNG is 5 KB.
- **perf** (⚠ spinning app on the other core). A `perf record` of 10 runs of `import … png` broke down as libgomp (OpenMP worker
  spin) 21.6 %, libMagickCore 19.2 %, kernel 18.5 %, IM's `png.so` coder 17.8 %, zlib 8.8 %,
  libpng 6.6 %, `ld.so` 2.9 % and libX11 2.2 %. `perf stat` reported 83 ms task-clock at
  0.95 CPUs for a single import.
- **Threading knobs.** The libgomp spin is in worker threads and is not on the critical path:
  the thread-limit knobs changed nothing.
- **What the capture actually costs.** The X server returns the frame in 1–3 ms. The other
  ~25–30 ms of `import rgb`/`xwd` is client-side per-pixel conversion and spawn.
- **Screenshot size.** ImageMagick's PNG is 5,240 B for this mostly flat screen. MCP returns it
  as a 7,504 B JSON response (base64).

### 3.4 Agent loop end to end (screenshot → tap → screenshot → type "hello" → screenshot)

Field cleared before every iteration, n = 20, median / p95 ms:

| path | 2 vCPU | 4 vCPU |
|---|---|---|
| **CLI** (5 `macbox` processes) | **395 / 427** | **358 / 395** |
| **MCP** (one `macbox mcp`, 5 tools/call) | **372 / 392** | **344 / 357** |
| lib-inproc (one process; field not cleared, ≤ ~120 chars) | 364 / 451 | 350 / 395 |
| lib-detached (same) | 360 / 408 | 343 / 385 |
| raw tools, `import png` + `xdotool … --delay 0` | 248 / 291 | 208 / 225 |
| raw tools, `xwd` (no PNG) + `xdotool --delay 0` | 127 / 137 | 107 / 114 |
| projected in-process (3 × 4–6 ms capture+encode, XTest tap + type ≤ 1 ms) | ~15–20 | ~15–20 |
| *with the app spinning (3,500 chars in the field)*: CLI / MCP | 446 / 445 | 417 / 413 |
| **E2B `commands.run` no-op round trip, client side, per call** | **303 / 331** | **305 / 332** |

- **MCP overhead.** MCP is *cheaper* than the CLI by 14–23 ms per 5-op loop, which is the saved
  `macbox` spawn and state load (~3–4 ms per op). The JSON-RPC and base64 cost itself is small:
  `status` through MCP takes 0.3–0.5 ms, and spawn + `initialize` takes 4.9 ms once.
- **The in-process mode does not buy much today.** The time is inside the child processes
  (`import`, `xdotool`), not in macbox.

### 3.5 Where the time goes (CLI loop, 4 vCPU, 358 ms)

```
agent loop 358 ms (in-sandbox)                                   + 5 × 303 ms E2B commands.run if driven per call
├─ screenshot ×3 ........................ 217 ms  ███████████████████████████████████▌ 61%
│   ├─ ImageMagick PNG encode (zlib+libpng+MagickCore) 3×41 = 123  ████████████████████  34%
│   ├─ IM capture + pixel conversion (XGetImage itself ≈1–3) 3×25 = 75  ████████████  21%
│   ├─ import start-up (exec, ld.so, IM init)   3×5  = 15  ██
│   └─ macbox spawn + state load                3×3  = 9   █
├─ tap .................................. 108 ms  █████████████████▋ 30%
│   ├─ xdotool built-in post-click sleep (`click` default --delay 100)   100  ████████████████  28%
│   └─ macbox + xdotool spawn, X work (<1)                                  8  █
└─ type "hello" ......................... ~40 ms  ██████▌ 11%
    ├─ xdotool --delay 12 key sleeps (≈6.5 ms/char)                        33  █████   9%
    └─ macbox + xdotool spawn                                               7  █
Totals: deliberate sleeps 133 (37%) · PNG encode 123 (34%) · capture/convert 75 (21%) · spawns ~40 (11%)
```

The parts were measured separately (ladder §3.3, xdotool rows §3.6), so the sum of 373 is within
noise of the measured 358.

### 3.6 Input: why a tap costs 100 ms

| xdotool invocation (no macbox) | 2 vCPU | 4 vCPU |
|---|---|---|
| `xdotool version` (spawn floor) | 3.1 | 2.7 |
| `mousemove X Y` | 3.9 | 3.5 |
| `click 1` | **105** | **105** |
| `click --delay 0 1` | **4.2** | **3.3** |
| `mousemove X Y click --delay 0 1` | 3.5 | 3.4 |
| `mousemove … mousedown 1 mouseup 1` | 3.1 | 3.1 |

- **The sleep is not work.** strace shows `xdotool` alive for 104 ms (exec 19.632 → exit
  19.737), and `/usr/bin/time` gives it 1 % CPU.
- **The fix is safe on this app** (follow-up, 2 vCPU, 10 attempts each). Every variant registered
  10/10 clicks:
  - default `click`: tap → app event 105–129 ms;
  - `click --delay 0`: 16–27 ms;
  - `mousedown`/`mouseup` with 0, 1, 5 or 10 ms gaps: 17–31 ms;
  - 20 ms gap: 27–46 ms;
  - 40 ms gap: 47–53 ms.
- **Typing with no delay is also safe.** `type --delay 0/1/5/12` delivered the exact 20-character
  string, taking 7, 28, 69 and 148 ms.
- **Missed input is not fully explained.**
  - Clean follow-up, 4,000-character field, app spinning at ~96 %: default CLI taps registered
    **10/10 at every field length** (0, 100, 500, 1,000 and 4,000 characters), at ~110 ms each.
    The exception was the first tap after typing 3,000 characters, which took **7.9 s** while the
    app drained its key backlog.
  - XTest prototype, press and release back to back on one connection: 0 of 5 missed on a fresh
    app.
  - Main run: the prototype missed **20 of 20**, waiting 10 s for each. The final default-delay
    CLI validation tap also never registered, both on the spinning app.

  The likely cause is input queued behind a long typing backlog, but the follow-up did not
  reproduce the misses. Whatever replaces xdotool should **confirm delivery**, for example by
  waiting for a pixel change or an app event, rather than assume it. XTest typing delivery was
  never confirmed in-app.

## 4. Build

| | 2 vCPU | 4 vCPU |
|---|---|---|
| `mac-cc --print-config` (wrapper overhead) | 6.6 | 7.0 |
| `mac-cc` hello.c, compile + link | 79 / 87 | 83 / 95 |
| … compile only (`-c`) / link only | 45 / 46 | 44 / 45 |
| raw `clang-18 -c` of the same file | 35 | 39 |
| `mac-cc` appkit_window.m, compile + link / compile only | 111 / 66 | 122 / 72 |
| demo `hello_appkit.m`, compile + link | 78 | 78 |
| `mac-bundle` | 12 | 13 |
| ccache (`MACBOX_CLANG` → `ccache clang-18`), appkit `-c`: miss (n=1) / **hit** | 104 / **12.6** | 104 / **14.7** |
| ccache on a compile+link call (mac-cc's usual one-shot form) | 82 (no hit possible) | 89 |
| **first mac-cc compile + link in a fresh sandbox** (demo app, n=1 per sandbox) | **0.82 / 2.50 / 2.55 / 2.90 s** | 2.50 / 2.90 s |
| … the same compile repeated straight after (follow-up) | 69–81 ms | |
| `runtime/tests/darwin-bins/run_tests.sh` (n=3, all 9 pass, warm toolchain) | 4.60 s | 4.73 s |
| `cargo build --release -p macbox-cli`, from scratch (context only) | — | 2 m 04 s and 1 m 46 s (two sandboxes) |

- **The wrapper itself is cheap:** about 7–9 ms on top of clang.
- **ccache only helps `-c` compiles.** It saves about 55 ms per unchanged translation unit.
- **The darwin-bins suite is dominated by running the binaries under Darling**
  (`appkit_window` alone takes 2.7 s), not by compiling them. The three suite runs were all
  *after* the toolchain was warm, so they are the same.
- **Cold vs repeated compile.** The first `mac-cc` invocation in a fresh sandbox costs
  **0.8–2.9 s**, against ~70–80 ms warm: clang, lld and Darling's dylibs are not in the page
  cache after the snapshot is restored. Warming them in the template snapshot would remove this.
- ⚠ The mac-cc and ccache rows ran with the spinning app holding one core. Warm compiles of the
  same demo in clean sandboxes (69–81 ms) match the 78 ms figure, so the effect was small.

## 5. Startup: fresh sandbox vs pause/resume vs fork

| path (client wall clock unless noted) | 2 vCPU | 4 vCPU |
|---|---|---|
| `Sandbox.create` | 1.04 s | 1.49 s (verify runs saw 1.2–2.4 s) |
| boot + install + launch + window + 1st screenshot, inside (n=1) | 5.57 s (boot 0.45, launch 0.16, **window 4.66**, shot 0.29) | 4.44 s (window 3.70) |
| ⇒ **fresh sandbox → first screenshot** | **≈ 6.9 s** (create + 5.87 s `commands.run`) | **≈ 6.2 s** |
| `sbx.pause()` with the app running (n=5) | 0.52–0.64 s | 0.57–0.63 s |
| `Sandbox.connect` (resume) (n=5) | **0.46–0.58 s** | **0.45–0.51 s** |
| first screenshot + tap after resume, client (inside) | 0.65–1.21 s (0.33–0.70) | 0.58–0.66 s (0.27–0.35) |
| ⇒ **resume → first screenshot + tap** | **≈ 1.1–1.8 s** | **≈ 1.0–1.2 s** |
| `sbx.fork()` (n=1) / first command in the fork | 3.68 s / 7.04 s | 4.16 s / 5.80 s |

- **Resume keeps the session.** Xvfb, darlingserver and the app survive: after each resume the
  click counter kept going (1, 2, …, 5) and the state file was still valid.
- **The first ops after a resume are slower** than warm ones: 0.27–0.70 s against about 0.18 s.
  The page cache refaults.
- **Fork works but is slow.** The fork kept Xvfb and the app, but it is about 3× slower than a
  fresh create.

## 6. Resources

**Clean** numbers come from the follow-up (2 vCPU, fresh sandbox, `data/2vcpu/followup3/`). CPU
is in % of one core, averaged over each window.

| group | RSS MB | PSS MB | CPU: idle, no app | CPU: app idle, empty field | CPU: CLI loop running (field cleared each step) |
|---|---|---|---|---|---|
| Xvfb | 63–66 | 32–35 | — | 0.0 | 4.1 |
| darlingserver | 26 | 23 | **0.0** | **0.25** | **18.8** |
| mldr, Darling services (launchd, iokitd, …; 7–8 processes) | 155–163 | 60–91 | 0.0 | 0.0 | 0.0 |
| app (mldr `hello_appkit`) | 209–212 | 163–166 | — | 0.05 | 17.1 |
| `macbox` CLI | 7 | 5 | | | short-lived |
| `import` (peak, `/usr/bin/time -v`) | 27.6 max RSS | | | | 95 % of a core for ~0.1 s per shot |
| sandbox `free` used | 333 (no app) / 417 (app) / 429 (loop) MB | | | | |

- **darlingserver.** It is idle when nothing happens, but it uses about a fifth of a core while
  the agent drives the app. Each X event the app handles turns into Mach IPC traffic through it.
  The 1.8–2.9 % "idle" figure from the main run was measured while the app was spinning.
- **The app spin depends on text length** (main run plus follow-up 2). It is triggered by the
  length of the text in the focused `NSTextField`, measured over 5 s windows:

  | field state | app CPU |
  |---|---|
  | empty and focused | 0 % |
  | unfocused | 0 % |
  | 100 characters | 10 % |
  | 500 characters | 93 % |
  | 1,000 characters | 95 % |
  | 2,000 characters | 96 % |
  | 4,000 characters | 96 % |

  The likely cause, not proven, is the caret-blink timer (strace shows a 200 ms wake-up)
  re-laying out the whole string. Once spinning, the app's RSS and PSS grow to 222–225 and
  177–179 MB, and `import` slows from about 70 to 102 ms on 2 vCPU. Taps still register (§3.6),
  but a key backlog can delay the next click by seconds. This is app-side (Darling's Cocotron
  AppKit), not macbox, but a real app with a long text view will hit it. The main-run sample:
  `data/*/raw/res_*.json`.
- **Screenshot payload.** 5,240 B as PNG, 7,504 B as the MCP response.

## 7. Ranked optimisations

Ranking is by expected speed-up of the agent loop × confidence ÷ risk. Each entry says whether
its number was **measured** (here, on a prototype or a validated tool variant) or **estimated**.

| # | change | cost it removes (measured) | expected new cost | risk | evidence |
|---|---|---|---|---|---|
| 1 | **Stop paying one E2B `commands.run` per action.** Keep one stream open: run `macbox mcp` (or `serve`) once, with commands in on stdin and responses out on stdout, or batch a whole step into one call. | **303 ms per action** (1.5 s per 5-action step), 4× the in-sandbox work | one stream message per action (not measured; expect tens of ms) | low: `macbox mcp` exists; MCP adds only 0.3–0.5 ms per call in-sandbox | measured RTT; transport estimated |
| 2 | **`xdotool click --delay 0`** (or `mousedown`/`mouseup`) in `argv::tap` | **100 ms per tap** (tap 108 → ~8 ms; tap → app event 105 → ~22 ms) | ~4–8 ms | low: one argv change, 10/10 clicks registered. But the 100 ms sleep is also today's implicit settle time: a screenshot taken right after a fast tap can show the pre-tap frame. Pair the change with an explicit wait for the frame to change, or for a short fixed settle (~25 ms here) | measured, validated |
| 3 | **Type with `--delay 0`–`1`**, falling back to the current delay if the app drops keys | **6.5 ms per char** (hello: 33 ms; 100 chars: 650 ms) | 0.1–1.4 ms per char | low to medium: delays 0/1/5/12 all delivered exactly here; slower apps may need ≥ 1 ms | measured, validated |
| 4 | **In-process screenshot** in the long-lived macbox process: x11rb XGetImage over the existing socket (works with MIT-SHM off) + `png` encode | **~65–85 ms per shot**, ~200 ms per step (import 70 ms + spawns) | 4–6 ms (Fast, 44 KB) or ~11 ms (Default, 13 KB) | low to medium: two new crates, and PNGs are 2.5–8× bigger than ImageMagick's 5 KB, which costs MCP tokens; Default compression is the sensible middle | prototype measured |
| 5 | **Pause/resume (or a pool of pre-booted paused sandboxes)** instead of create → boot → launch | **~5–6 s** per session start (fresh → first shot 6.2–6.9 s, of which the first window takes 3.7–4.7 s) | resume 0.45–0.58 s + first ops 0.6–1.2 s | low to medium: paused storage and retention; first ops after resume run 2–4× slower | measured (n=5) |
| 6 | **Warm the page cache in the template snapshot**: launch a throw-away AppKit app and run one `mac-cc` build before snapshotting | first launch → window **3.7–4.7 s** vs 0.74 s warm; first mac-cc **0.8–2.9 s** vs ~75 ms | ~0.7–1 s and ~75 ms | medium: depends on what survives the snapshot; not prototyped | estimated from cold vs warm |
| 7 | **`boot` short-circuit**: skip the warm `darling shell` when darlingserver and Xvfb are alive (the CLI path) | **158 ms** per defensive `boot` | ~4 ms (the cost of `status`) | very low | measured (lib-inproc already 0 ms) |
| 8 | **Faster terminate and launch polls**: signal the host pid, or poll at 10 ms instead of 100/50 ms | terminate 221–229 → ~110 ms; launch return −25 ms on average | | low | measured plateaus |
| 9 | **In-process XTest input** instead of spawning xdotool (after #2/#3) | ~3–7 ms per action (spawns) | 0.2–0.3 ms | medium: zero-gap XTest missed 20/20 against a busy app in one run (not reproduced, §3.6), and typing delivery was not confirmed; needs a delivery check | prototype measured, not fully validated |
| 10 | **Persistent process for every op** (MCP or library instead of the CLI) | ~3–4 ms per op (14–23 ms per step) | 0 | none: it already exists; prefer `macbox mcp` | measured |
| 11 | **ccache** for mac-cc, with separate `-c` and link steps | ~55 ms per unchanged TU (66–72 → 13–15 ms) | | low, but no gain for one-shot compile+link calls, which is how mac-cc is used today | measured |
| 12 | `Xvfb -fbdir` framebuffer read / XShm | after #4: only ~0.5–2 ms per shot (fbdir read 0.75–1.3 ms vs XGetImage 1.1–2.9 ms) | | medium: needs a new Xvfb flag and a file mapping, or MIT-SHM, which Darling's IPC namespace breaks | prototype measured; low value |
| — | **Not worth doing** | | | | |
| | `MAGICK_THREAD_LIMIT=1` / `OMP_WAIT_POLICY=passive` | 0 (70.8 / 71.4 vs 70.4 ms) | | | measured |
| | Bigger sandbox (4 vCPU vs 2) | the loop improves only 395 → 358 ms (−9 %) | | | measured; the loop is bound by sleeps and spawns |
| | Fork for fan-out | fork 3.7–4.2 s + first command 5.8–7.0 s, slower than create | | | measured (n=1) |

**Combined (projection).** #2 + #3 + #4 inside one persistent process would cut the *tool cost*
of a step from 358–395 ms to about **20–30 ms**: three screenshots at ~4–11 ms each, plus tap and
type at ~1–8 ms. Add whatever settle time the app needs (tap → event ~22 ms here) so screenshots
are not stale.
The partial version with raw tools was measured at 208–248 ms (`import` + `--delay 0`), and the
version that also drops the PNG encode at 107–127 ms (`xwd` + `--delay 0`). #1 removes a further
~1.5 s per step for a remote agent. #5 turns about 6–7 s of session start into about 1–1.5 s.
Watch for app-side CPU spin (§6); it can cost more than any of these.

## 8. Caveats and gaps

- These are E2B Firecracker VMs on shared hosts. The spread is in the JSON (sd, min–max), and
  no cross-host ratios are claimed. The 2 vCPU and 4 vCPU columns are separate sandboxes, not
  the same host.
- Some numbers rest on few samples, and their n is stated:
  - n=1: first-launch cold window, cold-start breakdown, fork, first mac-cc per sandbox;
  - n=3: first-ever-prefix boot on 4 vCPU;
  - n=5: pause/resume;
  - n=10: stopped-container boot on 4 vCPU.

  On 2 vCPU both cold-boot tiers have n=20 (follow-up).
  p95 is quoted only where n ≥ 20.
- Lib-mode loop numbers ran with ≤ ~120 characters in the field, where the app uses about 10 %
  CPU. The clean CLI and MCP loops ran with the field empty.
- The `macbox bench` `ui_tree` scenario is unsupported on darling, as documented. Its `launch`
  measures the call returning, not the first frame.
- The `resources` phase did not catch the short-lived `import`/`xdotool` processes in its group
  totals; their per-call costs come from `perf stat` and `/usr/bin/time -v`.
- Not measured:
  - the latency of a streaming transport into E2B (#1);
  - `darling shell` internals: setuid prevents strace;
  - PSS of short-lived processes.

## 9. Reproduce

The scripts are in `research/perf/harness/`. Node scripts need the `e2b` SDK and `E2B_API_KEY`.

- `e2b/build.mjs`: builds `macbox`, `perf_lib` and `xperf` in release mode in a 6g sandbox.
- `e2b/run.mjs <template> 20 2`: runs the main suite: `bench_cli.sh`, `mcp_drive.py`,
  `profile.sh`, `perf_lib`, `macbox bench`, the fbdir prototype, then pause/resume and fork.
- `e2b/followup.mjs`: click and type validity against the press-release gap, and the app CPU
  against field length.
- `e2b/loop.mjs <template>`: the clean agent-loop comparison.
- `e2b/followup3.mjs`: clean resources, the cold-boot tiers at n=20, click registration against
  field length, and mac-cc cold vs repeat.
- `analyze.mjs`: turns one run's raw output into `summary.json`.
- `tables.mjs`: prints the 2-vCPU vs 4-vCPU tables.
