// darling-notes: build a real AppKit app on Linux (mac-cc + mac-bundle), then use it the way an
// agent does through `macbox --backend darling`. Two scenarios share this file:
//
// - darling-mac-notes (default export): pixel input only (tap, type, tap) with the
//   runtime/fidelity AppKit theme + fixes bundle installed by the backend. All 3 notes must be
//   added and the UI tree must read "Notes: 3".
// - darling-mac-notes-inspector (named export `inspectorScenario`): the runtime/inspector path.
//   `ui_tree` must contain the "Add note" button, and set_text + press 3 times must add 3 notes
//   ("Notes: 3"). It runs with the AppKit fixes switched OFF (MACBOX_APPKIT_FIXES=off), so it
//   passes on stock Darling AppKit too: direct actions do not depend on keyboard focus.
//
// Both build the inspector dylib (runtime/inspector/build.sh), the theme bundle
// (runtime/fidelity/build-appkit-theme.sh build) and the `inspect` example of macbox-darling
// (the CLI has no press/set-text command yet) in the sandbox, install runtime/fonts' open-font
// map and libmacbox-fonts.dylib system-wide (install-fonts.sh; the backend then injects the
// shim next to the inspector), and check that terminate leaves no zombie `mldr` behind.
// SPDX-License-Identifier: MIT OR Apache-2.0
import { CARGO_ENV, colours, HOME, lastJson, macbox, pixelDiff, SRC } from '../lib/common.mjs'
import { q, sleep } from '../lib/harness.mjs'

const NOTES = ['Buy milk', 'Walk the dog', 'Ship macbox']
const TOOLS = `${HOME}/macbox-tools`
const INSPECTOR = `${TOOLS}/inspector/libmacbox_inspector.dylib`
const THEME = `${TOOLS}/fidelity/MacboxTheme.backend`
const INSPECT = `${SRC}/target/debug/examples/inspect`
// install-fonts.sh's default home; the backend discovers the shim there.
const FONTS_SHIM = '/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib'
const THEME_IN_PREFIX = `${HOME}/.darling/System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Backends/MacboxTheme.backend`
const ZOMBIES = `ps -eo stat,comm | awk '$1 ~ /^Z/ && $2 == "mldr"' | wc -l`

/** Shared by darling scenarios: wait for a window title on the macbox display; return geometry. */
export async function findWindow(box, display, name, timeoutS = 40) {
  for (let i = 0; i < timeoutS * 2; i++) {
    const r = await box.sh(`DISPLAY=${display} xdotool search --name ${q(name)} 2>/dev/null | head -1`, { quiet: true })
    const wid = r.stdout.trim()
    if (wid) {
      const g = (await box.sh(`DISPLAY=${display} xdotool getwindowgeometry --shell ${wid}`, { quiet: true })).stdout
      const num = (k) => +((new RegExp(`${k}=(\\d+)`).exec(g) || [])[1] ?? NaN)
      return { wid, x: num('X'), y: num('Y'), w: num('WIDTH'), h: num('HEIGHT'), waited_ms: i * 500 }
    }
    await sleep(500)
  }
  return null
}

/** The X display macbox's darling session uses (from its state.json). */
export async function darlingDisplay(box, stateDir) {
  try {
    return JSON.parse(await box.readText(`${stateDir}/state.json`)).display || null
  } catch {
    return null
  }
}

/** Every text in a UiNode tree (labels and values). */
function texts(node, out = []) {
  if (!node) return out
  if (node.label) out.push(node.label)
  if (node.value) out.push(node.value)
  for (const c of node.children || []) texts(c, out)
  return out
}

function findNode(node, pred) {
  if (!node) return null
  if (pred(node)) return node
  for (const c of node.children || []) {
    const r = findNode(c, pred)
    if (r) return r
  }
  return null
}

/** Build the inspector, the theme bundle and the inspect example once per sandbox; compile + bundle NotesApp. */
async function prepare(ctx, box, W) {
  const tools = await ctx.time('build_tools', () =>
    box.sh(
      `set -e; mkdir -p ${TOOLS}; ${SRC}/runtime/inspector/build.sh ${TOOLS}/inspector >/tmp/inspector-build.log 2>&1; ` +
        `bash ${SRC}/runtime/fidelity/build-appkit-theme.sh build ${TOOLS}/fidelity >/tmp/theme-build.log 2>&1; ` +
        `cd ${SRC} && ${CARGO_ENV} cargo build -p macbox-darling --example inspect >/tmp/inspect-build.log 2>&1; ` +
        `[ -f ${FONTS_SHIM} ] || { F=$(bash ${SRC}/runtime/fonts/shim/build-shim.sh ${TOOLS}/fonts 2>/tmp/fonts-build.log) && ` +
        `sudo bash ${SRC}/runtime/fonts/install-fonts.sh --shim "$F" --cache /var/cache/macbox-fonts >>/tmp/fonts-build.log 2>&1; }; ` +
        `ls -la ${INSPECTOR} ${THEME}/Contents/MacOS/MacboxTheme ${INSPECT} ${FONTS_SHIM} /etc/fonts/conf.d/20-macbox-apple-font-map.conf`,
      { timeoutMs: 1_200_000 },
    ),
  )
  ctx.check('inspector dylib, theme bundle, inspect example and the font map + fonts shim are in place', tools.code === 0, 0, (tools.stdout + tools.stderr).slice(-600))
  if (tools.code !== 0) {
    for (const f of ['inspector-build', 'theme-build', 'inspect-build', 'fonts-build']) await ctx.artifact(`/tmp/${f}.log`, `${f}.log`)
    return false
  }
  await box.sh(`rm -rf ${W} && mkdir -p ${W}`)
  const cc = await ctx.time('compile', () =>
    box.sh(`cd ${W} && ${SRC}/runtime/scripts/mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp ${SRC}/examples/darling-notes/NotesApp.m && file NotesApp`),
  )
  ctx.check('mac-cc compiles NotesApp.m on Linux', cc.code === 0, 0, cc.code)
  ctx.check('output is a Mach-O x86_64 executable', /Mach-O 64-bit x86_64 executable/.test(cc.stdout), 'Mach-O 64-bit x86_64 executable', cc.stdout.trim().slice(0, 200))
  const b = await box.sh(`cd ${W} && ${SRC}/runtime/scripts/mac-bundle NotesApp dev.macbox.notes NotesApp.app "macbox Notes" && find NotesApp.app -type f | sort`)
  ctx.check('mac-bundle makes NotesApp.app', b.code === 0 && /Contents\/MacOS\/NotesApp/.test(b.stdout), 'Contents/Info.plist + Contents/MacOS/NotesApp', b.stdout.trim())
  return cc.code === 0 && b.code === 0
}

/** boot + install + launch + window; returns { win, zombies0 } or null. */
async function start(ctx, box, { state, env, W }) {
  await macbox(box, '--backend darling shutdown', { env })
  await box.sh(`rm -rf ${state}`)
  const boot = await ctx.time('boot', () => macbox(box, '--backend darling --json boot', { env, timeoutMs: 180_000 }))
  ctx.check('macbox boot exits 0', boot.code === 0, 0, boot.code)
  const inst = await ctx.time('install', () => macbox(box, `--backend darling --json install ${W}/NotesApp.app`, { env }))
  ctx.check('macbox install exits 0', inst.code === 0, 0, { code: inst.code, out: (inst.stdout + inst.stderr).slice(-300) })
  const zombies0 = +(await box.sh(ZOMBIES, { quiet: true })).stdout.trim()
  const launch = await ctx.time('launch', () => macbox(box, '--backend darling --json launch dev.macbox.notes', { env }))
  ctx.check('macbox launch exits 0', launch.code === 0, 0, { code: launch.code, out: (launch.stdout + launch.stderr).slice(-300) })
  const st = await macbox(box, '--backend darling --json status', { env })
  ctx.check('status lists the app as running', /dev\.macbox\.notes/.test(st.stdout), 'running includes dev.macbox.notes', lastJson(st.stdout) || st.stdout.slice(0, 300))
  const display = await darlingDisplay(box, state)
  const win = display ? await ctx.time('window_wait', () => findWindow(box, display, 'macbox Notes')) : null
  ctx.check('the "macbox Notes" window appears on the macbox display', !!win, 'window', win || { display })
  if (!win) {
    await ctx.artifact(`${state}/apps/dev.macbox.notes.log`, 'app.log')
    await macbox(box, '--backend darling shutdown', { env })
    return null
  }
  await sleep(1500)
  return { win, zombies0 }
}

/** `macbox --json ui-tree` parsed (null on failure). */
async function uiTree(box, env) {
  const r = await macbox(box, '--backend darling --json ui-tree', { env })
  return { code: r.code, tree: lastJson(r.stdout), raw: (r.stdout + r.stderr).slice(-400) }
}

/** App log ADD lines, terminate (no zombie), shutdown. */
async function finish(ctx, box, { state, env, zombies0, expectAdds }) {
  const appLog = await box.readText(`${state}/apps/dev.macbox.notes.log`).catch(() => '')
  ctx.saveText('app.log', appLog)
  const adds = appLog.split('\n').filter((l) => l.startsWith('ADD ')).map((l) => l.slice(4).trim())
  ctx.check('app printed "window shown"', /window shown/.test(appLog), 'window shown', appLog.slice(0, 200))
  const dyldWarn = appLog.split('\n').filter((l) => /could not load inserted library/.test(l))
  ctx.check('every injected dylib loaded (no dyld "could not load inserted library")', dyldWarn.length === 0, [], dyldWarn)
  ctx.check('all 3 notes added, in order (app stdout ADD lines)', JSON.stringify(adds) === JSON.stringify(expectAdds), expectAdds, adds)
  ctx.mem = await box.memory()
  const term = await macbox(box, '--backend darling terminate dev.macbox.notes', { env })
  ctx.check('macbox terminate exits 0', term.code === 0, 0, term.code)
  await sleep(1000)
  const zombies1 = +(await box.sh(ZOMBIES, { quiet: true })).stdout.trim()
  ctx.check('terminate leaves no zombie mldr (SIGKILL; a catchable signal leaves one under Darling launchd)', zombies1 <= zombies0, `<= ${zombies0}`, zombies1)
  const down = await macbox(box, '--backend darling shutdown', { env })
  ctx.check('macbox shutdown exits 0', down.code === 0, 0, down.code)
}

export default {
  name: 'darling-mac-notes',
  description:
    'examples/darling-notes: compile NotesApp.m on Linux, bundle, and add 3 notes through `macbox --backend darling` boot/install/launch/screenshot/tap/type with the runtime/fidelity AppKit fixes bundle installed by the backend; assert 3 ADD lines, "Notes: 3" in ui-tree, pixel change and no zombie after terminate.',
  async run(ctx) {
    const box = ctx.box
    const W = `${HOME}/notes`
    const state = '/tmp/eval-darling-notes-state'
    const env = `MACBOX_DARLING_STATE=${state} MACBOX_INSPECTOR_DYLIB=${INSPECTOR} MACBOX_APPKIT_THEME=${THEME}`
    if (!(await prepare(ctx, box, W))) return
    const s = await start(ctx, box, { state, env, W })
    if (!s) return
    const { win, zombies0 } = s
    const inPrefix = await box.sh(`ls ${THEME_IN_PREFIX}/Contents/MacOS/MacboxTheme`, { quiet: true })
    ctx.check('backend installed MacboxTheme.backend into the Darling prefix', inPrefix.code === 0, THEME_IN_PREFIX, inPrefix.stdout.trim() || inPrefix.stderr.trim())

    const shot0 = '/tmp/eval-notes-0-launched.png'
    const s0 = await macbox(box, `--backend darling screenshot -o ${shot0}`, { env })
    ctx.check('macbox screenshot writes a PNG', s0.code === 0, 0, s0.code)
    const c0 = await colours(box, shot0)
    ctx.check('launched screenshot is not blank (> 10 colours)', c0 > 10, '> 10', c0)
    await ctx.artifact(shot0, '01-launched.png')

    // Content view 560x420, AppKit origin bottom-left: the text field is at y=310..338 and
    // "Add note" at x=372..452, which is (190, 118) and (412, 118) from the window's top-left
    // (same offsets as examples/darling-notes/run-in-e2b.mjs). Pixel input only.
    const at = (dx, dy) => `${win.x + dx} ${win.y + dy}`
    for (const [i, text] of NOTES.entries()) {
      await ctx.time(`add_note_${i + 1}`, async () => {
        await macbox(box, `--backend darling tap ${at(190, 118)}`, { env })
        await sleep(500)
        await macbox(box, `--backend darling type ${q(text)}`, { env })
        await sleep(300)
        await macbox(box, `--backend darling tap ${at(412, 118)}`, { env })
        await sleep(1200)
      })
      const p = `/tmp/eval-notes-${i + 1}.png`
      await macbox(box, `--backend darling screenshot -o ${p}`, { env })
      await ctx.artifact(p, `0${i + 2}-after-add-${i + 1}.png`)
    }
    const logs = await macbox(box, '--backend darling --json logs --process NotesApp --seconds 1 --limit 200', { env })
    ctx.saveText('macbox-logs.json', logs.stdout)
    ctx.check('macbox logs returns the app output', logs.code === 0 && /ADD |window shown/.test(logs.stdout), 'lines from NotesApp', logs.stdout.slice(0, 300))
    const t = await uiTree(box, env)
    ctx.saveText('ui-tree.json', JSON.stringify(t.tree, null, 1))
    ctx.check('ui-tree reads "Notes: 3" after the pixel input', texts(t.tree).includes('Notes: 3'), 'Notes: 3', texts(t.tree).filter((x) => /^Notes:/.test(x)).concat(t.code ? [t.raw] : []))
    const diff = await pixelDiff(box, shot0, '/tmp/eval-notes-3.png')
    ctx.check('screen changed after adding notes (> 500 px)', diff > 500, '> 500', diff)
    const d23 = await pixelDiff(box, '/tmp/eval-notes-1.png', '/tmp/eval-notes-3.png')
    ctx.check('screen changed between note 1 and note 3 (> 200 px)', d23 > 200, '> 200', d23)
    await finish(ctx, box, { state, env, zombies0, expectAdds: NOTES })
  },
}

export const inspectorScenario = {
  name: 'darling-mac-notes-inspector',
  description:
    'examples/darling-notes through the runtime/inspector path with the AppKit fixes OFF: `macbox ui-tree` shows the "Add note" button, set_text + press_element (macbox-darling ElementActions, via its `inspect` example) add 3 notes, ui-tree reads "Notes: 3", no zombie after terminate.',
  async run(ctx) {
    const box = ctx.box
    const W = `${HOME}/notes-inspector`
    const state = '/tmp/eval-darling-notes-inspector-state'
    const env = `MACBOX_DARLING_STATE=${state} MACBOX_INSPECTOR_DYLIB=${INSPECTOR} MACBOX_APPKIT_THEME=off MACBOX_APPKIT_FIXES=off`
    if (!(await prepare(ctx, box, W))) return
    const s = await start(ctx, box, { state, env, W })
    if (!s) return
    const t0 = await ctx.time('ui_tree', () => uiTree(box, env))
    ctx.saveText('ui-tree-0.json', JSON.stringify(t0.tree, null, 1))
    const add = findNode(t0.tree, (n) => n.role === 'Button' && n.label === 'Add note')
    ctx.check('macbox ui-tree has the "Add note" Button', !!add, 'Button "Add note"', add || t0.raw)
    ctx.check('ui-tree frames are on screen (Add note inside the window)', !!add && add.frame.x >= s.win.x && add.frame.y >= s.win.y && add.frame.x + add.frame.width <= s.win.x + s.win.w, s.win, add && add.frame)

    const raw = lastJson((await box.sh(`${env} ${INSPECT} raw-tree`)).stdout)
    const field = raw && raw[0] ? findNode(raw[0].tree, (n) => n.role === 'TextField') : null
    ctx.check('inspector raw tree has the TextField with a path', !!(field && field.path), 'TextField path', field)
    if (!field) {
      await finish(ctx, box, { state, env, zombies0: s.zombies0, expectAdds: NOTES })
      return
    }
    const actions = []
    for (const [i, text] of NOTES.entries()) {
      await ctx.time(`add_note_${i + 1}`, async () => {
        const a = await box.sh(`${env} ${INSPECT} set-text ${q('path:' + field.path)} ${q(text)}`)
        const p = await box.sh(`${env} ${INSPECT} press 'Add note' --role Button`)
        actions.push(lastJson(a.stdout), lastJson(p.stdout))
      })
    }
    ctx.saveText('actions.json', JSON.stringify(actions, null, 1))
    ctx.check('set_text + press_element answered ok through the inspector (6 of 6)', actions.every((a) => a && a.ok && a.via === 'inspector'), 6, actions.filter((a) => a && a.ok && a.via === 'inspector').length)
    await sleep(500)
    const t1 = await uiTree(box, env)
    ctx.saveText('ui-tree-final.json', JSON.stringify(t1.tree, null, 1))
    ctx.check('ui-tree reads "Notes: 3"', texts(t1.tree).includes('Notes: 3'), 'Notes: 3', texts(t1.tree).filter((x) => /^Notes:/.test(x)))
    const shot = '/tmp/eval-notes-inspector-final.png'
    await macbox(box, `--backend darling screenshot -o ${shot}`, { env })
    await ctx.artifact(shot, 'after-3-notes.png')
    await finish(ctx, box, { state, env, zombies0: s.zombies0, expectAdds: NOTES })
  },
}
