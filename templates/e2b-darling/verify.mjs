// Smoke test for the macbox-darling E2B template.
//
//   node verify.mjs [--template macbox-darling] [--rss-budget-mb 600] [--mem-budget-mb 1200]
//
// Creates a sandbox, runs a plain `darling shell sw_vers` through E2B commands.run (stdout/stderr
// are pipes, the case that used to hang), checks uname and memory, checks that a container restart
// is also safe on pipes, prints a JSON report and always kills the sandbox. Exits 1 on any failed
// check.
import { Sandbox } from 'e2b'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const args = process.argv.slice(2)
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d }
const TEMPLATE = opt('--template', 'macbox-darling')
const RSS_BUDGET_MB = Number(opt('--rss-budget-mb', '600'))
const MEM_BUDGET_MB = Number(opt('--mem-budget-mb', '1200'))
const FIRST_CMD_BUDGET_S = 10

if (!process.env.E2B_API_KEY) {
  const p = path.join(os.homedir(), '.e2b', 'config.json')
  if (fs.existsSync(p)) process.env.E2B_API_KEY = JSON.parse(fs.readFileSync(p, 'utf8')).projectApiKey
}

const report = { template: TEMPLATE, checks: [], timings: {} }
const check = (name, ok, detail) => { report.checks.push({ name, ok: !!ok, detail }); console.log(`${ok ? 'PASS' : 'FAIL'} ${name}: ${detail}`) }

let sbx
async function run(cmd, timeoutMs = 30_000) {
  const t = Date.now()
  try {
    const r = await sbx.commands.run(cmd, { timeoutMs })
    return { ok: r.exitCode === 0, out: r.stdout + r.stderr, s: (Date.now() - t) / 1000 }
  } catch (e) {
    const out = e.result ? e.result.stdout + e.result.stderr : String(e.message).slice(0, 300)
    return { ok: false, out, s: (Date.now() - t) / 1000 }
  }
}

try {
  let t = Date.now()
  sbx = await Sandbox.create(TEMPLATE, { timeoutMs: 600_000 })
  report.sandbox = sbx.sandboxId
  report.timings.create_s = (Date.now() - t) / 1000
  console.log(`sandbox ${sbx.sandboxId} created in ${report.timings.create_s}s`)

  // State restored from the snapshot (no darling call here).
  const pre = await run('pgrep -u user -a -f "^darlingserver" || echo none; ls /tmp/darling-ready 2>&1; cat /tmp/darling-boot.log 2>/dev/null | tail -5')
  report.snapshot_state = pre.out.trim()
  report.server_running_at_start = /darlingserver \/home\/user\/\.darling /.test(pre.out)
  check('container running when the sandbox starts (from snapshot)', report.server_running_at_start, pre.out.split('\n')[0])

  // 1. First darling command, plain, on pipes.
  const first = await run('darling shell sw_vers', 20_000)
  report.timings.first_darling_cmd_s = first.s
  check('first `darling shell sw_vers` < 10 s', first.ok && first.s < FIRST_CMD_BUDGET_S && /ProductVersion:\s*11\./.test(first.out),
    `${first.s.toFixed(2)} s, ${first.out.replace(/\s+/g, ' ').trim()}`)

  const warm = await run('darling shell sw_vers', 20_000)
  report.timings.warm_darling_cmd_s = warm.s

  // 2. uname
  const un = await run('darling shell uname -a; command -v darling', 20_000)
  check('uname is Darwin x86_64', un.ok && /Darwin/.test(un.out) && /x86_64/.test(un.out) && /\/usr\/local\/bin\/darling/.test(un.out),
    un.out.replace(/\s+/g, ' ').trim())

  // 3. Memory: RSS of darlingserver and all its descendants, and system memory in use.
  const ps = await run('ps -eo pid=,ppid=,rss=,comm=; echo ---; free -m')
  const [psPart, freePart] = ps.out.split('---')
  const procs = psPart.trim().split('\n').map((l) => l.trim().split(/\s+/)).map(([pid, ppid, rss, ...c]) => ({ pid: +pid, ppid: +ppid, rss: +rss, comm: c.join(' ') }))
  const roots = procs.filter((p) => p.comm === 'darlingserver').map((p) => p.pid)
  const tree = new Set(roots)
  for (let grew = true; grew;) { grew = false; for (const p of procs) if (!tree.has(p.pid) && tree.has(p.ppid)) { tree.add(p.pid); grew = true } }
  const rssMB = procs.filter((p) => tree.has(p.pid)).reduce((a, p) => a + p.rss, 0) / 1024
  const memLine = (freePart || '').split('\n').find((l) => l.startsWith('Mem:')) || ''
  const [, totalMB, usedMB] = memLine.split(/\s+/).map(Number)
  report.memory = { darling_tree_rss_mb: +rssMB.toFixed(1), darling_processes: tree.size, mem_total_mb: totalMB, mem_used_mb: usedMB }
  check(`Darling RSS <= ${RSS_BUDGET_MB} MB`, roots.length > 0 && rssMB <= RSS_BUDGET_MB, `${rssMB.toFixed(1)} MB in ${tree.size} processes`)
  check(`system memory used <= ${MEM_BUDGET_MB} MB`, usedMB <= MEM_BUDGET_MB, `${usedMB} of ${totalMB} MB`)

  // 4. Restart safety: stop the container, then a plain piped call must boot it and return.
  await run('/usr/bin/darling shutdown; sleep 2')
  const cold = await run('darling shell sw_vers', 60_000)
  report.timings.cold_restart_cmd_s = cold.s
  check('piped `darling shell` after shutdown returns', cold.ok && /ProductVersion/.test(cold.out), `${cold.s.toFixed(2)} s`)

  // 5. Same, with no pause between shutdown and the next call.
  const fast = await run('/usr/bin/darling shutdown; darling shell sw_vers', 30_000)
  report.timings.shutdown_then_cmd_s = fast.s
  check('`shutdown; darling shell` without pause returns', fast.ok && /ProductVersion/.test(fast.out), `${fast.s.toFixed(2)} s`)

  const mc = await run('darling shell /bin/sh -c "echo a; echo b | tr b c"', 20_000)
  check('multi-command via /bin/sh -c', mc.ok && /a\s+c/.test(mc.out), mc.out.replace(/\s+/g, ' ').trim())
} catch (e) {
  check('verify ran', false, e.message)
} finally {
  if (sbx) await Sandbox.kill(sbx.sandboxId).catch(() => {})
  report.ok = report.checks.length > 0 && report.checks.every((c) => c.ok)
  console.log(JSON.stringify(report, null, 2))
  process.exit(report.ok ? 0 : 1)
}
