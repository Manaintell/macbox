// electron-todo: create an Electron app in the sandbox, `macbox build` it, then drive it purely
// through `macbox --backend electron mcp` (boot, install, launch, ui_tree, tap_element, type_text,
// screenshot). Also `macbox build --platform macos` on Linux and check the .app's Mach-O.
// SPDX-License-Identifier: MIT OR Apache-2.0
import { EVALS, lastJson, macbox, pixelDiff, runMcp, step } from '../lib/common.mjs'
import { q } from '../lib/harness.mjs'

const APP = '/home/user/evaltodo'
const ITEMS = ['Buy milk', 'Walk the dog', 'Ship macbox']
const APT = 'nodejs libnss3 libatk-bridge2.0-0t64 libgtk-3-0t64 libgbm1 libasound2t64 libxss1 xvfb'

/**
 * Install Node + Electron libraries, write the fixture app, npm install, `macbox build` (linux).
 * Returns the linux*-unpacked path, or null (assertions record why). Reused by electron-observe-act.
 */
export async function prepareElectron(ctx) {
  const box = ctx.box
  // Node 22 LTS from NodeSource (noble's apt nodejs is 18) + Electron runtime libraries.
  const deps = await ctx.time('install_node_and_libs', () =>
    box.sh(
      `(command -v node >/dev/null || (curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -)) > /tmp/eval-nodesource.log 2>&1; sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ${APT} > /tmp/eval-apt.log 2>&1; rc=$?; node --version; npm --version; exit $rc`,
      { timeoutMs: 900_000 },
    ),
  )
  ctx.check('node/npm and Electron libraries installed', deps.code === 0, 0, { code: deps.code, out: deps.stdout.trim() })
  if (deps.code !== 0) return null
  ctx.note(`node ${deps.stdout.trim().split('\n').join(' / npm ')}`)

  await box.sh(`rm -rf ${APP} && mkdir -p ${APP} && cp ${EVALS}/fixtures/electron-todo/* ${APP}/`)
  const npm = await ctx.time('npm_install', () =>
    box.sh(`cd ${APP} && npm install --no-audit --no-fund > /tmp/eval-npm.log 2>&1; rc=$?; tail -3 /tmp/eval-npm.log; exit $rc`, { timeoutMs: 900_000 }),
  )
  ctx.check('npm install (electron, electron-builder) succeeds', npm.code === 0, 0, { code: npm.code, out: npm.stdout.slice(-300) })
  if (npm.code !== 0) return null

  // ---- Linux build
  const lb = await ctx.time('macbox_build_linux', () => macbox(box, `--json build ${APP}`, { timeoutMs: 1_200_000 }))
  const lj = lastJson(lb.stdout)
  const lpath = lj && (lj.path || (lj.artifact && lj.artifact.path))
  ctx.check('macbox build (linux) exits 0', lb.code === 0, 0, { code: lb.code, err: lb.stderr.slice(-500) })
  ctx.check('build artifact is a linux*-unpacked directory', /linux.*-unpacked\/?$/.test(lpath || ''), '.../dist/linux-unpacked', lpath || lb.stdout.slice(-300))
  if (!lpath) return null
  const exe = await box.sh(`ls -la ${q(lpath)} | head -40; file ${q(lpath)}/* | grep -i 'ELF.*executable' | head -3`)
  ctx.check('the unpacked build contains an ELF executable', /ELF/.test(exe.stdout), 'ELF executable', exe.stdout.slice(-400))
  return lpath
}

export default {
  name: 'electron-todo',
  description: 'Electron todo app built with `macbox build` (electron-builder --linux dir) and driven via `macbox --backend electron mcp`: add 3 items, assert "Items: 3" and the texts in ui_tree; plus an unsigned macOS .app built on Linux with a Mach-O main executable.',
  async run(ctx) {
    const box = ctx.box
    const lpath = await prepareElectron(ctx)
    if (!lpath) return

    // ---- Drive it through MCP, as an agent would
    const steps = [
      { label: 'boot', tool: 'boot', timeout: 120 },
      { label: 'install', tool: 'install', args: { path: lpath } },
      { label: 'launch', tool: 'launch', args: { bundle_id: 'dev.macbox.evaltodo' }, timeout: 120 },
      { label: 'tree_wait', tool: 'ui_tree', args: { max_depth: 80 }, until_contains: '"Add"', until_timeout: 60 },
      { label: 'shot_launched', tool: 'screenshot', save_image: '01-launched.png' },
      { label: 'tree_before', tool: 'ui_tree', args: { max_depth: 80 } },
    ]
    ITEMS.forEach((text, i) => {
      steps.push({ label: `focus_${i + 1}`, tool: 'tap_element', args: { text: 'New todo' }, sleep_after: 0.3 })
      steps.push({ label: `type_${i + 1}`, tool: 'type_text', args: { text }, sleep_after: 0.2 })
      steps.push({ label: `add_${i + 1}`, tool: 'tap_element', args: { text: 'Add' }, sleep_after: 0.6 })
    })
    steps.push(
      { label: 'tree_after', tool: 'ui_tree', args: { max_depth: 80 }, until_contains: 'Items: 3', until_timeout: 15 },
      { label: 'shot_after', tool: 'screenshot', save_image: '02-three-items.png' },
      { label: 'logs', tool: 'logs', args: { seconds: 10, limit: 200 } },
      { label: 'terminate', tool: 'terminate', args: { bundle_id: 'dev.macbox.evaltodo' } },
      { label: 'shutdown', tool: 'shutdown' },
    )
    const t = await ctx.time('mcp_flow', () => runMcp(ctx, { backend: 'electron', steps, tag: 'electron', timeoutMs: 900_000 }))
    if (!ctx.check('MCP session produced a transcript', !!t, 'transcript', null)) return
    const ok = (label) => {
      const s = step(t, label)
      return ctx.check(`mcp ${label} succeeds`, s && !s.error && !s.is_error, 'success', s ? { error: s.error, text: (s.text || '').slice(0, 400) } : 'missing')
    }
    for (const l of ['boot', 'install', 'launch']) ok(l)
    const before = (step(t, 'tree_before') || {}).text || ''
    ctx.check('ui_tree shows the "New todo" input', /"New todo"/.test(before), 'label "New todo"', before.slice(0, 600))
    ctx.check('ui_tree shows the "Add" button', /"role":"button"[^}]*"Add"|"Add"[^}]*"role":"button"/.test(before) || /"Add"/.test(before), 'button "Add"', before.slice(0, 600))
    ctx.check('ui_tree shows "Items: 0" before input', /Items: 0/.test(before), 'Items: 0', null)
    ok('shot_launched')
    ITEMS.forEach((_, i) => {
      ok(`focus_${i + 1}`)
      ok(`type_${i + 1}`)
      ok(`add_${i + 1}`)
    })
    const after = (step(t, 'tree_after') || {}).text || ''
    ctx.saveText('ui_tree-after.txt', after)
    const count = (after.match(/Items: (\d+)/) || [])[1]
    ctx.check('ui_tree shows "Items: 3"', count === '3', 'Items: 3', count ? `Items: ${count}` : after.slice(0, 400))
    for (const text of ITEMS) ctx.check(`ui_tree lists "${text}"`, after.includes(text), text, after.includes(text))
    ok('shot_after')
    const s1 = (step(t, 'shot_launched') || {}).saved_image
    const s2 = (step(t, 'shot_after') || {}).saved_image
    const d = s1 && s2 ? await pixelDiff(box, s1, s2) : null
    ctx.check('screenshot changed after adding items (> 1000 px)', d > 1000, '> 1000', d)
    const logs = (step(t, 'logs') || {}).text || ''
    ctx.check('app console log has the 3 ADD lines', ITEMS.every((x) => logs.includes(`ADD ${x}`)), ITEMS.map((x) => `ADD ${x}`), logs.slice(-600))
    ok('terminate')
    ok('shutdown')
    ctx.mem = await box.memory()

    // ---- macOS build on Linux (unsigned .app + zip)
    const mb = await ctx.time('macbox_build_macos', () => macbox(box, `--json build ${APP} --platform macos`, { timeoutMs: 1_200_000 }))
    const mj = lastJson(mb.stdout)
    const mpath = mj && (mj.path || (mj.artifact && mj.artifact.path))
    ctx.check('macbox build --platform macos exits 0', mb.code === 0, 0, { code: mb.code, err: mb.stderr.slice(-500) })
    ctx.check('macOS artifact is an .app', /\.app\/?$/.test(mpath || ''), '*.app', mpath || mb.stdout.slice(-300))
    if (mpath) {
      const f = await box.sh(`exe=$(/usr/bin/python3 -c "import plistlib,sys;print(plistlib.load(open(sys.argv[1],'rb'))['CFBundleExecutable'])" ${q(mpath)}/Contents/Info.plist); echo "exe=$exe"; file ${q(mpath)}/Contents/MacOS/"$exe"; ls ${q(mpath)}/../*.zip ${q(mpath)}/../../*.zip 2>/dev/null | head -2`)
      ctx.check('the .app main executable is Mach-O (x86_64 or arm64)', /Mach-O 64-bit (x86_64|arm64) executable/.test(f.stdout), 'Mach-O 64-bit x86_64|arm64 executable', f.stdout.trim().slice(0, 300))
      ctx.check('the .app is unsigned (no _CodeSignature)', (await box.sh(`test -d ${q(mpath)}/Contents/_CodeSignature`)).code !== 0, 'no _CodeSignature', null)
      ctx.note(`macOS artifact: ${mpath}; ${f.stdout.trim().replace(/\n/g, ' | ')}`)
    }
  },
}
