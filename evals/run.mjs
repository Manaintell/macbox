#!/usr/bin/env node
// macbox end-to-end eval suite: runs scenarios in a fresh E2B sandbox against the COMMITTED code
// and writes evals/results/<timestamp>/{report.md,summary.json,<scenario>/...}.
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//   NODE_PATH=<dir>/node_modules node evals/run.mjs [--scenario name ...]
//       [--template macbox-darling-6g|macbox-darling] [--out evals/results] [--ref HEAD] [--no-retry]
//
// The e2b SDK is resolved through NODE_PATH or $E2B_SDK_DIR. The API key comes from
// $E2B_API_KEY or ~/.e2b/config.json (projectApiKey) and is never printed.
import { execFileSync } from 'child_process'
import fs from 'fs'
import os from 'os'
import path from 'path'
import { fileURLToPath } from 'url'
import { Box, Ctx, loadApiKey, loadE2b, statusOf } from './lib/harness.mjs'
import { setupSandbox } from './lib/setup.mjs'
import mcpContract from './scenarios/mcp_contract.mjs'
import toolchain from './scenarios/toolchain.mjs'
import darlingNotes, { inspectorScenario } from './scenarios/darling_notes.mjs'
import electronTodo from './scenarios/electron_todo.mjs'
import electronObserveAct from './scenarios/electron_observe_act.mjs'
import publishDryRun from './scenarios/publish_dry_run.mjs'
import uikitTap from './scenarios/uikit_tap.mjs'

// Order matters: uikit-tap rewrites the Darling prefix (install_uikit.sh), so it runs last.
const SCENARIOS = [mcpContract, toolchain, darlingNotes, inspectorScenario, electronTodo, electronObserveAct, publishDryRun, uikitTap]

const EVALS_DIR = path.dirname(fileURLToPath(import.meta.url))
const REPO = path.resolve(EVALS_DIR, '..')

function parseArgs(argv) {
  const a = { scenarios: [], template: 'macbox-darling-6g', out: path.join(EVALS_DIR, 'results'), ref: 'HEAD', retry: true }
  for (let i = 0; i < argv.length; i++) {
    const k = argv[i]
    const v = () => argv[++i]
    if (k === '--scenario') a.scenarios.push(v())
    else if (k === '--template') a.template = v()
    else if (k === '--out') a.out = path.resolve(v())
    else if (k === '--ref') a.ref = v()
    else if (k === '--no-retry') a.retry = false
    else if (k === '--list') a.list = true
    else if (k === '-h' || k === '--help') a.help = true
    else throw new Error(`unknown argument ${k}`)
  }
  return a
}

/** Tool names declared with #[tool(...)] in crates/macbox-mcp/src/server.rs at `sha`. */
function expectedTools(sha) {
  const src = execFileSync('git', ['-C', REPO, 'show', `${sha}:crates/macbox-mcp/src/server.rs`], { encoding: 'utf8' })
  const names = []
  let i = 0
  while ((i = src.indexOf('#[tool(', i)) >= 0) {
    const m = /async fn (\w+)/.exec(src.slice(i))
    if (m) names.push(m[1])
    i += 7
  }
  return names
}

const rel = (p) => path.relative(REPO, p).split(path.sep).join('/')

function writeReport(runDir, summary, results) {
  fs.writeFileSync(path.join(runDir, 'summary.json'), JSON.stringify(summary, null, 2))
  const L = []
  L.push(`# macbox eval report`, '')
  L.push(`- Commit: \`${summary.commit}\` (tested from \`git archive\`; uncommitted changes are not included)`)
  L.push(`- Template: \`${summary.template}\`, started ${summary.started}, wall time ${(summary.wall_ms / 60000).toFixed(1)} min`)
  L.push(`- Setup (upload + rustup + \`cargo build -p macbox-cli\`): ${summary.setup.ok ? 'ok' : 'FAILED'}, ${JSON.stringify(summary.setup.timings_ms)}`)
  const c = summary.counts
  L.push(`- **Pass rate: ${c.pass}/${c.pass + c.fail} scored scenarios** (pass / (pass + fail)); known_issue ${c.known_issue}, skipped ${c.skipped}. Assertions: ${summary.assertions.passed}/${summary.assertions.total} passed (${summary.assertions.known_issue} failing as known issues).`)
  L.push('', '| Scenario | Status | Attempts | Assertions | Key values | Time |', '|---|---|---|---|---|---|')
  for (const r of results) {
    const n = r.assertions.length
    const p = r.assertions.filter((a) => a.passed).length
    L.push(`| ${r.scenario} | **${r.status}** | ${r.attempts.length} | ${p}/${n} | ${(r.key || '').replace(/\|/g, '/').replace(/\n/g, ' ')} | ${(r.duration_ms / 1000).toFixed(0)} s |`)
  }
  for (const r of results) {
    L.push('', `## ${r.scenario}: ${r.status}`, '', r.description, '')
    if (r.skip_reason) L.push(`Skipped: ${r.skip_reason}`, '')
    if (r.error) L.push(`Error: \`${r.error}\``, '')
    if (r.attempts.length > 1) L.push(`Attempts: ${r.attempts.map((a) => a.status).join(' -> ')} (the last one is reported).`, '')
    L.push('| Assertion | Result | Expected | Actual |', '|---|---|---|---|')
    const cell = (v) => {
      const s = typeof v === 'string' ? v : JSON.stringify(v)
      return (s === undefined ? '' : s).replace(/\|/g, '\\|').replace(/\n/g, ' ').slice(0, 220)
    }
    for (const a of r.assertions) L.push(`| ${a.name} | ${a.passed ? 'pass' : a.known_issue ? 'KNOWN ISSUE' : '**FAIL**'} | ${cell(a.expected)} | ${cell(a.actual)} |`)
    const known = [...new Set(r.assertions.filter((a) => a.known_issue).map((a) => a.known_issue))]
    if (known.length) L.push('', `Known issue: ${known.join('; ')}`)
    L.push('', `Timings (ms): ${JSON.stringify(r.timings_ms)}`)
    if (r.rss_mb != null) L.push('', `Sandbox memory used: ${r.rss_mb} MB; top RSS: ${(r.top_rss || []).map((t) => `${t.comm} ${t.rss_mb} MB`).join(', ')}`)
    if (r.notes.length) L.push('', 'Notes:', ...r.notes.map((n) => `- ${n.replace(/\n/g, ' ')}`))
    const shots = r.artifacts.filter((a) => /\.(png|jpg)$/.test(a))
    if (shots.length) L.push('', 'Screenshots:', ...shots.map((s) => `- [${path.basename(s)}](${path.relative(runDir, path.join(REPO, s)).split(path.sep).join('/')})`))
  }
  fs.writeFileSync(path.join(runDir, 'report.md'), L.join('\n') + '\n')
}

function keyValues(r) {
  const find = (re) => r.assertions.find((a) => re.test(a.name))
  const show = (a) => (a ? (typeof a.actual === 'string' ? a.actual : JSON.stringify(a.actual)) : '')
  switch (r.scenario) {
    case 'toolchain': return show(find(/9 of 9/))
    case 'darling-mac-notes': return `ADD lines: ${show(find(/all 3 notes/))}`
    case 'electron-todo': return `${show(find(/Items: 3/))}; mac .app exe: ${(show(find(/Mach-O/)).match(/Mach-O 64-bit \w+/) || ['none'])[0]}`
    case 'mcp-contract': return `tools: ${(find(/tool count/) || {}).actual}`
    case 'publish-dry-run': return `${show(find(/ends as expected/))}; Assets.car ${find(/Assets\.car/) && find(/Assets\.car/).passed ? 'yes' : 'no'}`
    case 'electron-observe-act': return `act: ${show(find(/act observe shows "Items/))}; since: ${find(/since/) && find(/since/).passed ? 'unchanged' : 'no'}`
    case 'uikit-tap': return `TAP1 ${find(/TAP 1/) && find(/TAP 1/).passed ? 'yes' : 'no'}, TAP2 ${find(/TAP 2/) && find(/TAP 2/).passed ? 'yes' : 'no'}`
    default: return ''
  }
}

async function main() {
  const args = parseArgs(process.argv.slice(2))
  if (args.help || args.list) {
    console.log('scenarios:\n' + SCENARIOS.map((s) => `  ${s.name}: ${s.description}`).join('\n'))
    return
  }
  const selected = args.scenarios.length ? SCENARIOS.filter((s) => args.scenarios.includes(s.name)) : SCENARIOS
  const unknown = args.scenarios.filter((n) => !SCENARIOS.some((s) => s.name === n))
  if (unknown.length) throw new Error(`unknown scenario(s): ${unknown.join(', ')}`)

  const sha = execFileSync('git', ['-C', REPO, 'rev-parse', args.ref], { encoding: 'utf8' }).trim()
  const stamp = new Date().toISOString().replace(/[:.]/g, '-').replace(/-\d{3}Z$/, 'Z')
  const runDir = path.join(args.out, stamp)
  fs.mkdirSync(runDir, { recursive: true })
  const logFile = path.join(runDir, 'sandbox.log')
  loadApiKey()
  const { Sandbox } = loadE2b()
  const tarball = path.join(os.tmpdir(), `macbox-evals-${sha.slice(0, 12)}-${process.pid}.tar.gz`)
  execFileSync('git', ['-C', REPO, 'archive', '--format=tar.gz', '-o', tarball, sha])
  console.log(`commit ${sha}; results -> ${rel(runDir)}`)
  const started = new Date().toISOString()
  const t0 = Date.now()
  let sbx
  try {
    sbx = await Sandbox.create(args.template, {
      timeoutMs: 3_600_000,
      metadata: { suite: 'macbox-evals', run: stamp, commit: sha.slice(0, 12) },
    })
  } catch (e) {
    fs.rmSync(tarball, { force: true })
    throw e
  }
  console.log(`sandbox ${sbx.sandboxId} (${args.template})`)
  let killed = false
  const kill = async () => {
    if (killed) return
    killed = true
    try {
      await sbx.kill()
      console.log('sandbox killed')
    } catch (e) {
      console.log(`sandbox kill failed: ${e.message}`)
    }
  }
  for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => kill().finally(() => process.exit(130)))

  const box = new Box(sbx, logFile)
  const results = []
  let setup = { ok: false, timings: {}, notes: [] }
  try {
    setup = await setupSandbox(box, tarball, EVALS_DIR)
    console.log(`setup ${setup.ok ? 'ok' : 'FAILED'} ${JSON.stringify(setup.timings)} ${setup.notes.join('; ')}`)
    const shared = { commit: sha, expectedTools: expectedTools(sha) }
    for (const sc of selected) {
      const attempts = []
      const maxAttempts = args.retry ? 2 : 1
      for (let n = 1; n <= maxAttempts; n++) {
        await sbx.setTimeout(3_600_000).catch(() => {})
        const outDir = path.join(runDir, sc.name, `attempt-${n}`)
        const ctx = new Ctx({ name: sc.name, box, outDir, shared, args })
        box.log(`\n======== ${sc.name} attempt ${n} ========`)
        console.log(`-> ${sc.name} (attempt ${n})`)
        const s0 = Date.now()
        let error = null
        if (!setup.ok) error = `setup failed: ${setup.notes.join('; ')}`
        else {
          try {
            await sc.run(ctx)
          } catch (e) {
            error = String((e && e.stack) || e).slice(0, 1500)
          }
        }
        if (!ctx.mem) ctx.mem = await box.memory().catch(() => null)
        const status = statusOf(ctx, error)
        const res = {
          scenario: sc.name,
          description: sc.description,
          attempt: n,
          status,
          passed: status === 'pass',
          assertions: ctx.assertions,
          timings_ms: { total: Date.now() - s0, ...ctx.timings },
          rss_mb: ctx.mem ? ctx.mem.used_mb : null,
          top_rss: ctx.mem ? ctx.mem.top : [],
          notes: ctx.notes,
          skip_reason: ctx.skipReason,
          error,
          artifacts: ctx.artifacts.map(rel),
        }
        fs.writeFileSync(path.join(outDir, 'result.json'), JSON.stringify(res, null, 2))
        attempts.push(res)
        const failed = res.assertions.filter((a) => !a.passed).map((a) => a.name)
        console.log(`   ${status} (${(res.timings_ms.total / 1000).toFixed(0)} s)${failed.length ? ' failing: ' + failed.join('; ') : ''}${error ? ' error: ' + error.split('\n')[0] : ''}`)
        if (status !== 'fail' || !setup.ok) break
      }
      const last = attempts[attempts.length - 1]
      const final = {
        ...last,
        attempts: attempts.map((a) => ({ attempt: a.attempt, status: a.status, failing: a.assertions.filter((x) => !x.passed).map((x) => x.name), error: a.error })),
        duration_ms: attempts.reduce((s, a) => s + a.timings_ms.total, 0),
      }
      final.key = keyValues(final)
      fs.writeFileSync(path.join(runDir, sc.name, 'result.json'), JSON.stringify(final, null, 2))
      results.push(final)
    }
  } finally {
    await kill()
    fs.rmSync(tarball, { force: true })
    const all = results.flatMap((r) => r.assertions)
    const counts = { pass: 0, fail: 0, known_issue: 0, skipped: 0 }
    for (const r of results) counts[r.status]++
    const summary = {
      commit: sha,
      template: args.template,
      started,
      wall_ms: Date.now() - t0,
      setup: { ok: setup.ok, timings_ms: setup.timings, notes: setup.notes },
      counts,
      pass_rate: counts.pass + counts.fail ? counts.pass / (counts.pass + counts.fail) : null,
      assertions: { total: all.length, passed: all.filter((a) => a.passed).length, known_issue: all.filter((a) => a.known_issue).length },
      scenarios: results.map((r) => ({ scenario: r.scenario, status: r.status, passed: r.passed, attempts: r.attempts, key: r.key, timings_ms: r.timings_ms, rss_mb: r.rss_mb, assertions: r.assertions, notes: r.notes, skip_reason: r.skip_reason, error: r.error })),
    }
    writeReport(runDir, summary, results)
    console.log(`\nreport: ${rel(path.join(runDir, 'report.md'))}`)
    for (const r of results) console.log(`  ${r.scenario.padEnd(18)} ${r.status.padEnd(12)} ${r.key || ''}`)
  }
}

main().catch((e) => {
  console.error(e)
  process.exit(1)
})
