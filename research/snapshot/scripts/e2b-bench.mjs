// e2b-bench.mjs - measure "instant app state" via E2B whole-sandbox snapshots vs cold start.
//
//   REPO=<macbox checkout> OUT=<dir> APP_TGZ=<NotesApp.app tarball> [TEMPLATE=macbox-darling-6g] \
//   [PHASES=cold,golden,snap,fork,pause] [COLD_N=3] [RESTORE_N=5] node e2b-bench.mjs
//
// Needs the `e2b` npm package on NODE_PATH and E2B_API_KEY (or ~/.e2b/config.json projectApiKey).
// All timings are wall-clock on the client (the guest clock jumps across pause/restore).
// Every sandbox and snapshot it creates is killed / deleted in `finally`.
import { Sandbox } from 'e2b'
import fs from 'fs'
import path from 'path'

if (!process.env.E2B_API_KEY) {
  const cfg = JSON.parse(fs.readFileSync(path.join(process.env.HOME, '.e2b/config.json')))
  process.env.E2B_API_KEY = cfg.projectApiKey
}
const REPO = process.env.REPO, OUT = process.env.OUT, APP_TGZ = process.env.APP_TGZ
const TEMPLATE = process.env.TEMPLATE || 'macbox-darling-6g'
const PHASES = (process.env.PHASES || 'cold,golden,snap,fork,pause').split(',')
const COLD_N = +(process.env.COLD_N || 3), RESTORE_N = +(process.env.RESTORE_N || 5)
fs.mkdirSync(OUT, { recursive: true })

const sandboxes = new Set(), snapshots = new Set()
const results = { template: TEMPLATE, date: new Date().toISOString(), cold: [], warm: [], snapshot: null, restores: [], fork: null, pause: [] }
const log = (...a) => { const s = a.join(' '); console.log(s); fs.appendFileSync(path.join(OUT, 'bench.log'), s + '\n') }
const ms = (t) => Date.now() - t

async function run(sbx, cmd, t = 300_000) {
  const s = Date.now()
  let r
  try { r = await sbx.commands.run(cmd, { timeoutMs: t }) }
  catch (e) { r = e.result ? e.result : { stdout: '', stderr: String(e.message), exitCode: -1 } }
  const out = (r.stdout + r.stderr).trim()
  log(`$ ${cmd.slice(0, 160)}\n${out.slice(-3000)}\n[exit ${r.exitCode}, ${ms(s)} ms]`)
  return { out, code: r.exitCode, ms: ms(s) }
}
const kv = (out, k) => { const m = new RegExp(`${k}=(\\S+)`).exec(out); return m ? m[1] : null }
async function create(id) { const t = Date.now(); const s = await Sandbox.create(id, { timeoutMs: 1_800_000 }); sandboxes.add(s); return { s, ms: ms(t) } }
async function kill(s) { try { await s.kill() } catch (e) { log('kill err', e.message) } sandboxes.delete(s) }
async function rtt(s) { const t = Date.now(); await s.commands.run('true'); return ms(t) }
async function shot(s, remote, name) {
  try { const b = await s.files.read(remote, { format: 'bytes' }); fs.writeFileSync(path.join(OUT, name), Buffer.from(b)); log('saved', name) } catch (e) { log('shot err', e.message) }
}

async function provision(s) {
  const gui = path.join(REPO, 'runtime/gui')
  for (const f of fs.readdirSync(gui)) {
    const p = path.join(gui, f)
    if (fs.statSync(p).isFile()) await s.files.write(`/home/user/mb/runtime/gui/${f}`, fs.readFileSync(p))
  }
  await s.files.write('/home/user/mb/snapapp.sh', fs.readFileSync(path.join(REPO, 'research/snapshot/scripts/snapapp.sh')))
  await s.files.write('/home/user/mb/NotesApp.tgz', fs.readFileSync(APP_TGZ))
  await run(s, 'cd ~/mb && chmod +x runtime/gui/*.sh snapapp.sh && tar xzf NotesApp.tgz')
}

// cold: new sandbox from template -> Darling prefix setup -> Xvfb -> app window -> input proven
async function cold(i) {
  const T = Date.now()
  const { s, ms: createMs } = await create(TEMPLATE)
  try {
    const r0 = await rtt(s)
    const tp = Date.now(); await provision(s); const provMs = ms(tp)
    const setup = await run(s, 'bash ~/mb/runtime/gui/setup-sandbox.sh 2>&1 | tail -1')
    const l = await run(s, '~/mb/snapapp.sh launch')
    const tProbe = Date.now()
    const p = await run(s, `~/mb/snapapp.sh probe cold${i}`)
    const probeMs = ms(tProbe)
    const total = ms(T) - provMs
    const rec = { i, createMs, rttMs: r0, uploadMs: provMs, darlingSetupMs: setup.ms, xvfbMs: +kv(l.out, 'XVFB_MS'), timeToWindowMs: +kv(l.out, 'TIME_TO_WINDOW_MS'), launchCmdMs: l.ms, probeOk: p.out.includes('PROBE_OK'), inputToAddMs: +kv(p.out, 'input_to_ADD_MS'), probeCmdMs: probeMs, totalExclUploadMs: total }
    results.cold.push(rec); log('COLD', JSON.stringify(rec))
    if (i === 0) await shot(s, `/tmp/probe-cold${i}.png`, `cold-${i}.png`)
    // warm relaunch in the same sandbox: Darling + Xvfb up, kill app, start it again
    for (let j = 0; j < 2; j++) {
      const tw = Date.now()
      const w = await run(s, '~/mb/snapapp.sh relaunch')
      const wp = await run(s, `~/mb/snapapp.sh probe warm${i}x${j}`)
      const wr = { i, j, relaunchMs: +kv(w.out, 'RELAUNCH_MS'), timeToWindowMs: +kv(w.out, 'TIME_TO_WINDOW_MS'), probeOk: wp.out.includes('PROBE_OK'), inputToAddMs: +kv(wp.out, 'input_to_ADD_MS'), clientRelaunchToInputProvenMs: ms(tw) }
      results.warm.push(wr); log('WARM', JSON.stringify(wr))
    }
  } finally { await kill(s) }
}

let golden = null, snapId = null
async function makeGolden() {
  const { s, ms: c } = await create(TEMPLATE)
  golden = s
  await provision(s)
  await run(s, 'bash ~/mb/runtime/gui/setup-sandbox.sh 2>&1 | tail -1')
  await run(s, '~/mb/snapapp.sh launch')
  await new Promise(r => setTimeout(r, 1500)) // let the first frame settle
  const st = await run(s, '~/mb/snapapp.sh stats')
  await run(s, 'DISPLAY=:99 import -window root /tmp/golden.png')
  await shot(s, '/tmp/golden.png', 'golden.png')
  results.golden = { createMs: c, memUsedMb: +kv(st.out, 'MEM_USED_MB') }
}

async function snapAndRestore() {
  const r0 = await rtt(golden)
  const t = Date.now()
  const info = await golden.createSnapshot({ name: `macbox-notes-snap-${Date.now()}` })
  const snapMs = ms(t)
  snapId = info.snapshotId; snapshots.add(snapId)
  const r1 = await rtt(golden) // source sandbox is resumed in place; how quickly does it answer again
  const alive = await run(golden, "DISPLAY=:99 xdotool search --onlyvisible --name 'macbox Notes' | head -1")
  results.snapshot = { snapshotId: snapId, names: info.names, createSnapshotMs: snapMs, rttBeforeMs: r0, rttAfterMs: r1, sourceWindowAlive: !!alive.out }
  log('SNAPSHOT', JSON.stringify(results.snapshot))
  for (let i = 0; i < RESTORE_N; i++) {
    const T = Date.now()
    const { s, ms: createMs } = await create(snapId)
    try {
      const firstCmd = await rtt(s)
      const tFirst = ms(T)
      // time to first screenshot on the client: capture in the guest + download the PNG
      await s.commands.run('DISPLAY=:99 import -window root /tmp/first.png')
      const fb = await s.files.read('/tmp/first.png', { format: 'bytes' })
      const tShot = ms(T)
      const p = await run(s, `~/mb/snapapp.sh probe restore${i}`)
      const tInput = ms(T)
      const st = await run(s, '~/mb/snapapp.sh stats')
      const rec = { i, createFromSnapshotMs: createMs, firstCmdRttMs: firstCmd, readyForCommandsMs: tFirst, firstScreenshotMs: tShot, firstScreenshotBytes: fb.length, probeOk: p.out.includes('PROBE_OK'), inputToAddMs: +kv(p.out, 'input_to_ADD_MS'), addLinesInLog: +kv(p.out, 'ADD_LINES_IN_LOG'), restoreToInputProvenMs: tInput, memUsedMb: +kv(st.out, 'MEM_USED_MB') }
      results.restores.push(rec); log('RESTORE', JSON.stringify(rec))
      if (i === 0) await shot(s, `/tmp/probe-restore${i}.png`, `restore-${i}.png`)
    } finally { await kill(s) }
  }
}

async function forkIt() {
  const t = Date.now()
  let forks
  try { forks = await golden.fork({ count: 3, timeoutMs: 600_000 }) } catch (e) { results.fork = { error: String(e.message) }; log('FORK err', e.message); return }
  const forkMs = ms(t)
  const per = []
  for (const [k, f] of forks.entries()) {
    if (f instanceof Error) { per.push({ k, error: f.message }); continue }
    sandboxes.add(f)
    const r = await rtt(f)
    const p = await run(f, `~/mb/snapapp.sh probe fork${k}`)
    per.push({ k, rttMs: r, probeOk: p.out.includes('PROBE_OK'), addLinesInLog: +kv(p.out, 'ADD_LINES_IN_LOG') })
  }
  results.fork = { count: 3, forkApiMs: forkMs, per }
  log('FORK', JSON.stringify(results.fork))
  for (const f of forks) if (!(f instanceof Error)) await kill(f)
}

async function pauseResume() {
  for (let i = 0; i < 3; i++) {
    const tp = Date.now(); await golden.pause(); const pauseMs = ms(tp)
    const tc = Date.now(); const s2 = await Sandbox.connect(golden.sandboxId, { timeoutMs: 1_800_000 }); const connectMs = ms(tc)
    const r = await rtt(s2)
    let probe = null
    if (i === 2) { const p = await run(s2, '~/mb/snapapp.sh probe resumed'); probe = { ok: p.out.includes('PROBE_OK'), inputToAddMs: +kv(p.out, 'input_to_ADD_MS') }; await shot(s2, '/tmp/probe-resumed.png', 'resumed.png') }
    const win = await run(s2, "DISPLAY=:99 xdotool search --onlyvisible --name 'macbox Notes' | head -1")
    const rec = { i, pauseMs, connectMs, firstCmdRttMs: r, windowAlive: !!win.out, probe }
    results.pause.push(rec); log('PAUSE', JSON.stringify(rec))
  }
}

try {
  if (PHASES.includes('cold')) for (let i = 0; i < COLD_N; i++) await cold(i)
  if (PHASES.some(p => ['golden', 'snap', 'fork', 'pause'].includes(p))) await makeGolden()
  if (PHASES.includes('snap')) await snapAndRestore()
  if (PHASES.includes('fork')) await forkIt()
  if (PHASES.includes('pause')) await pauseResume()  // last: it leaves golden with a note added
} catch (e) { log('ERROR', e.stack || e.message) }
finally {
  for (const s of [...sandboxes]) await kill(s)
  for (const id of snapshots) { try { log('deleteSnapshot', id, await Sandbox.deleteSnapshot(id)) } catch (e) { log('deleteSnapshot err', id, e.message) } }
  fs.writeFileSync(path.join(OUT, 'results.json'), JSON.stringify(results, null, 2))
  log('done')
}
