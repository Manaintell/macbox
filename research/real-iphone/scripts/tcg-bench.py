#!/usr/bin/env python3
"""tcg-bench.py QEMU LABEL [extra qemu args...]

Boot the arm64 test guest (make-guest.sh output in $GUEST, default ~/gout) under QEMU -M virt,
time every serial line from QEMU start, and print a one-line JSON summary: seconds to the
kernel's first line, to init, CoreMark Iterations/Sec single and parallel, total wall time.
Env: SMP (8), MEM (2048), CPU (max), PAR (=SMP), APPEND_EXTRA, TIMEOUT (900).
"""
import json, os, re, subprocess, sys, time
qemu, label, extra = sys.argv[1], sys.argv[2], sys.argv[3:]
g = os.path.expanduser(os.environ.get("GUEST", "~/gout"))
smp = os.environ.get("SMP", "8"); par = os.environ.get("PAR", smp)
cmd = [qemu, "-M", "virt", "-cpu", os.environ.get("CPU", "max"), "-smp", smp, "-m", os.environ.get("MEM", "2048"),
       "-nographic", "-no-reboot", "-kernel", f"{g}/linux", "-initrd", f"{g}/initramfs.cpio.gz",
       "-append", f"console=ttyAMA0 quiet loglevel=1 rdinit=/init mode=bench par={par} " + os.environ.get("APPEND_EXTRA", "")] + extra
t0 = time.monotonic(); out = {"label": label, "smp": int(smp), "par": int(par), "cmd": " ".join(cmd[1:])}
p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
ips, log = [], open(f"/tmp/tcg-{label}.log", "w")
deadline = t0 + float(os.environ.get("TIMEOUT", "900"))
for line in p.stdout:
    t = time.monotonic() - t0
    log.write(f"{t:8.2f} {line}")
    if "first_line_s" not in out: out["first_line_s"] = round(t, 2)
    if "INIT_START" in line: out["init_s"] = round(t, 2)
    m = re.search(r"Iterations/Sec\s*:\s*([\d.]+)", line)
    if m: ips.append(float(m.group(1)))
    m = re.search(r"PAR=(\d+) wall=([\d.]+)", line)
    if m: out[f"wall_par{m.group(1)}_s"] = float(m.group(2))
    if "BENCH_DONE" in line: out["done_s"] = round(t, 2)
    if time.monotonic() > deadline: p.kill(); out["timeout"] = True; break
p.wait(); out["exit_s"] = round(time.monotonic() - t0, 2)
if ips:
    out["coremark_single"] = ips[0]
    out["coremark_par_each"] = ips[1:]
    out["coremark_par_total"] = round(sum(ips[1:]), 1)
print(json.dumps(out))
