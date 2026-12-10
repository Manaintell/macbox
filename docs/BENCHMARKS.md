# macbox benchmarks

> The numbers in this file are measurements on specific hardware. They are not guarantees.
> Compare ratios only between backends measured **on the same host**.

`macbox bench` measures how fast an agent can drive a device backend: boot, status, install,
launch, screenshot latency and throughput, tap-to-pixel-change latency, UI-tree fetch, and builds.
The code is in `crates/macbox-bench`. The design comes from `docs/research/bench-methods.md` and
§2 of `docs/research/kvm-bench-design.md`. This doc covers only what v1 implements; see "Not
implemented yet" below.

## Methodology

The method follows [hyperfine](https://github.com/sharkdp/hyperfine)
(docs/research/bench-methods.md:21-28, 84-87). For each scenario:

1. Run **W warmup runs** (`--warmup`, default 1). Their results are discarded, but their errors
   are still recorded.
2. Run **N measured runs** (`--runs`, default 10). Use 20 or more if you want p95.
3. Before **every** run, warmup or measured, run that scenario's **prepare** step, as in
   hyperfine's `--prepare`:

| scenario | prepare (untimed) | timed span |
|---|---|---|
| `boot` | `shutdown()` | `boot()` returns. This is a cold boot, or a snapshot restore if the backend is configured to restore one. |
| `status` | none | `status()` returns |
| `install` | none | `install(artifact)` returns. The trait has no uninstall, so every run after the first is a re-install. |
| `launch` | `terminate(bundle_id)` | `launch(bundle_id)` returns. This is the backend's own idea of "launched", not the first frame. |
| `screenshot` | none | one `screenshot()` |
| `screenshot_fps_<S>s` | none | back-to-back `screenshot()` calls for S seconds. The value is captures per second. |
| `tap_to_pixel_change` | press `home` (best effort), then wait until two consecutive screenshots are byte-identical, for up to 5 s | from just before `tap()` until the end of the first screenshot whose bytes differ from the baseline, with a 10 s budget |
| `ui_tree` | none | `ui_tree()` returns |
| `build_clean` | `rm -rf .build xtool` in the project | `macbox_build::build()` |
| `build_incremental` | none | `macbox_build::build()` with no source change, i.e. a no-op rebuild |

The timer is monotonic (`tokio::time::Instant`, the same as `std::time::Instant`). Raw samples
are kept in the JSON in nanoseconds.

Statistics, from `macbox_bench::stats`:
- **median, mean, min, max, and the sample standard deviation** (n − 1).
- **p95**, by nearest rank. It is reported only when n ≥ 20; otherwise it is `null` in the JSON
  and `—` in the table. p95 is a macbox addition; hyperfine does not report it.
- **Outliers**: a run is an outlier when its modified Z-score, `|x − median| / MAD`, is greater
  than 1.4826 × 10. This is hyperfine's rule, checked against `src/outlier_detection.rs` and
  `modified_zscores_f64`. A MAD of 0 is replaced by ε, as hyperfine does. Outliers are
  **flagged, never dropped**.
- **Warnings** are added to a scenario when:
  - more than 10% of its runs are outliers;
  - stddev/mean is above 0.2;
  - a polling scenario's median is less than 3 × the poll resolution.

Failures:
- A failed run is listed under *Errors* and left out of the statistics.
- A scenario stops after 3 failures in a row.
- When the backend returns `Unsupported`, or a tool is missing, the scenario is **skipped**, and
  the reason is shown.
- A missing input also skips the scenario. The inputs are the artifact, bundle id, tap point and
  project dir.
- If `shutdown()` is unsupported, `boot` is skipped. Timing an idempotent `boot()` on a device
  that is already running would report a meaningless "boot" time.

Every run has a timeout: 1 h for boot, 31 min for builds, 10 min for install, 5 min for launch,
the window plus 60 s for screenshot fps, 75 s for tap-to-pixel-change, and 1 to 2 min for the rest.

### Known limitations (read before quoting numbers)

- **`tap_to_pixel_change` compares encoded bytes, not pixels.** It hashes each screenshot
  (FNV-1a over the JPEG or PNG bytes) and treats any byte change as a pixel change, so encoder
  noise, a blinking cursor or a status-bar clock tick can trigger early detection. The value
  is an upper bound: the change happened within one screenshot duration before it. That
  duration is reported as `resolution`. The 10 s budget includes the `tap()` RPC, so a backend
  whose single screenshot takes longer than 10 s always fails this scenario. The research harness (tap-latency.py: grayscale
  129×280 diff, histogram bins ≥ 20 > 2000) is **not** implemented here.
- `launch` measures the RPC, not the time to the first frame or the time until the app is
  fully drawn.
- `install` measures a re-install for every run after the first.
- Clean builds of Cargo projects are skipped. The cargo target dir can be relocated
  (`CARGO_TARGET_DIR`, workspaces), so the bench does not guess what to delete.
- `process_rss_kb(pid)` reads `VmRSS` from `/proc/<pid>/status` and works on Linux only.
  VmRSS includes shared memory (RssShmem); PSS is not measured yet.

## How to run

```sh
# one backend, 20 runs (enables p95), JSON results (+ results.md next to it)
macbox bench --backend vphone --runs 20 --out results.json

# inputs for the scenarios that need them; without --scenario the default set plus every
# scenario whose input is given runs
macbox bench --backend vphone --runs 20 --warmup 2 \
  --artifact examples/hello-ios/xtool/Hello.ipa --bundle-id com.example.hello \
  --tap 200,400 --project examples/hello-ios --out vphone-tcg.json

# pick scenarios (repeatable and/or comma-separated)
macbox bench --backend sim --scenario screenshot,ui-tree --scenario screenshot-fps:10

# Electron: --artifact is installed and launched once first, so the app is on screen
macbox bench --backend electron --artifact dist/linux-unpacked --scenario screenshot,ui-tree,tap --tap 100,100

# compare saved reports (no backend needed)
macbox bench --compare vphone-tcg.json sim.json --markdown compare.md
```

`macbox bench` exits 1 when any scenario failed (skipped scenarios do not count). For vphone it
records the QEMU version when the launch plan names the binary (direct launch mode). `macbox
bench --help` lists every flag. From Rust:

```rust
let env = macbox_bench::EnvInfo::detect(backend.name()).await;
let cfg = macbox_bench::BenchConfig { runs: 20, ..Default::default() };
let report = macbox_bench::run(backend, &cfg, &env).await;
std::fs::write("results.json", macbox_bench::to_json(&report))?;
std::fs::write("results.md", macbox_bench::to_markdown(&report))?;
```

Each report records:
- the backend name;
- the host: OS, arch, CPU model, logical CPUs, memory and kernel;
- the macbox version, plus the git sha when it is built from a checkout or with
  `MACBOX_GIT_SHA` set;
- the QEMU version, when the caller supplies it (`macbox bench` does for vphone in direct launch mode);
- free-form notes, which you should use for the instance type, power source and other load.

## How to compare

Save one `results.json` per backend, then render them side by side with
`macbox_bench::compare_markdown(&[a, b, ...])` (load each file with `macbox_bench::from_json`).
Whether the CLI wraps this in a subcommand is defined in `crates/macbox-cli`.

- There is one column per backend. Each cell shows the median, the p95 when there is one, and n.
- Ratio columns (`X / first`) are added **only when every report has the same host
  fingerprint**: OS, arch, CPU model, CPUs, memory and kernel. Otherwise the table says the
  hosts differ and shows no ratios.
- No significance test is applied. Read a ratio near 1.0 with stddev/MAD in mind.

For a fair TCG-vs-KVM comparison:
- run both backends on the **same machine** in the same session, one VM at a time;
- use the same VM bundle;
- run on AC power (on battery a Mac is about 40% slower, docs/research/kvm-bench-design.md:47).

## Honest-reporting checklist

Before publishing a number, confirm all of these:

- [ ] The raw `results.json` is linked, not just the table.
- [ ] Host, CPU, memory, kernel, power source and instance type are stated, plus any other VMs
      or jobs running on the host (vphone-linux calls its own numbers "indications, not
      benchmarks" because other VMs shared the host).
- [ ] macbox git sha, QEMU version/branch, iOS version and VM bundle are stated.
- [ ] N and W are stated. p95 is quoted only when N ≥ 20.
- [ ] The median is the headline number, with the spread (mean ± sd or min–max) next to it.
- [ ] Outliers are counted and explained, and none were dropped.
- [ ] Skipped and failed scenarios are listed with their reasons, not left out.
- [ ] Cold and warm states are stated: first launch after boot vs warm launch, and empty vs
      populated shader caches. The cold Safari launch was about 87 s against 3–8 s warm
      (bench-methods.md:96-102).
- [ ] Latency numbers carry their resolution. For tap-to-pixel-change this also includes the
      byte-change limitation above.
- [ ] Cross-host numbers are never presented as ratios.
- [ ] KVM rows say which tier or host they ran on. iOS under KVM is unproven past launchd on
      non-Apple arm64 (bench-methods.md:92).
- [ ] For each scenario, say whether the number was measured on real hardware or comes from a
      fake or mock backend.

## Not implemented yet (in the research design, not in v1)

These items are in the research design but not in v1:
- interleaving runs across targets;
- bootstrap confidence intervals;
- grayscale pixel-diff thresholds and noise-floor calibration;
- host fingerprint hashing;
- `host_idle` CPU split and PSS;
- `guest_cpu` (guestbench);
- `restore` (no snapshot mechanism has been verified);
- `transport_rtt`;
- parallel throughput.

## Runs

| id | date | host (cpu, cores, RAM) | instance type | OS / kernel | power | backend | N / W |
|----|------|------------------------|---------------|-------------|-------|---------|-------|

## Versions

| run id | macbox (sha) | vphone-linux | QEMU (branch, version) | iOS | Xcode / sim runtime |
|--------|--------------|--------------|------------------------|-----|---------------------|

## Results

| scenario | backend | n | median | p95 | mean ± sd | min – max | outliers | unit | run id |
|----------|---------|---|--------|-----|-----------|-----------|----------|------|--------|

## Same-host comparisons

<!-- paste compare_markdown output; only reports with identical host fingerprints get ratios -->

## Skipped / caveats

<!-- e.g. boot: shutdown unsupported on backend X; tap_to_pixel_change: JPEG byte noise -->
