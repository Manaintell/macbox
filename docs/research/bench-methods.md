# bench-methods

This is read-only design research for a macbox benchmark suite across three targets: (a) Linux TCG, (b) ARM64 KVM and (c) a real Mac or Simulator. No files were changed.

Most of what we need already exists for (a). The vphone-ios-runner perf/ scripts and vphone-linux tools/ already measure:
- boot to vphoned up (bench.sh)
- phase timings to WDA ready (vphone-ci-run.sh writes timings.json)
- QEMU CPU per thread class (cpu-split.py)
- guest CPU work (guestbench: a warmup run, then N runs and the median)
- input-to-change latency (tap-latency.py and switch-latency.sh, which diff downscaled grayscale QMP screendumps)
- frame rate (scroll-measure.sh, from reims-vgpu stats)
- app install time (jobapp.sh)
- typing responsiveness (type-bench.mjs)
- snapshot timings (CRIU dump and restore, Podman checkpoint)

What is missing:
- **Resolution:** most timers count whole seconds and poll every 5 to 10 s.
- **Statistics:** n is usually 1 to 4, and there is no p95, outlier check or machine-readable schema across targets.
- **Memory:** no QEMU RSS or PSS measurement exists anywhere in the checkouts.

The statistical method can follow hyperfine:
- warmup runs
- a per-run `--prepare` step (for example, restoring a cold or warm state)
- at least 10 runs
- mean, stddev, median, min and max, plus outlier detection with a modified Z-score (MAD)
- JSON plus a markdown table

p95 is not something hyperfine reports. It is my own design addition, and only meaningful with N≥20.

Snapshot restore timing can reuse WSM's QMP pattern: `stop`, `migrate`, poll `query-migrate`; then wall clock until `query-status` reports running and the first app-level probe answers. QEMU's MigrationInfo gives `total-time`, `downtime` and `setup-time` in ms. None of this is proven on the vphone machine; the vphone runner used CRIU for snapshots.

Target (b) is blocked or unknown for every metric. iOS under KVM on Axion got only to launchd before a SEP panic. A timebase fix was validated only under TCG, so "KVM itself stays untested past launchd".

Target (c) has almost no measurement method in the sources. The only data point is the GitHub macos-26 Simulator run: boot 107 s, WDA build 278 s, WDA start 83 s.

## Facts

- **existing harness: boot-to-ready**: bench.sh boots a qcow2 overlay of the reference VM, which stays untouched. It polls vphoned GET /v1/health over vsock port 1339 every 5 s, using whole-second `date +%s`, and records vphoned_up_s. The boot-time resolution is therefore about 5 s.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/bench.sh:28-32,34,42-57_
- **existing harness: bench.sh output**: bench.sh writes runs/NAME/{bench.log,serial.log,idle.json,guestbench.txt,result.json}. result.json has the keys vphoned_up_s, idle_pct_core, idle_vcpu_s, idle_gpu_children_s and guestbench_median. It also records SMP, MEM, LP threads, the QEMU binary, the cache dir and the host loadavg in the log header.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/bench.sh:11,36,67-76_
- **existing harness: cold vs warm caches**: Each run gets cold GPU shader caches (a fresh empty HOME) unless CACHE is given. run-all.sh copies cache-ref for each warm run (fresh_cache) so that warm runs start from identical state. Its campaign steps are base-cold, base-warm, trim, smp-N, pin, thp, asid A/B/C and pgo.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/bench.sh:7-8,24-26; perf/run-all.sh:3-18,26,32-35_
- **existing harness: phase timings**: ci/vphone-ci-run.sh marks phases with whole-second offsets from t0 and writes $VPHONE_WORK/timings.json, including keys like wda_ready_s and tests_done_s. job48.sh reads those keys.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/ci/vphone-ci-run.sh:10,27,29,42-51; perf/c48/job48.sh:22-23,35-39_
- **existing harness: host CPU split**: cpu-split.py samples utime+stime of every thread of the QEMU process and its child processes from /proc/<pid>/task/<tid>/stat twice, SECONDS apart. It splits the CPU-seconds into vcpu (thread name contains 'TCG'), qemu_other and gpu_children (lavapipe), and reports % of one core. This needs QEMU started with -name ...,debug-threads=on.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/cpu-split.py:2-4,27-43,49-58; perf/bench.sh:37_
- **KVM pitfall in cpu-split**: Upstream QEMU names vCPU threads 'CPU %d/KVM' under KVM and 'CPU %d/TCG' under MTTCG. cpu-split.py classifies only names containing 'TCG' as vCPU, so on target (b) it would count all vCPU time as qemu_other. The vphone QEMU fork's thread names were not checked.  
  _source: https://gitlab.com/qemu-project/qemu/-/raw/master/accel/kvm/kvm-accel-ops.c (line 72); https://gitlab.com/qemu-project/qemu/-/raw/master/accel/tcg/tcg-accel-ops-mttcg.c (line 134); sarut0bi_vphone-ios-runner/perf/cpu-split.py:54_
- **existing harness: in-guest CPU benchmark**: guestbench is a deterministic C workload with fixed seeds and iteration counts. Its phases are indirect branches, malloc churn, memcpy, syscalls, file I/O, mmap/munmap, CoreFoundation, Neon matmul and 4 threads on one mutex.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/tools/guestbench/guestbench.c:1-10_
- **existing harness: guestbench runner**: run.py uploads the binary through vphoned files.write and runs it as a one-shot launchd job (services.load). vphoned's process.spawn runs only launchctl, log and ps. It does one uncounted warmup run, because the first run after boot pays for paging the binary in, then N runs (default 3), and prints the per-phase median. Each run line carries busy=, the guest CPU used by other processes meanwhile, measured through processes.list.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/tools/guestbench/run.py:2-8,74-78,80-129,131-147_
- **existing harness: input-to-photon**: tap-latency.py works over QMP only. It takes a base screendump, sends input-send-event abs x/y scaled to 0..32767 and a left button down/up, then screendumps every 0.25 s. First change is when sum(ImageChops.difference(...).histogram()[20:]) > 2000 on grayscale images downscaled to 129x280. Settled is when two shots 0.5 s apart differ by less than 300. It uses PPM because it is not compressed on QEMU's main thread, which holds the lock the vCPUs need. It then presses Home (middle click) and waits for settle.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/tools/tap-latency.py:2-6,34-37,43-64,72-91_
- **existing harness: app switch latency**: switch-latency.sh fires vphoned apps.launch {bundle_id[,url]} in the background. It polls QMP PNG screenshots about every 0.3 s for up to 180 s, using the same diff threshold (histogram[20:] > 2000 at 129x280), and reports the first change and when the RPC answered.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/tools/switch-latency.sh:2-5,8-33_
- **existing harness: frame rate**: scroll-measure.sh opens Settings, retrying the tap until screen-changed.py sees a difference, and does warm-up swipes. It then swipes for about 15 s while parsing reims-vgpu stats lines (REIMS_VGPU_STATS=1: guest frames/s, max gap ms) into the average fps and worst gap, plus vCPU busy % from thread-cpu.py.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/tools/scroll-measure.sh:2-5,15-37_
- **existing harness: QMP control**: qmp.py provides shot (screendump png), tap, swipe X0 Y0 X1 Y1 [MS [STEPS]], home (middle click becomes Cmd+H) and key (send-key qcode) on a 1290x2796 display mapped to 0..32767.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/tools/qmp.py:4-8,16,42-46,56-87_
- **vphoned screenshot / script.eval**: screen.screenshot with params {} returns a base64 JPEG, and clients call it with timeout=60. script.eval takes {source, timeout_ms} and runs JavaScriptCore with an Objective-C bridge in a fresh process per call. Loading XCTestCore in it gets the process killed with signal 9.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/docs/APP-DEVELOPMENT.md:140; tools/window/vphone-window.py:326; sarut0bi_vphone-ios-runner/ci/wda-up.sh:104,151; sarut0bi_vphone-ios-runner/docs/03-webdriveragent.md:18,59_
- **existing harness: app install**: jobapp.sh times install-ipa.js (vphoned signs the IPA in the guest) with bash SECONDS (1 s resolution), writes 'install rc= install_s=', then runs testapp.mjs and records total_ms and steps. SYNC_N/SYNC_DIR start N jobs' apps together for load tests.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/c48/jobapp.sh:2-4,17-23,34-45_
- **existing harness: responsiveness probe**: type-bench.mjs types a 20-character string through WDA at a set frequency (60/30/15/10 keys/s), 8 tries per rate, and reads it back. It prints JSON per rate: exact, kept_mean, kept_min and call_ms_median.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/c48/type-bench.mjs:1-8,32-50_
- **existing harness: throughput**: par48.sh starts N job48.sh instances 2 s apart (CID 100+i, port 8300+i) and reports batch seconds, jobs/h = n*3600/batch and the host loadavg.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/perf/c48/par48.sh:2,6-10_
- **baseline numbers (a) TCG**: On c4d-standard-16, WDA was ready after job start in 141-152 s on the reference VM and 110-117 s on the slimmed VM. A native app install took 9-11 s under 6-job load and 7.2-7.8 s from a snapshot. Typing exceeded 15 keys/s only with dropped keys. A 1 GHz counter under TCG left results unchanged.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/docs/04-measurements.md:89-96,197,253-264,274,346-351_
- **snapshot restore (vphone, CRIU)**: With CRIU on the whole QEMU process (needs VPHONE_VSOCK_DETACH), QMP stop + criu dump took 8-10 s (about 11 GB), and criu restore + QMP cont took 2.7 s. With Podman checkpoint, one restore took 7.2-8.5 s; parallel restores slow each other (7.3/19.2 s; 7.2/45.6/45.8 s). criu-try.sh times these with date +%s.%N and bc.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/docs/04-measurements.md:182-197,210-221; perf/gcp/criu-try.sh:46-67_
- **snapshot restore (QMP migrate pattern, from WSM, not vphone)**: WSM saves with QMP stop, migrate-set-parameters downtime-limit 600000 and migrate, then polls query-migrate every 100 ms until completed/failed/cancelled, with a 120 s timeout. It records migrate_s, drain_s and sync_s. Restore launches QEMU with -incoming file:..., then measures wall clock until query-status reports 'running' and then until the first SSH succeeds. It reports the median of 5: suspend 1.7 s, resume to SSH 2.0 s (1.8-2.3).  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/HemantKArya_WSM/crates/wsm-core/src/suspend.rs:77-110; src/suspend_resume.py:31-60; RESULTS.md:497-499_
- **QEMU MigrationInfo fields**: query-migrate returns status, ram stats (transferred, mbps since 1.6, dirty-pages-rate, downtime-bytes), total-time in ms since start (the total once ended), downtime in ms (present only when migration finishes), expected-downtime while active, and setup-time in ms before iterations begin. The migrate channel types are socket, exec, rdma and file. A mapped-ram capability exists. snapshot-save and snapshot-load are jobs: completion must be read from job commands/events, and the guest CPUs stop during snapshot-load.  
  _source: https://gitlab.com/qemu-project/qemu/-/raw/master/qapi/migration.json (lines 18-53, 200-229, 517, 1300-1305, 2010-2030, 2081-2100)_
- **QEMU query-status**: query-status returns {running: bool, status: RunState}. This is the 'vCPUs running' marker used for restore timing.  
  _source: https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html_
- **memory RSS**: VmRSS = RssAnon + RssFile + RssShmem. VmHWM is the peak RSS. RssShmem includes shared anonymous and tmpfs mappings, which matters if guest RAM is in /dev/shm or memfd. smaps_rollup holds the per-mapping smaps fields summed. Pss divides each page by the number of sharers, so it is the fair measure when several VMs share a backing file. No script in the checkouts reads VmRSS, VmHWM or smaps_rollup.  
  _source: https://docs.kernel.org/filesystems/proc.html (section 1.1, Table 1-2); grep -rn 'VmRSS|smaps_rollup|VmHWM|maxrss' over /private/tmp/claude-501/s/289008262194/scratchpad/src returned nothing_
- **memory: the one prior data point**: WSM reports idle host CPU over 30 s and a QEMU working set of 2,123 MB as acceptance items, with a 2 GiB guest.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/HemantKArya_WSM/RESULTS.md:503_
- **hyperfine methodology**: hyperfine does at least 10 runs and estimates a run count targeting about 3 s. -w/--warmup adds unmeasured runs for warm caches, and -p/--prepare runs a command before each run for cold caches (e.g. drop_caches, or make clean for build benchmarks). Commands run without a shell by default (--shell=none), and --setup/--prepare/--conclude/--cleanup always run through a shell. It exports markdown tables and JSON. It does statistical outlier detection to catch interference and caching effects.  
  _source: https://raw.githubusercontent.com/sharkdp/hyperfine/master/README.md (lines 19, 36, 56-79, 112-133, 274)_
- **hyperfine outlier rule and JSON**: An outlier has a modified Z-score (MAD-based, Iglewicz and Hoaglin) above 1.4826*10. Per-run JSON records time_wall_clock, time_cpu, time_user, time_system, memory_peak_resident (optional), hardware counters and exit_code.  
  _source: https://raw.githubusercontent.com/sharkdp/hyperfine/master/src/outlier_detection.rs (lines 1-11); https://raw.githubusercontent.com/sharkdp/hyperfine/master/src/benchmark/measurement.rs (lines 76-104)_
- **comparable tool: tart benchmark**: Tart's benchmark tool runs the same command on a 'local' (host) executor and on Tart VM executors with disk option variants. An optional --prepare command (e.g. 'sudo purge && sync') runs before each benchmark. The Xcode benchmark is a pinned XcodeBenchmark commit, and the duration is parsed from its output.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/tart/benchmark/README.md:16; internal/executor/initializer.go:18-50; internal/command/xcode/xcode.go:27,50-68,82-96; internal/command/xcode/benchmarks.go:8-12_
- **comparable tool: Android launch metrics**: Android separates cold, warm and hot starts. TTID is time to the first frame and is reported by the system. TTFD needs an app-side reportFullyDrawn signal. `am start -S -W` prints ThisTime, TotalTime and WaitTime. This is a useful model for a macbox 'first pixel change' vs 'app-signalled ready' launch metric.  
  _source: https://developer.android.com/topic/performance/vitals/launch-time_
- **target (b) ARM64 KVM status**: On c4a-highmem-96-metal (Axion), the linux-aurora-kvm kernel booted and QEMU needed VPHONE_TARGET_PAGE_BITS=12. iOS under KVM reached launchd and then hit a SEP panic because CNTFRQ is 1 GHz, not 24 MHz. A timebase fix exists on a local, unpushed branch and was validated only under TCG with VR_CNTFRQ: 'KVM itself stays untested past launchd'. One Axion core emulates about 30% slower than one Turin core under TCG.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/docs/04-measurements.md:276-287,304-306,355-356,373_
- **target (c) Mac Simulator data point**: The GitHub macos-26 Simulator (iPhone 17 Pro Max, iOS 26.2) passed 29/35 of the Safari suite in 558 s, plus boot 107 s, WDA build 278 s and WDA start 83 s.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/sarut0bi_vphone-ios-runner/docs/04-measurements.md:24_
- **noise sources to control**: Measured sources of variance:
- Single boots vary a lot, because of other host work and iOS background activity.
- GPU shader caches: with cold caches both stacks are held to about 20 fps.
- The guest display refresh rate.
- Concurrent jobs and host load.
- The first launch after boot (cold Safari about 87 s vs 3-8 s warm).
vphone-linux calls its own numbers 'indications, not benchmarks', because other VMs ran on the host at the same time.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/docs/PERFORMANCE.md:11-13,158-165; sarut0bi_vphone-ios-runner/docs/04-measurements.md:29,137-149_
- **build benchmark inputs**: xtool dev build -c debug|release [--ipa] needs no Apple ID. It runs swift build with --scratch-path .build and writes <pkg>/xtool/<Product>.app or .ipa. 'make clean'-style prepare commands map to removing .build and xtool/ for clean builds; incremental builds touch one source file between runs.  
  _source: /Users/krishnabenna/mac-template/docs/research/xtool.md:3,35,39,74; https://raw.githubusercontent.com/sharkdp/hyperfine/master/README.md (line 79)_

## Unknowns

- Whether any metric can be measured on target (b): iOS under KVM has not booted past launchd, and the timebase fix is local and unpushed (04-measurements.md:284-287,304,356).
- What the vCPU threads are called in the vphone QEMU fork under KVM; only upstream ('CPU %d/KVM') was checked.
- Whether QMP migrate to file:, -incoming or snapshot-save/snapshot-load works on the vresearch101 machine with reims-vgpu, vhost-vsock and lavapipe state. vphone used CRIU instead, and the vsock device needs VPHONE_VSOCK_DETACH even for that.
- Whether query-migrate on the incoming (restore) side reports a useful total-time. WSM measured restore by wall clock plus query-status instead.
- How to measure on the real Mac or Simulator: boot-to-ready, install and launch timing (simctl), screenshot capture, and QEMU-equivalent RSS (e.g. footprint for Simulator processes). No sources were read for these.
- What XCTApplicationLaunchMetric measures and the default iteration count of XCTMeasureOptions: the Apple page returned no content, so this is unverified.
- The resolution of screen.screenshot's JPEG, whether it accepts quality or format params, and its per-call latency (needed for screenshot fps). Only 'timeout=60' clients were seen.
- Screenshot throughput has never been measured for QMP screendump (PPM/PNG), vphoned screen.screenshot or WDA GET /screenshot. The only old data point is 58-73 s per screenshot on a 4-thread laptop (04-measurements.md:79), with the method unnamed.
- Clean and incremental xtool/swift build times: never measured in any source read.
- Whether hyperfine's memory_peak_resident (master branch) is in released versions, and which version macbox would pin.
- Whether pixel-diff thresholds (2000/300 at 129x280, histogram bins >=20) transfer to the Simulator and to JPEG sources, where compression noise may raise the floor.

## Recommendation

Build one runner, `macbox bench`, around a per-target driver interface with these methods: boot, ready_probe, snapshot, restore, install, launch, tap, screenshot and host_pid. Every metric should go through a hyperfine-style loop:
- W warmup runs (default 1; guestbench already discards its first run).
- An explicit --prepare per run: restore a fixed cold or warm state, and copy cache-ref as run-all.sh fresh_cache does.
- N measured runs (default 10; 20+ if p95 is reported, and p95 is our own addition, not hyperfine's).
- Report n, median, mean, stddev, min, max and p95, plus outliers flagged by modified Z-score above 1.4826*10 as in hyperfine.

Emit `results.json` with one record per run (raw times, host load, target, git SHAs of QEMU/guest/macbox, SMP/MEM/GFX_MODES, cache state, busy= guest load) and render `results.md` from it.

Metrics and the methods to reuse:
1. **Boot to ready.** Use bench.sh's health poll, but use monotonic ns timers and poll every 0.2-0.5 s instead of `date +%s` with 5 s sleeps. Record phase marks like timings.json: qemu_spawn, vphoned_health, unlocked, wda_ready.
2. **Snapshot restore.** For TCG, keep the proven CRIU and Podman path (criu-try.sh timing). Add a QMP path: stop, migrate file: (try the mapped-ram capability), then record query-migrate total-time, downtime and setup-time. For restore, measure wall clock from spawn with -incoming until query-status running, then until the first vphoned health and the first WDA /status, as WSM does. Run the QMP path only after verifying that vphone's devices migrate.
3. **Install and launch.** Time install-ipa as jobapp.sh does, but in ms. For launch, time from apps.launch or a tap to the first screen change (switch-latency/tap-latency diff) and to 'settled', mirroring Android's TTID/TTFD. Optionally add an app-side 'ready' signal from a test app. Report cold (first after boot) and warm separately.
4. **Input to photon.** Reuse tap-latency.py: QMP input-send-event, PPM screendump, grayscale at 129x280, diff above 2000 = changed. Its 0.25 s poll period plus screendump cost sets the resolution; record the measured screendump latency alongside and report latency ± one poll interval. Calibrate the diff thresholds per target and source (QMP PPM, vphoned JPEG, WDA PNG, Simulator screenshot).
5. **Screenshot fps.** Do K back-to-back captures per source and report captures/s and the per-call latency distribution. For true guest fps, reuse scroll-measure.sh's REIMS_VGPU_STATS parsing.
6. **Guest CPU.** Use guestbench/run.py as is (deterministic, warmup, per-phase median, busy=). For the Mac or Simulator, build the same guestbench.c natively.
7. **Host cost.** Extend cpu-split.py to treat both 'TCG' and 'KVM' thread names as vCPU. Sample /proc/<pid>/status (VmRSS, VmHWM, RssAnon, RssShmem) and smaps_rollup Pss at idle and peak; Pss matters when overlays or shm are shared.
8. **Builds.** Use the tart/hyperfine pattern: the same command on host vs VM, with --prepare 'rm -rf .build xtool' for clean builds and a touch of one file for incremental builds, on a pinned fixture package.
9. **Load scaling.** Use par48.sh-style N parallel jobs and report jobs/h.

Gate target (b): until iOS gets past launchd under KVM, run only the subset that does not need iOS (QEMU spawn, guestbench-like workloads in any arm64 guest, RSS) and record the iOS metrics as 'not runnable'. For target (c), one targeted research pass is needed on simctl boot, install, launch and screenshot timing and on memory measurement before its driver can be designed.
