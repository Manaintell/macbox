#!/usr/bin/env python3
"""Proposed follow-up to 0001 for hosts whose PAGE_SIZE is not 16 KiB (e.g. 4 KiB Graviton kernels).

kvm_arm_apple_pt_store() keys the guest's leaf page-table page by host PAGE_MASK/PAGE_SHIFT. iOS
uses a 16 KiB stage-1 granule, so on a 16 KiB host (the only one tested, the M1) "host page" ==
"guest table page". On a 4 KiB host the key/hash would use a 4 KiB-aligned address, which (if QEMU
publishes 16 KiB table addresses, as it must have on the M1) misses for 3 of 4 stores, and the
shadow-entry offset would be taken modulo 4 KiB. This edit keys and offsets by the guest granule
(16 KiB, exactly what a 16 KiB host computed) and maps only the host page holding the entry.
Behaviour on a 16 KiB host is unchanged. Run on a tree with 0001 applied: make-0002.py <tree>"""
import pathlib, sys

p = pathlib.Path(sys.argv[1]) / "arch/arm64/kvm/sys_regs.c"
s = p.read_text()

def edit(old, new):
    global s
    n = s.count(old)
    if n != 1:
        sys.exit(f"anchor found {n} times:\n{old}")
    s = s.replace(old, new)

edit("/* A store kvm_arm_apple_pt_store leaves to userspace, counted by why. */",
     "/*\n * iOS's stage-1 translation granule: leaf tables are 16 KiB pages, whatever the host's PAGE_SIZE.\n"
     " * The table key, its hash and an entry's offset use it (on a 16 KiB host it equals PAGE_SIZE).\n */\n"
     "#define APPLE_PT_GRANULE\tSZ_16K\n#define APPLE_PT_MASK\t\t(~((u64)APPLE_PT_GRANULE - 1))\n\n"
     "/* A store kvm_arm_apple_pt_store leaves to userspace, counted by why. */")
edit("u64 cpsr = *vcpu_cpsr(vcpu), page = ipa & PAGE_MASK, leaf[8][16];",
     "u64 cpsr = *vcpu_cpsr(vcpu), page = ipa & APPLE_PT_MASK, leaf[8][16];")
edit("h = ((page >> PAGE_SHIFT) * 0x9e3779b97f4a7c15ULL) >> (64 - ilog2(f->pt_nslots));",
     "h = ((page >> ilog2(APPLE_PT_GRANULE)) * 0x9e3779b97f4a7c15ULL) >> (64 - ilog2(f->pt_nslots));")
edit("if (kvm_vcpu_map(vcpu, page >> PAGE_SHIFT, &map))",
     "/* Only the host page that holds the entry. */\n\tif (kvm_vcpu_map(vcpu, (ipa & PAGE_MASK) >> PAGE_SHIFT, &map))")
edit("if (put_user(sh, (u64 __user *)(hva[k] + (va & ~PAGE_MASK))))",
     "if (put_user(sh, (u64 __user *)(hva[k] + (va & ~APPLE_PT_MASK))))")
edit("f->pt_resync = page | (va & ~PAGE_MASK);",
     "f->pt_resync = page | (va & ~APPLE_PT_MASK);")
p.write_text(s)
print("ok")
