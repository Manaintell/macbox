// darling-notes: build a real AppKit app on Linux (mac-cc + mac-bundle), then use it the way an
// agent does through `macbox --backend darling` (boot, install, launch, screenshot, tap, type).
// SPDX-License-Identifier: MIT OR Apache-2.0
import { colours, lastJson, macbox, pixelDiff, SRC } from '../lib/common.mjs'
import { q, sleep } from '../lib/harness.mjs'

const STATE = '/tmp/eval-darling-notes-state'
const ENV = `MACBOX_DARLING_STATE=${STATE}`
const NOTES = ['Buy milk', 'Walk the dog', 'Ship macbox']
const KNOWN = 'examples/darling-notes/README.md: only the first note is added; the text field does not regain keyboard focus after the button click (Darling AppKit focus bug, being fixed)'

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

export default {
  name: 'darling-mac-notes',
  description: 'examples/darling-notes: compile NotesApp.m on Linux, bundle, and add 3 notes through `macbox --backend darling` boot/install/launch/screenshot/tap/type; assert via the app stdout (ADD lines) and pixel change.',
  async run(ctx) {
    const box = ctx.box
    const W = '/home/user/notes'
    await macbox(box, '--backend darling shutdown', { env: ENV })
    await box.sh(`rm -rf ${W} ${STATE} && mkdir -p ${W}`)

    const cc = await ctx.time('compile', () =>
      box.sh(`cd ${W} && ${SRC}/runtime/scripts/mac-cc -fobjc-arc -framework AppKit -framework Foundation -o NotesApp ${SRC}/examples/darling-notes/NotesApp.m && file NotesApp`),
    )
    ctx.check('mac-cc compiles NotesApp.m on Linux', cc.code === 0, 0, cc.code)
    ctx.check('output is a Mach-O x86_64 executable', /Mach-O 64-bit x86_64 executable/.test(cc.stdout), 'Mach-O 64-bit x86_64 executable', cc.stdout.trim().slice(0, 200))
    const b = await box.sh(`cd ${W} && ${SRC}/runtime/scripts/mac-bundle NotesApp dev.macbox.notes NotesApp.app "macbox Notes" && find NotesApp.app -type f | sort`)
    ctx.check('mac-bundle makes NotesApp.app', b.code === 0 && /Contents\/MacOS\/NotesApp/.test(b.stdout), 'Contents/Info.plist + Contents/MacOS/NotesApp', b.stdout.trim())
    if (cc.code !== 0 || b.code !== 0) return

    const boot = await ctx.time('boot', () => macbox(box, '--backend darling --json boot', { env: ENV, timeoutMs: 180_000 }))
    ctx.check('macbox boot exits 0', boot.code === 0, 0, boot.code)
    const inst = await ctx.time('install', () => macbox(box, `--backend darling --json install ${W}/NotesApp.app`, { env: ENV }))
    ctx.check('macbox install exits 0', inst.code === 0, 0, { code: inst.code, out: (inst.stdout + inst.stderr).slice(-300) })
    const launch = await ctx.time('launch', () => macbox(box, '--backend darling --json launch dev.macbox.notes', { env: ENV }))
    ctx.check('macbox launch exits 0', launch.code === 0, 0, { code: launch.code, out: (launch.stdout + launch.stderr).slice(-300) })
    const st = await macbox(box, '--backend darling --json status', { env: ENV })
    const stj = lastJson(st.stdout)
    ctx.check('status lists the app as running', /dev\.macbox\.notes/.test(st.stdout), 'running includes dev.macbox.notes', stj || st.stdout.slice(0, 300))

    const display = await darlingDisplay(box, STATE)
    const win = display ? await ctx.time('window_wait', () => findWindow(box, display, 'macbox Notes')) : null
    ctx.check('the "macbox Notes" window appears on the macbox display', !!win, 'window', win || { display })
    if (!win) {
      await ctx.artifact(`${STATE}/apps/dev.macbox.notes.log`, 'app.log')
      await macbox(box, '--backend darling shutdown', { env: ENV })
      return
    }
    await sleep(1500)
    const shot0 = '/tmp/eval-notes-0-launched.png'
    const s0 = await macbox(box, `--backend darling screenshot -o ${shot0}`, { env: ENV })
    ctx.check('macbox screenshot writes a PNG', s0.code === 0, 0, s0.code)
    const c0 = await colours(box, shot0)
    ctx.check('launched screenshot is not blank (> 10 colours)', c0 > 10, '> 10', c0)
    await ctx.artifact(shot0, '01-launched.png')

    // Content view 560x420, AppKit origin bottom-left: the text field is at y=310..338 and
    // "Add note" at x=372..452, which is (190, 118) and (412, 118) from the window's top-left
    // (same offsets as examples/darling-notes/run-in-e2b.mjs).
    const at = (dx, dy) => `${win.x + dx} ${win.y + dy}`
    for (const [i, text] of NOTES.entries()) {
      await ctx.time(`add_note_${i + 1}`, async () => {
        await macbox(box, `--backend darling tap ${at(190, 118)}`, { env: ENV })
        await sleep(500)
        await macbox(box, `--backend darling type ${q(text)}`, { env: ENV })
        await sleep(300)
        await macbox(box, `--backend darling tap ${at(412, 118)}`, { env: ENV })
        await sleep(1200)
      })
      const p = `/tmp/eval-notes-${i + 1}.png`
      await macbox(box, `--backend darling screenshot -o ${p}`, { env: ENV })
      await ctx.artifact(p, `0${i + 2}-after-add-${i + 1}.png`)
    }

    const logPath = `${STATE}/apps/dev.macbox.notes.log`
    const appLog = await box.readText(logPath).catch(() => '')
    ctx.saveText('app.log', appLog)
    const logs = await macbox(box, '--backend darling --json logs --process NotesApp --seconds 1 --limit 200', { env: ENV })
    ctx.saveText('macbox-logs.json', logs.stdout)
    const adds = appLog.split('\n').filter((l) => l.startsWith('ADD ')).map((l) => l.slice(4).trim())
    ctx.check('app printed "window shown"', /window shown/.test(appLog), 'window shown', appLog.slice(0, 200))
    ctx.check('macbox logs returns the app output', logs.code === 0 && /ADD |window shown/.test(logs.stdout), 'lines from NotesApp', logs.stdout.slice(0, 300))
    ctx.check('first note added (ADD "Buy milk")', adds[0] === NOTES[0], NOTES[0], adds[0] ?? null)
    const exactlyFirst = adds.length === 1 && adds[0] === NOTES[0]
    ctx.check('all 3 notes added, in order', JSON.stringify(adds) === JSON.stringify(NOTES), NOTES, adds, exactlyFirst ? { knownIssue: KNOWN } : {})
    if (adds.length === 3) ctx.note('the documented focus bug did not reproduce: all three notes were added')

    const diff = await pixelDiff(box, shot0, '/tmp/eval-notes-3.png')
    ctx.check('screen changed after adding notes (> 500 px)', diff > 500, '> 500', diff)
    const d23 = await pixelDiff(box, '/tmp/eval-notes-1.png', '/tmp/eval-notes-3.png')
    ctx.check('screen changed between note 1 and note 3 (> 200 px)', d23 > 200, '> 200', d23, exactlyFirst ? { knownIssue: KNOWN } : {})
    ctx.mem = await box.memory()

    const term = await macbox(box, '--backend darling terminate dev.macbox.notes', { env: ENV })
    ctx.check('macbox terminate exits 0', term.code === 0, 0, term.code)
    const down = await macbox(box, '--backend darling shutdown', { env: ENV })
    ctx.check('macbox shutdown exits 0', down.code === 0, 0, down.code)
  },
}
