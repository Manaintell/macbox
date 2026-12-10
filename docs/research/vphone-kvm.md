# vphone-kvm

Read-only review of vphone-linux's KVM path. Only one host has been tested: an Apple Silicon M1 Pro (16 GB RAM) running Omarchy-M (Asahi-based Linux) with the `linux-aurora` kernel and 16 KiB pages. No Graviton, Ampere or other non-Apple ARM host is mentioned anywhere in the repo. The kernel package is `linux-aurora-kvm`: Omarchy-M's `linux-aurora` 7.2.11, pinned to commit bed544bd from https://github.com/omacom/linux-aurora, with one patch of about 1488 lines. The patch adds six KVM capabilities (253-258), one ioctl, `KVM_ARM_SET_WRITE_PROTECT`, and in-kernel fast paths that share a versioned struct with QEMU. They hand the Apple-specific work to QEMU: hvc calls, Apple's IMPDEF system registers, faults, timers and the GICv3 CPU interface. QEMU then emulates GXF/SPRR and Apple PAC, and rewrites the SPTM, TXM and XNU images so that their GXF instructions trap. KVM mode uses `-accel kvm,kernel-irqchip=off`, so there is no in-kernel GIC. The SEP runs as a KVM vCPU too. The benchmark and boot-loop scripts in `kvm/` hard-code `MEM=6G` and `SMP=6`. Measured results: CPU-bound code runs at native speed, touching new memory is 2-3x slower than native, and vphoned answers about 60 s after QEMU starts. There is no same-host KVM vs TCG comparison, so the repo gives no speedup factor.

## Facts

- **status**: KVM mode is 'usable' on an M1 Pro (Omarchy-M, 16 KiB pages, 16 GB RAM). It boots to the home screen with the GPU, and apps, Safari and its JIT run. vphoned answers about 60 s after QEMU starts. A soak of 16 boots, each followed by 6 Safari launches, ran clean on 2026-11-25.  
  _source: /private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/docs/KVM.md:3-6_
- **origin**: The KVM backend follows ChefKiss Inferno's KVM backend (git.chefkiss.dev/AppleHax/Inferno, 'Initial KVM support'), adapted to the vresearch101 machine.  
  _source: docs/KVM.md:8-9_
- **host CPU**: Requirement: an Apple Silicon Mac running Omarchy-M with its linux-aurora kernel. Only an M1 Pro has been tested; the doc says 'M2 should work in principle'. Neoverse, Graviton, Ampere and M3/M4 are not mentioned anywhere in docs/ or kvm/.  
  _source: docs/KVM.md:13-14; grep over docs/, kvm/, README.md and run-vphone.sh found no graviton/neoverse/ampere/altra_
- **host CPU (M1-specific workarounds)**: Some of the design depends on M1 quirks. QEMU cleans guest RAM to the point of coherency because 'an M1 has no stage-2 forced write-back'. On the M1 under KVM a patched hvc sometimes ran without trapping, so traps were moved to IMPDEF sysreg accesses (msr/mrs S3_<op1>_C11_...). CLIDR_EL1 is overridden because KVM's value, taken from an M1's CTR_EL0, shows only an L1 instruction cache. The SPRR register layout assumed is the M1-style one.  
  _source: docs/KVM.md:166-167, 199-203, 207-214, 237-254_
- **host page size**: The kernel config uses 16K pages: CONFIG_ARM64_16K_PAGES=y, VA_BITS=48, PA_BITS=48.  
  _source: kvm/linux-aurora-kvm/config:462-471, 796-797_
- **host page size**: run-vphone.sh branches on host page size. When `getconf PAGESIZE` is 16384 or more, guest RAM is a sealed memfd (needed by udmabuf for the Asahi GPU path); the comment says that on a 16 KiB-page host 'the guest's pages are the host's'. Otherwise RAM is a /dev/shm memory-backend-file with align=2M, and the script checks for free /dev/shm space.  
  _source: run-vphone.sh:113-128_
- **host page size (kernel patch)**: Once any page is write-protected, stage-2 is mapped page by page at host PAGE_SIZE/PAGE_SHIFT. The fast-path hash also uses PAGE_SHIFT. The patch does not hard-code 16K, but KVM mode has only been run on a 16K host. kvm-exits-test assumes 16 KiB pages (RAM_SIZE 0x10000 = 'four 16 KiB pages') and prints the host page size.  
  _source: kvm/linux-aurora-kvm/0001-kvm-arm64-userspace-exits-for-apple-guests.patch:514-560, 1095; kvm/kvm-exits-test.c:19-22, 100-101_
- **kernel patch: capabilities**: New capabilities and their numbers: KVM_CAP_ARM_HVC_TO_USER 253, KVM_CAP_ARM_IMPDEF_SYSREG_TO_USER 254, KVM_CAP_ARM_FAULT_TO_USER 255, KVM_CAP_ARM_TIMER_TO_USER 256, KVM_CAP_ARM_GIC_SYSREG_TO_USER 257, KVM_CAP_ARM_APPLE_FAST 258. New exit reasons: KVM_EXIT_ARM_SYSREG 44 and KVM_EXIT_ARM_FAULT 45. New ioctl: KVM_ARM_SET_WRITE_PROTECT, _IOW(KVMIO,0xd6,...).  
  _source: 0001-...patch:1443-1485_
- **kernel patch: why each capability**: HVC_TO_USER sends every hvc to QEMU with its immediate (GXF/PAC emulation, PSCI). IMPDEF_SYSREG_TO_USER sends Apple's own system registers (Op0 3, CRn 11/15). FAULT_TO_USER sends fetches from outside guest RAM and stores to write-protected pages. TIMER_TO_USER (from Inferno) is unused by vphone. GIC_SYSREG_TO_USER sends the GICv3 ICC_* CPU interface to QEMU when there is no in-kernel GIC. Capabilities 253-256 and the ioctl match Inferno's ABI; 257 is vphone's own.  
  _source: docs/KVM.md:143-156_
- **kernel patch: fast paths**: A shared area in kvm_run (struct kvm_arm_apple_fast, at KVM_ARM_APPLE_FAST_OFFSET 64, VERSION 2, magic 'PAFAST02') lets the kernel handle the hottest traps itself: world switches, PAC keys, SPRR reads, leaf page-table stores, TTBR0 switches and the JIT's SPRR toggles. QEMU refuses to start on a kernel whose version does not match ('fast-path layout is version 0, this QEMU needs 2'). VR_NO_FAST=1 bypasses the check but is much slower and meant for debugging only.  
  _source: docs/KVM.md:28-30, 60-70; patch:98-105_
- **kernel patch: files touched**: Files changed: arch/arm64/include/asm/kvm_host.h, kvm_mmu.h, uapi/asm/kvm.h, arch/arm64/kvm/arch_timer.c, arm.c, handle_exit.c, mmu.c, sys_regs.c, include/uapi/linux/kvm.h. Enabling GIC_SYSREG_TO_USER requires no in-kernel irqchip and no vCPUs yet; TIMER_TO_USER requires no vCPUs yet.  
  _source: patch diff headers at lines 1,73,85,295,344,491,514,650,1435; patch:344-380_
- **timer**: With no in-kernel GIC, timer outputs reach QEMU through kvm_run's device_irq_level. The patch's arch_timer.c changes swap the irqchip_in_kernel checks for kvm_arm_timer_to_user().  
  _source: docs/KVM.md:160-163; patch:295-343, 64-67_
- **16K pages and IMPDEF registers in the guest**: In the docs, the Apple guest's needs are met by GXF/SPRR emulation in QEMU's target/arm/apple-virt.c: shadow page tables carrying the current world's SPRR permissions, write-protected guest page tables, and per-EL PAC keys. Apple IMPDEF sysregs trap to QEMU. SPTM, TXM and XNU images are rewritten so that genter/gexit, ERET and SPRR/MMU register accesses become traps.  
  _source: docs/KVM.md:164-172_
- **SEP vCPU**: The SEP is also a KVM vCPU. Its private RAM is mapped into the guest's IPA space on first use (accel/accel-private.c), and its addresses don't overlap the AP's. vresearch101 has two GICv3s at the same address (the AP's and the SEP's), which is why the in-kernel vGIC is not used. The SEP must be MPIDR affinity 0. QEMU's -smp is SMP,maxcpus=SMP+1.  
  _source: docs/KVM.md:160-163, 174-175, 210-212; run-vphone.sh:63_
- **run-vphone.sh ACCEL=kvm**: With ACCEL=kvm the script passes `-accel kvm,kernel-irqchip=off`; otherwise it uses tcg,tb-size=${TB_SIZE:-2048}. Defaults are SMP=8 and MEM=8G.  
  _source: run-vphone.sh:27-28, 44-50_
- **memory/SMP**: Recommended command: `ACCEL=kvm SMP=6 MEM=6G GFX=1 WINDOW=1 VSOCK=vhost CID=3 ./run-vphone.sh vms/<name>`. SMP=6 uses six of the M1 Pro's eight cores and leaves two for QEMU threads and the GPU. The host needs at least 16 GB RAM: 6 GB for the guest plus about 4 GB for the GPU stack.  
  _source: docs/KVM.md:15-16, 110-116_
- **IPA space**: The VM asks KVM for its largest IPA space. The GXF shadow pool sits below 64 GiB so the guest's TCR_EL1.IPS (40 bits for XNU) can reach it.  
  _source: docs/KVM.md:199-200_
- **build/install**: Build and install: `sudo pacman -S --needed bc dtc rustup clang llvm lld clang18 llvm18 lld18 xmlto`; `cd kvm/linux-aurora-kvm && makepkg -s` (about an hour on an M1 Pro); `sudo pacman -U linux-aurora-kvm-7*.pkg.tar.*`. `makepkg -ef` rebuilds in minutes after a patch change. Installing adds a Limine entry through limine-entry-tool; linux-aurora stays the default. To see the menu, set timeout: 5 and quiet: no in /boot/efi/limine.conf. Expected `uname -r`: 7.2.11-16-1-kvm-ARCH.  
  _source: docs/KVM.md:32-51; kvm/README.md:16-24_
- **build toolchain**: The PKGBUILD pins omacom/linux-aurora commit bed544bdf93a496ebf70ba180923bab12b6e01cf (_auroraver 7.2.11, rel 16), arch aarch64. Required: LLVM/clang 18 (checked), Rust 1.85.0 plus 1.99.0 rustfmt, a private bindgen 0.73.2, and CONFIG_RUST=y. It depends on m1n1>=1.6.1 and installs Apple device trees, so the package is Apple-hardware-only. AURORA_SRC can point at a local clone.  
  _source: kvm/linux-aurora-kvm/PKGBUILD:17-55, 65-71, 98-110, 142, 165; configure.sh:27-30_
- **kernel repo URL**: Kernel source: https://github.com/omacom/linux-aurora, branch integration/aurora. It is a public fork of AsahiLinux/linux whose README says it is 'the Aurora Silicon kernel for Apple silicon Macs'.  
  _source: PKGBUILD:21-24, 36, 45; https://github.com/omacom/linux-aurora (WebFetch)_
- **regenerating patch**: kvm/apply-kernel-edits.py rebuilds the patch from a linux-aurora tree by anchor-based edits, so it can be re-run on a newer tree. Each anchor must occur exactly once.  
  _source: kvm/README.md:14; kvm/apply-kernel-edits.py:1-15_
- **runtime detection**: Runtime check used by kvm-exits-test.c: open /dev/kvm; call KVM_CHECK_EXTENSION for caps 253-257 and KVM_ENABLE_CAP each; read sysconf(_SC_PAGESIZE). On a stock kernel it stops at the capability check. QEMU reads KVM_CAP_ARM_APPLE_FAST, which returns the layout version (2), and refuses to start on a mismatch. The user needs read/write access to /dev/kvm (group kvm or a uaccess ACL).  
  _source: kvm/kvm-exits-test.c:1-5, 77-101, 121-122; patch:449-454; docs/KVM.md:50, 60-66_
- **host prep**: Host setup on Asahi: raise udmabuf limits through /etc/tmpfiles.d (list_limit 65536, size_limit_mb 2048), give the user rw access to /dev/udmabuf, and set heap_memory_percent=1 for qemu-system-aarch64 in ~/.drirc, because Honeykrisp lacks VK_EXT_external_memory_host. Measurements should be taken on AC power; on battery the Mac runs about 40% slower.  
  _source: docs/KVM.md:20, 72-103, 223-235_
- **measured performance**: PerfTest on an M1 Pro on battery, KVM with 6 vCPUs, iOS 26.6.2, compared with host Linux: mandelbrot on 1 core 77-78 vs 77 ms; total of medians 1761-1763 vs 1783 ms. 'CPU-bound code runs at native speed under KVM.' 'Touching new memory is 2-3x slower than native' because of GXF page-table emulation and stage-2 faults (sieve 57-69 vs 28 ms; dict 177-193 vs 61 ms).  
  _source: examples/PerfTest/README.md:42-66_
- **measured performance (dev loop)**: On an M1 Pro under KVM (2026-11-25), the sample app built in 8 s, rebuilt in 4 s after an edit, and installed and relaunched in about 1 s.  
  _source: docs/APP-DEVELOPMENT.md:39-42_
- **TCG baseline (different host)**: TCG on an i7-14700K: vphoned up after 49 s and unlock after 89 s on one VM-creation boot; release check boot-to-unlock 62-86 s. Older numbers: vphoned after 66-107 s, unlock after 186-282 s, app open from a tap about 19-20 s cold and 4-8 s warm. 'Roughly half of the time is QEMU overhead.' These are not same-host comparisons with KVM.  
  _source: README.md:103-106, 114-118; docs/PERFORMANCE.md:135-178_
- **benchmark suite**: Benchmark tooling: kvm/bench-config.sh NAME RUNS boots the overlay VM with MEM=6G GFX=1 ACCEL=kvm SMP=6, waits for vphoned /v1/health setup_pending:false (400 s timeout, also stops on a panic), and runs tools/guestbench/run.py --runs N, appending the median. kvm/boot-loop.sh is the soak/hang harness (LOOP_HANG_S default 1200). kvm-split.sh and busy-split.py use tracefs kvm_entry/kvm_exit/kvm_userspace_exit events to split time into guest, in-kernel and QEMU round trips. All scripts hard-code ~/Work paths.  
  _source: kvm/bench-config.sh:1-23; kvm/boot-loop.sh:1-58; kvm/kvm-split.sh:1-28; kvm/busy-split.py:1-23; tools/guestbench/run.py:1-9_
- **exit profile**: Open performance items: ASID-tagged shadow tables to drop about 110k/s TLB flushes at world switches; GIC CPU-interface exits still take about 38% of QEMU's exit time.  
  _source: docs/KVM.md:267-269_
- **limitations**: Known issues: layered icons lose their fill after Home (needs 4 or more vCPUs; cause not found); vphoned stops answering on about 1 boot in 15-20 (seen before 2026-11-15); no guest reboot, because the GXF hand-over and image patching are one-way, so QEMU must be restarted; gdb watchpoints don't fire under KVM; on Asahi Vulkan, guest pages are imported as dma-bufs. The repo calls creating a VM on an Apple Silicon Linux host untested.  
  _source: docs/KVM.md:129-141, 221; README.md:47-51_
- **QEMU side**: The QEMU used is the submodule https://github.com/YahiaAngelo/qemu-vphone.git, branch vphone-kvm (not checked out locally). The board calls kvm_arm_pmu_init() for every CPU. Its A64 load/store emulator handles MMIO accesses KVM can't decode. apple-virt.c and virt_patches.c are AGPL-3.0-or-later; the kernel patch is GPL-2.0.  
  _source: .gitmodules:5-7; docs/KVM.md:177-194; docs/LICENSING.md:10-11_

## Unknowns

- Whether this works on Graviton2/3/4 (Neoverse N1/V1/V2), Ampere Altra or AmpereOne. The repo never mentions non-Apple hosts, and its workarounds are M1-specific (no FWB, hvc skip, CLIDR, M1-style SPRR register names). Guest arm64e code runs natively under KVM, so the host CPU must implement every instruction iOS uses (PAC/arm64e and possibly other Apple-only features). Nothing in the repo documents this.
- Whether a 4K or 64K host page size works for KVM mode. Only a 16K host was tested. The patch uses PAGE_SIZE generically, but the QEMU-side GXF shadow tables were not inspected (submodule not checked out) and kvm-exits-test assumes 16 KiB pages.
- Whether M2, M3 or M4 Macs work: the doc says only 'M2 should work in principle'. Asahi support for M3/M4 was not checked.
- No same-host KVM vs TCG speedup factor is published. The TCG numbers come from an x86 i7-14700K and the KVM numbers from an M1 Pro.
- Whether the patch could go into mainline or generic distro kernels (Ubuntu/AL2023 on Graviton). It targets linux-aurora 7.2.11 only; porting it to another tree with apply-kernel-edits.py is untested here.
- Inferno's upstream KVM backend (git.chefkiss.dev/AppleHax/Inferno) was not fetched. Its host requirements were not verified.
- The QEMU vphone-kvm branch source (capability negotiation code, apple-virt.c) was not inspected. The GitHub README of that branch doesn't mention KVM.

## Recommendation

For macbox, treat vphone-linux's KVM mode as Apple-Silicon-only: an M1 (perhaps M2) Mac running Asahi/Omarchy-M with the custom linux-aurora-kvm kernel, 16K pages, the kernel booted from Limine and m1n1. Do not plan Graviton or Ampere cloud hosts around it. Nothing in the repo supports that, and its workarounds are tied to M1 hardware behaviour. A build-farm design would need bare-metal Apple Silicon Linux hosts with the patched kernel installed. Keep the kernel and the QEMU vphone-kvm build in lockstep, using KVM_CAP_ARM_APPLE_FAST version 2 as the gate. At runtime, detect support by opening /dev/kvm, then checking KVM_CHECK_EXTENSION for caps 253-258 and that cap 258 returns 2; fall back to TCG otherwise. Use MEM=6G and SMP=6 per VM on a 16 GB / 8-core M1 Pro, so plan for one VM per such host. For a non-Apple ARM host, prototype with kvm-exits-test.c first: build a cloud Graviton kernel with the patch through apply-kernel-edits.py and test boot. Count that as new R&D, not an existing capability. If a benchmark suite is added, reuse bench-config.sh and guestbench run.py with parameterized paths, and run TCG and KVM on the same host so the comparison is fair.
