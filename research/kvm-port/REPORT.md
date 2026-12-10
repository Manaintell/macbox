# Porting vphone-linux's KVM path to generic ARM64 servers: the free steps
Date 2026-12-10. Nothing was booted on AWS. Labels:
- [RAN] ran for real in an E2B x86_64 sandbox.
- [TCG] ran under QEMU's software CPU model. That is architecture as QEMU models it, not Neoverse V1 silicon.
- [STATIC] comes from reading source.

Reference conventions:
- `<src>` is github.com/YahiaAngelo/vphone-linux.
- `patch:N` is a line of `<src>/kvm/linux-aurora-kvm/0001-kvm-arm64-userspace-exits-for-apple-guests.patch`.
- `KVM.md:N` is a line of `<src>/docs/KVM.md`.
- QEMU citations are from qemu-vphone branch vphone-kvm @ be35519d2e04, fetched raw as data: target/arm/kvm.c and target/arm/apple-virt.c only.

## 1. Summary
- **Kernel fetched [RAN].** omacom/linux-aurora bed544bdf93a496ebf70ba180923bab12b6e01cf, shallow `git fetch` of the SHA. `make kernelversion` = 7.2.11, 2.1 GB, 140 s. No mainline fallback was needed.
- **Patch applies unmodified [RAN].** `git apply --check` = 0, `patch -p1` = 0. 9 files, +1167/-13.
- **Compiles unmodified [RAN].** arm64 defconfig plus KVM, with gcc 13.3 cross:
  - 4 KiB pages: 0 warnings, 0 errors.
  - 16 KiB pages (VA/PA 48, as upstream's config): 0 warnings, 0 errors.
  - Applies to both `arch/arm64/kvm/` and the full Image.
  - No compile fixes were needed. patches/ holds behavioural proposals and a test fix.
- **Runs on non-Apple CPU models [TCG].** Both kernels booted under `qemu-system-aarch64 -M virt,virtualization=on,gic-version=3` with `-cpu neoverse-v1`. KVM came up in VHE mode. Upstream kvm-exits-test and the new kvm-port-probe passed. The only failure is one known 4K test bug (§5.1). 4K was also run with `-cpu max`.
- **Kernel patch has no host-CPU check.** There is no MIDR or Apple test in patch:1-1488. The open questions are IMPLEMENTATION DEFINED silicon behaviour and guest-side issues. Only c7g.metal can answer those (§7).

## 2. Builds and sizes [RAN]
**Environment**
- E2B template `macbox-kvmport` (Ubuntu 24.04, 8 vCPU / 8 GB) built in 58 s.
- Fragment applied: `defconfig` + `KVM=y` + debug info off. Deviation: defconfig has DEBUG_INFO_REDUCED=y. It was turned off for time only.
- Final configs, grep-verified:
  - 4K: ARM64_4K_PAGES, VA 52, PA 52, PGTABLE_LEVELS 5.
  - 16K: ARM64_16K_PAGES, VA 48, PA 48, PGTABLE_LEVELS 4.

**Timings and outputs**
| Step | 4K | 16K |
|---|---|---|
| `make arch/arm64/kvm/` (5 patched objects present, sys_regs.o 256,216 B) | 15 s | 15 s |
| `make Image -j8` | 274 s | 263 s |
| Image size | 50,878,976 B | 51,481,088 B |
| Image sha256 | 259301234dab3c20...96fbabd | 24bb9cff22b88371...a76f6798 |
| vmlinux text / data / bss | 29.81M / 20.90M / 0.73M | 29.84M / 21.24M / 0.81M |

- Fetch plus both builds: 140 s + 585 s.
- **First attempt failed [RAN].** It stopped in 0 s on "source tree is not clean", because `headers_install` ran in-tree. `mrproper` fixed it.

**Caveats**
- gcc only. Upstream pins clang 18 and Rust.
- These Images are not bootable on c7g.metal as-is: NVMe and ENA are `=m`, and there is no initramfs.

**UAPI layout [RAN]** (compile-time asserts)
- struct kvm_arm_apple_fast is 1968 B at offset 64 of kvm_run->s.padding. It ends at 2032 of 2048, leaving only 16 B for any layout v3.
- pt header 4112 B; pt slot 128 B; kvm_run 2352 B.

## 3. Test results under TCG [RAN/TCG]
All three runs were 16K neoverse-v1, 4K neoverse-v1 and 4K max. Every row below was identical across them except where noted.

- **Caps.** Caps 253-257 enabled. `KVM_CAP_ARM_APPLE_FAST` = 2.
- **hvc.** hvc #0x1234, #0x1340, #0xffff and #0 each exit with the immediate.
- **IMPDEF sweep.** Op0=3, CRn 11 and 15, all op1/CRm/op2, read and write: 4096 accesses. 4096/4096 exit `KVM_EXIT_ARM_SYSREG` with the exact ISS.
- **EL0 IMPDEF.** EL0 `mrs/msr S3_6_C15_C1_5` and `mrs S3_4_C11_C0_1` UNDEF to the EL1 lower-EL vector with EC=0, as on M1.
- **PAC.**
  - pacia/autia round-trip works.
  - A failed AUT gives a poisoned pointer on neoverse-v1 (APA=3, PAuth2).
  - It raises an FPAC exception (EC 0x1c) on max (APA=5).
- **Write protect.** A 16 KiB range is accepted. Stores to its 1st and 2nd host page exit `KVM_EXIT_ARM_FAULT`. A half-page range is refused.
- **GIC.** ICC_IAR1_EL1 read and ICC_PMR_EL1 write exit with no in-kernel irqchip.
- **Fetch.** A fetch outside the memslots exits with an instruction abort.
- **Register writes.**
  - Userspace may write CLIDR_EL1 = 0x0A200023.
  - After `KVM_CAP_ARM_WRITABLE_IMP_ID_REGS`, userspace may write MIDR_EL1 = 0x611F0221.

**neoverse-v1 model ID registers seen by the guest** (re-measure on silicon)
- MIDR 0x411fd402.
- CTR_EL0 0xb444c004: IDC=1, DIC=1. KVM's synthesised CLIDR 0x01000004 shows one unified L1 and no I-cache.
- ISAR1 0x0111000001211032: APA=3, GPA=1, FRINTTS=0, SB=0.
- MMFR0 0x101125: TGran16=1.
- MMFR1 0x10212122: TIDCP1=0.
- MMFR2: FWB=1. dmesg says "Stage-2 Force Write-Back".

**Follow-up run with 0002.** A 4K kernel with patch 0002, plus the 4K-fixed kvm-exits-test: both tests "all checks passed". That run's Image built in 376 s.

## 4. What depends on Apple M1 behaviour

### A. Guest conventions emulated in software; host-independent [STATIC]
- **GXF, SPRR and Apple PAC key diversification.**
  - QEMU apple-virt.c (KVM.md:164-172).
  - Kernel fast paths: patch:723-808 world switch, 1172-1203 APCTL, 1280-1294 key XOR.
  - Keys are written via vcpu_write_sys_reg, which works wherever KVM exposes PTRAUTH.
- **M1-style SPRR layout and GL1 names.** KVM.md:164-167 and 207-209; m1_bank_ok at patch:137-141 and 1222-1245. These describe the vresearch101 guest's SPTM, not the host.
- **Image rewriting into IMPDEF sysreg traps.**
  - Packed as `S3_<op1>_C11_C<crm>_<op2>` (KVM.md:168-172, 249-254).
  - Host requirement: every EL1 access to that space traps. KVM sets HCR_EL2.TIDCP for all guests (kvm_arm.h:102 in the fetched tree).
  - The TCG sweep got 4096/4096. Silicon must confirm (Gate 2).

### B. M1 workarounds; re-check on V1
- **No stage-2 FWB.**
  - On M1, QEMU cleans touched RAM to the point of coherency (KVM.md:201-202).
  - V1 has FEAT_S2FWB (model MMFR2.FWB=1; dmesg). KVM then forces write-back at stage 2 (pgtable.c:1178, 1412), so the cleaning is redundant. It is harmless but costs time. [STATIC+TCG; confirm in Gate 0]
- **CLIDR synthesised from CTR.**
  - KVM.md:213-214. QEMU kvm.c:1145-1166 `kvm_arm_apple_fixup_regs` writes the model's CLIDR, falling back to 0x2000023.
  - 0x2000023 has no LoUU/LoUIS. Kernel `set_clidr` (sys_regs.c:2562-2574) accepts that ONLY if the host's CTR_EL0.IDC=1. QEMU only warns on failure (warn_report_once).
  - The V1 model has IDC=1, so it is OK. If real Graviton3 had IDC=0, the SEP would hit the same stop as on M1.
  - Gate 2 records CTR_EL0. kvm-port-probe now also tries 0x2000023. That check was added after the TCG runs and has not been executed.
- **Patched hvc sometimes not trapping.**
  - KVM.md:237-247; cause unknown, KVM.md:270. Do NOT assume this is M1-only.
  - The IMPDEF-trap workaround is architectural, so it is portable. VR_TRAP_HVC=1 gives an A/B.
- **EL0 IMPDEF accesses UNDEF at EL1.**
  - The patch's apple_fast_el0_read assumes the vector path (patch:880-955).
  - Without FEAT_TIDCP1 this is IMPLEMENTATION DEFINED. The V1 model has TIDCP1=0, and KVM knows SCTLR_EL1.TIDCP only behind FEAT_TIDCP1 (config.c:221, 1111).
  - If real V1 traps EL0 to EL2, two things go wrong:
    1. 0001's IMPDEF branch (patch:1385-1393) has no EL check and sends a `KVM_EXIT_ARM_SYSREG` from EL0.
    2. QEMU's kvm_arm_handle_sysreg (kvm.c:2360+) has no EL check either. It would emulate an EL0 access as privileged and skip the guest's vector.
  - patches/0003 fixes this by injecting UNDEF at EL0, as on M1.
- **No in-kernel vGIC** (KVM.md:160-163). Not an M1 dependency: on GICv3 hosts KVM sets ICH_HCR_EL2.TALL0/TALL1/TC when there is no irqchip (vgic-v3.c:513-517). GIC exits are about 38% of QEMU exit time on M1 (KVM.md:269).

### C. Host capabilities the guest needs
1. **PAuth.**
   - V1 model: APA=3, GPA=1.
   - The algorithm does not matter, since all signing is in the VM. The failure mode does differ: poisoned pointer on V1 vs FPAC exception on FPAC CPUs.
2. **16K stage-1 granule.** V1 model TGran16=1. QEMU rejects non-16K guest TCR (apple-virt.c:938).
3. **MIDR.**
   - XNU's cpuid_get_cpufamily() returns CPUFAMILY_UNKNOWN for non-Apple implementers (apple-oss-distributions/xnu osfmk/arm/cpuid.c:111-240; cpuid.h:58-63).
   - Under KVM the guest sees the host MIDR (0x41/0xd40).
   - The kernel permits overriding it via cap 239 (arm.c:193), shown working under TCG.
   - qemu-vphone's kvm.c has no MIDR write; grep found only a comment at kvm.c:333. This is likely the first QEMU change needed. [STATIC]
4. **Instruction set.**
   - The V1 model lacks FRINTTS and SB. Whether iOS executes those unprobed is unknown; watch for UNDEF panics in Gate 4.
   - Apple-only instructions (AMX etc.) are absent under vphone's x86 TCG too, so the guest copes.
5. **IPA.** XNU needs 40-bit IPS and the shadow pool below 64 GiB (KVM.md:199-200). The V1 model limit is 48 bits.

## 5. 4K vs 16K hosts
### 5.1 kvm-exits-test.c:158 bug [RAN/TCG]
- The test expects write_protect(0x1000) to be refused. On 4K, 0x1000 is aligned, so the kernel correctly accepts it (patch:608).
- Result: one FAIL and exit 1. That is a test bug, not a no-go.
- Fix: patches/0001-kvm-exits-test-page-size-agnostic.patch (page/2), verified passing on 4K.

### 5.2 pt-store fast path keyed by host PAGE_SIZE
- The kernel side uses host page geometry throughout: patch:1056 `ipa & PAGE_MASK`, 1095 hash `>>PAGE_SHIFT`, 1101 key, 1119 map, 1150 shadow offset `& ~PAGE_MASK`, 1166.
- qemu-vphone's side uses 16K, confirmed from source:
  - GXF_PAGE_SIZE 0x4000 (apple-virt.c:60).
  - Key = table IPA aligned to 16 KiB (apple-virt.c:459).
  - Hash = (page >> 14) * 0x9e3779b97f4a7c15 (apple-virt.c:330-334).
- On a 4K host the two disagree: the kernel's key and hash miss, and every fast-path store falls back to userspace. That is correct but slow.
- patches/0002 (tools/make-0002.py) keys and offsets by SZ_16K, matching QEMU. It maps only the host page holding the entry. 16K hosts are unchanged.
- Status: compiled for 4K and 16K (0 warnings) and boot-tested on 4K under TCG. The fast path itself is not exercised by any test.
- QEMU explicitly allows hosts with pages up to 16K (kvm.c:609-613), so 4K was anticipated upstream.

### 5.3 Other page-size effects [STATIC]
- Once anything is write-protected, stage-2 maps at PAGE_SIZE (patch:533-539). On 4K that means 4x the entries and faults. M1 already shows new-memory touches at 2-3x native.
- 64K hosts are excluded by both kernel (patch:608) and QEMU (kvm.c:610).
- **Recommendation:** run the 16K kernel first, since it matches M1 semantics. Use 4K plus 0002 second.

## 6. Directory contents
Files:
- patches/0001-kvm-exits-test-page-size-agnostic.patch: verified.
- patches/0002-apple-pt-store-16k-guest-granule-on-any-host.patch: applies after upstream 0001; compile- and boot-tested.
- patches/0003-el0-impdef-undef-like-m1.patch: applies after 0001+0002; compile-tested on 4K and 16K only. Apply only if Gate 2 shows trap_el2.
- tools/kvm-port-probe.c: sections A-I, `RESULT key=value` output.
- tools/init.c, tools/make-0002.py, tools/make-0003.py.
- configs/generic-4k.fragment, generic-16k.fragment, c7g-metal-boot.fragment.
- logs/: apply output, results/timings, config summaries, kvm-*.log, image tails, sizecheck, source-facts (tree greps), and trimmed QEMU boot+test logs including qemu-0002-4k.

Notes:
- The upstream patch is not copied into the directory.
- Binaries and Images are not stored.

## 7. Test plan for the paid c7g.metal day

**Instance and safety**
- c7g.metal (Graviton3, 64 vCPU / 128 GiB), us-east-1, $2.32/h on-demand (AWS price file 2026-12-09, per docs/research/arm64-kvm-hosts.md).
- Ubuntu 24.04 arm64, 100 GiB gp3.
- Boot every test kernel one-shot via grub-reboot. A hang is recovered by an API stop/start, which boots the stock kernel.
- Enable the EC2 serial console if it is supported for this metal type (unverified).
- Bare-metal (re)boots are slow; this was not measured here.

### Gate 0: stock kernel facts (~20 min)
```
uname -r; getconf PAGESIZE; cat /sys/devices/system/cpu/cpu0/regs/identification/midr_el1
sudo dmesg | grep -E "CPU features|kvm \[|Force Write-Back|VHE|GIC"; ls -l /dev/kvm
```
- **Expect:** implementer 0x41, part 0xd40; FWB, PAuth and VHE detected; "kvm ... VHE mode initialized successfully"; /dev/kvm present.
- **Stop if:** no /dev/kvm, no PAuth.

### Gate 1: native patched build (~60 min). These commands have NOT been run.
```
sudo apt-get install -y build-essential flex bison bc libssl-dev libelf-dev dwarves git python3
git init linux && cd linux && git remote add o https://github.com/omacom/linux-aurora.git
git fetch --depth 1 o bed544bdf93a496ebf70ba180923bab12b6e01cf && git checkout FETCH_HEAD
patch -p1 < 0001-kvm-arm64-userspace-exits-for-apple-guests.patch
cp /boot/config-$(uname -r) .config
scripts/config -e KVM -d ARM64_4K_PAGES -e ARM64_16K_PAGES -d ARM64_VA_BITS_52 -e ARM64_VA_BITS_48 \
  -d LOCALVERSION_AUTO --set-str LOCALVERSION -vphone16k -d SYSTEM_TRUSTED_KEYS -d SYSTEM_REVOCATION_KEYS \
  -d DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT -d DEBUG_INFO_DWARF5 -e DEBUG_INFO_NONE
make olddefconfig && grep -E "^CONFIG_(KVM|ARM64_16K_PAGES|ARM64_VA_BITS|LOCALVERSION)=" .config
time make -j64 && sudo make INSTALL_MOD_STRIP=1 modules_install install
KV=$(make -s kernelrelease); ls /boot/vmlinuz-$KV
sudo grub-reboot "Advanced options for Ubuntu>Ubuntu, with Linux $KV" && sudo reboot
```
- **Expect:** `uname -r` = $KV (7.2.11-vphone16k); PAGESIZE 16384.
- **If the 16K kernel won't boot:** stop/start to recover, then rebuild with 4K pages (keep VA 48 or default). Run 4K first WITHOUT 0002 and confirm the slow path works, then add 0002.
- **No-go:** only if 4K also fails to boot.

### Gate 2: silicon unit tests (~15 min)
```
make headers_install INSTALL_HDR_PATH=$HOME/hdr
gcc -O2 -Wall -I $HOME/hdr/include -o kvm-exits-test kvm-exits-test.c   # with patches/0001 test fix
gcc -O2 -Wall -I $HOME/hdr/include -o kvm-port-probe research/kvm-port/tools/kvm-port-probe.c
./kvm-exits-test; ./kvm-port-probe | tee probe-graviton3.txt
```
- **Go:** "all checks passed" from both, plus:
  - apple_fast_version=2
  - impdef_c11_trapped=2048/2048 and impdef_c15_trapped=2048/2048
  - tgran16>=1, kvm_ptrauth=1
  - clidr_write=0 and clidr_write_qemu=0
  - midr_write=0
- **Record:** el0_impdef_*, pac_fail_mode, CTR/CLIDR and all ID registers.
- **If el0_impdef_*=trap_el2:** rebuild with 0003 and rerun. Expect undef_el1.
- **Stop if:** any C11 encoding fails to trap at EL1 or has a wrong ISS, or clidr_write_qemu fails (host IDC=0; a QEMU change would be needed).

### Gate 3: vphone QEMU (~45 min)
- Clone vphone-linux, run `git submodule update --init qemu`, then `./build.sh`.
- Before running, add a MIDR override (KVM_CAP_ARM_WRITABLE_IMP_ID_REGS + KVM_SET_ONE_REG MIDR to an Apple value, e.g. M1 Icestorm 0x61..022.) in kvm_arm_apple_fixup_regs. That is a few lines, ideally written before the paid day.
- There is no GPU on Graviton: use GFX=0 or lavapipe.

### Gate 4: guest boot (2-4 h)
**Needs a user-supplied vphone VM** made from the user's own Apple firmware. This project does not fetch or ship it.
```
VR_NO_FAST=1 ACCEL=kvm SMP=6 MEM=6G GFX=0 VSOCK=vhost CID=3 VR_TRACE_EXITS=1 ./run-vphone.sh vms/<name> -snapshot
```
- Then run again without VR_NO_FAST, and with VR_TRAP_HVC=1 as an A/B.
- **Milestones:**
  1. No "fast-path layout is version" error.
  2. ROM/LLB/iBoot run natively.
  3. SPTM's first SPRR write triggers image patching.
  4. XNU boots.
  5. vphoned /v1/health answers (M1: about 60 s, KVM.md:5).
- **Watch for:** UNDEF panics (ISA), the SEP boot monitor stopping (CLIDR/MPIDR), cpufamily issues (MIDR), SPTM VIOLATION_* (PAC/GXF).
- **No-go:** a deterministic pre-XNU panic that needs QEMU work beyond the MIDR override. Stop the instance and fix it offline.

### Gate 5: measurement (~1 h)
- Run bench-config.sh with its paths parameterised, on KVM and then TCG on the same host. This gives the first like-for-like speedup.

### Cost
| Scope | Time | Cost |
|---|---|---|
| Gates 0-2 | ~2.5 h | ~$6 |
| Gates 0-3 | ~3.5 h | ~$8 |
| Gates 0-5 | ~8 h | ~$19 |
- Plus gp3 and egress: cents.
- Hard stop at 12 h (~$28). Terminate the instance, don't just stop it.

## 8. Unknowns
- **Real Neoverse V1 silicon behaviour.** All ID values here are QEMU's model. Still open: EL0 IMPDEF trapping, CTR.IDC (needed for QEMU's CLIDR fallback), FWB, PAuth/FPAC level.
- **iOS instruction coverage.** Which ARMv8.5+ instructions iOS executes unprobed.
- **16K kernel on c7g.metal.** Whether firmware, ENA and NVMe are happy with a 16K kernel.
- **clang/Rust builds.** Not reproduced.
- **Mainline/distro trees.** Applying the patch to mainline or distro trees was not tried.
- **Cap numbers.** Caps 253-258 and exits 44-45 sit just above upstream's current maximum (cap 249, exit 43; include/uapi/linux/kvm.h:1013), so they will collide with future upstream.
- **QEMU.** Only two QEMU files were inspected. Other files may write MIDR or handle EL0.
