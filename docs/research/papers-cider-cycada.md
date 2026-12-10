# Cider / Cycada: running iOS binaries natively on Linux. What the papers say and what carries over to 2026

Research note for the proposed macbox architecture: unmodified iOS app binaries running as user-mode
processes on Linux, with no full-system iPhone emulation. This sits under the ROADMAP item "User-mode iOS
emulation on ARM64 hosts" (docs/ROADMAP.md, around line 50). That item lists these evaluation criteria:
Mach-O loading, dyld shared cache handling, Mach IPC, XNU syscalls, the UIKit and SwiftUI dependency
surface, and Metal for rendering. Section 6 follows the same order.

Constraints this note assesses against:
- any sandbox, ARM64 or x86_64;
- no KVM and no kernel modules, and possibly no ptrace;
- **4 GB of RAM minimum**;
- iOS 17 to 26, Metal-only GPU, dyld shared cache, arm64e with pointer authentication.

## 0. Sources actually read, and corrections to the brief

| # | Source | Read? | URL |
|---|---|---|---|
| P1 | Andrus, Van't Hof, AlDuaij, Dall, Viennot, Nieh. **"Cider: Native Execution of iOS Apps on Android."** ASPLOS '14, pp. 367-382, doi:10.1145/2541940.2541972 | **Full text** (PDF extracted locally) | https://www.cs.columbia.edu/~alduaij/pubs/cider-asplos2014.pdf |
| P1s | ASPLOS '14 talk slides for P1 | Full text | https://www.cs.columbia.edu/~alduaij/docs/pp-asplos2014-cider.pdf |
| P2 | Andrus, AlDuaij, Nieh. **"Binary Compatible Graphics Support in Android for Running iOS Apps."** Middleware '17, pp. 55-66, doi:10.1145/3135974.3135981 | **Full text** | https://www.cs.columbia.edu/~alduaij/pubs/cycada-graphics-middleware.pdf |
| P3 | Andrus. **"Multi-Persona Mobile Computing."** PhD thesis, Columbia, Feb 2015, doi:10.7916/D8TB15QS | **NOT read.** CORE returned 403 and Academic Commons is behind an Anubis bot wall. | https://academiccommons.columbia.edu/doi/10.7916/D8TB15QS, https://core.ac.uk/download/161449895.pdf |
| P4 | US patent 9,830,176, "Methods, systems, and media for binary compatible graphics support in mobile operating systems" (Andrus, AlDuaij, Nieh; Columbia) | Front-page metadata only | https://patents.google.com/patent/US9830176 |
| P5 | Cycada project page | Read | https://systems.cs.columbia.edu/projects/cycada |
| D1-D3 | Darling docs: darlingserver overview, duct-taped code, syscall emulation | Read | https://docs.darlinghq.org/internals/darlingserver/index.html, https://docs.darlinghq.org/internals/darlingserver/duct-tape.html, https://docs.darlinghq.org/internals/basics/system-call-emulation.html |
| D4 | Darling Q2 2023 progress report | Read | https://blog.darlinghq.org/2023/08/21/progress-report-q2-2023 |
| D5 | Darling docs: darlingserver RPC | Read | https://docs.darlinghq.org/internals/darlingserver/rpc.html |
| G1 | ioswine (iOS 26 apps on rooted arm64 Android, native Mach-O loader). **README only: 5 commits, 0 stars. Every claim is unverified.** | README read | https://github.com/dipa-studio/ioswine |
| G2 | touchHLE (HLE of iPhone OS 2.x/3.x, reimplemented frameworks) | Search-result summaries only | https://github.com/touchHLE/touchHLE |

**Corrections to the brief**
- There is **no "USENIX ATC 2017" Cycada paper.** The 2017 graphics paper is P2, at **Middleware '17**. It covers **OpenGL ES v1/v2 only** (P2 §4, p. 59: "GLES v3 is only supported by a minority…"). **Metal does not appear in either paper.**
- "Binary Compatibility for Mobile Systems" does not match any title I could find. The thesis is P3, which I could not read.
- Cycada is Cider renamed (P2 §1, p. 55; P5).

**Citing-work search: not completed.** This is not a finding that no citing work exists.
- The Semantic Scholar citations call returned unrelated papers that share the name "CIDER". The title search was then rate-limited (HTTP 429).
- Web searches found no peer-reviewed follow-up beyond P2.
- What did turn up is engineering work (Darling, ioswine, touchHLE, machismo, openuikit) rather than papers.

---

## 1. Technique summary

### 1.1 Architecture (P1 §3-4, pp. 369-372)
- **Domestic OS:** Android 4.2 on a Linux kernel. **Foreign OS:** iOS. P1 does not state which iOS SDK or framework version was used. The version clues are: the iPad mini reference ran iOS 6.1.2, I/O Kit source came from XNU 2050.18.24, binaries were compiled with Xcode 4.2.1, and decryption was done on an iOS 5.0.1 phone (P1 §5.1, §6, §6.1).
- There is **no XNU kernel and no SpringBoard** (P1 §3, p. 369).
- An overlay filesystem provides iOS paths such as `/Documents`.
- iOS user-level daemons run unmodified on the Cider kernel: **launchd, configd, notifyd, installd** (P1 Fig. 2-3, pp. 370).
- **CiderPress** is an ordinary Android app. It acts as a proxy: it starts the iOS binary and forwards display memory, input and lifecycle events (P1 §3, pp. 369-370).

### 1.2 Kernel ABI and personas (P1 §4.1, pp. 370-371)
- **Mach-O loader built into the Linux kernel.** Loading a Mach-O tags the thread with the iOS persona.
- **Per-thread personas.**
  - Inherited on fork and clone.
  - One process can have threads in different personas at the same time.
  - The kernel keeps one or more **syscall dispatch tables per persona** and picks one from the calling thread's persona and the syscall number.
- **XNU trap handling.**
  - "iOS apps can trap into the kernel in four different ways depending on the system call."
  - "Many XNU syscalls return an error indication through CPU flags where Linux would return a negative integer." Persona-tagged entry and exit helpers handle both.
- **Syscall wrappers** map XNU structures to Linux structures and call the existing Linux implementation.
  - Missing calls are built from Linux pieces. Example: `posix_spawn` is built on clone and exec.
- **Signal translation runs in both directions.**
  - Linux signals are converted to XNU signals, including the larger iOS signal frame.
  - XNU signals sent by iOS code become Linux signals.
  - Delivery depends on the target thread's persona.

### 1.3 "Duct tape": compile-time adaptation of XNU source (P1 §4.2, p. 371; slides pp. 13-15)
- **Three link zones: foreign, domestic and duct-tape.**
  - Foreign and domestic code cannot see each other's symbols.
  - Both can see the duct-tape zone.
  - Symbol conflicts are found automatically and renamed. External foreign symbols map to Linux ones through preprocessor tokens or static inlines.
  - Slide example: `lck_mtx_lock()` becomes `mutex_lock()`, and `lck_mtx_t` becomes `struct mutex`.
- **Subsystems brought in this way:**
  1. **pthread kernel support (psynch).** `bsd/kern/pthread_support.c` was compiled **without modification**.
  2. **Mach IPC.** "The majority" was compiled directly. XNU's **recursive queuing** needs a deeper stack than Linux allows, so it was rewritten.
  3. **I/O Kit** (P1 §5.1, p. 373). This needed a **C++ runtime added to the Linux kernel**, based on Bionic, plus kbuild support for C++.
     - The I/O Kit source was upgraded from XNU 1699.24.8 to 2050.18.24 by applying Apple's patches directly.
- **kqueue/kevent were not duct-taped.** They run as a **user-space library** (an open-source libkqueue) using API interposition (P1 §4.2, p. 371).
- **Darling uses the same idea, but in user space.** Its docs describe a "duct-tape" layer that adapts XNU kernel code inside darlingserver:
  - XNU locks are replaced by microthread-aware mutexes.
  - XNU's architecture-independent timer layer sits on a thin timerfd-backed layer (D2).

### 1.4 Diplomatic functions, or "diplomats" (P1 §4.3, pp. 371-372; P2 §3, p. 58)
A diplomat is a stub, linked in place of a foreign library symbol, that runs a domestic (Android ELF) function on the calling thread.

**What makes it possible**
- An **Android ELF loader cross-compiled as an iOS library**, so foreign code can load domestic libraries.
- Kernel-held **per-thread, per-persona kernel-ABI and TLS pointers**.
- A new **`set_persona` syscall**. It is needed because the TLS layouts differ: errno, for example, sits at a different offset.

**Call sequence**
1. Resolve and cache the domestic symbol.
2. **Prelude** in the foreign persona. This step was added in P2.
3. Save the arguments.
4. `set_persona(domestic)`.
5. Call the domestic function.
6. Save the return value.
7. `set_persona(foreign)`.
8. Copy errno and other TLS values from the domestic TLS to the foreign TLS.
9. **Postlude** in the foreign persona.
10. Return.

**How diplomats are used**
- **GLES diplomats were generated by a script.** It matched exports of the iOS OpenGLES Mach-O against the Android `.so` exports (P1 §5.3, p. 374).
- P2 classifies diplomat use into four patterns: **direct, indirect, data-dependent and multi** (P2 §4.1, p. 59).
  - Example: `APPLE_fence` is implemented with `NV_fence`.
  - Example: `glGetString` has a custom string path for Apple's private enum.
- **Counts:** 312 direct, 15 indirect, 5 data-dependent, 2 multi, and 10 unimplemented because they are never called, out of **344 iOS GLES functions** (P2 Table 2, p. 59).
- **EAGL** has 17 Objective-C methods (P2 §5, p. 60):
  - 6 use multi-diplomats, about 5,000 lines of code (LOC);
  - 10 were written from scratch, under 30 LOC in total;
  - 1 was not implemented.
- **`presentRenderbuffer`** is a shader blit from the off-screen FBO to the default framebuffer, followed by `eglSwapBuffers`. The authors call it "inefficient."

### 1.5 Graphics-specific mechanisms added in P2
- **Thread impersonation** (P2 §7.1, pp. 61-62).
  - An iOS thread temporarily takes on the graphics TLS of the Android thread that created the GLES context. iOS lets any thread use a context; Android does not.
  - It needs a **12-line patch to Android libc** that hooks `pthread_key_create`/`pthread_key_delete`.
  - It needs **two more syscalls: `locate_tls` and `propagate_tls`**, because only the kernel knows both personas' TLS areas.
- **Dynamic library replication (DLR)** (P2 §8.1, p. 62).
  - A new linker call, **`dlforce`**, loads independent copies of a library and its whole dependency tree, sharing only libc.
  - DLR gets around the vendor EGL's one-connection-per-process limit, which iOS apps hit when GLES v1 and v2 contexts are open at once.
  - Supporting pieces: a custom `EGL_multi_context` extension (eglReInitializeMC, eglSwitchMC, eglGet/SetTLSMC) and **libui_wrapper**.
- **IOSurface** (P2 §6, pp. 60-61).
  - IOSurface creation is interposed with diplomats that back each IOSurface with an Android **GraphicBuffer**.
  - Lock/Unlock unbinds the EGLImage and rebinds the texture to a 1-pixel buffer, so the CPU can lock the buffer.
  - **The kernel side, `IOCoreSurface`, was reverse engineered and reimplemented** as **LinuxCoreSurface**, a Linux kernel module.

### 1.6 Devices and input (P1 §5.1-5.2, p. 373)
- **I/O Kit registry bridge.**
  - A hook in the Linux `device_add` creates an I/O Kit registry entry for every Linux device.
  - Per-device I/O Kit driver classes wrap the Linux drivers.
  - Example: an `AppleM2CLCD` C++ class (subclassing `IOMobileFramebuffer`) was added to the Nexus 7 display-driver tree.
- **Input.** SpringBoard and the low-level iOS input stack are not replicated.
  - An **eventpump thread is injected into every iOS app**. It reads events from CiderPress over a BSD socket and sends them to the app's Mach port that receives events.
  - Multi-touch, pinch and the on-screen keyboard all work.

### 1.7 Where the Apple binaries came from (P1 §3, p. 369; §6.1, pp. 374-375)
- **"Background user-level services such as launchd, configd, and notifyd were copied from an iOS device, and core framework libraries were copied from the Xcode SDK."**
- **There was no dyld shared cache.** Libraries were loaded as individual files ("non-prelinked libraries… dyld must walk the filesystem", P1 §6.2, p. 376). Shared-cache support is described as "not yet supported in the Cider prototype."
- **App Store apps were decrypted** on a jailbroken iPhone 3GS. P1 says "encrypted… using keys stored in encrypted, non-volatile memory" and does not name FairPlay. The phone ran iOS 5.0.1. A modified gdb-based script did the decryption, then repacked each app as an `.ipa`.
- **Licensing.** P1 has no discussion of the licensing of the copied Apple binaries. It mentions only the decryption step and says developers might be "incentivized" to offer other distribution channels.

---

## 2. What worked and what failed

**Worked**
- P1 ran these unmodified App Store apps on a Nexus 7 (Fig. 4, p. 375):
  - Calculator Pro (including **iAd** banners);
  - Papers;
  - PassMark 2D/3D;
  - Yelp, which falls back when GPS is unavailable.
- P2 ran **Safari and iBooks** (Apple-only), plus Yelp, Holy Bible and Wikipedia (P2 §9, p. 63).
  - The top 30 US sites rendered and looked visually similar to an iPad mini.
  - **Acid3 scored 100/100**, pixel-identical to the reference.
  - GPS and networking were "completely functional" by P2.

**Failed or limited**
- **No camera, cell radio or Bluetooth.** FaceTime fails (P1 §6.4, pp. 377-378).
- **GLES "fence" bugs** reduced image-rendering performance in P1.
- **WebKit was only partly supported in P1**, because of multi-threaded GLES. P2 fixed this.
- **JavaScript JIT was broken** by a Mach VM bug in Cycada (P2 §9, p. 64). See the SunSpider result below.
- **No mapping of iOS security to Android security** (P1 §6.4, p. 378). No sandbox profiles or entitlements are enforced.
- **No shared cache.** This made fork and exec expensive (see §3).
- P1 says it hit no "fundamental limitations… unbridgeable compatibility issues" (§6.4, p. 377).

---

## 3. Performance numbers (exact, with caveats)

**Hardware**
- Nexus 7: Tegra 3, 4 cores at 1.3 GHz, **1 GB RAM**, Android 4.2 or 4.2.2.
- Reference: **iPad mini**, A5, 2 cores at 1 GHz, **512 MB RAM**, iOS 6.1.2 (P1 §6, p. 374; P2 §9, p. 63).

**How to read the numbers**
- **All results are normalized to vanilla Android on the Nexus 7.**
- **Every "vs iOS" comparison is across different hardware.**
- Compilers: GCC 4.4.1 for Linux and Xcode 4.2.1 for iOS (P1 §6, p. 374).

| Metric | Value | Source |
|---|---|---|
| null syscall, Linux binary on the Cider kernel vs vanilla | **+8.5%** | P1 §6.2, p. 375 |
| null syscall, iOS binary on Cider vs Linux binary on vanilla | **+40%** | P1 §6.2, p. 375 |
| null syscall in ns, P2's kernel | stock Android **225**, Cycada Android **244** (+8%), Cycada iOS **305** (+35%), iPad mini **575**. The table text came out of extraction scrambled; these values match the prose "about 8%… and 35%". | P2 Table 3 and §9, p. 64 |
| signal handler | **+3%** (Linux binary), **+25%** (iOS binary). iPad mini takes 175% longer than Cider. | P1 §6.2, p. 375 |
| fork+exit | Linux binary **245 µs**; iOS binary on Cider **3.75 ms** (about 14x). The cost is dyld mapping **90 MB from 115 libraries** (about 1 ms of page-table copying) plus pthread_atfork and 115 exit handlers (about 2.5 ms). | P1 §6.2, p. 376 |
| fork+exec(android) | about 590 µs (Linux); iOS caller **3.42 ms** (4.8x) | P1 §6.2, p. 376 |
| fork+sh(android) | iOS caller **6.8 ms** (+110%) | P1 §6.2, pp. 376-377 |
| fork+exec(ios), fork+sh(ios) | "much more expensive": no shared cache, so dyld walks the filesystem | P1 §6.2, p. 376 |
| pipe, AF_UNIX, select, file create/delete | iOS on Cider ≈ Linux on vanilla. The iPad mini's select time is more than 10x and fails at 250 fds. | P1 §6.2, p. 377 |
| PassMark CPU and memory | iOS app on Cider is **much faster** than the Android (Dalvik) app and faster than the iPad mini. Reason: native code vs an interpreter, plus a faster CPU. | P1 §6.3, p. 377, Fig. 6 |
| PassMark 3D | iOS on Cider is **20-37% worse** than the Android app, because of diplomat overhead (P1, p. 377). In **P2**, Cycada iOS **beats Android by over 20%** on complex 3D. | P1 §6.3; P2 §9, p. 64 |
| Diplomat call cost | plain function **9 ns**; diplomat **816 ns**; with empty prelude/postlude **828 ns**; with GLES prelude/postlude **933 ns**. That is "almost the same as three system calls", "less than 1 µs". | P2 Table 3, p. 64 |
| GLES time per call | Most top GLES calls take over 10 µs, and the heaviest over 300 µs. **Diplomat overhead is negligible.** About 40% (SunSpider) or about 20% (PassMark) of GLES time goes to the EAGL bridge (`aegl_bridge_draw_fbo_tex`, `copy_tex_buf`). | P2 §9, pp. 64-65, Fig. 7-10 |
| SunSpider in Safari | **4.4x slower** than stock. This is **caused by the broken JIT (a Mach VM bug)** and is not inherent: iOS with the JIT disabled is 4.2x slower. | P2 §9, p. 64 |

**Takeaways for macbox**
1. **On ARM64 hosts only**, CPU-bound app code runs at native speed. On x86_64 every instruction goes through a translator (§6). Translating each syscall adds tens of ns.
2. The real costs are the missing shared cache (process start), the EAGL/compositor bridge, and any broken JIT or Mach VM semantics.
3. Diplomats cost under 1 µs. That is acceptable for coarse APIs and too expensive for very chatty ones; batching was "left to future work" (P1, p. 377).

---

## 4. Kernel changes, and whether each can live in user space

LOC counts per component are **not given in P1 or P2**. The only LOC figures are the EAGL ones (about 5,000 for multi-diplomats, under 30 for the rest) and the 12-line libc patch. The thesis (P3) may have the rest; it was not read.

**Evidence tiers:** **A** = a primary doc I read that describes a working system. **B** = a project README, unverified. **C** = my own reasoning or general knowledge that I did not check against a source in this pass.

| Cider/Cycada kernel change | User-space substitute | Evidence | Confidence |
|---|---|---|---|
| Mach-O binary loader in the kernel (P1 §4.1) | A user-space loader: an ELF launcher maps the Mach-O and dyld, or the shared cache directly | Darling runs Mach-O in user space (D3). ioswine has a "static Mach-O loader that maps the app and the dyld shared cache, applies fixups" (G1). | A (Darling), B (cache mapping) |
| Per-thread persona and per-persona syscall dispatch tables; XNU trap entry; carry-flag errors (P1 §4.1) | (a) **Replace `libsystem_kernel`** so syscalls become function calls. This is Darling's approach. (b) **seccomp `SECCOMP_RET_TRAP`, SIGSYS handler** to catch stray raw traps (ioswine). (c) Linux Syscall User Dispatch (`PR_SET_SYSCALL_USER_DISPATCH`). (d) Rewrite `svc` sites at load time. | Darling: "a modified `libsystem_kernel.dylib`… Unsupported calls return ENOSYS". Its stated limitation is the "inability to run software making direct system calls" (D3). **Darling builds its whole userland from source** (Apple open-source XNU and libSystem at macOS 11.5; reimplemented AppKit and Foundation). Its stub-generation guide "only works on macOS 10.15 or earlier" because of the shared cache (D4). So Darling never overrides `libsystem_kernel` inside an unmodified Apple shared cache. ioswine: "A seccomp filter catches any raw Darwin syscall that gets through" (G1). | (a) **A for Darling's own source-built userland. Only B for overriding it inside an unmodified Apple cache**, where ioswine's README is the sole evidence. (b) B. (c) **arm64 support unverified**: I found only a 2021 patch posting (https://lkml.iu.edu/2105.3/06968.html). (d) C. |
| Signal translation, Linux to XNU frames (P1 §4.1) | User-space signal trampolines that rebuild Darwin `siginfo` and `ucontext` | Darling does this in user space, but its signal docs page was not read | C |
| `set_persona` syscall (kernel-ABI and TLS switch) | No kernel ABI switch is needed if Darwin syscalls never reach the kernel raw, per (a) above. Switching TLS is a user-space register write plus errno copying. **Caveat:** on arm64 Darwin, TLS is reached through `TPIDRRO_EL0`, which user space cannot write. Unmodified Apple code that reads it must be rewritten or emulated. | ioswine: "rewrites TLS access for Linux" (G1). The TPIDRRO detail is from my own knowledge. | B / C |
| `locate_tls` / `propagate_tls` (P2 §7.1) | Unnecessary when both TLS areas are in user space. The runtime can read and write them directly. | Follows from the design | C |
| Duct-taped **psynch** (`pthread_support.c`) | User-space server, or futex-based reimplementation | The Q2 2023 report says darlingserver handles Mach IPC and psynch calls (D4). ioswine reimplements psynch on Linux (G1). | A for Darling (source-built userland) / B |
| Duct-taped **Mach IPC** | A user-space Mach server: darlingserver, "à la wineserver". It uses **Unix datagram sockets, one per managed thread**, generated RPC wrappers, fd passing with `SCM_RIGHTS`, and microthreads; there are no benchmarks (D1, D5). Alternatively, an in-process library for single-process cases. | Darling dropped its LKM in 2022 so that it could "run entirely in userspace" (D4). Its docs give the LKM's instability and the difficulty of kernel debugging as the reasons. | A for Darling (source-built userland) |
| **I/O Kit** and an in-kernel C++ runtime; `device_add` hook | A fake I/O Kit registry in user space, answering IOKit MIG messages for the few services apps touch (framebuffer, IOSurface, HID). | Inference: Cider needed it only for the framebuffer and devices. | C |
| **LinuxCoreSurface** (reimplemented IOCoreSurface, P2 §6) | User-space IOSurface backed by `memfd` (CPU rendering) or dmabuf/Vulkan external memory (GPU) | Inference | C |
| Android linker `dlforce` (DLR) and 12-line libc patch | User space already; `dlmopen` namespaces in glibc are the closest standard analogue | DLR is in the user-space linker (P2 §8.1). `dlmopen` is my own knowledge. | A / C |

**Conclusion.** No Cider kernel change appears to be fundamentally kernel-only. Darling has served Mach IPC and psynch from user space since its 2022 release. Its userland, however, is **built from source**, not Apple's shipped shared cache.

For macbox's case (unmodified Apple frameworks from an iOS 17-26 shared cache), the only evidence that user space alone suffices is the unverified ioswine README. The open risks are:
1. Overriding `libsystem_kernel` *inside* the cache: patching it, interposing on it, or swapping the image when the cache is mapped.
2. The fallback trapping mechanism (seccomp, Syscall User Dispatch or ptrace) in sandboxes that may block them.
3. Darwin TLS through `TPIDRRO_EL0`.

---

## 5. Memory footprint against the 4 GB budget

### Numbers from sources
- **Cider (iOS 6 era), no shared cache:** each iOS process had **90 MB mapped from 115 libraries**, "irrespective of whether or not those libraries are used" (P1 §6.2, p. 376).
- The whole system ran on a **1 GB** Nexus 7. The iOS reference device had **512 MB** (P1 §6, p. 374).
- Neither paper reports RSS or PSS.

### Local proxy: the macOS shared cache
I measured macOS 26.7.1 (25G241) on the Mac running this research, at `/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/`. This is **a proxy, not the iOS cache.**

The files total **5.42 GiB apparent** (`ls`) but only **1.90 GiB allocated** (`stat` block count). The gap is unexplained, most likely APFS compression or sparse regions. A copy extracted on Linux may take up the full apparent size. The per-region figures below are apparent sizes.

| Region | Size (GiB) |
|---|---|
| `dyld_shared_cache_arm64e*` total (apparent) | **5.42** (allocated 1.90) |
| text subcaches | 3.46 |
| `.dylddata` | **0.46** |
| `.dyldreadonly` | 0.13 |
| `.dyldlinkedit` | 1.37 |

- The search found **no iOS 17-26 cache size.** The only figure was a 5.93 GiB virtual span for an iOS 27 beta. That is an address range, not a file size: https://codecolor.ist/posts/2026-06-15-ios27-reworked-stub-islands/
- Measure the real size with `ipsw dyld` (or by extracting the cache from an IPSW) and summing the subcaches.

### How much must be resident

| Page class | Behaviour | Budget impact |
|---|---|---|
| Cache text and readonly (file-backed, clean) | Demand-paged and reclaimable, shared across all processes through the page cache. Only touched pages stay resident. Several GB on disk does **not** mean several GB of RAM. | Small, shared |
| LINKEDIT | Needed only for symbol lookup and fixups | Mostly cold |
| Cache DATA (0.46 GiB in the proxy) | **The danger.** A user-space loader that eagerly rebases or **re-signs arm64e authenticated pointers with the process's PAC keys** (which ioswine says it does, G1) turns those pages into **private dirty memory, per process.** | Worst case is about the full DATA size **per iOS process** (eager fixups on the whole cache) |

**Mitigations for the DATA problem (all unverified)**
- Map the cache at its unslid base, so no rebasing is needed.
- Apply fixups lazily, page by page, on first touch.
  - My understanding is that XNU's shared region slides pages at fault time in the kernel (from memory, not checked here).
  - Doing this in user space needs `userfaultfd` or a SIGSEGV trick, and **availability in sandboxes is unknown.**
- Share fixed-up pages across processes through a memfd. This works only if the PAC keys are shared. As far as I know, Linux gives each exec fresh user PAC keys (unverified).

### Estimate (unmeasured)
- **App process:** about 150-500 MB of working set for a UIKit or SwiftUI app, counting touched cache text, private DATA, heap and the CPU-rendered CoreAnimation backing stores.
- **Support processes** (launchd, notifyd, configd, cfprefsd-like services, plus a darlingserver-style Mach server): about 50-200 MB.
- **Total:** about 0.3-1 GB for one app, against a 4 GB sandbox.
- **Comparison:** the QEMU vphone default today is a 4096 MB guest (docs/research/kvm-bench-design.md). The one QEMU working-set data point in the repo is 2,123 MB with a 2 GiB guest (docs/research/bench-methods.md).
- **Verdict:** it plausibly fits, **if DATA fixups are lazy or limited to the libraries actually loaded.** Eager re-signing of a whole iOS cache per process could take 0.5 GB or more per process.

### x86_64 hosts: a separate memory verdict (reasoned, not measured)
On x86_64 the cache's arm64e text cannot run directly. A translator turns every executed cache page into **private, anonymous, per-process host code**, and the translation cache is not shared between processes unless the DBT supports a persistent or shared code cache. So the "several GB on disk is not several GB of RAM" argument holds only for the guest-side mapping. The translated code is an extra per-process cost.

Rough estimate:
- translation cache of about 100-500 MB per process;
- the DBT's own overhead on top.

That gives roughly 0.5-1.5 GB for one app plus daemons. Each daemon is translated too, unless the daemons are reimplemented natively. This probably still fits in 4 GB for **one** app, but with far less headroom than on ARM64. It is still well under full-system QEMU, which needs a 4 GB guest. **No measured data exists.**

### Measurement plan
1. Map the cache from a supplied IPSW and run a hello-world UIKit app.
2. Read `/proc/<pid>/smaps_rollup` for Pss, Private_Dirty, Shared_Clean and Rss at idle, after first frame, and after scrolling.
3. Repeat with two app instances, to see what is shared.
4. Record VmHWM.
5. Compare eager and lazy fixup modes.
6. Use the `smaps_rollup` method already in docs/research/bench-methods.md.

---

## 6. What transfers to 2026, by ROADMAP criterion

| Criterion | What Cider/Cycada did | 2026 situation and transferability |
|---|---|---|
| **Mach-O loading** | Kernel loader, then Apple dyld | **Transfers, in user space.** Darling, machismo and ioswine all load Mach-O without a kernel change. |
| **dyld shared cache** | **Not supported.** This cost 14x on fork+exit and made exec walk the filesystem (P1, p. 376). | **New work.** Device frameworks ship only inside the cache (since about iOS 3.1, from memory, unverified), so a modern design must map the cache. That has a large upside: it fixes Cider's worst measured cost. Risks: the cache format changes across iOS releases (the iOS 27 stub-island rework is one example), and the arm64e auth fixups (§5). |
| **Framework source** | Frameworks copied from the **Xcode SDK**, daemons from a device | **Does not transfer as written.** I believe modern iPhoneOS SDKs ship `.tbd` text stubs, not dylibs (**unverified in this pass**). The real binaries would have to come from user-supplied IPSWs, as the ROADMAP already notes and as ioswine does with iOS 26.6.2 (G1). **Licensing was never discussed in P1 or P2.** |
| **Mach IPC and XNU syscalls** | Duct-taped XNU in the kernel | **Transfers as a technique, moved to user space** (the darlingserver model, D1-D2). Duct-taping XNU source (APSL 2.0) into a server is proven. The **APSL obligations** must be checked against macbox's licence policy. |
| **Personas and diplomats** | Kernel `set_persona`; ELF loader inside the iOS process | **Transfers almost entirely, without kernel help.** A process hosting Mach-O code can call Linux ELF libraries (Vulkan, Mesa, glibc) through diplomat-style stubs that swap TLS and errno. Use the P2 patterns (direct, indirect, data-dependent, multi), and batch chatty calls. |
| **Graphics** | GLES v1/v2 mapped to Android GLES; EAGL reimplemented; IOSurface on GraphicBuffer | **Mostly does not transfer.** GLES has a standard counterpart on Linux; **Metal has none.** As far as I know, current UIKit and CoreAnimation render through Metal (**not verified here**). A diplomat layer would need a Metal-on-Vulkan implementation, which is a far larger, Objective-C class-based API than 344 C functions, **or** CPU rendering of CoreAnimation (ioswine renders on the CPU; its Metal-over-Vulkan path is "Not wired in yet", G1). In GPU-less sandboxes the target is lavapipe or llvmpipe. P2's lesson still holds: the cost is in the **bridge logic (EAGL or CA presentation), not the call mechanism.** |
| **UIKit and SwiftUI surface** | Unmodified Apple frameworks, plus an eventpump thread for input | **Transfers.** Run the unmodified frameworks from the cache and inject input as Mach messages, as Cider's eventpump did. Cider's no-SpringBoard approach maps to a small FrontBoard/backboardd stand-in. Modern apps need far more daemons and XPC services than iOS 6 did (cfprefsd, the containermanager, and others). **That list is unknown** and is the main risk to schedule. |
| **arm64e and PAC** | Not applicable in 2013 | **New.** iOS 17 and later run only on A12 or newer (arm64e). I expect those caches to be arm64e-only (**my own knowledge, unverified**). On hosts **without FEAT_PAuth**, the HINT-space PAC instructions (`paciasp`, `autiasp`) run as NOPs, but `braa`, `blraa`, `retab` and `ldraa` are **UNDEFINED**, so they raise SIGILL and need emulation or rewriting. Host PAC support is therefore close to a hard requirement for native speed (ioswine requires `paca`/`pacg`, G1). |
| **Page size** | Not discussed | iOS uses 16 KB pages. On 4 KB-page Linux, 16 KB-aligned segments map without trouble. On **64 KB-page kernels**, they need copying or fail to map. Unverified. |
| **JIT** | Broken by a Mach VM bug, costing 4.4x on SunSpider | `MAP_JIT` and W^X toggling (`pthread_jit_write_protect_np`, APRR-like semantics) must be emulated correctly with `mprotect`. This matters for WKWebView and JavaScriptCore. |

### ARM64 vs x86_64 hosts: separate verdicts
- **ARM64 Linux host.** Cider's premise holds: there is "no binary translation since both iOS and Android run on ARM CPUs" (P1 §7, p. 379). Near-native CPU speed is realistic, **provided the host has PAC** and a 4K or 16K page size. Hosts without PAC (Neoverse N1-class, for example Graviton2 and Ampere Altra) need PAC emulation (**unverified**; CPU list from my own knowledge).
- **x86_64 Linux host.** **The core premise fails.** Unmodified iOS arm64e code needs a CPU translator: an arm64-to-x86_64 user-mode DBT, such as QEMU's linux-user TCG, adapted to the Darwin ABI. FEX and Box64 translate the other way. "Near-native" does not hold.
  - It should still be lighter than full-system QEMU: no guest kernel, no devices, and memory as in §5.
  - **No speed figure was found.**
- **Option outside the papers, for the coordinator to consider.** macbox builds the apps itself (xtool), so on x86_64 it could recompile for a different target rather than translate. The "unmodified binary" requirement may not apply to macbox-built apps. The Apple frameworks would still need translation or replacement.

---

## 7. Code availability and licence
- **Cider/Cycada:** **no released code.** The project page lists papers and press but no repository or licence (P5). P1 and P2 do not mention a code release.
- **Patent US 9,830,176** (graphics diplomats; Andrus, AlDuaij, Nieh; assignee Columbia).
  - Priority 2013-04-19, filed 2015-05-21, granted 2017-11-28.
  - Google Patents lists it as **"Expired - Fee Related"** (P4; not a legal determination).
  - Claim scope as summarized there: surrogate-library functions that switch a thread-local memory pointer, call a matching domestic function, store errors, switch back, and run foreign code blocks before and after. That describes the diplomat mechanism.
  - No separate patent for personas or duct tape turned up **in the portion read**: the first ~100k of 283k characters.
- **Darling:** open source; I believe it is GPL (licence file **not checked in this pass**). Note macbox's policy against linking GPL code (docs/ARCHITECTURE.md). Darling is design reference only.
- **XNU source:** APSL 2.0, from memory and not checked here. Duct-taping it into a macbox component would carry those obligations.

---

## 8. Explicit unknowns
1. **Thesis P3 is unread.** It probably holds LOC counts, the full syscall coverage list, memory data and more implementation detail. It needs a human download from Academic Commons or CORE.
2. **Citing work:** the Semantic Scholar and Google Scholar pass was not completed (rate-limited, name collisions).
3. **iOS 17-26 dyld shared cache size** (text, DATA, LINKEDIT), and how much DATA a minimal UIKit app actually dirties.
4. **Real RSS and PSS** of a user-mode iOS app plus its daemons. Everything in §5 is an estimate.
5. **Whether arm64 Linux supports Syscall User Dispatch,** and from which kernel version.
6. **Per-sandbox availability** of seccomp user filters, ptrace, `userfaultfd`, `memfd` and `PR_PAC_*` prctls: E2B, Modal (gVisor), Cloudflare, Firecracker-based hosts. gVisor's seccomp, ptrace and PAC behaviour is especially uncertain.
7. **PAC availability on target ARM64 sandbox CPUs,** and whether Linux exposes PAC to user space there (`HWCAP_PACA`/`PACG`). Also the cost of software PAC emulation.
8. **Whether the modern iPhoneOS SDK contains any real dylibs** or only `.tbd` stubs. This decides whether the SDK can be a framework source at all, as it was for Cider.
9. **Which daemons and XPC services iOS 17-26 UIKit and SwiftUI apps need** to reach their first frame. Cider's list (launchd, configd, notifyd, installd) is from the iOS 5/6 era.
10. **Whether current CoreAnimation/UIKit have any non-Metal (software) render path** that a user-mode runtime can force. ioswine says it renders CA on the CPU; how it does so is unverified.
11. **arm64-to-x86_64 user-mode DBT speed** for iOS workloads. There is no data, so the x86_64 verdict is qualitative.
12. **Legal and licensing** position of loading Apple's IPSW-extracted shared cache in a hosted sandbox product. Neither paper discusses it.
13. **How to override `libsystem_kernel` inside an unmodified iOS shared cache.** No primary source shows this; Darling avoids the problem by building its own userland.
14. **Why the macOS cache files differ between apparent size (5.42 GiB) and allocated size (1.90 GiB),** and what an IPSW-extracted iOS cache occupies on a Linux filesystem.
15. **ioswine's claims** (iOS 26.6.2 cache mapping, PAC re-signing, seccomp, a working SwiftUI app). These come from one README with 5 commits and are unverified. Worth a code read before relying on them.
