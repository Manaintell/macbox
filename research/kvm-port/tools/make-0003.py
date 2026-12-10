#!/usr/bin/env python3
"""Proposed follow-up to 0001: make EL0 IMPLEMENTATION DEFINED register accesses behave as on the M1.

The patch's EL0 fast path (apple_fast_el0_read, reached through the guest's lower-EL synchronous
vector) assumes that an EL0 access to an Apple register (Op0 3, CRn 11/15) is UNDEFINED at EL1, i.e.
it enters the guest's own vector with ESR_EL1.EC == 0. Without FEAT_TIDCP1, whether HCR_EL2.TIDCP
traps such EL0 accesses to EL2 instead is IMPLEMENTATION DEFINED (Arm ARM, HCR_EL2.TIDCP). If a host
CPU traps them to EL2, 0001's IMPDEF branch in kvm_handle_sys_reg() would forward them to userspace
as KVM_EXIT_ARM_SYSREG from EL0, which QEMU's vphone-kvm code was never exercised with.

This edit injects an UNDEF into the guest for IMPDEF accesses taken at EL0, which is what the M1
does natively, so the guest's vector (and the patch's EL0 fast path) see the same thing on any host.
Only needed if the c7g.metal probe reports el0_impdef_*=trap_el2. Run after 0001 (and 0002)."""
import pathlib, sys

p = pathlib.Path(sys.argv[1]) / "arch/arm64/kvm/sys_regs.c"
s = p.read_text()
old = """		if (params.Op0 == 3 && (params.CRn & 0b1011) == 0b1011) {
			if (apple_fast_trap(vcpu, esr))
				return 1;
"""
new = """		if (params.Op0 == 3 && (params.CRn & 0b1011) == 0b1011) {
			/*
			 * An EL0 access: UNDEFINED at EL1, as on the Apple cores the guest was
			 * written for, whether or not this CPU's TIDCP traps EL0 to EL2.
			 */
			if (!vcpu_mode_priv(vcpu)) {
				kvm_inject_undefined(vcpu);
				return 1;
			}
			if (apple_fast_trap(vcpu, esr))
				return 1;
"""
if s.count(old) != 1:
    sys.exit("anchor not found exactly once")
p.write_text(s.replace(old, new))
print("ok")
