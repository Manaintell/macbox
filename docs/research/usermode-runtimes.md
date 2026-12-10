# usermode-runtimes

Design input for a new macbox backend: a user-mode runtime that runs arm64 iOS and macOS app binaries as ordinary Linux processes inside an unprivileged sandbox (Docker, Firecracker, gVisor), with no kernel module, possibly no ptrace, and 4–6 GB RAM in total. It must also work on x86_64 sandboxes, which most hosted sandboxes are.

I read the docs and source of Darling (with darlingserver, darling-xnu, darling-dyld and darling-cocotron), touchHLE, dynarmic, Wine, QEMU (linux-user and bsd-user), FEX, zpoline, lazypoline and gVisor, plus the E2B Firecracker kernel configs. The shallow clones are in `/private/tmp/claude-501/s/289008262194/scratchpad/src/`, and `_source:_` paths below are relative to that directory. Nothing was built or run. "Verified" means I read it in source at the cited line. "Inferred" and "estimated" mean what they say. Every memory figure is an estimate.

## Summary

**Darling is the reuse base. Do not start from scratch.** Its 2026 tree (GPLv3) already has most of the Darwin layer this backend needs:

- **arm64 slices** (`cmake/architecture.cmake:11`).
- **A Mach-O loader for arm64.** It handles 16 KiB segment alignment on 4 KiB hosts (`src/startup/mldr/loader.c:140-183`), rewrites Apple's TPIDRRO_EL0 TSD reads (`mldr/tsd_rewrite.h:22-46`), and turns off PAC keys for arm64e executables (`mldr/mldr.c:92-129`).
- **A user-space XNU server.** darlingserver duct-tapes real XNU Mach IPC code (`darlingserver/README.md`).
- **A Darwin syscall layer on top of Linux syscalls.** It lives inside Darling's own libsystem_kernel (`darling-xnu/darling/src/libsystem_kernel/emulation/src/xnu_syscall/bsd/bsd_syscall.S:134-162`).
- **AppKit with X11 and Wayland back-ends** (darling-cocotron, MIT), a Metal→Vulkan layer, OpenSwiftUI, and a beginning of UIKit.
- **An external-emulator hook.** mldr can re-exec itself under an emulator for any guest architecture (`mldr/emu/emu_external.h:26-39`).

That last hook is the key to x86_64 sandboxes. Darling turns Darwin syscalls into Linux syscalls *inside the guest*, so stock `qemu-aarch64` linux-user can run Darling's arm64 loader and libraries on an x86_64 host. No "darwin-user" QEMU personality is needed. This is inferred from the code and has not been run.

**Verdicts:**

- **(a) Run iOS apps against frameworks from a user-supplied iOS image or device dyld_shared_cache: not feasible as a product.** Feasible as a multi-year research effort only.
  - The system code in a current device cache is arm64e (from recall; see §5). Native PAC execution needs a PAuth host.
  - Apple's own libsystem_kernel issues `svc #0x80`.
  - The real blocker is that UIKit is a client of a whole closed iOS userland: backboardd and FrontBoard, RunningBoard, IOKit GPU and display drivers, AMFI and sandbox, and dozens of XPC daemons.
  - Licensing of the image is also a problem.
  - A narrower variant is worth a spike: the iOS **Simulator** runtime from the user's own Xcode, run on Darling. Its frameworks should be plain arm64, not arm64e. That is inferred from Apple's note that arm64e "can't" be tested in Simulator, and not checked on a runtime. They are built to sit on a macOS libSystem. dyld explicitly lets simulator processes load the host's libsystem_kernel, platform and pthread (`dyld/dyld3/MachOFile.cpp:519-531`).
- **(b) Clean-room HLE UIKit subset on Darling's Darwin layer: feasible for Objective-C-ABI surfaces, unproven for Swift ones.** (Details in §7 and blocker 3.) The scope must be bounded to the apps macbox builds itself, which are compiled from source, unencrypted and plain arm64. The path is Mac Catalyst-shaped: Darling installs UIKit under `/System/iOSSupport`, and dyld already admits `PLATFORM_IOS` executables into a macOS-platform process (`dyld/dyld3/MachOFile.cpp:535-552`). The cost is UIKit itself. touchHLE's UIKit, for iPhone OS 2–4-era games, is about 7.7k lines of Rust and is self-described as "the most hacky and incomplete" (`touchHLE/README.md:49`). A modern SwiftUI/UIKit subset is a person-years effort. Darling's UIKit is about 2.1k lines of Objective-C today.
  - **Swift binary compatibility.** xtool builds SwiftPM apps against Apple's SDK (`docs/research/xtool.md:3`), so binaries reference Apple's mangled Swift symbols and type metadata in `SwiftUI`, `libswiftFoundation`, `libswiftUIKit` and others. Objective-C UIKit binds by selector name and is forgiving. A Swift framework binds by exact symbol, and its layout must match too. Darling's SwiftUI is OpenSwiftUI and its overlays are built with a Linux Swift toolchain (`darling/README.md:76-85`). The README does not claim that Apple-SDK-built Swift apps link against them, so treat that compatibility as **unverified** until Spike 1 proves it.
  - **dyld guard.** The dyld branches that admit iOS-platform executables and search `/System/iOSSupport` are compiled only under `TARGET_OS_OSX && TARGET_CPU_ARM64` (`dyld/dyld3/MachOFile.cpp:538-552`, `dyld/dyld3/PathOverrides.cpp:405-413`). Darling's arm64 dyld build must define them; on x86_64 builds they are off.

**Hosts:**

- **Native arm64:** needs FEAT_PAuth (Graviton3+ or AmpereOne) only for arm64e code. Plain arm64 apps and simulator frameworks run on any arm64 host.
- **x86_64:** QEMU linux-user (GPLv2) is the only mature arm64→x86_64 user-mode translator with LSE, PAuth and the v8.3+ instructions Apple code uses. dynarmic (0BSD) is embeddable and has the right hooks, but its A64 front end leaves LSE atomics, RCPC and PAC unimplemented (`dynarmic/src/dynarmic/frontend/A64/decoder/a64.inc:66-73,185-261,301,312`). Expect roughly 4–10× CPU slowdown under QEMU. That range comes from secondary sources and has not been measured.

**Memory (estimated):**

- **iOS-only on 4 GB:** fits natively on arm64 if the Swift build and the app do not peak together. On x86_64 it is tight, because each translated process adds about 150–250 MB, with QEMU's code cache capped at 128 MiB (`qemu/tcg/region.c:493,760-767`).
- **Build + iOS + macOS on 6 GB:** fits with about 1–2 GB headroom on either architecture. The vphone path needs 8 GB for the guest alone.

## 1. Darling (darlinghq/darling, 2026 tree)

How it runs Mach-O on Linux:

1. **Launcher.** `darling` and the launcher (`src/startup/*.c`) set up a prefix (an overlay of `/`), start darlingserver and exec `mldr`.
2. **mldr.** mldr is an ELF that maps dyld and the main Mach-O, then jumps to dyld (`mldr/mldr.c:139-143`). It parses fat slices, maps segments with `MAP_FIXED_NOREPLACE` and handles sub-page segments (`loader.c:630-680`). It builds the commpage (`mldr/commpage.c`) and the Darwin stack, and does in-place instruction rewrites (TSD).
3. **dyld.** This is Apple's dyld (APSL 2.0) with `#ifdef DARLING` patches (`dyld/src/dyld2.cpp:89,152-232`).
4. **libsystem_kernel.** This is Apple's libsyscall rebuilt from source. Every stub is changed from a trap into a call to `__darling_bsd_syscall` (`darling-xnu/libsyscall/custom/SYS.h:75-88,160`; arm64 `__fork.S:156-161`). On arm64 that function indexes a table by x16 and calls a C implementation (`bsd_syscall.S:134-162`). The implementations (`emulation/src/xnu_syscall/bsd/impl/*`: kqueue, psynch, mman, signal, xattr and more) issue *Linux* syscalls. **Darling never executes `svc #0x80`.** So no kernel module is needed, and nothing on the syscall path uses ptrace. darlingserver does still need ptrace-class permission over its clients: `process_vm_readv/writev` (`darlingserver/src/process.cpp:265`) passes the kernel's ptrace access check, and `PTRACE_ATTACH` is used for thread lookup (`src/thread.cpp:109-177`). mldr grants it with `prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY)` (`src/startup/mldr/mldr.c:271`). A sandbox that forbids ptrace entirely (Docker before kernel 4.8 without CAP_SYS_PTRACE, or a stricter custom profile) would break darlingserver.
5. **darlingserver.** A separate Linux process reached over an `AF_UNIX` `SOCK_DGRAM` socket with `SO_PASSCRED` (`darlingserver/src/server.cpp:643-659`). It implements Mach IPC, tasks, threads and kqueue channels, using XNU's own code ("duct-tape", `darlingserver/duct-tape/README.md`). It schedules Darwin threads as microthreads (fibers), with 64 KiB stacks and a pool of 8 idle stacks (`src/thread.cpp:88-90`). It reads and writes client memory with `process_vm_readv/writev` (`src/process.cpp:265`). It ptrace-attaches only to find a thread by stack address (`src/thread.cpp:109-177`). Its README draws the wineserver analogy itself.

Darling **builds** from Apple open source (APSL 2.0 and BSD): xnu and libsyscall, dyld, objc4, libdispatch, libpthread, libmalloc, libplatform, libclosure, Libc, libxpc, launchd, corefoundation, Security, configd, ICU and more (`src/external/*`, 170 submodules in `.gitmodules`).

It **reimplements** the closed frameworks:

- AppKit, CoreGraphics, QuartzCore, CoreText and CoreData via Cocotron (MIT, `cocotron/LICENSE`).
- Foundation and CoreFoundation, from Apple's OSS CF plus their own work.
- Metal through `darling-metal` (Vulkan translation, per `README.md`).
- SwiftUI from OpenSwiftUI (`README.md:85`).
- Combine and Swift overlays from a Linux Swift toolchain (`README.md:76-83`).
- A long list of stub or partial frameworks (`src/frameworks/*`).

The project's own policy is clean-room: no disassembly and no Apple binaries (`AGENTS.md`, `APP-COMPAT.md` Provenance).

**UIKit** (`src/frameworks/UIKit`, 48 files, about 2.1k lines of .m) is installed under `/System/iOSSupport`, built for 64-bit slices only. It covers compositional-layout value types, geometry, the graphics context stack and UIImage, reusing BSD Chameleon code (`src/frameworks/UIKit/README.md`). `tests/src/uikit_hello_window.m` is an "iOS-shaped application (delegate, window, view controller, label)". There is no evidence of a working UIApplication lifecycle beyond that.

**GUI (macOS):** Cocotron has X11 and Wayland back-ends (`cocotron/AppKit/X11.backend`, `cocotron/AppKit/Wayland.backend`, `cocotron/CoreGraphics/Wayland.backend`, `CoreGraphics/WaylandSupport`). The GUI tests run on **Xvfb or headless sway** (`darling/tests/qd_screen_1bit.sh:7`, `tests/carbon_menu_popup_wayland.sh:4`, `tests/appkit_menu_key_equivalents.sh:8`). That is the headless display model a sandbox needs.

The apps exercised in-tree are Darling's own and Apple-OSS ones: Finder, an installer UI, and TextEdit and Chess as submodules (`tests/finder.sh`, `tests/installer-ui.sh`). Which **third-party** GUI apps run is tracked at appdb.darlinghq.org, a JavaScript app that returned only its title when fetched. Treat "real apps run" as **unverified**.

**Emulation:**

- On arm64 hosts, x86_64 and i386 guests run in-process through FEX (`mldr/emu/fex/*`, `FEX_VERSION` 8e95a99; default `DARLING_EMU_GUESTS`, `src/startup/CMakeLists.txt:31-37`).
- PPC and m68k have their own engines.
- When the guest's page size is smaller than the host's, it re-execs under muvm (`muvm-trampoline.c:380-383`).
- Any other guest architecture can go to an external emulator. `DARLING_EMULATOR_<ARCH>` with `_LOADER` names an emulator command and a Darling loader built *for the guest architecture* (`mldr/emu/emu_external.h:26-39`). This is how arm64 programs would run on an x86_64 host: `DARLING_EMULATOR_ARM64="qemu-aarch64"` plus an aarch64 mldr. That use is inferred, and no in-tree test mentions qemu.

**License:** GPLv3 for Darling, darlingserver (file headers, `darlingserver/src/server.cpp:1-20`) and mldr. Bundled Apple components are APSL 2.0 (`darling-xnu/APPLE_LICENSE`) or BSD. Cocotron is MIT. macbox's rule is "No GPL or AGPL code is linked into macbox" (`docs/ARCHITECTURE.md`). Darling must therefore run as separate processes, the same way QEMU does today. That is natural, because Darling is a set of processes.

## 2. touchHLE (Rust, MPL-2.0 source, GPLv3 binaries)

touchHLE replaces iOS instead of emulating it. The emulated CPU (dynarmic, 32-bit A32) runs only the app binary and a few bundled dylibs, and touchHLE itself provides Foundation, UIKit, OpenGL ES, OpenAL and others in Rust (`README.md:5`). Framework calls are linked by writing `svc #imm` stubs into the guest's lazy-symbol stubs. The CPU loop exits on SVC and dispatches to Rust (`src/dyld.rs:199-212,420-450,634-653`; `src/cpu.rs:114,299`). There are 76k lines of Rust in total: Foundation 13.8k, UIKit 7.7k, CoreGraphics 3.1k, CoreAnimation 2.9k, OpenGL ES 2.4k.

It supports iPhone OS 2.x–4.x. 64-bit iOS is listed as "[Never]" (`README.md:11`). The linked maintainer comment gives three reasons:

- "it would be a miracle if touchHLE could support even iOS 6"; each OS version makes apps more complex.
- "touchHLE's code assumes 32-bit throughout".
- Lack of interest in that era of apps.

(Source: https://api.github.com/repos/touchHLE/touchHLE/issues/comments/1777098259)

Lessons for macbox:

1. HLE scales with the API surface apps actually touch. Games use little UIKit, so touchHLE's GL and AL are "probably complete enough" but its UIKit is "hacky and incomplete" (`README.md:49`). Agent-test apps are UIKit and SwiftUI-heavy, which is the hard part.
2. Compatibility grows app by app, while Darling forbids app-specific hacks (`darling/AGENTS.md` §1).
3. Store binaries must be decrypted (`README.md:55`). macbox's own builds are unencrypted.
4. HLE plus a JIT gives host-independent execution: touchHLE ships on x64 Windows and macOS and on Android.

## 3. Wine and Proton: design and what made them fast

- **Loader and API.** Wine is a user-space PE loader (ntdll) plus reimplemented Win32 DLLs. Windows code runs natively on x86. Unix-side helpers sit behind a PE/Unix split (`dlls/ntdll/unix/*`).
- **wineserver.** A separate process (`server/*.c`: handles, processes, threads, sync objects, message queues, registry and more, 61 files) owns cross-process kernel-object state. LGPL-2.1 (`wine/LICENSE`).
- **Direct syscalls.** Apps that issue raw `syscall` instructions (anti-cheat, DRM) are caught with Syscall User Dispatch on x86_64. Wine enables SUD per thread, allowing only its own libc range (`dlls/ntdll/unix/signal_x86_64.c:2891-2893`), and handles SIGSYS (`:2616-2629,2839`). `signal_arm64.c` has no SUD.
- **Speed: CPU and synchronization.** CPU code runs natively. Synchronization moved off the wineserver round-trip, first through esync/fsync, now through the upstream **ntsync** kernel driver (`dlls/ntdll/unix/sync.c:64-65,312-327`; `server/inproc_sync.c`).
- **Speed: graphics (Proton).** Proton's graphics speed comes from D3D→Vulkan translation (DXVK, VKD3D-Proton), outside Wine proper.

Lesson: a server process is correct, but every hot-path round-trip to it is a performance bug. darlingserver is in the same position for `mach_msg`, semaphores and kqueue. Budget for in-process fast paths, as Darling's kqchannels already do.

## 4. Catching Darwin syscalls on Linux

The hazard on arm64: Apple code issues `svc #0x80` with the call number in **x16**. Linux ignores the SVC immediate and takes the number from **x8**. QEMU's linux-user models exactly that (`qemu/linux-user/aarch64/cpu_loop.c:170-177`, `do_syscall(env, env->xregs[8], ...)`). An Apple `svc` that is not intercepted therefore runs whatever Linux syscall x8 happens to name.

Darling avoids the problem by rebuilding libsyscall. Anything that brings Apple's *binary* libsystem_kernel (scenario a), or an app with inline `svc`, needs interception.

| Mechanism | arm64 | x86_64 | Docker default | gVisor | Firecracker (E2B kernels) | Cost |
|---|---|---|---|---|---|---|
| Syscall User Dispatch (`PR_SET_SYSCALL_USER_DISPATCH`) | **Not available.** SUD depends on `GENERIC_ENTRY` (linux `arch/Kconfig:117-124`), and arm64 selects only `GENERIC_IRQ_ENTRY` (`arch/arm64/Kconfig:134`, Linux 7.4-rc6) | Linux 5.11+ (Wine uses it) | allowed (`prctl` allowed) | **EINVAL**: no case in `pkg/sentry/syscalls/linux/sys_prctl.go:37-374` | x86_64 config has `CONFIG_GENERIC_ENTRY=y` (`fc-kernels/configs/x86_64/6.1.158.config:608`), so SUD is likely available (inferred: I grepped the config for GENERIC_ENTRY, not for SYSCALL_USER_DISPATCH) | SIGSYS per trapped call (µs) |
| seccomp-bpf `SECCOMP_RET_TRAP` filtered on `instruction_pointer` | yes | yes | allowed: `seccomp` and `prctl` are SCMP_ACT_ALLOW in moby `default.json`. TRAP should outrank the outer ERRNO, per the kernel's precedence of stacked filters (recall, not re-read) | implemented (`pkg/sentry/kernel/seccomp.go:246-260`) | `CONFIG_SECCOMP_FILTER=y` (arm64 `:657`, x86_64 `:660`) | SIGSYS per trapped call; one BPF run on every syscall |
| ptrace (gVisor's old platform, strace-style) | yes | yes | allowed on kernel ≥4.8 (moby `default.json`) | implemented by gVisor itself (recall; `pkg/sentry/kernel/ptrace.go` not read) | yes | 2+ context switches per call. zpoline claims it is "100 times faster than ptrace" (`zpoline/README.md:4`). It also occupies the tracer slot |
| Binary rewriting | **easy**: 4-byte `svc` → `b veneer` (x30 must not be clobbered, so per-site veneers that branch back to site+4 and set NZCV.C for Darwin errors) | hard: zpoline (Apache-2.0) is x86-64 only (`README.md:30`) and needs `mmap_min_addr=0` (root). lazypoline (MIT) is x86-64 and needs SUD (`README.md:67`) | n/a | n/a | n/a | about a function call |
| Rebuild libsyscall (Darling) | yes | yes | n/a | n/a | n/a | function call |

**Recommendation (native arm64).** Keep Darling's rebuilt libsystem_kernel for (b). For any Apple binary code (a, or the Simulator spike):

- Rewrite `svc #0x80` and the TPIDRRO pairs at load. Do it *lazily per page*: map text without exec, patch on the first exec fault, then mprotect RX. Only touched pages become private.
- Install a seccomp filter that TRAPs every syscall whose instruction pointer is outside the runtime's own text, as an exhaustive safety net.
- Do not depend on SUD (absent on arm64) or ptrace (absent or slow under gVisor, and it breaks debuggers).

**Under a translator (x86_64).** The translator sees every `svc` first, so interception is free there.

## 5. arm64e, PAC, pages, TLS, x18

- **Who is arm64e.** From recall, not verified: iPhone support for iOS 17+ starts at A12 (iPhone XS/XR), but iPadOS 17 and 18 still supported some A10/A10X iPads, so iPad caches of those releases may carry an arm64 cache too. Apple documents arm64e for "devices using the Apple A12 or later" and notes "You can't test using Simulator". (Source: https://developer.apple.com/documentation/security/preparing-your-app-to-work-with-pointer-authentication, JSON variant.) It follows that system code in a current device cache is arm64e (inferred), while simulator runtimes are plain arm64. Third-party arm64e is opt-in through build settings, and most App Store apps ship arm64 (inferred; not verified per app). Apple's doc also introduces **PAuth_LR**, an Armv9.5 extension that I believe no rentable server core implements (recall). If system code adopts it, native execution on Graviton breaks (risk, unverified).
- **Can a loader set Apple's keys? It does not need to.** The arm64e ABI fixes key choice and discriminators, not key values. Linux keys are per process and random. User space can only reset them (`PR_PAC_RESET_KEYS`) or disable them (`PR_PAC_SET_ENABLED_KEYS`, Linux 5.13+); it cannot set them. Cross-process pre-signed pointers would break, so the runtime's dyld must sign the cache's `__AUTH` fixups per process, which dirties those pages. Darling sidesteps all of this by disabling all four keys for arm64e executables. PAC instructions then pass pointers through unchanged, so arm64 and arm64e code interoperate (`mldr/mldr.c:92-129`).
- **Where key-disabling fails.**
  - **gVisor:** `PR_PAC_SET_ENABLED_KEYS` falls to `default: EINVAL` (`gvisor/pkg/sentry/syscalls/linux/sys_prctl.go:354-374`).
  - **QEMU linux-user:** the same, since only `PR_PAC_RESET_KEYS` is handled (`qemu/linux-user/syscall.c:6773-6777,6873-6876`). A runtime under QEMU or gVisor would need full arm64e signing in its own dyld, or a QEMU patch, for example `-cpu max,pauth=off` combined with NOP-ing the PAC opcodes.
  - **Hosts without FEAT_PAuth:** Graviton2 and Ampere Altra (N1) have none (`docs/research/arm64-kvm-hosts.md:39`). Non-HINT PAC instructions (`RETAA`, `BRAA`, `LDRAA`, `PACIA Xd,Xn`) are UNDEFINED there, so arm64e code SIGILLs natively. Graviton3+ (V1) and the E2B arm64 kernel config support it (`fc-kernels/configs/arm64/6.1.158.config:449-450`). gVisor's KVM platform enables PTRAUTH vCPU features when the host has them (`pkg/sentry/platform/kvm/machine_arm64_unsafe.go:106-115`).
- **Other instructions.** The A12 baseline (Armv8.3) means LSE atomics, RCPC (`LDAPR`), JSCVT and FCMA. The runtime must also report a CPU family with no AMX through the commpage and `hw.optional` sysctls, so Accelerate's undocumented AMX paths are not taken (inferred).
- **16 KiB pages.**
  - 4 KiB hosts are the easy direction. mldr maps arm64 segments at `max(host, 16K)` granularity (`loader.c:140-183,641-660`). The runtime must still report `vm_page_size`/`hw.pagesize` as 16384 and honour 16K alignment in `vm_allocate`, because libmalloc assumes it.
  - 64 KiB hosts work but waste memory.
  - The reverse case, 4K guests on a 16K host, is the one Darling sends to muvm (`muvm-trampoline.c:380-383`).
  - E2B arm64 is 4 KiB pages with 48-bit VA (`config:381-386`).
  - A modern arm64 shared cache prefers addresses from 6 GiB up (`loader.c:536`). Fine with 47/48-bit VA, but check 39-bit-VA kernels.
- **TPIDRRO_EL0.** Darwin keeps the TSD base, with the CPU number in bits 0–2, in TPIDRRO_EL0. Linux user space cannot set it and reads zero. mldr rewrites each `mrs Xt,TPIDRRO_EL0; and Xt,Xt,#~7` pair in place to `mrs Xt,TPIDR_EL0; ldr Xt,[Xt,#slot]` (`mldr/tsd_rewrite.h:22-46`). The read cannot be trapped, so for Apple binaries (a) every image that inlines `_os_tsd_get_direct` gets patched, which privatizes those pages (memory cost; lazy patching helps). Under a translator the register is just emulator state: dynarmic has a `tpidrro_el0` pointer (`dynarmic/src/dynarmic/interface/A64/config.h:195-201`), and QEMU can patch it.
- **x18.** Apple reserves x18 and never uses it. Linux AAPCS64 code may treat it as a temporary. Apple code therefore never depends on it, and the runtime may clobber or even use it. Low risk. (This is the reverse of Wine-on-arm64, where Windows code *does* use x18 for the TEB.)
- **Signals and exceptions.** Darwin signal numbers, `ucontext` and `mcontext` layouts differ, and many apps install Mach exception ports (crash reporters, Swift runtime). Darling translates both. This is a correctness area, not a blocker.

## 6. x86_64 hosts: arm64 → x86_64 user-mode translation

**Direction check:**

- **FEX** (MIT) is x86/x86-64 on ARM64: "FEX allows you to run x86 applications on ARM64 Linux devices" (`FEX/Readme.md:2-3`).
- **box64** (MIT, from recall) is x86_64 on ARM64, RISC-V and LoongArch.
- **Rosetta for Linux** runs x86_64 on Apple-silicon Linux VMs.
- **Hangover** runs x86 Windows apps on ARM64 Wine through FEX or box64.

**None of these four translates arm64 guests on x86_64 hosts.**

Tools that do translate arm64 guest code on x86_64:

| Tool | License | A64 coverage | Embeddable with our own syscall layer? | Overhead |
|---|---|---|---|---|
| **QEMU linux-user** (`qemu-aarch64`) | GPLv2. `linux-user/` and `bsd-user/` accept GPLv2-only contributions (`qemu/LICENSE`) | Most complete: LSE, PAuth (`linux-user/aarch64/elfload.c:163`, `cpu_loop.c:253`), SVE/SME | Its syscall layer is Linux-only. The OS-personality precedents are **bsd-user** (FreeBSD; `qemu/bsd-user/`, `docs/user/main.rst:257`) and the historical **darwin-user**, removed around 2012 as "orphaned, not compiling for a long time" (https://lists.gnu.org/archive/html/qemu-devel/2012-04/msg02097.html). **Darling makes a new personality unnecessary**: Darwin calls become Linux calls inside the guest, so plain linux-user suffices. Only raw `svc #0x80` from Apple binaries needs a small `cpu_loop.c` patch to route on the immediate or on x16 | Code cache ≤128 MiB per process by default (`tcg/region.c:493,760-767`: `min(128 MiB, physmem/8)`). Speed **unmeasured here**. Secondary reports: about 4–5× on a loop micro-benchmark, about 10× on a compile workload, and Linaro gives 12× slower than KVM for an aarch64 *system* guest (https://www.linaro.org/blog/qemu-a-tale-of-performance-analysis/, https://www.mail-archive.com/arch-general@lists.archlinux.org/msg03115.html) |
| **dynarmic** | 0BSD (`dynarmic/LICENSE.txt`) | A64 v8.0. LSE CAS/LDADD/SWP, LDAPR, all PAC and LDRAA are commented out (`a64.inc:66-73,185-261,301,312`; checked in the azahar-emu fork; merryhime upstream may differ) | **Yes, designed for it.** `CallSVC`, `ExceptionRaised`, cache-op callbacks, bring-your-own memory with a fastmem arena, `tpidr_el0`/`tpidrro_el0` pointers (`interface/A64/config.h:122-135,195-264`). touchHLE does exactly this for A32 | Fastest of the embeddable options (inferred from its use in yuzu-class emulators); not measured |
| **Unicorn / Qiling** | GPLv2 (QEMU-derived; recall, not checked) | QEMU-5-era A64 | Yes (hooks). Qiling has a partial macOS personality (not verified here) | Slower than linux-user (per-instruction hook design; inferred) |
| Ryujinx ARMeilleure | MIT, C# (recall; upstream archived, forks continue) | A64 for the Switch | Possible but .NET-hosted | not measured |

No user-mode arm64→x86_64 JIT implements a Darwin personality today. The practical design is the one Darling's hook already implies: `DARLING_EMULATOR_ARM64="qemu-aarch64 [-cpu max]"` with `DARLING_EMULATOR_ARM64_LOADER=<aarch64 mldr>` (`emu_external.h:30-39`).

- Darling's *x86_64* daemons and darlingserver (a native ELF) run natively.
- Only the arm64 app process is translated. This needs Darling built with `DARLING_ARCHS="x86_64;arm64"` (`cmake/architecture.cmake:3-11`).

Caveats (all inferred; none run):

1. **ptrace.** darlingserver's ptrace thread lookup (`thread.cpp:109-177`) would see QEMU's host registers.
2. **Address identity.** `process_vm_readv` (`process.cpp:265`) needs guest address == host address, so use `-B 0`/`QEMU_GUEST_BASE` (`linux-user/main.c:364-367,498`). gVisor supports `process_vm_readv` (`gvisor/pkg/sentry/syscalls/linux/linux64.go:345,698`).
3. **Blocked prctls.** QEMU refuses guest `PR_SET_SECCOMP` (`syscall.c:6864-6871`) and PAC key enabling.
4. **muvm.** Darling's muvm logic is for the opposite direction.
5. **Licensing.** QEMU stays a separate process. That is compatible with macbox's no-linking rule.
6. **No binfmt_misc needed.** The hook execs `<emulator> <args> <loader> ...` directly in place of mldr (`emu_external.h:39`). So no root binfmt registration is required, and `qemu-aarch64` works unprivileged by direct invocation.
7. **Child processes are an open question.** When a translated arm64 process starts a child, the exec presumably goes back through the host's native mldr, which re-dispatches to the emulator. That is inferred and not traced in `emu_external.c`.
8. **User mode versus full system.** linux-user translates only user code, with no MMU, kernel or device emulation, so it should be much cheaper than the full-system TCG vphone path. The in-house TCG baseline for that path is WDA ready 110-152 s after job start and a 7-11 s app install on c4d-standard-16 (`docs/research/bench-methods.md:70`). There is no user-mode figure to compare yet.

**Recommendation for x86_64:** use QEMU linux-user now, carrying a small patch for `svc #0x80` and PAC key handling. Evaluate dynarmic plus LSE/RCPC patches only if QEMU's overhead or GPLv2 becomes the constraint. Plain-arm64 targets (macbox-built apps, simulator frameworks) avoid the PAC work entirely.

## 7. macOS apps, and what an iOS runtime shares with them

**Shared with the iOS runtime (one Darwin layer):**

- mldr, dyld and the commpage.
- libSystem: libsystem_kernel with the Linux shim, libpthread, libdispatch, libmalloc, libxpc, Libc.
- darlingserver (Mach IPC, tasks, kqueue).
- launchd, notifyd, cfprefsd, distnoted.
- objc4, the Swift runtime, CoreFoundation and Foundation.
- CoreGraphics (Onyx2D), CoreText, ImageIO, QuartzCore.
- Metal→Vulkan, and the X11/Wayland surface back-end.
- OpenSwiftUI, which serves SwiftUI apps on both platforms.

Darling already installs UIKit as a Catalyst-style framework under `/System/iOSSupport`. dyld admits `PLATFORM_IOS` MH_EXECUTEs into macOS-platform processes on arm64 (`dyld/dyld3/MachOFile.cpp:535-552`). An iOS app is therefore just another Darwin process with UIKit in its load path. That is Apple's own "iOS apps on Apple-silicon Macs" model.

**Divergent between the two:**

| macOS | iOS |
|---|---|
| AppKit (Cocotron, about 169k lines of .m in darling-cocotron AppKit) | UIKit (about 2.1k lines today) |
| WindowServer / CGS: Cocotron draws straight into X11/Wayland windows | backboardd/FrontBoard and the UIScene lifecycle, which must be emulated in-process or in a small "springboard" daemon |
| NSEvent | UIEvent/UITouch, so pointer → touch synthesis |
| Main-menu and window semantics | Safe-area and status-bar layout |

**What Darling achieves for macOS GUI in 2026 (verified in-tree):**

- AppKit, Carbon and QuickDraw test programs run on Xvfb or headless sway.
- The Finder and installer UI have scripted tests (`tests/finder.sh`, `tests/installer-ui.sh`).
- API-surface fixes come from real-app compatibility reports (`APP-COMPAT.md`).

Not verified: which commercial apps run, and how well. I tried to fetch appdb.darlinghq.org, but it is a JavaScript app and returned only its title. Agent control would reuse X11/Wayland: screenshots through `xwd`/grim, input through XTest or virtual-keyboard/pointer protocols (the Darling tests already use the latter), and accessibility through Darling's `libaccessibility`/`libScreenReader` (status unknown).

## 8. Memory budgets (all estimates)

Derivations:

- **darlingserver:** 64 KiB per Darwin thread, plus 8 idle stacks (`thread.cpp:88-90`), plus XNU zone heaps. Estimate 15–40 MB.
- **Darling base processes:** launchd plus about 6–10 daemons at 5–15 MB each, so 60–150 MB.
- **Display:** Xvfb or headless sway with lavapipe/llvmpipe, 80–250 MB.
- **App process:**
  - iOS: device apps are typically 100–300 MB. Add the software-GPU surfaces, and the privatized `__AUTH`/rewritten pages when Apple binaries are used.
  - macOS: AppKit apps 150–500 MB.
- **QEMU per translated process:** code cache up to 128 MiB (`tcg/region.c:493,760-767`), plus about 30–80 MB of QEMU and TB metadata, so +150–250 MB each. Darwin daemons stay native x86_64, so only the 1–2 app processes pay this.
- **dynarmic:** its code cache is configurable, so it can come in lower than QEMU.
- **Agent, MCP and macbox:** 300–600 MB.
- **Swift build:** swift-frontend at 0.3–1 GB per job, so 1–2 GB at `-j2`.

| Workload | Native arm64 | x86_64 + QEMU |
|---|---|---|
| Runtime base (darlingserver, launchd, daemons) | 0.1–0.2 GB | 0.1–0.2 GB (native x86_64 daemons) |
| Display + software GPU | 0.1–0.25 GB | 0.1–0.25 GB |
| iOS app | 0.15–0.4 GB | 0.3–0.65 GB |
| **iOS-only runtime total** | **0.35–0.85 GB** | **0.5–1.1 GB** |
| + agent and macbox | 0.3–0.6 GB | 0.3–0.6 GB |
| + Swift build (`-j2`) | 1–2 GB | 1–2 GB |
| **4 GB iOS-only verdict** | Fits (1.7–3.5 GB). Run the build and the app sequentially, or cap `-j` | Tight (1.8–3.7 GB). Use `-j1`/`-j2` and avoid a concurrent build and run |
| + macOS app (6 GB target) | +0.15–0.5 GB | +0.3–0.75 GB |
| **6 GB build + iOS + macOS** | 1.85–4.0 GB, 2+ GB headroom | 2.1–4.5 GB, 1.5+ GB headroom |

For comparison, vphone needs MEM=8G for the guest alone (`docs/research/vphone-linux.md`).

For scenario (a), add the iOS daemons the closed UIKit needs (often 20+ processes) and a much larger dirty working set. 4 GB is then unlikely, and under QEMU each extra arm64 daemon also pays the per-process translator overhead.

## Facts

- **Darling scope**: Darling is "a Mach-O binary loader and a userspace kernel server (darlingserver) that implements macOS's Mach IPC, POSIX, and Darwin syscall interfaces on top of Linux". It reimplements Foundation, AppKit (Cocotron), CoreAudio and CoreFoundation, and its low-level parts (XNU, libSystem, Security) come from Apple OSS. GPLv3.  
  _source: darling/README.md:32-43_
- **Darling arm64 slice**: `DARLING_SUPPORTED_ARCHS i386 x86_64 arm64`; the arm64 triple is aarch64-apple-darwin20.  
  _source: darling/cmake/architecture.cmake:11-20_
- **Darwin syscall dispatch (arm64)**: `__darling_bsd_syscall` loads `___bsd_syscall_table[x16]` and `blr`s to a C handler; unknown numbers go to `___unknown_syscall`.  
  _source: darling-xnu/darling/src/libsystem_kernel/emulation/src/xnu_syscall/bsd/bsd_syscall.S:134-162_
- **libsyscall stubs rebuilt**: `#define UNIX_SYSCALL_SYSENTER call __darling_bsd_syscall`; arm64 fork: "route through __darling_bsd_syscall instead of svc trap".  
  _source: darling-xnu/libsyscall/custom/SYS.h:88; custom/__fork.S:156-161_
- **darlingserver transport**: AF_UNIX SOCK_DGRAM at `<prefix>/.darlingserver.sock` with SO_PASSCRED; microthreads with 64 KiB stacks, 8 idle.  
  _source: darlingserver/src/server.cpp:643-659; src/thread.cpp:88-90_
- **darlingserver memory access**: it uses process_vm_readv/writev, and ptrace only for the stack-hint thread lookup. mldr permits this with PR_SET_PTRACER_ANY.  
  _source: darlingserver/src/process.cpp:265; src/thread.cpp:109-177; darling/src/startup/mldr/mldr.c:271_
- **16K segments on 4K hosts**: mldr uses max(host page, 16 KiB) for arm64 segment rounding, with a sub-page fallback.  
  _source: darling/src/startup/mldr/loader.c:140-183,630-680_
- **TPIDRRO rewrite**: Linux cannot set TPIDRRO_EL0 (it reads as zero), so mldr rewrites the `mrs/and` pair into `mrs TPIDR_EL0; ldr [slot]`.  
  _source: darling/src/startup/mldr/tsd_rewrite.h:22-46_
- **PAC disabled for arm64e**: mldr calls `prctl(PR_PAC_SET_ENABLED_KEYS, all, 0)` for arm64e executables (and for all processes with an opt-in), because Darling's libraries are plain arm64.  
  _source: darling/src/startup/mldr/mldr.c:92-129_
- **Darling emulation**: FEX in-process for x86_64 and i386 guests on arm64 hosts; an external emulator with a guest-arch loader for others; muvm when the host page is larger than 4 KiB.  
  _source: darling/src/startup/CMakeLists.txt:23-70; mldr/emu/emu_external.h:26-39; muvm-trampoline.c:380-383_
- **Darling UIKit**: installed under /System/iOSSupport, 64-bit only. It provides layout values, geometry, the graphics-context stack and UIImage (Chameleon BSD reuse), plus a hello-window test.  
  _source: darling/src/frameworks/UIKit/README.md_
- **Darling GUI display**: tests run on Xvfb or headless sway; Cocotron has Wayland and X11 back-ends. Cocotron is MIT.  
  _source: darling/tests/qd_screen_1bit.sh:7; cocotron/AppKit/X11.backend, AppKit/Wayland.backend, CoreGraphics/Wayland.backend; cocotron/LICENSE_
- **dyld iOS-on-Mac**: on arm64 macOS, a PLATFORM_IOS MH_EXECUTE is loadable into a macOS process, and iOS processes may load Catalyst and macOS dylibs. Simulator processes may load the host's libsystem_kernel, platform and pthread.  
  _source: dyld/dyld3/MachOFile.cpp:514-555_
- **touchHLE**: an HLE emulator for early iOS; dynarmic runs only the app and a few dylibs. 64-bit iOS: "Never". MPL-2.0 source, GPLv3 binaries.  
  _source: touchHLE/README.md:5,11,121-125_
- **touchHLE linking**: lazy stubs are replaced with `svc` and the host handles the SVC.  
  _source: touchHLE/src/dyld.rs:199-212,420-450,634-653_
- **Wine SUD**: `prctl(PR_SET_SYSCALL_USER_DISPATCH, ON, libc_addr, libc_size, ...)` per thread on x86_64 Linux, with a SIGSYS handler.  
  _source: wine/dlls/ntdll/unix/signal_x86_64.c:167-171,2616-2629,2839,2891-2893_
- **Wine ntsync**: ntdll uses the Linux ntsync driver ioctls when available.  
  _source: wine/dlls/ntdll/unix/sync.c:64-65,312-327_
- **SUD not on arm64**: SYSCALL_USER_DISPATCH depends on GENERIC_ENTRY; arm64 selects GENERIC_IRQ_ENTRY only (Linux 7.4-rc6).  
  _source: https://raw.githubusercontent.com/torvalds/linux/master/arch/Kconfig (lines 105-124); arch/arm64/Kconfig (line 134)_
- **Docker default seccomp**: seccomp and prctl are allowed; ptrace and process_vm_readv are allowed on kernel ≥4.8, and unconditionally with CAP_SYS_PTRACE.  
  _source: https://raw.githubusercontent.com/moby/profiles/main/seccomp/default.json_
- **gVisor**: SECCOMP_RET_TRAP is implemented; prctl has no PAC or SUD cases (EINVAL); process_vm_readv is supported.  
  _source: gvisor/pkg/sentry/kernel/seccomp.go:246-260; pkg/sentry/syscalls/linux/sys_prctl.go:354-374; linux64.go:345,698_
- **E2B Firecracker kernels**: arm64 has 4K pages, VA_BITS=48, PTR_AUTH=y and SECCOMP_FILTER=y. x86_64 has GENERIC_ENTRY=y (so SUD is possible) and SECCOMP_FILTER=y.  
  _source: fc-kernels/configs/arm64/6.1.158.config:381-386,449-450,657; x86_64/6.1.158.config:608,660_
- **zpoline / lazypoline**: zpoline is x86-64 only, Apache-2.0, and "100 times faster than ptrace". lazypoline needs SUD (kernel ≥5.11), MIT.  
  _source: zpoline/README.md:4,30; zpoline/LICENSE; lazypoline/README.md:11,67; lazypoline/LICENSE_
- **QEMU aarch64 syscall ABI**: EXCP_SWI calls do_syscall with xregs[8] and ignores the immediate.  
  _source: qemu/linux-user/aarch64/cpu_loop.c:170-177_
- **QEMU user code cache**: user-only default 128 MiB, `tb_size = min(default, physmem/8)`.  
  _source: qemu/tcg/region.c:487-505,760-767_
- **QEMU prctl**: PR_PAC_RESET_KEYS is supported; PR_SET_SECCOMP is refused; anything else is EINVAL.  
  _source: qemu/linux-user/syscall.c:6773-6777,6864-6876_
- **QEMU license**: GPLv2; linux-user and bsd-user accept GPLv2-only contributions.  
  _source: qemu/LICENSE_
- **dynarmic**: A32/A64 guests on x86-64/AArch64 hosts; 0BSD. It has CallSVC, tpidrro_el0 and fastmem hooks. LSE, RCPC and PAC decoders are commented out (azahar-emu fork).  
  _source: dynarmic/README.md; LICENSE.txt; src/dynarmic/interface/A64/config.h:122-135,195-264; src/dynarmic/frontend/A64/decoder/a64.inc:66-73,185-261,301,312_
- **FEX direction**: x86 on ARM64, MIT.  
  _source: FEX/Readme.md:2-3; FEX/LICENSE_
- **QEMU darwin-user**: removed upstream around 2012 as orphaned and not compiling.  
  _source: https://lists.gnu.org/archive/html/qemu-devel/2012-04/msg02097.html_
- **arm64e devices**: A12+ devices support arm64e; arm64e cannot be tested in the Simulator; PAuth_LR is a new optional measure.  
  _source: https://developer.apple.com/tutorials/data/documentation/security/preparing-your-app-to-work-with-pointer-authentication.json_

## Reuse, build, blockers

**Reusable (with licenses):**

- Darling: mldr, darlingserver, libsystem_kernel shim, launchd and daemons, CF/Foundation, Cocotron AppKit, Metal→Vulkan, OpenSwiftUI integration. GPLv3, with APSL 2.0, BSD and MIT parts. Run it as processes.
- Apple OSS: dyld, objc4, libdispatch, xnu. APSL 2.0.
- Cocotron (MIT) and Chameleon (BSD) for UIKit scaffolding.
- QEMU linux-user (GPLv2, as a process) or dynarmic (0BSD, embeddable) for x86_64.
- From touchHLE (MPL-2.0, file-level copyleft): ideas, Mach-O/plist/nib parsing patterns, and the nibarchive crate.
- Wine: design patterns only.

**Must build:**

1. A UIKit subset on Darling (UIApplication and UIScene lifecycle, UIView/CALayer tree on QuartzCore, UIWindow, controls, Auto Layout via Cocotron's CoreAutoLayout, text input, touch synthesis), plus a small FrontBoard/backboard stand-in.
2. macbox glue: a `DeviceBackend` for the runtime that maps install, launch, screenshot, tap and logs onto prefix paths, the display server and `log`.
3. For x86_64: Darling built with dual slices and QEMU wiring, with patches for `svc #0x80` and PAC prctl.
4. For any Apple binary code: lazy `svc`/TPIDRRO rewriting, the seccomp safety net and arm64e signing in dyld.
5. Benchmarks of memory and CPU per sandbox.

**Blockers, ranked by severity:**

1. **(a) only, critical.** Apple's closed iOS userland: UIKit and CoreAnimation depend on backboardd, FrontBoard, RunningBoard, IOKit display and AGX GPU user clients, AMFI and sandbox, and many XPC daemons. Also critical: the legal status of redistributing or even running a user-supplied iOS image off Apple hardware, and FairPlay-encrypted store apps.
2. **Critical for both.** Rendering without a GPU: CoreAnimation → Metal → Vulkan → lavapipe. Correctness and speed are unknown.
3. **High.** UIKit fidelity and scope for (b): person-years for broad apps, months for a test-app subset. The sub-blocker is Swift ABI. Apple-SDK-built Swift and SwiftUI apps need replacement frameworks that export Apple's exact mangled symbols, metadata and layouts; OpenSwiftUI's ABI match is unverified. Objective-C-only surfaces are much easier.
4. **High on x86_64.** Translation cost of about 4–10× (unmeasured), and no translator with a Darwin personality. This is mitigated by Darling's in-guest Linux shim, though that is untested.
5. **High.** Mach IPC throughput through darlingserver round-trips, the wineserver lesson.
6. **High for arm64e, low for plain arm64.** PAC: Graviton2 and Altra cannot run arm64e natively; gVisor and QEMU refuse key disabling; dynarmic lacks PAC and LSE; PAuth_LR is a future risk.
7. **Medium.** Raw-`svc` interception on arm64 without SUD, solved by rewriting plus seccomp TRAP.
8. **Medium.** TPIDRRO_EL0, solved by Darling's rewriting, at a page-privatization cost for Apple binaries.
9. **Medium.** GPL process boundaries: fine architecturally, but they shape distribution of the sandbox image.
10. **Low.** 16K pages on 4K hosts (solved in mldr), x18, signal and ucontext translation (solved in Darling).

## Open questions

- Does Darling's arm64 build actually boot today on a 4K-page arm64 Linux host (Graviton), and inside Docker, gVisor and Firecracker? Nothing here was run.
- Does `DARLING_EMULATOR_ARM64=qemu-aarch64` work end to end on x86_64, including darlingserver's ptrace and process_vm paths across QEMU, and exec of child processes?
- Do Apple-SDK-built Swift and SwiftUI binaries link against Darling's Swift overlays and OpenSwiftUI (exact mangled-symbol and metadata ABI)?
- Measured QEMU linux-user slowdown and RSS for a UIKit-shaped arm64 workload, and dynarmic's A64 status in merryhime upstream versus the azahar fork.
- Can the iOS Simulator runtime from a user's Xcode load on Darling? Which CoreSimulator host services (launchd_sim, SimFramebuffer, Metal host bridge) would need stand-ins? Its plain-arm64 status is the main attraction. Licence terms match the Xcode-on-Apple-hardware caveat macbox already has with its SDK extraction.
- The real-app list for Darling GUI (appdb.darlinghq.org; my fetch returned only the page title) and Metal→Vulkan maturity under lavapipe.
- Whether current iOS system code uses PAuth_LR instructions.

## Recommendation

Pursue (b) on Darling. Treat (a) as out of scope.

1. **Spike 1 (1–2 weeks, arm64 Graviton3 Docker):** build Darling arm64; run a macbox-built SwiftUI "hello" macOS app, a macbox-built (xtool) iOS SwiftUI app and Darling's `uikit_hello_window` on headless sway. The first question is whether Apple-SDK-built Swift binaries bind to Darling's Swift overlays and OpenSwiftUI at all, which means checking dyld symbol errors. Record RSS per process.
2. **Spike 2 (1 week, x86_64 E2B or Modal):** build Darling `x86_64;arm64` and run the same arm64 binaries through `DARLING_EMULATOR_ARM64=qemu-aarch64`. Measure slowdown and memory against the 4 GB and 6 GB budgets above.
3. **Spike 3 (time-boxed, optional):** try loading a user-supplied iOS Simulator runtime's UIKitCore on Darling. If it works, it beats a clean-room UIKit on fidelity, with a licensing caveat. If not, invest in Darling's UIKit. Go SwiftUI-first (OpenSwiftUI, which serves both iOS and macOS targets) only if Spike 1 shows ABI compatibility with Apple-SDK-built binaries. Otherwise go Objective-C UIKit first, and consider building macbox test apps against Darling's own SDK headers and Swift modules.
