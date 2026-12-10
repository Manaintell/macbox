// SPDX-License-Identifier: GPL-2.0
// kvm-port-probe: host-portability probe for the vphone-linux KVM patch
// (0001-kvm-arm64-userspace-exits-for-apple-guests.patch) on a non-Apple arm64 host.
//
// It extends upstream kvm/kvm-exits-test.c with the checks that decide whether the patch's
// Apple-guest assumptions hold on another CPU (e.g. Graviton3 / Neoverse V1):
//   A. host facts: page size, MIDR, the patch's caps 253-258 (258 must return 2)
//   B. guest-visible ID registers (PAuth, granules, CTR/CLIDR), and whether userspace may write
//      CLIDR_EL1 (QEMU overrides it, docs/KVM.md:213) and MIDR_EL1 (an Apple MIDR for XNU)
//   C. hvc immediates reach userspace (KVM_CAP_ARM_HVC_TO_USER)
//   D. the whole IMPDEF space Op0=3 CRn=11 and CRn=15 (op1 0-7, CRm 0-15, op2 0-7, read+write)
//      traps from EL1 to userspace with the right ISS: vphone's hvc workaround packs its
//      immediates into S3_<op1>_C11_C<crm>_<op2> accesses (docs/KVM.md:249-254)
//   E. EL0 IMPDEF accesses: UNDEF into the guest's EL1 vector (what the patch's
//      apple_fast_el0_read assumes) or a trap to EL2 (an exit)? IMPLEMENTATION DEFINED pre-TIDCP1
//   F. PAC round trip at EL1 and what a failed AUT does (poisoned pointer vs FPAC exception)
//   G. KVM_ARM_SET_WRITE_PROTECT at host-page granularity, and a 16 KiB range (an iOS
//      page-table page) on a 4 KiB host
//   H. GICv3 CPU interface (ICC_IAR1_EL1, ICC_PMR_EL1) exits with no in-kernel irqchip
//   I. fetch from outside any memslot exits (KVM_CAP_ARM_FAULT_TO_USER)
//
//   aarch64-linux-gnu-gcc -O2 -Wall -static -I <patched-uapi>/include -o kvm-port-probe kvm-port-probe.c
//
// Output: one "  ok"/"  FAIL"/"  info" line per check, then "RESULT key=value" lines.
// Exit 0 when every hard check passed (info lines never fail the run).
#include <errno.h>
#include <fcntl.h>
#include <linux/kvm.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#define RAM_GPA  0x100000ULL
#define RAM_SIZE 0x40000ULL   // 256 KiB: fits 64 KiB pages too
#define VEC_OFF  0x0000       // VBAR_EL1: 16 slots, slot i holds "hvc #(0x900+i)"
#define HVC_OFF  0x0800
#define SWEEP_OFF 0x1000      // 4096 instructions = 16 KiB
#define PAC_OFF  0x5000
#define EL0_OFF  0x5800
#define GIC_OFF  0x5c00
#define WP_OFF   0x20000      // 128 KiB in: page-aligned for 4K/16K/64K
#define HOLE_GPA 0x800000ULL

#define CORE_REG(x) (KVM_REG_ARM64 | KVM_REG_SIZE_U64 | KVM_REG_ARM_CORE | (offsetof(struct kvm_regs, x) / sizeof(uint32_t)))
#define SYSREG(op0, op1, crn, crm, op2) ARM64_SYS_REG(op0, op1, crn, crm, op2)
#define R_PC CORE_REG(regs.pc)
#define R_PSTATE CORE_REG(regs.pstate)
#define R_X(n) CORE_REG(regs.regs[n])
#define R_ELR CORE_REG(elr_el1)

#define PSTATE_EL1H 0x3C5ULL
#define PSTATE_EL0T 0x3C0ULL

static int failures;
static int vm, vcpu;
static struct kvm_run *r;
static uint32_t *ram;

#define CHECK(cond, ...) do { int c_ = (cond); printf(c_ ? "  ok   " : "  FAIL "); if (!c_) failures++; \
    printf(__VA_ARGS__); printf("\n"); } while (0)
#define INFO(...) do { printf("  info "); printf(__VA_ARGS__); printf("\n"); } while (0)

static void die(const char *what) { perror(what); exit(2); }

static int get_reg_e(uint64_t id, uint64_t *v)
{
    struct kvm_one_reg o = {.id = id, .addr = (uintptr_t)v};
    return ioctl(vcpu, KVM_GET_ONE_REG, &o) ? -errno : 0;
}
static uint64_t get_reg(uint64_t id)
{
    uint64_t v = 0;
    int e = get_reg_e(id, &v);
    if (e) { errno = -e; die("KVM_GET_ONE_REG"); }
    return v;
}
static int set_reg_e(uint64_t id, uint64_t v)
{
    struct kvm_one_reg o = {.id = id, .addr = (uintptr_t)&v};
    return ioctl(vcpu, KVM_SET_ONE_REG, &o) ? -errno : 0;
}
static void set_reg(uint64_t id, uint64_t v)
{
    int e = set_reg_e(id, v);
    if (e) { errno = -e; die("KVM_SET_ONE_REG"); }
}
static void run(void)
{
    if (ioctl(vcpu, KVM_RUN, 0) && errno != EINTR) die("KVM_RUN");
}
static void put(uint64_t off, uint32_t insn) { ram[off / 4] = insn; }
static uint32_t hvc(uint32_t imm) { return 0xD4000002 | (imm << 5); }
// MRS/MSR Xt, S<op0>_<op1>_C<crn>_C<crm>_<op2>
static uint32_t sysreg_insn(int read, int op0, int op1, int crn, int crm, int op2, int rt)
{
    return 0xD5000000 | (read << 21) | ((op0 & 3) << 19) | (op1 << 16) | (crn << 12) | (crm << 8) | (op2 << 5) | rt;
}
static int wp(uint64_t gpa, uint64_t size, int enable)
{
    struct kvm_arm_write_protect w = {.gpa = gpa, .size = size, .flags = enable ? KVM_ARM_WRITE_PROTECT_ENABLE : 0};
    return ioctl(vm, KVM_ARM_SET_WRITE_PROTECT, &w) ? -errno : 0;
}
static uint64_t sysfs_u64(const char *path)
{
    FILE *f = fopen(path, "r");
    unsigned long long v = 0;
    if (!f || fscanf(f, "%llx", &v) != 1) v = ~0ULL;
    if (f) fclose(f);
    return v;
}
static unsigned field(uint64_t v, int lo) { return (v >> lo) & 0xf; }

int main(void)
{
    long page = sysconf(_SC_PAGESIZE);
    uint64_t midr_host = sysfs_u64("/sys/devices/system/cpu/cpu0/regs/identification/midr_el1");
    printf("A. host\n");
    INFO("host page size %ld", page);
    INFO("host MIDR_EL1 0x%llx (implementer 0x%llx part 0x%llx)", (unsigned long long)midr_host,
         (unsigned long long)(midr_host >> 24) & 0xff, (unsigned long long)(midr_host >> 4) & 0xfff);
    printf("RESULT page_size=%ld\nRESULT host_midr=0x%llx\n", page, (unsigned long long)midr_host);

    int kvm = open("/dev/kvm", O_RDWR | O_CLOEXEC);
    if (kvm < 0) die("/dev/kvm");
    int ipa = ioctl(kvm, KVM_CHECK_EXTENSION, KVM_CAP_ARM_VM_IPA_SIZE);
    INFO("max IPA size %d bits", ipa);
    printf("RESULT max_ipa_bits=%d\n", ipa);
    vm = ioctl(kvm, KVM_CREATE_VM, ipa > 0 ? KVM_VM_TYPE_ARM_IPA_SIZE(ipa) : 0);
    if (vm < 0) die("KVM_CREATE_VM");

    static const struct { int cap; const char *name; int enable; } caps[] = {
        {KVM_CAP_ARM_HVC_TO_USER, "HVC_TO_USER", 1},
        {KVM_CAP_ARM_IMPDEF_SYSREG_TO_USER, "IMPDEF_SYSREG_TO_USER", 1},
        {KVM_CAP_ARM_FAULT_TO_USER, "FAULT_TO_USER", 1},
        {KVM_CAP_ARM_TIMER_TO_USER, "TIMER_TO_USER", 0},
        {KVM_CAP_ARM_GIC_SYSREG_TO_USER, "GIC_SYSREG_TO_USER", 1},
    };
    for (size_t i = 0; i < sizeof(caps) / sizeof(caps[0]); i++) {
        int have = ioctl(vm, KVM_CHECK_EXTENSION, caps[i].cap) > 0;
        CHECK(have, "KVM_CAP_ARM_%s (%d)", caps[i].name, caps[i].cap);
        if (!have) { printf("RESULT patched_kernel=no\n"); return 1; }
        if (caps[i].enable) {
            struct kvm_enable_cap ec = {.cap = caps[i].cap};
            CHECK(ioctl(vm, KVM_ENABLE_CAP, &ec) == 0, "enable %s", caps[i].name);
        }
    }
    int fast = ioctl(vm, KVM_CHECK_EXTENSION, KVM_CAP_ARM_APPLE_FAST);
    CHECK(fast == KVM_ARM_APPLE_FAST_VERSION, "KVM_CAP_ARM_APPLE_FAST = %d (QEMU vphone-kvm needs %d)", fast,
          KVM_ARM_APPLE_FAST_VERSION);
    printf("RESULT patched_kernel=yes\nRESULT apple_fast_version=%d\n", fast);

    int pa = ioctl(vm, KVM_CHECK_EXTENSION, KVM_CAP_ARM_PTRAUTH_ADDRESS) > 0;
    int pg = ioctl(vm, KVM_CHECK_EXTENSION, KVM_CAP_ARM_PTRAUTH_GENERIC) > 0;
    INFO("PTRAUTH address %d generic %d", pa, pg);
    printf("RESULT kvm_ptrauth=%d\n", pa && pg);
    int imp_wr = 0;
#ifdef KVM_CAP_ARM_WRITABLE_IMP_ID_REGS
    if (ioctl(vm, KVM_CHECK_EXTENSION, KVM_CAP_ARM_WRITABLE_IMP_ID_REGS) > 0) {
        struct kvm_enable_cap ec = {.cap = KVM_CAP_ARM_WRITABLE_IMP_ID_REGS};
        imp_wr = ioctl(vm, KVM_ENABLE_CAP, &ec) == 0;
    }
#endif
    INFO("KVM_CAP_ARM_WRITABLE_IMP_ID_REGS enabled: %d", imp_wr);

    ram = mmap(NULL, RAM_SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (ram == MAP_FAILED) die("mmap");
    struct kvm_userspace_memory_region slot = {
        .slot = 0, .guest_phys_addr = RAM_GPA, .memory_size = RAM_SIZE, .userspace_addr = (uintptr_t)ram};
    if (ioctl(vm, KVM_SET_USER_MEMORY_REGION, &slot)) die("KVM_SET_USER_MEMORY_REGION");

    // ---- guest code ----
    for (int i = 0; i < 16; i++) put(VEC_OFF + i * 0x80, hvc(0x900 + i));
    const uint32_t hvcs[] = {0x1234, 0x1340, 0xffff, 0};
    for (int i = 0; i < 4; i++) put(HVC_OFF + 4 * i, hvc(hvcs[i]));
    int n = 0;
    for (int crn = 11; crn <= 15; crn += 4)
        for (int op1 = 0; op1 < 8; op1++)
            for (int crm = 0; crm < 16; crm++)
                for (int op2 = 0; op2 < 8; op2++)
                    for (int rd = 0; rd < 2; rd++) {
                        int rt = (n % 30) + 1;
                        put(SWEEP_OFF + 4 * n, sysreg_insn(rd, 3, op1, crn, crm, op2, rt));
                        n++;
                    }
    // F: PAC
    put(PAC_OFF + 0x00, 0xDAC10020); // pacia x0, x1
    put(PAC_OFF + 0x04, 0xAA0003E2); // mov x2, x0
    put(PAC_OFF + 0x08, 0xDAC11022); // autia x2, x1   (good modifier)
    put(PAC_OFF + 0x0c, 0xAA0003E4); // mov x4, x0
    put(PAC_OFF + 0x10, 0xDAC110A4); // autia x4, x5   (wrong modifier)
    put(PAC_OFF + 0x14, hvc(0xC0C));
    // E: EL0 IMPDEF accesses (M1 SPRR EL0 register names, docs/KVM.md:166-167), then an svc.
    put(EL0_OFF + 0x0, sysreg_insn(1, 3, 6, 15, 1, 5, 1)); // mrs x1, s3_6_c15_c1_5
    put(EL0_OFF + 0x4, sysreg_insn(1, 3, 4, 11, 0, 1, 2)); // mrs x2, s3_4_c11_c0_1 (vphone trap space)
    put(EL0_OFF + 0x8, sysreg_insn(0, 3, 6, 15, 1, 5, 3)); // msr s3_6_c15_c1_5, x3
    put(EL0_OFF + 0xc, 0xD4000001);                        // svc #0 -> lower-EL sync vector
    // H: GIC CPU interface
    put(GIC_OFF + 0x0, 0xD538CC05); // mrs x5, icc_iar1_el1
    put(GIC_OFF + 0x4, 0xD5184606); // msr icc_pmr_el1, x6
    put(GIC_OFF + 0x8, 0xF9000062); // str x2, [x3]    (G: WP store, x3 = WP page)
    put(GIC_OFF + 0xc, 0xF9000062); // str x2, [x3]    (x3 = second 4K of a 16K range)
    put(GIC_OFF + 0x10, 0xD61F0080); // br x4          (I: x4 = HOLE_GPA)

    vcpu = ioctl(vm, KVM_CREATE_VCPU, 0);
    if (vcpu < 0) die("KVM_CREATE_VCPU");
    struct kvm_vcpu_init init;
    if (ioctl(vm, KVM_ARM_PREFERRED_TARGET, &init)) die("KVM_ARM_PREFERRED_TARGET");
    if (pa && pg) init.features[0] |= (1u << KVM_ARM_VCPU_PTRAUTH_ADDRESS) | (1u << KVM_ARM_VCPU_PTRAUTH_GENERIC);
    if (ioctl(vcpu, KVM_ARM_VCPU_INIT, &init)) die("KVM_ARM_VCPU_INIT");
    int run_size = ioctl(kvm, KVM_GET_VCPU_MMAP_SIZE, 0);
    r = mmap(NULL, run_size, PROT_READ | PROT_WRITE, MAP_SHARED, vcpu, 0);
    if (r == MAP_FAILED) die("mmap kvm_run");

    // ---- B. guest-visible ID registers ----
    printf("B. guest-visible ID registers\n");
    static const struct { const char *name; uint64_t id; } ids[] = {
        {"MIDR_EL1", SYSREG(3, 0, 0, 0, 0)},         {"CTR_EL0", SYSREG(3, 3, 0, 0, 1)},
        {"CLIDR_EL1", SYSREG(3, 1, 0, 0, 1)},        {"ID_AA64PFR0_EL1", SYSREG(3, 0, 0, 4, 0)},
        {"ID_AA64PFR1_EL1", SYSREG(3, 0, 0, 4, 1)},  {"ID_AA64ISAR0_EL1", SYSREG(3, 0, 0, 6, 0)},
        {"ID_AA64ISAR1_EL1", SYSREG(3, 0, 0, 6, 1)}, {"ID_AA64ISAR2_EL1", SYSREG(3, 0, 0, 6, 2)},
        {"ID_AA64MMFR0_EL1", SYSREG(3, 0, 0, 7, 0)}, {"ID_AA64MMFR1_EL1", SYSREG(3, 0, 0, 7, 1)},
        {"ID_AA64MMFR2_EL1", SYSREG(3, 0, 0, 7, 2)},
    };
    uint64_t idv[sizeof(ids) / sizeof(ids[0])];
    for (size_t i = 0; i < sizeof(ids) / sizeof(ids[0]); i++) {
        int e = get_reg_e(ids[i].id, &idv[i]);
        if (e) { INFO("%s: KVM_GET_ONE_REG errno %d", ids[i].name, -e); idv[i] = ~0ULL; }
        else INFO("%-17s 0x%016llx", ids[i].name, (unsigned long long)idv[i]);
        printf("RESULT %s=0x%llx\n", ids[i].name, (unsigned long long)idv[i]);
    }
    uint64_t isar1 = idv[6], isar2 = idv[7], mmfr0 = idv[8];
    INFO("ISAR1 APA=%u API=%u GPA=%u GPI=%u; ISAR2 APA3=%u GPA3=%u", field(isar1, 4), field(isar1, 8),
         field(isar1, 24), field(isar1, 28), field(isar2, 12), field(isar2, 8));
    unsigned tg16 = field(mmfr0, 20);
    CHECK(tg16 != 0, "guest stage-1 16 KiB granule (ID_AA64MMFR0.TGran16=%u): iOS uses 16 KiB pages", tg16);
    printf("RESULT tgran16=%u\n", tg16);
    // CLIDR override, as QEMU does (docs/KVM.md:213-214): L1 I+D, L2 unified, LoUIS=1 LoC=2 LoUU=1.
    uint64_t clidr_m = 0x3 | (0x4 << 3) | (1ULL << 21) | (2ULL << 24) | (1ULL << 27);
    int e = set_reg_e(SYSREG(3, 1, 0, 0, 1), clidr_m);
    CHECK(e == 0, "userspace may write CLIDR_EL1 = 0x%llx (errno %d)", (unsigned long long)clidr_m, -e);
    printf("RESULT clidr_write=%d\n", e);
    // qemu-vphone's own fallback value (target/arm/kvm.c kvm_arm_apple_fixup_regs): no LoUU/LoUIS, which
    // set_clidr accepts only when the host's CTR_EL0.IDC is 1.
    e = set_reg_e(SYSREG(3, 1, 0, 0, 1), 0x2000023);
    CHECK(e == 0, "userspace may write qemu-vphone's CLIDR_EL1 = 0x2000023 (errno %d; needs host CTR_EL0.IDC=1)", -e);
    printf("RESULT clidr_write_qemu=%d\n", e);
    // An Apple MIDR (implementer 0x61), which XNU's CPU identification keys on.
    uint64_t midr_apple = (0x61ULL << 24) | (0x1ULL << 20) | (0xfULL << 16) | (0x022ULL << 4) | 1;
    e = set_reg_e(SYSREG(3, 0, 0, 0, 0), midr_apple);
    INFO("write MIDR_EL1 = 0x%llx: errno %d (needs KVM_CAP_ARM_WRITABLE_IMP_ID_REGS)", (unsigned long long)midr_apple, -e);
    printf("RESULT midr_write=%d\n", e);

    set_reg(SYSREG(3, 0, 12, 0, 0), RAM_GPA + VEC_OFF); // VBAR_EL1

    // ---- C. hvc ----
    printf("C. hvc immediates\n");
    set_reg(R_PC, RAM_GPA + HVC_OFF);
    set_reg(R_PSTATE, PSTATE_EL1H);
    for (int i = 0; i < 4; i++) {
        run();
        CHECK(r->exit_reason == KVM_EXIT_HYPERCALL && r->hypercall.nr == hvcs[i], "hvc #0x%x -> exit %u nr 0x%llx",
              hvcs[i], r->exit_reason, (unsigned long long)r->hypercall.nr);
    }

    // ---- D. IMPDEF sweep at EL1 ----
    printf("D. IMPDEF sweep at EL1 (CRn 11 and 15, all op1/CRm/op2, read and write)\n");
    set_reg(R_PC, RAM_GPA + SWEEP_OFF);
    set_reg(R_PSTATE, PSTATE_EL1H);
    int trapped[2] = {0}, undef[2] = {0}, bad[2] = {0}, other = 0;
    for (int i = 0; i < n; i++) {
        uint32_t insn = ram[(SWEEP_OFF / 4) + i];
        int ci = ((insn >> 12) & 0xf) == 15;
        run();
        uint64_t pc = get_reg(R_PC);
        if (r->exit_reason == KVM_EXIT_ARM_SYSREG) {
            uint64_t iss = r->arm_sysreg.esr_iss;
            int rd = (insn >> 21) & 1, op1 = (insn >> 16) & 7, crn = (insn >> 12) & 15, crm = (insn >> 8) & 15,
                op2 = (insn >> 5) & 7, rt = insn & 31;
            int match = (iss & 1) == (uint64_t)rd && ((iss >> 5) & 31) == (uint64_t)rt && ((iss >> 20) & 3) == 3 &&
                        ((iss >> 14) & 7) == (uint64_t)op1 && ((iss >> 10) & 15) == (uint64_t)crn &&
                        ((iss >> 1) & 15) == (uint64_t)crm && ((iss >> 17) & 7) == (uint64_t)op2 &&
                        pc == RAM_GPA + SWEEP_OFF + 4 * i;
            if (match) trapped[ci]++;
            else if (bad[ci]++ < 5) INFO("ISS mismatch for insn 0x%08x: iss 0x%llx pc 0x%llx", insn,
                                         (unsigned long long)iss, (unsigned long long)pc);
            set_reg(R_PC, RAM_GPA + SWEEP_OFF + 4 * (i + 1));
        } else if (r->exit_reason == KVM_EXIT_HYPERCALL && r->hypercall.nr >= 0x900 && r->hypercall.nr < 0x910) {
            // The guest took an exception at EL1 (UNDEF): ELR_EL1 holds the access.
            if (undef[ci]++ < 5) INFO("insn 0x%08x UNDEF at EL1 (vector slot %llu, ESR_EL1 0x%llx)", insn,
                                      (unsigned long long)r->hypercall.nr - 0x900,
                                      (unsigned long long)get_reg(SYSREG(3, 0, 5, 2, 0)));
            set_reg(R_PC, RAM_GPA + SWEEP_OFF + 4 * (i + 1));
            set_reg(R_PSTATE, PSTATE_EL1H);
        } else {
            if (other++ < 5) INFO("insn 0x%08x: unexpected exit %u", insn, r->exit_reason);
            set_reg(R_PC, RAM_GPA + SWEEP_OFF + 4 * (i + 1));
            set_reg(R_PSTATE, PSTATE_EL1H);
        }
    }
    CHECK(trapped[0] == n / 2, "CRn=11: %d/%d accesses exited KVM_EXIT_ARM_SYSREG with the right ISS (UNDEF %d, bad ISS %d)",
          trapped[0], n / 2, undef[0], bad[0]);
    CHECK(trapped[1] == n / 2, "CRn=15: %d/%d accesses exited KVM_EXIT_ARM_SYSREG with the right ISS (UNDEF %d, bad ISS %d)",
          trapped[1], n / 2, undef[1], bad[1]);
    printf("RESULT impdef_c11_trapped=%d/%d\nRESULT impdef_c15_trapped=%d/%d\nRESULT impdef_other_exits=%d\n",
           trapped[0], n / 2, trapped[1], n / 2, other);

    // ---- E. EL0 IMPDEF ----
    printf("E. IMPDEF accesses from EL0 (patch apple_fast_el0_read assumes UNDEF into EL1's lower-EL vector)\n");
    set_reg(R_PC, RAM_GPA + EL0_OFF);
    set_reg(R_PSTATE, PSTATE_EL0T);
    const char *el0_names[3] = {"mrs s3_6_c15_c1_5", "mrs s3_4_c11_c0_1", "msr s3_6_c15_c1_5"};
    for (int i = 0; i < 4; i++) {
        run();
        uint64_t at = RAM_GPA + EL0_OFF + 4 * i;
        if (r->exit_reason == KVM_EXIT_ARM_SYSREG) {
            INFO("EL0 %s: trapped to EL2 -> KVM_EXIT_ARM_SYSREG (iss 0x%llx)", i < 3 ? el0_names[i] : "svc",
                 (unsigned long long)r->arm_sysreg.esr_iss);
            printf("RESULT el0_impdef_%d=trap_el2\n", i);
            set_reg(R_PC, at + 4);
        } else if (r->exit_reason == KVM_EXIT_HYPERCALL && r->hypercall.nr >= 0x900 && r->hypercall.nr < 0x910) {
            uint64_t esr = get_reg(SYSREG(3, 0, 5, 2, 0)), elr = get_reg(R_ELR);
            INFO("EL0 %s: exception to EL1 vector slot %llu, ESR_EL1 0x%llx (EC 0x%llx), ELR 0x%llx",
                 i < 3 ? el0_names[i] : "svc #0", (unsigned long long)r->hypercall.nr - 0x900,
                 (unsigned long long)esr, (unsigned long long)(esr >> 26), (unsigned long long)elr);
            if (i < 3) printf("RESULT el0_impdef_%d=%s\n", i, (esr >> 26) == 0 ? "undef_el1" : "other_el1");
            else CHECK(r->hypercall.nr == 0x908 && (esr >> 26) == 0x15, "EL0 svc reaches the lower-EL sync vector (control)");
            set_reg(R_PC, elr + 4);
            set_reg(R_PSTATE, PSTATE_EL0T);
        } else {
            INFO("EL0 step %d: unexpected exit %u", i, r->exit_reason);
            printf("RESULT el0_impdef_%d=exit_%u\n", i, r->exit_reason);
            set_reg(R_PC, at + 4);
            set_reg(R_PSTATE, PSTATE_EL0T);
        }
    }

    // ---- F. PAC ----
    printf("F. pointer authentication at EL1\n");
    if (pa && pg) {
        set_reg(SYSREG(3, 0, 2, 1, 0), 0x0123456789abcdefULL); // APIAKEYLO_EL1
        set_reg(SYSREG(3, 0, 2, 1, 1), 0xfedcba9876543210ULL); // APIAKEYHI_EL1
        uint64_t sctlr = get_reg(SYSREG(3, 0, 1, 0, 0));
        set_reg(SYSREG(3, 0, 1, 0, 0), sctlr | (1ULL << 31)); // EnIA
        set_reg(R_X(0), 0x0000000012345678ULL);
        set_reg(R_X(1), 0x1111);
        set_reg(R_X(5), 0x2222);
        set_reg(R_PC, RAM_GPA + PAC_OFF);
        set_reg(R_PSTATE, PSTATE_EL1H);
        run();
        if (r->exit_reason == KVM_EXIT_HYPERCALL && r->hypercall.nr == 0xC0C) {
            uint64_t x0 = get_reg(R_X(0)), x2 = get_reg(R_X(2)), x4 = get_reg(R_X(4));
            CHECK(x0 != 0x12345678ULL, "pacia signed the pointer: 0x%llx", (unsigned long long)x0);
            CHECK(x2 == 0x12345678ULL, "autia with the right modifier restored it: 0x%llx", (unsigned long long)x2);
            INFO("autia with a wrong modifier gave 0x%llx (no FPAC trap: poisoned pointer)", (unsigned long long)x4);
            printf("RESULT pac=ok\nRESULT pac_fail_mode=poison\n");
        } else if (r->exit_reason == KVM_EXIT_HYPERCALL && r->hypercall.nr >= 0x900 && r->hypercall.nr < 0x910) {
            uint64_t esr = get_reg(SYSREG(3, 0, 5, 2, 0)), elr = get_reg(R_ELR);
            INFO("exception at EL1, ESR_EL1 0x%llx (EC 0x%llx) at 0x%llx", (unsigned long long)esr,
                 (unsigned long long)(esr >> 26), (unsigned long long)elr);
            int fpac = (esr >> 26) == 0x1c && elr == RAM_GPA + PAC_OFF + 0x10;
            CHECK(fpac || (esr >> 26) == 0x1c, "failed autia raised FPAC (EC 0x1c) at the wrong-modifier autia");
            printf("RESULT pac=ok\nRESULT pac_fail_mode=%s\n", fpac ? "fpac" : "exception");
        } else {
            CHECK(0, "PAC block: unexpected exit %u", r->exit_reason);
            printf("RESULT pac=fail\n");
        }
    } else {
        INFO("skipped: KVM offers no PTRAUTH");
        printf("RESULT pac=unavailable\n");
    }

    // ---- G/H/I ----
    printf("G. KVM_ARM_SET_WRITE_PROTECT\n");
    uint64_t wpg = RAM_GPA + WP_OFF;
    CHECK(wp(wpg, page / 2, 1) != 0, "a half-page range (0x%lx) is refused", page / 2);
    // An iOS page-table page is 16 KiB: protect one, store to its first and second host pages.
    uint64_t wsz = page < 0x4000 ? 0x4000 : page;
    CHECK(wp(wpg, wsz, 1) == 0, "protect 0x%llx size 0x%llx", (unsigned long long)wpg, (unsigned long long)wsz);
    printf("H. GICv3 CPU interface without an in-kernel irqchip\n");
    set_reg(R_PC, RAM_GPA + GIC_OFF);
    set_reg(R_PSTATE, PSTATE_EL1H);
    set_reg(R_X(2), 0x1122334455667788ULL);
    set_reg(R_X(3), wpg);
    set_reg(R_X(4), HOLE_GPA);
    run();
    CHECK(r->exit_reason == KVM_EXIT_ARM_SYSREG && ((r->arm_sysreg.esr_iss >> 10) & 15) == 12 &&
              ((r->arm_sysreg.esr_iss >> 1) & 15) == 12 && (r->arm_sysreg.esr_iss & 1),
          "ICC_IAR1_EL1 read exits (exit %u iss 0x%llx)", r->exit_reason, (unsigned long long)r->arm_sysreg.esr_iss);
    set_reg(R_X(5), 1023);
    set_reg(R_PC, RAM_GPA + GIC_OFF + 4);
    run();
    CHECK(r->exit_reason == KVM_EXIT_ARM_SYSREG && ((r->arm_sysreg.esr_iss >> 10) & 15) == 4 &&
              !(r->arm_sysreg.esr_iss & 1),
          "ICC_PMR_EL1 write exits (exit %u iss 0x%llx)", r->exit_reason, (unsigned long long)r->arm_sysreg.esr_iss);
    set_reg(R_PC, RAM_GPA + GIC_OFF + 8);
    printf("G. write-protected stores\n");
    run();
    CHECK(r->exit_reason == KVM_EXIT_ARM_FAULT && r->arm_fault.gpa == wpg && (r->arm_fault.esr >> 26) == 0x24,
          "store to the protected page exits KVM_EXIT_ARM_FAULT (exit %u gpa 0x%llx)", r->exit_reason,
          (unsigned long long)r->arm_fault.gpa);
    CHECK(*(uint64_t *)((char *)ram + WP_OFF) == 0, "memory unchanged");
    int sub = wsz > (uint64_t)page;
    set_reg(R_X(3), wpg + (sub ? (uint64_t)page : 0));
    set_reg(R_PC, RAM_GPA + GIC_OFF + 12);
    run();
    CHECK(r->exit_reason == KVM_EXIT_ARM_FAULT && r->arm_fault.gpa == wpg + (sub ? (uint64_t)page : 0),
          "store to %s exits too (gpa 0x%llx)", sub ? "the next host page of the 16 KiB range" : "the same page again",
          (unsigned long long)r->arm_fault.gpa);
    CHECK(wp(wpg, wsz, 0) == 0, "unprotect");
    set_reg(R_PC, RAM_GPA + GIC_OFF + 12);
    printf("I. fetch from outside any memslot\n");
    run(); // the store lands now, then br x4
    CHECK(*(uint64_t *)((char *)ram + WP_OFF + (sub ? page : 0)) == 0x1122334455667788ULL, "the unprotected store landed");
    CHECK(r->exit_reason == KVM_EXIT_ARM_FAULT && (r->arm_fault.esr >> 26) == 0x20 && r->arm_fault.gpa == HOLE_GPA,
          "instruction abort exits KVM_EXIT_ARM_FAULT (exit %u gpa 0x%llx)", r->exit_reason,
          (unsigned long long)r->arm_fault.gpa);

    printf("RESULT failures=%d\n", failures);
    printf(failures ? "%d check(s) failed\n" : "all checks passed\n", failures);
    return failures != 0;
}
