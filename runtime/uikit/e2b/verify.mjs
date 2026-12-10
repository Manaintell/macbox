// Acceptance run for the macbox UIKit runtime: a fresh sandbox from the macbox-uikit template,
// this checkout's runtime/uikit + runtime/gui copied over the template's /opt/macbox/runtime,
// UIKit rebuilt from the template's pinned sources with this checkout's ext/ and installed
// (seconds: the template keeps the pinned UIKit sources and the header tree), then every e2e
// test, screenshots downloaded, the sandbox always killed.
//
//   node verify.mjs [--template macbox-uikit] [--shots ../screenshots] [--only nav,table,...]
//   (MACBOX_E2B_OWNER sets the sandbox's metadata owner tag; default macbox-uikit)
//
// Without --no-sync the template's own runtime is replaced, so the run checks this tree, not the
// one baked into the template; with --no-sync it checks the template as built.
import { Sandbox } from 'e2b'
import { execSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const REPO = process.env.MACBOX_REPO || path.resolve(HERE, '..', '..', '..')
const args = process.argv.slice(2)
const opt = (k, d) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : d }
const TEMPLATE = opt('--template', 'macbox-uikit')
const SHOTS = path.resolve(opt('--shots', path.join(HERE, '..', 'screenshots')))
const ONLY = opt('--only', '')
const SYNC = !args.includes('--no-sync')
if (!process.env.E2B_API_KEY) {
  const p = path.join(os.homedir(), '.e2b', 'config.json')
  if (fs.existsSync(p)) process.env.E2B_API_KEY = JSON.parse(fs.readFileSync(p, 'utf8')).projectApiKey
}
const R = '/opt/macbox/runtime/uikit'
const e2e = (n, t = 400) => [n, `set -o pipefail; ${R}/tests/${n}-e2e.sh ~/shots 2>&1 | grep -v -E 'EGL|Validation layer|shader cache|implemented in both|Notify$'`, t]
let steps = [
  ['buildinfo', `cat ~/uikit-out/BUILDINFO; fc-match "San Francisco"; df -h / | tail -1; free -m | sed -n 2p`, 60],
  ...(SYNC ? [['rebuild-uikit', `${R}/build-uikit.sh framework 2>&1 | tail -12 && ${R}/install-uikit.sh`, 600]] : []),
  // run-upstream-tests.sh always exits 0: this step fails unless exactly the two expected tests fail
  // (uikit_bitmap_context: June CoreGraphics crash; uikit_keyboard_notifications: asserts that the
  // keyboard user-info keys are not exported, which the extension exports as iOS does)
  ['upstream-tests', `out=$(${R}/tests/run-upstream-tests.sh); echo "$out"; ` +
    `fails=$(echo "$out" | awk '$1 ~ /^uikit_/ && $2 != "PASS" {print $1}' | sort | tr "\n" " "); echo "failing: $fails"; ` +
    `[ "$fails" = "uikit_bitmap_context uikit_keyboard_notifications " ]`, 900],
  e2e('touch'), e2e('sim'), e2e('nib'),
  e2e('nav'), e2e('table'), e2e('text'), e2e('image'), e2e('gestures'), e2e('layout'), e2e('controls'),
  e2e('todo', 600),
  // third round: scenes + tab bars, collection views, animations, scroll extras + pickers, the samples
  e2e('scene'), e2e('collection'), e2e('anim'), e2e('scroll'), e2e('samples', 600),
  // the README's quick-start commands, verbatim (installed as /usr/local/bin symlinks)
  ['readme-commands', `cd ~ && cp ${R}/apps/uikit_tap.m my_app.m && ` +
    `macbox-build-uikit-app --bundle com.example.hello -o ~/Hello my_app.m && ` +
    `macbox-build-uikit-app --sim --bundle com.example.hello -o ~/HelloSim my_app.m && ` +
    `macbox-run-uikit-app ~/HelloSim.app && sleep 2 && /opt/macbox/runtime/gui/gui-ctl.sh screenshot ~/shots/50-readme-hellosim.png && ` +
    `macbox-run-uikit-app ~/Hello.app && /opt/macbox/runtime/gui/gui-ctl.sh windows && ` +
    `llvm-size-18 -m ~/Hello.app/Hello | grep "__macbox_test: 21" && llvm-size-18 -m ~/HelloSim.app/HelloSim | grep "__macbox_test: 21" && ` +
    `grep -c "<key>MacboxTestBuild</key><true/>" ~/Hello.app/Info.plist ~/HelloSim.app/Info.plist`, 300],
  // (no `gui-ctl.sh kill <name>` inside a step: pkill -f would match this step's own command line)
  ['memory', `/opt/macbox/runtime/gui/gui-ctl.sh stats | tail -4`, 60],
]
if (ONLY) steps = steps.filter(([n]) => ['buildinfo', 'rebuild-uikit'].includes(n) || ONLY.split(',').includes(n))

let sbx, failed = 0
const summary = []
const t0 = Date.now()
try {
  sbx = await Sandbox.create(TEMPLATE, { timeoutMs: 3_600_000, metadata: { owner: process.env.MACBOX_E2B_OWNER || 'macbox-uikit', purpose: 'verify' } })
  console.log(`sandbox ${sbx.sandboxId} from ${TEMPLATE} in ${((Date.now() - t0) / 1000).toFixed(1)} s`)
  if (SYNC) {
    const tgz = path.join(os.tmpdir(), `macbox-uikit-verify-${process.pid}.tgz`)
    execSync(`tar -C ${REPO} --exclude=runtime/uikit/e2b/node_modules --exclude=runtime/uikit/screenshots ` +
      `--exclude=runtime/gui/screenshots -czf ${tgz} runtime/uikit runtime/gui`)
    await sbx.files.write('/tmp/runtime.tgz', new Blob([fs.readFileSync(tgz)]))
    fs.unlinkSync(tgz)
    const r = await sbx.commands.run('tar -C /opt/macbox -xzf /tmp/runtime.tgz && chmod -R a+rX /opt/macbox && ' +
      'find /opt/macbox/runtime -name "*.sh" -o -name "*.py" | xargs chmod 755 && echo synced', { user: 'root' })
    console.log(r.stdout.trim(), '(this checkout over /opt/macbox/runtime)')
  }
  await sbx.commands.run('mkdir -p ~/shots')
  for (const [name, cmd, t] of steps) {
    const s = Date.now()
    let out, code
    try { const r = await sbx.commands.run(`export DISPLAY=:99; ${cmd}`, { timeoutMs: t * 1000 }); out = r.stdout + r.stderr; code = r.exitCode }
    catch (e) { out = e.result ? e.result.stdout + e.result.stderr : e.message; code = e.result ? e.result.exitCode : -1 }
    if (code !== 0) failed++
    const tally = (out.match(/^(\S+ e2e|upstream uikit tests): .*$/m) || [''])[0]
    summary.push(`${name}: exit ${code}${tally ? ` (${tally})` : ''}, ${((Date.now() - s) / 1000).toFixed(1)} s`)
    console.log(`\n===== ${name}: exit ${code}, ${((Date.now() - s) / 1000).toFixed(1)} s\n${out.slice(-6000)}`)
  }
  fs.mkdirSync(SHOTS, { recursive: true })
  const list = await sbx.files.list('/home/user/shots')
  for (const f of list) {
    if (!f.name.endsWith('.png')) continue
    const b = await sbx.files.read(`/home/user/shots/${f.name}`, { format: 'bytes' })
    fs.writeFileSync(path.join(SHOTS, f.name), Buffer.from(b))
  }
  console.log(`\n${list.filter((f) => f.name.endsWith('.png')).length} screenshots -> ${SHOTS}`)
} finally {
  if (sbx) { await sbx.kill(); console.log('killed', sbx.sandboxId) }
}
console.log('\n' + summary.join('\n'))
console.log(`\nverify: ${failed} failing step(s), ${((Date.now() - t0) / 1000).toFixed(1)} s total`)
process.exit(failed ? 1 : 0)
