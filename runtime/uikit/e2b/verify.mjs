// Acceptance run for the macbox-uikit template: a fresh sandbox, only scripts that the template
// installed, every e2e test, screenshots downloaded, the sandbox always killed.
//
//   node verify.mjs [--template macbox-uikit] [--shots ../screenshots]
import { Sandbox } from 'e2b'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const args = process.argv.slice(2)
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d }
const TEMPLATE = opt('--template', 'macbox-uikit')
const SHOTS = path.resolve(opt('--shots', path.join(HERE, '..', 'screenshots')))
if (!process.env.E2B_API_KEY) {
  const p = path.join(os.homedir(), '.e2b', 'config.json')
  if (fs.existsSync(p)) process.env.E2B_API_KEY = JSON.parse(fs.readFileSync(p, 'utf8')).projectApiKey
}
const R = '/opt/macbox/runtime/uikit'
const steps = [
  ['buildinfo', `cat ~/uikit-out/BUILDINFO; fc-match "San Francisco"; df -h / | tail -1; free -m | sed -n 2p`, 60],
  ['upstream-tests', `${R}/tests/run-upstream-tests.sh`, 900],
  ['touch-e2e', `${R}/tests/touch-e2e.sh ~/shots`, 300],
  ['sim-e2e', `${R}/tests/sim-e2e.sh ~/shots`, 300],
  ['nib-e2e', `${R}/tests/nib-e2e.sh ~/shots`, 300],
  // the README's quick-start commands, verbatim (installed as /usr/local/bin symlinks)
  ['readme-commands', `cd ~ && cp ${R}/apps/uikit_tap.m my_app.m && ` +
    `macbox-build-uikit-app --bundle com.example.hello -o ~/Hello my_app.m && ` +
    `macbox-build-uikit-app --sim --bundle com.example.hello -o ~/HelloSim my_app.m && ` +
    `macbox-run-uikit-app ~/HelloSim.app && sleep 2 && /opt/macbox/runtime/gui/gui-ctl.sh screenshot ~/shots/50-readme-hellosim.png && ` +
    `macbox-run-uikit-app ~/Hello.app && /opt/macbox/runtime/gui/gui-ctl.sh windows`, 300],
  // (no `gui-ctl.sh kill <name>` inside a step: pkill -f would match this step's own command line)
  ['memory', `/opt/macbox/runtime/gui/gui-ctl.sh stats | tail -4`, 60],
]
let sbx, failed = 0
const t0 = Date.now()
try {
  sbx = await Sandbox.create(TEMPLATE, { timeoutMs: 1_800_000, metadata: { owner: 'macbox-runtime-uikit', purpose: 'verify' } })
  console.log(`sandbox ${sbx.sandboxId} from ${TEMPLATE} in ${((Date.now() - t0) / 1000).toFixed(1)} s`)
  for (const [name, cmd, t] of steps) {
    const s = Date.now()
    let out, code
    try { const r = await sbx.commands.run(`export DISPLAY=:99; ${cmd}`, { timeoutMs: t * 1000 }); out = r.stdout + r.stderr; code = r.exitCode }
    catch (e) { out = e.result ? e.result.stdout + e.result.stderr : e.message; code = e.result ? e.result.exitCode : -1 }
    if (code !== 0) failed++
    console.log(`\n===== ${name}: exit ${code}, ${((Date.now() - s) / 1000).toFixed(1)} s\n${out.slice(-5000)}`)
  }
  fs.mkdirSync(SHOTS, { recursive: true })
  const list = await sbx.files.list('/home/user/shots')
  for (const f of list) {
    if (!f.name.endsWith('.png')) continue
    const b = await sbx.files.read(`/home/user/shots/${f.name}`, { format: 'bytes' })
    fs.writeFileSync(path.join(SHOTS, f.name), Buffer.from(b))
    console.log('screenshot', f.name, b.length)
  }
} finally {
  if (sbx) { await sbx.kill(); console.log('killed', sbx.sandboxId) }
}
console.log(`\nverify: ${failed} failing step(s), ${((Date.now() - t0) / 1000).toFixed(1)} s total`)
process.exit(failed ? 1 : 0)
