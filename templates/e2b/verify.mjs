// End-to-end check of the macbox E2B template: creates a sandbox, runs the whole stack once
// (CLI, doctor, mac-cc compile of examples/darling-notes, bundle, Darling backend boot / install /
// launch / screenshot / shutdown), prints a JSON report with per-step wall-clock timings and saves
// the screenshot. Always kills the sandbox. Exit 1 if any step fails or the screenshot is blank.
//
//   node verify.mjs [--template macbox|macbox-6g] [--out ./out]
import { Sandbox } from 'e2b'
import fs from 'node:fs'
import path from 'node:path'
import { loadApiKey } from './build.mjs'

const args = process.argv.slice(2)
const opt = (k, d) => (args.indexOf(k) >= 0 ? args[args.indexOf(k) + 1] : d)
const TEMPLATE = opt('--template', 'macbox')
const OUT = path.resolve(opt('--out', 'out'))
fs.mkdirSync(OUT, { recursive: true })
loadApiKey()

const report = { template: TEMPLATE, steps: [], ok: true }
const t0 = Date.now()
const sbx = await Sandbox.create(TEMPLATE, { timeoutMs: 1_800_000 })
report.sandboxId = sbx.sandboxId
report.createS = +((Date.now() - t0) / 1000).toFixed(2)

async function step(name, cmd, { timeoutMs = 300_000, check } = {}) {
  const s = Date.now()
  let r
  try {
    r = await sbx.commands.run(cmd, { timeoutMs })
  } catch (e) {
    r = e.result ?? { exitCode: -1, stdout: '', stderr: String(e.message ?? e) }
  }
  const secs = +((Date.now() - s) / 1000).toFixed(2)
  const out = `${r.stdout ?? ''}${r.stderr ?? ''}`.trim()
  let ok = r.exitCode === 0
  let note
  if (ok && check) { try { note = check(r.stdout ?? '') } catch (e) { ok = false; note = e.message } }
  report.steps.push({ name, secs, exit: r.exitCode, ok, ...(note ? { note } : {}) })
  console.log(`--- ${name} [${ok ? 'ok' : 'FAIL'} exit=${r.exitCode} ${secs}s]\n$ ${cmd}\n${out.slice(-2500)}`)
  if (!ok) report.ok = false
  return r
}

try {
  const W = '/home/macbox/verify'
  await step('identity (before any darling call)',
    'id -un; echo "HOME=$HOME"; pgrep -a -u "$(id -u)" darlingserver || echo "darlingserver: not running"; cat /etc/macbox-darling',
    { check: (o) => { if (!/darlingserver \/home\/macbox\/\.darling/.test(o)) throw new Error('darlingserver for macbox not running from the snapshot'); return 'container up from snapshot' } })
  await step('macbox --version', 'macbox --version')
  await step('macbox doctor --json', 'macbox doctor --json </dev/null; true',
    { check: (o) => { JSON.parse(o.slice(o.indexOf('{'))); return 'valid JSON' } })
  await step('tools on PATH',
    'out=$(for t in macbox macboxd darling mac-cc mac-bundle clang-18 ld64.lld Xvfb xdotool import xtool rcodesign node swift cargo; do printf "%-10s %s\\n" "$t" "$(command -v $t || echo MISSING)"; done); echo "$out"; ! echo "$out" | grep -q MISSING')
  await step('compile NotesApp.m with mac-cc',
    `mkdir -p ${W} && cd ${W} && mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp /usr/local/share/macbox/examples/darling-notes/NotesApp.m && file NotesApp`,
    { check: (o) => { if (!/Mach-O/.test(o)) throw new Error('not Mach-O') } })
  await step('bundle with mac-bundle',
    `cd ${W} && mac-bundle NotesApp dev.macbox.notes NotesApp.app "macbox Notes" && find NotesApp.app -type f`)
  await step('macbox --backend darling boot', `cd ${W} && macbox --backend darling boot`)
  await step('macbox --backend darling install', `cd ${W} && macbox --backend darling install NotesApp.app`)
  await step('macbox --backend darling launch', `cd ${W} && macbox --backend darling launch dev.macbox.notes`)
  // `launch` returns once the process starts; the first frame follows a few seconds later.
  // Poll `macbox screenshot` until the frame is non-blank (>= 16 colours, stddev > 0.01), max 30 s.
  await step('macbox --backend darling screenshot (until first frame, max 30 s)',
    `cd ${W} && s=$(date +%s%N); for i in $(seq 1 30); do ` +
    'macbox --backend darling screenshot -o s.png >/dev/null || exit 1; ' +
    'st=$(identify -format "%k %[fx:standard_deviation]" s.png); set -- $st; ' +
    'if [ "$1" -ge 16 ] && awk -v d="$2" \'BEGIN{exit !(d > 0.01)}\'; then ' +
    'echo "first_frame_ms=$(( ($(date +%s%N) - s) / 1000000 )) colors=$1 stddev=$2 tries=$i"; file s.png; exit 0; fi; sleep 1; done; ' +
    'echo "still blank after 30 s: $st"; exit 1',
    { timeoutMs: 120_000, check: (o) => o.split('\n')[0].trim() })
  await step('macbox --backend darling screenshot -o s.png (warm)', `cd ${W} && macbox --backend darling screenshot -o s.png`)
  const png = await sbx.files.read(`${W}/s.png`, { format: 'bytes' })
  fs.writeFileSync(path.join(OUT, `${TEMPLATE}-s.png`), Buffer.from(png))
  report.screenshot = path.join(OUT, `${TEMPLATE}-s.png`)
  await step('macbox --backend darling shutdown', `cd ${W} && macbox --backend darling shutdown`)
  await step('pipe-safe darling after shutdown', '/usr/bin/darling shutdown; darling shell sw_vers | cat', { timeoutMs: 120_000 })
  await step('memory', 'free -m | head -2')
} finally {
  report.totalS = +((Date.now() - t0) / 1000).toFixed(2)
  await sbx.kill()
  report.killed = true
  console.log(JSON.stringify(report, null, 2))
  if (!report.ok) process.exitCode = 1
}
