#!/usr/bin/env python3
"""research/perf: sample CPU% (utime+stime deltas) and RSS/PSS of the darling stack.

Usage: resources.py <seconds> <label> <out.json>
Groups: Xvfb, darlingserver, mldr (Darling's Mach-O loader processes: launchd, services, the app),
darling (host `darling shell` clients), macbox. PSS comes from /proc/<pid>/smaps_rollup (needs the
same uid or root; run with sudo for the setuid darlingserver).
"""
import json, os, sys, time

secs, label, out = float(sys.argv[1]), sys.argv[2], sys.argv[3]
HZ = os.sysconf("SC_CLK_TCK")


def procs():
    r = {}
    for p in os.listdir("/proc"):
        if not p.isdigit():
            continue
        try:
            st = open(f"/proc/{p}/stat").read()
            comm = st[st.index("(") + 1:st.rindex(")")]
            f = st[st.rindex(")") + 2:].split()
            cpu = int(f[11]) + int(f[12])
            cmd = open(f"/proc/{p}/cmdline", "rb").read().replace(b"\0", b" ").decode(errors="replace")
            r[int(p)] = (comm, cpu, cmd)
        except Exception:
            pass
    return r


def group(comm, cmd):
    if comm.startswith("Xvfb"):
        return "Xvfb"
    if comm.startswith("darlingserver"):
        return "darlingserver"
    if "hello_appkit" in cmd:
        return "app(mldr hello_appkit)"
    if comm.startswith("mldr") or "mldr" in cmd.split(" ")[0]:
        return "mldr(other)"
    if comm == "darling":
        return "darling-client"
    if comm.startswith("macbox"):
        return "macbox"
    return None


def mem(pid):
    rss = pss = 0
    try:
        for l in open(f"/proc/{pid}/smaps_rollup"):
            if l.startswith("Rss:"):
                rss = int(l.split()[1])
            elif l.startswith("Pss:"):
                pss = int(l.split()[1])
    except Exception:
        try:
            for l in open(f"/proc/{pid}/status"):
                if l.startswith("VmRSS:"):
                    rss = int(l.split()[1])
        except Exception:
            pass
    return rss, pss


a = procs()
t0 = time.monotonic()
time.sleep(secs)
b = procs()
dt = time.monotonic() - t0
g = {}
for pid, (comm, cpu, cmd) in b.items():
    k = group(comm, cmd)
    if not k:
        continue
    d = cpu - a[pid][1] if pid in a else 0
    rss, pss = mem(pid)
    e = g.setdefault(k, {"n": 0, "cpu_pct": 0.0, "rss_kb": 0, "pss_kb": 0, "procs": []})
    e["n"] += 1
    e["cpu_pct"] += 100.0 * d / HZ / dt
    e["rss_kb"] += rss
    e["pss_kb"] += pss
    e["procs"].append({"pid": pid, "comm": comm, "cmd": cmd[:120], "cpu_pct": round(100.0 * d / HZ / dt, 2), "rss_kb": rss, "pss_kb": pss})
for e in g.values():
    e["cpu_pct"] = round(e["cpu_pct"], 2)
memline = [l for l in os.popen("free -m").read().splitlines() if l.startswith("Mem:")][0].split()
loadavg = open("/proc/loadavg").read().split()[:3]
res = {"label": label, "seconds": round(dt, 2), "groups": g, "free_used_mb": int(memline[2]), "loadavg": loadavg}
json.dump(res, open(out, "w"), indent=1)
print(json.dumps({k: {kk: v[kk] for kk in ("n", "cpu_pct", "rss_kb", "pss_kb")} for k, v in g.items()}))
