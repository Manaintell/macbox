# Next-generation stack for macbox: what the research says, and what to build

Written 2026-12-10. Read-only research: nothing here was built or run except for downloading
and grepping public files (kernel config, papers, Darling source). All numbers come from the
cited source. Where a source was read only as an abstract, it says so, and only abstract claims
are used from it. "Repo" citations are paths in this repository.

Target environment (from the brief and the repo): E2B Firecracker microVMs, x86_64, 2-4 vCPU,
4-6 GB, no KVM, no kernel modules. Darling (darlingserver + mldr) on Xvfb is the verified
runtime (docs/STATUS.md, "darling" row; docs/DARLING.md, Verification record).

---

## 0. The filter: what the E2B guest kernel allows

Everything below is checked against the E2B x86_64 guest config
`configs/x86_64/6.1.158.config` from https://github.com/e2b-dev/fc-kernels (main branch, fetched
2026-12-10; the only other x86_64 config there is 6.1.102). Line numbers refer to that file.
**Assumption:** the macbox templates' guest runs this kernel. The repo does not record the guest
kernel (no `uname -r` line in `evals/results/*/sandbox.log`), so confirm it with `uname -r` and
`zcat /proc/config.gz` (if present) in a template sandbox.

| Feature | E2B 6.1.158 | Line | Consequence |
|---|---|---|---|
| `CONFIG_CHECKPOINT_RESTORE` | **not set** | 220 | **CRIU cannot run.** criu.org lists it as "must be enabled for CRIU to work" (https://criu.org/Linux_kernel, "Required options"). |
| `CONFIG_UNIX_DIAG` | **not set** | 959 | CRIU also needs it to dump Unix sockets (same page, Networking). Darling, Xvfb and darlingserver all use Unix sockets. |
| `CONFIG_USERFAULTFD` (+ `_MINOR`) | y | 926, 928 | Lazy page restore is possible in principle (but see CRIU above). |
| `CONFIG_IO_URING` | y | 262 | io_uring is available. |
| `CONFIG_GENERIC_ENTRY` | y | 608 | Syscall User Dispatch is possible on x86_64 (also noted in the interception-mechanism table of docs/research/usermode-runtimes.md). |
| `CONFIG_SECCOMP_FILTER` | y | 660 | seccomp TRAP / user-notif are available. |
| `CONFIG_USER_NS`, `CONFIG_TIME_NS` | y | 217, 215 | User and time namespaces exist. |
| `CONFIG_FUTEX` | y | 254 | 6.1 includes `futex_waitv` (added in 5.16: https://kernel.org/doc/html/v5.16/userspace-api/futex2.html). |
| `CONFIG_DRM` | **not set** | 1990 | **No GPU or render node.** All graphics must be CPU (llvmpipe/lavapipe). |
| ntsync | absent | n/a | The ntsync user-space API is documented in the v6.14 kernel docs ("ntsync is a support driver for emulation of NT synchronization primitives", https://kernel.org/doc/html/v6.14/userspace-api/ntsync.html). It is a kernel driver, and 6.1 does not have it. |

Whether the sandbox user has root inside the VM is **unverified in the repo**. It does not
matter for CRIU, because the kernel option is missing either way.

---

## Axis 1. Fast startup and instant app state

### Findings

- **CRIU is ruled out on E2B** by the kernel config (§0). For other hosts:
  - `CAP_CHECKPOINT_RESTORE` came in the v5.9 pull: "To enable unprivileged checkpoint/restore a new dedicated capability CAP_CHECKPOINT_RESTORE is introduced", so "the CRIU binary [can] be installed with the CAP_CHECKPOINT_RESTORE vfs capability set" (https://lkml.iu.edu/hypermail/linux/kernel/2008.0/02646.html, "[GIT PULL] checkpoint/restore changes for v5.9").
  - Lazy restore keeps pages at the source and serves faults through a `lazy-pages` daemon (https://criu.org/Lazy_migration). It needs `CONFIG_USERFAULTFD` (https://criu.org/Linux_kernel, "Optional: lazy migration").
- **DMTCP and GUI apps.** The DMTCP abstract says it checkpoints "typical desktop applications", demonstrated on "over 20 well known applications, including ... TightVNC" (arXiv cs/0701037, abstract only). The headless-X-server approach (checkpoint the VNC server, window manager and apps together) is taken from a search summary of the full paper and is **not verified** here.
  - Darling adds darlingserver, which ptrace-attaches and uses `process_vm_readv` (docs/research/usermode-runtimes.md §1, item 5). In-process checkpointing of that tree is therefore a research project, not a feature.
- **VM-snapshot research gives the numbers that matter for a Firecracker host:**
  - **REAP** (ASPLOS'21, arXiv 2101.09355, abstract): a function started from a snapshot runs "95% higher, on average" than a memory-resident one, mostly from page faults. Recording and prefetching the working set "slashes the cold-start delays by 3.7x, on average."
  - **FaaSnap** (EuroSys'22, full PDF read):
    - Abstract: "reduces end-to-end function execution by up to 3.5x compared to state-of-the-art [REAP], and on average is only 3.5% slower than snapshots cached in memory".
    - §2: Firecracker boots "unmodified Linux kernel in 125 ms".
  - **Catalyzer** (ASPLOS'20, abstract page): restores "a virtualization-based function instance" from a checkpoint instead of booting, "<1ms latency in the best case". It adds `sfork`, which forks a running sandbox. The prototype is on gVisor.
  - **DeltaBox** (arXiv 2605.22781, ATC'26, abstract only): sandbox checkpoint/rollback for AI agents.
    - Filesystem: freezes the writable layer and stacks a new one.
    - Process state: "forking from a frozen template process".
    - Results: "checkpoint work (10.83 ms) ... rolls back in a mean 1.86 ms" on SWE-bench. Privileges are not stated in the abstract.
- **E2B already exposes the VM-level primitive:**
  - **Snapshots** are "a persistent point-in-time capture of a running sandbox, including both its filesystem and memory state", and "a single snapshot can be used to create many new sandboxes". The source keeps running. Snapshotting drops active connections (WebSocket, PTY, command streams). Snapshots need envd v0.5.0 or later. Prefetching is "significantly lower [in effectiveness] due to memory fragmentation" than for templates. Source: https://docs.e2b.dev/sandbox/snapshots.
  - **Pause/resume:** "Pausing a sandbox takes approximately 4 seconds per 1 GiB of RAM"; "Resuming a sandbox takes approximately 1 second". Source: https://docs.e2b.dev/sandbox/persistence.md.
- **What macbox pays today:**
  - Darling `boot` takes 1.20 s on the snapshotted template and 3.08-3.76 s on a first-ever prefix (docs/DARLING.md, Verification record). The template path is the one that matters, because the template already avoids the first-ever prefix.
  - AppKit time to window is about 3.6-4.2 s on the first AppKit launch after Darling boots. This **excludes** the Darling boot (runtime/gui/NOTES.md:143-153).
  - `macbox bench restore` "has no verified snapshot mechanism" (docs/STATUS.md, Benchmarks; docs/BENCHMARKS.md:174).
  - The template already snapshots a running Darling container (templates/e2b-darling/README.md:65-67).

### Applicability, effort, proposal

- **Do:** use E2B snapshots as an "app-ready snapshot" (the platform equivalent of Catalyzer's `sfork` / DeltaBox's template fork):
  1. After `install`, launch the app and wait until its first window maps (`xserver.rs` already enumerates mapped top-level windows).
  2. Then snapshot the sandbox from the client side.
  3. New agent sessions and eval retries are created from that snapshot.
  4. "Reset app state" becomes "new sandbox from snapshot".
- **Snapshot and create-from-snapshot timings are not published**; the snapshots page gives no durations. The 4 s/GiB capture and ~1 s resume figures are for *pause/resume* and are used here only as an **inferred** order of magnitude.
- Expected saving per session on the template path: boot (1.20 s) plus first-launch time to window (3.6-4.2 s), about 4.8-5.4 s, minus the unmeasured restore time. This is an inference from adding two measured figures. The time to a first screenshot *after* restore is **not measured**.
- Effort: small to medium. It is client orchestration (`evals/run.mjs`, `macboxd`, `bench restore`) plus reconnect logic, because the snapshot drops command streams. MCP stdio sessions must be started after the restore.
- **Do not** build CRIU/DMTCP in the guest: it is blocked by the kernel (§0), and darlingserver's ptrace use makes it fragile.
- **Prerequisites:**
  - Confirm that Xvfb, darlingserver and the app survive a restore with their sockets intact. Everything is inside the VM, so they should; this is **unverified**.
  - Confirm that the guest clock and random state after a one-to-many restore do not break the app. This is not addressed by the E2B page.

---

## Axis 2. Syscall and IPC overhead of the compatibility layer

### Findings

- **Interception is not Darling's cost.**
  - Darling's libsystem_kernel turns each Darwin syscall stub into a function call (`__darling_bsd_syscall`). Darling "never executes `svc #0x80`" (docs/research/usermode-runtimes.md §1, item 4).
  - So zpoline, lazypoline, SUD and seccomp interception solve a problem macbox-built apps do not have.
  - For reference only, zpoline (USENIX ATC'23, full PDF read, §3.2 p. 297) hooks `getpid` in 41 ns and is "761.0, 32.7, and 28.1 times lighter than ptrace, int3 signaling, and SUD respectively". That implies roughly 1.15 µs for SUD and 31 µs for ptrace (arithmetic on the paper's ratios).
  - zpoline needs `mmap_min_addr=0` (root), and lazypoline needs SUD (docs/research/usermode-runtimes.md, interception table).
  - lazypoline (DSN'24, PDF read) rewrites lazily after a slow first trap.
  - These matter only for foreign binaries that trap directly, which macbox does not run.
- **The real cost is darlingserver round-trips.**
  - darlingserver RPC uses "Unix datagram sockets", one per thread. Pointer arguments are sent as integers, and the server writes client memory itself. File descriptors travel via `SCM_RIGHTS`. Server-to-client calls go through a special reply or a real-time signal. Source: https://docs.darlinghq.org/internals/darlingserver/rpc.html.
  - Each RPC is therefore at least two socket syscalls plus a server wakeup and context switches.
  - **No published round-trip number exists**, and `research/perf/` has a harness but no results in the repo.
- **Wine's lesson (closest analogue):**
  - The ntsync cover letter (v6, Dec 2024; https://lkml.iu.edu/hypermail/linux/kernel/2412.1/02004.html) explains why: RPC to the "kernel" process (wineserver) became a bottleneck as apps used sync more.
  - Measured frame-rate changes ranged from +21% (Metro 2033) to +678% (Dirt 3). The letter notes that some games show no change.
  - It also says "implementing a wait queue sufficiently robust for Wine in user space is not possible" for NtPulseEvent and wait-for-all. That is why ntsync is a kernel driver, which E2B cannot load (§0).
- **Darling upstream has already applied the esync-style step, but macbox does not run it yet.**
  - The E2B template installs Darling's **v0.1.20260608** release debs (templates/e2b-darling/README.md:58-59). The commit below is from 2026-11-20 and so is **not in the template**.
  - In Nov 2026, darling-xnu commit `27a4ebd` moved process-private pthread psynch waits in-process, serving them from the pthread kext's synchronizer on futexes. It states: "Every contended pthread mutex, condition variable and read-write lock wait was a round trip to darlingserver". Process-shared objects still go to the server, and `DARLING_PSYNCH_SERVER=1` restores the old path.
  - `ulock_wait` uses `futex_waitv` to compare 64-bit words atomically.
  - Sources: https://github.com/darlinghq/darling-xnu/commit/27a4ebdd7de50026f4268144c4fb0493a1525943; `darling/src/libsystem_kernel/emulation/src/xnu_syscall/bsd/impl/psynch/psynch_inproc.c`, `ulock_wait.c`.
  - Remaining server-bound traffic: Mach messages, ports, tasks and threads, kqueue Mach channels, and process-shared sync.
- **The shared-memory request channel pattern is proven in production:**
  - gVisor's systrap platform (default since mid-2023) "allocates chunks of memory shared between user threads and runsc sentry". The SIGSYS handler fills them and asks the sentry to act. A later optimization rewrites `syscall` into a `jmp`.
  - The blog gives only qualitative results ("faster than using PTRACE_SYSEMU"); its charts were not transcribed. Source: https://gvisor.dev/blog/2023/04/28/systrap-release/.
- **Hardware-assisted user-space IPC/scheduling does not apply.** Skyloft (SOSP'24, abstract read on the authors' page) "leverages user-mode interrupt to deliver and process hardware timers directly in user space" for "μs-scale preemption", with wake-up latency of "100μs vs. 10000μs" against Linux. A grep of the E2B config finds no UINTR or user-interrupt option. Not applicable.

### Applicability, effort, proposal

- **Step 0: upgrade (small to medium).** Move the template to a Darling build that includes `27a4ebd` (in-process psynch). Then A/B the eval apps with and without `DARLING_PSYNCH_SERVER=1`. That is the first real measurement of how much server round-trips cost macbox.
- **Step 1: measure (small).**
  1. Add a counter or histogram of darlingserver RPC calls by call number, plus latency, either in the client wrapper or with `strace -c -e sendmsg,recvmsg`.
  2. Collect it for the eval apps (AppKit demo, UIKit demo, notes app) from launch through the first 10 actions.
  3. Without this, impact cannot be estimated. Treat it as a gate for step 2.
- **Step 2, only if Mach messaging dominates: a shared-memory request ring to darlingserver (large, upstream Darling work).**
  - Use one SQ/CQ ring per thread in a memfd mapped by both sides. Wake with a futex: spin briefly, then `FUTEX_WAIT` (the systrap pattern, and FlexSC-style exception-less calls).
  - Keep the datagram socket for fd passing (`SCM_RIGHTS`) and for signals.
  - An in-process fast path for Mach messages between ports of the same task follows the psynch_inproc precedent. Its correctness rests on XNU's port-right semantics, which is **unverified** and the main risk.
- **Not recommended:** zpoline, lazypoline, SUD, seccomp-unotify (wrong problem), ntsync (kernel driver), Skyloft/UINTR (kernel and hardware), io_uring IPC (adds nothing over futex-plus-shared-memory for a single server; no source shows a gain for this pattern).

---

## Axis 3. Binary translation for arm64 apps on x86_64 hosts

### Findings

- **Compile, don't translate.** macbox builds the apps it runs. The clean-room `mac-cc` toolchain already produces x86_64 Mach-O, verified 9 of 9 in E2B (docs/STATUS.md, "Clean-room macOS x86_64 toolchain"). The iOS plan uses x86_64 iOS-simulator builds (runtime/ios/PLAN.md, Plan (a)).
  - Arancini's ASPLOS'26 talk frames the same decision: "Source code available AND no x86-specific code? → Compiler"; "Only binaries … → Binary translation is the way to go". Source: https://dse.in.tum.de/wp-content/uploads/2026/03/Arancini-Asplos26-unrolled.pdf, slides 4-6.
- **If translation is ever needed (foreign arm64 binaries):**
  - QEMU's TCG is the slow baseline. In Engelke et al. (VEE'21, full PDF read, https://home.cit.tum.de/~engelke/pubs/2104-vee.pdf):
    - The introduction gives emulation overhead of 53% for their LLVM-based Instrew against "QEMU with 648% and HQEMU with 124%".
    - §4.2, for **x86-64→x86-64** translation on SPEC CPU2017, gives 53% (Instrew), 124% (HQEMU) and 716% (QEMU), and Fig. 1 notes QEMU's FP slowdown "ranges from 7.7x to 38x (geomean 16.4x)".
    - These are same-ISA figures, not arm64→x86_64; they bound TCG's overhead, not this exact case.
  - arm64→x86_64 is the "easy" memory-model direction. The Arancini slides state translation is "Especially difficult when translating from strong to weak architectures" (x86 TSO → ARMv8/RISC-V). Lasagne (PLDI'22) addresses that direction by inserting fences (abstract via search; its numbers are not used here). That arm64→x86_64 needs no added fences is an inference from TSO being the stronger model.
  - LLM-assisted static binary translation exists as research. "No More Translation at Runtime" (EuroSys'26, arXiv 2610.05999, abstract only) claims it "significantly outperforms existing open-source solutions", with no numbers in the abstract.
  - Darling already has the hook: `DARLING_EMULATOR_ARM64=qemu-aarch64` plus an aarch64 mldr (docs/research/usermode-runtimes.md §1, "Emulation"; inferred, not run).
- **Risk to the x86_64 path:**
  - Apple's Xcode 26 (June 2025) notes: "Download smaller Simulator runtimes that no longer contain Intel-based Mac support by default" (https://developer.apple.com/documentation/updates/xcode.md, June 2025, Optimizations). macbox does not use Apple's simulator runtime frameworks, but this shows the direction.
  - A forum post quotes the Xcode 27 notes: Xcode 27 runs only on Apple silicon, and "The macOS SDK is still Universal for back deployment up to and including macOS 27" (https://developer.apple.com/forums/thread/829619). This is **user-reported; Apple's page was not confirmed**.

### Applicability, effort, proposal

- **Do:** make "emit an x86_64 slice" a first-class build output for every build kind whose result runs on the darling backend. This means `--triple x86_64-apple-macos` for swiftpm and cargo. For xtool iOS builds, Darling's dyld **refuses binaries tagged as iOS simulator and runs them only when retagged as Mac Catalyst** (runtime/ios/PLAN.md, "Result in one paragraph"), so the build step must emit an x86_64 Mac Catalyst-tagged binary (or retag it). Record the slice in the artifact metadata so `install` refuses arm64-only bundles with a clear error. Effort: small for C/ObjC (done), medium for Swift. Swift is blocked on the Swift runtime for Darling: "Not started" in docs/STATUS.md.
- **Keep** the `qemu-aarch64` hook as an unsupported fallback for binaries macbox did not build. Spike 2 in docs/research/usermode-runtimes.md already covers measuring it.
- **Do not** build an AOT arm64→x86_64 translator. There is no input that needs it, and published systems are still research-grade. Revisit only if Apple drops x86_64 from the macOS SDK.

---

## Axis 4. GUI observation and action for agents

### Findings

- **Adding structured element data helped in these benchmarks, but the effect depends on the model** (the OSWorld rows below are each table's best model per input type, not one model across inputs):
  - **OSWorld** (NeurIPS'24, arXiv 2404.07972, HTML read, Table 5 / §4.2): screenshot only 5.80% (Gemini-Pro-V), a11y tree 12.24% (GPT-4), screenshot + a11y 12.17% (GPT-4V), Set-of-Mark 11.77% (GPT-4V). Humans scored 72.36%.
    - Leaf nodes alone "can have tens of thousands of tokens".
    - "a context length of 6000 is needed to accommodate about 90% of cases" (§5.2).
    - Screenshot resolution: "an increase in resolution directly correlates with enhanced performance" (§5.2, Fig. 5).
  - **Windows Agent Arena** (arXiv 2409.08264, HTML read, Table 4 / §4.2): with GPT-4V-1106, OmniParser alone scored 12.5% and OmniParser + UIA 19.5%. "adding high-quality UIA markers in addition to pixel-based element detectors boosts performance by 57%". But "Using UIA markers ... can take from a few seconds up to several minutes to be queried". Humans scored 74.5%.
  - **AndroidWorld** (arXiv 2405.14573, HTML read, Table 3): M3A with the a11y tree 30.6% vs SoM 25.4% on GPT-4 Turbo; 19.4% vs 22.8% on Gemini 1.5 Pro. Humans scored 80.0%. The best representation depends on the model.
  - **UFO2** (arXiv 2504.14603, HTML read):
    - Hybrid UIA + OmniParser-v2 vs UIA only: 26.6% vs 23.4% (GPT-4o, WAA), 28.6% vs 24.5% (o1, OSWorld-W) (§6.3, Table 3).
    - Adding API actions to GUI actions: 16.3% → 22.4% (GPT-4o) and 16.3% → 24.5% (o1) (§6.4, Table 5).
    - Speculative multi-action cut steps "by up to 10% on WAA and ... 51.5% on OSWorld-W" (§6.6, Table 7).
  - **macOSWorld** (arXiv 2506.04135, abstract): proprietary computer-use agents score "above 30%", open-source lightweight models below 5%, and Arabic loses 28.8% against English.
- **Speed is dominated by model calls and step count, not by the environment.** OSWorld-Human (arXiv 2506.16042, abstract; MLSys'26):
  - "large model calls for planning and reflection account for the majority of the overall latency".
  - Later steps take up to 3x longer.
  - Top agents "take 1.4-2.7x more steps than necessary".
- **Visual tokens:**
  - Set-of-Mark (arXiv 2310.11441, abstract) overlays alphanumeric marks on segmented regions.
  - ShowUI (arXiv 2411.17465, abstract): UI-guided token selection "reduces 33% of redundant visual tokens ... speeds up ... by 1.4x".
  - OmniParser (arXiv 2408.00203, abstract) shows that a screenshot-only parser can beat GPT-4V baselines on Mind2Web and AITW.
- **Caveat on the evidence:** all of these numbers come from GPT-4V/GPT-4/GPT-4o/o1/Gemini-1.5-era agents. Current computer-use models may weigh pixels and trees differently.
- **What macbox already has:** commit `10ec0a3` added `observe` (screenshot plus compact UI tree, `only_interactive`, change detection through a state token), `act` (up to 50 steps per call, including `tap_element` and `wait_for_element`), `wait_for` with backoff, and *optional* screenshot downscale/JPEG with the default unchanged (`git show 10ec0a3`; measured on a fake 141-node screen: tree text -53%, image tokens -71%).
- **macbox's gap:** the darling backend returns `Unsupported` for `ui_tree` ("no accessibility bridge from Darling's AppKit to the host is known", `crates/macbox-darling/src/backend.rs:22,993-996`). Meanwhile macbox already compiles a 60-line input extension into Darling's UIKit (`uikit-ext/MacboxUIKitInput.m`, runtime/ios/PLAN.md "Result in one paragraph").

### Applicability, effort, proposal

- **Build an in-process view-tree bridge.** This is a small Objective-C framework loaded into the app (compiled into Darling's UIKit as the input extension is, or loaded via `DYLD_INSERT_LIBRARIES` for AppKit; whether Darling's dyld honours that is **unverified**).
  - It walks `NSApp.windows` / `UIApplication.windows` → views.
  - It emits `{id, class, role, label/title/stringValue, frame in screen px, enabled, focused}` as JSON over a Unix socket that macbox-darling reads.
  - This answers in milliseconds from inside the process, where WAA's external UIA took seconds to minutes. That speed comparison is inferred, not measured.
- **Observation format for MCP:**
  1. A compact element list, leaf-only and interactive-only, capped near OSWorld's 6000-token mark.
  2. A Set-of-Mark screenshot whose mark numbers equal the element ids.
  3. Hybrid fallback to pixels when the tree is empty, for custom-drawn views. This is the UFO2/WAA recipe.
- **Actions:** add `press(id)` and `set_text(id, text)`, which resolve to the frame centre and XTEST (current path) or call `performClick:` / `sendActionsForControlEvents:` directly. Expose app-level "API actions" where the app supplies them (UFO2 §6.4).
- **Screenshot policy:** keep full resolution as the default (as `10ec0a3` does). OSWorld §5.2 ties higher resolution to better success, so use the optional downscale only together with the element list. A full-resolution crop around a target is the alternative to test in `evals/`.
- With the bridge in place, the darling backend feeds the existing `observe`/`act`/`tap_element` tools, so no new MCP surface is needed.
- Effort: medium (about 1-2 weeks for AppKit/Cocotron plus the existing UIKit). Risk: low; the code is ours (MIT/our licence), runs inside the app, and does not touch Apple code.

---

## Axis 5. GPU and Metal

### Findings

- **No GPU in E2B:** `CONFIG_DRM` is not set (§0), so Vulkan can only be a CPU rasterizer.
- **llvmpipe** (Mesa docs, https://docs.mesa3d.org/drivers/llvmpipe.html): "uses LLVM to do runtime code generation"; "multithreaded ... (up to 32 at this time)"; "the fastest software rasterizer for Mesa". The page does not cover lavapipe.
  - No recent primary benchmark of lavapipe vs SwiftShader was found. A 2025 Igalia talk (via search) says SwiftShader "lacks about half the extensions needed for Vulkan 1.4". A 2019 SwiftShader list thread reports conflicting single-workload results. **No usable numbers.**
- **Metal→Vulkan:**
  - Darling's **Indium** is "A Metal implementation on top of Vulkan" with a C++ API resembling Metal's, "NOT a drop-in replacement". It targets Vulkan 1.3, needs timeline semaphores, and is 0BSD. **Iridium** translates pre-compiled AIR to SPIR-V. Source: https://github.com/darlinghq/indium README.
  - The crate `metal2vulkan` 0.1.0 (https://docs.rs/metal2vulkan) converts AIR / LLVM IR to Vulkan SPIR-V: `llvm-dis` → sanitize → native SPIR-V emit → `spirv-val`. Its coverage is unstated.
  - Darling's Metal goes through `darling-metal` (Vulkan translation) (docs/research/usermode-runtimes.md §1).
- **Prior evidence on graphics bridging cost:** in Cycada, the EAGL bridge took about 40% (SunSpider) or 20% (PassMark) of GLES time, while diplomat calls cost under 1 µs (docs/research/papers-cider-cycada.md §3, from P2 pp. 64-65). The copy and bridge path, not call translation, is where time goes.
- **No peer-reviewed Metal→Vulkan or AIR→SPIR-V paper was found** in this pass.

### Applicability, effort, proposal

- **Low priority for now:** no eval scenario or demo app in the repo references Metal (`grep -ril metal evals/ runtime/gui/demo` finds nothing), and Metal on Darling was "inventoried, not run" (runtime/ios/PLAN.md:322).
- Ship Mesa lavapipe in the template only when a target app needs Metal. Measure frames per second for the one app that needs it before investing.
- If a Metal app becomes a requirement, the order is:
  1. Indium + Iridium on lavapipe.
  2. Present through the existing X11 window, with no extra copy (Cycada's lesson).
- Effort: large. Risk: high (coverage unknown).

---

## Axis 6. Clean-room framework reimplementation at scale

### Findings

- **The demand side is measurable, and macbox has measured it.**
  - Apps import 3,783 distinct SwiftUI symbols. OpenSwiftUI as Darling builds it matches 39.4% of them by count and 58.4% by usage weight; 2,170 are missing.
  - For symbols used by ≥10 apps, matches are 76.3% by count and 80.5% by weight.
  - For the "Hello + Button + @State" milestone, 50 of 55 match.
  - Source: runtime/swiftui/data/gap-summary.txt; runtime/swiftui/ABI-GAP.md §3, §6.
- **Wine's tooling precedent: generate stubs from the import/export surface.** `winedump spec` "For generating .spec files and stub DLLs". It demangles each exported symbol, looks up prototypes in headers (`-I`) and generates stubs (`-c`) or argument-tracing stubs (`-t`). Source: https://manpages.debian.org/testing/wine/winedump.1.en.html.
- **Legal footing for interface reimplementation (US):** Google v. Oracle (2021) held that copying "only those lines of code that were needed to allow programmers to put their accrued talents to work in a new and transformative program, was a fair use of that material as a matter of law". The copied code was about 11,500 lines of declaring code (Syllabus, pp. 1-3, https://www.supremecourt.gov/opinions/20pdf/18-956_d18f.pdf).
  - This covers declarations and symbol names, not implementations, and is not legal advice.
- **Darling's provenance rules are the operating standard** (https://github.com/darlinghq/darling/blob/master/AGENTS.md):
  - §7: "No disassembly or decompilation of Apple binaries".
  - Every PR needs a "Provenance" note.
  - Acceptable evidence is public docs, black-box behavioural tests and human-supplied macOS backtraces.
  - App-specific hacks are forbidden.
  - The document is explicitly written for AI agents too.
  - Darling commits are already co-authored by LLM agents (e.g. darling-xnu commit `67e259b`, "psynch: save the jump buffer by hand on arm64", 2026-11-21, carries a `Co-Authored-By: Claude` trailer).
- **LLM capability and risk:**
  - E2E-SWE (arXiv 2609.38335, abstract): 186 whole-repository generation tasks; pass@1 "ranging from 11.7% to 67.7%" across 13 frontier models.
  - Memorization: "simply extracting 20,000 outputs ... can produce over 40,125 code snippets" memorized from training data (Yang et al., ICSE'24, arXiv 2308.09932, abstract). "0.3-3.4% of filtered functions are counterfactually functionally memorized" (arXiv 2606.12764, abstract).
  - Leakage of copyleft or proprietary code is a real, measurable risk and must be screened.

### Applicability, effort, proposal

- **Build a "swiftui-stubgen" pipeline**, a winedump analogue for Swift, as a tool for ABI-GAP.md §5 items 4-5 (modifiers and `EnvironmentValues`). It comes after that list's items 1-3 and 6: build and gate Darling's SwiftUI.framework, the milestone fixes, the rebase, and frozen-layout verification. Inputs:
  - the demand data (`runtime/swiftui/data/gap.tsv`, ranked by weight);
  - OpenSwiftUI's public declarations;
  - Apple's public documentation for each missing API.
- Outputs:
  - Swift source declarations added to the Darling OpenSwiftUI fork, compiled the way Darling already does it: one module named `SwiftUI`, `-module-abi-name SwiftUI`, library evolution on (ABI-GAP.md §3.2). Only then do the mangled names match by construction; a text rename of built names fails for 360 of 1,490 symbols (§3.2).
  - The generator must reproduce the signature traps ABI-GAP.md §4 found: `@preconcurrency` closures (`Button.init(_:action:)`) and `@_alwaysEmitIntoClient` internal targets (`WindowGroup.init(id:title:lazyContent:)`).
  - A trace or abort body per stub.
  - A generated behavioural test per stub, to be filled in from black-box observation on a real Mac (the repo has a macbox-host daemon for that).
- **LLM-assisted fill-in** works under Darling's AGENTS.md rules, plus two checks:
  1. A similarity scan of generated bodies against known Apple OSS and leaked-code corpora (functional-memorization detectors like arXiv 2606.12764).
  2. A required provenance note per PR.
- Prioritize by weight. The ≥10-apps tier (76 missing symbols) is small enough for one sprint.
- **Limits:** stubs fix the 1,005 missing *function* names once their types exist. The 1,147 missing descriptor/witness symbols need the real types, conformances and protocol requirement lists. The 18 missing layout (`N`) symbols and the `@frozen` types need Apple-equal layout, which no generator can supply (ABI-GAP.md §4 table).
- Effort: medium for the generator, large for the bodies. Risk: medium (layout and witness-table mismatches).

---

## RANKED: technologies to build into macbox

| # | Technology | Expected impact | Effort | Risk | Prerequisites |
|---|---|---|---|---|---|
| 1 | **In-process view-tree bridge for Darling AppKit/UIKit, feeding the existing `observe`/`act`/`tap_element` tools, plus SoM marks keyed to element ids** (Axis 4) | **Agent accuracy.** Fills the darling backend's `ui_tree` = `Unsupported`, which leaves `observe` with pixels only. Published gains from adding structured data: +57% relative from UIA markers on top of a pixel parser (WAA, GPT-4V); hybrid UIA+vision +3-4 points over UIA only, API actions +6-8 points (UFO2). Evidence is from GPT-4V/4o/o1-era agents; not measured on macbox. | M (1-2 wk) | Low | Hooks in Cocotron AppKit and Darling UIKit (input extension precedent); `DYLD_INSERT_LIBRARIES` in Darling dyld unverified |
| 2 | **App-ready E2B snapshots (one-to-many) for sessions, eval retries and resets** (Axis 1) | **Startup speed.** Removes template boot (1.20 s) plus first-launch time to window (3.6-4.2 s, boot excluded) per session, minus an unmeasured restore time. E2B publishes about 1 s only for *resume* of a paused sandbox. Enables DeltaBox/Catalyzer-style "fork from warm template" for parallel agent rollouts. | S-M | Low-Med (dropped connections; restore of Xvfb/darlingserver unverified) | envd ≥ 0.5.0 template; reconnect logic in `evals/run.mjs` / `macboxd`; implements `bench restore` |
| 3 | **"Compile, don't translate": x86_64 slice (Mac Catalyst-tagged for iOS) as a first-class build output, with a guard at install** (Axis 3) | **Compatibility.** Every macbox-built app runs natively under Darling with no DBT. For scale, QEMU TCG's same-ISA (x86-64→x86-64) SPEC overhead is 648% (intro) / 716% (§4.2) per VEE'21. | S (C/ObjC), M (Swift) | Med (Apple's x86_64 sunset, §3) | Swift runtime on Darling for Swift apps (Not started) |
| 4 | **Speculative batching on top of the existing `act` tool** (Axis 4) | **Agent speed.** Latency is dominated by model calls, and agents take 1.4-2.7x the steps needed (OSWorld-Human). Speculative batching cut steps by up to 51.5% (UFO2). Batched `act` (50 steps) and `wait_for` already exist (`10ec0a3`). The remaining work is pre-validating each batched step against the element list from #1, and stopping when the screen changes unexpectedly. | S | Low | #1 for stable element ids on Darling |
| 5 | **swiftui-stubgen: demand-ranked declaration generation in the Darling OpenSwiftUI fork + LLM-assisted bodies under provenance rules** (Axis 6) | **Compatibility.** Works down the 1,005 missing function names, and the descriptor gaps whose types exist, in weight order, starting with the 76 missing symbols used by ≥10 apps. It cannot fix frozen-layout gaps. | M (generator), L (bodies) | Med (ABI layout; memorization) | ABI-GAP.md §5 items 1-3 and 6 first; Swift runtime on Darling; similarity scanning |
| 6 | **Upgrade to a Darling build with in-process psynch and A/B it; then a darlingserver RPC profiler; only then a shared-memory request ring for Mach traffic** (Axis 2) | **Speed, unknown size.** Wine's gains (+21% to +678% FPS with ntsync) came from taking sync off server RPC. Darling upstream did the same for private psynch in Nov 2026, but the template runs the June 2026 release. The Mach RPC share is **unmeasured**. | S-M (upgrade + profiler), L (ring) | Med-High (Mach semantics; upstream acceptance) | A Darling release or build containing `27a4ebd`; profiler results showing RPC dominance |
| 7 | **CPU Vulkan (lavapipe) + Indium/Iridium for Metal apps, on demand** (Axis 5) | Compatibility for the few Metal apps; none in the current evals. | L | High | No DRM in E2B; per-app FPS measurement first |

**Explicitly not recommended** (with reasons above): CRIU or DMTCP inside E2B (kernel option missing; ptrace-heavy darlingserver); zpoline, lazypoline, SUD or seccomp interception (Darling does not trap); ntsync and Skyloft/UINTR (kernel driver, hardware, not in E2B 6.1); an AOT arm64→x86_64 translator (no input that needs it).

---

## Proposed target architecture

```
   Agent (MCP)                                   Orchestrator (evals / macboxd)
       |  observe{elements+SoM png} / act{press(id), batch[...]} / wait_for{change}
       v                                                   |
 +--------------------------- macbox (E2B microVM, x86_64) ----------------------------+
 |  macbox-mcp ── macbox-darling backend                                               |
 |     |  x11rb (GetImage + XTEST, in-process)        |  view-tree socket (JSON)  [#1] |
 |     v                                              v                                |
 |   Xvfb  <──── X11 ──── App (x86_64 Mach-O, built by macbox [#3])                    |
 |                         ├─ Cocotron AppKit / Darling UIKit                          |
 |                         │    └─ macbox ext: input + view-tree bridge        [#1]   |
 |                         ├─ OpenSwiftUI + generated stubs (swiftui-stubgen)  [#5]   |
 |                         ├─ libsystem_kernel (Darwin→Linux calls; psynch in-proc)   |
 |                         │    └─ shm request ring + futex ──┐                [#6]   |
 |                         └─ (Metal: Indium → lavapipe, on demand)            [#7]   |
 |                                                            v                       |
 |                                          darlingserver (Mach IPC, tasks)           |
 |                                          (datagram socket kept for fds/signals)    |
 +-------------------------------------------------------------------------------------+
        ^                                        |
        |  create-from-snapshot (~1 s resume)    |  snapshot after first window maps  [#2]
        +──────── E2B snapshot store: "app-ready" per (app build, template) ──────────+

 Build side (unchanged host): mac-cc / swiftpm / xtool emit an x86_64 slice + metadata [#3];
 foreign arm64 binaries -> optional DARLING_EMULATOR_ARM64=qemu-aarch64 (unsupported fallback).
```

---

## Sources actually read

| Source | Read as | URL |
|---|---|---|
| E2B fc-kernels x86_64 6.1.158 config | full file, grepped | https://github.com/e2b-dev/fc-kernels/blob/main/configs/x86_64/6.1.158.config |
| CRIU kernel requirements; lazy migration | page | https://criu.org/Linux_kernel ; https://criu.org/Lazy_migration |
| E2B snapshots; persistence | page | https://docs.e2b.dev/sandbox/snapshots ; https://docs.e2b.dev/sandbox/persistence.md |
| REAP (ASPLOS'21) | abstract | https://arxiv.org/abs/2101.09355 |
| FaaSnap (EuroSys'22) | full PDF | https://www.sysnet.ucsd.edu/~voelker/pubs/faasnap-eurosys22.pdf |
| Catalyzer (ASPLOS'20) | abstract | https://asplos.hosting2.acm.org/wp/wp-content/uploads/2020/abstracts/paper_5_0.html |
| DeltaBox (ATC'26) | abstract | https://arxiv.org/abs/2605.22781 |
| DMTCP | abstract | https://arxiv.org/abs/cs/0701037 |
| ntsync kernel docs (v6.14) | page | https://kernel.org/doc/html/v6.14/userspace-api/ntsync.html |
| CAP_CHECKPOINT_RESTORE in 5.9 | LKML pull request | https://lkml.iu.edu/hypermail/linux/kernel/2008.0/02646.html |
| darlingserver RPC docs | page | https://docs.darlinghq.org/internals/darlingserver/rpc.html |
| darling-xnu psynch_inproc.c, ulock_wait.c, commit 27a4ebd | source + commit message | https://github.com/darlinghq/darling-xnu |
| Darling AGENTS.md | full file | https://github.com/darlinghq/darling/blob/master/AGENTS.md |
| ntsync v6 cover letter | page | https://lkml.iu.edu/hypermail/linux/kernel/2412.1/02004.html |
| zpoline (ATC'23) | full PDF | https://www.usenix.org/system/files/atc23-yasukata.pdf |
| lazypoline (DSN'24) | full PDF (qualitative use only) | https://adriaanjacobs.github.io/files/dsn24lazypoline.pdf |
| gVisor systrap blog | page | https://gvisor.dev/blog/2023/04/28/systrap-release/ |
| Skyloft (SOSP'24) | abstract (authors' page) | https://madsys.cs.tsinghua.edu.cn/publication/skyloft-a-general-high-efficient-scheduling-framework-in-user-space/ |
| futex_waitv in 5.16 | kernel docs index | https://kernel.org/doc/html/v5.16/userspace-api/futex2.html |
| Instrew / LLVM DBT (VEE'21) | full PDF | https://home.cit.tum.de/~engelke/pubs/2104-vee.pdf |
| Arancini (ASPLOS'26) talk slides | full PDF (slides) | https://dse.in.tum.de/wp-content/uploads/2026/03/Arancini-Asplos26-unrolled.pdf |
| Lasagne (PLDI'22) | search summary (no numbers used) | https://pldi22.sigplan.org/details/pldi-2022-pldi/52/Lasagne-A-Static-Binary-Translator-for-Weak-Memory-Model-Architectures |
| LLM static BT (EuroSys'26) | abstract | https://arxiv.org/abs/2610.05999 |
| Apple Xcode updates | page | https://developer.apple.com/documentation/updates/xcode.md |
| Xcode 27 forum thread | search summary (user-reported) | https://developer.apple.com/forums/thread/829619 |
| OSWorld; WAA; AndroidWorld; UFO2 | HTML (first 100k chars each) | arXiv 2404.07972 ; 2409.08264 ; 2405.14573 ; 2504.14603 |
| macOSWorld; OSWorld-Human; Set-of-Mark; ShowUI; OmniParser | abstracts | arXiv 2506.04135 ; 2506.16042 ; 2310.11441 ; 2411.17465 ; 2408.00203 |
| Mesa llvmpipe docs | page | https://docs.mesa3d.org/drivers/llvmpipe.html |
| Indium/Iridium; metal2vulkan | README; docs.rs page | https://github.com/darlinghq/indium ; https://docs.rs/metal2vulkan |
| winedump man page | page | https://manpages.debian.org/testing/wine/winedump.1.en.html |
| Google v. Oracle syllabus | full PDF | https://www.supremecourt.gov/opinions/20pdf/18-956_d18f.pdf |
| Unveiling Memorization in Code Models (ICSE'24); Functional memorization; E2E-SWE | abstracts | arXiv 2308.09932 ; 2606.12764 ; 2609.38335 |

Not read / unavailable: Wine's own winedump README (Anubis wall), the mesa-dev "Lavapipe performance"
thread (403), the full DMTCP papers, and the full Skyloft and Lasagne papers.

Named in the brief but **not reached in this pass** (no claims made about them): SEUSS (EuroSys'20),
SOCK (ATC'18), Snap (SOSP'19), LibrettOS (VEE'20), FEX and box64 design write-ups, Captive, HQEMU
(beyond the VEE'21 comparison), ReactOS, WinObjC, GNUstep, touchHLE (beyond
docs/research/usermode-runtimes.md §2).

## Open unknowns that gate the ranking

1. Does an E2B snapshot restore keep Xvfb, darlingserver and a mapped app window usable, and what is the time from restore to the first screenshot? (Gates #2.)
2. What share of an app's launch and interaction time is darlingserver RPC? (Gates #6.)
3. Does Darling's dyld honour `DYLD_INSERT_LIBRARIES`, and does Cocotron expose enough of `NSView` state (titles, string values, frames) for #1?
4. Does the macOS SDK keep x86_64 slices after macOS 27? (Long-term risk for #3; currently from a user-reported forum quote only.)
